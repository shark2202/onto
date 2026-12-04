//! 语言前端的用例：词法、语法、名称解析、类型检查、确定性。

use crate::lower::{loss_tag, loss_tags, to_graph, to_properties, to_schema};
use crate::parser::{Prim, Predicate, TypeExpr, Value};
use crate::resolver::Resolution;
use crate::{lex, parse};
use onto_core::api::codes;
use onto_core::schema::{Cardinality, ConstraintKind, DataType, TypeKind};

const EXAMPLE: &str = r#"
namespace pv

enum DeviceKind { INVERTER, METER, WEATHER }

type Station {
  code: string! @key
  name: string!
  province: string?
}

type Device {
  sn: string! @key
  kind: DeviceKind!
  station: Station!
  capacity: decimal @unit("kW")
}

relation located_at: Device -> Station { src: 1..1, dst: 0..* }

constraint station_required on Device { require station }
constraint unique_sn on Device { unique sn }

entity ST1: Station {
  code = "ST-001"
  name = "海翼光伏"
  province = "福建"
}

entity D1: Device {
  sn = "INV-001"
  kind = INVERTER
  station = ST1
  capacity = 100.0
}
"#;

#[test]
fn lexer_emits_keywords_qualified_prefix_strings_numbers_and_symbols() {
    let src = r#"
namespace pv
// 行注释
enum Kind { A, B }
type T { sn: string! @key capacity: decimal @unit("kW") }
relation r: pv.T -> T { src: 1..1, dst: 0..* }
entity E: T { capacity = 100.0 name = "海翼" }
"#;
    let (tokens, diagnostics) = lex(src, "m.onto");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let tags: Vec<&str> = tokens.iter().map(|t| t.kind.tag()).collect();
    assert_eq!(tags.first(), Some(&"namespace"));
    assert!(tags.contains(&"ident"));
    assert!(tags.contains(&"@"));
    assert!(tags.contains(&".."));
    assert!(tags.contains(&"->"));
    assert!(tags.contains(&"string"));
    assert_eq!(tags.last(), Some(&"<文件结束>"));

    // 命名空间限定名：Ident Dot Ident 三段
    let idx = tokens
        .iter()
        .position(|t| t.kind == crate::TokenKind::Dot)
        .expect("应出现 `.` token");
    assert!(matches!(tokens[idx - 1].kind, crate::TokenKind::Ident(_)));
    assert!(matches!(tokens[idx + 1].kind, crate::TokenKind::Ident(_)));

    // 小数与字符串原样保留
    assert!(tokens
        .iter()
        .any(|t| t.kind == crate::TokenKind::Decimal("100.0".to_string())));
    assert!(tokens
        .iter()
        .any(|t| t.kind == crate::TokenKind::Str("海翼".to_string())));
}

#[test]
fn lexer_positions_are_1_based_across_lines() {
    let src = "namespace pv\nentity E: T { }";
    let (tokens, _) = lex(src, "m.onto");
    let entity = tokens
        .iter()
        .find(|t| t.kind == crate::TokenKind::KwEntity)
        .expect("entity 关键字");
    assert_eq!(entity.span.file, "m.onto");
    assert_eq!(entity.span.line, 2);
    assert_eq!(entity.span.col, 1);
}

