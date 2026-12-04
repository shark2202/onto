//! JSON Schema 导出用例（04-验收与测试.md AC-23；02-设计.md §10.3；01 R-07；05 Q-08）。
//!
//! 用例按 brief #282 的 DONE 逐条对齐：
//! 1. types/properties → draft 2020-12：必填 / 类型 / 枚举 / 区间 / nullable 各有对应；
//! 2. 产物是**合法 JSON Schema**（`$schema` 声明 draft 2020-12；可被 JSON 解析器加载，
//!    文档结构按 JSON 解析器断言，**不用正则**——04 §一 第 6 条）；
//! 3. 确定性：两次导出字节完全一致（R4）；
//! 4. 有损不静默：文件头清单 + 每条真的发生的损失一条 `ONTO-LINT-008`（R3）；
//! 5. 空标识符 ⇒ `ONTO-EXPORT-001`（不静默净化）。

use std::collections::BTreeSet;

use onto_core::api::{codes, Severity};
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, DataType, Namespace, PropertyDef, RelationDef,
    Schema, TypeDef, TypeKind, ValueRange,
};
use serde_json::Value;

use super::export::{export_jsonschema, DEFS_POINTER, DRAFT_2020_12};
use super::{loss_item, LOSS_ITEMS};

// ---------------------------------------------------------------------------
// 测试夹具
// ---------------------------------------------------------------------------

/// 与 `tests/fixtures/valid/pv.onto` 同构的最小模型（不依赖解析器，避免跨成员耦合）。
fn demo_schema() -> Schema {
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "https://pvv.example.org/pv/"));
    schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Alarm", "Alarm", TypeKind::Event));

    let mut sn = PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String);
    sn.required = true;
    sn.unique = true;
    schema.add_property(sn);

    let mut capacity =
        PropertyDef::new("pv:Device.capacity", "pv:Device", "capacity", DataType::Decimal);
    capacity.range = Some(ValueRange::new(Some("0".into()), Some("1000".into())));
    capacity.unit = Some("kW".into());
    schema.add_property(capacity);

    let mut kind = PropertyDef::new(
        "pv:Device.kind",
        "pv:Device",
        "kind",
        DataType::Enum("pv:DeviceKind".into()),
    );
    kind.enum_values = vec!["inverter".into(), "meter".into()];
    schema.add_property(kind);

    schema.add_property(PropertyDef::new(
        "pv:Device.station",
        "pv:Device",
        "station",
        DataType::Ref("pv:Station".into()),
    ));

    let mut located_at = RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
    located_at.src_card = Cardinality::parse("1..1").unwrap();
    located_at.dst_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(located_at);

    let mut unique_sn = ConstraintDef::new("pv:unique_sn", ConstraintKind::Unique, "pv:Device");
    unique_sn.params = vec!["sn".into()];
    schema.add_constraint(unique_sn);

    schema
}

/// 导出成文本 + 解析后的 JSON 值 + 诊断。断言一律落在**解析后的结构**上。
fn export(schema: &Schema) -> (String, Value, Vec<onto_core::api::Diagnostic>) {
    let mut buffer: Vec<u8> = Vec::new();
    let result = export_jsonschema(schema, &mut buffer).expect("导出应成功");
    let text = String::from_utf8(buffer).expect("产物必须是 UTF-8");
    assert_eq!(result.bytes(), text.len(), "bytes() 必须是实际写出的字节数");
    let value: Value = serde_json::from_str(&text).expect("产物必须是合法 JSON");
    (text, value, result.into_diagnostics())
}

/// 诊断里的损失清单项 id 集合（按 subject 不断言，只判「这项报过没有」）。
fn loss_ids(diagnostics: &[onto_core::api::Diagnostic]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for diagnostic in diagnostics {
        assert_eq!(diagnostic.code, codes::LINT_008);
        assert_eq!(diagnostic.severity, Severity::Warning);
        let item = LOSS_ITEMS
            .iter()
            .find(|item| item.summary == diagnostic.message)
            .unwrap_or_else(|| panic!("诊断消息 `{}` 不对应任何清单项", diagnostic.message));
        out.insert(item.id.to_owned());
    }
    out
}

fn property<'a>(defs: &'a Value, type_id: &str, name: &str) -> &'a Value {
    defs.get(type_id)
        .unwrap_or_else(|| panic!("$defs 里没有 {type_id}"))
        .get("properties")
        .and_then(|properties| properties.get(name))
        .unwrap_or_else(|| panic!("{type_id} 没有属性 {name}"))
}

fn type_names(schema: &Schema) -> BTreeSet<String> {
    schema.types().map(|def| def.id.clone()).collect()
}

