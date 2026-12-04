//! 实例校验（02-设计.md §5.2 阶段 3：必填、类型、唯一、引用完整性里不碰结构的部分）。
//!
//! 三组检查：
//!
//! - [`check_properties`]：类型声明驱动的必填 / 数据类型 / 枚举域 / 范围。需要
//!   `PropertyDef`（`Schema` 尚无属性注册表，见板上 #57）。
//! - [`check_keys`]：键唯一（`ONTO-KEY-001`，03 §4「同一类型下键重复」）与
//!   `PropertyDef.unique` 字段唯一。
//! - [`check_constraint_predicates`]：`require` / `unique` / `range` / `enum` 四个谓词。
//!
//! 全部产出都带 `subject`（实体 id）+ `hint`，同一实体多条按声明/字典序稳定排列。
//!
//! 「实例使用了类型未声明的属性」**不在这里报**：同一现象只准一条 error 存活，保留有
//! span 的前端 `ONTO-REF-001`（03 §3.2，看板裁决 9 / #104）。此处的闭世界检查已删除，
//! 不再抢报 `ONTO-TYPE-001`。

use std::collections::BTreeMap;

use serde_json::Value;

use crate::api::{codes, Diagnostic};
use crate::graph::{Entity, Graph};
use crate::schema::{ConstraintKind, DataType, PropertyDef, Schema};

use super::{diag, type_chain, type_matches, value_as_number, value_kind, value_repr};

/// 属性值是否符合声明的数据类型（02 §3.3）。
pub fn datatype_accepts(datatype: &DataType, value: &Value) -> bool {
    match datatype {
        DataType::String => value.is_string(),
        DataType::Int => value.as_i64().is_some(),
        // 十进制以文本承载也可（02 §3.3：不参与二进制浮点比较）。
        DataType::Decimal => value.is_number() || value.as_str().is_some_and(is_decimal_text),
        DataType::Bool => value.is_boolean(),
        DataType::Date => value.as_str().is_some_and(is_date_text),
        DataType::DateTime => value.as_str().is_some_and(is_datetime_text),
        DataType::Duration => value.as_str().is_some_and(is_duration_text),
        DataType::Enum(_) => value.is_string(),
        DataType::Ref(_) => value.is_string(),
        DataType::List(inner) => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| datatype_accepts(inner, item))),
        DataType::Json => true,
    }
}

fn is_decimal_text(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.parse::<f64>().is_ok()
}

fn is_date_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && text[..4].bytes().all(|b| b.is_ascii_digit())
        && text[5..7].bytes().all(|b| b.is_ascii_digit())
        && text[8..10].bytes().all(|b| b.is_ascii_digit())
}

fn is_datetime_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 19
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b'T'
        && text[..4].bytes().all(|b| b.is_ascii_digit())
}

fn is_duration_text(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    body.starts_with('P') && body.len() > 1
}

/// 某个类型的属性定义（沿继承链，按 `(owner_type, name)` 稳定排序）。
fn declared_properties<'a>(
    schema: &Schema,
    properties: &'a [PropertyDef],
    type_id: &str,
) -> Vec<&'a PropertyDef> {
    let chain = type_chain(schema, type_id);
    let mut owned: Vec<&PropertyDef> = properties
        .iter()
        .filter(|prop| {
            let owner = schema.qualify(&prop.owner_type);
            chain.contains(&owner)
        })
        .collect();
    owned.sort_by(|a, b| {
        (a.owner_type.as_str(), a.name.as_str()).cmp(&(b.owner_type.as_str(), b.name.as_str()))
    });
    owned
}