#[test]
fn full_example_parses_with_no_diagnostics() {
    let (ast, diagnostics) = parse(EXAMPLE, "model.onto");
    assert!(diagnostics.is_empty(), "不该有诊断：{diagnostics:?}");
    assert_eq!(ast.namespaces.len(), 1);
    assert_eq!(ast.namespaces[0].name, "pv");
    assert_eq!(ast.enums.len(), 1);
    assert_eq!(ast.enums[0].members, vec!["INVERTER", "METER", "WEATHER"]);
    assert_eq!(ast.types.len(), 2);
    assert_eq!(ast.relations.len(), 1);
    assert_eq!(ast.constraints.len(), 2);
    assert_eq!(ast.entities.len(), 2);

    let device = ast
        .types
        .iter()
        .find(|t| t.name == "Device")
        .expect("Device 类型");
    assert_eq!(device.members.len(), 4);
    let sn = &device.members[0];
    assert_eq!(sn.name, "sn");
    assert_eq!(sn.ty, TypeExpr::Prim(Prim::String));
    assert!(sn.required);
    assert!(crate::Annotation::has(&sn.annotations, "key"));
    // 无后缀按 03 §6.2 默认必填
    assert!(device.members[3].required);
    assert_eq!(device.members[3].annotations[0].name, "unit");
    assert_eq!(
        device.members[3].annotations[0].args,
        vec![Value::Str("kW".to_string())]
    );

    let station = &ast.types[0];
    assert!(!station.members[2].required, "`?` 才是可选");

    let rel = &ast.relations[0];
    assert_eq!((rel.from.as_str(), rel.to.as_str()), ("Device", "Station"));
    assert_eq!((rel.src.min, rel.src.max), (1, Some(1)));
    assert_eq!((rel.dst.min, rel.dst.max), (0, None));

    match &ast.constraints[0].predicate {
        Predicate::Require(field) => assert_eq!(field, "station"),
        other => panic!("期待 require，实际 {other:?}"),
    }

    let d1 = ast.entities.iter().find(|e| e.name == "D1").expect("D1");
    assert_eq!(d1.type_name, "Device");
    assert_eq!(d1.assignments.len(), 4);
    assert!(matches!(d1.assignments[2].value, Value::Ref(ref r) if r == "ST1"));
}

#[test]
fn syntax_error_carries_file_line_column_and_parse_001() {
    let src = "namespace pv\ntype Station {\n  code string!\n}\n";
    let (_ast, diagnostics) = parse(src, "fixtures/bad.onto");
    let d = diagnostics
        .iter()
        .find(|d| d.code == codes::PARSE_001)
        .unwrap_or_else(|| panic!("应有 PARSE_001，实际 {diagnostics:?}"));
    assert_eq!(d.severity, onto_core::api::Severity::Error);
    let span = d.span.as_ref().expect("语法错误必须带 span");
    assert_eq!(span.file, "fixtures/bad.onto");
    assert_eq!(span.line, 3, "缺 `:` 的位置在第 3 行：{span:?}");
    assert!(span.col >= 1);
}

#[test]
fn unclosed_brace_reports_parse_001_with_position() {
    let src = "namespace pv\n\ntype Station {\n  code: string!\n";
    let (_ast, diagnostics) = parse(src, "m.onto");
    let d = diagnostics
        .iter()
        .find(|d| d.code == codes::PARSE_001)
        .expect("应有 PARSE_001");
    let span = d.span.as_ref().expect("必须带 span");
    assert_eq!(span.file, "m.onto");
    assert!(span.line >= 4, "位置应停在文件尾部：{span:?}");
}

#[test]
fn resolver_unknown_type_is_ref_001_with_subject_and_span() {
    let src = "namespace pv\n\ntype Station { code: string! }\n\nentity D1: Missing { code = \"x\" }\n";
    let (ast, diagnostics) = parse(src, "m.onto");
    assert_eq!(ast.entities.len(), 1);
    let d = diagnostics
        .iter()
        .find(|d| d.code == crate::REF_001)
        .unwrap_or_else(|| panic!("应有 ONTO-REF-001，实际 {diagnostics:?}"));
    assert_eq!(d.subject.as_deref(), Some("Missing"));
    assert_eq!(d.span.as_ref().map(|s| s.line), Some(5));
    assert!(d.hint.is_some());
    assert_eq!(diagnostics.len(), 1, "不应有级联诊断：{diagnostics:?}");
}

#[test]
fn resolver_unknown_namespace_prefix_is_ref_001() {
    let src = "namespace pv\n\ntype Station { code: string! }\n\nrelation r: pv.Device -> Station { src: 1..1, dst: 0..* }\n";
    let (_ast, diagnostics) = parse(src, "m.onto");
    let d = diagnostics
        .iter()
        .find(|d| d.code == crate::REF_001)
        .expect("应有 ONTO-REF-001");
    assert!(
        d.message.contains("Device"),
        "消息应指出来源名字：{}",
        d.message
    );
}

