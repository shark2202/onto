//! `Graph` → SHACL shapes（02-设计.md §10.2）。
//!
//! 映射表、有损清单与 IRI/字面量规则见 [`super`]（`shacl` 模块文档）。
//! 本文件只负责生成 Turtle；每一条断言都直接对应一个内核诊断码，
//! 对不上的（SHACL Core 表达不了）不许假装覆盖——报清单项走 `ONTO-LINT-008`。

use std::collections::BTreeMap;
use std::fmt::Write as _;

use onto_core::api::OntoError;
use onto_core::graph::Graph;
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, DataType, PropertyDef, Schema, TypeDef, TypeKind,
};
use onto_core::version::Bitemporal;

use super::{
    class_iri, constraint_shape_iri, loss_header, property_shape_iri, relation_shape_iri,
    turtle_literal, type_shape_iri, vocab_iri, LossSink, Shacl, PREFIXES,
};

/// 一个 SHACL shape（subject + 类型 + 谓词宾语序列）。
#[derive(Clone, Debug)]
struct Shape {
    iri: String,
    kind: &'static str,
    triples: Vec<(&'static str, String)>,
}

impl Shape {
    fn new(iri: String, kind: &'static str) -> Self {
        Self {
            iri,
            kind,
            triples: Vec::new(),
        }
    }

    fn push(&mut self, predicate: &'static str, object: impl Into<String>) {
        self.triples.push((predicate, object.into()));
    }

