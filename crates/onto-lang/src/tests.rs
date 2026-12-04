//! 语言前端的用例：词法、语法、名称解析、类型检查、确定性。

use crate::parser::{Prim, Predicate, TypeExpr, Value};
use crate::resolver::Resolution;
use crate::{lex, parse};
use onto_core::api::codes;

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
fn resolver_unknown_type_is_name_001_with_subject_and_span() {
    let src = "namespace pv\n\ntype Station { code: string! }\n\nentity D1: Missing { code = \"x\" }\n";
    let (ast, diagnostics) = parse(src, "m.onto");
    assert_eq!(ast.entities.len(), 1);
    let d = diagnostics
        .iter()
        .find(|d| d.code == crate::NAME_001)
        .unwrap_or_else(|| panic!("应有 ONTO-NAME-001，实际 {diagnostics:?}"));
    assert_eq!(d.subject.as_deref(), Some("Missing"));
    assert_eq!(d.span.as_ref().map(|s| s.line), Some(5));
    assert!(d.hint.is_some());
    assert_eq!(diagnostics.len(), 1, "不应有级联诊断：{diagnostics:?}");
}

#[test]
fn resolver_unknown_namespace_prefix_is_name_001() {
    let src = "namespace pv\n\ntype Station { code: string! }\n\nrelation r: pv.Device -> Station { src: 1..1, dst: 0..* }\n";
    let (_ast, diagnostics) = parse(src, "m.onto");
    let d = diagnostics
        .iter()
        .find(|d| d.code == crate::NAME_001)
        .expect("应有 ONTO-NAME-001");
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
        !diagnostics.iter().any(|d| d.code == crate::NAME_001),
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
