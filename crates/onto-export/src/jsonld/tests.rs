//! JSON-LD / Turtle / N-Triples 的互操作判据（02 §10.1 / §10.1.1；04 AC-22 / AC-23 / AC-24）。
//!
//! 每个用例都对应 brief #281 的一条 DONE：
//!
//! | 用例 | 对应判据 |
//! |---|---|
//! | [`context_follows_model_namespaces`] | DONE 1（每个前缀 → 自己的 IRI、`@vocab`、`@version: 1.1`） |
//! | [`missing_iri_base_reports_export_001`] | DONE 2（无 IRI base ⇒ 报错，不造 example.*） |
//! | [`placeholder_domain_reports_export_001`] | DONE 2（占位域名 ⇒ 报错） |
//! | [`undeclared_prefix_reports_export_001`] | 02 §10.1 规则 5（未声明前缀不得出现） |
//! | [`evidence_and_temporal_use_standard_predicates`] | DONE 3（PROV-O / OWL-Time / onto:tx*） |
//! | [`three_rdf_serializations_share_one_graph`] | DONE 4（语义等价） |
//! | [`serializations_are_byte_deterministic`] | DONE 4 / R4（两次运行字节相同） |
//! | [`structured_property_value_is_reported_not_dropped`] | R3（不静默丢） |
//!
//! # 为什么等价比对里自己写了一份 expansion
//!
//! 「语义等价」不能靠「两边都调用同一个函数」来自证（那只能证明它稳定）。
//! 所以 [`expanded_triples`] 从 JSON-LD 文档**重新**做了一遍展开（读 `@context`
//! 自己算 IRI），再与 `rdf::project` 的三元组比集合——两条独立路径得同一张图。
//!
//! `onto:span` 是三处唯一的已知差：JSON-LD 侧是对象、RDF 侧是字面量（文件头
//! `span-as-literal` 已声明），所以它被显式排除在等价比对之外**并单独断言存在**，
//! 不使用「差集为空」这种会把真实差异一起吞掉的写法。

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use onto_core::api::codes;
use onto_core::graph::{Entity, Graph, RelationInstance};
use onto_core::schema::{Namespace, Schema, TypeDef, TypeKind};
use onto_core::version::Bitemporal;

use super::{
    Vocabulary, META_KEY, RESERVED_PREFIXES, SPAN_KEY, TX_FROM_KEY, TX_TO_KEY,
};

// ---------------------------------------------------------------------------
// 样本：多命名空间 + 证据 + 双时态
// ---------------------------------------------------------------------------

/// 两个命名空间、跨命名空间引用的一张小图。
fn demo_schema() -> Schema {
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "urn:onto:pv:"));
    schema.add_namespace(Namespace::new("ops", "ops", "urn:onto:ops:"));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    schema.add_type(TypeDef::new("ops:Site", "Site", TypeKind::Entity));
    schema.add_relation(onto_core::schema::RelationDef::new(
        "pv:located_at",
        "located_at",
        "pv:Device",
        "ops:Site",
    ));
    schema
}

#[allow(dead_code)]
fn demo_graph() -> Graph {
    build_graph(false)
}

/// 带 span 的样图（`onto:span` 的等价性单独判）。
fn graph_with_span() -> Graph {
    build_graph(true)
}

fn build_graph(with_span: bool) -> Graph {
    let mut graph = Graph::new(demo_schema());

    // 跨命名空间：pv 的实体引用 ops 的实体（属性值里带 ops: 前缀）。
    let mut device = Entity::with_key("pv", "Device", "D1");
    device.properties.insert("sn".into(), json!("INV-001"));
    device.properties.insert("site".into(), json!("ops:Site/S1"));
    device.properties.insert("capacity".into(), json!(12.5));
    device.properties.insert("level".into(), json!(2));
    device.evidence_refs = vec!["ev:001".into()];
    device.temporal = Bitemporal::new()
        .with_valid(Some("2024-01-01T00:00:00Z".into()), Some("2024-12-31T00:00:00Z".into()))
        .with_tx_from("2024-01-02T00:00:00Z");
    if with_span {
        device.span = Some(onto_core::api::SourceSpan::new("model.onto", 12, 5).with_len(4));
    }
    graph.add_entity(device).unwrap();

    let mut site = Entity::new("ops:Site/S1", "ops:Site");
    site.key = Some("S1".into());
    site.labels = vec!["海翼电站".into()];
    graph.add_entity(site).unwrap();

    let mut relation =
        RelationInstance::new("pv:located_at/1", "located_at", "pv:Device/D1", "ops:Site/S1");
    relation.properties.insert("since".into(), json!("2023-06"));
    relation.evidence_refs = vec!["ev:002".into()];
    relation.temporal = Bitemporal::new().with_tx_from("2024-01-03T00:00:00Z");
    relation.span = Some(onto_core::api::SourceSpan::new("model.onto", 20, 3));
    graph.add_relation(relation).unwrap();
    graph
}