    fn render(&self) -> String {
        if self.triples.is_empty() {
            return format!("{}\n    a {} .\n", self.iri, self.kind);
        }
        let mut out = format!("{}\n    a {} ;\n", self.iri, self.kind);
        for (index, (predicate, object)) in self.triples.iter().enumerate() {
            let end = if index + 1 == self.triples.len() {
                " ."
            } else {
                " ;"
            };
            let _ = writeln!(out, "    {predicate} {object}{end}");
        }
        out
    }
}

/// 约束落地三态。
enum Placement {
    Placed(Shape),
    /// 该谓词在 SHACL Core 里没有等价物（参数值是清单项 id）。
    Unsupported(&'static str, &'static str),
    /// 引用解析不到（类型/属性不在 schema 里）。
    Unresolved(String),
}

/// 把图导出为 SHACL shapes。
///
/// 返回的 [`Shacl`] 同时带 Turtle 与逐条 `ONTO-LINT-008` 有损诊断；空标识符
/// 无法生成单射 IRI ⇒ `ONTO-EXPORT-001`（不静默净化、不静默丢）。
pub fn export_shacl(g: &Graph) -> Result<Shacl, OntoError> {
    let schema = g.schema();
    let mut sink = LossSink::new(super::LOSS_ITEMS);

    // 每个类型节点形状要列出自己名下的属性形状 / 关系形状。
    let mut by_type: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut property_shapes: Vec<Shape> = Vec::new();
    let mut relation_shapes: Vec<Shape> = Vec::new();

    // ---- 属性形状 ----
    for property in schema.properties() {
        let shape = property_shape(property, schema, &mut sink)?;
        let iri = shape.iri.clone();
        by_type
            .entry(property.owner_type.clone())
            .or_default()
            .push(iri);
        property_shapes.push(shape);
    }

    // ---- 关系形状（一条 NodeShape 打在关系实例节点上） ----
    for relation in schema.relations() {
        if schema.resolve_type(&relation.from_type).is_none()
            || schema.resolve_type(&relation.to_type).is_none()
        {
            sink.note("reference-unresolved", Some(&relation.id));
        }
        relation_shapes.push(relation_shape(relation, &mut sink)?);
    }

    // ---- 约束形状（每个约束一条，不可表达也留一条说明形状） ----
    let mut constraint_shapes: Vec<Shape> = Vec::new();
    let mut unsupported: Vec<String> = Vec::new();
    for constraint in schema.constraints() {
        match constraint_shape(constraint, schema)? {
            Placement::Placed(shape) => constraint_shapes.push(shape),
            Placement::Unsupported(loss_id, reason) => {
                sink.note(loss_id, Some(&constraint.id));
                unsupported.push(format!("{}（{}）：{reason}", constraint.id, constraint.kind));
                constraint_shapes.push(explain_shape(constraint, schema, reason)?);
            }
            Placement::Unresolved(reason) => {
                sink.note("reference-unresolved", Some(&constraint.id));
                unsupported.push(format!("{}（{}）：{reason}", constraint.id, constraint.kind));
                constraint_shapes.push(explain_shape(constraint, schema, &reason)?);
            }
        }
    }

    // ---- 类型节点形状 ----
    let mut type_shapes: Vec<Shape> = Vec::new();
    for type_def in schema.types() {
        type_shapes.push(type_shape(type_def, &by_type, &mut sink)?);
    }

    // ---- 模型级损失 ----
    note_vocab_collisions(schema, &mut sink);
    note_graph_losses(g, schema, &mut sink);

    // ---- 组装 ----
    let mut out = String::new();
    out.push_str("# onto SHACL 导出（02-设计.md §10.2；有损声明 05 Q-08）\n");
    out.push_str("# 目标方言：SHACL Core 子集（不使用 SHACL-SPARQL；闭世界以内核为准，02 §10.2）\n");
    out.push_str("# 确定性：不写时间戳 / 随机标识 / 绝对路径；同一模型两次导出逐字节相同（R5）\n");
    out.push_str("# 范围：SHACL 只描述约束（shapes）；实例数据、断言、证据、双时态不在范围内\n");
    out.push_str(&loss_header());
    let _ = writeln!(
        out,
        "#\n# 规模：类型形状 {} 条 / 属性形状 {} 条 / 关系形状 {} 条 / 约束形状 {} 条",
        type_shapes.len(),
        property_shapes.len(),
        relation_shapes.len(),
        constraint_shapes.len(),
    );
    out.push('\n');
    out.push_str(PREFIXES);
    out.push('\n');

    if type_shapes.is_empty() && property_shapes.is_empty() && constraint_shapes.is_empty() {
        out.push_str("# 模型里没有任何类型或约束：本文件不含 shape。\n");
    }
    for shape in type_shapes
        .iter()
        .chain(property_shapes.iter())
        .chain(relation_shapes.iter())
        .chain(constraint_shapes.iter())
    {
        out.push_str(&shape.render());
        out.push('\n');
    }
    if !unsupported.is_empty() {
        out.push_str("# 以下约束无法表达为 SHACL Core（已各留一条说明性 shape）：\n");
        for line in &unsupported {
            let _ = writeln!(out, "#   {line}");
        }
    }

    Ok(Shacl {
        ttl: out,
        diagnostics: sink.into_diagnostics(),
    })
}

// ---------------------------------------------------------------------------
// 形状生成
// ---------------------------------------------------------------------------

fn datatype_iri(datatype: &DataType) -> Option<&'static str> {
    match datatype {
        DataType::String | DataType::Enum(_) => Some("xsd:string"),
        DataType::Int => Some("xsd:integer"),
        DataType::Decimal => Some("xsd:decimal"),
        DataType::Bool => Some("xsd:boolean"),
        DataType::Date => Some("xsd:date"),
        DataType::DateTime => Some("xsd:dateTime"),
        DataType::Duration => Some("xsd:duration"),
        DataType::Json | DataType::List(_) | DataType::Ref(_) => None,
    }
}

