//! JSON-LD 导出与同构回读（04-验收与测试.md AC-07；02-设计.md §10.1）。
//!
//! 用例按 brief #48 的 DONE 逐条对齐：导出 schema 与实例、`@context` 固定、
//! 两次导出字节一致、导出→回读同构（AC-07）、含引号与反斜杠的名字不被破坏；
//! 另加「不静默丢」的三条反例（05 Q-12 / 本波 R3）与错误码归属（02 §14.1）。

use serde_json::{json, Value};

use onto_core::api::{codes, SourceSpan};
use onto_core::graph::{Assertion, Entity, Graph, RelationInstance};
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, DataType, Namespace, PropertyDef, RelationDef,
    Schema, TypeDef, TypeKind, ValueRange,
};
use onto_core::version::Bitemporal;
use onto_export::jsonld::{
    context_for, export_jsonld, export_jsonld_bytes, import_jsonld, rdf::reification_iri, Vocabulary,
    ASSERTIONS_KEY, META_KEY, SCHEMA_KEY,
};

fn demo_schema() -> Schema {
    let mut schema = Schema::new("pv");
    // W11：`@context` 由模型命名空间生成，占位域名（example.com 等）被 AC-22 明令禁止，
    // 所以样本用确定性的 URN 基座（不是占位域名，也不依赖网络解析）。
    schema.add_namespace(Namespace::new("pv", "pv", "urn:onto:pv:"));
    schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
    let mut device_type = TypeDef::new("pv:Device", "Device", TypeKind::Entity);
    device_type.label = Some("设备".into());
    device_type.description = Some("被监控的物理设备".into());
    device_type.is_abstract = false;
    device_type.span = Some(SourceSpan::new("model.onto", 3, 1));
    schema.add_type(device_type);
    schema.add_type(TypeDef::new("pv:Alarm", "Alarm", TypeKind::Entity));

    // 属性定义（`Schema.properties`；W2c 裁决 4 新增的一层，必须可往返）。
    let mut sn = PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String);
    sn.required = true;
    sn.unique = true;
    sn.span = Some(SourceSpan::new("model.onto", 4, 3).with_len(2));
    schema.add_property(sn);
    let mut rated_kw =
        PropertyDef::new("pv:Device.rated_kw", "pv:Device", "rated_kw", DataType::Decimal);
    rated_kw.range = Some(ValueRange::new(Some("0".into()), Some("1000".into())));
    rated_kw.unit = Some("kW".into());
    schema.add_property(rated_kw);
    let mut kind =
        PropertyDef::new("pv:Device.kind", "pv:Device", "kind", DataType::Enum("pv:DeviceKind".into()));
    kind.enum_values = vec!["inverter".into(), "meter".into()];
    schema.add_property(kind);
    let mut station_ref =
        PropertyDef::new("pv:Device.station", "pv:Device", "station", DataType::Ref("pv:Station".into()));
    station_ref.span = Some(SourceSpan::new("model.onto", 9, 3));
    schema.add_property(station_ref);
    let mut tags = PropertyDef::new(
        "pv:Device.tags",
        "pv:Device",
        "tags",
        DataType::List(Box::new(DataType::String)),
    );
    tags.span = None;
    schema.add_property(tags);

    let mut located_at =
        RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
    located_at.src_card = Cardinality::parse("1..1").unwrap();
    located_at.dst_card = Cardinality::parse("0..*").unwrap();
    located_at.inverse = Some("pv:hosts".into());
    schema.add_relation(located_at);
    let mut unique_sn = ConstraintDef::new("pv:unique_sn", ConstraintKind::Unique, "pv:Device.sn");
    unique_sn.params = vec!["sn".into()];
    unique_sn.message = "同一命名空间内序列号必须唯一".into();
    schema.add_constraint(unique_sn);
    schema
}

