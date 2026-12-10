//! `onto spec`（03-接口与命令.md §2.1、§八）：语言参考与诊断码的**机器可读来源**。
//!
//! 03 §八：`onto spec --json` 是语言与诊断码的机器可读来源 —— "码表与实现一致"
//! 的机读准绳。因此这里有两条硬约定：
//!
//! 1. **码表不手抄**：直接从 [`onto_core::diagnostics::table`] 取（与 §4 一一对应的
//!    静态注册表），本模块只负责把它序列化成 JSON，绝不另写一份码字面量。
//! 2. **语言速览照 03 §6 抄**：关键字 / 类型 / 注解 / 约束谓词四张表，顺序与文档一致
//!    （固定数组，不用哈希容器 ⇒ 同一输入两次运行字节相同，R4）。

use serde_json::{json, Value};

use onto_core::diagnostics::{self, Family};

/// 语言参考的格式版本（与 `--version` 的 `model_format` 同源，03 §八）。
pub const LANGUAGE_VERSION: &str = "0.1";

/// 03 §6.1：声明关键字。
const KEYWORDS: &[(&str, &str)] = &[
    ("namespace", "声明命名空间与 IRI 前缀"),
    ("import", "导入其他模型文件"),
    ("enum", "枚举值集合"),
    ("type", "实体或概念类型"),
    ("relation", "关系类型与两端基数"),
    ("constraint", "约束定义"),
    ("entity", "实体实例"),
    ("assert", "断言与证据关联"),
];

/// 03 §6.2：原始类型与容器。
const PRIMITIVES: &[&str] = &[
    "string",
    "int",
    "decimal",
    "bool",
    "date",
    "datetime",
    "duration",
    "enum",
    "ref",
    "list<T>",
    "json",
];

/// 03 §6.2：字段后缀。
const FIELD_SUFFIXES: &[(&str, &str)] = &[
    ("!", "必填"),
    ("?", "可选"),
    ("（无后缀）", "按类型默认；v1 默认必填"),
];

/// 03 §6.3：注解。
const ANNOTATIONS: &[(&str, &str, &str)] = &[
    ("@key", "字段", "作为稳定标识的一部分"),
    ("@id", "实体", "显式指定标识"),
    ("@unit(\"kW\")", "字段", "数值单位"),
    ("@deprecated(\"...\")", "类型/字段", "标记弃用与替代说明"),
    ("@evidence(E-001)", "实体/关系/断言", "关联证据"),
    ("@status(\"verified\")", "断言", "验证状态"),
];

/// 03 §6.4：约束谓词。
const CONSTRAINT_PREDICATES: &[(&str, &str)] = &[
    ("require", "require station"),
    ("unique", "unique sn"),
    ("range", "range level 1 4"),
    ("enum", "enum kind { INVERTER, METER }"),
    ("regex", "regex code \"^[A-Z]{2}-[0-9]{3}$\""),
    ("acyclic", "acyclic located_at"),
    ("disjoint", "disjoint Station Device"),
    ("cardinality", "cardinality located_at 1..1 0..*"),
    ("no_overlap", "no_overlap valid_interval"),
];

/// `onto spec --json` 的 `data` 对象。
///
/// 结构（03 §3.1：「`data` 的结构由命令决定」）：
/// - `spec_version`：本结构的版本；
/// - `model_format`：模型格式版本（与 `--version` 一致）；
/// - `language`：03 §6 的语言速览摘要（关键字 / 类型 / 后缀 / 注解 / 约束谓词）；
/// - `codes`：03 §4 全表 + 18 个固定族（`02 §14.1`）。
pub fn data() -> Value {
    json!({
        "spec_version": "1",
        "model_format": LANGUAGE_VERSION,
        "language": {
            "keywords": KEYWORDS
                .iter()
                .map(|(keyword, purpose)| json!({ "keyword": keyword, "purpose": purpose }))
                .collect::<Vec<_>>(),
            "primitives": PRIMITIVES,
            "field_suffixes": FIELD_SUFFIXES
                .iter()
                .map(|(suffix, meaning)| json!({ "suffix": suffix, "meaning": meaning }))
                .collect::<Vec<_>>(),
            "annotations": ANNOTATIONS
                .iter()
                .map(|(annotation, scope, description)| json!({
                    "annotation": annotation,
                    "scope": scope,
                    "description": description,
                }))
                .collect::<Vec<_>>(),
            "constraint_predicates": CONSTRAINT_PREDICATES
                .iter()
                .map(|(predicate, example)| json!({ "predicate": predicate, "example": example }))
                .collect::<Vec<_>>(),
        },
        "codes": {
            "families": Family::ALL
                .iter()
                .map(|family| family.as_str())
                .collect::<Vec<_>>(),
            "table": diagnostics::table()
                .iter()
                .map(|entry| json!({
                    "code": entry.code,
                    "family": entry.family.as_str(),
                    "default_severity": entry.default_severity.as_str(),
                    "meaning": entry.meaning,
                    "trigger": entry.trigger,
                    "acs": entry.acs,
                }))
                .collect::<Vec<_>>(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_covers_every_registered_code_and_all_18_families() {
        let data = data();
        let table = data["codes"]["table"].as_array().unwrap();
        // 03 §4 全表：26 条（v0.1.3 起新增 ONTO-LINT-009），每条都是 registry 的同一份（不手抄）
        assert_eq!(table.len(), diagnostics::table().len());
        assert_eq!(table.len(), 26, "03 §4 码表有 26 条");
        assert_eq!(data["codes"]["families"].as_array().unwrap().len(), 18);
        for entry in diagnostics::table() {
            assert!(
                table.iter().any(|t| t["code"] == entry.code),
                "码表缺 {}",
                entry.code
            );
        }
        // 每条码的族都在 18 族内（02 §14.1）
        for entry in table {
            let family = entry["family"].as_str().unwrap();
            assert!(
                Family::ALL.iter().any(|f| f.as_str() == family),
                "族 {family} 不在 02 §14.1 的固定 18 个值内"
            );
        }
    }

    #[test]
    fn spec_is_byte_identical_across_calls() {
        let first = serde_json::to_string(&data()).unwrap();
        let second = serde_json::to_string(&data()).unwrap();
        assert_eq!(first, second, "同一输入两次输出必须逐字节相同");
    }
}