#[test]
fn resolver_accepts_namespace_prefix_and_import_alias() {
    let src = r#"
namespace pv
import "base.onto" as base

type Station { code: string! }
relation located_at: pv.Station -> base.Place { src: 0..*, dst: 0..1 }
entity ST1: pv.Station { code = "ST-001" }
"#;
    let (_ast, diagnostics) = parse(src, "m.onto");
    assert!(diagnostics.is_empty(), "不该有诊断：{diagnostics:?}");

    let (ast, _) = parse(src, "m.onto");
    let (symbols, _) = crate::resolve(&ast);
    assert_eq!(symbols.namespace.as_deref(), Some("pv"));
    assert_eq!(symbols.import_aliases, vec!["base".to_string()]);
    assert_eq!(symbols.lookup("pv.Station"), Resolution::Local(crate::NameKind::Type));
    assert_eq!(symbols.lookup("Station"), Resolution::Local(crate::NameKind::Type));
    assert_eq!(symbols.lookup("base.Place"), Resolution::External);
    assert_eq!(symbols.unqualify("pv.Station"), "Station");
}

#[test]
fn typecheck_value_mismatch_is_type_001() {
    let src = r#"
namespace pv

type Device {
  sn: string!
  capacity: decimal!
}

entity D1: Device {
  sn = "INV-001"
  capacity = "abc"
}
"#;
    let (_ast, diagnostics) = parse(src, "m.onto");
    let d = diagnostics
        .iter()
        .find(|d| d.code == codes::TYPE_001)
        .unwrap_or_else(|| panic!("应有 ONTO-TYPE-001，实际 {diagnostics:?}"));
    assert!(d.message.contains("decimal"), "{}", d.message);
    assert!(d.message.contains("string"), "{}", d.message);
    assert_eq!(d.subject.as_deref(), Some("D1.capacity"));
    assert_eq!(diagnostics.len(), 1, "不应有额外诊断：{diagnostics:?}");
}

#[test]
fn typecheck_bad_enum_member_and_missing_required_are_type_001() {
    let src = r#"
namespace pv

enum DeviceKind { INVERTER, METER }

type Device {
  sn: string!
  kind: DeviceKind!
}

entity D1: Device {
  sn = "INV-001"
  kind = SOLAR
}
"#;
    let (_ast, diagnostics) = parse(src, "m.onto");
    let enum_err = diagnostics
        .iter()
        .find(|d| d.code == codes::TYPE_001 && d.message.contains("SOLAR"))
        .expect("枚举成员非法应报 TYPE_001");
    assert!(
        enum_err.hint.as_deref().unwrap_or("").contains("INVERTER"),
        "hint 应列出合法成员：{enum_err:?}"
    );

    let missing = parse(
        "namespace pv\n\ntype Station { code: string! name: string! }\n\nentity ST1: Station { code = \"ST-1\" }\n",
        "m.onto",
    )
    .1;
    assert!(
        missing
            .iter()
            .any(|d| d.code == codes::TYPE_001 && d.message.contains("name")),
        "缺少必填字段应报 TYPE_001：{missing:?}"
    );
}

#[test]
fn same_input_parses_to_identical_ast_bytes() {
    let (first, _) = parse(EXAMPLE, "model.onto");
    let (second, _) = parse(EXAMPLE, "model.onto");
    let a = serde_json::to_string(&first).expect("AST 可序列化");
    let b = serde_json::to_string(&second).expect("AST 可序列化");
    assert_eq!(a, b);
    assert!(a.contains("\"file\":\"model.onto\""));
    // 声明顺序与源序一致：Station 先于 Device
    let station_at = a.find("\"name\":\"Station\"").expect("Station 声明");
    let device_at = a.find("\"name\":\"Device\"").expect("Device 声明");
    assert!(station_at < device_at, "类型声明顺序应与源序一致");
}

#[test]
fn list_types_assertions_and_annotations_parse() {
    let src = r#"
namespace pv

enum DeviceKind { INVERTER, METER }

type Station {
  code: string! @key
  name: string!
  tags: [string]?
  meters: list<DeviceKind>?
}

assert A1: Station.code = "ST-001" @status("verified")
"#;
    let (ast, diagnostics) = parse(src, "m.onto");
    assert!(diagnostics.is_empty(), "不该有诊断：{diagnostics:?}");
    let station = &ast.types[0];
    assert_eq!(
        station.members[2].ty,
        TypeExpr::List(Box::new(TypeExpr::Prim(Prim::String)))
    );
    assert_eq!(
        station.members[3].ty,
        TypeExpr::List(Box::new(TypeExpr::Named("DeviceKind".to_string())))
    );
    let assertion = &ast.assertions[0];
    assert_eq!(assertion.type_name, "Station");
    assert_eq!(assertion.property, "code");
    assert_eq!(assertion.value, Value::Str("ST-001".to_string()));
    assert_eq!(assertion.annotations[0].name, "status");
}