// ---------------------------------------------------------------------------
// 1) 文档形状与 draft 2020-12 声明
// ---------------------------------------------------------------------------

#[test]
fn document_declares_draft_2020_12_and_has_one_def_per_type() {
    let schema = demo_schema();
    let (_text, document, _diagnostics) = export(&schema);

    assert_eq!(document["$schema"], Value::String(DRAFT_2020_12.into()));
    assert_eq!(document["x-onto-format"], Value::String("jsonschema".into()));
    assert_eq!(
        document["x-onto-default-namespace"],
        Value::String("pv".into())
    );

    let defs = document["$defs"].as_object().expect("$defs 必须是对象");
    let keys: BTreeSet<String> = defs.keys().cloned().collect();
    assert_eq!(keys, type_names(&schema), "每个类型各一个 $defs 条目");

    // 根用 anyOf 指向具体类型（不是 oneOf：继承会让子类型同时命中父子两条）。
    let any_of = document["anyOf"].as_array().expect("anyOf 必须是数组");
    assert_eq!(any_of.len(), schema.types().count());
    for reference in any_of {
        let target = reference["$ref"]
            .as_str()
            .expect("$ref 必须是字符串")
            .strip_prefix(DEFS_POINTER)
            .expect("$ref 必须指向 #/$defs/");
        assert!(defs.contains_key(target), "$ref 指向不存在的 $defs 条目");
    }
    assert_eq!(
        document["$defs"]["pv:Device"]["type"],
        Value::String("object".into())
    );
}

#[test]
fn empty_model_is_a_valid_schema_that_accepts_nothing() {
    // `anyOf: []` 是非法 schema；空模型必须写成 `not: {}`，而不是「什么都能通过」。
    let schema = Schema::new("pv");
    let (_text, document, _diagnostics) = export(&schema);
    assert!(document["anyOf"].is_null(), "空模型不得写 anyOf: []");
    assert_eq!(document["not"], serde_json::json!({}));
    assert_eq!(document["$defs"], serde_json::json!({}));
}

// ---------------------------------------------------------------------------
// 2) 必填 / 类型 / 枚举 / 区间 / nullable 的对应
// ---------------------------------------------------------------------------

#[test]
fn required_and_nullable_have_their_own_representation() {
    let schema = demo_schema();
    let (_text, document, _diagnostics) = export(&schema);
    let device = &document["$defs"]["pv:Device"];

    let required: Vec<&str> = device["required"]
        .as_array()
        .expect("required 必须是数组")
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(required, vec!["sn"], "只有 required: true 的属性进 required");

    // nullable：非必填标量 ⇒ 类型数组含 "null"；必填 ⇒ 不含。
    assert_eq!(property(&document["$defs"], "pv:Device", "sn")["type"], serde_json::json!("string"));
    assert_eq!(
        property(&document["$defs"], "pv:Device", "capacity")["type"],
        serde_json::json!(["number", "null"])
    );
    // 闭世界：未知字段必须被拒（用 unevaluatedProperties 而不是 additionalProperties，
    // 否则 allOf 里的父类型属性会被误拒）。
    assert_eq!(device["unevaluatedProperties"], Value::Bool(false));
    assert!(device["additionalProperties"].is_null());
}

#[test]
fn datatypes_enums_and_ranges_are_mapped() {
    let mut schema = demo_schema();
    let mut born = PropertyDef::new("pv:Device.born", "pv:Device", "born", DataType::Date);
    born.required = true;
    schema.add_property(born);
    let mut count = PropertyDef::new("pv:Device.count", "pv:Device", "count", DataType::Int);
    count.range = Some(ValueRange::new(Some("0".into()), Some("10".into())));
    schema.add_property(count);
    let mut tags = PropertyDef::new(
        "pv:Device.tags",
        "pv:Device",
        "tags",
        DataType::List(Box::new(DataType::String)),
    );
    tags.required = true;
    schema.add_property(tags);

    let (_text, document, _diagnostics) = export(&schema);
    let defs = &document["$defs"];

    // 枚举：取值域进 enum，可空时并入 null。
    assert_eq!(
        property(defs, "pv:Device", "kind")["enum"],
        serde_json::json!(["inverter", "meter", Value::Null])
    );
    // 区间：数值类型 → minimum / maximum，原始文本留在注解里。
    assert_eq!(
        property(defs, "pv:Device", "capacity")["minimum"],
        serde_json::json!(0.0)
    );
    assert_eq!(
        property(defs, "pv:Device", "capacity")["maximum"],
        serde_json::json!(1000.0)
    );
    assert_eq!(
        property(defs, "pv:Device", "capacity")["x-onto-range"],
        serde_json::json!({"min": "0", "max": "1000"})
    );
    assert_eq!(
        property(defs, "pv:Device", "count")["maximum"],
        serde_json::json!(10.0)
    );
    // date ⇒ string + format（format 只是注解，因此该项有损；见清单）。
    assert_eq!(
        property(defs, "pv:Device", "born")["format"],
        Value::String("date".into())
    );
    // list<T> ⇒ array + items，且元素不接受 null（模型没有可空元素）。
    assert_eq!(
        property(defs, "pv:Device", "tags")["type"],
        serde_json::json!("array")
    );
    assert_eq!(
        property(defs, "pv:Device", "tags")["items"]["type"],
        serde_json::json!("string")
    );
}

