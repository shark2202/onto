//! 原子写入原语（02-设计.md §6.2）。
//!
//! 顺序固定：同目录临时文件 → `write_all` → `fsync` 文件 → `rename` 覆盖 → `fsync` 目录。
//! `rename` 之前任何一步失败都会删掉临时文件，现有快照字节不变；`rename` 本身在同一文件系统
//! 内是原子的，因此快照要么是旧字节、要么是新字节，不存在半截状态。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::api::OntoError;

/// 临时文件后缀。与目标同目录，保证 `rename` 不跨设备。
pub const TMP_SUFFIX: &str = ".tmp";

/// 目标文件的同目录临时路径：`snapshot.json` → `snapshot.json.tmp`。
pub fn tmp_path_for(target: &Path) -> PathBuf {
    let mut name = target
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(TMP_SUFFIX);
    match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.join(name),
        _ => PathBuf::from(name),
    }
}

/// 内容哈希：FNV-1a 64，输出 `fnv1a64:<16 位小写十六进制>`。
///
/// 非加密指纹，只用于一致性校验与变更检测（§6.2「以快照哈希校验一致性」）。
/// 之所以不是 sha256：v1 不引第三方依赖，且内核只用它判断「字节是否相同」。
pub fn content_hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a64:{h:016x}")
}

/// 原子替换 `target` 的内容。
///
/// 失败时返回 `ONTO-IO-001` / `ONTO-STORE-001`，**不改变** `target` 现有字节。
pub fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), OntoError> {
    if let Some(dir) = target.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir).map_err(|e| {
                OntoError::store(format!("无法创建目录 {}: {e}", dir.display()))
            })?;
        }
    }
    let tmp = tmp_path_for(target);
    // 走到这里说明持有单写者锁，残留 tmp 只可能来自上一次崩溃，先清掉。
    if tmp.exists() {
        let _ = fs::remove_file(&tmp);
    }
    let outcome = write_tmp(&tmp, bytes)
        .and_then(|()| {
            fs::rename(&tmp, target).map_err(|e| {
                OntoError::store(format!("原子替换 {} 失败: {e}", target.display()))
            })
        })
        .and_then(|()| sync_dir(target.parent()));
    if outcome.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    outcome
}

fn write_tmp(tmp: &Path, bytes: &[u8]) -> Result<(), OntoError> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)
        .map_err(|e| OntoError::store(format!("无法创建临时文件 {}: {e}", tmp.display())))?;
    f.write_all(bytes)
        .map_err(|e| OntoError::io(format!("写入临时文件 {} 失败: {e}", tmp.display())))?;
    f.sync_all()
        .map_err(|e| OntoError::io(format!("fsync 临时文件 {} 失败: {e}", tmp.display())))?;
    Ok(())
}

/// 目录 fsync：让 `rename` 本身也落盘。部分文件系统/平台不支持对目录 fsync，
/// 此时按尽力而为处理（内容页已由文件 fsync 保证）。
fn sync_dir(dir: Option<&Path>) -> Result<(), OntoError> {
    if let Some(d) = dir {
        if !d.as_os_str().is_empty() {
            if let Ok(f) = File::open(d) {
                let _ = f.sync_all();
            }
        }
    }
    Ok(())
}

/// 目录下所有残留临时文件，按文件名排序（确定性输出）。
pub fn stale_tmp_paths(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let is_tmp = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.ends_with(TMP_SUFFIX))
            .unwrap_or(false);
        if is_tmp {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// 启动时清理残留临时文件，返回被删掉的路径（排序后）。
///
/// 这些文件不是权威数据：`rename` 没完成就崩溃才会留下它们，快照本身仍然完整。
pub fn clean_stale_tmp(dir: &Path) -> Result<Vec<PathBuf>, OntoError> {
    let mut removed = Vec::new();
    for path in stale_tmp_paths(dir) {
        match fs::remove_file(&path) {
            Ok(()) => removed.push(path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(OntoError::io(format!(
                    "清理残留临时文件 {} 失败: {e}",
                    path.display()
                )))
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("onto-store-atomic-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).expect("mkdir");
        p
    }

    #[test]
    fn store_content_hash_is_deterministic_and_byte_sensitive() {
        let a = content_hash(b"format:1\n");
        assert_eq!(a, content_hash(b"format:1\n"));
        assert_ne!(a, content_hash(b"format:2\n"));
        assert!(a.starts_with("fnv1a64:"));
        // 空输入也给出稳定指纹
        assert_eq!(content_hash(b""), "fnv1a64:cbf29ce484222325");
    }

    #[test]
    fn store_atomic_write_replaces_and_leaves_no_tmp() {
        let dir = tmpdir("write");
        let target = dir.join("snapshot.json");
        atomic_write(&target, b"aaaa").expect("first write");
        assert_eq!(fs::read(&target).unwrap(), b"aaaa");
        atomic_write(&target, b"bbbb").expect("second write");
        assert_eq!(fs::read(&target).unwrap(), b"bbbb");
        assert!(stale_tmp_paths(&dir).is_empty(), "不应残留 .tmp");
        assert_eq!(clean_stale_tmp(&dir).unwrap().len(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_atomic_write_failure_keeps_old_bytes() {
        let dir = tmpdir("keep");
        let target = dir.join("snapshot.json");
        atomic_write(&target, b"old").expect("seed");
        // 目标路径被换成目录 → rename 必失败，旧内容（此刻在 .tmp 里）不得污染
        let blocked = dir.join("blocked.json");
        fs::create_dir_all(&blocked).unwrap();
        assert!(atomic_write(&blocked, b"x").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert!(
            stale_tmp_paths(&dir).is_empty(),
            "rename 失败必须回收自己的 .tmp"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
