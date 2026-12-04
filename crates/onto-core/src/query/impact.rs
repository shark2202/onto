//! 影响分析（02 §8.1 `impact`，brief #184 DONE 2）。
//!
//! 提出一个问题：「把关系 R 的基数改成 X，会影响到什么？」答案是**算出来的**，
//! 不是猜的：把改动施加到 schema 的副本上，跑一遍内核既有的
//! [`check_cardinality`](crate::constraints::check_cardinality)，再把受影响的
//! 类型 / 关系 / 实体 / 断言按稳定 ID 列出来。
//!
//! 为什么不自己写一套「基数是否超限」的判断：同一现象只准一条 error 存活
//! （裁决 9 的口径）。影响分析里报的违规必须与 `onto validate` 报的**同一批**
//! `ONTO-CARD-001`，否则两处口径迟早漂移。
//!
//! 确定性（R5）：类型/关系/实体一律按字典序、断言按 `Assertion::sort_key` 升序，
//! 不写时间戳、不写绝对路径；同一输入两次 `to_json_bytes()` 字节相同（有用例断言）。

use serde_json::{json, Value};

use crate::api::{codes, Diagnostic, OntoError};
use crate::constraints::{check_cardinality, type_matches};
use crate::graph::Graph;
use crate::schema::Cardinality;

/// 受影响的一条断言（在报告里以对象形式出现，不靠解析自由文本）。
#[derive(Clone, Debug, PartialEq)]
pub struct AssertionRef {
    pub subject: String,
    pub predicate: String,
    pub value: Value,
}

impl AssertionRef {
    pub fn to_json(&self) -> Value {
        json!({
            "subject": self.subject,
            "predicate": self.predicate,
            "value": self.value,
        })
    }
}

/// 影响分析报告。
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactReport {
    /// 被改动的关系（限定名）。
    pub relation: String,
    /// 改动前的两端基数文本（`1..1` / `0..*`）。
    pub base_src: String,
    pub base_dst: String,
    /// 改动后的两端基数文本。
    pub new_src: String,
    pub new_dst: String,
    /// 受影响的类型（关系两端类型 + 它们的后代类型），按字典序。
    pub affected_types: Vec<String>,
    /// 受影响的关系定义（两端命中受影响类型），按字典序。
    pub affected_relations: Vec<String>,
    /// 受影响的具体实体，按字典序。
    pub affected_entities: Vec<String>,
    /// 受影响实体上的断言，按 `Assertion::sort_key` 升序。
    pub affected_assertions: Vec<AssertionRef>,
    /// 改动后实际会出现的违规（与 `onto validate` 同一批 `ONTO-CARD-001`）。
    pub violations: Vec<Diagnostic>,
    /// 是否破坏性（有违规）。
    pub breaking: bool,
}

impl ImpactReport {
    /// `data` 段（03 §3.1 信封里的 `data`）。
    pub fn to_json(&self) -> Value {
        let assertions: Vec<Value> = self
            .affected_assertions
            .iter()
            .map(AssertionRef::to_json)
            .collect();
        let violations: Vec<Value> = self.violations.iter().map(Diagnostic::to_json).collect();
        json!({
            "relation": self.relation,
            "base": { "src": self.base_src, "dst": self.base_dst },
            "new": { "src": self.new_src, "dst": self.new_dst },
            "breaking": self.breaking,
            "affected": {
                "types": self.affected_types,
                "relations": self.affected_relations,
                "entities": self.affected_entities,
                "assertions": assertions,
            },
            "violations": violations,
        })
    }

    /// 确定性字节（同一输入两次调用必然相同）。
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, OntoError> {
        serde_json::to_vec(&self.to_json())
            .map_err(|e| OntoError::internal(format!("影响分析报告序列化失败: {e}")))
    }

    /// 违规的诊断（供入口层并入信封 `diagnostics`；不静默丢，R4）。
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.violations.clone()
    }
}

