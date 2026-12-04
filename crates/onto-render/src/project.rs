//! 五个视图的投影（02-设计.md §11.2、03-接口与命令.md §2.2）。
//!
//! 每个视图都是"图模型 → 节点/边集合"的**纯函数**，且必须显式声明**视图边界**：
//! 什么内容属于该视图（进图），什么不属于（不进图，但也不是丢——视图作用域就那么大）。
//!
//! | 视图 | 节点 | 边 | 视图边界（不表达的构造） |
//! |---|---|---|---|
//! | `schema` | 类型、属性、约束 | 关系签名、属性归属、`extends`、约束目标 | 命名空间与前缀（只体现在类型 id 里）；属性值域之外的元数据 |
//! | `instance` | 实体 | 关系实例 | 没有路径筛选（v1 渲染整个实例子图，见 handoff 的"未做"） |
//! | `evidence` | 断言、断言主体、带证据的实体/关系、证据、证据来源 | `asserts`、`evidenced_by`、`from`、`resolves_to` | 证据正文（只有引用字符串，模型里没有正文） |
//! | `state` | 声明过 `@status` 的实体所属类型、状态值 | `type --status--> 状态` | **迁移声明**：v1 语言里没有 transition 构造，所以迁移边恒为 0（这是模型表达力，不是丢弃） |
//! | `impact` | 类型、属性、关系签名、约束 | `declared_in`、`src`/`dst`、`extends`、约束目标 | 具体变更集（v1 给全模型影响面，变更集由 `diff` 提供，见 handoff） |
//!
//! **装不下的内容一律记 `ONTO-EXPORT-001`**（R4）：边端点未声明、约束目标定位不了、
//! 明细行超上限。视图作用域之外的构造不记诊断——否则"干净模型"会被噪声淹没。

use onto_core::api::View;
use onto_core::graph::{Entity, Graph, RelationInstance};
use onto_core::schema::{ConstraintDef, PropertyDef, RelationDef, TypeDef};
use serde_json::Value;

use crate::model::{Projection, RenderEdge, RenderNode};

/// 把一个图投影成某个视图。
pub fn project(graph: &Graph, view: View) -> Projection {
    match view {
        View::Schema => schema_view(graph),
        View::Instance => instance_view(graph),
        View::Evidence => evidence_view(graph),
        View::State => state_view(graph),
        View::Impact => impact_view(graph),
    }
}

/// 值的规范文本（`serde_json` 的紧凑序列化：`BTreeMap` 排序，两次运行字节相同）。
fn value_text(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
}

/// 明细行：多行时由调用方按上限截断（见 `crate::truncate_details`）。
fn push_opt_line(detail: &mut Vec<String>, name: &str, value: Option<&str>) {
    if let Some(value) = value {
        detail.push(format!("{name}: {value}"));
    }
}

/// 加一条边；任一端不在投影里就记 `ONTO-EXPORT-001`（丢弃必报，R4）。
fn edge_if_present(
    projection: &mut Projection,
    from: &str,
    to: &str,
    label: &str,
    what: &str,
) {
    let mut missing = Vec::new();
    if !projection.contains(from) {
        missing.push(from);
    }
    if !projection.contains(to) {
        missing.push(to);
    }
    if missing.is_empty() {
        projection.edge(RenderEdge::new(from, to, label));
        return;
    }
    projection.note_loss(
        from,
        format!(
            "{what} 的边 {from} --{label}--> {to} 在 schema 视图中没有对应节点（未声明：{}）",
            missing.join("、")
        ),
        "先声明缺失的类型/关系，或修正引用；缺声明不是渲染问题，是模型不完整",
    );
}

// ---------------------------------------------------------------------------
// schema 视图
// ---------------------------------------------------------------------------