fn export_document(graph: &Graph) -> Value {
    let bytes = super::export_jsonld_bytes(graph).expect("导出应当成功");
    serde_json::from_slice(&bytes).expect("必须是合法 JSON")
}

// ---------------------------------------------------------------------------
// DONE 1：@context 由模型 namespaces 生成
// ---------------------------------------------------------------------------

#[test]
fn context_follows_model_namespaces() {
    let graph = graph_with_span();
    let document = export_document(&graph);
    let context = document["@context"].as_object().expect("@context 必须是内联对象");

    assert_eq!(context["@version"], json!(1.1), "AC-22：必须声明 JSON-LD 1.1");
    assert_eq!(
        context["@vocab"], json!("urn:onto:pv:"),
        "AC-22：@vocab = 默认命名空间的 iri_base"
    );

    // 每个模型前缀都出现在 @context，且映射到它**自己的** IRI（不是同一个占位基座）。
    assert_eq!(context["pv"], json!("urn:onto:pv:"));
    assert_eq!(context["ops"], json!("urn:onto:ops:"));

    // 保留前缀固定（02 §10.1 规则 4，外加本格式自用的 onto）。
    for (prefix, iri) in RESERVED_PREFIXES {
        assert_eq!(context[*prefix], json!(*iri), "保留前缀 {prefix} 必须固定");
    }

    // AC-22 的反面：产物里不许出现占位域名。
    let text = String::from_utf8(super::export_jsonld_bytes(&graph).unwrap()).unwrap();
    for placeholder in super::PLACEHOLDER_DOMAINS {
        assert!(
            !text.contains(placeholder),
            "产物里出现占位域名 {placeholder}（AC-22 明令禁止）"
        );
    }
}

// ---------------------------------------------------------------------------
// DONE 2：没有 IRI base 就报 ONTO-EXPORT-001，不造 example.com
// ---------------------------------------------------------------------------

#[test]
fn missing_iri_base_reports_export_001() {
    // (a) 命名空间存在但 iri_base 为空。
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", ""));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    let mut graph = Graph::new(schema);
    graph.add_entity(Entity::with_key("pv", "Device", "D1")).unwrap();

    let error = super::export_jsonld_bytes(&graph).expect_err("没有 IRI base 必须报错");
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
    assert!(error.message.contains("iri_base"), "{error:?}");
    assert!(error.hint.is_some(), "报错必须给修复方向");

    // (b) 连命名空间都没有：同样报错，不偷偷造一个基座。
    let error = super::export_jsonld_bytes(&Graph::new(Schema::new("pv")))
        .expect_err("没有命名空间也必须报错");
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
    assert!(error.message.contains("IRI base"), "{error:?}");

    // 三种 RDF 序列化同口径（同一投影 ⇒ 同一个错误，不出现「一种格式能导、另一种静默降级」）。
    let graph_without = Graph::new(Schema::new("pv"));
    assert_eq!(
        super::rdf::project(&graph_without).unwrap_err().code,
        codes::EXPORT_001
    );
}