/// 类型声明驱动的实例检查（必填 / 数据类型 / 枚举域 / 范围）。
///
/// `properties` 为空时直接返回空（无注册表可依据，不猜）。
/// 未声明属性归前端 `ONTO-REF-001`（裁决 9），此处不再报。
pub fn check_properties(
    graph: &Graph,
    schema: &Schema,
    properties: &[PropertyDef],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if properties.is_empty() {
        return out;
    }

    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        let Some(type_def) = schema.resolve_type(&entity.type_name) else {
            continue; // 类型未声明：交给 check_refs 报 ONTO-REF-001，不重复报
        };

        if type_def.is_abstract {
            out.push(diag(
                codes::TYPE_001,
                &entity.id,
                format!("实体 {} 例化了抽象类型 {}", entity.id, type_def.id),
                format!("改为例化 {} 的具体子类型", type_def.id),
            ));
        }

        let declared = declared_properties(schema, properties, type_def.id.as_str());

        for prop in &declared {
            let value = entity.properties.get(&prop.name);
            if value.is_none() {
                if prop.required {
                    out.push(diag(
                        codes::TYPE_001,
                        &entity.id,
                        format!(
                            "实体 {} 缺少 {} 的必填属性 {}",
                            entity.id, type_def.id, prop.name
                        ),
                        format!("补上属性 {}: {}", prop.name, prop.datatype),
                    ));
                }
                continue; // 可选字段缺失是合法的「未知」（02 §5.3），不推断
            }
            let Some(value) = value else { continue };

            if !datatype_accepts(&prop.datatype, value) {
                out.push(diag(
                    codes::TYPE_001,
                    &entity.id,
                    format!(
                        "实体 {} 的属性 {} 声明为 {}，实际是 {}",
                        entity.id,
                        prop.name,
                        prop.datatype,
                        value_kind(value)
                    ),
                    format!("把 {} 的值改成 {} 类型", prop.name, prop.datatype),
                ));
                continue;
            }

            if !prop.enum_values.is_empty() {
                let hit = value
                    .as_str()
                    .is_some_and(|text| prop.enum_values.iter().any(|allowed| allowed == text));
                if !hit {
                    out.push(diag(
                        codes::TYPE_001,
                        &entity.id,
                        format!(
                            "实体 {} 的属性 {} 取值 {} 不在枚举域 {{{}}} 内",
                            entity.id,
                            prop.name,
                            value,
                            prop.enum_values.join(", ")
                        ),
                        format!(
                            "改用枚举域内的值（{}），或扩展 {} 的 enum",
                            prop.enum_values.join(" / "),
                            prop.name
                        ),
                    ));
                }
            }

            if let Some(range) = &prop.range {
                check_range_value(&mut out, &entity.id, &prop.name, value, range);
            }
        }
    }

    out
}

fn check_range_value(
    out: &mut Vec<Diagnostic>,
    entity_id: &str,
    name: &str,
    value: &Value,
    range: &crate::schema::ValueRange,
) {
    let Some(actual) = value_as_number(value) else {
        return; // 非数值类型已由数据类型检查报过
    };
    if let Some(min) = &range.min {
        match min.trim().parse::<f64>() {
            Ok(min) if actual < min => out.push(diag(
                codes::TYPE_001,
                entity_id,
                format!("实体 {entity_id} 的属性 {name} = {actual} 小于下界 {min}"),
                "调大取值，或放宽 range 下界",
            )),
            Ok(_) => {}
            Err(_) => out.push(diag(
                codes::TYPE_001,
                entity_id,
                format!("属性 {name} 的 range 下界 {min} 不是合法数值"),
                "range 边界写成十进制文本，如 0 / 100.0",
            )),
        }
    }
    if let Some(max) = &range.max {
        match max.trim().parse::<f64>() {
            Ok(max) if actual > max => out.push(diag(
                codes::TYPE_001,
                entity_id,
                format!("实体 {entity_id} 的属性 {name} = {actual} 大于上界 {max}"),
                "调小取值，或放宽 range 上界",
            )),
            Ok(_) => {}
            Err(_) => out.push(diag(
                codes::TYPE_001,
                entity_id,
                format!("属性 {name} 的 range 上界 {max} 不是合法数值"),
                "range 边界写成十进制文本，如 0 / 100.0",
            )),
        }
    }
}