#[test]
fn non_numeric_range_bounds_are_not_written_as_numbers() {
    // 字符串属性的区间：minimum/maximum 只对数值生效，写成数值会静默改语义。
    let mut schema = demo_schema();
    let mut code = PropertyDef::new("pv:Device.code", "pv:Device", "code", DataType::String);
    code.range = Some(ValueRange::new(Some("A".into()), Some("Z".into())));
    schema.add_property(code);

    let (_text, document, diagnostics) = export(&schema);
    let schema_of_code = property(&document["$defs"], "pv:Device", "code");
    assert!(schema_of_code["minimum"].is_null());
    assert!(schema_of_code["maximum"].is_null());
    assert_eq!(
        schema_of_code["x-onto-range"],
        serde_json::json!({"min": "A", "max": "Z"})
    );
    assert!(loss_ids(&diagnostics).contains("range-bound-non-numeric"));
}

#[test]
fn inheritance_becomes_all_of_ref_and_abstract_types_leave_the_root() {
    let mut schema = demo_schema();
    let mut base = TypeDef::new("pv:Asset", "Asset", TypeKind::Entity);
    base.is_abstract = true;
    base.label = Some("资产".into());
    schema.add_type(base);
    let mut device = TypeDef::new("pv:SpecialDevice", "SpecialDevice", TypeKind::Entity);
    device.parent = Some("pv:Asset".into());
    schema.add_type(device);
    let mut asset_name = PropertyDef::new("pv:Asset.name", "pv:Asset", "name", DataType::String);
    asset_name.required = true;
    schema.add_property(asset_name);
    let mut extra = PropertyDef::new("pv:SpecialDevice.extra", "pv:SpecialDevice", "extra", DataType::Bool);
    extra.required = true;
    schema.add_property(extra);

    let (_text, document, diagnostics) = export(&schema);
    let child = &document["$defs"]["pv:SpecialDevice"];
    assert_eq!(
        child["allOf"],
        serde_json::json!([{ "$ref": "#/$defs/pv:Asset" }])
    );
    assert_eq!(child["unevaluatedProperties"], Value::Bool(false));
    // 父类型属性不在子的 properties 里（由 allOf 带入），但要求仍是必填（来自父的 required）。
    assert!(child["properties"]["name"].is_null());
    assert_eq!(
        document["$defs"]["pv:Asset"]["required"],
        serde_json::json!(["name"])
    );

    // 抽象类型：仍生成 $defs，但不进根 anyOf（不可实例化无法在 JSON Schema 里表达）。
    assert!(document["$defs"]["pv:Asset"].is_object());
    let refs: Vec<&str> = document["anyOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|reference| reference["$ref"].as_str().unwrap())
        .collect();
    assert!(!refs.contains(&"#/$defs/pv:Asset"));
    assert!(refs.contains(&"#/$defs/pv:SpecialDevice"));

    let ids = loss_ids(&diagnostics);
    assert!(ids.contains("inheritance"));
    assert!(ids.contains("abstract-type"));
}

#[test]
fn require_constraint_maps_to_required_and_other_predicates_are_declared_lossy() {
    let mut schema = demo_schema();
    // `require capacity on Device`：PropertyDef.required 是 false，但约束说它必填。
    let mut require = ConstraintDef::new("pv:must_capacity", ConstraintKind::Require, "pv:Device");
    require.params = vec!["capacity".into()];
    schema.add_constraint(require);
    // 解析不到字段的 require：不猜，报 reference-unresolved。
    let mut broken = ConstraintDef::new("pv:must_ghost", ConstraintKind::Require, "pv:Device");
    broken.params = vec!["ghost".into()];
    schema.add_constraint(broken);

    let (_text, document, diagnostics) = export(&schema);
    let required: Vec<&str> = document["$defs"]["pv:Device"]["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(required, vec!["capacity", "sn"], "required 按属性名排序且含约束带来的项");
    assert_eq!(
        property(&document["$defs"], "pv:Device", "capacity")["type"],
        serde_json::json!("number"),
        "被 require 命中的属性不再是 nullable"
    );

    let ids = loss_ids(&diagnostics);
    assert!(ids.contains("constraint-unsupported"), "unique 谓词必须报有损");
    assert!(ids.contains("reference-unresolved"));
    // 诊断的 subject 必须点名具体结构，便于定位（不做聚合）。
    let subjects: BTreeSet<&str> = diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.subject.as_deref())
        .collect();
    assert!(subjects.contains("pv:unique_sn"));
    assert!(subjects.contains("pv:must_ghost"));
}

// ---------------------------------------------------------------------------
// 3) 确定性（R4）
// ---------------------------------------------------------------------------

#[test]
fn two_exports_are_byte_identical() {
    let schema = demo_schema();
    let first = export(&schema).0;
    let second = export(&schema).0;
    assert_eq!(first, second, "同输入两次导出必须逐字节相同");

    // 插入顺序不影响结果：把同样的模型按相反顺序注册，字节仍必须相同。
    let mut reversed = Schema::new("pv");
    reversed.add_namespace(Namespace::new("pv", "pv", "https://pvv.example.org/pv/"));
    for type_id in ["pv:Alarm", "pv:Device", "pv:Station"] {
        reversed.add_type(TypeDef::new(
            type_id,
            type_id.split(':').nth(1).unwrap(),
            if type_id == "pv:Alarm" {
                TypeKind::Event
            } else {
                TypeKind::Entity
            },
        ));
    }
    for property in schema.properties() {
        reversed.add_property(property.clone());
    }
    for relation in schema.relations() {
        reversed.add_relation(relation.clone());
    }
    for constraint in schema.constraints() {
        reversed.add_constraint(constraint.clone());
    }
    assert_eq!(first, export(&reversed).0, "注册顺序不得影响字节");
}

// ---------------------------------------------------------------------------
// 4) 有损清单与逐条诊断（R3）
// ---------------------------------------------------------------------------

#[test]
fn header_carries_the_loss_list_and_annotation_matches_it() {
    let schema = demo_schema();
    let (_text, document, _diagnostics) = export(&schema);

    // 文件头（`$comment` 在 serde_json 的字典序里排第一）逐条列出清单项。
    let comment = document["$comment"].as_str().expect("$comment 必须是字符串");
    for item in LOSS_ITEMS {
        assert!(
            comment.contains(&format!("[{}]", item.id)),
            "$comment 缺少清单项 [{}]",
            item.id
        );
        assert!(comment.contains(item.summary), "$comment 缺少 {} 的说明", item.id);
    }
    // 机器可读副本：id 集合与清单完全一致、顺序一致（不漂移）。
    let annotated: Vec<&str> = document["x-onto-loss"]
        .as_array()
        .expect("x-onto-loss 必须是数组")
        .iter()
        .map(|item| item["id"].as_str().expect("清单项必须有 id"))
        .collect();
    let expected: Vec<&str> = LOSS_ITEMS.iter().map(|item| item.id).collect();
    assert_eq!(annotated, expected);
    for item in LOSS_ITEMS {
        assert_eq!(loss_item(item.id).map(|found| found.summary), Some(item.summary));
    }
}

#[test]
fn every_occurring_loss_reports_a_lint_008_once_per_subject() {
    // 造一个「尽可能多种有损都发生」的模型。
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "https://pvv.example.org/pv/"));
    schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::State));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));

    let mut sn = PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String);
    sn.required = true;
    sn.unique = true;
    sn.unit = Some("kW".into());
    schema.add_property(sn);
    schema.add_property(PropertyDef::new(
        "pv:Device.kind",
        "pv:Device",
        "kind",
        DataType::Enum("pv:DeviceKind".into()),
    ));
    schema.add_property(PropertyDef::new(
        "pv:Device.station",
        "pv:Device",
        "station",
        DataType::Ref("pv:Station".into()),
    ));
    schema.add_property(PropertyDef::new(
        "pv:Device.payload",
        "pv:Device",
        "payload",
        DataType::Json,
    ));
    schema.add_property(PropertyDef::new(
        "pv:Device.born",
        "pv:Device",
        "born",
        DataType::Date,
    ));
    let mut rel = RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
    rel.acyclic = true;
    schema.add_relation(rel);
    // 同一个短名重复声明（不同限定名）⇒ property-name-collision。
    schema.add_property(PropertyDef::new("pv:Device.sn2", "pv:Device", "sn", DataType::Int));
    // 所属类型不存在的属性 ⇒ reference-unresolved。
    schema.add_property(PropertyDef::new(
        "pv:Ghost.field",
        "pv:Ghost",
        "field",
        DataType::String,
    ));

    let (_text, _document, diagnostics) = export(&schema);
    let ids = loss_ids(&diagnostics);

    for expected in [
        "relation-semantics",
        "unique-key",
        "enum-unbound",
        "reference-unresolved",
        "json-datatype",
        "format-annotation-only",
        "type-metadata",
        "namespace-iri-base",
        "property-name-collision",
    ] {
        assert!(ids.contains(expected), "有损项 {expected} 发生了却没报");
    }
    // 每个 (清单项, 主体) 只报一次：按 subject 去重后条数不变。
    let keyed: BTreeSet<(String, String)> = diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.message.clone(),
                diagnostic.subject.clone().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(keyed.len(), diagnostics.len(), "同一主体的同一有损只报一次");
    // 模型级损失不带 subject（subject = None），不冒充某个具体结构。
    let model_level: Vec<&onto_core::api::Diagnostic> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.subject.is_none())
        .collect();
    assert_eq!(model_level.len(), 1, "只有 namespace-iri-base 是模型级损失");
    assert_eq!(
        model_level[0].message,
        loss_item("namespace-iri-base").unwrap().summary
    );
}