#[test]
fn reversed_cardinality_and_unknown_predicate_are_parse_001() {
    let bad_card = "namespace pv\n\ntype T { x: string! }\n\nrelation r: T -> T { src: 2..1, dst: 0..* }\n";
    let (_ast, diagnostics) = parse(bad_card, "m.onto");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == codes::PARSE_001 && d.message.contains("小于")),
        "{diagnostics:?}"
    );

    let bad_pred = "namespace pv\n\ntype T { x: string! }\n\nconstraint c on T { nope x }\n";
    let (_ast, diagnostics) = parse(bad_pred, "m.onto");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == codes::PARSE_001 && d.message.contains("nope")),
        "{diagnostics:?}"
    );
}

#[test]
fn syntax_failure_does_not_cascade_into_name_errors() {
    // 同时含语法错误与未声明类型：只应看到 PARSE-001，不应级联 NAME-001
    let src = "namespace pv\n\ntype Station { code: string! }\n\nentity D1: Missing { code string! \n";
    let (_ast, diagnostics) = parse(src, "m.onto");
    assert!(
        diagnostics.iter().any(|d| d.code == codes::PARSE_001),
        "应有 PARSE-001：{diagnostics:?}"
    );
    assert!(
        !diagnostics.iter().any(|d| d.code == crate::REF_001),
        "语法错误时不该有名称级联：{diagnostics:?}"
    );
}

#[test]
fn design_draft_example_also_parses() {
    // 02-设计.md §4.3 的示例：多一个关系、一个 acyclic 约束
    let src = r#"
namespace pv

enum DeviceKind { INVERTER, METER, WEATHER }

type Station {
  code: string! @key
  name: string!
  city: string?
}

type Device {
  sn: string! @key
  kind: DeviceKind!
  station: Station!
  capacity: decimal @unit("kW")
}

type Alarm {
  code: string! @key
  device: Device!
  level: int!
}

relation located_at: Device -> Station { src: 1..1, dst: 0..* }
relation raises: Device -> Alarm { src: 0..*, dst: 0..* }

constraint station_required on Device { require station }
constraint unique_sn on Device { unique sn }
constraint no_located_cycle on Device { acyclic located_at }

entity ST1: Station { code = "ST-001" name = "海翼光伏" city = "厦门" }
entity A1: Alarm { code = "AL-1" device = D1 level = 3 }
entity D1: Device { sn = "INV-001" kind = INVERTER station = ST1 capacity = 100.0 }
"#;
    let (ast, diagnostics) = parse(src, "design.onto");
    assert!(diagnostics.is_empty(), "不该有诊断：{diagnostics:?}");
    assert_eq!(ast.types.len(), 3);
    assert_eq!(ast.relations.len(), 2);
    assert_eq!(ast.constraints.len(), 3);
    assert_eq!(ast.entities.len(), 3);
    // 跨实体前向引用（A1 引用后面才声明的 D1）也应解析成功
    let a1 = ast.entities.iter().find(|e| e.name == "A1").expect("A1");
    assert!(matches!(&a1.assignments[1].value, Value::Ref(r) if r == "D1"));
}

// ---------------------------------------------------------------- lowering
//
// AST → Schema/Graph 的降级（看板 #33/#37、05 Q-12）。六类对象各一例
// （类型/关系/属性/约束/实体/关系实例）+ 有损项逐项必报 + 确定性。

/// 覆盖全部已知有损项 (a)-(l) 的样本：两个命名空间、两种 import、enum、
/// 未映射注解、decimal、acyclic、无键实体、无 relation 可匹配的引用、断言。
const LOWERING_SRC: &str = r#"
namespace pv
namespace ops

import "base.onto" as base
import "other.onto"

enum DeviceKind { INVERTER, METER }

type Station {
  code: string! @key
  name: string!
}

type Device {
  sn: string! @key
  kind: DeviceKind!
  station: Station!
  capacity: decimal @unit("kW") @deprecated("改用 rated_capacity")
}

type Alarm {
  code: string! @key
  device: Device!
}

// 没有 @key 的类型：用来测实体标识退化为声明名（Q-12(j)）
type Marker {
  note: string?
}