#[test]
fn placeholder_domain_reports_export_001() {
    for placeholder in super::PLACEHOLDER_DOMAINS {
        let mut schema = Schema::new("pv");
        schema.add_namespace(Namespace::new(
            "pv",
            "pv",
            format!("https://{placeholder}/pv/"),
        ));
        schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
        let mut graph = Graph::new(schema);
        graph.add_entity(Entity::with_key("pv", "Device", "D1")).unwrap();

        let error = super::export_jsonld_bytes(&graph).expect_err("占位域名必须报错");
        assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
        assert!(
            error.message.contains(placeholder),
            "报错要点名占位域名：{error:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// 02 §10.1 规则 5：未声明前缀不得出现在 @id / @type / 谓词里
// ---------------------------------------------------------------------------

#[test]
fn undeclared_prefix_reports_export_001() {
    // `ops` 在前缀表里没有声明，但 `ops:Site/S1` 在 JSON-LD 里是**合法**的紧凑 IRI 语法
    // （`ops` 符合 scheme 语法）——真处理器不会报错，所以必须由导出这头拒。
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "urn:onto:pv:"));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    let mut graph = Graph::new(schema);
    let mut device = Entity::with_key("pv", "Device", "D1");
    device.properties.insert("site".into(), json!("ops:Site/S1"));
    graph.add_entity(device).unwrap();

    // 属性**值**是字面量，不构成未声明前缀；未声明前缀出现在 @id/@type 才报错。
    super::export_jsonld_bytes(&graph).expect("属性值里的 ops: 是字面量，不是前缀位置");

    let mut graph = Graph::new({
        let mut schema = Schema::new("pv");
        schema.add_namespace(Namespace::new("pv", "pv", "urn:onto:pv:"));
        schema.add_type(TypeDef::new("ops:Site", "ops:Site", TypeKind::Entity));
        schema
    });
    graph
        .add_entity(Entity::new("ops:Site/S1", "ops:Site"))
        .unwrap();

    let error = super::export_jsonld_bytes(&graph).expect_err("@type 用了未声明前缀必须报错");
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
    assert!(error.message.contains("ops"), "报错要点名未声明前缀：{error:?}");
    assert!(
        error.message.contains("@context"),
        "报错要指向 @context 声明：{error:?}"
    );
}

// ---------------------------------------------------------------------------
// DONE 3：PROV-O 证据 / OWL-Time 业务时间 / onto:tx* 事务时间
// ---------------------------------------------------------------------------

#[test]
fn evidence_and_temporal_use_standard_predicates() {
    let graph = graph_with_span();
    let document = export_document(&graph);

    let device = document["@graph"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["@id"] == json!("pv:Device/D1"))
        .expect("实体必须出现");

    // 证据 → prov:wasDerivedFrom（AC-24）
    assert_eq!(device["prov:wasDerivedFrom"], json!(["ev:001"]));
    // 业务时间 → OWL-Time（AC-24）
    assert_eq!(device["time:hasBeginning"], json!("2024-01-01T00:00:00Z"));
    assert_eq!(device["time:hasEnd"], json!("2024-12-31T00:00:00Z"));
    // 事务时间 → onto:txFrom / txTo，不许伪装成标准谓词
    assert_eq!(device["onto:txFrom"], json!("2024-01-02T00:00:00Z"));
    assert!(
        device.get("onto:validFrom").is_none() && device.get("onto:validTo").is_none(),
        "v1 的 onto:validFrom/validTo 已被 time:hasBeginning/hasEnd 取代（AC-24）"
    );

    // 文件头声明：事务时间没有标准对应，明写在 onto:meta 里（AC-24「在文件头声明」）
    let meta = &document[META_KEY];
    assert_eq!(meta["format"], json!("jsonld"));
    assert_eq!(
        meta["transactionTime"]["predicates"],
        json!([TX_FROM_KEY, TX_TO_KEY])
    );
    assert_eq!(meta["losses"], json!([]), "JSON-LD 侧无损失");

    // 回读一个不丢：证据引用与时态字段逐字段相等
    let restored = super::import_jsonld(&super::export_jsonld_bytes(&graph).unwrap())
        .expect("导出物必须可回读");
    assert_eq!(restored, graph, "证据与双时态必须一个不丢（AC-24）");
}

// ---------------------------------------------------------------------------
// DONE 4：三种 RDF 序列化语义等价
// ---------------------------------------------------------------------------

/// 一份**独立**的 JSON-LD expansion：只读文档（`@context` + `@graph`），不碰投影代码。
///
/// 返回 `(主语, 谓词, 宾语)` 的渲染字符串集合；`skip` 里的谓词不参与（用于显式
/// 排除已声明的 `span-as-literal` 损失）。
fn expanded_triples(document: &Value, skip: &BTreeSet<String>) -> BTreeSet<(String, String, String)> {
    let context = document["@context"].as_object().expect("@context");
    let vocab = context["@vocab"].as_str().expect("@vocab").to_owned();
    let mut prefixes: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in context {
        if key.starts_with('@') {
            continue;
        }
        if let Some(iri) = value.as_str() {
            prefixes.insert(key.clone(), iri.to_owned());
        }
    }
    let expand = |name: &str| -> String {
        match name.split_once(':') {
            Some((prefix, local)) => match prefixes.get(prefix) {
                Some(base) => format!("{base}{local}"),
                None => name.to_owned(),
            },
            None => format!("{vocab}{name}"),
        }
    };

    let rdf_type = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type".to_owned();
    let mut out = BTreeSet::new();
    for node in document["@graph"].as_array().expect("@graph") {
        let subject = expand(node["@id"].as_str().expect("@id"));
        // `@type` 可以是字符串或字符串数组（关系节点带两个类型：rdf:Statement + 关系类）。
        let types = match &node["@type"] {
            Value::Array(items) => items.clone(),
            other => vec![other.clone()],
        };
        for type_name in &types {
            let name = type_name.as_str().expect("@type 的每一项都是字符串");
            out.insert((subject.clone(), rdf_type.clone(), expand(name)));
        }
        for (key, value) in node.as_object().unwrap() {
            if key.starts_with('@') {
                continue;
            }
            let predicate = expand(key);
            if skip.contains(&predicate) {
                continue;
            }
            let items: Vec<&Value> = match value {
                Value::Array(items) => items.iter().collect(),
                other => vec![other],
            };
            for item in items {
                let object = match item {
                    // 节点引用（`{"@id": …}`）在 JSON-LD 里是 IRI 位置，展开成 IRI。
                    Value::Object(map) => match map.get("@id").and_then(Value::as_str) {
                        Some(iri) => expand(iri),
                        None => format!("<structured:{item}>"),
                    },
                    Value::String(text) => format!("\"{text}\""),
                    Value::Number(number) => format!("\"{number}\""),
                    Value::Bool(flag) => format!("\"{flag}\""),
                    other => format!("<structured:{other}>"),
                };
                out.insert((subject.clone(), predicate.clone(), object));
            }
        }
    }
    out
}

/// 投影侧的三元组，渲染成与 [`expanded_triples`] 可比的形状（字面量只留词汇形态）。
fn projected_triples(graph: &Graph, skip: &BTreeSet<String>) -> BTreeSet<(String, String, String)> {
    super::rdf::project(graph)
        .expect("投影应当成功")
        .into_iter()
        .filter(|triple| !skip.contains(&triple.predicate))
        .map(|triple| {
            let object = match &triple.object {
                super::rdf::Term::Iri(iri) => iri.clone(),
                super::rdf::Term::Literal { lexical, .. } => format!("\"{lexical}\""),
            };
            (triple.subject, triple.predicate, object)
        })
        .collect()
}

#[test]
fn three_rdf_serializations_share_one_graph() {
    let graph = graph_with_span();
    let document = export_document(&graph);

    let span_iri = format!("urn:onto:vocab:{}", SPAN_KEY.trim_start_matches("onto:"));
    let mut skip = BTreeSet::new();
    skip.insert(span_iri.clone());

    let from_jsonld = expanded_triples(&document, &skip);
    let from_projection = projected_triples(&graph, &skip);
    assert_eq!(
        from_jsonld, from_projection,
        "JSON-LD expansion 与 RDF 投影必须是同一张图（独立展开 vs 投影）"
    );
    assert!(!from_jsonld.is_empty(), "等价性不能靠「两边都空」成立");

    // span 被显式排除，所以单独断言它在两侧都存在（不是悄悄消失）。
    assert!(
        super::rdf::project(&graph)
            .unwrap()
            .iter()
            .any(|triple| triple.predicate == span_iri),
        "span-as-literal 是三处唯一声明的差异，RDF 侧仍须有 onto:span 谓词"
    );
    assert!(
        document["@graph"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node.get(SPAN_KEY).is_some()),
        "JSON-LD 侧仍须保留 onto:span 对象（该侧无损失）"
    );

    // Turtle / N-Triples 是同一投影的两种渲染：N-Triples 逐行可数，Turtle 主语数不膨胀。
    let ntriples = crate::ntriples::export_ntriples_bytes(&graph).unwrap();
    let ntriples_text = String::from_utf8(ntriples).unwrap();
    let body: Vec<&str> = ntriples_text
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .collect();
    assert_eq!(
        body.len(),
        super::rdf::project(&graph).unwrap().len(),
        "一行一条三元组"
    );
    assert!(body.iter().all(|line| line.ends_with(" .")), "N-Triples 每行以 ` .` 收尾");

    let turtle = crate::turtle::export_turtle_bytes(&graph).unwrap();
    let turtle_text = String::from_utf8(turtle).unwrap();
    assert!(
        turtle_text.contains("<urn:onto:pv:Device/D1> a <urn:onto:pv:Device>"),
        "Turtle 用 `a` 写 rdf:type（不是完整 rdf:type IRI）:\n{turtle_text}"
    );
    assert!(
        !turtle_text.contains("rdf-syntax-ns#type>"),
        "Turtle 里 rdf:type 必须写成 `a`"
    );
    assert!(turtle_text.contains(&format!("<{span_iri}>")), "Turtle 也写 onto:span");

    // 文件头：两种序列化都要写清有损清单与事务时间声明（AC-23 / AC-24）
    for text in [&ntriples_text, &turtle_text] {
        assert!(text.starts_with("# onto 导出"), "文件头必须在最前面");
        assert!(text.contains("onto:txFrom"), "文件头必须声明事务时间谓词");
        assert!(text.contains("span-as-literal"), "文件头必须有损清单");
    }
}

#[test]
fn serializations_are_byte_deterministic() {
    let graph = graph_with_span();
    let reversed = {
        let mut graph = Graph::new(demo_schema());
        // 与 demo_graph 相同的内容，但插入顺序相反（R4：不看插入顺序）
        let relation = {
            let mut relation =
                RelationInstance::new("pv:located_at/1", "located_at", "pv:Device/D1", "ops:Site/S1");
            relation.properties.insert("since".into(), json!("2023-06"));
            relation.evidence_refs = vec!["ev:002".into()];
            relation.temporal = Bitemporal::new().with_tx_from("2024-01-03T00:00:00Z");
            relation.span = Some(onto_core::api::SourceSpan::new("model.onto", 20, 3));
            relation
        };
        graph.add_relation(relation).unwrap();
        let mut site = Entity::new("ops:Site/S1", "ops:Site");
        site.key = Some("S1".into());
        site.labels = vec!["海翼电站".into()];
        graph.add_entity(site).unwrap();
        let mut device = Entity::with_key("pv", "Device", "D1");
        device.properties.insert("sn".into(), json!("INV-001"));
        device.properties.insert("site".into(), json!("ops:Site/S1"));
        device.properties.insert("capacity".into(), json!(12.5));
        device.properties.insert("level".into(), json!(2));
        device.evidence_refs = vec!["ev:001".into()];
        device.temporal = Bitemporal::new()
            .with_valid(Some("2024-01-01T00:00:00Z".into()), Some("2024-12-31T00:00:00Z".into()))
            .with_tx_from("2024-01-02T00:00:00Z");
        device.span = Some(onto_core::api::SourceSpan::new("model.onto", 12, 5).with_len(4));
        graph.add_entity(device).unwrap();
        graph
    };

    for (name, second_run) in [
        ("turtle", crate::turtle::export_turtle_bytes(&reversed).unwrap()),
        ("ntriples", crate::ntriples::export_ntriples_bytes(&reversed).unwrap()),
    ] {
        let first_run = match name {
            "turtle" => crate::turtle::export_turtle_bytes(&graph).unwrap(),
            _ => crate::ntriples::export_ntriples_bytes(&graph).unwrap(),
        };
        assert_eq!(first_run, second_run, "{name}：不同插入顺序必须得到相同字节");
        let again = match name {
            "turtle" => crate::turtle::export_turtle_bytes(&graph).unwrap(),
            _ => crate::ntriples::export_ntriples_bytes(&graph).unwrap(),
        };
        assert_eq!(first_run, again, "{name}：同输入两次运行字节相同");
    }
    // JSON-LD 亦然
    assert_eq!(
        super::export_jsonld_bytes(&graph).unwrap(),
        super::export_jsonld_bytes(&reversed).unwrap()
    );
}

// ---------------------------------------------------------------------------
// R3：无法表达的值必须报错，不静默丢
// ---------------------------------------------------------------------------

#[test]
fn structured_property_value_is_reported_not_dropped() {
    let mut graph = Graph::new(demo_schema());
    let mut device = Entity::with_key("pv", "Device", "D1");
    device.properties.insert("payload".into(), json!({"nested": [1, 2]}));
    graph.add_entity(device).unwrap();

    // JSON-LD 侧可以原样承载结构化值（无损失）……
    super::export_jsonld_bytes(&graph).expect("JSON-LD 能表达结构化值");

    // ……RDF 侧表达不了，必须报错而不是压扁成字符串或丢掉。
    let error = super::rdf::project(&graph).expect_err("结构化值必须报错");
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
    assert!(error.message.contains("payload"), "{error:?}");
    assert_eq!(error.subject.as_deref(), Some("pv:Device/D1"), "要点名节点");
    assert!(error.hint.is_some());

    // 数组值不是「结构化」：展开成多条三元组。
    let mut graph = Graph::new(demo_schema());
    let mut device = Entity::with_key("pv", "Device", "D1");
    device.properties.insert("tags".into(), json!(["a", "b"]));
    graph.add_entity(device).unwrap();
    let triples = super::rdf::project(&graph).unwrap();
    let tags: Vec<&super::rdf::Triple> = triples
        .iter()
        .filter(|triple| triple.predicate == "urn:onto:pv:tags")
        .collect();
    assert_eq!(tags.len(), 2, "数组值展开成两条三元组，不压成一个");
}

// ---------------------------------------------------------------------------
// 单测级的其它契约点
// ---------------------------------------------------------------------------

#[test]
fn reserved_prefix_collision_is_reported() {
    // 模型自己声明 `prov` 且 IRI 不同 ⇒ 无法同时满足「保留前缀固定」与「前缀 → 自己的 IRI」
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "urn:onto:pv:"));
    schema.add_namespace(Namespace::new("prov", "prov", "urn:onto:prov:"));
    let error = Vocabulary::from_schema(&schema).expect_err("保留前缀冲突必须报错");
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
    assert!(error.message.contains("prov"), "{error:?}");
}

