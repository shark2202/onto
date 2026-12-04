//! `--log <path>` 的 JSONL 运行日志（01-需求.md N-05、02 §12.2）。
//!
//! 每行一个 JSON 对象，一行一条调用记录。字段固定；键序由 `serde_json::Map`
//! （BTreeMap）给出，即**字典序** ⇒ 同一条记录两次序列化字节相同：
//!
//! ```text
//! {"codes":[],"command":"tools/call","diagnostics":0,"dropped":0,
//!  "duration_us":812,"ok":true,"seq":1,"tool":"eval","trace_id":"trace-000001"}
//! ```
//!
//! N-05 要求「记录命令、耗时、诊断计数、trace_id；**不记录模型正文**」，所以：
//! - `command` = JSON-RPC 方法名，`tool` = 工具名（仅 `tools/call` 有）；
//! - `codes` 只放诊断码（不放 message，message 里可能含模型片段/路径）；
//! - `duration_us` 是**唯一**不确定字段。确定性边界因此写清：**stdout 逐字节确定，
//!   日志含耗时因而不是逐字节确定**（AC-12 与 R5 判的是 stdout 与产物，不是日志）。
//!
//! 日志写失败不改变调用结果（只是一条副作用），但也不静默：`stderr` 报一行，
//! 且 `log_error` 会在下一次成功写入时被记为 `dropped` 计数（不吞掉这件事本身）。

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::json;

use onto_core::api::{Diagnostic, OntoError};

/// 一次调用的计时器 + 日志出口。
pub struct RunLog {
    path: Option<PathBuf>,
    /// 已尝试写入的记录数（含失败），用作 `seq` 与 `trace_id` 的自增源。
    seq: u64,
    /// 写失败被丢弃的记录数（出现在后续成功记录里，不静默）。
    dropped: u64,
    started: Instant,
}

impl RunLog {
    /// `path` 为 `None` 时是空日志（只计时，不落盘）。路径由调用方（沙箱）解析好。
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            seq: 0,
            dropped: 0,
            started: Instant::now(),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// 追加一条记录。返回 `Err` 只用于让调用方决定是否上 stderr（不改变调用结果）。
    pub fn record(
        &mut self,
        command: &str,
        tool: Option<&str>,
        diagnostics: &[Diagnostic],
        ok: bool,
    ) -> Result<(), OntoError> {
        self.seq += 1;
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        let duration_us = self.started.elapsed().as_micros() as u64;
        self.started = Instant::now();
        let codes: Vec<&str> = diagnostics.iter().map(|d| d.code.as_str()).collect();
        let record = json!({
            "seq": self.seq,
            "trace_id": format!("trace-{:06}", self.seq),
            "command": command,
            "tool": tool,
            "ok": ok,
            "codes": codes,
            "diagnostics": diagnostics.len(),
            "duration_us": duration_us,
            "dropped": self.dropped,
        });
        let mut line = serde_json::to_vec(&record)
            .map_err(|e| OntoError::internal(format!("日志记录序列化失败: {e}")))?;
        line.push(b'\n');
        match append(&path, &line) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.dropped += 1;
                Err(error)
            }
        }
    }
}

fn append(path: &Path, line: &[u8]) -> Result<(), OntoError> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)
                .map_err(|e| OntoError::io(format!("创建日志目录失败: {e}")))?;
        }
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| OntoError::io(format!("打开日志文件失败: {e}")))?;
    file.write_all(line)
        .map_err(|e| OntoError::io(format!("写日志失败: {e}")))?;
    file.flush()
        .map_err(|e| OntoError::io(format!("刷新日志失败: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use onto_core::api::codes;

    #[test]
    fn writes_one_json_object_per_line_without_model_text() {
        use serde_json::Value;
        let mut path = std::env::temp_dir();
        path.push(format!("onto-mcp-log-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut log = RunLog::new(Some(path.clone()));
        let diagnostics = vec![Diagnostic::error(codes::MCP_001, "参数不合法")];
        log.record("tools/call", Some("eval"), &diagnostics, false)
            .unwrap();
        log.record("tools/list", None, &[], true).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let first: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(first["seq"], json!(1));
        assert_eq!(first["trace_id"], json!("trace-000001"));
        assert_eq!(first["command"], json!("tools/call"));
        assert_eq!(first["tool"], json!("eval"));
        assert_eq!(first["ok"], json!(false));
        assert_eq!(first["codes"], json!(["ONTO-MCP-001"]));
        assert_eq!(first["diagnostics"], json!(1));
        assert!(first["duration_us"].is_u64());
        // 不记录 message（可能含模型正文）
        assert!(!text.contains("参数不合法"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn disabled_log_is_a_no_op() {
        let mut log = RunLog::new(None);
        assert!(log.record("ping", None, &[], true).is_ok());
        assert!(log.path().is_none());
    }
}