/// 关系基数改动的**试算**：不修改任何输入，只给出报告。
///
/// - `relation`：关系名（短名按默认命名空间解析，限定名原样）；
/// - `src` / `dst`：新的两端基数文本（`1..1`、`0..*`）；`None` = 该端不变；
///   两端都为 `None` 视为「无改动」，报 `ONTO-QUERY-001`（不返回空报告冒充结论）。
pub fn impact_of_cardinality(
    graph: &Graph,
    relation: &str,
    src: Option<&str>,
    dst: Option<&str>,
) -> Result<ImpactReport, Diagnostic> {
    let schema = graph.schema();
    let def = schema.resolve_relation(relation).ok_or_else(|| {
        Diagnostic::error(
            codes::QUERY_001,
            format!("关系 `{relation}` 未声明，无法做影响分析"),
        )
        .with_hint("先声明 relation <名>: <源类型> -> <目标类型>，或修正关系名")
    })?;

    if src.is_none() && dst.is_none() {
        return Err(Diagnostic::error(
            codes::QUERY_001,
            format!("影响分析 `impact {relation}` 未给出任何新基数"),
        )
        .with_hint("至少给出一端的新基数，如 `src=1..1` 或 `dst=0..*`（02 §8.1）"));
    }

    let parse = |text: &str, key: &str| -> Result<Cardinality, Diagnostic> {
        Cardinality::parse(text).ok_or_else(|| {
            Diagnostic::error(
                codes::QUERY_001,
                format!("关系 {relation} 的新基数 `{text}`（{key}）不合法"),
            )
            .with_hint("基数形如 `1..1`、`0..*`，且 min 不得大于 max（02 §4.2）")
        })
    };

    let new_src = match src {
        Some(text) => parse(text, "src")?,
        None => def.src_card,
    };
    let new_dst = match dst {
        Some(text) => parse(text, "dst")?,
        None => def.dst_card,
    };

    // 改动施加在 schema 副本上：输入图一个字节都不动。
    let mut changed_schema = schema.clone();
    let mut changed_def = def.clone();
    changed_def.src_card = new_src;
    changed_def.dst_card = new_dst;
    changed_schema.add_relation(changed_def);

    // 受影响类型：两端类型 + 它们的全部后代（后代实例同样受基数约束）。
    let mut affected_types: Vec<String> = Vec::new();
    for type_def in schema.types() {
        if type_matches(schema, &type_def.id, &def.from_type)
            || type_matches(schema, &type_def.id, &def.to_type)
        {
            affected_types.push(type_def.id.clone());
        }
    }

    // 受影响关系：两端命中受影响类型的那些签名（含被改的这一条）。
    let mut affected_relations: Vec<String> = Vec::new();
    for relation_def in schema.relations() {
        if affected_types.iter().any(|t| t == &relation_def.from_type)
            || affected_types.iter().any(|t| t == &relation_def.to_type)
        {
            affected_relations.push(relation_def.id.clone());
        }
    }

    // 受影响实体：类型命中受影响类型的实例。
    let affected_set: std::collections::BTreeSet<&str> =
        affected_types.iter().map(String::as_str).collect();
    let mut affected_entities: Vec<String> = Vec::new();
    for entity_id in graph.entity_ids() {
        let Some(entity) = graph.entity(entity_id) else {
            continue;
        };
        if affected_set.contains(entity.type_name.as_str())
            // 实体可能用短名声明类型，这里按 schema 解析后再比一次。
            || schema
                .resolve_type(&entity.type_name)
                .is_some_and(|def| affected_set.contains(def.id.as_str()))
        {
            affected_entities.push(entity.id.clone());
        }
    }
    let entity_set: std::collections::BTreeSet<&str> =
        affected_entities.iter().map(String::as_str).collect();

    // 受影响断言：主体落在受影响实体上（`Graph::assertions` 已按 sort_key 升序）。
    let mut affected_assertions: Vec<AssertionRef> = Vec::new();
    for assertion in graph.assertions() {
        if entity_set.contains(assertion.subject.as_str()) {
            affected_assertions.push(AssertionRef {
                subject: assertion.subject.clone(),
                predicate: assertion.predicate.clone(),
                value: assertion.value.clone(),
            });
        }
    }

    // 违规：跑内核同一套基数检查（不另写一套口径）。
    let violations = check_cardinality(graph, &changed_schema);

    Ok(ImpactReport {
        relation: def.id.clone(),
        base_src: def.src_card.to_string(),
        base_dst: def.dst_card.to_string(),
        new_src: new_src.to_string(),
        new_dst: new_dst.to_string(),
        breaking: !violations.is_empty(),
        affected_types,
        affected_relations,
        affected_entities,
        affected_assertions,
        violations,
    })
}