fn schema_view(graph: &Graph) -> Projection {
    let schema = graph.schema();
    let mut projection = Projection::new(View::Schema);

    let mut types: Vec<&TypeDef> = schema.types().collect();
    types.sort_by(|a, b| a.id.cmp(&b.id));
    for def in &types {
        let mut detail = vec![format!("kind: {}", def.kind.as_str())];
        if def.is_abstract {
            detail.push("abstract: true".to_owned());
        }
        push_opt_line(&mut detail, "extends", def.parent.as_deref());
        push_opt_line(&mut detail, "label", def.label.as_deref());
        let properties = schema
            .properties_of(def.id.as_str())
            .filter(|property| property.owner_type == def.id)
            .count();
        detail.push(format!("properties: {properties}"));
        let constraints = schema
            .constraints()
            .iter()
            .filter(|constraint| constraint.target == def.id)
            .count();
        detail.push(format!("constraints: {constraints}"));
        projection.node(RenderNode::new(def.id.clone(), "type", def.name.clone()).with_detail(detail));
    }

    let mut properties: Vec<&PropertyDef> = schema.properties().collect();
    properties.sort_by(|a, b| a.id.cmp(&b.id));
    for def in &properties {
        projection.node(
            RenderNode::new(
                format!("property:{}", def.id),
                "property",
                format!("{}.{}", short_name(&def.owner_type), def.name),
            )
            .with_detail(property_detail(def)),
        );
        edge_if_present(
            &mut projection,
            &format!("property:{}", def.id),
            &def.owner_type,
            "declared_in",
            "属性归属",
        );
    }

    let mut relations: Vec<&RelationDef> = schema.relations().collect();
    relations.sort_by(|a, b| a.id.cmp(&b.id));
    for def in &relations {
        let label = format!(
            "{} {}->{}",
            def.id,
            def.src_card,
            def.dst_card
        );
        // 关系签名是"类型 → 类型"的边；端点缺声明时不静默丢，退化成节点并记诊断。
        let from_known = projection.contains(&def.from_type);
        let to_known = projection.contains(&def.to_type);
        if from_known && to_known {
            projection.edge(RenderEdge::new(def.from_type.clone(), def.to_type.clone(), label));
        } else {
            let mut detail = vec![format!("from: {}", def.from_type), format!("to: {}", def.to_type)];
            detail.push(format!("src: {}", def.src_card));
            detail.push(format!("dst: {}", def.dst_card));
            if def.acyclic {
                detail.push("acyclic: true".to_owned());
            }
            push_opt_line(&mut detail, "inverse", def.inverse.as_deref());
            projection.node(
                RenderNode::new(format!("relation:{}", def.id), "relation", def.name.clone())
                    .with_detail(detail),
            );
            projection.note_loss(
                &def.id,
                format!(
                    "关系签名 {} 的端点未全部声明（{} -> {}），在 schema 视图中降级成节点而不是边",
                    def.id, def.from_type, def.to_type
                ),
                "先声明两端的类型；降级是显式的，不是丢弃",
            );
        }
    }

    for def in schema.constraints() {
        projection.node(
            RenderNode::new(
                format!("constraint:{}", def.id),
                "constraint",
                format!("{} {}", def.kind.as_str(), short_name(&def.target)),
            )
            .with_detail(constraint_detail(def)),
        );
        attach_constraint(&mut projection, def);
    }

    projection.finish()
}

/// 约束 → 目标：先按类型 id、再按关系签名 id 解析，都解析不到就记有损。
fn attach_constraint(projection: &mut Projection, def: &ConstraintDef) {
    let node_id = format!("constraint:{}", def.id);
    if projection.contains(&def.target)
        && projection
            .nodes
            .iter()
            .any(|node| node.id == def.target && node.kind == "type")
    {
        edge_if_present(projection, &node_id, &def.target, "constraint", "约束目标");
        return;
    }
    // 关系签名目标：约束挂在关系的源端类型上（边就是关系的语义）。
    let relation = projection
        .nodes
        .iter()
        .find(|node| node.kind == "relation" && node.id == format!("relation:{}", def.target))
        .cloned();
    if let Some(relation) = relation {
        // 关系降级成节点时，约束与它连一条边，目标类型不可知就不再猜。
        edge_if_present(projection, &node_id, &relation.id, "constraint", "约束目标");
        return;
    }
    projection.note_loss(
        &def.id,
        format!(
            "约束 {}（{}）的目标 {:?} 既不是已声明类型，也不是已声明关系，无法在 schema 视图中连边",
            def.id,
            def.kind.as_str(),
            def.target
        ),
        "把约束目标写成 `<namespace>:<Type>` 或已声明的关系名（02 §4.2 固定词汇）",
    );
}