#[test]
fn context_is_sorted_and_stable() {
    let vocabulary = Vocabulary::from_schema(&demo_schema()).unwrap();
    let context = super::context_for(&vocabulary);
    let keys: Vec<&String> = context.as_object().unwrap().keys().collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted, "@context 的键序必须是字典序（R4）");
    assert_eq!(context["@version"], json!(1.1));
    // 同一 schema 两次生成字节相同
    assert_eq!(
        serde_json::to_string(&context).unwrap(),
        serde_json::to_string(&super::context_for(
            &Vocabulary::from_schema(&demo_schema()).unwrap()
        ))
        .unwrap()
    );
}

// ---------------------------------------------------------------------------
// 缺陷 #26 / 04 AC-23：关系实例用标准 RDF 具体化（禁止合成 IRI）
// ---------------------------------------------------------------------------

/// 一条**真实**的关系标识：它由 onto-lang 的 `{relation}@{from}->{to}` 生成，
/// 里面的 `@` 与 `>` 让它不可能是合法 IRI（`>` 在 `IRIREF` 里根本不能出现）。
const SYNTHETIC_RELATION_ID: &str = "pv:located_at@pv:Device/INV-001->pv:Station/ST-001";

/// 带这条「非法字符」关系标识的图 —— 缺陷 #26 的最小复现。
fn graph_with_synthetic_relation_id() -> Graph {
    let mut graph = Graph::new(demo_schema());
    let mut device = Entity::with_key("pv", "Device", "INV-001");
    device.properties.insert("sn".into(), json!("INV-001"));
    graph.add_entity(device).unwrap();
    let mut site = Entity::new("ops:Site/S1", "ops:Site");
    site.key = Some("S1".into());
    graph.add_entity(site).unwrap();
    let mut relation = RelationInstance::new(
        SYNTHETIC_RELATION_ID,
        "located_at",
        "pv:Device/INV-001",
        "ops:Site/S1",
    );
    relation.properties.insert("since".into(), json!("2023-06"));
    relation.evidence_refs = vec!["ev:002".into()];
    relation.span = Some(onto_core::api::SourceSpan::new("model.onto", 20, 3));
    graph.add_relation(relation).unwrap();
    graph
}