#[test]
fn time_semantics_is_declared_but_never_reported_by_this_exporter() {
    // 边界如实钉住：本导出器只收 &Schema，看不到 Graph 层时态，因此该清单项
    // 只出现在文件头，不在导出诊断里（逐实例诊断归 onto-core lint）。
    let schema = demo_schema();
    let (_text, document, diagnostics) = export(&schema);
    let comment = document["$comment"].as_str().unwrap();
    assert!(comment.contains("[time-semantics]"));
    assert!(!loss_ids(&diagnostics).contains("time-semantics"));
}

// ---------------------------------------------------------------------------
// 5) 空标识符 ⇒ ONTO-EXPORT-001（不静默净化）
// ---------------------------------------------------------------------------

#[test]
fn empty_identifiers_are_export_errors_not_silent_sanitizations() {
    let mut schema = demo_schema();
    schema.add_type(TypeDef::new("", "", TypeKind::Entity));
    let mut buffer: Vec<u8> = Vec::new();
    let error = export_jsonschema(&schema, &mut buffer).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
    assert!(buffer.is_empty(), "报错时不得写出半份产物");

    let mut schema = demo_schema();
    schema.add_property(PropertyDef::new("pv:Device.", "pv:Device", "", DataType::String));
    let mut buffer: Vec<u8> = Vec::new();
    let error = export_jsonschema(&schema, &mut buffer).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);

    let mut schema = demo_schema();
    schema.add_relation(RelationDef::new("", "", "pv:Device", "pv:Station"));
    let mut buffer: Vec<u8> = Vec::new();
    let error = export_jsonschema(&schema, &mut buffer).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
}