fn property_detail(def: &PropertyDef) -> Vec<String> {
    let mut detail = vec![format!("datatype: {}", def.datatype.as_str())];
    detail.push(format!("owner: {}", def.owner_type));
    if def.required {
        detail.push("required: true".to_owned());
    }
    if def.unique {
        detail.push("unique: true".to_owned());
    }
    if !def.enum_values.is_empty() {
        detail.push(format!("enum: {}", def.enum_values.join("|")));
    }
    if let Some(range) = &def.range {
        detail.push(format!(
            "range: {}..{}",
            range.min.as_deref().unwrap_or("*"),
            range.max.as_deref().unwrap_or("*")
        ));
    }
    push_opt_line(&mut detail, "unit", def.unit.as_deref());
    detail
}

fn constraint_detail(def: &ConstraintDef) -> Vec<String> {
    let mut detail = vec![
        format!("kind: {}", def.kind.as_str()),
        format!("target: {}", def.target),
        format!("severity: {}", def.severity.as_str()),
    ];
    if !def.params.is_empty() {
        detail.push(format!("params: {}", def.params.join(", ")));
    }
    if !def.message.is_empty() {
        detail.push(format!("message: {}", def.message));
    }
    detail
}

/// 类型 id 的短名（`pv:Device` → `Device`，无前缀原样返回）。
fn short_name(qualified: &str) -> &str {
    match qualified.rsplit_once(':') {
        Some((_, name)) => name,
        None => qualified,
    }
}

// ---------------------------------------------------------------------------
// instance 视图
// ---------------------------------------------------------------------------

fn instance_view(graph: &Graph) -> Projection {
    let mut projection = Projection::new(View::Instance);

    for entity in graph.entity_ids().filter_map(|id| graph.entity(id)) {
        projection.node(
            RenderNode::new(entity.id.clone(), "entity", short_name(&entity.id))
                .with_detail(entity_detail(entity)),
        );
    }

    let mut relations: Vec<&RelationInstance> = graph
        .relation_ids()
        .filter_map(|id| graph.relation(id))
        .collect();
    relations.sort_by(|a, b| (&a.from, &a.to, &a.type_name).cmp(&(&b.from, &b.to, &b.type_name)));
    for relation in relations {
        let label = format!("{} [{}]", relation.type_name, relation.id);
        edge_if_present(&mut projection, &relation.from, &relation.to, &label, "关系实例");
    }

    projection.finish()
}

fn entity_detail(entity: &Entity) -> Vec<String> {
    let mut detail = vec![format!("type: {}", entity.type_name)];
    push_opt_line(&mut detail, "key", entity.key.as_deref());
    push_opt_line(&mut detail, "status", entity.status.as_deref());
    for (name, value) in &entity.properties {
        detail.push(format!("{name} = {}", value_text(value)));
    }
    if !entity.labels.is_empty() {
        detail.push(format!("labels: {}", entity.labels.join(",")));
    }
    if !entity.evidence_refs.is_empty() {
        detail.push(format!("evidence: {}", entity.evidence_refs.join(",")));
    }
    push_opt_line(
        &mut detail,
        "valid",
        temporal_text(&entity.temporal).as_deref(),
    );
    push_opt_line(&mut detail, "tx", tx_text(&entity.temporal).as_deref());
    detail
}

fn temporal_text(temporal: &onto_core::version::Bitemporal) -> Option<String> {
    if temporal.valid_from.is_none() && temporal.valid_to.is_none() {
        return None;
    }
    Some(format!(
        "{}..{}",
        temporal.valid_from.as_deref().unwrap_or("*"),
        temporal.valid_to.as_deref().unwrap_or("*")
    ))
}

fn tx_text(temporal: &onto_core::version::Bitemporal) -> Option<String> {
    if temporal.tx_from.is_none() && temporal.tx_to.is_none() {
        return None;
    }
    Some(format!(
        "{}..{}",
        temporal.tx_from.as_deref().unwrap_or("*"),
        temporal.tx_to.as_deref().unwrap_or("*")
    ))
}

// ---------------------------------------------------------------------------
// evidence 视图
// ---------------------------------------------------------------------------