/// IRI 里不允许出现的字符（RFC 3987 / Turtle `IRIREF`）。
fn iri_is_legal(iri: &str) -> bool {
    if iri.is_empty() {
        return false;
    }
    // 必须带 scheme（本投影不写相对 IRI）。
    let has_scheme = iri
        .split_once(':')
        .map(|(scheme, rest)| {
            !scheme.is_empty()
                && !rest.is_empty()
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && super::ABSOLUTE_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str())
        })
        .unwrap_or(false);
    if !has_scheme {
        return false;
    }
    // `->` 这个具体形态是缺陷 #26 的指纹：它不是 IRI 的合法组成部分。
    if iri.contains("->") {
        return false;
    }
    !iri.chars().any(|c| {
        matches!(c, '<' | '>' | '"' | '{' | '}' | '|' | '^' | '`' | '\\')
            || c.is_whitespace()
            || (c as u32) < 0x20
    })
}

/// 判据 1（**能红**）：改回「关系标识直接拼进 IRI」就必红。
///
/// 现状断言：三种 RDF 序列化里出现的每一条 IRI 都合法。缺陷 #26 的形态是
/// `urn:onto:pv:located_at@pv:Device/INV-001->pv:Station/ST-001`，它在这里会被
/// `iri_is_legal` 拦下（含 `->`、含 `>`），rdflib 那边则是
/// `does not look like a valid URI`。
#[test]
fn relation_iris_are_legal_in_all_three_serializations() {
    let graph = graph_with_synthetic_relation_id();
    let triples = super::rdf::project(&graph).expect("投影应当成功");

    let mut iris: BTreeSet<String> = BTreeSet::new();
    for triple in &triples {
        iris.insert(triple.subject.clone());
        iris.insert(triple.predicate.clone());
        match &triple.object {
            super::rdf::Term::Iri(iri) => {
                iris.insert(iri.clone());
            }
            super::rdf::Term::Literal { .. } => {}
        }
    }
    assert!(!iris.is_empty(), "空对空不算合法");
    let illegal: Vec<&String> = iris.iter().filter(|iri| !iri_is_legal(iri)).collect();
    assert!(
        illegal.is_empty(),
        "投影里有 {} 条不合规 IRI（缺陷 #26 复发？）：{illegal:?}\n全部：{iris:#?}",
        illegal.len()
    );

    // 三种产物都不得出现那条合成 IRI 的原文（不只是投影层干净）。
    for (name, bytes) in [
        ("turtle", crate::turtle::export_turtle_bytes(&graph).unwrap()),
        ("ntriples", crate::ntriples::export_ntriples_bytes(&graph).unwrap()),
        ("jsonld", super::export_jsonld_bytes(&graph).unwrap()),
    ] {
        let text = String::from_utf8(bytes).unwrap();
        // `>` 会被转义成 `\u003E`，所以两种写法都查。
        for needle in [
            "located_at@pv:Device/INV-001->",
            "located_at@pv:Device/INV-001-\\u003E",
        ] {
            assert!(
                !text.contains(needle),
                "{name} 里仍出现合成 IRI 的原文 `{needle}`（缺陷 #26）"
            );
        }
    }
}

