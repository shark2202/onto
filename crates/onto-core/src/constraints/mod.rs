//! constraints —— 约束求值（02-设计.md §5）。
//!
//! 本模块只做**检查**：消费 [`schema::Schema`] 与 [`graph::Graph`]，产出 [`Diagnostic`]，
//! 不修改任何结构（brief #46 的 LOCK 要求）。对外是两个自由函数：
//!
//! - [`check_schema`]：02 §5.2 阶段 2「schema 校验：类型、关系签名、约束定义自身合法」。
//! - [`check_graph`]：02 §5.2 阶段 3–5「实例校验 → 结构校验 → 时间校验」。
//!
//! 另有一个扩展入口 [`check_graph_with_properties`]：`Schema` 目前没有属性注册表
//! （`PropertyDef` 结构体存在但无容器持有，见板上 #57），类型声明驱动的
//! 必填 / 数据类型 / 枚举域 / 范围 / 字段唯一 检查需要调用方把属性定义传进来。
//! 等 `Schema` 补上注册表后，[`check_graph`] 只需改一行转发即全量生效。
//!
//! 三条硬约定：
//! 1. **聚合报告**：除解析失败外不遇错即停（02 §5.2），一次给全。
//! 2. **每条诊断都有定位**：`subject` / `span` / `hint` 至少一项（brief #46 的 DONE）。
//! 3. **确定性**：全部容器是 `BTreeMap` / `BTreeSet` / `Vec`，输出顺序只由阶段顺序 +
//!    稳定 ID 字典序决定；不用 `HashMap` 迭代序、不写时间戳、不写绝对路径、不用随机 ID。
//!
//! 闭世界语义（02 §5.3）：未满足的必填是错误、引用不存在的目标是错误；
//! 可选字段缺失是合法的「未知」，不推断。**「实例使用了类型未声明的属性」不在这里报**
//! —— 同一现象只准一条 error 存活，保留有 span 的前端 `ONTO-REF-001`（裁决 9）。

pub mod instance;
pub mod schema_check;
pub mod structure;
pub mod time;

#[cfg(test)]
mod tests;

use crate::api::{codes, Diagnostic, SourceSpan};
use crate::graph::Graph;
use crate::schema::{PropertyDef, Schema};

pub use instance::{
    check_constraint_predicates, check_constraint_predicates_with_properties, check_keys,
    check_properties,
};
pub use structure::{
    check_cardinality, check_cycles, check_disjoint, check_inverse_consistency, check_refs,
};
pub use time::{check_no_overlap, check_temporal};

/// 02 §5.2 阶段 2：schema 自身合法（类型、关系签名、约束定义）。
///
/// 严格按 02 §5.2 的「约束定义自身合法」口径：本函数只判**声明之间**的相容性，
/// 不看任何实例。
pub fn check_schema(schema: &Schema) -> Vec<Diagnostic> {
    schema_check::check(schema)
}

/// 02 §5.2 阶段 3–5：实例校验 → 结构校验 → 时间校验。
///
/// 本函数只用 `Schema` + `Graph` 里已有的信息；属性注册表驱动的检查请用
/// [`check_graph_with_properties`]。
pub fn check_graph(graph: &Graph, schema: &Schema) -> Vec<Diagnostic> {
    check_graph_with_properties(graph, schema, &[])
}

/// 同 [`check_graph`]，但额外接受属性定义（`PropertyDef`），用于类型声明驱动的
/// 必填 / 数据类型 / 枚举域 / 范围 / 字段唯一 检查。
///
/// `properties` 为空时行为与 [`check_graph`] 完全一致。传入的属性定义按
/// `owner_type` 沿继承链生效（子类型继承父类型属性）。
pub fn check_graph_with_properties(
    graph: &Graph,
    schema: &Schema,
    properties: &[PropertyDef],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    // ---- 阶段 3：实例校验（必填、类型、唯一、基数、引用完整性）----
    out.extend(check_properties(graph, schema, properties));
    out.extend(check_keys(graph, schema, properties));
    out.extend(check_constraint_predicates_with_properties(
        graph, schema, properties,
    ));
    out.extend(check_cardinality(graph, schema));
    out.extend(check_refs(graph));

    // ---- 阶段 4：结构校验（环、互斥、逆关系一致）----
    out.extend(check_cycles(graph, schema));
    out.extend(check_disjoint(graph, schema));
    out.extend(check_inverse_consistency(schema));

    // ---- 阶段 5：时间校验（起止倒置、区间不重叠）----
    out.extend(check_temporal(graph));
    out.extend(check_no_overlap(graph, schema));

    out
}

/// 构造一条带主体与提示的 error 级诊断。
pub fn diag(
    code: &str,
    subject: &str,
    message: impl Into<String>,
    hint: impl Into<String>,
) -> Diagnostic {
    Diagnostic::error(code, message)
        .with_subject(subject)
        .with_hint(hint)
}

/// 构造一条可带源位置的 error 级诊断。
pub fn diag_span(
    code: &str,
    subject: &str,
    span: Option<SourceSpan>,
    message: impl Into<String>,
    hint: impl Into<String>,
) -> Diagnostic {
    let mut diagnostic = diag(code, subject, message, hint);
    if let Some(span) = span {
        diagnostic = diagnostic.with_span(span);
    }
    diagnostic
}

/// 构造一条「已知有损」诊断（R3：丢弃必报）。
pub fn diag_known_loss(
    code: &str,
    subject: &str,
    message: impl Into<String>,
    hint: impl Into<String>,
) -> Diagnostic {
    Diagnostic::warning(code, message)
        .with_subject(subject)
        .with_hint(hint)
}

/// 类型自身 + 全部祖先的限定名，按「自身、父、祖父……」顺序；深度上限防御环。
pub fn type_chain(schema: &Schema, type_id: &str) -> Vec<String> {
    const MAX_DEPTH: usize = 32;
    let mut chain = Vec::new();
    let mut current = Some(type_id.to_owned());
    while let Some(id) = current {
        if chain.len() >= MAX_DEPTH || chain.contains(&id) {
            break;
        }
        let Some(def) = schema.resolve_type(&id) else {
            break;
        };
        chain.push(def.id.clone());
        current = def.parent.clone();
    }
    if chain.is_empty() {
        chain.push(type_id.to_owned());
    }
    chain
}

/// 实体类型是否命中目标类型（自身或其后代）。
pub fn type_matches(schema: &Schema, type_id: &str, target: &str) -> bool {
    let target = schema.qualify(target);
    type_chain(schema, type_id).iter().any(|id| id == &target)
}

/// 把值的数值形态取出来（十进制以文本承载，02 §3.3）。
pub fn value_as_number(value: &serde_json::Value) -> Option<f64> {
    match value {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// 值的稳定文本形态；用于唯一的键比较（不依赖 `HashMap` 的 Debug 顺序）。
pub fn value_repr(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => format!("s:{s}"),
        other => format!("j:{other}"),
    }
}

/// `INT 型` 等诊断里用的小工具：属性值的实际类型名。
pub fn value_kind(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

#[allow(dead_code)]
fn _assert_codes_are_from_api_table() {
    // 编译期提醒：本模块只用 03 §4 已列的码（R2）。新增码必须先上板裁决。
    let _ = (
        codes::TYPE_001,
        codes::CARD_001,
        codes::REF_001,
        codes::CYCLE_001,
        codes::KEY_001,
        codes::TIME_001,
    );
}