fn evidence_view(graph: &Graph) -> Projection {
    let mut projection = Projection::new(View::Evidence);

    for assertion in graph.assertions() {
        let node_id = format!(
            "assertion:{}\u{1}{}\u{1}{}",
            assertion.subject,
            assertion.predicate,
            value_text(&assertion.value)
        );
        let mut detail = vec![
            format!("subject: {}", assertion.subject),
            format!("predicate: {}", assertion.predicate),
            format!("value: {}", value_text(&assertion.value)),
        ];
        push_opt_line(&mut detail, "status", assertion.status.as_deref());
        if assertion.evidence_refs.is_empty() {
            detail.push("evidence: none".to_owned());
        }
        projection.node(
            RenderNode::new(
                node_id.clone(),
                "assertion",
                format!("{} = {}", assertion.predicate, value_text(&assertion.value)),
            )
            .with_detail(detail),
        );
        // 主体节点：断言指向的实体（可以不在图里，例如快照只带断言）。
        projection.node(RenderNode::new(
            format!("subject:{}", assertion.subject),
            "subject",
            assertion.subject.clone(),
        ));
        edge_if_present(
            &mut projection,
            &format!("subject:{}", assertion.subject),
            &node_id,
            "asserts",
            "断言主体",
        );
        for reference in &assertion.evidence_refs {
            attach_evidence(&mut projection, &node_id, reference, graph);
        }
    }

    // 实体/关系上的证据引用同样必须可见（否则"带证据"这件事在视图里会消失）。
    for entity in graph.entity_ids().filter_map(|id| graph.entity(id)) {
        if entity.evidence_refs.is_empty() {
            continue;
        }
        projection.node(
            RenderNode::new(entity.id.clone(), "entity", short_name(&entity.id))
                .with_detail(vec![format!("type: {}", entity.type_name)]),
        );
        for reference in &entity.evidence_refs {
            attach_evidence(&mut projection, &entity.id, reference, graph);
        }
    }
    for relation in graph.relation_ids().filter_map(|id| graph.relation(id)) {
        if relation.evidence_refs.is_empty() {
            continue;
        }
        let node_id = format!("relation:{}", relation.id);
        projection.node(
            RenderNode::new(
                node_id.clone(),
                "relation",
                format!("{} [{}]", relation.type_name, relation.id),
            )
            .with_detail(vec![
                format!("from: {}", relation.from),
                format!("to: {}", relation.to),
            ]),
        );
        for reference in &relation.evidence_refs {
            attach_evidence(&mut projection, &node_id, reference, graph);
        }
    }

    projection.finish()
}

/// 证据引用 → 证据节点 → （可选）来源节点 → （可选）解析到的实体。
///
/// 引用的形态是自由文本（`https://…`、`doc:xxx#sec2`、`E1`、实体标识都合法），
/// 所以拆法写死成两条规则，不猜：
///
/// 1. **只有带片段分隔符 `#` 的引用才有单独的来源节点**：`doc:x#sec2` ⇒ `source:doc:x`。
///    不带宽的引用（如 `E1`）**本身即来源**，再给同一个字符串造一个 `source:` 节点
///    只会让图里出现两个一模一样的框（噪声，不是信息）。
/// 2. **引用恰好等于图里某个实体标识时**，画一条 `resolves_to` 让"证据指向哪个实例"可追。
fn attach_evidence(projection: &mut Projection, subject: &str, reference: &str, graph: &Graph) {
    let evidence_id = format!("evidence:{reference}");
    projection.node(RenderNode::new(
        evidence_id.clone(),
        "evidence",
        reference.to_owned(),
    ));
    edge_if_present(projection, subject, &evidence_id, "evidenced_by", "证据引用");

    let source = reference
        .split_once('#')
        .map(|(prefix, _)| prefix.trim())
        .unwrap_or("");
    if !source.is_empty() {
        let source_id = format!("source:{source}");
        projection.node(RenderNode::new(source_id.clone(), "source", source.to_owned()));
        edge_if_present(projection, &evidence_id, &source_id, "from", "证据来源");
    }

    if graph.entity(reference).is_some() {
        edge_if_present(projection, &evidence_id, reference, "resolves_to", "证据解析");
    }
}

// ---------------------------------------------------------------------------
// state 视图
// ---------------------------------------------------------------------------

