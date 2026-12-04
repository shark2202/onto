//! JSON-LD → `Graph`（02-设计.md §10.1；判据 04-验收与测试.md AC-07）。
//!
//! 导入只认本 crate 自己导出的形态（[`super::export`] 的映射表），因此**不接受**
//! 也无法还原的结构一律报错，不降级、不静默丢（05 Q-12 / R3）：
//!
//! - 字节不是合法 JSON ⇒ `ONTO-PARSE-001`；
//! - `@context` 与模型命名空间推导出的上下文不一致、顶层/节点出现未知保留成员、
//!   缺 `onto:schema`、kind 与字段不匹配、枚举取值非法、标识重复 ⇒ `ONTO-EXPORT-001`。
//!
//! 恢复顺序与 `@graph` 内的节点顺序无关：先收齐实体，再收关系，最后把关系挂上
//! 邻接表；同一份输入两次导入得到相同的 `Graph`（`Graph` 内部容器是 `BTreeMap`）。
//!
//! # 关系节点认什么形态
//!
//! 只认**标准 RDF 具体化**（与 [`super::export`] 同形）：`@id` = 关系标识的百分号
//! 编码（[`super::rdf::reification_iri`] 的逆）、`@type` = `["rdf:Statement", <关系类>]`、
//! 被描述的三元组由 `rdf:subject` / `rdf:predicate` / `rdf:object` 给出。`type_name`
//! 从 `@type` 里的关系类还原（`rdf:predicate` 是展开后的 IRI，不可逆）；镜像位置
//! （`rdf:subject` ↔ `onto:from`、`rdf:object` ↔ `onto:to`）必须一致，否则报错。

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use onto_core::api::{OntoError, Severity, SourceSpan};
use onto_core::graph::{Assertion, Entity, Graph, RelationInstance};
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, Namespace, PropertyDef, RelationDef, Schema,
    TypeDef, TypeKind,
};
use onto_core::version::Bitemporal;

use super::rdf;
use super::{
    diagnostic_to_error, is_reserved_prefix, parse_error, unsupported, Vocabulary,
    ASSERTIONS_KEY, ENTITY_KEY, EVIDENCE_KEY, FROM_KEY, KIND_ENTITY, KIND_KEY, KIND_RELATION,
    LABEL_KEY, OBJECT_KEY, PREDICATE_KEY, RESERVED_TOP_KEYS, SCHEMA_KEY, SPAN_KEY,
    STATEMENT_TYPE_KEY, STATUS_KEY, SUBJECT_KEY, TO_KEY, TX_FROM_KEY, TX_TO_KEY, VALID_FROM_KEY,
    VALID_TO_KEY,
};