relation located_at: Device -> Station { src: 1..1, dst: 0..* }

constraint station_required on Device { require station }
constraint unique_sn on Device { unique sn }
constraint no_located_cycle on Device { acyclic located_at }

entity ST1: Station { code = "ST-001" name = "海翼光伏" }
entity D1: Device { sn = "INV-001" kind = INVERTER station = ST1 capacity = 100.0 }
entity AL1: Alarm { code = "AL-1" device = D1 }
entity Ghost: Marker { note = "没有键也没有 id" }

assert ST1_code: Station.code = "ST-001"
"#;

/// 解一次文本到 (Ast, Symbols)，并要求语法/名称/类型阶段无诊断。
fn lowered_pipeline(src: &str) -> (crate::parser::Ast, crate::resolver::Symbols) {
    let (ast, diagnostics) = parse(src, "model.onto");
    assert!(diagnostics.is_empty(), "样本不该有前端诊断：{diagnostics:?}");
    let (symbols, resolve_diagnostics) = crate::resolve(&ast);
    assert!(
        resolve_diagnostics.is_empty(),
        "样本不该有解析诊断：{resolve_diagnostics:?}"
    );
    (ast, symbols)
}

// 用例 1（类型 + 关系 + 约束）：结构层落点、限定名、基数、谓词编码。
#[test]
fn lowering_to_schema_maps_types_relations_and_constraints() {
    let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
    let (schema, diagnostics) = to_schema(&ast, &symbols);

    assert_eq!(schema.default_namespace(), "pv");
    let station = schema.resolve_type("Station").expect("Station 应可解析");
    assert_eq!(station.id, "pv:Station");
    assert_eq!(station.name, "Station");
    assert_eq!(station.kind, TypeKind::Entity);
    assert_eq!(
        schema.resolve_type("pv:Device").map(|t| t.id.as_str()),
        Some("pv:Device")
    );
    assert_eq!(schema.resolve_type("Device").map(|t| t.id.as_str()), Some("pv:Device"));

    // 命名空间：DSL 只有前缀，iri_base 用确定性合成值
    assert_eq!(schema.namespace("pv").map(|n| n.iri_base.as_str()), Some("urn:onto:pv:"));
    assert_eq!(schema.namespace("ops").map(|n| n.prefix.as_str()), Some("ops"));

    let relation = schema.resolve_relation("located_at").expect("located_at");
    assert_eq!(relation.id, "pv:located_at");
    assert_eq!(relation.from_type, "pv:Device");
    assert_eq!(relation.to_type, "pv:Station");
    assert_eq!(relation.src_card, Cardinality::new(1, Some(1)));
    assert_eq!(relation.dst_card, Cardinality::new(0, None));
    assert!(relation.acyclic, "acyclic 谓词必须落到 RelationDef.acyclic");
    assert_eq!(relation.inverse, None);

    let constraints: Vec<(&str, ConstraintKind, &str, Vec<String>)> = schema
        .constraints()
        .iter()
        .map(|c| (c.id.as_str(), c.kind, c.target.as_str(), c.params.clone()))
        .collect();
    assert_eq!(
        constraints,
        vec![
            (
                "pv:station_required",
                ConstraintKind::Require,
                "pv:Device",
                vec!["field=station".to_string()]
            ),
            (
                "pv:unique_sn",
                ConstraintKind::Unique,
                "pv:Device",
                vec!["field=sn".to_string()]
            ),
            (
                "pv:no_located_cycle",
                ConstraintKind::Acyclic,
                "pv:Device",
                vec!["relation=located_at".to_string()]
            ),
        ]
    );
    // 声明级 span 与属性表缺失都显式登记为有损，不静默
    assert!(diagnostics.iter().any(|d| loss_tag(d) == Some("a")), "{diagnostics:?}");
    assert!(diagnostics.iter().any(|d| loss_tag(d) == Some("l")), "{diagnostics:?}");
}

