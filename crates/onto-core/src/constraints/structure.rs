//! 结构校验（02-设计.md §5.2 阶段 4：环、互斥、逆关系一致）与基数、引用完整性。
//!
//! - [`check_refs`]：引用完整性（02 §5.1 存在性、§5.3 闭世界）。直接复用
//!   [`Graph::validate_refs`]——同一条语义只留一处实现，避免两套判定漂移。
//! - [`check_cardinality`]：关系两端基数（`ONTO-CARD-001`，AC-03 要求列出冲突实例
//!   与基数要求）。
//! - [`check_cycles`]：声明为无环的关系出现环（`ONTO-CYCLE-001`，AC-04 要求输出
//!   完整环路径且顺序稳定）。
//! - [`check_disjoint`]：互斥类型（`ONTO-CYCLE-001`，02 §5.1 结构类）。
//! - [`check_inverse_consistency`]：逆关系一致（同上）。
//!
//! 确定性：所有遍历基于 `BTreeMap` / `BTreeSet` / 排序后的 `Vec`；环路径统一做
//! 「最小 id 开头」的旋转换算，同一环只报一次。

use std::collections::{BTreeMap, BTreeSet};

use crate::api::{codes, Diagnostic};
use crate::graph::{Graph, RelationInstance};
use crate::schema::{Cardinality, ConstraintKind, RelationDef, Schema};

use super::{diag, diag_span, type_matches};

/// 引用完整性：关系两端、实体/关系类型都必须存在（`ONTO-REF-001`）。
pub fn check_refs(graph: &Graph) -> Vec<Diagnostic> {
    graph.validate_refs()
}

/// 关系实例解析出的关系定义 id（短名按默认命名空间解析）。
fn def_id_of(schema: &Schema, relation: &RelationInstance) -> Option<String> {
    schema
        .resolve_relation(&relation.type_name)
        .map(|def| def.id.clone())
}

/// `cardinality` 谓词对关系签名的覆盖（`cardinality <relation> <src> <dst>`）。
fn cardinality_overrides(schema: &Schema) -> BTreeMap<String, (Cardinality, Cardinality)> {
    let mut overrides = BTreeMap::new();
    for constraint in schema.constraints() {
        if constraint.kind != ConstraintKind::Cardinality {
            continue;
        }
        let (Some(src), Some(dst)) = (constraint.params.first(), constraint.params.get(1)) else {
            continue;
        };
        let (Some(src), Some(dst)) = (Cardinality::parse(src), Cardinality::parse(dst)) else {
            continue; // 写法非法已由 check_schema 报 ONTO-CARD-001
        };
        let Some(def) = schema.resolve_relation(&constraint.target) else {
            continue;
        };
        overrides.insert(def.id.clone(), (src, dst));
    }
    overrides
}

fn effective_cards(
    def: &RelationDef,
    overrides: &BTreeMap<String, (Cardinality, Cardinality)>,
) -> (Cardinality, Cardinality) {
    overrides
        .get(&def.id)
        .copied()
        .unwrap_or((def.src_card, def.dst_card))
}

fn violates(count: usize, card: Cardinality) -> bool {
    let count = count as u32;
    count < card.min || card.max.is_some_and(|max| count > max)
}

fn instance_list(instances: &[&RelationInstance]) -> String {
    if instances.is_empty() {
        return "（无实例）".to_owned();
    }
    instances
        .iter()
        .map(|relation| relation.id.as_str())
        .collect::<Vec<_>>()
        .join("、")
}