fn device(key: &str) -> Entity {
    let mut entity = Entity::with_key("pv", "Device", key);
    entity.properties.insert("sn".into(), json!(key));
    entity.properties.insert("rated_kw".into(), json!(12.5));
    entity.labels = vec![format!("设备-{key}")];
    entity.evidence_refs = vec!["ev:001".into()];
    entity.status = Some("active".into());
    entity.temporal = Bitemporal::new()
        .with_valid(Some("2024-01-01T00:00:00Z".into()), None)
        .with_tx_from("2024-01-02T00:00:00Z");
    entity.span = Some(SourceSpan::new("model.onto", 12, 5).with_len(4));
    entity
}

fn station(key: &str) -> Entity {
    Entity::with_key("pv", "Station", key)
}

fn located_at(id: &str, from: &str, to: &str) -> RelationInstance {
    let mut relation = RelationInstance::new(id, "located_at", from, to);
    relation.properties.insert("since".into(), json!("2023-06"));
    relation.evidence_refs = vec!["ev:002".into()];
    relation.temporal = Bitemporal::new().with_tx_from("2024-01-03T00:00:00Z");
    relation.span = Some(SourceSpan::new("model.onto", 20, 3));
    relation
}

/// 一个「有 schema、有实例、有边、有属性、有时态」的图。
fn demo_graph() -> Graph {
    let mut graph = Graph::new(demo_schema());
    graph.add_entity(station("ST1")).unwrap();
    graph.add_entity(device("D1")).unwrap();
    graph.add_entity(device("D2")).unwrap();
    graph
        .add_relation(located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"))
        .unwrap();
    graph
        .add_relation(located_at("pv:located_at/2", "pv:Device/D2", "pv:Station/ST1"))
        .unwrap();
    for assertion in demo_assertions() {
        graph.add_assertion(assertion);
    }
    graph
}

/// 断言样本（`Graph.assertions`；W2c 裁决 5 新增），覆盖：JSON 值有多种形态、
/// `status` 有/无、证据引用、`span` 有/无。
fn demo_assertions() -> Vec<Assertion> {
    let mut plain = Assertion::new("pv:Device/D1", "sn", json!("D1"));
    plain.status = Some("verified".into());
    plain.evidence_refs = vec!["ev:001".into()];
    plain.span = Some(SourceSpan::new("model.onto", 12, 1).with_len(4));

    // 无 status、无 span、值为对象的边界形态不能被压扁成 'null'。
    let mut structured = Assertion::new(
        "pv:Device/D2",
        "capacity",
        json!({ "value": 3, "unit": "kW", "tags": ["a", "b"] }),
    );
    structured.status = None;
    structured.span = None;

    vec![plain, structured]
}

/// 与 [`demo_graph`] 同构，但插入顺序相反（确定性判据用）。
fn demo_graph_reversed() -> Graph {
    let mut graph = Graph::new(demo_schema());
    graph
        .add_relation(located_at("pv:located_at/2", "pv:Device/D2", "pv:Station/ST1"))
        .unwrap();
    graph
        .add_relation(located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"))
        .unwrap();
    graph.add_entity(device("D2")).unwrap();
    graph.add_entity(device("D1")).unwrap();
    graph.add_entity(station("ST1")).unwrap();
    for assertion in demo_assertions().into_iter().rev() {
        graph.add_assertion(assertion);
    }
    graph
}

/// AC-07 的五类计数（entities / relations / types / properties / assertions）。
fn counts(graph: &Graph) -> (usize, usize, usize, usize, usize) {
    (
        graph.entity_count(),
        graph.relation_count(),
        graph.schema().types().count(),
        graph.schema().property_count(),
        graph.assertion_count(),
    )
}

fn to_text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("导出必须是 UTF-8")
}

fn parse_document(graph: &Graph) -> Value {
    serde_json::from_slice(&export_jsonld_bytes(graph).expect("导出失败"))
        .expect("导出必须是合法 JSON")
}

// DONE 1：导出 schema 与实例 —— 顶层带 @context / @graph / onto:schema，节点与类型都在。
#[test]
fn export_covers_schema_and_instances() {
    let graph = demo_graph();
    let document = parse_document(&graph);

    assert_eq!(
        document["@context"],
        context_for(&Vocabulary::from_schema(&demo_schema()).unwrap()),
        "@context 必须由模型命名空间生成（AC-22）"
    );
    assert_eq!(document["@context"]["@version"], json!(1.1));
    assert_eq!(document["@context"]["pv"], json!("urn:onto:pv:"));
    assert_eq!(document[META_KEY]["format"], json!("jsonld"), "文件头必须声明格式");
    assert_eq!(
        document[SCHEMA_KEY]["defaultNamespace"],
        json!("pv"),
        "schema 段必须记录默认命名空间"
    );
    assert_eq!(document[SCHEMA_KEY]["namespaces"][0]["prefix"], json!("pv"));
    assert_eq!(document[SCHEMA_KEY]["types"].as_array().unwrap().len(), 3);
    assert_eq!(
        document[SCHEMA_KEY]["relations"][0]["srcCard"],
        json!("1..1")
    );
    assert_eq!(
        document[SCHEMA_KEY]["relations"][0]["inverse"],
        json!("pv:hosts")
    );
    assert_eq!(document[SCHEMA_KEY]["constraints"][0]["kind"], json!("unique"));
    assert_eq!(document[SCHEMA_KEY]["constraints"][0]["severity"], json!("error"));

    let nodes = document["@graph"].as_array().unwrap();
    assert_eq!(nodes.len(), 5, "3 个实体 + 2 条关系实例");

    // 关系实例落成**标准 RDF 具体化**（缺陷 #26）：@id = 具体化 IRI（关系标识的双射
    // 百分号编码，不是带 `@`/`->` 的合成 IRI），@type = rdf:Statement，被描述的三元组
    // 由 rdf:subject / rdf:predicate / rdf:object 三个位置给出。
    let statement = reification_iri("pv:located_at/1");
    let edge = nodes
        .iter()
        .find(|node| node["@id"] == json!(statement))
        .expect("关系实例必须作为 rdf:Statement 节点出现在 @graph 里");
    assert_eq!(
        edge["@type"],
        json!(["rdf:Statement", "located_at"]),
        "关系节点两个类型：具体化声明 + 关系类（后者承载 type_name）"
    );
    assert_eq!(edge["onto:kind"], json!("relation"));
    // 位置写成节点引用（`{"@id": …}`），JSON-LD expansion 才产得出 IRI 宾语。
    assert_eq!(edge["rdf:subject"], json!({"@id": "pv:Device/D1"}));
    assert_eq!(
        edge["rdf:predicate"],
        json!({"@id": "urn:onto:pv:located_at"}),
        "谓词位置写展开后的绝对 IRI：真 JSON-LD 处理器对 @id 值不走 @vocab"
    );
    assert_eq!(edge["rdf:object"], json!({"@id": "pv:Station/ST1"}));
    // 属性图视图的边谓词保留（与 rdf:subject/rdf:object 同指一处）。
    assert_eq!(edge["onto:from"], json!({"@id": "pv:Device/D1"}));
    assert_eq!(edge["onto:to"], json!({"@id": "pv:Station/ST1"}));
    assert_eq!(edge["since"], json!("2023-06"), "关系属性映射为谓词");

    // 实体：属性平铺为谓词，元数据走 onto:*。
    let device_node = nodes
        .iter()
        .find(|node| node["@id"] == json!("pv:Device/D1"))
        .unwrap();
    assert_eq!(device_node["@type"], json!("Device"));
    assert_eq!(device_node["onto:kind"], json!("entity"));
    assert_eq!(device_node["sn"], json!("D1"));
    assert_eq!(device_node["rated_kw"], json!(12.5));
    assert_eq!(device_node["onto:key"], json!("D1"));
    assert_eq!(device_node["onto:label"], json!(["设备-D1"]));
    assert_eq!(device_node["onto:status"], json!("active"));
    assert_eq!(device_node["prov:wasDerivedFrom"], json!(["ev:001"]));
    assert_eq!(device_node["time:hasBeginning"], json!("2024-01-01T00:00:00Z"));
    assert_eq!(device_node["onto:txFrom"], json!("2024-01-02T00:00:00Z"));
    assert_eq!(device_node["onto:span"]["file"], json!("model.onto"));
    assert_eq!(device_node["onto:span"]["column"], json!(5));
    assert_eq!(device_node["onto:span"]["len"], json!(4));
    assert!(
        device_node.get("time:hasEnd").is_none(),
        "未声明的时态字段不写出，避免伪造事实"
    );
}

// DONE 2：@context 由模型生成 —— 内联对象（不指向网络），且随模型命名空间变化。
#[test]
fn context_is_generated_from_model_and_offline() {
    let vocabulary = Vocabulary::from_schema(&demo_schema()).unwrap();
    let expected = context_for(&vocabulary);
    assert!(expected.is_object(), "@context 必须是内联对象；字符串（远程上下文）会引入网络依赖");
    assert_eq!(expected["@version"], json!(1.1), "AC-22：必须声明 JSON-LD 1.1");
    assert_eq!(
        expected["@vocab"], json!("urn:onto:pv:"),
        "AC-22：@vocab = 默认命名空间的 iri_base"
    );

    // 断言「随模型变化」而不是「固定常量」：换一个 schema 就必须换一份 @context，
    // 否则「每个前缀映射到它自己的 IRI」这条无法成立。
    let mut other = Schema::new("ops");
    other.add_namespace(Namespace::new("ops", "ops", "urn:onto:ops:"));
    let other_context = context_for(&Vocabulary::from_schema(&other).unwrap());
    assert_eq!(other_context["@vocab"], json!("urn:onto:ops:"));
    assert_eq!(other_context["ops"], json!("urn:onto:ops:"));
    assert_ne!(other_context, expected, "@context 必须随模型命名空间变化");

    // 同一模型的空图与有实例图：@context 相同（只由 schema 决定，与实例无关）。
    let empty = parse_document(&Graph::new(demo_schema()));
    let full = parse_document(&demo_graph());
    assert_eq!(empty["@context"], full["@context"], "同一 @context 不随实例变化");
}

// DONE 3：确定性 —— 同输入两次导出字节完全一致；插入顺序不影响字节。
#[test]
fn export_is_byte_deterministic() {
    let graph = demo_graph();
    let first = export_jsonld_bytes(&graph).unwrap();
    let second = export_jsonld_bytes(&graph).unwrap();
    assert_eq!(first, second, "两次导出必须字节相同");

    let reordered = export_jsonld_bytes(&demo_graph_reversed()).unwrap();
    assert_eq!(first, reordered, "插入顺序不得影响导出字节");

    // 走 Write 接口的版本也必须产出同样的字节。
    let mut sink: Vec<u8> = Vec::new();
    export_jsonld(&graph, &mut sink).unwrap();
    assert_eq!(first, sink);

    let text = to_text(&first);
    assert!(text.ends_with('\n'), "保留一个结尾换行，便于 diff");
    assert!(
        !text.contains("/Users/") && !text.contains(env!("CARGO_MANIFEST_DIR")),
        "输出里不得出现绝对路径"
    );
}

// DONE 4：AC-07 —— 导出再导入，节点/边/标识/属性值（含时态与 span）完全一致。
#[test]
fn roundtrip_is_isomorphic() {
    let graph = demo_graph();
    assert!(graph.validate_refs().is_empty(), "样本模型本身必须合法");

    let bytes = export_jsonld_bytes(&graph).unwrap();
    let restored = import_jsonld(&bytes).expect("回读失败");

    // 全图逐字段相等：标识、类型、属性、证据、时态、span、邻接表。
    assert_eq!(graph, restored, "AC-07：回读必须与原图同构");

    // 再显式列出 AC-07 的四项判据，避免「整体相等」掩盖字段缺失。
    assert_eq!(graph.entity_count(), restored.entity_count(), "节点数");
    assert_eq!(graph.relation_count(), restored.relation_count(), "边数");
    let ids: Vec<&str> = graph.entity_ids().collect();
    let restored_ids: Vec<&str> = restored.entity_ids().collect();
    assert_eq!(ids, restored_ids, "标识集合与顺序");
    for id in graph.entity_ids() {
        let left = graph.entity(id).unwrap();
        let right = restored.entity(id).unwrap();
        assert_eq!(left.type_name, right.type_name, "类型 {id}");
        assert_eq!(left.properties, right.properties, "属性值 {id}");
        assert_eq!(left.temporal, right.temporal, "双时态 {id}");
        assert_eq!(left.span, right.span, "源位置 {id}");
        assert_eq!(left.evidence_refs, right.evidence_refs, "证据 {id}");
    }
    for id in graph.relation_ids() {
        let left = graph.relation(id).unwrap();
        let right = restored.relation(id).unwrap();
        assert_eq!(
            (left.from.as_str(), left.type_name.as_str(), left.to.as_str()),
            (right.from.as_str(), right.type_name.as_str(), right.to.as_str()),
            "边的 (from, type, to) {id}"
        );
        assert_eq!(left.properties, right.properties, "关系属性 {id}");
    }

    // 再导出一次仍然字节相同：往返是幂等的。
    assert_eq!(bytes, export_jsonld_bytes(&restored).unwrap());
}

// DONE 5：含引号、反斜杠、换行与尖括号的名字不被破坏（转义正确且可完整回读）。
#[test]
fn quotes_and_backslashes_survive() {
    let mut graph = Graph::new(demo_schema());
    let mut entity = Entity::new("pv:Device/D\"1\\2", "Device");
    entity.labels = vec!["a\"b\\c\nd<e>".into()];
    entity.properties.insert("sn".into(), json!("q\"uo\\te"));
    entity
        .properties
        .insert("note\"key".into(), json!("line1\nline2\\end</script>"));
    graph.add_entity(entity).unwrap();

    let bytes = export_jsonld_bytes(&graph).unwrap();
    let text = to_text(&bytes);
    assert!(text.contains("\\\""), "引号必须被转义为 \\\"");
    assert!(text.contains("\\\\"), "反斜杠必须被转义为 \\\\");
    assert!(
        !text.contains("</script>"),
        "尖括号文本必须转义后再出现，避免注入"
    );

    let restored = import_jsonld(&bytes).expect("回读失败");
    assert_eq!(graph, restored, "特殊字符必须原样回读");
    assert_eq!(
        restored
            .entity("pv:Device/D\"1\\2")
            .unwrap()
            .properties
            .get("note\"key"),
        Some(&json!("line1\nline2\\end</script>"))
    );
}

// 反例 1（R3 不静默丢）：顶层出现未知成员必须报 ONTO-EXPORT-001，不能忽略。
#[test]
fn unknown_top_level_member_is_reported() {
    let mut document = parse_document(&demo_graph());
    document["onto:extra"] = json!({"dropped": true});

    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
    assert!(error.message.contains("onto:extra"), "{error:?}");
    assert!(error.hint.is_some(), "报错必须给修复方向");
}

// 反例 2（R3 不静默丢）：节点出现未知保留谓词 / 未知 @ 关键字，同样报错。
#[test]
fn unknown_reserved_predicate_is_reported() {
    let mut document = parse_document(&demo_graph());
    document["@graph"][0]["onto:unknownState"] = json!("x");
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
    assert!(error.message.contains("onto:unknownState"), "{error:?}");

    let mut document = parse_document(&demo_graph());
    document["@graph"][0]["@reverse"] = json!({});
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
    assert!(error.message.contains("@reverse"), "{error:?}");
}

// 反例 3：@context 不匹配、缺 onto:schema、缺 @graph 都是无法还原，不是「空模型」。
#[test]
fn unrestorable_documents_are_rejected() {
    let mut document = parse_document(&demo_graph());
    document["@context"] = json!({"@vocab": "https://evil.example/"});
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
    assert!(error.message.contains("@context"), "{error:?}");

    let mut document = parse_document(&demo_graph());
    document.as_object_mut().unwrap().remove(SCHEMA_KEY);
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
    assert!(error.message.contains("onto:schema"), "{error:?}");

    let mut document = parse_document(&demo_graph());
    document.as_object_mut().unwrap().remove("@graph");
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
    assert!(error.message.contains("@graph"), "{error:?}");
}

// 错误码归属：字节不是合法 JSON 归 ONTO-PARSE-001；重复标识归 ONTO-KEY-001（不静默合并）。
#[test]
fn error_codes_follow_documented_families() {
    let error = import_jsonld(b"{ not json").unwrap_err();
    assert_eq!(error.code, codes::PARSE_001, "{error:?}");

    let mut document = parse_document(&demo_graph());
    let duplicated = document["@graph"][0].clone();
    document["@graph"]
        .as_array_mut()
        .unwrap()
        .push(duplicated);
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::KEY_001, "{error:?}");
    assert_eq!(
        error.subject.as_deref(),
        Some("pv:Device/D1"),
        "重复标识必须报出主体"
    );

    // 空图也能往返（0 个节点的边界不能靠「有节点」蒙对）。
    let empty = Graph::new(demo_schema());
    let restored = import_jsonld(&export_jsonld_bytes(&empty).unwrap()).unwrap();
    assert_eq!(empty, restored);
    assert_eq!(restored.entity_count() + restored.relation_count(), 0);
}