/// 键唯一（`ONTO-KEY-001`）与 `PropertyDef.unique` 字段唯一。
///
/// 键唯一按「同一类型下键重复」判（03 §4）：稳定标识派生的 id 相同会在
/// `Graph::add_entity` 就失败，所以这里覆盖的是显式 `@id` 与 `@key` 不一致的形态。
pub fn check_keys(
    graph: &Graph,
    schema: &Schema,
    properties: &[PropertyDef],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    // 1. 同一类型下的键重复。
    let mut by_key: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        let Some(key) = &entity.key else { continue };
        let type_id = schema
            .resolve_type(&entity.type_name)
            .map(|def| def.id.clone())
            .unwrap_or_else(|| entity.type_name.clone());
        by_key
            .entry((type_id, key.clone()))
            .or_default()
            .push(entity.id.clone());
    }
    for ((type_id, key), ids) in &by_key {
        if ids.len() < 2 {
            continue;
        }
        for id in ids {
            out.push(diag(
                codes::KEY_001,
                id,
                format!(
                    "类型 {type_id} 下键 {key} 重复：{} 用同一个键",
                    ids.join("、")
                ),
                "给每个实体一个不同的 @key，或改用显式 @id 区分",
            ));
        }
    }

    // 2. unique 字段：同一类型的实体上取值不得重复。
    let mut unique_props: Vec<&PropertyDef> =
        properties.iter().filter(|prop| prop.unique).collect();
    unique_props.sort_by(|a, b| {
        (a.owner_type.as_str(), a.name.as_str()).cmp(&(b.owner_type.as_str(), b.name.as_str()))
    });
    for prop in unique_props {
        let mut by_value: BTreeMap<String, Vec<&Entity>> = BTreeMap::new();
        for entity in entities_of(graph, schema, &prop.owner_type) {
            if let Some(value) = entity.properties.get(&prop.name) {
                by_value.entry(value_repr(value)).or_default().push(entity);
            }
        }
        for (repr, entities) in &by_value {
            if entities.len() < 2 {
                continue;
            }
            let ids: Vec<&str> = entities.iter().map(|entity| entity.id.as_str()).collect();
            for entity in entities {
                out.push(diag(
                    codes::KEY_001,
                    &entity.id,
                    format!(
                        "属性 {}.{} 声明为 unique，但 {} 取值相同（{}）",
                        prop.owner_type,
                        prop.name,
                        ids.join("、"),
                        display_repr(repr)
                    ),
                    format!("给 {} 换成不同的取值", prop.name),
                ));
            }
        }
    }

    out
}

fn display_repr(repr: &str) -> &str {
    repr.strip_prefix("s:").unwrap_or(repr)
}

/// 目标类型（含后代）的全部实体，按 id 字典序。
pub fn entities_of<'a>(graph: &'a Graph, schema: &Schema, target: &str) -> Vec<&'a Entity> {
    let mut out = Vec::new();
    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        let Some(type_def) = schema.resolve_type(&entity.type_name) else {
            continue;
        };
        if type_matches(schema, &type_def.id, target) {
            out.push(entity);
        }
    }
    out
}

/// 谓词的字段参数是否是该目标类型上**已声明**的属性。
///
/// 只有拿到属性注册表（`properties` 非空）才判：没有注册表就不猜（与
/// [`check_properties`] 的空表口径一致）。
///
/// 为什么必须判：约束引用了类型上不存在的字段时，前端已用 `ONTO-REF-001` 报过
/// 「约束 `c` 引用了类型 `T` 上不存在的字段 `f`」。一个不存在的字段**永远无法满足**，
/// 再按实体逐条报「缺少约束要求的属性」是假报（同一现象两条 error，裁决 9 只留前端的）。
fn field_declared(
    schema: &Schema,
    properties: &[PropertyDef],
    target: &str,
    field: &str,
) -> bool {
    if properties.is_empty() {
        return true; // 无注册表可依据：不做存在性判断，行为与旧版一致
    }
    let target = schema.qualify(target);
    declared_properties(schema, properties, &target)
        .iter()
        .any(|prop| prop.name == field)
}