/// 关系两端基数（`ONTO-CARD-001`）。
///
/// 语义：`src` 是**源实体**每侧可挂的关系实例数（出度），`dst` 是**目标实体**每侧
/// 可挂的关系实例数（入度）。源/目标类型不匹配的实体不参与（02 §5.3 闭世界）。
pub fn check_cardinality(graph: &Graph, schema: &Schema) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let overrides = cardinality_overrides(schema);

    let mut relations: Vec<&RelationDef> = schema.relations().collect();
    relations.sort_by(|a, b| a.id.cmp(&b.id));

    for def in relations {
        let (src_card, dst_card) = effective_cards(def, &overrides);

        let mut by_source: BTreeMap<&str, Vec<&RelationInstance>> = BTreeMap::new();
        let mut by_target: BTreeMap<&str, Vec<&RelationInstance>> = BTreeMap::new();
        for relation_id in graph.relation_ids() {
            let relation = graph
                .relation(relation_id)
                .expect("relation_ids 与 relations 来自同一张表");
            if def_id_of(schema, relation).as_deref() != Some(def.id.as_str()) {
                continue;
            }
            by_source
                .entry(relation.from.as_str())
                .or_default()
                .push(relation);
            by_target
                .entry(relation.to.as_str())
                .or_default()
                .push(relation);
        }

        // 源端：类型命中 from_type 的实体（含后代）都受 src 基数约束。
        for entity_id in graph.entity_ids() {
            let entity = graph
                .entity(entity_id)
                .expect("entity_ids 与 entities 来自同一张表");
            let Some(type_def) = schema.resolve_type(&entity.type_name) else {
                continue;
            };
            if !type_matches(schema, &type_def.id, &def.from_type) {
                continue;
            }
            let instances = by_source
                .get(entity.id.as_str())
                .cloned()
                .unwrap_or_default();
            if violates(instances.len(), src_card) {
                out.push(diag_span(
                    codes::CARD_001,
                    &entity.id,
                    instances.first().and_then(|relation| relation.span.clone()),
                    format!(
                        "关系 {} 的源端基数要求 {}，实体 {} 实际有 {} 个实例（{}）",
                        def.id,
                        src_card,
                        entity.id,
                        instances.len(),
                        instance_list(&instances)
                    ),
                    format!(
                        "把 {} 的 {} 实例数调整到 {}，或放宽关系的 src 基数",
                        entity.id, def.id, src_card
                    ),
                ));
            }
        }

        // 目标端：类型命中 to_type 的实体都受 dst 基数约束。
        for entity_id in graph.entity_ids() {
            let entity = graph
                .entity(entity_id)
                .expect("entity_ids 与 entities 来自同一张表");
            let Some(type_def) = schema.resolve_type(&entity.type_name) else {
                continue;
            };
            if !type_matches(schema, &type_def.id, &def.to_type) {
                continue;
            }
            let instances = by_target
                .get(entity.id.as_str())
                .cloned()
                .unwrap_or_default();
            if violates(instances.len(), dst_card) {
                out.push(diag_span(
                    codes::CARD_001,
                    &entity.id,
                    instances.first().and_then(|relation| relation.span.clone()),
                    format!(
                        "关系 {} 的目标端基数要求 {}，实体 {} 实际有 {} 个实例（{}）",
                        def.id,
                        dst_card,
                        entity.id,
                        instances.len(),
                        instance_list(&instances)
                    ),
                    format!(
                        "把 {} 的 {} 实例数调整到 {}，或放宽关系的 dst 基数",
                        entity.id, def.id, dst_card
                    ),
                ));
            }
        }
    }

    out
}

/// 声明为无环的关系集合（`RelationDef.acyclic` ∪ `acyclic` 谓词），按 id 字典序。
fn acyclic_relation_ids(schema: &Schema) -> Vec<String> {
    let mut ids: BTreeSet<String> = schema
        .relations()
        .filter(|def| def.acyclic)
        .map(|def| def.id.clone())
        .collect();
    for constraint in schema.constraints() {
        if constraint.kind != ConstraintKind::Acyclic {
            continue;
        }
        let Some(name) = constraint.params.first() else {
            continue;
        };
        if let Some(def) = schema.resolve_relation(name) {
            ids.insert(def.id.clone());
        }
    }
    ids.into_iter().collect()
}

/// 环路径的规范形态：以字典序最小的节点开头。
fn canonical_cycle(mut path: Vec<&str>) -> Vec<&str> {
    if let Some(position) = (0..path.len()).min_by_key(|&index| path[index]) {
        path.rotate_left(position);
    }
    path
}

/// 在邻接表上找全部有向环；同一环只出现一次。
fn find_cycles<'a>(adj: &'a BTreeMap<&'a str, BTreeSet<&'a str>>) -> Vec<Vec<&'a str>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Color {
        White,
        Gray,
        Black,
    }

    let mut color: BTreeMap<&str, Color> = BTreeMap::new();
    for node in adj.keys() {
        color.insert(node, Color::White);
    }
    for children in adj.values() {
        for child in children {
            color.entry(child).or_insert(Color::White);
        }
    }

    let mut found: BTreeMap<Vec<&str>, ()> = BTreeMap::new();
    let roots: Vec<&str> = color.keys().copied().collect();
    for root in roots {
        if color.get(root) != Some(&Color::White) {
            continue;
        }
        color.insert(root, Color::Gray);
        let mut stack: Vec<(&str, Vec<&str>, usize)> =
            vec![(root, adj.get(root).map(|s| s.iter().copied().collect()).unwrap_or_default(), 0)];
        while let Some((node, children, index)) = stack.pop() {
            if index >= children.len() {
                color.insert(node, Color::Black);
                continue;
            }
            let next = children[index];
            stack.push((node, children, index + 1));
            match color.get(next).copied().unwrap_or(Color::White) {
                Color::Gray => {
                    let path: Vec<&str> = stack.iter().map(|frame| frame.0).collect();
                    if let Some(position) = path.iter().position(|item| *item == next) {
                        found
                            .entry(canonical_cycle(path[position..].to_vec()))
                            .or_insert(());
                    }
                }
                Color::White => {
                    color.insert(next, Color::Gray);
                    stack.push((
                        next,
                        adj.get(next).map(|s| s.iter().copied().collect()).unwrap_or_default(),
                        0,
                    ));
                }
                Color::Black => {}
            }
        }
    }

    found.into_keys().collect()
}