/// 判据 2：关系落成 `rdf:Statement`，三个位置给被描述的三元组。
#[test]
fn relation_becomes_rdf_statement_with_three_positions() {
    let graph = graph_with_synthetic_relation_id();
    let triples = super::rdf::project(&graph).unwrap();
    let statement = super::rdf::reification_iri(SYNTHETIC_RELATION_ID);

    let statements: Vec<_> = triples
        .iter()
        .filter(|t| {
            t.predicate == super::rdf::RDF_TYPE
                && t.object == super::rdf::Term::Iri(super::rdf::RDF_STATEMENT.to_owned())
        })
        .collect();
    assert_eq!(statements.len(), 1, "每条关系恰好一个 rdf:Statement 节点");
    assert_eq!(statements[0].subject, statement, "具体化主语 = 关系的 IRI（双射编码）");

    let objects_of = |predicate: &str| -> Vec<&super::rdf::Term> {
        triples
            .iter()
            .filter(|t| t.subject == statement && t.predicate == predicate)
            .map(|t| &t.object)
            .collect()
    };
    assert_eq!(
        objects_of(super::rdf::RDF_SUBJECT),
        vec![&super::rdf::Term::Iri("urn:onto:pv:Device/INV-001".to_owned())],
        "rdf:subject 必须指向源实体"
    );
    assert_eq!(
        objects_of(super::rdf::RDF_PREDICATE),
        vec![&super::rdf::Term::Iri("urn:onto:pv:located_at".to_owned())],
        "rdf:predicate 必须指向关系类型（不是 onto:from 那种私有谓词）"
    );
    assert_eq!(
        objects_of(super::rdf::RDF_OBJECT),
        vec![&super::rdf::Term::Iri("urn:onto:ops:Site/S1".to_owned())],
        "rdf:object 必须指向目标实体"
    );
    // 关系自己的类也落在 rdf:type 上（SHACL targetClass 的靶子）。
    assert!(
        objects_of(super::rdf::RDF_TYPE)
            .contains(&&super::rdf::Term::Iri("urn:onto:pv:located_at".to_owned())),
        "@type 里必须有关系的类"
    );
}

