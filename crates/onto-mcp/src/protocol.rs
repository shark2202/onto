//! JSON-RPC 2.0 帧与 MCP 方法名（stdio 传输）。
//!
//! 传输形态：**每行一个 JSON 对象**（MCP stdio 的换行分隔约定），不写长度前缀。
//! 所以 stdout 上只允许出现响应对象；任何人类可读文本都会破坏帧。日志一律走
//! `--log`（`src/log.rs`），stderr 只在启动期报用法错误。
//!
//! 错误分层（R4「不许静默丢」）：
//! - **帧层**坏了（不是 JSON / 不是对象 / 没有 method）→ JSON-RPC `error` 响应，
//!   进程继续服务（AC-12「非法输入不崩溃、不吐栈」）；
//! - **工具层**坏了（参数缺失、类型不对、路径越界、模型不合法）→ `tools/call` 的
//!   `result` 里带 03 §3.1 结构化信封 + `isError: true` + 一条 `ONTO-MCP-001` 等诊断，
//!   **不用** JSON-RPC error（那会让诊断结构消失，agent 拿不到 code/severity）。

use serde_json::{json, Value};

/// MCP 协议版本（服务端声明；客户端请求的版本不一致时按此值回应）。
pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// JSON-RPC 标准错误码。
pub mod rpc {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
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

/// 错误响应。
pub fn error_frame(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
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
}
