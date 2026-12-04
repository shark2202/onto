//! JSON-RPC/MCP 层：方法分发 + stdio 循环（03 §5、02 第十三节）。
//!
//! 支持的方法只有四个（MCP 的最小面）：
//!
//! | 方法 | 说明 |
//! |---|---|
//! | `initialize` | 返回协议版本、`tools` 能力、`serverInfo`，并在 `_meta.schema_tokens` 里贴 AC-12 的 schema 预算计数 |
//! | `notifications/initialized` | 通知，不回包 |
//! | `tools/list` | 五个工具的 JSON Schema（`src/tools.rs`） |
//! | `tools/call` | 调一个工具，结果 = 03 §3.1 结构化信封 |
//! | `ping` | 空回包 |
//!
//! 不实现 `resources/*`、`prompts/*`、`sampling`、网络传输：02 §13 明写「stdio，不监听网络，
//! 工具面控制在五个」。未实现的方法按 JSON-RPC `-32601` 回，不假装成功。

use std::io::{BufRead, Write};

use serde_json::{json, Value};

use onto_core::api::{codes, Diagnostic, Envelope, OntoError};

use crate::log::RunLog;
use crate::protocol::{self, rpc, Request, PROTOCOL_VERSION};
use crate::session::Session;
use crate::tools;

/// 一个 MCP 服务实例（会话 + 日志）。
pub struct Server {
    session: Session,
    log: RunLog,
}

impl Server {
    pub fn new(root: Option<&str>, log_path: Option<std::path::PathBuf>) -> Result<Self, OntoError> {
        Ok(Self {
            session: Session::new(root)?,
            log: RunLog::new(log_path),
        })
    }

    /// 日志写失败的去处（`stderr` 是唯一允许的人类可读出口）。
    pub fn log_path(&self) -> Option<&std::path::Path> {
        self.log.path()
    }

    /// 处理一帧。返回 `None` = 通知，不应答。
    pub fn handle_frame(&mut self, frame: Request) -> Option<Value> {
        let Some(id) = frame.id.clone() else {
            // 通知：不产生响应，也不进日志（否则 seq 会随客户端心跳漂移）。
            return None;
        };
        match frame.method.as_str() {
            "initialize" => {
                let result = json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "onto-mcp",
                        "version": env!("CARGO_PKG_VERSION"),
                        "model_format": "0.1",
                    },
                    // AC-12 的 schema 预算在这里可机读，不用读源码或数词。
                    "_meta": {
                        "schema_tokens": tools::schema_token_count(),
                        "schema_token_budget": tools::SCHEMA_TOKEN_BUDGET,
                    },
                });
                self.log.record("initialize", None, &[], true).ok();
                Some(protocol::success(id, result))
            }
            "ping" => {
                self.log.record("ping", None, &[], true).ok();
                Some(protocol::success(id, json!({})))
            }
            "tools/list" => {
                self.log.record("tools/list", None, &[], true).ok();
                Some(protocol::success(id, json!({ "tools": tools::tools_json() })))
            }
            "tools/call" => {
                let (envelope, tool) = self.call_tool(&frame.params);
                let ok = envelope.ok;
                if let Err(error) = self.log.record("tools/call", tool.as_deref(), &envelope.diagnostics, ok) {
                    eprintln!("onto-mcp: 日志写入失败（调用结果不受影响）: {error}");
                }
                Some(protocol::success(id, tool_result(&envelope)))
            }
            "notifications/initialized" | "shutdown" | "exit" => {
                self.log.record(&frame.method, None, &[], true).ok();
                Some(protocol::success(id, json!({})))
            }
            other => {
                self.log.record(other, None, &[], false).ok();
                Some(protocol::error_frame(
                    id,
                    rpc::METHOD_NOT_FOUND,
                    &format!("不支持的方法 `{other}`：initialize | ping | tools/list | tools/call"),
                ))
            }
        }
    }

    /// `tools/call`：参数层错误也走信封（03 §5.6「所有错误返回 diagnostics」）。
    fn call_tool(&mut self, params: &Value) -> (Envelope, Option<String>) {
        let object = match params.as_object() {
            Some(object) => object,
            None => {
                return (
                    Envelope::error(
                        Diagnostic::error(codes::MCP_001, "`tools/call` 缺 `params` 对象")
                            .with_hint("`{\"name\": \"eval\", \"arguments\": {...}}`"),
                    ),
                    None,
                )
            }
        };
        let tool = match object.get("name") {
            Some(Value::String(name)) => name.clone(),
            Some(other) => {
                return (
                    Envelope::error(Diagnostic::error(
                        codes::MCP_001,
                        format!("`name` 必须是字符串，实际是 {other}"),
                    )),
                    None,
                )
            }
            None => {
                return (
                    Envelope::error(
                        Diagnostic::error(codes::MCP_001, "缺 `name`")
                            .with_hint("见 `tools/list`"),
                    ),
                    None,
                )
            }
        };
        let arguments = object.get("arguments").cloned().unwrap_or(Value::Null);
        let envelope = match tool.as_str() {
            "eval" => self.session.eval(&arguments),
            "inspect" => self.session.inspect(&arguments),
            "tx" => self.session.tx(&arguments),
            "query" => self.session.query(&arguments),
            "export" => self.session.export(&arguments),
            other => Envelope::error(
                Diagnostic::error(codes::MCP_001, format!("未知工具 `{other}`"))
                    .with_hint(format!("可用工具：{}", tools::NAMES.join(", "))),
            ),
        };
        (envelope, Some(tool))
    }

    /// stdio 循环：读一行 → 处理 → 写一行。**任何**单帧错误都不终止循环。
    pub fn serve<R: BufRead, W: Write>(
        &mut self,
        mut reader: R,
        writer: &mut W,
    ) -> Result<(), OntoError> {
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader
                .read_line(&mut line)
                .map_err(|e| OntoError::io(format!("读 stdin 失败: {e}")))?;
            if read == 0 {
                return Ok(()); // EOF
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue; // 空行不是帧（MCP stdio 允许）
            }
            let response = match protocol::parse_frame(trimmed) {
                Ok(frame) => self.handle_frame(frame),
                Err(frame_error) => {
                    // 帧层错误：`Err(Value::Null)` 表示「没有 id 可回」，就不回。
                    if frame_error.is_null() {
                        None
                    } else {
                        self.log
                            .record("invalid-frame", None, &[], false)
                            .ok();
                        Some(frame_error)
                    }
                }
            };
            let Some(response) = response else { continue };
            let text = serde_json::to_string(&response)
                .map_err(|e| OntoError::internal(format!("响应序列化失败: {e}")))?;
            writer
                .write_all(text.as_bytes())
                .and_then(|()| writer.write_all(b"\n"))
                .and_then(|()| writer.flush())
                .map_err(|e| OntoError::io(format!("写 stdout 失败: {e}")))?;
        }
    }
}

