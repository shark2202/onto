//! 语言前端的用例：词法、语法、名称解析、类型检查、确定性。

use crate::lower::{
    loss_tag, loss_tags, params_of, to_graph, to_properties, to_schema, LOSS_CODE, LOSS_SEVERITY,
};
use crate::parser::{Card, Prim, Predicate, TypeExpr, Value};
use crate::resolver::Resolution;
use crate::{lex, parse};
use onto_core::api::{codes, ModelView, SourceSpan};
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
    // #65(5)：未闭合 `{` 的诊断要指回**开括号**所在行，不是 EOF。
    // 开括号在 3:14（`type Station {`），文件在 4 行后有内容但再无 `}`。
    let src = "namespace pv\n\ntype Station {\n  code: string!\n";
    let (_ast, diagnostics) = parse(src, "m.onto");
    let d = diagnostics
        .iter()
        .find(|d| d.code == codes::PARSE_001)
        .expect("应有 PARSE_001");
    let span = d.span.as_ref().expect("必须带 span");
    assert_eq!(span.file, "m.onto");
    assert_eq!(span.line, 3, "应指回开括号行（#65(5)），不是 EOF：{span:?}");
    assert_eq!(span.col, 14, "开括号列：{span:?}");
    let line = src.lines().nth(2).expect("第 3 行");
    assert!(line.contains('{'), "第 3 行必须真的含开括号：`{line}`");
    assert!(
        d.message.contains("没有闭合") && d.message.contains("3:14"),
        "消息要同时给开括号位置：{}",
        d.message
    );
    assert!(d
        .hint
        .as_deref()
        .unwrap_or("")
        .contains("闭合"));
}

#[test]
fn every_unclosed_body_reports_at_its_own_opening_brace() {
    // 四种带体的声明 + 谓词内联枚举：每一处的定位都落在自己的开括号行。
    let cases = [
        ("namespace pv\nenum K { A, B\n", 2),
        ("namespace pv\ntype T { x: string!\n", 2),
        ("namespace pv\ntype T { x: string! }\nrelation r: T -> T { src: 1..1, dst: 0..*\n", 3),
        ("namespace pv\ntype T { x: string! }\nconstraint c on T { require x\n", 3),
        ("namespace pv\ntype T { x: string! }\nentity E: T { x = \"a\"\n", 3),
    ];
    for (src, expected_line) in cases {
        let (_ast, diagnostics) = parse(src, "m.onto");
        let d = diagnostics
            .iter()
            .find(|d| d.code == codes::PARSE_001)
            .unwrap_or_else(|| panic!("应有 PARSE_001：{src:?} {diagnostics:?}"));
        let span = d.span.as_ref().expect("必须带 span");
        assert_eq!(span.line, expected_line, "{src:?} → {span:?}");
        let line = src.lines().nth((expected_line - 1) as usize).expect("行");
        assert!(line.contains('{'), "定位行必须是开括号行：`{line}`");
    }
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

/// 断言「span 真的指到了源文」：取该行文本并要求包含期望片段、列号落在行内。
///
/// 只判 `is_some()` 的断言证不了「指对了地方」——那是 span 存在的证据，不是定位正确的证据。
fn assert_span_points_at(src: &str, span: &SourceSpan, expect: &str) {
    assert_eq!(span.file, "model.onto", "span 文件：{span:?}");
    assert!(span.line >= 1, "行号 1 基：{span:?}");
    let line = src
        .lines()
        .nth((span.line - 1) as usize)
        .unwrap_or_else(|| panic!("span 行 {} 超出源码行数: {span:?}", span.line));
    assert!(
        line.contains(expect),
        "span {span:?} 指向 `{line}`，不含期望的 `{expect}`"
    );
    let width = line.chars().count() as u32;
    assert!(
        span.col >= 1 && span.col <= width + 1,
        "列号 {span:?} 越出行宽 {width}（`{line}`）"
    );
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
                // 裁决10：params 是**裸字段名**（消费侧把 params[0] 直接当属性名用），
                // 不得再带 `field=` 前缀，否则 require 恒假报 / unique 恒静默失效。
                vec!["station".to_string()]
            ),
            (
                "pv:unique_sn",
                ConstraintKind::Unique,
                "pv:Device",
                vec!["sn".to_string()]
            ),
            (
                "pv:no_located_cycle",
                ConstraintKind::Acyclic,
                "pv:Device",
                vec!["located_at".to_string()]
            ),
        ]
    );
    // 声明级 span：类型与属性现在随 Schema 传递；关系/约束仍无 span 字段，显式登记为有损
    // (a)（W2d），属性定义已进注册表，(l) 不再报。
    assert!(diagnostics.iter().any(|d| loss_tag(d) == Some("a")), "{diagnostics:?}");
    assert!(!diagnostics.iter().any(|d| loss_tag(d) == Some("l")), "{diagnostics:?}");

    // ---- DONE(1)：Schema.properties 注册表里真的有属性定义（不是只有诊断里提到）
    assert_eq!(schema.property_count(), 9, "4 类型共 9 个字段");
    let sn = schema.property("pv:Device.sn").expect("pv:Device.sn 要能从 Schema 查到");
    assert_eq!(sn.owner_type, "pv:Device");
    assert_eq!(sn.name, "sn");
    assert!(sn.required);
    assert!(sn.unique);
    assert_eq!(schema.properties_of("pv:Device").count(), 4, "Device 四个字段");
    assert_eq!(
        schema
            .properties()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        vec![
            "pv:Alarm.code",
            "pv:Alarm.device",
            "pv:Device.capacity",
            "pv:Device.kind",
            "pv:Device.sn",
            "pv:Device.station",
            "pv:Marker.note",
            "pv:Station.code",
            "pv:Station.name",
        ],
        "注册表按限定名字典序（R4）"
    );

    // ---- DONE(1)：span 真的指到了源行列（逐行回查源码文本，不只判 is_some）
    let type_span = station.span.as_ref().expect("类型声明必须带 span");
    assert_span_points_at(LOWERING_SRC, type_span, "type Station {");
    let property_span = sn.span.as_ref().expect("属性声明必须带 span");
    assert_span_points_at(LOWERING_SRC, property_span, "sn: string!");
    // `sn` 在样本第 16 行第 3 列（1 基；第 1 行是 raw string 开头的空行）。
    assert_eq!((property_span.line, property_span.col), (16, 3), "{property_span:?}");
    let capacity_span = schema
        .property("pv:Device.capacity")
        .and_then(|p| p.span.as_ref())
        .expect("属性 span");
    assert_span_points_at(LOWERING_SRC, capacity_span, "capacity: decimal");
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