// W2i #173 / AC-07：五类计数（entities / relations / types / properties / assertions）
// 往返后必须逐项相等 —— 一项都不许从比对里去掉。
#[test]
fn ac07_five_class_counts_survive_roundtrip() {
    let graph = demo_graph();
    let restored = import_jsonld(&export_jsonld_bytes(&graph).unwrap()).unwrap();

    let before = counts(&graph);
    let after = counts(&restored);
    assert_eq!(before, after, "AC-07：五类计数必须逐项相等（entities/relations/types/properties/assertions）");
    assert_eq!(before, (3, 2, 3, 5, 2), "样本自身的五类计数（防判据空跑）");
    assert_eq!(restored.schema().property_count(), 5, "properties 不许丢成 0");
    assert_eq!(restored.assertion_count(), 2, "assertions 不许丢成 0");
}

// 属性定义（Schema.properties）往返：每个字段都在，含 enum/ref/list 的 datatype 嵌套、
// range 双端、enum_values、unit、span。
#[test]
fn roundtrip_preserves_property_definitions() {
    let graph = demo_graph();
    let document = parse_document(&graph);
    let properties = document[SCHEMA_KEY]["properties"].as_array().unwrap();
    assert_eq!(properties.len(), 5, "schema 段必须写出 properties 数组");

    let kind = properties
        .iter()
        .find(|item| item["id"] == json!("pv:Device.kind"))
        .expect("属性定义必须按 id 出现在 properties 里");
    assert_eq!(kind["datatype"], json!({ "enum": "pv:DeviceKind" }), "enum 绑定名不许丢");
    assert_eq!(kind["enum_values"], json!(["inverter", "meter"]));

    let station = properties
        .iter()
        .find(|item| item["id"] == json!("pv:Device.station"))
        .unwrap();
    assert_eq!(station["datatype"], json!({ "ref": "pv:Station" }), "ref 绑定名不许丢");

    let tags = properties
        .iter()
        .find(|item| item["id"] == json!("pv:Device.tags"))
        .unwrap();
    assert_eq!(tags["datatype"], json!({ "list": "string" }), "list 内层类型不许丢");

    let rated_kw = properties
        .iter()
        .find(|item| item["id"] == json!("pv:Device.rated_kw"))
        .unwrap();
    assert_eq!(rated_kw["range"], json!({ "min": "0", "max": "1000" }));
    assert_eq!(rated_kw["unit"], json!("kW"));

    let restored = import_jsonld(&export_jsonld_bytes(&graph).unwrap()).unwrap();
    let left: Vec<_> = graph.schema().properties().cloned().collect();
    let right: Vec<_> = restored.schema().properties().cloned().collect();
    assert_eq!(left, right, "属性定义必须逐字段相等（span / range / unit / enum_values）");
    assert_eq!(
        restored.schema().property("pv:Device.sn").unwrap().span,
        Some(SourceSpan::new("model.onto", 4, 3).with_len(2)),
        "属性定义的 span 也要回读"
    );
    assert_eq!(
        restored.schema().types().find(|t| t.id == "pv:Device").unwrap().span,
        Some(SourceSpan::new("model.onto", 3, 1)),
        "类型 span 也要回读"
    );
}

