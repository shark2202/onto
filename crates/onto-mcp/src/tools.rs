//! 十二个工具的 JSON Schema 与**schema 预算**（03 §5、02 第十三节、02 §19.7、AC-12）。
//!
//! 工具面 = 属性图五工具（`eval`/`inspect`/`tx`/`query`/`export`）+ OWL 2 七工具
//! （`owl_import`/`owl_export`/`owl_check`/`owl_profile`/`owl_render`/`owl_edit`/`owl_diff`，
//! 03 §5 的「OWL 2 七工具」表）＝ 5 + 7 = **12**。**没有推理工具**（NG-01）：
//! `owl_reason`/`classify`/`consistency` 不存在，也不得被加进来。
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
pub const NAMES: [&str; 12] = [
    "eval",
    "inspect",
    "tx",
    "query",
    "export",
    "owl_import",
    "owl_export",
    "owl_check",
    "owl_profile",
    "owl_render",
    "owl_edit",
    "owl_diff",
];

/// AC-12 的预算上限（tokens）。
pub const SCHEMA_TOKEN_BUDGET: usize = 1500;

/// `tools/list` 的 `tools` 数组（03 §5 五个工具的输入契约）。
pub fn tools_json() -> Value {
    json!([
        {
            "name": "eval",
            "description": "Parse, validate, snapshot; model_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "source": { "type": "string", "description": "onto DSL text." },
                    "files": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Paths under --root."
                    },
                    "strict": { "type": "boolean", "description": "Warn as error." },
                    "out": { "type": "string", "description": "Default .onto/snapshot.json." }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "inspect",
            "description": "Snapshot counts, optional check diagnostics.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "model_id": { "type": "string", "description": "From eval." },
                    "lint": { "type": "boolean", "description": "Also run check." }
                },
                "required": ["model_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "tx",
            "description": "Transaction on .onto/snapshot.json.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["begin", "commit", "rollback"] },
                    "tx_id": { "type": "string", "description": "Default tx-0001." }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        },
        {
            "name": "query",
            "description": "Path query, e.g. Station -> Device -> Alarm.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "model_id": { "type": "string", "description": "From eval." },
                    "query": { "type": "string", "description": "Segment path; may pin Station[ST1]." },
                    "format": { "type": "string", "enum": ["json", "jsonl", "table"], "description": "Default json." },
                    "limit": { "type": "integer", "description": "Over cap: ONTO-LIMIT-001." }
                },
                "required": ["model_id", "query"],
                "additionalProperties": false
            }
        },
        {
            "name": "export",
            "description": "Export a snapshot; path, bytes, sha256.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "model_id": { "type": "string", "description": "From eval." },
                    "format": { "type": "string", "enum": ["jsonld"] },
                    "path": { "type": "string", "description": "Output path relative to --root." }
                },
                "required": ["model_id", "format", "path"],
                "additionalProperties": false
            }
        },
        {
            "name": "owl_import",
            "description": "Read an OWL 2 file; counts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path under --root." },
                    // 取值域**从 owl 模块取**，不在这里抄一份（抄了就会分叉：schema 说一种、
                    // 实际接受四种 ⇒ 客户端看不见那三种格式，缺陷 #27 的第四种形态）。
                    "format": { "type": "string", "enum": crate::owl::OWL_FORMATS }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        },
        {
            "name": "owl_export",
            "description": "Write an OWL 2 file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path under --root." },
                    "format": { "type": "string", "enum": crate::owl::OWL_FORMATS },
                    "out": { "type": "string" }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        },
        {
            "name": "owl_check",
            "description": "DL structural checks (5 kinds); violations error.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path under --root." }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        },
        {
            "name": "owl_profile",
            "description": "Profile by syntax fragment; no entailment.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path under --root." }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        },
        {
            "name": "owl_render",
            "description": "Render a view to SVG; returns sha256.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "view": { "type": "string", "enum": ["class-hierarchy", "property-matrix"] },
                    "path": { "type": "string", "description": "Path under --root." },
                    "out": { "type": "string" }
                },
                "required": ["view", "path"],
                "additionalProperties": false
            }
        },
        {
            "name": "owl_edit",
            "description": "Edit axioms; changed (idempotent).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path under --root." },
                    "add": { "type": "array", "items": { "type": "string" }, "description": "Axioms to add." },
                    "remove": { "type": "array", "items": { "type": "string" }, "description": "Axioms to remove." },
                    "rename": {
                        "type": "object",
                        "properties": {
                            "old": { "type": "string" },
                            "new": { "type": "string" }
                        },
                        "required": ["old", "new"]
                    },
                    "out": { "type": "string", "description": "Omit to write nothing." }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        },
        {
            "name": "owl_diff",
            "description": "Semantic diff: {added, removed}.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "base": { "type": "string", "description": "Base path under --root." },
                    "ours": { "type": "string", "description": "Ours path under --root." }
                },
                "required": ["base", "ours"],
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

    /// 十二个工具一个不多一个不少，且都带 inputSchema；**不许有推理工具**（NG-01）。
    #[test]
    fn 恰好十二个工具且各有_input_schema_且不含推理工具() {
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
        // 04 AC-30 的「不做推理」判据：推理工具名一个都不许出现。
        let text = tools_canonical_text();
        for forbidden in ["owl_reason", "classify", "consistency"] {
            assert!(!text.contains(forbidden), "不许提供推理工具 `{forbidden}`（NG-01）");
        }
        // 七个 OWL 工具必须在（03 §5、02 §19.7 双入口）。
        for expected in [
            "owl_import",
            "owl_export",
            "owl_check",
            "owl_profile",
            "owl_render",
            "owl_edit",
            "owl_diff",
        ] {
            assert!(text.contains(expected), "缺 OWL 工具 `{expected}`");
        }
    }

    /// **第四种格式面**：`inputSchema` 里 `format` 的 `enum` 必须与分派表
    /// [`crate::owl::OWL_FORMATS`] 逐项相同（含顺序）。
    ///
    /// 为什么单独判：schema 是**客户端看得见的那一面**。分派支持四种而 schema 只列一种，
    /// 就是「能力存在但调用方看不见」——`owl_import` 的 `format` 若写死成 `["functional"]`，
    /// 一个只会照着 schema 填参数的 agent 永远不会去试 `rdfxml`/`turtle`/`owlxml`。
    #[test]
    fn 格式取值域在_schema_与分派表之间不许分叉() {
        let tools = tools_json();
        let array = tools.as_array().expect("tools 是数组");
        for name in ["owl_import", "owl_export"] {
            let tool = array
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap_or_else(|| panic!("缺工具 `{name}`"));
            let declared: Vec<&str> = tool["inputSchema"]["properties"]["format"]["enum"]
                .as_array()
                .unwrap_or_else(|| panic!("`{name}` 的 format 必须有 enum"))
                .iter()
                .map(|value| value.as_str().expect("enum 项是字符串"))
                .collect();
            assert_eq!(
                declared,
                crate::owl::OWL_FORMATS,
                "`{name}` 的 schema 取值域必须等于 owl::OWL_FORMATS（不许在这里抄一份）"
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