// 用例 5（有损项逐项必报）：仍在的有损项一条不静默、(c)/(l) 已消化不再报。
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
        vec!["a", "b", "d", "e", "f", "g", "h", "i", "j", "k"],
        "每一项仍然存在的有损都必须显式报出，不许静默"
    );
    // (c) 断言不落 Graph 与 (l) 属性无索引已由 W2c 的真实字段消化，不得再当有损报。
    for retired in crate::lower::Loss::RETIRED_TAGS {
        assert!(
            !tags.contains(&retired),
            "(c)/(l) 已是真实字段，不许再报有损：{retired} {tags:?}"
        );
    }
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

// 用例 8（确定性 / R4）：同输入两次降级，Schema、属性列表、Graph、规范字节、诊断序列相同。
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
        // 规范字节（02 §6.1）也必须两次相同：属性注册表与断言都是 BTree 序/排序键。
        let canonical = graph.to_canonical_bytes().expect("规范字节");
        (bytes, canonical, schema, graph)
    };

    let (first_bytes, first_canonical, schema_a, graph_a) = run();
    let (second_bytes, second_canonical, schema_b, graph_b) = run();
    assert_eq!(first_bytes, second_bytes, "两次降级的字节必须相同");
    assert_eq!(first_canonical, second_canonical, "两次规范字节必须相同（R4）");
    assert_eq!(schema_a, schema_b);
    assert_eq!(graph_a, graph_b);
    // 输出里不许出现绝对路径（03 §1.2）
    assert!(!first_bytes.contains("/Users/"), "诊断/结构里不许带绝对路径");
    assert!(!String::from_utf8_lossy(&first_canonical).contains("/Users/"));
}

