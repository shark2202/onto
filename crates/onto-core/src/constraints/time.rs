//! 时间校验（02-设计.md §5.2 阶段 5：区间不重叠、有效期闭合）。
//!
//! 依据 §3.4 双时态：`valid_from`/`valid_to` 是业务时间，`tx_from`/`tx_to` 是系统时间，
//! 全部可选，缺省即「未声明」，不推断（§5.3）。
//!
//! - [`check_temporal`]：起止倒置（`ONTO-TIME-001`）。
//! - [`check_no_overlap`]：`no_overlap` 谓词——同一主体同一字段的生效区间不得重叠
//!   （`ONTO-TIME-001`）。
//!
//! 比较口径：时间值一律是**归一化后的 UTC 文本**（`version` 模块的约定：时间戳由
//! 调用方传入、本 crate 不读系统时钟），ISO-8601 定长文本的字典序即时间序。

use std::collections::BTreeMap;

use crate::api::{codes, Diagnostic};
use crate::graph::Graph;
use crate::schema::{ConstraintKind, Schema};
use crate::version::Bitemporal;

use super::instance::entities_of;
use super::value_repr;

/// 起止倒置：`from > to` 即倒置（`ONTO-TIME-001`）。
fn inverted(from: Option<&str>, to: Option<&str>) -> bool {
    match (from, to) {
        (Some(from), Some(to)) => from > to,
        _ => false,
    }
}

fn check_bitemporal(
    out: &mut Vec<Diagnostic>,
    subject: &str,
    temporal: &Bitemporal,
    what: &str,
    span: Option<crate::api::SourceSpan>,
) {
    if inverted(temporal.valid_from.as_deref(), temporal.valid_to.as_deref()) {
        out.push(super::diag_span(
            codes::TIME_001,
            subject,
            span.clone(),
            format!(
                "{what} {subject} 的业务有效期起止倒置：valid_from={} 晚于 valid_to={}",
                temporal.valid_from.as_deref().unwrap_or("未声明"),
                temporal.valid_to.as_deref().unwrap_or("未声明")
            ),
            "交换 valid_from 与 valid_to，或把 valid_to 放到 valid_from 之后",
        ));
    }
    if inverted(temporal.tx_from.as_deref(), temporal.tx_to.as_deref()) {
        out.push(super::diag_span(
            codes::TIME_001,
            subject,
            span,
            format!(
                "{what} {subject} 的系统时间起止倒置：tx_from={} 晚于 tx_to={}",
                temporal.tx_from.as_deref().unwrap_or("未声明"),
                temporal.tx_to.as_deref().unwrap_or("未声明")
            ),
            "交换 tx_from 与 tx_to；关闭版本应写 tx_to ≥ tx_from",
        ));
    }
}

/// 双时态起止倒置（`ONTO-TIME-001`），实体与关系实例都查。
pub fn check_temporal(graph: &Graph) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        check_bitemporal(&mut out, &entity.id, &entity.temporal, "实体", entity.span.clone());
    }
    for relation_id in graph.relation_ids() {
        let relation = graph
            .relation(relation_id)
            .expect("relation_ids 与 relations 来自同一张表");
        check_bitemporal(
            &mut out,
            &relation.id,
            &relation.temporal,
            "关系实例",
            relation.span.clone(),
        );
    }

    out
}

/// 半开区间 `[from, to)` 是否重叠；`None` 视为无界。
fn overlaps(left: &Bitemporal, right: &Bitemporal) -> bool {
    let left_before_right_ends = match (&left.valid_from, &right.valid_to) {
        (None, _) | (_, None) => true,
        (Some(from), Some(to)) => from < to,
    };
    let right_before_left_ends = match (&right.valid_from, &left.valid_to) {
        (None, _) | (_, None) => true,
        (Some(from), Some(to)) => from < to,
    };
    left_before_right_ends && right_before_left_ends
}

/// `no_overlap <field> <interval>`：同一字段取值相同的实体，其生效区间不得重叠。
pub fn check_no_overlap(graph: &Graph, schema: &Schema) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    for constraint in schema.constraints() {
        if constraint.kind != ConstraintKind::NoOverlap {
            continue;
        }
        let Some(field) = constraint.params.first() else {
            continue;
        };

        let mut groups: BTreeMap<String, Vec<&crate::graph::Entity>> = BTreeMap::new();
        for entity in entities_of(graph, schema, &constraint.target) {
            let Some(value) = entity.properties.get(field) else {
                continue;
            };
            groups.entry(value_repr(value)).or_default().push(entity);
        }

        for (_, entities) in &groups {
            if entities.len() < 2 {
                continue;
            }
            for left_index in 0..entities.len() {
                for right_index in (left_index + 1)..entities.len() {
                    let left = entities[left_index];
                    let right = entities[right_index];
                    if !overlaps(&left.temporal, &right.temporal) {
                        continue;
                    }
                    out.push(super::diag_span(
                        codes::TIME_001,
                        &left.id,
                        left.span.clone(),
                        format!(
                            "约束 {} 要求 {} 的生效区间不重叠，但 {} [{}, {}) 与 {} [{}, {}) 重叠",
                            constraint.id,
                            field,
                            left.id,
                            bound(&left.temporal.valid_from, "-∞"),
                            bound(&left.temporal.valid_to, "+∞"),
                            right.id,
                            bound(&right.temporal.valid_from, "-∞"),
                            bound(&right.temporal.valid_to, "+∞")
                        ),
                        format!(
                            "把 {} 或 {} 的 valid_from/valid_to 错开，或合并为一条带证据的历史",
                            left.id, right.id
                        ),
                    ));
                }
            }
        }
    }

    out
}

fn bound<'a>(value: &'a Option<String>, unbounded: &'a str) -> &'a str {
    value.as_deref().unwrap_or(unbounded)
}