/// 解析一条 `range` 边界；不合法时**每条约束只报一次**（不是每个实体一次）。
///
/// 旧版在逐实体循环里报「range 下界 X 不是合法数值」，N 个实体 ⇒ N 条同样的 error，
/// 而这是**声明**的毛病，与实例无关。subject 指向约束 id。
fn parse_range_bound(
    out: &mut Vec<Diagnostic>,
    constraint_id: &str,
    field: &str,
    raw: &str,
    which: &str,
) -> Option<f64> {
    match raw.trim().parse::<f64>() {
        Ok(value) => Some(value),
        Err(_) => {
            out.push(diag(
                codes::TYPE_001,
                constraint_id,
                format!(
                    "约束 {constraint_id} 的 range {which} {raw} 不是合法数值（字段 {field}）"
                ),
                "range 边界写成十进制文本，如 0 / 100.0",
            ));
            None
        }
    }
}

/// 用已解析的边界比对单个取值；只比对解析成功的边界。
fn check_against_bounds(
    out: &mut Vec<Diagnostic>,
    entity_id: &str,
    field: &str,
    actual: f64,
    min: Option<f64>,
    max: Option<f64>,
) {
    if let Some(min) = min {
        if actual < min {
            out.push(diag(
                codes::TYPE_001,
                entity_id,
                format!("实体 {entity_id} 的属性 {field} = {actual} 小于下界 {min}"),
                "调大取值，或放宽 range 下界",
            ));
        }
    }
    if let Some(max) = max {
        if actual > max {
            out.push(diag(
                codes::TYPE_001,
                entity_id,
                format!("实体 {entity_id} 的属性 {field} = {actual} 大于上界 {max}"),
                "调小取值，或放宽 range 上界",
            ));
        }
    }
}

/// `require` / `unique` / `range` / `enum` 四个谓词（02 §4.2 固定词汇）。
///
/// 参数个数不足的约束已由 [`super::check_schema`] 报 `ONTO-TYPE-001`，这里跳过，
/// 避免同一处报两条。谓词引用了未声明字段时同样参考 [`field_declared`] 跳过
/// （前端 `ONTO-REF-001` 已报）。
///
/// 无属性注册表时退化为只按实例属性判（与旧版一致）。
pub fn check_constraint_predicates(graph: &Graph, schema: &Schema) -> Vec<Diagnostic> {
    let registered: Vec<PropertyDef> = schema.properties().cloned().collect();
    check_constraint_predicates_with_properties(graph, schema, &registered)
}