// 用例 2（属性）：required/unique/enum_values/unit/datatype 逐项落点。
#[test]
fn lowering_to_properties_maps_required_unique_enum_unit() {
    let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
    let (properties, diagnostics) = to_properties(&ast, &symbols);

    let find = |id: &str| {
        properties
            .iter()
            .find(|p| p.id == id)
            .unwrap_or_else(|| panic!("缺属性 {id}"))
    };

    let sn = find("pv:Device.sn");
    assert!(sn.required, "无后缀按 v1 默认必填（03 §6.2）");
    assert!(sn.unique, "@key → unique");
    assert_eq!(sn.owner_type, "pv:Device");
    assert_eq!(sn.datatype, DataType::String);

    let kind = find("pv:Device.kind");
    assert_eq!(kind.datatype, DataType::Enum("pv:DeviceKind".to_string()));
    assert_eq!(kind.enum_values, vec!["INVERTER", "METER"]);

    let station = find("pv:Device.station");
    assert_eq!(station.datatype, DataType::Ref("pv:Station".to_string()));

    let capacity = find("pv:Device.capacity");
    assert_eq!(capacity.datatype, DataType::Decimal);
    // 03 §6.2：无后缀按 v1 默认**必填**，只有显式 `?` 才是可选
    assert!(capacity.required);
    assert_eq!(capacity.unit.as_deref(), Some("kW"));

    let note = find("pv:Marker.note");
    assert_eq!(note.datatype, DataType::String);
    assert!(!note.required, "显式 `?` 必须是可选");

    // @key 的语义近似、@deprecated 无落点，都必须报出来
    let tags = loss_tags(&diagnostics);
    assert!(tags.contains(&"d"), "{diagnostics:?}");
    assert!(diagnostics
        .iter()
        .any(|d| loss_tag(d) == Some("d") && d.subject.as_deref() == Some("pv:Device.sn")));
    assert!(diagnostics
        .iter()
        .any(|d| loss_tag(d) == Some("d") && d.hint.as_deref().unwrap_or("").contains("deprecated")));
}

// 用例 3（实体）：@key 出稳定标识、引用值解析成稳定 id、decimal 保留原始文本。
#[test]
fn lowering_to_graph_maps_entities_keys_and_property_values() {
    let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, diagnostics) = to_graph(&ast, &symbols, &schema);

    let station = graph.entity("pv:Station/ST-001").expect("Station 稳定标识");
    assert_eq!(station.key.as_deref(), Some("ST-001"));
    assert_eq!(station.type_name, "pv:Station");
    assert_eq!(station.properties["name"], serde_json::json!("海翼光伏"));
    let span = station.span.as_ref().expect("实体要带源位置");
    assert_eq!(span.file, "model.onto");
    assert!(span.line > 0 && span.col > 0);

    let device = graph.entity("pv:Device/INV-001").expect("Device 稳定标识");
    assert_eq!(device.key.as_deref(), Some("INV-001"));
    // 引用值解析成稳定 id（不是短名）
    assert_eq!(
        device.properties["station"],
        serde_json::json!("pv:Station/ST-001")
    );
    assert_eq!(device.properties["kind"], serde_json::json!("INVERTER"));
    // decimal 保留原始文本（Q-12(h)），并报有损
    assert_eq!(device.properties["capacity"], serde_json::json!("100.0"));
    assert!(
        diagnostics.iter().any(|d| loss_tag(d) == Some("h")
            && d.subject.as_deref() == Some("pv:Device/INV-001.capacity")),
        "{diagnostics:?}"
    );
    // 无键实体退回声明名并可定位（Q-12(j)）
    assert!(graph.entity("pv:Marker/Ghost").is_some());
    assert!(diagnostics.iter().any(|d| loss_tag(d) == Some("j")));
}

// 用例 4（关系实例）：从引用型属性推断出一条，且全图引用完整性收口为 0 诊断。
#[test]
fn lowering_to_graph_infers_relation_instances_and_closes_refs() {
    let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, _) = to_graph(&ast, &symbols, &schema);

    let ids: Vec<&str> = graph.relation_ids().collect();
    assert_eq!(
        ids,
        vec!["pv:located_at@pv:Device/INV-001->pv:Station/ST-001"]
    );
    let relation = graph.relation(ids[0]).expect("关系实例");
    assert_eq!(relation.type_name, "located_at");
    assert_eq!(relation.from, "pv:Device/INV-001");
    assert_eq!(relation.to, "pv:Station/ST-001");
    assert!(relation.span.is_some(), "关系实例要带源位置");

    assert_eq!(graph.outgoing("pv:Device/INV-001").count(), 1);
    assert_eq!(graph.incoming("pv:Station/ST-001").count(), 1);
    // 闭环：降级产物自己必须通过引用完整性检查（不许造出悬空边）
    let refs = graph.validate_refs();
    assert!(refs.is_empty(), "{refs:?}");
}