// 用例 9（DONE(1)+DONE(2)）：断言真的落进 Graph.assertions，且 @status/@evidence/span 全带上。
#[test]
fn lowering_assertions_land_in_graph_with_status_evidence_and_span() {
    let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, diagnostics) = to_graph(&ast, &symbols, &schema);

    assert_eq!(graph.assertion_count(), 1, "样本里一条 assert");
    let assertion = &graph.assertions()[0];
    assert_eq!(assertion.subject, "pv:Station/ST-001", "主体 = 实体稳定标识");
    assert_eq!(assertion.predicate, "code");
    assert_eq!(assertion.value, serde_json::json!("ST-001"));
    let span = assertion.span.as_ref().expect("断言要带源位置");
    assert_span_points_at(LOWERING_SRC, span, "assert ST1_code: Station.code");
    // 断言落图不是有损项：不许再报 (c)
    assert!(
        !diagnostics.iter().any(|d| loss_tag(d) == Some("c")),
        "断言已落图，不得再报 (c)：{diagnostics:?}"
    );
    // 规范字节里真有断言（不只是内存里的 Vec）
    let canonical = String::from_utf8(graph.to_canonical_bytes().expect("规范字节")).unwrap();
    assert!(
        canonical.contains("\"assertions\"") && canonical.contains("pv:Station/ST-001"),
        "规范字节要含断言：{canonical}"
    );
}

// 用例 10（AC-05 数据侧）：@status("verified") 落到 Assertion.status，@evidence 落到 evidence_refs。
#[test]
fn lowering_assertion_status_and_evidence_are_carried() {
    let src = r#"
namespace pv

type Station {
  code: string! @key
}

entity ST1: Station { code = "ST-001" }

assert A1: Station.code = "ST-001" @status("verified") @evidence(E1, E2)
"#;
    let (ast, symbols) = lowered_pipeline(src);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, diagnostics) = to_graph(&ast, &symbols, &schema);

    let assertion = &graph.assertions()[0];
    assert_eq!(assertion.status.as_deref(), Some("verified"));
    assert_eq!(assertion.evidence_refs, vec!["E1".to_string(), "E2".to_string()]);
    assert!(diagnostics.is_empty(), "已映射的注解不该报有损：{diagnostics:?}");
}

// 用例 11（裁决 6(2) / #59）：@status 落到 Entity.status，**不**当业务属性写进 properties。
#[test]
fn lowering_status_annotation_lands_in_entity_status_not_properties() {
    let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, _) = to_graph(&ast, &symbols, &schema);

    let source = r#"
namespace pv

type Station {
  code: string! @key
}

entity ST1: Station { code = "ST-001" } @status("verified") @evidence(E1)
"#;
    let (ast2, symbols2) = lowered_pipeline(source);
    let (schema2, _) = to_schema(&ast2, &symbols2);
    let (graph2, _) = to_graph(&ast2, &symbols2, &schema2);
    let station = graph2.entity("pv:Station/ST-001").expect("稳定标识");
    assert_eq!(station.status.as_deref(), Some("verified"));
    assert_eq!(station.evidence_refs, vec!["E1".to_string()]);
    assert!(
        !station.properties.contains_key("status"),
        "@status 不得变成业务属性：{:?}",
        station.properties
    );
    // 降级出的实体真能过证据检查（AC-05 的「绿」侧）
    let evidence = onto_core::evidence::check_evidence(&graph2);
    assert!(
        !evidence
            .iter()
            .any(|d| d.code == codes::EVID_001),
        "已挂证据的实体不该报 EVID-001：{evidence:?}"
    );
    // 回到样本本身：ST1 没有 @status，故 status 为 None（不是空串，也不是 properties）
    assert_eq!(graph.entity("pv:Station/ST-001").unwrap().status, None);
}

// 用例 12（R3）：未知验证状态→ONTO-TYPE-001（不静默当 unverified，不自造码）。
#[test]
fn lowering_unknown_assertion_status_is_type_001() {
    let src = r#"
namespace pv

type Station {
  code: string! @key
}

entity ST1: Station { code = "ST-001" }

assert A1: Station.code = "ST-001" @status("approved")
"#;
    let (ast, symbols) = lowered_pipeline(src);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, diagnostics) = to_graph(&ast, &symbols, &schema);

    let diagnostic = diagnostics
        .iter()
        .find(|d| d.code == codes::TYPE_001)
        .unwrap_or_else(|| panic!("未知状态要有 ONTO-TYPE-001：{diagnostics:?}"));
    assert!(diagnostic.message.contains("approved"), "{}", diagnostic.message);
    assert_eq!(diagnostic.subject.as_deref(), Some("A1.code"));
    assert!(diagnostic.span.is_some());
    // 状态原样保留，不被静默改写；断言仍然落图（可被下游看到）
    assert_eq!(graph.assertions()[0].status.as_deref(), Some("approved"));
}

