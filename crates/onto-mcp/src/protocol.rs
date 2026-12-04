//! JSON-RPC 2.0 帧与 MCP 方法名（stdio 传输）。
//!
//! 传输形态：**每行一个 JSON 对象**（MCP stdio 的换行分隔约定），不写长度前缀。
//! 所以 stdout 上只允许出现响应对象；任何人类可读文本都会破坏帧。日志一律走
//! `--log`（`src/log.rs`），stderr 只在启动期报用法错误。
//!
//! 错误分层（R4「不许静默丢」）。分界不是「帧层 / 工具层」，而是**调用有没有被执行**：
//!
//! - **参数不合法或协议错误**（不是 JSON / 不是对象 / 没有 method / 未知方法 / 未知工具 /
//!   参数缺失或类型不对）→ 调用**没有执行**，按 JSON-RPC 2.0 归 `error` 成员，
//!   `error.code` 用标准码，`error.data.code` = 03 §4 的 `ONTO-MCP-001`；
//! - **工具执行失败**（路径越界 `ONTO-SEC-001`、模型不合法、`ONTO-IO-001`、
//!   `ONTO-LIMIT-001`、`ONTO-STORE-001` …）→ 调用**执行了**，`tools/call` 的 `result`
//!   里带 03 §3.1 结构化信封 + `isError: true`。
//!
//! 两条都**保留诊断结构**：03 §5.6「所有错误返回 `diagnostics`，不抛裸异常」在两种形态下
//! 都成立 —— `error.data` 就是完整信封（`ok`/`diagnostics`/`meta`），客户端不必解析
//! 自由文本就能拿到 code/severity/hint。这不是把错误降级成 JSON-RPC 裸码，而是把
//! **协议层**错误放到协议层该在的位置（03 §4 对 `ONTO-MCP-001` 的定义正是「工具参数不合法
//! 或协议错误」）。

use onto_core::api::{codes, Diagnostic, Envelope};
use serde_json::{json, Value};

/// MCP 协议版本（服务端声明；客户端请求的版本不一致时按此值回应）。
pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// JSON-RPC 标准错误码。
pub mod rpc {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    /// 参数不合法（`tools/call` 的 `name`/`arguments` 缺失或类型不对）。
    pub const INVALID_PARAMS: i64 = -32602;
}

/// 一帧请求。
#[derive(Clone, Debug)]
pub struct Request {
    /// 通知（没有 `id`）不产生响应。
    pub id: Option<Value>,
    pub method: String,
    pub params: Value,
}

/// 解析一行。`Err` 里已带上要回给客户端的 JSON-RPC 错误响应。
pub fn parse_frame(line: &str) -> Result<Request, Value> {
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => {
            return Err(error_frame(
                Value::Null,
                rpc::PARSE_ERROR,
                &format!("请求不是合法 JSON: {error}"),
            ))
        }
    };
    let Some(object) = value.as_object() else {
        return Err(error_frame(
            Value::Null,
            rpc::INVALID_REQUEST,
            "请求必须是 JSON 对象",
        ));
    };
    let id = object.get("id").cloned().filter(|v| !v.is_null());
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        // 有 id 才会回错误：纯响应的通知（无 id 也无 method）不回，避免死循环。
        return match &id {
            Some(id) => Err(error_frame(
                id.clone(),
                rpc::INVALID_REQUEST,
                "请求缺少 `method` 字符串",
            )),
            None => Err(Value::Null),
        };
    };
    Ok(Request {
        id,
        method: method.to_string(),
        params: object.get("params").cloned().unwrap_or(Value::Null),
    })
}

/// 成功响应。
pub fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// 错误响应：`error.data` 里带 03 §3.1 结构化信封（含 `ONTO-MCP-001`）。
///
/// 帧层错误（`-32700`/`-32600`/`-32601`）也走这里：它们同样是「调用没被执行」，
/// 而 03 §4 的 `ONTO-MCP-001` 语义就是「工具参数不合法**或协议错误**」。
pub fn error_frame(id: Value, code: i64, message: &str) -> Value {
    let envelope = Envelope::error(Diagnostic::error(codes::MCP_001, message));
    error_frame_envelope(id, code, message, &envelope)
}

/// 错误响应（信封由调用方给：`tools/call` 的参数层失败已有更具体的诊断文案/hint）。
///
/// `error.data.code` 单独冗余一份 `ONTO-MCP-001`：只认 JSON-RPC 标准错误码的客户端
/// 也能在不解 `diagnostics` 数组的情况下取到 03 §4 的码位。
pub fn error_frame_envelope(id: Value, code: i64, message: &str, envelope: &Envelope) -> Value {
    let mut data = envelope.to_json();
    if let Some(object) = data.as_object_mut() {
        object.insert("code".to_string(), Value::String(codes::MCP_001.to_string()));
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message, "data": data },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_request_and_notification() {
        let request = parse_frame(r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#).unwrap();
        assert_eq!(request.id, Some(json!(7)));
        assert_eq!(request.method, "tools/list");

        let note =
            parse_frame(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap();
        assert_eq!(note.id, None);
    }

    #[test]
    fn bad_json_and_bad_shape_are_layer_errors_not_panics() {
        let error = parse_frame("{not json").unwrap_err();
        assert_eq!(error["error"]["code"], json!(rpc::PARSE_ERROR));

        let error = parse_frame("[1,2,3]").unwrap_err();
        assert_eq!(error["error"]["code"], json!(rpc::INVALID_REQUEST));

        let error = parse_frame(r#"{"jsonrpc":"2.0","id":3}"#).unwrap_err();
        assert_eq!(error["error"]["code"], json!(rpc::INVALID_REQUEST));
        assert_eq!(error["id"], json!(3));
    }

    /// 帧层错误也必须带 03 §4 的协议层码与结构化诊断（03 §5.6：不抛裸异常）。
    /// 否则客户端只能拿到一个 `-32700`，不知道这是哪一族错误。
    #[test]
    fn every_error_frame_carries_the_mcp_code_and_a_diagnostic() {
        let frames = [
            parse_frame("{not json").unwrap_err(),
            parse_frame("[1,2,3]").unwrap_err(),
            parse_frame(r#"{"jsonrpc":"2.0","id":3}"#).unwrap_err(),
            error_frame(json!(4), rpc::METHOD_NOT_FOUND, "不支持的方法 `resources/list`"),
        ];
        for frame in &frames {
            assert!(frame.get("result").is_none(), "错误帧不得带 result: {frame}");
            assert_eq!(frame["error"]["data"]["code"], json!(codes::MCP_001), "{frame}");
            let diagnostics = frame["error"]["data"]["diagnostics"]
                .as_array()
                .unwrap_or_else(|| panic!("必须带结构化诊断: {frame}"));
            assert_eq!(diagnostics.len(), 1, "{frame}");
            assert_eq!(diagnostics[0]["code"], json!(codes::MCP_001));
            assert_eq!(diagnostics[0]["severity"], json!("error"));
            assert!(
                diagnostics[0]["message"].as_str().is_some_and(|m| !m.trim().is_empty()),
                "诊断必须有可读说明: {frame}"
            );
            assert_eq!(frame["error"]["data"]["ok"], json!(false), "{frame}");
        }
    }
}