/// 信封 → `tools/call` 的 `result`。
///
/// 同时给 `structuredContent`（机器读）与 `content[0].text`（只认文本的客户端），
/// 两者是**同一份** JSON 文本，不会漂移。`isError` 按信封 `ok` 取反。
fn tool_result(envelope: &Envelope) -> Value {
    let value = envelope.to_json();
    json!({
        "content": [{ "type": "text", "text": serde_json::to_string(&value).unwrap_or_default() }],
        "structuredContent": value,
        "isError": !envelope.ok,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn server(tag: &str) -> (Server, std::path::PathBuf) {
        let mut root = std::env::temp_dir();
        root.push(format!("onto-mcp-server-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let server = Server::new(Some(root.to_str().unwrap()), None).unwrap();
        (server, root)
    }

    #[test]
    fn initialize_reports_schema_budget_and_protocol() {
        let (mut server, root) = server("init");
        let frame = protocol::parse_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        )
        .unwrap();
        let response = server.handle_frame(frame).unwrap();
        assert_eq!(response["result"]["protocolVersion"], json!(PROTOCOL_VERSION));
        let tokens = response["result"]["_meta"]["schema_tokens"].as_u64().unwrap();
        assert!(tokens <= tools::SCHEMA_TOKEN_BUDGET as u64);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unknown_method_and_bad_frames_do_not_kill_the_loop() {
        let (mut server, root) = server("loop");
        let input = concat!(
            "{oops\n",
            "\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"resources/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n",
        );
        let mut output: Vec<u8> = Vec::new();
        server.serve(Cursor::new(input), &mut output).unwrap();
        let lines: Vec<&str> = std::str::from_utf8(&output).unwrap().trim().lines().collect();
        // 三帧有效响应：解析错误、未知方法、ping；通知不回包；空行忽略。
        assert_eq!(lines.len(), 3, "实际输出: {lines:?}");
        for line in &lines {
            let value: Value = serde_json::from_str(line).unwrap();
            assert_eq!(value["jsonrpc"], json!("2.0"));
        }
        assert_eq!(
            serde_json::from_str::<Value>(lines[0]).unwrap()["error"]["code"],
            json!(rpc::PARSE_ERROR)
        );
        assert_eq!(
            serde_json::from_str::<Value>(lines[1]).unwrap()["error"]["code"],
            json!(rpc::METHOD_NOT_FOUND)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_call_without_params_returns_structured_envelope() {
        let (mut server, root) = server("noparams");
        let frame = protocol::parse_frame(
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{}}"#,
        )
        .unwrap();
        let response = server.handle_frame(frame).unwrap();
        let result = &response["result"];
        assert_eq!(result["isError"], json!(true));
        let envelope = &result["structuredContent"];
        assert_eq!(envelope["ok"], json!(false));
        assert_eq!(envelope["diagnostics"][0]["code"], json!(codes::MCP_001));
        // content[0].text 与 structuredContent 是同一份 JSON
        let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(&text, envelope);
        let _ = std::fs::remove_dir_all(&root);
    }
}