/// 解析 JSON-LD 字节，还原成与导出前同构的 [`Graph`]。
///
/// 端到端判据（AC-07）：`import_jsonld(&export_jsonld_bytes(&g)?) == Ok(g)`。
pub fn import_jsonld(bytes: &[u8]) -> Result<Graph, OntoError> {
    let document: Value = serde_json::from_slice(bytes)
        .map_err(|e| parse_error(format!("JSON-LD 不是合法 JSON：{e}")))?;
    let top = document.as_object().ok_or_else(|| {
        unsupported(
            "JSON-LD 顶层必须是对象",
            "用 onto export --format jsonld 生成的文件做导入，不要手工拼接顶层数组",
        )
    })?;

    for key in top.keys() {
        if !RESERVED_TOP_KEYS.contains(&key.as_str()) {
            return Err(unsupported(
                format!("顶层成员 {key} 无法还原为模型"),
                format!("删除 {key}，或改用支持它的版本导入（本实现只认 {}）", RESERVED_TOP_KEYS.join(" / ")),
            ));
        }
    }

    let context = top.get("@context").ok_or_else(|| {
        unsupported(
            "缺少 @context，无法确定谓词展开基准",
            "从导出结果重新生成，不要删 @context",
        )
    })?;

    let schema_value = top.get(SCHEMA_KEY).ok_or_else(|| {
        unsupported(
            format!("缺少 {SCHEMA_KEY}，类型层无法还原"),
            "从导出结果重新生成；schema 段是本格式的必备成员",
        )
    })?;
    let schema = parse_schema(schema_value)?;

    // `@context` 由模型生成（02 §10.1 v1.1），所以只能先还原 schema 再校验：
    // 固定常量已不存在，校验的是「与这个模型应该得到的上下文是否一致」。
    let vocabulary = Vocabulary::from_schema(&schema)?;
    check_context(context, &vocabulary, &schema)?;

    let nodes = top
        .get("@graph")
        .ok_or_else(|| {
            unsupported("缺少 @graph，实例层无法还原", "从导出结果重新生成；空图也必须给出 @graph: []")
        })?
        .as_array()
        .ok_or_else(|| unsupported("@graph 必须是数组", "把节点放进 @graph 数组里"))?;

    let parsed: Vec<ParsedNode> = nodes
        .iter()
        .map(|node| {
            let object = node.as_object().ok_or_else(|| {
                unsupported("@graph 的每个节点必须是对象", "检查是否混入了字符串或数组节点")
            })?;
            ParsedNode::parse(object, &vocabulary)
        })
        .collect::<Result<_, _>>()?;

    let mut graph = Graph::new(schema);
    // 两遍：实体先落，关系后落，因此节点顺序不影响结果。
    for node in parsed.iter().filter(|n| n.kind == Kind::Entity) {
        graph
            .add_entity(node.to_entity()?)
            .map_err(diagnostic_to_error)?;
    }
    for node in parsed.iter().filter(|n| n.kind == Kind::Relation) {
        graph
            .add_relation(node.to_relation()?)
            .map_err(diagnostic_to_error)?;
    }
    if graph.entity_count() + graph.relation_count() != parsed.len() {
        return Err(unsupported(
            format!(
                "节点数不一致：解析 {} 个，落入图 {} 个",
                parsed.len(),
                graph.entity_count() + graph.relation_count()
            ),
            "这是内部缺陷；请附输入文件报给维护者",
        ));
    }

    // 断言（顶层 `onto:assertions`）；缺键视为空（向 W2a/W2c 之前没有断言段的字节兼容）。
    // `add_assertion` 自己维持 `sort_key` 升序，所以数组顺序不影响结果。
    for item in objects(top, ASSERTIONS_KEY, "顶层")? {
        let assertion = parse_assertion(item)?;
        graph.add_assertion(assertion);
    }

    Ok(graph)
}

/// 校验文档 `@context` 与模型命名空间推导出的上下文一致。
///
/// 判据不是「字节相等」而是**该一致的必须一致**：`@version` 必须是 1.1、`@vocab` 必须
/// 等于默认命名空间的 IRI、模型里每个前缀必须以同一个 IRI 出现在 `@context`。
/// 文档可以多声明前缀（不参与模型还原），但不许少声明、也不许改 IRI——那会让
/// `@id` / `@type` 展开到别处，回读就不再是同构的（AC-07）。
fn check_context(context: &Value, vocabulary: &Vocabulary, schema: &Schema) -> Result<(), OntoError> {
    let object = context.as_object().ok_or_else(|| {
        unsupported(
            "@context 必须是内联对象",
            "远程上下文（字符串或 URL）会引入网络依赖，本实现不接受（02 §10.1）",
        )
    })?;
    let version = object.get("@version").and_then(Value::as_f64);
    if version != Some(crate::jsonld::CONTEXT_VERSION) {
        return Err(unsupported(
            format!(
                "@context 的 @version 必须是 {}（实际 {:?}）",
                crate::jsonld::CONTEXT_VERSION,
                object.get("@version")
            ),
            "用 onto export --format jsonld 重新导出；AC-22 要求声明 JSON-LD 1.1",
        ));
    }
    let vocab = object.get("@vocab").and_then(Value::as_str);
    if vocab != Some(vocabulary.vocab.as_str()) {
        return Err(unsupported(
            format!(
                "@context 的 @vocab 与模型默认命名空间的 IRI 不一致（期望 {}，实际 {:?}）",
                vocabulary.vocab, vocab
            ),
            "用 onto export --format jsonld 重新导出；@vocab 必须由模型命名空间生成",
        ));
    }
    // 只要求**模型**的命名空间（保留前缀是导出侧的规则；文档把 onto: 绑到别处
    // 不影响模型还原，因为 @id/@type 是按字面读回来的）。
    for namespace in schema.namespaces() {
        let (prefix, iri) = (&namespace.prefix, &namespace.iri_base);
        let declared = object.get(prefix).and_then(Value::as_str);
        if declared != Some(iri.as_str()) {
            return Err(unsupported(
                format!(
                    "@context 缺少前缀声明或 IRI 不一致：{prefix} 期望 {iri}，实际 {declared:?}"
                ),
                "用 onto export --format jsonld 重新导出；每个模型前缀都必须映射到它自己的 IRI",
            )
            .with_subject(prefix.clone()));
        }
    }
    Ok(())
}