fn property_shape(
    property: &PropertyDef,
    schema: &Schema,
    sink: &mut LossSink,
) -> Result<Shape, OntoError> {
    let mut shape = Shape::new(property_shape_iri(&property.id)?, "sh:PropertyShape");
    shape.push(
        "rdfs:comment",
        turtle_literal(&format!("ONTO-TYPE-001 属性 {}", property.id)),
    );
    shape.push("sh:path", vocab_iri(&property.name)?);

    let mut single_valued = true;
    match &property.datatype {
        DataType::Json => sink.note("json-datatype", Some(&property.id)),
        DataType::List(_) => {
            sink.note("multi-valued", Some(&property.id));
            single_valued = false;
        }
        DataType::Ref(target) => {
            // 导出把引用写成实体标识的字符串字面量 ⇒ 只能约束其词法类型；
            // 「指向的节点存在且属于目标类」这一面 SHACL Core 表达不了（显式报有损）。
            shape.push("sh:datatype", "xsd:string");
            if schema.resolve_type(target).is_none() {
                sink.note("reference-unresolved", Some(&property.id));
            }
            sink.note("dangling-reference", Some(&property.id));
        }
        other => {
            if let Some(iri) = datatype_iri(other) {
                shape.push("sh:datatype", iri);
            }
        }
    }

    if property.required {
        shape.push("sh:minCount", "1");
    }
    if single_valued && !matches!(property.datatype, DataType::Ref(_)) {
        shape.push("sh:maxCount", "1");
    }
    if !property.enum_values.is_empty() {
        let mut literals = Vec::with_capacity(property.enum_values.len());
        for value in &property.enum_values {
            literals.push(turtle_literal(value));
        }
        shape.push("sh:in", format!("( {} )", literals.join(" ")));
    }
    if let Some(range) = &property.range {
        if let Some(min) = &range.min {
            shape.push("sh:minInclusive", bound_object(min, sink, &property.id)?);
        }
        if let Some(max) = &range.max {
            shape.push("sh:maxInclusive", bound_object(max, sink, &property.id)?);
        }
    }
    if property.span.is_some() {
        sink.note("source-span", None);
    }
    Ok(shape)
}

/// 关系形状：JSON-LD 把关系导出成**节点**（`@type` = 关系限定名，两端 `onto:from` /
/// `onto:to`），所以在关系类上打一条 `sh:NodeShape`，用两个内联 property shape
/// 约束「每条关系实例恰有一个源、一个目标」。这样 shapes 对**我们自己的导出**真的会开火。
///
/// 跨实例的基数（`src 1..1`：每个源至少/至多几条关系）需要聚合计数，SHACL Core 没有
/// 等价断言 ⇒ 清单项 `relation-cardinality`，不假装覆盖。
fn relation_shape(
    relation: &onto_core::schema::RelationDef,
    sink: &mut LossSink,
) -> Result<Shape, OntoError> {
    let mut shape = Shape::new(relation_shape_iri(&relation.id)?, "sh:NodeShape");
    shape.push(
        "rdfs:comment",
        turtle_literal(&format!(
            "ONTO-CARD-001 关系 {}（{} -> {}，src {} / dst {}）：每条关系实例恰有一个源与一个目标",
            relation.id, relation.from_type, relation.to_type, relation.src_card, relation.dst_card
        )),
    );
    shape.push("sh:targetClass", class_iri(&relation.id)?);
    for (key, target) in [
        (crate::jsonld::FROM_KEY, &relation.from_type),
        (crate::jsonld::TO_KEY, &relation.to_type),
    ] {
        let mut parts = vec![
            format!("sh:path {key}"),
            "sh:minCount 1".to_owned(),
            "sh:maxCount 1".to_owned(),
            "sh:nodeKind sh:IRI".to_owned(),
        ];
        if let Some(declared) = relation_target_class(target) {
            parts.push(format!("sh:class {declared}"));
        } else {
            sink.note("reference-unresolved", Some(&relation.id));
        }
        shape.push("sh:property", format!("[ {} ]", parts.join(" ; ")));
    }
    if !trivial_cardinality(relation.src_card) || !trivial_cardinality(relation.dst_card) {
        sink.note("relation-cardinality", Some(&relation.id));
    }
    Ok(shape)
}

fn relation_target_class(type_id: &str) -> Option<String> {
    if type_id.is_empty() {
        return None;
    }
    class_iri(type_id).ok()
}