/// 判据 3（**能红**）：丢掉边属性（span / 证据 / 关系属性）就必红。
///
/// 「边属性挂在该节点上」是具体化的全部意义：关系实例本身有属性与溯源，
/// 丢在别处或干脆不写，属性图的信息就静默没了。
#[test]
fn relation_edge_attributes_hang_on_the_statement_node() {
    let graph = graph_with_synthetic_relation_id();
    let triples = super::rdf::project(&graph).unwrap();
    let statement = super::rdf::reification_iri(SYNTHETIC_RELATION_ID);

    let values_on_statement: Vec<(String, String)> = triples
        .iter()
        .filter(|t| t.subject == statement)
        .map(|t| {
            let object = match &t.object {
                super::rdf::Term::Iri(iri) => format!("<{iri}>"),
                super::rdf::Term::Literal { lexical, .. } => lexical.clone(),
            };
            (t.predicate.clone(), object)
        })
        .collect();

    let span_iri = format!("urn:onto:vocab:{}", SPAN_KEY.trim_start_matches("onto:"));
    for (predicate, expected) in [
        (span_iri.clone(), "model.onto:20:3".to_owned()),
        (
            "urn:onto:vocab:kind".to_owned(),
            super::KIND_RELATION.to_owned(),
        ),
        ("urn:onto:pv:since".to_owned(), "2023-06".to_owned()),
        (
            "http://www.w3.org/ns/prov#wasDerivedFrom".to_owned(),
            "ev:002".to_owned(),
        ),
    ] {
        assert!(
            values_on_statement
                .iter()
                .any(|(p, v)| p == &predicate && v == &expected),
            "具体化节点 {statement} 上缺少边属性 <{predicate}> = {expected:?}；\
             丢掉它就是静默有损（现有：{values_on_statement:#?}）"
        );
    }
    // 边属性不许漂到实体节点上。
    assert!(
        triples
            .iter()
            .filter(|t| t.predicate == span_iri)
            .all(|t| t.subject == statement),
        "onto:span 只能挂具体化节点，不许挂到实体上"
    );
}

/// 判据 4：具体化 IRI 是关系标识的**双射**编码（编码→解码逐字节还原）。
#[test]
fn reification_iri_is_a_bijection_on_the_relation_identity() {
    for relation_id in [
        SYNTHETIC_RELATION_ID,
        "pv:located_at/1",
        "located_at@grid:Device/INV-001->om:Metric/M-001",
        "含中文与空格的标识 x",
    ] {
        let iri = super::rdf::reification_iri(relation_id);
        assert!(
            iri.starts_with(super::rdf::REIFICATION_BASE),
            "具体化 IRI 必须落在固定基座下：{iri}"
        );
        assert!(iri_is_legal(&iri), "具体化 IRI 必须合法：{iri}");
        assert!(
            !iri.contains('@') || iri.contains("%40"),
            "`@` 必须被百分号编码（或不存在）：{iri}"
        );
        assert_eq!(
            super::rdf::relation_id_from_reification(&iri).as_deref(),
            Some(relation_id),
            "编码→解码必须逐字节回到原标识"
        );
    }
    // 不是本格式的具体化 IRI ⇒ 不还原（不静默换一个标识）。
    assert_eq!(
        super::rdf::relation_id_from_reification("urn:onto:pv:located_at/1"),
        None
    );
    assert_eq!(
        super::rdf::relation_id_from_reification("urn:onto:reif:pv%ZZ"),
        None,
        "坏掉的百分号转义必须报「不认识」，不许猜"
    );
}