// 断言（Graph.assertions）往返：JSON 值、status、evidence_refs、span 全在。
#[test]
fn roundtrip_preserves_assertions() {
    let graph = demo_graph();
    let document = parse_document(&graph);
    let assertions = document[ASSERTIONS_KEY].as_array().unwrap();
    assert_eq!(assertions.len(), 2, "断言必须写成顶层 onto:assertions 数组");
    assert_eq!(assertions[0]["subject"], json!("pv:Device/D1"));
    assert_eq!(assertions[0]["predicate"], json!("sn"));
    assert_eq!(assertions[0]["value"], json!("D1"));
    assert_eq!(assertions[0]["status"], json!("verified"));
    assert_eq!(assertions[0]["evidence_refs"], json!(["ev:001"]));
    assert_eq!(assertions[0]["span"]["line"], json!(12));

    let restored = import_jsonld(&export_jsonld_bytes(&graph).unwrap()).unwrap();
    assert_eq!(graph.assertions(), restored.assertions(), "断言必须逐字段相等（含顺序）");
    let structured = restored
        .assertions()
        .iter()
        .find(|a| a.predicate == "capacity")
        .expect("对象形态的断言值不许被压扁");
    assert_eq!(
        structured.value,
        json!({ "value": 3, "unit": "kW", "tags": ["a", "b"] })
    );
    assert_eq!(structured.status, None);
    assert_eq!(structured.span, None);
}