/// `0..*` 是唯一不需要聚合计数就能表达（没有约束）的基数。
fn trivial_cardinality(card: Cardinality) -> bool {
    card.min == 0 && card.max.is_none()
}


/// 区间边界 → Turtle 宾语：十进制数作裸数值字面量，其余作字符串并记一条有损。
fn bound_object(raw: &str, sink: &mut LossSink, subject: &str) -> Result<String, OntoError> {
    let trimmed = raw.trim();
    if is_decimal_literal(trimmed) {
        return Ok(trimmed.to_owned());
    }
    sink.note("range-bound-literal", Some(subject));
    Ok(turtle_literal(raw))
}

fn is_decimal_literal(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let start_frac = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start_frac {
            return false;
        }
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let start_exp = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start_exp {
            return false;
        }
    }
    i == bytes.len()
}

fn type_shape(
    type_def: &TypeDef,
    by_type: &BTreeMap<String, Vec<String>>,
    sink: &mut LossSink,
) -> Result<Shape, OntoError> {
    let mut shape = Shape::new(type_shape_iri(&type_def.id)?, "sh:NodeShape");
    shape.push("rdfs:label", turtle_literal(&type_def.id));
    let kind = match type_def.kind {
        TypeKind::Entity => "实体",
        TypeKind::Relation => "关系",
        TypeKind::Event => "事件",
        TypeKind::State => "状态",
    };
    let mut note = format!("{}类型 {}（闭世界，02 §5.3）", kind, type_def.id);
    if type_def.kind != TypeKind::Entity {
        sink.note("type-metadata", Some(&type_def.id));
    }
    if type_def.is_abstract {
        sink.note("abstract-type", Some(&type_def.id));
        note.push_str("；抽象类型（is_abstract）在 SHACL 里没有等价物");
    }
    if let Some(label) = &type_def.label {
        sink.note("type-metadata", Some(&type_def.id));
        let _ = write!(note, "；label = {label}");
    }
    if let Some(description) = &type_def.description {
        sink.note("type-metadata", Some(&type_def.id));
        let _ = write!(note, "；description = {description}");
    }
    if type_def.span.is_some() {
        sink.note("source-span", None);
    }
    shape.push("rdfs:comment", turtle_literal(&note));
    shape.push("sh:targetClass", class_iri(&type_def.id)?);
    shape.push("sh:closed", "true");
    // 闭世界豁免：JSON-LD 导出写在节点上的元数据谓词（复用其常量，不手抄）。
    shape.push("sh:ignoredProperties", super::ignored_properties());
    if let Some(list) = by_type.get(&type_def.id) {
        let mut sorted = list.clone();
        sorted.sort();
        sorted.dedup();
        for iri in sorted {
            shape.push("sh:property", iri);
        }
    }
    Ok(shape)
}