/// 判据 5：三格式同图 —— 关系的具体化三元组在 JSON-LD expansion 与投影里一致，
/// 且回读后 `RelationInstance`（含那条 `@`/`->` 的 id）逐字段不变。
#[test]
fn relation_reification_survives_jsonld_roundtrip() {
    let graph = graph_with_synthetic_relation_id();
    let bytes = super::export_jsonld_bytes(&graph).unwrap();
    let restored = super::import_jsonld(&bytes).expect("具体化形态必须可回读");

    assert_eq!(restored, graph, "关系实例（id/两端/属性/证据/span）必须一个不丢");
    let relation = restored.relation(SYNTHETIC_RELATION_ID).expect("id 必须逐字节还原");
    assert_eq!(relation.type_name, "located_at");
    assert_eq!(relation.from, "pv:Device/INV-001");
    assert_eq!(relation.to, "ops:Site/S1");
    assert_eq!(relation.properties.get("since"), Some(&json!("2023-06")));

    // 同图判据（本条与 three_rdf_serializations_share_one_graph 互补：
    // 后者用独立 expansion 判**全部**三元组，这里专判 `@`/`->` 这一路）。
    let document = export_document(&graph);
    let statement = super::rdf::reification_iri(SYNTHETIC_RELATION_ID);
    let node = document["@graph"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["@id"] == json!(statement))
        .expect("关系必须作为具体化节点出现在 @graph 里");
    assert_eq!(
        node["@type"],
        json!([super::STATEMENT_TYPE_KEY, "located_at"]),
        "两个类型：具体化声明 + 关系的类"
    );
    assert_eq!(node["onto:kind"], json!(super::KIND_RELATION));
}

/// 判据 6（**能红**）：抹掉具体化的一个位置就必红（缺 `rdf:subject` ⇒ 报错，不静默）。
#[test]
fn missing_reification_position_is_reported_not_dropped() {
    let graph = graph_with_synthetic_relation_id();
    let document = export_document(&graph);
    let statement = super::rdf::reification_iri(SYNTHETIC_RELATION_ID);

    for key in [
        super::SUBJECT_KEY,
        super::PREDICATE_KEY,
        super::OBJECT_KEY,
    ] {
        let mut broken = document.clone();
        for node in broken["@graph"].as_array_mut().unwrap() {
            if node["@id"] == json!(statement) {
                node.as_object_mut().unwrap().remove(key);
            }
        }
        let error = super::import_jsonld(&serde_json::to_vec(&broken).unwrap())
            .expect_err("缺具体化位置必须报错");
        assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
        assert!(error.message.contains(key), "要点名缺的是哪个位置：{error:?}");
    }
}

/// 判据 7：镜像位置不一致（`onto:from` 与 `rdf:subject` 各说一套）⇒ 报错。
#[test]
fn inconsistent_edge_predicate_and_position_is_reported() {
    let graph = graph_with_synthetic_relation_id();
    let document = export_document(&graph);
    let statement = super::rdf::reification_iri(SYNTHETIC_RELATION_ID);

    for (key, wrong) in [
        (super::FROM_KEY, json!({"@id": "pv:Device/OTHER"})),
        (super::TO_KEY, json!({"@id": "ops:Site/OTHER"})),
    ] {
        let mut broken = document.clone();
        for node in broken["@graph"].as_array_mut().unwrap() {
            if node["@id"] == json!(statement) {
                node.as_object_mut().unwrap().insert(key.to_owned(), wrong.clone());
            }
        }
        let error = super::import_jsonld(&serde_json::to_vec(&broken).unwrap())
            .expect_err("镜像位置不一致必须报错");
        assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
        assert!(
            error.message.contains("不一致"),
            "报错要说清是「不一致」而不是别的：{error:?}"
        );
    }
}

/// 判据 8：具体化是有损面之外的新映射，必须在文件头写清（AC-23 的「有损清单」）。
#[test]
fn rdf_header_declares_relation_as_statement() {
    let graph = graph_with_synthetic_relation_id();
    for (name, bytes) in [
        ("turtle", crate::turtle::export_turtle_bytes(&graph).unwrap()),
        ("ntriples", crate::ntriples::export_ntriples_bytes(&graph).unwrap()),
    ] {
        let text = String::from_utf8(bytes).unwrap();
        assert!(
            text.contains("relation-as-statement"),
            "{name} 的文件头必须声明关系落成具体化"
        );
    }
}
