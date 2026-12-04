//! `Graph` → JSON-LD（02-设计.md §10.1）。
//!
//! 映射表与有损说明见 [`super`]（`jsonld` 模块文档）。本文件只负责**无损**写出：
//! 每个节点先放 JSON-LD 关键字，再放用户属性，最后放 `onto:*` 元数据；容器用
//! `BTreeMap` 后端，所以键序与插入顺序无关。

use std::io::Write;

use serde_json::{json, Map, Value};

use onto_core::api::{OntoError, SourceSpan};
use onto_core::graph::{Assertion, Entity, Graph, RelationInstance};
use onto_core::schema::{ConstraintDef, PropertyDef, RelationDef, Schema, TypeDef};
use onto_core::version::Bitemporal;

use super::rdf;
use super::{
    context_for, is_reserved_prefix, meta_json, unsupported, Vocabulary, ASSERTIONS_KEY,
    EVIDENCE_KEY, ENTITY_KEY, FROM_KEY, KIND_ENTITY, KIND_KEY, KIND_RELATION, LABEL_KEY, META_KEY,
    OBJECT_KEY, PREDICATE_KEY, RESERVED_NODE_KEYS, SCHEMA_KEY, SPAN_KEY, STATEMENT_TYPE_KEY,
    STATUS_KEY, SUBJECT_KEY, TO_KEY, TX_FROM_KEY, TX_TO_KEY, VALID_FROM_KEY, VALID_TO_KEY,
};

/// 把图写成 JSON-LD 文档。
///
/// 参数与失败语义见 [`super`]：写出失败是 `ONTO-IO-001`，模型无法表达是
/// `ONTO-EXPORT-001`（不静默丢字段）。已写出的字节不回滚，由调用方按失败丢弃目标文件。
pub fn export_jsonld(g: &Graph, out: &mut dyn Write) -> Result<(), OntoError> {
    let bytes = export_jsonld_bytes(g)?;
    out.write_all(&bytes)?;
    Ok(())
}

/// 导出为字节；同输入两次调用返回**完全相同**的字节（附一个结尾换行）。
///
/// 单独暴露它是为了让「两次导出字节一致」这条判据可以直接断言，而不必落文件。
///
/// `@context` 由模型生成（[`super::Vocabulary`]）；模型缺 IRI base、用了占位域名、
/// 或有未声明前缀时返回 `ONTO-EXPORT-001`（AC-22 的反例）。
pub fn export_jsonld_bytes(g: &Graph) -> Result<Vec<u8>, OntoError> {
    let vocabulary = Vocabulary::from_schema(g.schema())?;
    let mut doc = Map::new();
    doc.insert("@context".to_owned(), context_for(&vocabulary));

    let mut nodes: Vec<Value> = Vec::with_capacity(g.entity_count() + g.relation_count());
    for id in g.entity_ids() {
        let entity = g
            .entity(id)
            .ok_or_else(|| unsupported(format!("实体 {id} 在图上取不到"), "重试导出；持续失败请报内部缺陷"))?;
        nodes.push(entity_to_node(entity)?);
    }
    for id in g.relation_ids() {
        let relation = g
            .relation(id)
            .ok_or_else(|| unsupported(format!("关系 {id} 在图上取不到"), "重试导出；持续失败请报内部缺陷"))?;
        nodes.push(relation_to_node(relation, &vocabulary)?);
    }
    for node in &nodes {
        check_node_iris(&vocabulary, node)?;
    }

    doc.insert("@graph".to_owned(), Value::Array(nodes));
    doc.insert(SCHEMA_KEY.to_owned(), schema_to_json(g.schema()));
    doc.insert(ASSERTIONS_KEY.to_owned(), assertions_to_json(g));
    doc.insert(META_KEY.to_owned(), meta_json());

    let text = serde_json::to_string_pretty(&Value::Object(doc))
        .map_err(|e| OntoError::internal(format!("JSON-LD 序列化失败：{e}")))?;
    let mut bytes = escape_markup(&text).into_bytes();
    bytes.push(b'\n');
    Ok(bytes)
}