fn constraint_shape(constraint: &ConstraintDef, schema: &Schema) -> Result<Placement, OntoError> {
    let target_id = schema.qualify(&constraint.target);
    let field = constraint.params.first().map(String::as_str);
    // 字段级谓词：约束的 `on <类型>` + `params[0] = <字段>`，落到该类型的属性形状路径上。
    let property_shape_for = |name: &str| -> Option<Shape> {
        let property_id = format!("{target_id}.{name}");
        let property = schema.property(&property_id)?;
        let mut shape = Shape::new(
            constraint_shape_iri(&constraint.id).ok()?,
            "sh:PropertyShape",
        );
        shape.push(
            "rdfs:comment",
            turtle_literal(&format!(
                "{} 约束 {} 作用于 {property_id}",
                kernel_code(constraint.kind),
                constraint.id
            )),
        );
        shape.push("sh:path", vocab_iri(&property.name).ok()?);
        Some(shape)
    };

    match constraint.kind {
        ConstraintKind::Require => match field.and_then(property_shape_for) {
            Some(mut shape) => {
                shape.push("sh:minCount", "1");
                Ok(Placement::Placed(shape))
            }
            None => Ok(Placement::Unresolved(format!(
                "require 的字段 `{}` 不在类型 {} 的属性里",
                field.unwrap_or("<缺参数>"),
                target_id
            ))),
        },
        ConstraintKind::Unique => Ok(Placement::Unsupported(
            "unique-key",
            "唯一性需要图级计数，SHACL Core 没有等价断言",
        )),
        ConstraintKind::Range => {
            let Some(name) = field else {
                return Ok(Placement::Unresolved(
                    "range 缺少字段参数".to_owned(),
                ));
            };
            let Some(mut shape) = property_shape_for(name) else {
                return Ok(Placement::Unresolved(format!(
                    "range 的字段 `{name}` 不在类型 {target_id} 的属性里"
                )));
            };
            let mut placed = false;
            if let Some(min) = constraint.params.get(1).filter(|v| !is_unbounded(v)) {
                shape.push("sh:minInclusive", turtle_literal(min));
                placed = true;
            }
            if let Some(max) = constraint.params.get(2).filter(|v| !is_unbounded(v)) {
                shape.push("sh:maxInclusive", turtle_literal(max));
                placed = true;
            }
            if !placed {
                return Ok(Placement::Unresolved(
                    "range 两端都没给边界".to_owned(),
                ));
            }
            Ok(Placement::Placed(shape))
        }
        ConstraintKind::Enum => {
            if constraint.params.len() < 2 {
                return Ok(Placement::Unresolved(
                    "enum 缺少取值参数".to_owned(),
                ));
            }
            let name = &constraint.params[0];
            let Some(mut shape) = property_shape_for(name) else {
                return Ok(Placement::Unresolved(format!(
                    "enum 的字段 `{name}` 不在类型 {target_id} 的属性里"
                )));
            };
            let mut literals = Vec::new();
            for value in &constraint.params[1..] {
                literals.push(turtle_literal(value));
            }
            shape.push("sh:in", format!("( {} )", literals.join(" ")));
            Ok(Placement::Placed(shape))
        }
        ConstraintKind::Regex => {
            let Some(name) = field else {
                return Ok(Placement::Unresolved("regex 缺少字段参数".to_owned()));
            };
            let Some(mut shape) = property_shape_for(name) else {
                return Ok(Placement::Unresolved(format!(
                    "regex 的字段 `{name}` 不在类型 {target_id} 的属性里"
                )));
            };
            let Some(pattern) = constraint.params.get(1) else {
                return Ok(Placement::Unresolved(
                    "regex 缺少模式参数".to_owned(),
                ));
            };
            shape.push("sh:pattern", turtle_literal(pattern));
            Ok(Placement::Placed(shape))
        }
        ConstraintKind::Cardinality => {
            let Some(relation_name) = field else {
                return Ok(Placement::Unresolved(
                    "cardinality 缺少关系名参数".to_owned(),
                ));
            };
            if schema.resolve_relation(relation_name).is_none() {
                return Ok(Placement::Unresolved(format!(
                    "cardinality 的关系 `{relation_name}` 不在 schema 里"
                )));
            }
            // 「每个源至少/至多几条关系」= 对同一源上的关系实例计数，SHACL Core 无聚合断言。
            Ok(Placement::Unsupported(
                "relation-cardinality",
                "跨实例基数需要聚合计数，SHACL Core 无等价断言；关系实例自身的 onto:from/onto:to 已由关系形状覆盖",
            ))
        }
        ConstraintKind::Acyclic => Ok(Placement::Unsupported(
            "acyclic-cycle",
            "无环需要全图可达性，SHACL Core 没有等价断言（SHACL-SPARQL 不在 v1 范围）",
        )),
        ConstraintKind::Disjoint => Ok(Placement::Unsupported(
            "disjoint-types",
            "类型互斥需要跨节点计数，SHACL Core 没有等价断言",
        )),
        ConstraintKind::NoOverlap => Ok(Placement::Unsupported(
            "no-overlap-time",
            "时态区间不重叠需要比较两个属性值，SHACL Core 没有等价断言",
        )),
    }
}