/// 断言：复用 `Assertion::from_json`，但把内部码统一收敛成 `ONTO-EXPORT-001`
/// （本格式对外的契约：无法还原的字节一律是导出错误，不是存储错误）。
fn parse_assertion(object: &Map<String, Value>) -> Result<Assertion, OntoError> {
    let subject = object
        .get("subject")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    Assertion::from_json(&Value::Object(object.clone())).map_err(|error| {
        let mapped = unsupported(
            format!("断言无法还原：{}", error.message),
            error
                .hint
                .unwrap_or_else(|| "从导出结果重新生成；断言需 subject / predicate / value".to_owned()),
        );
        if subject.is_empty() {
            mapped
        } else {
            mapped.with_subject(subject)
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Entity,
    Relation,
}

struct ParsedNode {
    id: String,
    type_name: String,
    kind: Kind,
    from: Option<String>,
    to: Option<String>,
    key: Option<String>,
    labels: Vec<String>,
    status: Option<String>,
    evidence_refs: Vec<String>,
    properties: BTreeMap<String, Value>,
    temporal: Bitemporal,
    span: Option<SourceSpan>,
}

impl ParsedNode {
    fn parse(object: &Map<String, Value>, vocabulary: &Vocabulary) -> Result<Self, OntoError> {
        let raw_id = required_str(object, "@id", "@graph 节点")?;
        let kind_text = required_str(object, KIND_KEY, &format!("节点 {raw_id}"))?;
        let kind = match kind_text.as_str() {
            KIND_ENTITY => Kind::Entity,
            KIND_RELATION => Kind::Relation,
            other => {
                return Err(unsupported(
                    format!("节点 {raw_id} 的 {KIND_KEY} = {other} 不是已知取值"),
                    format!("只能是 {KIND_ENTITY} 或 {KIND_RELATION}"),
                )
                .with_subject(raw_id))
            }
        };

        // 关系节点是**标准 RDF 具体化**：`@id` = 具体化 IRI（关系标识的双射百分号编码）、
        // `@type` = `rdf:Statement`，被描述的三元组由 `rdf:subject` / `rdf:predicate` /
        // `rdf:object` 三个位置给出（与 `export` / `rdf::project` 同一形状）。
        let (id, type_name, from, to) = match kind {
            Kind::Relation => {
                let declared = required_types(object, &raw_id)?;
                // `@type` = `["rdf:Statement", <关系类>]`：具体化声明 + 关系的类。
                // 关系类是 `type_name` 的**无损携带者**（`rdf:predicate` 是展开后的
                // IRI，不可逆，所以不能拿它当 type_name）。
                if !declared.iter().any(|t| t == STATEMENT_TYPE_KEY) {
                    return Err(unsupported(
                        format!("关系节点 {raw_id} 的 @type 里没有 {STATEMENT_TYPE_KEY}"),
                        "关系用标准 RDF 具体化表示：@type 必须包含 rdf:Statement 与关系类（如 [\"rdf:Statement\", \"located_at\"]）",
                    )
                    .with_subject(raw_id));
                }
                let classes: Vec<&String> = declared
                    .iter()
                    .filter(|name| *name != STATEMENT_TYPE_KEY)
                    .collect();
                if classes.len() != 1 {
                    return Err(unsupported(
                        format!(
                            "关系节点 {raw_id} 的 @type 除 {STATEMENT_TYPE_KEY} 之外恰好只能有一个关系类，实际 {} 个",
                            classes.len()
                        ),
                        "关系类用来还原 type_name；多一个少一个都无法无损回读",
                    )
                    .with_subject(raw_id));
                }
                let type_name = classes[0].clone();
                let id = rdf::relation_id_from_reification(&raw_id).ok_or_else(|| {
                    unsupported(
                        format!("关系节点 {raw_id} 的 @id 不是本格式的具体化 IRI"),
                        format!(
                            "@id 必须是 {} 加关系标识的百分号编码（由 onto export 生成，见 02 §19.3.1）",
                            rdf::REIFICATION_BASE
                        ),
                    )
                    .with_subject(raw_id.clone())
                })?;
                // `rdf:predicate` 是镜像（写出来就为了让 RDF 图的三元组闭合），必须等于
                // 关系类展开后的 IRI。不一致就是两个真相，不静默取一个。
                let predicate = required_iri_ref(object, PREDICATE_KEY, &raw_id)?;
                let expected = vocabulary.expand(&type_name, PREDICATE_KEY, &id)?;
                if predicate != expected {
                    return Err(unsupported(
                        format!(
                            "关系节点 {raw_id} 的 {PREDICATE_KEY} = {predicate} 与关系类 {type_name} 展开后不一致（期望 {expected}）"
                        ),
                        "具体化位置必须与 @type 里的关系类同指一个谓词；从导出结果重新生成",
                    )
                    .with_subject(raw_id));
                }
                let from = required_iri_ref(object, SUBJECT_KEY, &raw_id)?;
                let to = required_iri_ref(object, OBJECT_KEY, &raw_id)?;
                // 属性图视图的两个边谓词必须与 rdf:subject / rdf:object 同指一处。
                // 不一致就是「两个真相」，宁可报错也不静默取一个。
                for (edge_key, position_key, position) in [
                    (FROM_KEY, SUBJECT_KEY, from.as_str()),
                    (TO_KEY, OBJECT_KEY, to.as_str()),
                ] {
                    if let Some(edge) = optional_iri_ref(object, edge_key, &raw_id)? {
                        if edge != position {
                            return Err(unsupported(
                                format!(
                                    "关系节点 {raw_id} 的 {edge_key} = {edge} 与 {position_key} = {position} 不一致"
                                ),
                                "具体化位置与属性图边谓词必须同指一处；从导出结果重新生成",
                            )
                            .with_subject(raw_id));
                        }
                    }
                }
                (id, type_name, Some(from), Some(to))
            }
            Kind::Entity => {
                let types = required_types(object, &raw_id)?;
                if types.len() != 1 || types[0] == STATEMENT_TYPE_KEY {
                    return Err(unsupported(
                        format!(
                            "实体节点 {raw_id} 的 @type 必须恰好是一个类型名，实际 {types:?}"
                        ),
                        "实体只带自己的类；rdf:Statement 与多类型只出现在关系节点上",
                    )
                    .with_subject(raw_id.clone()));
                }
                let type_name = types[0].clone();
                for key in [SUBJECT_KEY, PREDICATE_KEY, OBJECT_KEY, FROM_KEY, TO_KEY] {
                    if object.contains_key(key) {
                        return Err(unsupported(
                            format!("节点 {raw_id} 标为实体却带 {key}"),
                            format!("关系位置只写在 {KIND_RELATION} 节点上"),
                        )
                        .with_subject(raw_id.clone()));
                    }
                }
                (raw_id, type_name, None, None)
            }
        };
        let key = optional_str(object, ENTITY_KEY, &id)?;
        let status = optional_str(object, STATUS_KEY, &id)?;
        let labels = string_array(object, LABEL_KEY, &id)?;
        let evidence_refs = string_array(object, EVIDENCE_KEY, &id)?;

        let temporal = Bitemporal {
            valid_from: optional_str(object, VALID_FROM_KEY, &id)?,
            valid_to: optional_str(object, VALID_TO_KEY, &id)?,
            tx_from: optional_str(object, TX_FROM_KEY, &id)?,
            tx_to: optional_str(object, TX_TO_KEY, &id)?,
        };

        let span = match object.get(SPAN_KEY) {
            None => None,
            Some(value) => Some(serde_json::from_value::<SourceSpan>(value.clone()).map_err(|e| {
                unsupported(
                    format!("节点 {id} 的 {SPAN_KEY} 不合法：{e}"),
                    "span 需要 file / line / column（可选 len）",
                )
                .with_subject(id.clone())
            })?),
        };

        // 其余键都是属性；保留谓词已在上面取走，所以这里只可能撞上「本 kind 不支持」的保留谓词。
        let reserved = super::RESERVED_NODE_KEYS;
        let mut properties = BTreeMap::new();
        for (name, value) in object {
            if reserved.contains(&name.as_str()) {
                continue;
            }
            if name.starts_with('@') {
                return Err(unsupported(
                    format!("节点 {id} 出现未知 JSON-LD 关键字 {name}"),
                    "只认 @id / @type；其余 @ 关键字本实现无法还原，不静默丢弃",
                )
                .with_subject(id));
            }
            if is_reserved_prefix(name) {
                return Err(unsupported(
                    format!("节点 {id} 出现未知保留谓词 {name}"),
                    "本实现不认识的保留谓词（onto:/prov:/time:/xsd:/sh:）不静默丢弃：删除它，或报给维护者新增映射",
                )
                .with_subject(id));
            }
            properties.insert(name.clone(), value.clone());
        }

        match kind {
            Kind::Entity => {}
            Kind::Relation => {
                if key.is_some() || !labels.is_empty() || status.is_some() {
                    return Err(unsupported(
                        format!("关系节点 {id} 带 {ENTITY_KEY}/{LABEL_KEY}/{STATUS_KEY}，v1 关系无这些字段"),
                        "这些字段只属于实体；请从关系节点删掉，或把它改成实体",
                    )
                    .with_subject(id));
                }
            }
        }

        Ok(Self {
            id,
            type_name,
            kind,
            from,
            to,
            key,
            labels,
            status,
            evidence_refs,
            properties,
            temporal,
            span,
        })
    }

    fn to_entity(&self) -> Result<Entity, OntoError> {
        let mut entity = Entity::new(self.id.clone(), self.type_name.clone());
        entity.key = self.key.clone();
        entity.labels = self.labels.clone();
        entity.status = self.status.clone();
        entity.evidence_refs = self.evidence_refs.clone();
        entity.properties = self.properties.clone();
        entity.temporal = self.temporal.clone();
        entity.span = self.span.clone();
        Ok(entity)
    }

    fn to_relation(&self) -> Result<RelationInstance, OntoError> {
        let (Some(from), Some(to)) = (self.from.as_ref(), self.to.as_ref()) else {
            return Err(unsupported(
                format!("关系节点 {} 缺少端点", self.id),
                "关系节点必须同时给出两端标识",
            )
            .with_subject(self.id.clone()));
        };
        let mut relation = RelationInstance::new(
            self.id.clone(),
            self.type_name.clone(),
            from.clone(),
            to.clone(),
        );
        relation.properties = self.properties.clone();
        relation.evidence_refs = self.evidence_refs.clone();
        relation.temporal = self.temporal.clone();
        relation.span = self.span.clone();
        Ok(relation)
    }
}

fn parse_schema(value: &Value) -> Result<Schema, OntoError> {
    const KEYS: &[&str] = &[
        "defaultNamespace",
        "namespaces",
        "types",
        "properties",
        "relations",
        "constraints",
    ];
    let object = value.as_object().ok_or_else(|| {
        unsupported(format!("{SCHEMA_KEY} 必须是对象"), "从导出结果重新生成 schema 段")
    })?;
    for key in object.keys() {
        if !KEYS.contains(&key.as_str()) {
            return Err(unsupported(
                format!("{SCHEMA_KEY} 出现未知成员 {key}"),
                format!("只认 {}", KEYS.join(" / ")),
            ));
        }
    }

    let default_namespace = required_str(object, "defaultNamespace", SCHEMA_KEY)?;
    let mut schema = Schema::new(default_namespace);

    for item in objects(object, "namespaces", SCHEMA_KEY)? {
        let namespace = Namespace::new(
            required_str(item, "id", "namespace")?,
            required_str(item, "prefix", "namespace")?,
            required_str(item, "iriBase", "namespace")?,
        );
        if schema.namespace(&namespace.prefix).is_some() {
            return Err(unsupported(
                format!("命名空间前缀 {} 重复", namespace.prefix),
                "同一前缀只能声明一次；合并重复声明后再导入",
            )
            .with_subject(namespace.id));
        }
        schema.add_namespace(namespace);
    }

    for item in objects(object, "types", SCHEMA_KEY)? {
        let id = required_str(item, "id", "type")?;
        let name = required_str(item, "name", &format!("类型 {id}"))?;
        let kind_text = required_str(item, "kind", &format!("类型 {id}"))?;
        let kind = TypeKind::parse(&kind_text).ok_or_else(|| {
            unsupported(
                format!("类型 {id} 的 kind = {kind_text} 不是已知取值"),
                "kind 只能是 entity / relation / event / state",
            )
            .with_subject(id.clone())
        })?;
        let mut def = TypeDef::new(id.clone(), name, kind);
        def.label = optional_str(item, "label", &id)?;
        def.description = optional_str(item, "description", &id)?;
        def.parent = optional_str(item, "parent", &id)?;
        def.is_abstract = optional_bool(item, "abstract", &id)?.unwrap_or(false);
        def.span = optional_span(item, "span", &id)?;
        if schema.resolve_type(&def.id).is_some() {
            return Err(unsupported(
                format!("类型 {id} 重复声明"),
                "同一限定名只能声明一次；合并重复声明后再导入",
            )
            .with_subject(id));
        }
        schema.add_type(def);
    }

    for item in objects(object, "properties", SCHEMA_KEY)? {
        let def = parse_property(item)?;
        if schema.property(&def.id).is_some() {
            return Err(unsupported(
                format!("属性 {} 重复声明", def.id),
                "同一限定名只能声明一次；合并重复声明后再导入",
            )
            .with_subject(def.id));
        }
        schema.add_property(def);
    }

    for item in objects(object, "relations", SCHEMA_KEY)? {
        let id = required_str(item, "id", "relation")?;
        let mut def = RelationDef::new(
            id.clone(),
            required_str(item, "name", &format!("关系 {id}"))?,
            required_str(item, "fromType", &format!("关系 {id}"))?,
            required_str(item, "toType", &format!("关系 {id}"))?,
        );
        def.src_card = parse_cardinality(item, "srcCard", &id)?;
        def.dst_card = parse_cardinality(item, "dstCard", &id)?;
        def.acyclic = optional_bool(item, "acyclic", &id)?.unwrap_or(false);
        def.inverse = optional_str(item, "inverse", &id)?;
        if schema.resolve_relation(&def.id).is_some() {
            return Err(unsupported(
                format!("关系 {id} 重复声明"),
                "同一限定名只能声明一次；合并重复声明后再导入",
            )
            .with_subject(id));
        }
        schema.add_relation(def);
    }

    let mut seen_constraints: BTreeMap<String, ()> = BTreeMap::new();
    for item in objects(object, "constraints", SCHEMA_KEY)? {
        let id = required_str(item, "id", "constraint")?;
        let kind_text = required_str(item, "kind", &format!("约束 {id}"))?;
        let kind = ConstraintKind::parse(&kind_text).ok_or_else(|| {
            unsupported(
                format!("约束 {id} 的 kind = {kind_text} 不是已知谓词"),
                "谓词见 02 §4.2（require / unique / range / enum / regex / acyclic / disjoint / cardinality / no_overlap）",
            )
            .with_subject(id.clone())
        })?;
        let mut def = ConstraintDef::new(
            id.clone(),
            kind,
            required_str(item, "target", &format!("约束 {id}"))?,
        );
        def.params = string_array(item, "params", &id)?;
        let severity_text = required_str(item, "severity", &format!("约束 {id}"))?;
        def.severity = Severity::parse(&severity_text).ok_or_else(|| {
            unsupported(
                format!("约束 {id} 的 severity = {severity_text} 不是已知级别"),
                "severity 只能是 error / warning / info",
            )
            .with_subject(id.clone())
        })?;
        def.message = required_str(item, "message", &format!("约束 {id}"))?;
        if seen_constraints.insert(def.id.clone(), ()).is_some() {
            return Err(unsupported(
                format!("约束 {id} 重复声明"),
                "同一约束标识只能声明一次",
            )
            .with_subject(id));
        }
        schema.add_constraint(def);
    }

    Ok(schema)
}

/// 属性定义：复用 `PropertyDef::from_json`（与 02 §6.1 同一套字段名），
/// 错误码统一收敛成 `ONTO-EXPORT-001`。
///
/// `datatype` 的 enum/ref/list、`range` 双端、`enum_values`、`unit`、`span` 都由内核
/// 那份解析器负责，本层不重写第二遍（两处解析必然漂移）。
fn parse_property(object: &Map<String, Value>) -> Result<PropertyDef, OntoError> {
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    PropertyDef::from_json(&Value::Object(object.clone())).map_err(|error| {
        let mapped = unsupported(
            format!("属性定义无法还原：{}", error.message),
            error.hint.unwrap_or_else(|| {
                "从导出结果重新生成；属性需 id / owner_type / name / datatype".to_owned()
            }),
        );
        if id.is_empty() {
            mapped
        } else {
            mapped.with_subject(id)
        }
    })
}

/// 可选源位置：缺省/`null` → `None`；其他形态报 `ONTO-EXPORT-001`（不当缺省吞掉）。
fn optional_span(
    object: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<SourceSpan>, OntoError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value @ Value::Object(_)) => {
            serde_json::from_value::<SourceSpan>(value.clone())
                .map(Some)
                .map_err(|e| {
                    unsupported(
                        format!("{what} 的 {key} 不合法：{e}"),
                        "span 需要 file / line / column（可选 len）",
                    )
                    .with_subject(what.to_owned())
                })
        }
        Some(_) => Err(unsupported(
            format!("{what} 的 {key} 必须是 span 对象或 null"),
            "span 需要 file / line / column（可选 len）",
        )
        .with_subject(what.to_owned())),
    }
}

fn parse_cardinality(
    object: &Map<String, Value>,
    key: &str,
    subject: &str,
) -> Result<Cardinality, OntoError> {
    let text = required_str(object, key, &format!("关系 {subject}"))?;
    Cardinality::parse(&text).ok_or_else(|| {
        unsupported(
            format!("关系 {subject} 的 {key} = {text} 不是合法基数"),
            "基数写法为 min..max 或 min..*，且 min <= max",
        )
        .with_subject(subject.to_owned())
    })
}

/// 必填的 `@type`：接受字符串或字符串数组（关系节点是两个类型）。
fn required_types(object: &Map<String, Value>, what: &str) -> Result<Vec<String>, OntoError> {
    let value = object.get("@type").ok_or_else(|| {
        unsupported(
            format!("{what} 缺少必填成员 @type"),
            "每个节点都必须给出 @type（实体是自己的类，关系是 [rdf:Statement, 关系类]）",
        )
        .with_subject(what.trim_start_matches("节点 ").to_owned())
    })?;
    let items = match value {
        Value::Array(items) => items.as_slice(),
        other => std::slice::from_ref(other),
    };
    let mut out: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let text = item.as_str().ok_or_else(|| {
            unsupported(
                format!("{what} 的 @type 里有非字符串项"),
                "@type 必须是字符串或字符串数组",
            )
            .with_subject(what.trim_start_matches("节点 ").to_owned())
        })?;
        out.push(text.to_owned());
    }
    if out.is_empty() {
        return Err(unsupported(
            format!("{what} 的 @type 是空数组"),
            "节点至少要有一个类型",
        ));
    }
    Ok(out)
}