// 用例 13（R3）：主体定位不到 → ONTO-REF-001，且不猜、不落图。
#[test]
fn lowering_assertion_without_instance_is_ref_001() {
    let src = r#"
namespace pv

type Station {
  code: string! @key
}

assert A1: Station.code = "ST-001"
"#;
    let (ast, symbols) = lowered_pipeline(src);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, diagnostics) = to_graph(&ast, &symbols, &schema);
    assert_eq!(graph.assertion_count(), 0, "主体定位不到就不落图");
    let diagnostic = diagnostics
        .iter()
        .find(|d| d.code == codes::REF_001)
        .unwrap_or_else(|| panic!("应有 ONTO-REF-001：{diagnostics:?}"));
    assert!(
        diagnostic.message.contains("没有任何实体实例"),
        "{}",
        diagnostic.message
    );
    assert!(diagnostic.hint.is_some());
}

// 用例 14（R3）：同一类型多个实例且属性值筛不出唯一主体 → ONTO-REF-001（不猜）。
#[test]
fn lowering_ambiguous_assertion_subject_is_ref_001() {
    let src = r#"
namespace pv

type Station {
  code: string! @key
  city: string!
}

entity ST1: Station { code = "ST-001" city = "厦门" }
entity ST2: Station { code = "ST-002" city = "厦门" }

assert A1: Station.city = "厦门"
"#;
    let (ast, symbols) = lowered_pipeline(src);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, diagnostics) = to_graph(&ast, &symbols, &schema);
    assert_eq!(graph.assertion_count(), 0, "歧义时不许任选一个主体");
    assert!(diagnostics.iter().any(|d| d.code == codes::REF_001
        && d.message.contains("主体不唯一")), "{diagnostics:?}");

    // 反例：属性值唯一时能定到那一个（只改 ST1 的 city）。
    let unique = src.replacen("city = \"厦门\" }", "city = \"福州\" }", 1);
    let (ast2, symbols2) = lowered_pipeline(&unique);
    let (schema2, _) = to_schema(&ast2, &symbols2);
    let (graph2, _) = to_graph(&ast2, &symbols2, &schema2);
    assert_eq!(graph2.assertion_count(), 1);
    assert_eq!(graph2.assertions()[0].subject, "pv:Station/ST-002");
}

// 用例 15（R3）：完全相同的两条断言被 Graph 折叠，必须报 ONTO-KEY-001 而不是静默。
#[test]
fn lowering_duplicate_assertion_is_key_001() {
    let src = r#"
namespace pv

type Station {
  code: string! @key
}

entity ST1: Station { code = "ST-001" }

assert A1: Station.code = "ST-001"
assert A2: Station.code = "ST-001"
"#;
    let (ast, symbols) = lowered_pipeline(src);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, diagnostics) = to_graph(&ast, &symbols, &schema);
    assert_eq!(graph.assertion_count(), 1, "相同 sort_key 只留一条");
    assert!(
        diagnostics.iter().any(|d| d.code == codes::KEY_001
            && d.message.contains("完全相同")),
        "{diagnostics:?}"
    );
}

// ---------------------------------------------------------------------------
// W2e（裁决8 / 裁决10）：降级有损级别按码表（009 info）+ require/unique 的 params 是裸字段名
// ---------------------------------------------------------------------------