// 用例 5（有损项逐项必报）：Q-12 的 (a)-(l) 每一条都要能在样本里被抽出来。
#[test]
fn lowering_reports_every_known_loss_class() {
    let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
    let (schema, schema_diagnostics) = to_schema(&ast, &symbols);
    let (properties, property_diagnostics) = to_properties(&ast, &symbols);
    let (_graph, graph_diagnostics) = to_graph(&ast, &symbols, &schema);
    assert_eq!(properties.len(), 9, "样本里 4 类型共 9 个字段");

    let mut tags: Vec<&str> = loss_tags(&schema_diagnostics);
    tags.extend(loss_tags(&property_diagnostics));
    tags.extend(loss_tags(&graph_diagnostics));
    tags.sort_unstable();
    tags.dedup();
    assert_eq!(
        tags,
        vec!["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"],
        "每一项已知有损都必须显式报出，不许静默"
    );

    // (k) 的那条必须是"没有 relation 可匹配"的 Alarm→Device 边
    assert!(graph_diagnostics.iter().any(|d| loss_tag(d) == Some("k")
        && d.hint.as_deref().unwrap_or("").contains("没有")));
    // (c) 断言整体丢弃，指回源位置
    assert!(graph_diagnostics
        .iter()
        .any(|d| loss_tag(d) == Some("c") && d.span.is_some()));
}

// 用例 6（歧义不猜）：两个 relation 都匹配时产生 0 条实例并报歧义。
#[test]
fn lowering_ambiguous_relation_creates_none_and_reports() {
    let src = r#"
namespace pv
type Station { code: string! @key }
type Device { sn: string! @key station: Station! }
relation located_at: Device -> Station { src: 1..1, dst: 0..* }
relation owned_by: Device -> Station { src: 0..*, dst: 0..* }
entity ST1: Station { code = "ST-001" }
entity D1: Device { sn = "INV-001" station = ST1 }
"#;
    let (ast, symbols) = lowered_pipeline(src);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, diagnostics) = to_graph(&ast, &symbols, &schema);

    assert_eq!(graph.relation_count(), 0, "歧义时不许任选一条");
    assert!(diagnostics.iter().any(|d| loss_tag(d) == Some("k")
        && d.hint.as_deref().unwrap_or("").contains("歧义")));
}

// 用例 7（不造码、不静默）：裸 `ref` 走既有 ONTO-TYPE-001。
#[test]
fn lowering_bare_ref_is_type_error() {
    let (ast, symbols) = lowered_pipeline("namespace pv\ntype T { plain: ref }");
    let (properties, diagnostics) = to_properties(&ast, &symbols);
    assert_eq!(properties[0].datatype, DataType::Ref(String::new()));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].code, codes::TYPE_001);
    assert!(diagnostics[0].span.is_some());
    assert!(diagnostics[0].subject.is_some());
}

// 用例 8（确定性 / R4）：同输入两次降级，Schema、属性列表、Graph、诊断序列字节相同。
#[test]
fn lowering_is_deterministic_two_runs_identical() {
    let run = || {
        let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
        let (schema, schema_diagnostics) = to_schema(&ast, &symbols);
        let (properties, property_diagnostics) = to_properties(&ast, &symbols);
        let (graph, graph_diagnostics) = to_graph(&ast, &symbols, &schema);
        let mut bytes = format!("{schema:?}\n{properties:?}\n{graph:?}\n");
        for diagnostic in schema_diagnostics
            .iter()
            .chain(property_diagnostics.iter())
            .chain(graph_diagnostics.iter())
        {
            bytes.push_str(&format!("{diagnostic:?}\n"));
        }
        (bytes, schema, graph)
    };

    let (first_bytes, schema_a, graph_a) = run();
    let (second_bytes, schema_b, graph_b) = run();
    assert_eq!(first_bytes, second_bytes, "两次降级的字节必须相同");
    assert_eq!(schema_a, schema_b);
    assert_eq!(graph_a, graph_b);
    // 输出里不许出现绝对路径（03 §1.2）
    assert!(!first_bytes.contains("/Users/"), "诊断/结构里不许带绝对路径");
}