/// 逐个展开节点上的 IRI 位置：`@id` / `@type` / 谓词。
///
/// 02 §10.1 规则 5：未在 `@context` 声明的前缀不得出现在这些位置。真 JSON-LD 处理器
/// 会把 `ops:Device` 当成绝对 IRI（`ops` 符合 scheme 语法），所以**不能**指望下游报错——
/// 导出这头就必须拒。
fn check_node_iris(vocabulary: &Vocabulary, node: &Value) -> Result<(), OntoError> {
    let object = node.as_object().ok_or_else(|| {
        unsupported("@graph 的每个节点必须是对象", "检查是否混入了字符串或数组节点")
    })?;
    let subject = object
        .get("@id")
        .and_then(Value::as_str)
        .unwrap_or("<未知节点>")
        .to_owned();
    for (key, value) in object {
        match key.as_str() {
            "@id" => {
                let text = value.as_str().ok_or_else(|| {
                    unsupported(
                        format!("节点 {subject} 的 {key} 不是字符串"),
                        "JSON-LD 的 @id 必须是字符串",
                    )
                    .with_subject(subject.clone())
                })?;
                vocabulary.expand(text, key, &subject)?;
            }
            "@type" => {
                // `@type` 可以是字符串或字符串数组（关系节点是两个类型：
                // `rdf:Statement` + 关系自己的类）。
                let items = match value {
                    Value::Array(items) => items.as_slice(),
                    other => std::slice::from_ref(other),
                };
                for item in items {
                    let text = item.as_str().ok_or_else(|| {
                        unsupported(
                            format!("节点 {subject} 的 @type 里有非字符串项"),
                            "JSON-LD 的 @type 必须是字符串或字符串数组",
                        )
                        .with_subject(subject.clone())
                    })?;
                    vocabulary.expand(text, key, &subject)?;
                }
            }
            key if key.starts_with('@') => {}
            FROM_KEY | TO_KEY | SUBJECT_KEY | PREDICATE_KEY | OBJECT_KEY => {
                // 关系端点/关系类型都是 IRI 位置（`{"@id": ...}`），本地名同样要展开校验。
                let iri = value
                    .get("@id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        unsupported(
                            format!("节点 {subject} 的 {key} 必须是 {{\"@id\": \"…\"}} 节点引用"),
                            "关系两端用节点引用写出，才能产出真正的 RDF 边",
                        )
                        .with_subject(subject.clone())
                    })?;
                vocabulary.expand(iri, key, &subject)?;
            }
            key => {
                vocabulary.expand(key, "谓词", &subject)?;
            }
        }
    }
    Ok(())
}

/// 把 `<`、`>`、`&` 转成 `\u003c` / `\u003e` / `\u0026`（02 §15.1「导出注入」）。
///
/// JSON 文本里这三个字符只可能出现在字符串字面量内部，因此整串替换不会破坏结构；
/// 解转义后与原值逐字节相同（JSON 的 `\uXXXX` 是等价写法），所以**不影响**同构回读，
/// 只是让 `</script>` 这类载荷无法原样出现在嵌 HTML 的消费方里。
fn escape_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            other => out.push(other),
        }
    }
    out
}

fn entity_to_node(entity: &Entity) -> Result<Value, OntoError> {
    let mut node = Map::new();
    node.insert("@id".to_owned(), json!(entity.id));
    node.insert("@type".to_owned(), json!(entity.type_name));
    node.insert(KIND_KEY.to_owned(), json!(KIND_ENTITY));

    insert_properties(&mut node, &entity.properties, &entity.id)?;

    if let Some(key) = &entity.key {
        node.insert(ENTITY_KEY.to_owned(), json!(key));
    }
    if !entity.labels.is_empty() {
        node.insert(LABEL_KEY.to_owned(), json!(entity.labels));
    }
    if !entity.evidence_refs.is_empty() {
        node.insert(EVIDENCE_KEY.to_owned(), json!(entity.evidence_refs));
    }
    if let Some(status) = &entity.status {
        node.insert(STATUS_KEY.to_owned(), json!(status));
    }
    insert_temporal(&mut node, &entity.temporal);
    if let Some(span) = &entity.span {
        node.insert(SPAN_KEY.to_owned(), span_to_json(span)?);
    }

    Ok(Value::Object(node))
}