fn state_view(graph: &Graph) -> Projection {
    let mut projection = Projection::new(View::State);

    // (类型名, 状态值) → 实体数；BTreeMap 保证输出顺序确定。
    let mut observed: std::collections::BTreeMap<(String, String), usize> =
        std::collections::BTreeMap::new();
    for entity in graph.entity_ids().filter_map(|id| graph.entity(id)) {
        if let Some(status) = &entity.status {
            *observed
                .entry((entity.type_name.clone(), status.clone()))
                .or_default() += 1;
        }
    }

    let mut types: Vec<&String> = observed.keys().map(|(type_name, _)| type_name).collect();
    types.dedup();
    for type_name in types {
        let statuses = observed.keys().filter(|(t, _)| t == type_name).count();
        let entities: usize = observed
            .iter()
            .filter(|((t, _), _)| t == type_name)
            .map(|(_, count)| *count)
            .sum();
        projection.node(
            RenderNode::new(type_name.clone(), "type", short_name(type_name))
                .with_detail(vec![
                    format!("statuses: {statuses}"),
                    format!("entities: {entities}"),
                ]),
        );
    }

    for ((type_name, status), count) in &observed {
        let status_id = format!("status:{type_name}/{status}");
        projection.node(
            RenderNode::new(status_id.clone(), "status", status.clone()).with_detail(vec![
                format!("type: {type_name}"),
                format!("entities: {count}"),
            ]),
        );
        edge_if_present(&mut projection, type_name, &status_id, "status", "状态归属");
    }

    projection.finish()
}

// ---------------------------------------------------------------------------
// impact 视图
// ---------------------------------------------------------------------------

fn impact_view(graph: &Graph) -> Projection {
    let schema = graph.schema();
    let mut projection = Projection::new(View::Impact);

    let mut types: Vec<&TypeDef> = schema.types().collect();
    types.sort_by(|a, b| a.id.cmp(&b.id));
    for def in &types {
        projection.node(RenderNode::new(def.id.clone(), "type", def.name.clone()));
    }
    let mut properties: Vec<&PropertyDef> = schema.properties().collect();
    properties.sort_by(|a, b| a.id.cmp(&b.id));
    for def in &properties {
        projection.node(RenderNode::new(
            format!("property:{}", def.id),
            "property",
            format!("{}.{}", short_name(&def.owner_type), def.name),
        ));
    }
    let mut relations: Vec<&RelationDef> = schema.relations().collect();
    relations.sort_by(|a, b| a.id.cmp(&b.id));
    for def in &relations {
        projection.node(RenderNode::new(
            format!("relation:{}", def.id),
            "relation",
            def.name.clone(),
        ));
    }
    for def in schema.constraints() {
        projection.node(RenderNode::new(
            format!("constraint:{}", def.id),
            "constraint",
            format!("{} {}", def.kind.as_str(), short_name(&def.target)),
        ));
    }

    // 依赖方向：依赖者 → 被依赖者。改被依赖者时，入边来源就是"受影响面"。
    for def in &properties {
        edge_if_present(
            &mut projection,
            &format!("property:{}", def.id),
            &def.owner_type,
            "declared_in",
            "属性归属",
        );
    }
    for def in &relations {
        let node_id = format!("relation:{}", def.id);
        edge_if_present(&mut projection, &node_id, &def.from_type, "src", "关系源端");
        edge_if_present(&mut projection, &node_id, &def.to_type, "dst", "关系目标端");
    }
    for def in &types {
        if let Some(parent) = &def.parent {
            edge_if_present(&mut projection, parent, &def.id, "extends", "继承");
        }
    }
    for def in &schema.constraints().to_vec() {
        attach_constraint(&mut projection, def);
    }

    // 影响面：每个节点被多少个不同节点依赖（入边来源去重计数），写进明细。
    let mut dependents: std::collections::BTreeMap<&str, std::collections::BTreeSet<&str>> =
        std::collections::BTreeMap::new();
    for edge in &projection.edges {
        dependents
            .entry(edge.to.as_str())
            .or_default()
            .insert(edge.from.as_str());
    }
    let counts: std::collections::BTreeMap<String, usize> = dependents
        .into_iter()
        .map(|(to, from)| (to.to_owned(), from.len()))
        .collect();
    for node in &mut projection.nodes {
        let count = counts.get(node.id.as_str()).copied().unwrap_or(0);
        node.detail.push(format!("dependents: {count}"));
    }

    projection.finish()
}