/// 必填的 IRI 位置（具体化的三个位置）：缺了就无法还原关系的语义，报错不降级。
fn required_iri_ref(
    object: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<String, OntoError> {
    optional_iri_ref(object, key, what)?.ok_or_else(|| {
        unsupported(
            format!("{what} 缺少必填成员 {key}"),
            "关系用标准 RDF 具体化表示：rdf:subject / rdf:predicate / rdf:object 缺一不可；从导出结果重新生成",
        )
        .with_subject(what.trim_start_matches("节点 ").to_owned())
    })
}

fn required_str(
    object: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<String, OntoError> {
    match object.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(unsupported(
            format!("{what} 的 {key} 必须是字符串"),
            "从导出结果重新生成，不要手工改类型",
        )),
        None => Err(unsupported(
            format!("{what} 缺少必填成员 {key}"),
            "该成员由导出器写出，缺失即无法还原；请从导出结果重新生成",
        )),
    }
}

fn optional_str(
    object: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<String>, OntoError> {
    match object.get(key) {
        // `null` 与「没有这个键」同义：都表示未声明（导出器对 None 字段写 null）。
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(unsupported(
            format!("{what} 的 {key} 必须是字符串"),
            "从导出结果重新生成，不要手工改类型",
        )),
    }
}

/// 关系端点：`{"@id": "…"}`（导出形态）或裸字符串（W11 之前的字节，向后兼容）。
fn optional_iri_ref(
    object: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<String>, OntoError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(value @ Value::Object(_)) => match value.get("@id").and_then(Value::as_str) {
            Some(text) => Ok(Some(text.to_owned())),
            None => Err(unsupported(
                format!("{what} 的 {key} 是对象但没有 @id"),
                "关系两端写成 {\"@id\": \"…\"} 或裸字符串；其它形态无法还原",
            )),
        },
        Some(_) => Err(unsupported(
            format!("{what} 的 {key} 必须是节点引用或字符串"),
            "从导出结果重新生成，不要手工改类型",
        )),
    }
}

fn optional_bool(
    object: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<bool>, OntoError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(unsupported(
            format!("{what} 的 {key} 必须是布尔值"),
            "从导出结果重新生成，不要手工改类型",
        )),
    }
}

fn string_array(
    object: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Vec<String>, OntoError> {
    match object.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str().map(str::to_owned).ok_or_else(|| {
                    unsupported(
                        format!("{what} 的 {key} 只能包含字符串"),
                        "从导出结果重新生成，不要手工改类型",
                    )
                })
            })
            .collect(),
        Some(_) => Err(unsupported(
            format!("{what} 的 {key} 必须是数组"),
            "从导出结果重新生成，不要手工改类型",
        )),
    }
}

fn objects<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Vec<&'a Map<String, Value>>, OntoError> {
    match object.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_object().ok_or_else(|| {
                    unsupported(
                        format!("{what} 的 {key} 里每项必须是对象"),
                        "从导出结果重新生成，不要手工改结构",
                    )
                })
            })
            .collect(),
        Some(_) => Err(unsupported(
            format!("{what} 的 {key} 必须是数组"),
            "从导出结果重新生成，不要手工改结构",
        )),
    }
}
