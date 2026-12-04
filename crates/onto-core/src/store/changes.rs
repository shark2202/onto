//! 变更日志 `.onto/changes.jsonl`（02-设计.md §6.1、§6.2 第 5 步）。
//!
//! 一行一条已提交记录，追加写 + `fsync`；不写时间戳、不写随机 ID——同一输入序列必然产出
//! 同一串日志字节（确定性优先）。
//!
//! 记录内容只用于审计与一致性校验：字节数 + 内容指纹。内核不靠它恢复数据
//! （快照是权威派生结果，日志可重放、可丢弃）。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};

use crate::api::OntoError;

/// 日志行格式版本。
pub const CHANGES_FORMAT: u32 = 1;

/// 一条已提交的变更记录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeRecord {
    /// 提交后快照的字节数。
    pub bytes: usize,
    /// 提交后快照的内容指纹（[`content_hash`](super::atomic::content_hash)）。
    pub hash: String,
}

impl ChangeRecord {
    pub fn new(bytes: usize, hash: impl Into<String>) -> Self {
        Self {
            bytes,
            hash: hash.into(),
        }
    }

    /// 单行 JSON（键序由 `serde_json::Map` 固定为字典序，故输出确定）。
    pub fn to_json_line(&self) -> String {
        let v = json!({
            "format": CHANGES_FORMAT,
            "bytes": self.bytes,
            "hash": self.hash,
        });
        let mut s = serde_json::to_string(&v).expect("ChangeRecord 只含可序列化字段");
        s.push('\n');
        s
    }

    /// 解析单行；不合法返回 `ONTO-STORE-001`。
    pub fn from_json_line(line: &str) -> Result<Self, OntoError> {
        let v: Value = serde_json::from_str(line)
            .map_err(|e| OntoError::store(format!("变更日志行不是合法 JSON: {e}")))?;
        let bytes = v
            .get("bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| OntoError::store("变更日志行缺少 bytes"))?;
        let hash = v
            .get("hash")
            .and_then(Value::as_str)
            .ok_or_else(|| OntoError::store("变更日志行缺少 hash"))?;
        Ok(Self::new(bytes as usize, hash))
    }
}

/// 追加一条记录并 `fsync`。文件不存在则创建。
pub fn append_change(path: &Path, record: &ChangeRecord) -> Result<(), OntoError> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir)
                .map_err(|e| OntoError::store(format!("无法创建目录 {}: {e}", dir.display())))?;
        }
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| OntoError::io(format!("无法打开变更日志 {}: {e}", path.display())))?;
    f.write_all(record.to_json_line().as_bytes())
        .map_err(|e| OntoError::io(format!("写入变更日志 {} 失败: {e}", path.display())))?;
    f.sync_all()
        .map_err(|e| OntoError::io(format!("fsync 变更日志 {} 失败: {e}", path.display())))?;
    Ok(())
}

/// 读全部记录。
///
/// 容错口径：文件不存在 → 空列表；空行、以及被截断的尾行（崩溃中断）→ 跳过，不抛异常。
/// 日志不是权威数据，一条坏行不该让调用方整块失败。
pub fn read_changes(path: &Path) -> Vec<ChangeRecord> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| ChangeRecord::from_json_line(l).ok())
        .collect()
}

/// 最后一条记录（一致性校验用，§6.2 第 6 步）。
pub fn last_change(path: &Path) -> Option<ChangeRecord> {
    read_changes(path).pop()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::atomic::content_hash;

    #[test]
    fn store_change_record_line_is_deterministic() {
        let a = ChangeRecord::new(12, content_hash(b"hello\n"));
        let b = ChangeRecord::new(12, content_hash(b"hello\n"));
        assert_eq!(a.to_json_line(), b.to_json_line());
        assert_eq!(ChangeRecord::from_json_line(a.to_json_line().trim()).unwrap(), a);
        assert!(a.to_json_line().ends_with('\n'));
        assert!(!a.to_json_line().contains("time"));
    }

    #[test]
    fn store_changes_tolerate_truncated_tail() {
        let mut dir = std::env::temp_dir();
        dir.push(format!("onto-store-changes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("changes.jsonl");

        append_change(&path, &ChangeRecord::new(3, "fnv1a64:0000000000000001")).unwrap();
        append_change(&path, &ChangeRecord::new(4, "fnv1a64:0000000000000002")).unwrap();
        // 模拟崩溃：末尾半行
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"format\":1,\"byt").unwrap();
        drop(f);

        let all = read_changes(&path);
        assert_eq!(all.len(), 2, "截断尾行应被跳过而不是抛错");
        assert_eq!(last_change(&path).unwrap().bytes, 4);
        assert_eq!(read_changes(&dir.join("missing.jsonl")).len(), 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
