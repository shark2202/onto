//! JSON-LD 导出与同构回读（04-验收与测试.md AC-07；02-设计.md §10.1）。
//!
//! 用例按 brief #48 的 DONE 逐条对齐：导出 schema 与实例、`@context` 固定、
//! 两次导出字节一致、导出→回读同构（AC-07）、含引号与反斜杠的名字不被破坏；
//! 另加「不静默丢」的三条反例（05 Q-12 / 本波 R3）与错误码归属（02 §14.1）。

use serde_json::{json, Value};

use onto_core::api::{codes, SourceSpan};
use onto_core::graph::{Entity, Graph, RelationInstance};
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, Namespace, RelationDef, Schema, TypeDef, TypeKind,
};
use onto_core::version::Bitemporal;
use onto_export::jsonld::{context, export_jsonld, export_jsonld_bytes, import_jsonld, SCHEMA_KEY};

fn demo_schema() -> Schema {
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new(
        "pv",
        "pv",
        "https://example.com/pv/",
    ));
    schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Alarm", "Alarm", TypeKind::Entity));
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
    graph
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
    graph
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

    assert_eq!(document["@context"], context(), "@context 必须是固定常量");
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

    // 关系实例作为带 @id / @type 的节点，两端用 onto:from / onto:to。
    let edge = nodes
        .iter()
        .find(|node| node["@id"] == json!("pv:located_at/1"))
        .expect("关系实例必须出现在 @graph 里");
    assert_eq!(edge["@type"], json!("located_at"));
    assert_eq!(edge["onto:kind"], json!("relation"));
    assert_eq!(edge["onto:from"], json!("pv:Device/D1"));
    assert_eq!(edge["onto:to"], json!("pv:Station/ST1"));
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
    assert_eq!(device_node["onto:validFrom"], json!("2024-01-01T00:00:00Z"));
    assert_eq!(device_node["onto:txFrom"], json!("2024-01-02T00:00:00Z"));
    assert_eq!(device_node["onto:span"]["file"], json!("model.onto"));
    assert_eq!(device_node["onto:span"]["column"], json!(5));
    assert_eq!(device_node["onto:span"]["len"], json!(4));
    assert!(
        device_node.get("onto:validTo").is_none(),
        "未声明的时态字段不写出，避免伪造事实"
    );
}

// DONE 2：@context 固定 —— 是内联常量对象，不是指向网络的 URL。
#[test]
fn context_is_fixed_and_offline() {
    let expected = json!({
        "@vocab": "https://onto.example/vocab#",
        "onto": "https://onto.example/onto#",
        "prov": "http://www.w3.org/ns/prov#",
        "xsd": "http://www.w3.org/2001/XMLSchema#",
    });
    assert_eq!(context(), expected);

    let empty = parse_document(&Graph::new(demo_schema()));
    let full = parse_document(&demo_graph());
    assert_eq!(empty["@context"], full["@context"], "同一 @context 不随图变化");
    assert!(
        expected.is_object(),
        "@context 必须是内联对象；字符串（远程上下文）会引入网络依赖"
    );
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