/// 同 [`check_constraint_predicates`]，但由调用方提供属性定义（`Schema` 注册表尚未
/// 全量填充时的过渡入口，见 pipeline 的 `declared_properties`）。
pub fn check_constraint_predicates_with_properties(
    graph: &Graph,
    schema: &Schema,
    properties: &[PropertyDef],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    for constraint in schema.constraints() {
        let field = constraint.params.first().map(String::as_str);
        if let Some(field) = field {
            if !field_declared(schema, properties, &constraint.target, field) {
                continue; // 未声明字段：前端 ONTO-REF-001 已报，不逐实体抢报
            }
        }
        match constraint.kind {
            ConstraintKind::Require => {
                let Some(field) = field else { continue };
                for entity in entities_of(graph, schema, &constraint.target) {
                    if entity.properties.contains_key(field) {
                        continue;
                    }
                    out.push(diag(
                        codes::TYPE_001,
                        &entity.id,
                        format!(
                            "实体 {} 缺少约束 {} 要求的属性 {}",
                            entity.id, constraint.id, field
                        ),
                        format!("补上属性 {field}，或移除约束 {}", constraint.id),
                    ));
                }
            }
            ConstraintKind::Unique => {
                let Some(field) = field else { continue };
                let mut by_value: BTreeMap<String, Vec<&Entity>> = BTreeMap::new();
                for entity in entities_of(graph, schema, &constraint.target) {
                    if let Some(value) = entity.properties.get(field) {
                        by_value.entry(value_repr(value)).or_default().push(entity);
                    }
                }
                for (repr, entities) in &by_value {
                    if entities.len() < 2 {
                        continue;
                    }
                    // 同一现象只报一条（裁决 9 口径）：一条重复值 ⇒ 一条 error。
                    // subject 指向 id 字典序最小的冲突实体，message 列出全部冲突实例；
                    // `entities_of` 走 `Graph::entity_ids()`（BTreeMap），顺序天然确定。
                    let ids: Vec<&str> = entities.iter().map(|entity| entity.id.as_str()).collect();
                    out.push(diag(
                        codes::KEY_001,
                        ids[0],
                        format!(
                            "约束 {} 要求 {} 唯一，但 {} 取值相同（{}）",
                            constraint.id,
                            field,
                            ids.join("、"),
                            display_repr(repr)
                        ),
                        format!("给 {field} 换成不同的取值"),
                    ));
                }
            }
            ConstraintKind::Range => {
                let (Some(field), Some(min_raw), Some(max_raw)) = (
                    field,
                    constraint.params.get(1),
                    constraint.params.get(2),
                ) else {
                    continue;
                };
                // 边界是**声明**的一部分：每约束解析一次、最多各报一条，不随实体数放大。
                let min = parse_range_bound(&mut out, &constraint.id, field, min_raw, "下界");
                let max = parse_range_bound(&mut out, &constraint.id, field, max_raw, "上界");
                if let (Some(lo), Some(hi)) = (min, max) {
                    if lo > hi {
                        // 边界倒置是声明自相矛盾：报一条说清，不再让每个实体各出两条
                        // 「小于下界 / 大于上界」的回声（那不是实例的毛病）。
                        out.push(diag(
                            codes::TYPE_001,
                            &constraint.id,
                            format!(
                                "约束 {} 的 range 下界 {lo} 大于上界 {hi}（字段 {field}）：该约束不可满足",
                                constraint.id
                            ),
                            "把下界调到不大于上界，或拆成两条 range",
                        ));
                        continue;
                    }
                }
                for entity in entities_of(graph, schema, &constraint.target) {
                    let Some(value) = entity.properties.get(field) else {
                        continue;
                    };
                    // 非数值取值已由数据类型检查报过（02 §3.3），此处不重复报。
                    let Some(actual) = value_as_number(value) else {
                        continue;
                    };
                    check_against_bounds(&mut out, &entity.id, field, actual, min, max);
                }
            }
            ConstraintKind::Enum => {
                let Some(field) = field else { continue };
                let allowed: Vec<&str> = constraint.params[1..]
                    .iter()
                    .map(String::as_str)
                    .collect();
                if allowed.is_empty() {
                    continue;
                }
                for entity in entities_of(graph, schema, &constraint.target) {
                    let Some(value) = entity.properties.get(field) else {
                        continue;
                    };
                    let hit = value
                        .as_str()
                        .is_some_and(|text| allowed.iter().any(|item| *item == text));
                    if !hit {
                        out.push(diag(
                            codes::TYPE_001,
                            &entity.id,
                            format!(
                                "实体 {} 的属性 {} 取值 {} 不在约束 {} 的枚举域内",
                                entity.id, field, value, constraint.id
                            ),
                            format!("改用 {{{}}} 内的值", allowed.join(", ")),
                        ));
                    }
                }
            }
            // acyclic / disjoint / cardinality / no_overlap / regex 各自另有归属：
            // structure / time / check_schema 里处理。
            ConstraintKind::Acyclic
            | ConstraintKind::Disjoint
            | ConstraintKind::Cardinality
            | ConstraintKind::NoOverlap
            | ConstraintKind::Regex => {}
        }
    }

    out
}
