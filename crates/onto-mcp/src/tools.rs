//! 五个工具的 JSON Schema 与**schema 预算**（03-接口与命令.md §5、02 第十三节、AC-12）。
//!
//! 预算判据（AC-12）：「工具 schema 总量不超过 1500 tokens」。token 数是分词器相关的量，
//! 为了让判据**可复跑、不随分词器版本漂移**，本模块把它定义成一条确定性的估算式：
//!
//! ```text
//! tokens ≈ max( ceil(utf8_bytes / 4), ascii_words + cjk_chars )
//! ```
//!
//! 取两侧的较大值：`bytes/4` 是英文（每 4 字节约 1 token）的经验上界，`words + cjk`
//! 覆盖中文/密集标点（JSON 的引号逗号会被 BPE 单独切）。两条都是**上界式**估计，
//! 所以「估算 ≤ 1500 ⇒ 真实 ≤ 1500 附近」；本模块留给预算的余量远大于估计误差
//! （实测值见 `tests/`：约 700）。
//!
//! 计数从 [`tools_json`] 的**规范序列化字节**算出，不手抄数字 —— 改一个描述就同步。

use serde_json::{json, Value};

/// 工具名（顺序固定：与 03 §5 的小节顺序一致，改序就改文档）。
pub const NAMES: [&str; 5] = ["eval", "inspect", "tx", "query", "export"];

/// AC-12 的预算上限（tokens）。
pub const SCHEMA_TOKEN_BUDGET: usize = 1500;

/// `tools/list` 的 `tools` 数组（03 §5 五个工具的输入契约）。
pub fn tools_json() -> Value {
    json!([
        {
            "name": "eval",
            "description": "Parse and validate an onto model, write the snapshot, return model_id and diagnostics.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "source": { "type": "string", "description": "onto DSL text." },
                    "files": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Model paths relative to --root."
                    },
                    "strict": { "type": "boolean", "description": "Escalate warnings to errors." },
                    "out": { "type": "string", "description": "Snapshot path; default .onto/snapshot.json." }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "inspect",
            "description": "Counts (types/entities/relations/assertions) and optional check diagnostics for a snapshot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "model_id": { "type": "string", "description": "model_id returned by eval." },
                    "lint": { "type": "boolean", "description": "Also run the check pipeline." }
                },
                "required": ["model_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "tx",
            "description": "Session transaction on .onto/snapshot.json: begin, commit or rollback. Uncommitted transactions roll back on exit.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["begin", "commit", "rollback"] },
                    "tx_id": { "type": "string", "description": "Transaction label; default tx-0001." }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        },
        {
            "name": "query",
            "description": "Path query over relations, e.g. Station -> Device -> Alarm. Rows are sorted by stable id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "model_id": { "type": "string", "description": "model_id returned by eval." },
                    "query": { "type": "string", "description": "Segment path; a segment may pin a key: Station[ST1]." },
                    "format": { "type": "string", "enum": ["json", "jsonl", "table"], "description": "Default json." },
                    "limit": { "type": "integer", "description": "Row cap; exceeding it reports ONTO-LIMIT-001 instead of truncating." }
                },
                "required": ["model_id", "query"],
                "additionalProperties": false
            }
        },
        {
            "name": "export",
            "description": "Export a snapshot to a file under --root; returns path, bytes and sha256.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "model_id": { "type": "string", "description": "model_id returned by eval." },
                    "format": { "type": "string", "enum": ["jsonld"] },
                    "path": { "type": "string", "description": "Output path relative to --root." }
                },
                "required": ["model_id", "format", "path"],
                "additionalProperties": false
            }
        }
    ])
}

/// token 估算（本模块文档里的确定性式子）。
pub fn estimate_tokens(text: &str) -> usize {
    let bytes = text.len();
    let by_bytes = bytes.div_ceil(4);
    let words = text.split_whitespace().count();
    let cjk = text.chars().filter(|c| is_cjk(*c)).count();
    by_bytes.max(words + cjk)
}

/// 五个工具 schema 的 token 总量。
pub fn schema_token_count() -> usize {
    estimate_tokens(&tools_canonical_text())
}

/// schema 的规范文本：`serde_json` 的紧凑序列化（键序由 `json!` 宏的插入序固定）。
pub fn tools_canonical_text() -> String {
    serde_json::to_string(&tools_json()).expect("工具 schema 只含可序列化字段")
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30ff      // 假名
        | 0x3400..=0x4dbf    // CJK 扩展 A
        | 0x4e00..=0x9fff    // CJK 基本区
        | 0xf900..=0xfaff    // 兼容表意
        | 0xff00..=0xffef    // 全角标点
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AC-12 的预算判据：**这是会被证红的门禁**，不是打印。
    #[test]
    fn schema_总预算不超过_1500_tokens() {
        let count = schema_token_count();
        assert!(
            count <= SCHEMA_TOKEN_BUDGET,
            "工具 schema 估算 {count} tokens，超过预算 {SCHEMA_TOKEN_BUDGET}；精简描述或删参数"
        );
        // 打印实际值，供交付时「贴计数」。
        println!("schema_tokens={count} (budget={SCHEMA_TOKEN_BUDGET})");
    }

    /// 五个工具一个不多一个不少，且都带 inputSchema。
    #[test]
    fn 恰好五个工具且各有_input_schema() {
        let tools = tools_json();
        let array = tools.as_array().expect("tools 是数组");
        assert_eq!(array.len(), NAMES.len());
        for (tool, expected) in array.iter().zip(NAMES) {
            assert_eq!(tool["name"], expected);
            assert!(tool["inputSchema"].is_object(), "{} 缺 inputSchema", expected);
            assert!(
                tool["description"].as_str().is_some_and(|d| !d.is_empty()),
                "{} 缺 description",
                expected
            );
        }
    }

    #[test]
    fn 估算式是确定且单调的() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(estimate_tokens("abcd"), 1);
        // 9 字节/4 = 3，words=1 + cjk=3 = 4 ⇒ 取大的 4
        assert_eq!(estimate_tokens("类型名"), 4);
        // 8 字节/4 = 2，words=2 + cjk=2 = 4 ⇒ 取大的 4
        assert_eq!(estimate_tokens("a 中文"), 4);
        let a = tools_canonical_text();
        let b = tools_canonical_text();
        assert_eq!(a, b, "同一函数两次输出必须相同");
    }
}