// 用例 16（裁决8 / 02 §14.1 / 03 §4）：降级有损的级别必须**按码表**，一码一级别。
//
// 判据不是「本模块觉得该多少」，而是 onto_core 的静态码表：本常量必须等于
// `registry::lookup(LOSS_CODE).default_severity`。码表改了而 lowering 没跟上会红；
// lowering 想绕过码表自定级别也会红。
//
// 码从 008 换到 009（v0.1.3）：008 是「导出不兼容」的 warning，而 Q-12 的降级损失
// 应为 info。同码无法承两个级别，故按 Q-14 的升级触发条件（CI 严格门禁）单开 info 码。
#[test]
fn loss_severity_matches_the_code_registry() {
    let entry = onto_core::diagnostics::lookup(LOSS_CODE)
        .unwrap_or_else(|| panic!("{LOSS_CODE} 必须在码表里（03 §4 / 02 §14.1）"));
    assert_eq!(
        LOSS_SEVERITY, entry.default_severity,
        "{LOSS_CODE} 的级别必须与码表一致（一码一级别）"
    );
    assert_eq!(
        LOSS_SEVERITY,
        onto_core::api::Severity::Info,
        "03 §4 码表把 ONTO-LINT-009 定为 info（008 仍是导出不兼容的 warning）"
    );

    // 全部有损诊断必须是同一个级别：不许某一项偷偷自定 info（裁决8 的实际症状）。
    let (ast, symbols) = lowered_pipeline(LOWERING_SRC);
    let (schema, schema_diagnostics) = to_schema(&ast, &symbols);
    let (properties, property_diagnostics) = to_properties(&ast, &symbols);
    let (_graph, graph_diagnostics) = to_graph(&ast, &symbols, &schema);
    let mut loss_count = 0;
    for diagnostic in schema_diagnostics
        .iter()
        .chain(property_diagnostics.iter())
        .chain(graph_diagnostics.iter())
        .filter(|d| d.code == LOSS_CODE)
    {
        loss_count += 1;
        assert_eq!(
            diagnostic.severity, LOSS_SEVERITY,
            "有损诊断级别必须一致：{}",
            diagnostic.message
        );
    }
    assert!(loss_count > 0, "样本必须命中若干条已知有损，否则这条判据是空转");
    assert_eq!(properties.len(), 9, "样本里 9 个字段（旁证：真的走到了属性层）");
}

// 用例 17（裁决10 / README D-3）：九个谓词的 `params` 首项都是**裸名**，与消费侧同构。
//
// 只判结构不够——用例 18 用真实消费侧函数判「能不能被消费」；这里补全覆盖九个谓词
// （regex/disjoint/cardinality/no_overlap 不易在 v1 端到端跑出诊断，但编码必须一致）。
#[test]
fn params_of_uses_bare_names_for_every_predicate() {
    let cb = |min: u32, max: Option<u32>| Card { min, max };
    let cases: Vec<(Predicate, Vec<&str>)> = vec![
        (Predicate::Require("station".into()), vec!["station"]),
        (Predicate::Unique("sn".into()), vec!["sn"]),
        (
            Predicate::Range {
                field: "level".into(),
                min: Value::Int("1".into()),
                max: Value::Int("4".into()),
            },
            vec!["level", "1", "4"],
        ),
        (
            Predicate::Enum {
                field: "kind".into(),
                values: vec!["A".into(), "B".into()],
            },
            vec!["kind", "A", "B"],
        ),
        (
            Predicate::Regex {
                field: "code".into(),
                pattern: "^[A-Z]+$".into(),
            },
            vec!["code", "^[A-Z]+$"],
        ),
        (Predicate::Acyclic("located_at".into()), vec!["located_at"]),
        (
            Predicate::Disjoint("Station".into(), "Device".into()),
            vec!["Device"],
        ),
        (
            Predicate::Cardinality {
                relation: "r".into(),
                src: cb(1, Some(1)),
                dst: cb(0, None),
            },
            vec!["r", "1..1", "0..*"],
        ),
        (
            Predicate::NoOverlap("valid_interval".into()),
            vec!["valid_interval"],
        ),
    ];

    for (predicate, expect) in cases {
        let expect: Vec<String> = expect.into_iter().map(str::to_string).collect();
        assert_eq!(params_of(&predicate), expect, "谓词 {predicate:?}");
        // 参数里不许出现 `key=value` 形态：消费侧把 params[0] 直接当属性名/关系名用，
        // 带了前缀就永远取不到（这正是裁决10 的假报/静默失效根因）。
        for param in params_of(&predicate) {
            assert!(
                !param.contains('='),
                "params 不许带 key= 前缀：{predicate:?} -> {param}"
            );
        }
    }
}

// 用例 18（裁决10 的**端到端**判据）：params 真的被约束求值侧消费。
//
// 两个方向都判，才叫「契约对齐」：
//   合法模型 ⇒ 0 条约束诊断（原来 require 对每个目标实体恒假报 TYPE-001）；
//   真违规 ⇒ require 缺属性报在**缺那个属性的实体**上、unique 重复值真的报、range 越界报。
#[test]
fn constraint_params_are_consumed_by_constraints() {
    let valid = r#"
namespace pv

type Device {
  sn: string! @key
  station: string?
  level: int!
  tag: string!
}

constraint station_required on Device { require station }
constraint unique_tag on Device { unique tag }
constraint level_range on Device { range level 1 4 }

entity D1: Device { sn = "INV-001" station = "X" level = 2 tag = "T1" }
entity D2: Device { sn = "INV-002" station = "Y" level = 3 tag = "T2" }
"#;
    let (ast, symbols) = lowered_pipeline(valid);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, _) = to_graph(&ast, &symbols, &schema);
    let false_reports = onto_core::constraints::check_constraint_predicates(&graph, &schema);
    assert!(
        false_reports.is_empty(),
        "合法模型不许被 require/unique/range 假报（裁决10）：{false_reports:?}"
    );

    // 真违规侧：同一份 schema，三个实例各犯一错。
    let violating = r#"