/// 无环关系出现环（`ONTO-CYCLE-001`）：输出完整环路径，顺序稳定。
pub fn check_cycles(graph: &Graph, schema: &Schema) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    for relation_id in acyclic_relation_ids(schema) {
        let mut adjacency: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let mut edges: BTreeMap<(&str, &str), &RelationInstance> = BTreeMap::new();
        for instance_id in graph.relation_ids() {
            let relation = graph
                .relation(instance_id)
                .expect("relation_ids 与 relations 来自同一张表");
            if def_id_of(schema, relation).as_deref() != Some(relation_id.as_str()) {
                continue;
            }
            adjacency
                .entry(relation.from.as_str())
                .or_default()
                .insert(relation.to.as_str());
            edges.insert((relation.from.as_str(), relation.to.as_str()), relation);
        }
        if adjacency.is_empty() {
            continue;
        }

        for cycle in find_cycles(&adjacency) {
            let Some(&first) = cycle.first() else { continue };
            let Some(&last) = cycle.last() else { continue };
            let mut path: Vec<&str> = cycle.clone();
            path.push(first);
            let closing = edges.get(&(last, first)).copied();
            // 机读尾缀（03 §3.2，裁决 15）：` | path=<id> -> ... -> <id>`，首尾同一 id。
            // 下游（验收器/CI）只允许按 `\ \|\ path=(.*)$` 提取，不得解析自由文本。
            let rendered = path.join(" -> ");
            out.push(diag_span(
                codes::CYCLE_001,
                first,
                closing.and_then(|relation| relation.span.clone()),
                format!(
                    "关系 {relation_id} 声明为无环，但出现环 {rendered} | path={rendered}"
                ),
                format!("删掉环上任意一条 {relation_id} 实例，或去掉 acyclic 声明"),
            ));
        }
    }

    out
}

/// 互斥类型（`disjoint` 谓词）：两个类型不得共享实例。
///
/// 实例只有单一 `type_name`，所以「共享实例」只可能发生在继承关系上（一个是另一个的
/// 祖先，或两者相同）。命中即报 `ONTO-CYCLE-001`（02 §5.1 结构类）。
pub fn check_disjoint(_graph: &Graph, schema: &Schema) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    for constraint in schema.constraints() {
        if constraint.kind != ConstraintKind::Disjoint {
            continue;
        }
        let Some(other) = constraint.params.first() else {
            continue;
        };
        let (Some(left), Some(right)) = (
            schema.resolve_type(&constraint.target),
            schema.resolve_type(other),
        ) else {
            continue; // 目标未声明已由 check_schema 报 ONTO-REF-001
        };
        if left.id == right.id
            || type_matches(schema, &left.id, &right.id)
            || type_matches(schema, &right.id, &left.id)
        {
            out.push(diag(
                codes::CYCLE_001,
                &left.id,
                format!(
                    "约束 {} 声明 {} 与 {} 互斥，但两者是同一继承链上的类型，实例必然重叠",
                    constraint.id, left.id, right.id
                ),
                format!("去掉 {} 与 {} 的继承关系，或移除互斥约束", left.id, right.id),
            ));
        }
    }

    out
}

/// 逆关系一致（02 §5.1 结构类，`ONTO-CYCLE-001`）：`inverse` 必须互指。
pub fn check_inverse_consistency(schema: &Schema) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    for def in schema.relations() {
        let Some(inverse) = &def.inverse else {
            continue;
        };
        let Some(counterpart) = schema.resolve_relation(inverse) else {
            continue; // 未声明已由 check_schema 报 ONTO-REF-001
        };
        let reciprocated = counterpart
            .inverse
            .as_ref()
            .is_some_and(|back| schema.qualify(back) == def.id);
        if !reciprocated {
            out.push(diag(
                codes::CYCLE_001,
                &def.id,
                format!(
                    "关系 {} 的逆关系是 {}，但 {} 的 inverse 不是 {}",
                    def.id, counterpart.id, counterpart.id, def.id
                ),
                format!("把 {} 的 inverse 写成 {}", counterpart.id, def.name),
            ));
        }
    }

    out
}