/// 不可表达 / 解析不到的约束：留一条说明性 NodeShape（brief #187「每个约束一条 shape」）。
fn explain_shape(
    constraint: &ConstraintDef,
    schema: &Schema,
    reason: &str,
) -> Result<Shape, OntoError> {
    let mut shape = Shape::new(constraint_shape_iri(&constraint.id)?, "sh:NodeShape");
    shape.push(
        "rdfs:comment",
        turtle_literal(&format!(
            "{} 约束 {} 的 on={} 无法映射为 SHACL Core 断言：{reason}（02 §10.2：不一致时以内核为准）",
            kernel_code(constraint.kind),
            constraint.id,
            constraint.target
        )),
    );
    if schema.resolve_type(&constraint.target).is_some()
        || schema.resolve_relation(&constraint.target).is_some()
    {
        shape.push("sh:targetClass", class_iri(&schema.qualify(&constraint.target))?);
    }
    Ok(shape)
}

/// 约束谓词 → 它守的内核诊断码（03 §4 / 02 §5.1）。
fn kernel_code(kind: ConstraintKind) -> &'static str {
    match kind {
        ConstraintKind::Require
        | ConstraintKind::Range
        | ConstraintKind::Enum
        | ConstraintKind::Regex => "ONTO-TYPE-001",
        ConstraintKind::Unique => "ONTO-KEY-001",
        ConstraintKind::Acyclic => "ONTO-CYCLE-001",
        ConstraintKind::Disjoint => "ONTO-REF-001",
        ConstraintKind::Cardinality => "ONTO-CARD-001",
        ConstraintKind::NoOverlap => "ONTO-TIME-001",
    }
}

fn is_unbounded(value: &str) -> bool {
    matches!(value.trim(), "" | "*")
}

/// 短名撞车：数据图 IRI 用短名展开（与 JSON-LD 的 `@vocab` 对齐），
/// 不同命名空间下的同名类型/属性会落成同一个 IRI —— 已声明，不静默。
fn note_vocab_collisions(schema: &Schema, sink: &mut LossSink) {
    let mut type_names: BTreeMap<&str, usize> = BTreeMap::new();
    for type_def in schema.types() {
        *type_names.entry(type_def.name.as_str()).or_default() += 1;
    }
    let mut property_names: BTreeMap<&str, usize> = BTreeMap::new();
    for property in schema.properties() {
        *property_names.entry(property.name.as_str()).or_default() += 1;
    }
    // 同名属性跨类型是常态（每个类型都可以有 `code`），只有同**类型**下的重复才是真撞车；
    // 类型短名重复必然撞车。
    if type_names.values().any(|count| *count > 1) {
        sink.note("vocab-collision", None);
    }
}

fn note_graph_losses(g: &Graph, schema: &Schema, sink: &mut LossSink) {
    if !schema.types().next().is_none() {
        // 每个类型都用 sh:closed 近似闭世界；与内核的闭世界不完全等价（02 §10.2）。
        sink.note("closed-world", None);
    }
    if g.entity_count() > 0 || g.relation_count() > 0 {
        sink.note("instance-data", None);
    }
    if g.assertion_count() > 0 {
        sink.note("assertions", None);
    }
    if schema
        .namespaces()
        .any(|namespace| !namespace.iri_base.is_empty())
    {
        sink.note("namespace-iri-base", None);
    }
    let mut evidence = false;
    let mut temporal = false;
    for id in g.entity_ids() {
        if let Some(entity) = g.entity(id) {
            evidence |= !entity.evidence_refs.is_empty();
            temporal |= entity.temporal != Bitemporal::new();
        }
    }
    for id in g.relation_ids() {
        if let Some(relation) = g.relation(id) {
            evidence |= !relation.evidence_refs.is_empty();
            temporal |= relation.temporal != Bitemporal::new();
        }
    }
    if evidence {
        sink.note("evidence", None);
    }
    if temporal {
        sink.note("temporal", None);
    }
}