fn relation_to_node(
    relation: &RelationInstance,
    vocabulary: &Vocabulary,
) -> Result<Value, OntoError> {
    let mut node = Map::new();
    // 标准 RDF 具体化：关系的身份是一个 `rdf:Statement` 节点（不是一条命名边），
    // 它承载被描述的三元组。主语 IRI 是关系标识的百分号编码（与 RDF 投影同源，
    // 见 [`super::rdf::reification_iri`]）—— 不合成新身份，且双射（导入口能还原 id）。
    node.insert("@id".to_owned(), json!(rdf::reification_iri(&relation.id)));
    // 两个类型：具体化声明 + 关系自己的类型。后者让 SHACL 的 `sh:targetClass`
    // （shacl 模块按关系实例类下形状）不至于是个空靶，且它才是 `type_name` 的
    // **无损携带者**（`rdf:predicate` 是展开后的 IRI，不可逆）。
    node.insert(
        "@type".to_owned(),
        json!([STATEMENT_TYPE_KEY, relation.type_name]),
    );
    // 三个位置写成节点引用（`{"@id": …}`）：JSON-LD expansion 才会产出真 IRI 宾语。
    // 写成裸字符串会展开成字面量，RDF 图里就没有端点（AC-23 的「边集合一致」会变空）。
    //
    // `rdf:predicate` 必须写**绝对 IRI**（不是 `located_at` 这种裸名字）：真 JSON-LD
    // 处理器对 `@id` 值做的是**文档相对**解析，不走 `@vocab`（实测 rdflib 7.6：
    // 裸名字会变成 `file:///<文档目录>/located_at`），那样三条 `rdf:predicate` 就与
    // RDF 投影对不上，AC-23 的「jsonld 覆盖 turtle」必红。
    node.insert(SUBJECT_KEY.to_owned(), json!({ "@id": relation.from }));
    node.insert(
        PREDICATE_KEY.to_owned(),
        json!({ "@id": vocabulary.expand(&relation.type_name, PREDICATE_KEY, &relation.id)? }),
    );
    node.insert(OBJECT_KEY.to_owned(), json!({ "@id": relation.to }));
    node.insert(KIND_KEY.to_owned(), json!(KIND_RELATION));
    // 属性图视图的边谓词（与 rdf:subject/rdf:object 同指一对端点；导入口校验一致）。
    node.insert(FROM_KEY.to_owned(), json!({ "@id": relation.from }));
    node.insert(TO_KEY.to_owned(), json!({ "@id": relation.to }));

    insert_properties(&mut node, &relation.properties, &relation.id)?;

    if !relation.evidence_refs.is_empty() {
        node.insert(EVIDENCE_KEY.to_owned(), json!(relation.evidence_refs));
    }
    insert_temporal(&mut node, &relation.temporal);
    if let Some(span) = &relation.span {
        node.insert(SPAN_KEY.to_owned(), span_to_json(span)?);
    }

    Ok(Value::Object(node))
}

/// 属性以谓词形式平铺；属性名撞保留谓词时报 `ONTO-EXPORT-001` 而不是覆盖。
fn insert_properties(
    node: &mut Map<String, Value>,
    properties: &std::collections::BTreeMap<String, Value>,
    subject: &str,
) -> Result<(), OntoError> {
    for (name, value) in properties {
        if RESERVED_NODE_KEYS.contains(&name.as_str())
            || name.starts_with('@')
            || is_reserved_prefix(name)
        {
            return Err(
                unsupported(
                    format!("属性名 {name} 与 JSON-LD 保留谓词冲突，无法表达"),
                    format!(
                        "重命名 {subject} 的属性 {name}（不能以 @ 开头，也不能是 {}）",
                        RESERVED_NODE_KEYS.join(" / ")
                    ),
                )
                .with_subject(subject.to_owned()),
            );
        }
        node.insert(name.clone(), value.clone());
    }
    Ok(())
}

