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
        out.insert((subject.clone(), rdf_type.clone(), expand(node["@type"].as_str().expect("@type"))));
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