namespace pv

type Device {
  sn: string! @key
  station: string?
  level: int!
  tag: string!
}

constraint station_required on Device { require station }
constraint unique_tag on Device { unique tag }
constraint level_range on Device { range level 1 4 }

entity D1: Device { sn = "INV-001" level = 2 tag = "SAME" }
entity D2: Device { sn = "INV-002" station = "X" level = 9 tag = "SAME" }
entity D3: Device { sn = "INV-003" station = "Y" level = 2 tag = "SAME" }
"#;
    let (ast, symbols) = lowered_pipeline(violating);
    let (schema, _) = to_schema(&ast, &symbols);
    let (graph, _) = to_graph(&ast, &symbols, &schema);
    let diagnostics = onto_core::constraints::check_constraint_predicates(&graph, &schema);

    // require：只报在真的缺 station 的那个实体上（不许连 D2/D3 一起假报）。
    let missing: Vec<&onto_core::api::Diagnostic> = diagnostics
        .iter()
        .filter(|d| d.code == codes::TYPE_001 && d.message.contains("station"))
        .collect();
    assert_eq!(missing.len(), 1, "require 只该报一条：{diagnostics:?}");
    assert_eq!(
        missing[0].subject.as_deref(),
        Some("pv:Device/INV-001"),
        "require 要指向真的缺属性的实体"
    );

    // unique：原来是恒静默失效（by_value 恒空）⇒ 现在必须真的报出来。
    assert!(
        diagnostics.iter().any(|d| d.code == codes::KEY_001),
        "unique 不许再静默失效：{diagnostics:?}"
    );

    // range：params[1]/params[2] 是裸数值文本，越界要报。
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == codes::TYPE_001 && d.message.contains("大于上界")),
        "range 越界要报：{diagnostics:?}"
    );
}

// 用例 19（裁决10 的结构侧 / 已上板的跨成员缺口）：`cardinality` 的 params 是
// `[relation, src, dst]`，首项无前缀。
//
// 不断言「覆盖生效」：消费侧 `structure::cardinality_overrides` 从 `constraint.target`
// 取关系名，而语法 (02 §4.2) 把 `on <X>` 定义成**类型** ⇒ 谓词式 cardinality 的覆盖
// 目前恒静默失效。两侧都不在本 brief 的 OWN 里（constraints/ 是 LOCK），已上板登记，
// 不在这里把缺陷固化成一个断言。
#[test]
fn cardinality_params_keep_the_relation_name_bare() {
    let src = r#"
namespace pv

type Box {
  k: string! @key
  items: [Item]?
}

type Item {
  k: string! @key
}

relation holds: Box -> Item { src: 0..*, dst: 0..* }
constraint holds_one on Box { cardinality holds 1..1 1..1 }

entity B1: Box { k = "b1" items = [I1, I2] }
entity I1: Item { k = "i1" }
entity I2: Item { k = "i2" }
"#;
    let (ast, symbols) = lowered_pipeline(src);
    let (schema, diagnostics) = to_schema(&ast, &symbols);
    let constraint = schema
        .constraints()
        .iter()
        .find(|c| c.id == "pv:holds_one")
        .expect("约束要落到 Schema");
    assert_eq!(
        constraint.params,
        vec!["holds".to_string(), "1..1".to_string(), "1..1".to_string()],
        "cardinality 的 params 是 [relation, src, dst]，关系名不许在降级里消失"
    );
    assert_eq!(
        constraint.target, "pv:Box",
        "target 是 `on` 的类型（消费侧读它当关系名是已上板的跨成员缺口）"
    );
    // 降级本身不产 error（它只是压扁，Q-12(f) 用 LINT-008 warning 报）
    assert!(
        !diagnostics.iter().any(|d| d.severity == onto_core::api::Severity::Error),
        "{diagnostics:?}"
    );
}