fn insert_temporal(node: &mut Map<String, Value>, temporal: &Bitemporal) {
    if let Some(value) = &temporal.valid_from {
        node.insert(VALID_FROM_KEY.to_owned(), json!(value));
    }
    if let Some(value) = &temporal.valid_to {
        node.insert(VALID_TO_KEY.to_owned(), json!(value));
    }
    if let Some(value) = &temporal.tx_from {
        node.insert(TX_FROM_KEY.to_owned(), json!(value));
    }
    if let Some(value) = &temporal.tx_to {
        node.insert(TX_TO_KEY.to_owned(), json!(value));
    }
}

/// `span` 复用内核的序列化（03 §3.2：`file` / `line` / `column`，`len` 为 0 时不出现）。
fn span_to_json(span: &SourceSpan) -> Result<Value, OntoError> {
    serde_json::to_value(span)
        .map_err(|e| OntoError::internal(format!("span 序列化失败：{e}")))
}

fn schema_to_json(schema: &Schema) -> Value {
    let namespaces: Vec<Value> = schema
        .namespaces()
        .map(|n| {
            json!({
                "id": n.id,
                "prefix": n.prefix,
                "iriBase": n.iri_base,
            })
        })
        .collect();

    let types: Vec<Value> = schema.types().map(type_to_json).collect();
    let properties: Vec<Value> = schema.properties().map(PropertyDef::to_json).collect();
    let relations: Vec<Value> = schema.relations().map(relation_def_to_json).collect();
    let constraints: Vec<Value> = schema.constraints().iter().map(constraint_to_json).collect();

    json!({
        "defaultNamespace": schema.default_namespace(),
        "namespaces": namespaces,
        "types": types,
        "properties": properties,
        "relations": relations,
        "constraints": constraints,
    })
}

/// 断言（`Graph.assertions`）写成顶层 `onto:assertions` 数组。
///
/// 为什么放在 schema 之外：断言是**实例层**事实（主体是实体标识），与类型层无关；
/// 键名直接用 `Assertion::to_json()`（与 02 §6.1 规范字节一致，不另造一套键名，
/// 避免两处字段名漂移）。顺序取自 `Graph::assertions()`（按 `sort_key` 升序），
/// 因此与插入顺序无关（R4）。
fn assertions_to_json(g: &Graph) -> Value {
    let items: Vec<Value> = g.assertions().iter().map(Assertion::to_json).collect();
    Value::Array(items)
}

/// 可选源位置：`None` → `null`（明写 null，不省略键，避免把「未知」当「未出现」）。
fn opt_span_to_json(span: &Option<SourceSpan>) -> Value {
    match span {
        Some(span) => serde_json::to_value(span).unwrap_or(Value::Null),
        None => Value::Null,
    }
}

fn type_to_json(def: &TypeDef) -> Value {
    json!({
        "id": def.id,
        "name": def.name,
        "kind": def.kind.as_str(),
        "label": def.label,
        "description": def.description,
        "parent": def.parent,
        "abstract": def.is_abstract,
        "span": opt_span_to_json(&def.span),
    })
}

fn relation_def_to_json(def: &RelationDef) -> Value {
    json!({
        "id": def.id,
        "name": def.name,
        "fromType": def.from_type,
        "toType": def.to_type,
        "srcCard": def.src_card.to_string(),
        "dstCard": def.dst_card.to_string(),
        "acyclic": def.acyclic,
        "inverse": def.inverse,
    })
}

fn constraint_to_json(def: &ConstraintDef) -> Value {
    json!({
        "id": def.id,
        "kind": def.kind.as_str(),
        "target": def.target,
        "params": def.params,
        "severity": def.severity.as_str(),
        "message": def.message,
    })
}