// 确定性：断言与属性定义也不得引入插入顺序依赖（R4）。
#[test]
fn properties_and_assertions_are_order_independent() {
    let forward = export_jsonld_bytes(&demo_graph()).unwrap();
    let backward = export_jsonld_bytes(&demo_graph_reversed()).unwrap();
    assert_eq!(forward, backward, "断言/属性的插入顺序不得影响导出字节");
}

// R3：无法还原的属性定义与断言必须报 ONTO-EXPORT-001，不许静默丢成 0 条。
#[test]
fn unrestorable_properties_and_assertions_are_reported() {
    // 属性缺 datatype。
    let mut document = parse_document(&demo_graph());
    let dropped = document[SCHEMA_KEY]["properties"][0]
        .as_object_mut()
        .unwrap()
        .remove("datatype")
        .unwrap();
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
    assert!(error.message.contains("属性定义无法还原"), "{error:?}");
    assert!(error.hint.is_some());

    // 属性 datatype 取值不认识（enum/ref/list 必须写成单键对象）。
    let mut document = parse_document(&demo_graph());
    document[SCHEMA_KEY]["properties"][0]["datatype"] = json!("Bogus");
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");

    // 断言缺 predicate。
    let mut document = parse_document(&demo_graph());
    document[ASSERTIONS_KEY][0]
        .as_object_mut()
        .unwrap()
        .remove("predicate");
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");
    assert!(error.message.contains("断言无法还原"), "{error:?}");
    assert_eq!(error.subject.as_deref(), Some("pv:Device/D1"), "断言报错要带主体");

    // onto:assertions 不是数组。
    let mut document = parse_document(&demo_graph());
    document[ASSERTIONS_KEY] = json!("nope");
    let error = import_jsonld(document.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001, "{error:?}");

    // 但「缺 onto:assertions 键」= 没有断言（向旧字节兼容），不是错误。
    let mut document = parse_document(&demo_graph());
    document.as_object_mut().unwrap().remove(ASSERTIONS_KEY);
    let restored = import_jsonld(document.to_string().as_bytes()).unwrap();
    assert_eq!(restored.assertion_count(), 0);
    assert_eq!(restored.schema().property_count(), 5, "属性仍在（缺键只影响断言）");

    let _ = dropped;
}