// ---------------------------------------------------------------------------
// 6) 标识符里的怪字符不会破文档（JSON 由构造保证，不是字符串拼接）
// ---------------------------------------------------------------------------

#[test]
fn hostile_identifiers_stay_inside_json_strings_and_pointer_escapes() {
    let mut schema = Schema::new("pv");
    schema.add_type(TypeDef::new(
        "pv:a/b~c\"d\\e\u{1}",
        "weird",
        TypeKind::Entity,
    ));
    schema.add_type(TypeDef::new("pv:Child", "Child", TypeKind::Entity));
    let mut child = TypeDef::new("pv:Grand", "Grand", TypeKind::Entity);
    child.parent = Some("pv:a/b~c\"d\\e\u{1}".into());
    schema.add_type(child);
    let mut buffer: Vec<u8> = Vec::new();
    let result = export_jsonschema(&schema, &mut buffer).expect("导出应成功");
    let text = String::from_utf8(buffer).unwrap();
    let document: Value = serde_json::from_str(&text).expect("产物必须是合法 JSON");
    assert_eq!(result.bytes(), text.len());

    // JSON Pointer 转义：`~` → `~0`、`/` → `~1`，否则 $ref 会指到错误分段。
    let defs = document["$defs"].as_object().unwrap();
    assert!(defs.contains_key("pv:a~1b~0c\"d\\e\u{1}"));
    assert_eq!(
        document["$defs"]["pv:Grand"]["allOf"],
        serde_json::json!([{ "$ref": "#/$defs/pv:a~1b~0c\"d\\e\u{1}" }])
    );
}
