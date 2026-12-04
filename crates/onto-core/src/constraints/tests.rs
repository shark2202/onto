//! constraints 模块的用例（brief #46 的 DONE：`cargo test -p onto-core constraints`）。
//!
//! 13 个用例覆盖 DONE 点名的九类检查：必填、唯一键、数据类型、枚举、范围、基数、
//! 引用完整性（`ONTO-REF-001`）、无环（`ONTO-CYCLE-001`）、时间区间（`ONTO-TIME-001`），
//! 另有 schema 自身合法、逆关系一致、互斥、定位信息齐备、两次运行字节相同。
//!
//! 每个用例都同时断言**能红**（造出违规样本看到目标码）与**不误报**（干净样本无 error）。

use serde_json::json;

use crate::api::codes;
use crate::graph::{Entity, Graph, RelationInstance};
use crate::schema::{
    Cardinality, ConstraintDef, ConstraintKind, DataType, Namespace, PropertyDef, RelationDef,
    Schema, TypeDef, TypeKind, ValueRange,
};
use crate::version::Bitemporal;

use super::*;

/// 宽松基数的基础 schema：pv:Station / pv:Device / pv:Alarm，两类关系。
fn demo_schema() -> Schema {
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
    schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Alarm", "Alarm", TypeKind::Entity));

    let mut located_at =
        RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
    located_at.src_card = Cardinality::parse("0..*").unwrap();
    located_at.dst_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(located_at);

    let mut part_of = RelationDef::new("pv:part_of", "part_of", "pv:Device", "pv:Device");
    part_of.src_card = Cardinality::parse("0..*").unwrap();
    part_of.dst_card = Cardinality::parse("0..*").unwrap();
    part_of.acyclic = true;
    schema.add_relation(part_of);
    schema
}

fn device(schema: &Schema, key: &str) -> Graph {
    let mut graph = Graph::new(schema.clone());
    graph.add_entity(Entity::with_key("pv", "Device", key)).unwrap();
    graph
}

fn error_codes(diagnostics: &[Diagnostic]) -> Vec<&str> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| diagnostic.code.as_str())
        .collect()
}

fn assert_locator(diagnostic: &Diagnostic) {
    assert!(
        diagnostic.subject.is_some() || diagnostic.span.is_some() || diagnostic.hint.is_some(),
        "诊断缺定位信息: {diagnostic:?}"
    );
}

/// 按 03 §3.2 的机读尾缀契约提取环路径：**只**认 ` | path=(.*)$`，不解析自由文本。
/// 与下游（验收器 / CI）的取证方式完全一致——两侧读同一个形状才叫可互校。
fn cycle_path_of(message: &str) -> Option<Vec<&str>> {
    const MARKER: &str = " | path=";
    let tail = message.rsplit_once(MARKER)?.1;
    assert!(
        !tail.contains('|'),
        "机读尾缀必须到 message 末尾为止: {message:?}"
    );
    let path: Vec<&str> = tail.split(" -> ").collect();
    if path.len() < 2 {
        return None;
    }
    Some(path)
}

// 用例 1（schema）：父类型与关系签名未声明 ⇒ ONTO-REF-001。
#[test]
fn constraints_schema_reports_dangling_parent_and_relation_signature() {
    let mut schema = demo_schema();
    let mut orphan = TypeDef::new("pv:Meter", "Meter", TypeKind::Entity);
    orphan.parent = Some("pv:Ghost".into());
    schema.add_type(orphan);

    let mut broken = RelationDef::new("pv:monitors", "monitors", "pv:Device", "pv:Missing");
    broken.src_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(broken);

    let diagnostics = check_schema(&schema);
    assert_eq!(error_codes(&diagnostics), vec![codes::REF_001, codes::REF_001]);
    assert_eq!(diagnostics[0].subject.as_deref(), Some("pv:Meter"));
    assert!(diagnostics[0].message.contains("pv:Ghost"));
    assert_eq!(diagnostics[1].subject.as_deref(), Some("pv:monitors"));
    assert!(diagnostics[1].message.contains("pv:Missing"));
    diagnostics.iter().for_each(assert_locator);

    // 干净的 schema 不报任何 error。
    assert!(error_codes(&check_schema(&demo_schema())).is_empty());
}

// 用例 2（schema）：约束目标未声明 / 谓词参数不足 / regex 已知有损（R3）。
#[test]
fn constraints_schema_reports_constraint_target_arity_and_regex_known_loss() {
    let mut schema = demo_schema();

    schema.add_constraint(ConstraintDef::new(
        "pv:c_ghost",
        ConstraintKind::Require,
        "pv:Nowhere",
    ));
    let mut short = ConstraintDef::new("pv:c_short", ConstraintKind::Range, "pv:Device");
    short.params = vec!["capacity".into()];
    schema.add_constraint(short);
    let mut regex = ConstraintDef::new("pv:c_regex", ConstraintKind::Regex, "pv:Device");
    regex.params = vec!["sn".into(), "^INV-".into()];
    schema.add_constraint(regex);

    let diagnostics = check_schema(&schema);
    let codes_seen = error_codes(&diagnostics);
    assert_eq!(codes_seen, vec![codes::REF_001, codes::TYPE_001]);

    let loss = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.subject.as_deref() == Some("pv:c_regex"))
        .expect("regex 必须出一条已知有损诊断，不许静默失效");
    assert!(!loss.is_error(), "已知有损是 warning，默认不改退出码");
    assert!(loss.message.contains("未实现求值"));
    assert_locator(loss);
}

// 用例 3（schema）：基数写法非法 / 逆关系未声明 / 逆关系不互指。
#[test]
fn constraints_schema_reports_cardinality_text_and_inverse_consistency() {
    let mut schema = demo_schema();

    let mut bad_card = ConstraintDef::new("pv:c_card", ConstraintKind::Cardinality, "pv:located_at");
    bad_card.params = vec!["1..0".into(), "0..*".into()];
    schema.add_constraint(bad_card);

    let mut one_way = RelationDef::new("pv:feeds", "feeds", "pv:Device", "pv:Device");
    one_way.inverse = Some("pv:part_of".into());
    schema.add_relation(one_way);

    let diagnostics = check_schema(&schema);
    assert_eq!(error_codes(&diagnostics), vec![codes::CARD_001]);
    assert!(diagnostics[0].message.contains("1..0"));
    diagnostics.iter().for_each(assert_locator);

    // part_of 的 inverse 不回指 feeds ⇒ 逆关系不一致（结构类 ONTO-CYCLE-001）。
    let structural = check_inverse_consistency(&schema);
    assert_eq!(structural.len(), 1);
    assert_eq!(structural[0].code, codes::CYCLE_001);
    assert_eq!(structural[0].subject.as_deref(), Some("pv:feeds"));
}

// 用例 4（类型声明）：必填 / 数据类型 / 枚举域 / 范围。
// 未声明属性**不**由 constraints 报（裁决 9：同一现象只留前端带 span 的 ONTO-REF-001）。
#[test]
fn constraints_property_checks_report_type_001() {
    let schema = demo_schema();
    let properties = vec![
        PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String),
        {
            let mut prop = PropertyDef::new("pv:Device.kind", "pv:Device", "kind", DataType::Enum("pv:DeviceKind".into()));
            prop.required = true;
            prop.enum_values = vec!["INVERTER".into(), "METER".into()];
            prop
        },
        {
            let mut prop =
                PropertyDef::new("pv:Device.capacity", "pv:Device", "capacity", DataType::Decimal);
            prop.range = Some(ValueRange::new(Some("0".into()), Some("100".into())));
            prop
        },
    ];

    let mut graph = Graph::new(schema.clone());
    // 缺必填 kind；capacity 超上界；混入未声明属性 operator。
    let mut entity = Entity::with_key("pv", "Device", "D1");
    entity.properties.insert("sn".into(), json!("INV-001"));
    entity.properties.insert("capacity".into(), json!(500));
    entity.properties.insert("operator".into(), json!("alice"));
    graph.add_entity(entity).unwrap();

    // kind 不在枚举域内。
    let mut other = Entity::with_key("pv", "Device", "D2");
    other.properties.insert("sn".into(), json!(12));
    other.properties.insert("kind".into(), json!("SOLAR"));
    graph.add_entity(other).unwrap();

    let diagnostics = check_graph_with_properties(&graph, &schema, &properties);
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.message.as_str())
        .collect();
    assert!(diagnostics.iter().all(|d| d.code == codes::TYPE_001), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("必填属性 kind")));
    assert!(messages.iter().any(|m| m.contains("大于上界")));
    // 裁决 9：`operator` 是未声明属性，但只准前端 ONTO-REF-001（有 span）存活。
    // constraints 不得再抢报 ONTO-TYPE-001（否则同一现象两条 error）。
    assert!(
        !messages.iter().any(|m| m.contains("operator")),
        "未声明属性归前端 ONTO-REF-001，constraints 不得抢报: {messages:?}"
    );
    assert!(messages.iter().any(|m| m.contains("不在枚举域")));
    assert!(messages.iter().any(|m| m.contains("声明为 string")), "sn 是数字应报类型不符");
    diagnostics.iter().for_each(assert_locator);
}

// 用例 5（谓词）：require / unique / range / enum 的约束驱动检查。
#[test]
fn constraints_constraint_predicates_report_type_and_key_codes() {
    let mut schema = demo_schema();
    let mut require = ConstraintDef::new("pv:c_require", ConstraintKind::Require, "pv:Device");
    require.params = vec!["sn".into()];
    schema.add_constraint(require);
    let mut unique = ConstraintDef::new("pv:c_unique", ConstraintKind::Unique, "pv:Device");
    unique.params = vec!["sn".into()];
    schema.add_constraint(unique);
    let mut range = ConstraintDef::new("pv:c_range", ConstraintKind::Range, "pv:Device");
    range.params = vec!["level".into(), "1".into(), "5".into()];
    schema.add_constraint(range);
    let mut enumeration = ConstraintDef::new("pv:c_enum", ConstraintKind::Enum, "pv:Device");
    enumeration.params = vec!["kind".into(), "INVERTER".into(), "METER".into()];
    schema.add_constraint(enumeration);

    let mut graph = Graph::new(schema.clone());
    // D1 缺 sn（require 红）；D2/D3 同 sn（unique 红）；level 越界；kind 不在枚举域。
    let mut d1 = Entity::with_key("pv", "Device", "D1");
    d1.properties.insert("level".into(), json!(9));
    d1.properties.insert("kind".into(), json!("SOLAR"));
    graph.add_entity(d1).unwrap();
    for key in ["D2", "D3"] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("sn".into(), json!("INV-001"));
        graph.add_entity(entity).unwrap();
    }

    let diagnostics = check_constraint_predicates(&graph, &schema);
    let codes_seen: Vec<&str> = diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes_seen.contains(&codes::TYPE_001));
    assert!(codes_seen.contains(&codes::KEY_001));
    assert!(diagnostics
        .iter()
        .any(|d| d.message.contains("缺少约束 pv:c_require")));
    assert!(diagnostics
        .iter()
        .any(|d| d.message.contains("要求 sn 唯一")));
    assert!(diagnostics.iter().any(|d| d.message.contains("大于上界 5")));
    assert!(diagnostics.iter().any(|d| d.message.contains("不在约束 pv:c_enum")));
    assert_eq!(diagnostics.iter().filter(|d| d.code == codes::KEY_001).count(), 1,
        "一条重复值只报一条 error（裁决 9 口径）: {diagnostics:?}");
    // subject 指向 id 字典序最小的冲突实体，message 列出全部冲突实例。
    let key_diag = diagnostics
        .iter()
        .find(|d| d.code == codes::KEY_001)
        .expect("应有 ONTO-KEY-001");
    assert_eq!(key_diag.subject.as_deref(), Some("pv:Device/D2"));
    assert!(key_diag.message.contains("pv:Device/D2"));
    assert!(key_diag.message.contains("pv:Device/D3"));
    diagnostics.iter().for_each(assert_locator);
}

// 用例 6（唯一键）：同一类型下键重复 ⇒ ONTO-KEY-001；不同类型同键不报。
#[test]
fn constraints_duplicate_key_reports_key_001() {
    let schema = demo_schema();
    let mut graph = Graph::new(schema.clone());
    // 显式 @id 与 @key 不同，绕开 Graph::add_entity 的 id 判重，才轮到这里判键。
    let mut first = Entity::new("pv:Device/A", "Device");
    first.key = Some("D1".into());
    graph.add_entity(first).unwrap();
    let mut second = Entity::new("pv:Device/B", "Device");
    second.key = Some("D1".into());
    graph.add_entity(second).unwrap();
    // 另一个类型用同一个键：合法。
    let mut station = Entity::new("pv:Station/S1", "Station");
    station.key = Some("D1".into());
    graph.add_entity(station).unwrap();

    let diagnostics = check_keys(&graph, &schema, &[]);
    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics.iter().all(|d| d.code == codes::KEY_001));
    assert!(diagnostics
        .iter()
        .all(|d| d.message.contains("类型 pv:Device 下键 D1 重复")));
    diagnostics.iter().for_each(assert_locator);
}

// 用例 7（基数，AC-03）：一对一关系有两个目标 ⇒ ONTO-CARD-001 并列出冲突实例。
#[test]
fn constraints_cardinality_reports_card_001_with_conflicts() {
    // 把 located_at 改成 src 1..1（每个 Device 只能挂一个 Station）。
    let mut strict = Schema::new("pv");
    strict.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
    strict.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
    strict.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    let mut located_at =
        RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
    located_at.src_card = Cardinality::parse("1..1").unwrap();
    located_at.dst_card = Cardinality::parse("0..*").unwrap();
    strict.add_relation(located_at);

    let mut graph = Graph::new(strict.clone());
    graph.add_entity(Entity::with_key("pv", "Device", "D1")).unwrap();
    for (index, station) in ["ST1", "ST2"].iter().enumerate() {
        let station = *station;
        graph
            .add_entity(Entity::with_key("pv", "Station", station))
            .unwrap();
        let mut relation = RelationInstance::new(
            format!("pv:located_at/r{index}"),
            "located_at",
            "pv:Device/D1",
            format!("pv:Station/{station}"),
        );
        relation.span = Some(crate::api::SourceSpan::new("model.onto", 10 + index as u32, 3));
        graph.add_relation(relation).unwrap();
    }

    let diagnostics = check_cardinality(&graph, &strict);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic.code, codes::CARD_001);
    assert_eq!(diagnostic.subject.as_deref(), Some("pv:Device/D1"));
    assert!(diagnostic.message.contains("1..1"), "必须写出基数要求");
    assert!(diagnostic.message.contains("pv:located_at/r0"));
    assert!(diagnostic.message.contains("pv:located_at/r1"));
    assert_locator(diagnostic);

    // 少一个目标（0 个）也红：min=1 未满足。
    let mut sparse = Graph::new(strict.clone());
    sparse.add_entity(Entity::with_key("pv", "Device", "D9")).unwrap();
    let empty = check_cardinality(&sparse, &strict);
    assert_eq!(empty.len(), 1);
    assert!(empty[0].message.contains("实际有 0 个实例"));

    // 宽松 schema（src 0..*）的两目标不红。
    let mut loose = demo_schema();
    loose.add_relation(RelationDef::new("pv:extra", "extra", "pv:Device", "pv:Alarm"));
    assert!(check_cardinality(&graph, &loose).is_empty());
}

// 用例 8（引用完整性，AC-02）：目标不存在 ⇒ ONTO-REF-001 + subject + span + hint。
#[test]
fn constraints_dangling_ref_reports_ref_001() {
    let schema = demo_schema();
    let mut graph = device(&schema, "D1");
    graph
        .add_entity(Entity::with_key("pv", "Station", "ST1"))
        .unwrap();
    let mut relation = RelationInstance::new(
        "pv:located_at/r1",
        "located_at",
        "pv:Device/D1",
        "pv:Station/ST9",
    );
    relation.span = Some(crate::api::SourceSpan::new("model.onto", 42, 3));
    graph.add_relation(relation).unwrap();

    let diagnostics = check_refs(&graph);
    assert_eq!(diagnostics.len(), 1);
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic.code, codes::REF_001);
    assert_eq!(diagnostic.subject.as_deref(), Some("pv:Device/D1"));
    assert_eq!(
        diagnostic.span,
        Some(crate::api::SourceSpan::new("model.onto", 42, 3))
    );
    assert!(diagnostic.message.contains("pv:Station/ST9"));
    assert!(diagnostic.hint.as_deref().is_some_and(|h| h.contains("pv:Station/ST9")));
}

// 用例 9（无环，AC-04）：part_of 成环 ⇒ ONTO-CYCLE-001，环路径完整且稳定。
#[test]
fn constraints_acyclic_reports_cycle_001_with_stable_path() {
    let schema = demo_schema();
    let mut graph = Graph::new(schema.clone());
    for key in ["A", "B", "C"] {
        graph.add_entity(Entity::with_key("pv", "Device", key)).unwrap();
    }
    for (index, (from, to)) in [("A", "B"), ("B", "C"), ("C", "A")].iter().enumerate() {
        let mut relation = RelationInstance::new(
            format!("pv:part_of/r{index}"),
            "part_of",
            format!("pv:Device/{from}"),
            format!("pv:Device/{to}"),
        );
        relation.span = Some(crate::api::SourceSpan::new("model.onto", index as u32 + 1, 1));
        graph.add_relation(relation).unwrap();
    }

    let diagnostics = check_cycles(&graph, &schema);
    assert_eq!(diagnostics.len(), 1, "同一个环只报一次: {diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic.code, codes::CYCLE_001);
    assert_eq!(diagnostic.subject.as_deref(), Some("pv:Device/A"), "从最小 id 开头");
    assert!(diagnostic
        .message
        .contains("pv:Device/A -> pv:Device/B -> pv:Device/C -> pv:Device/A"));
    // 裁决 15 / 03 §3.2：message 必须以机读尾缀 ` | path=<id> -> ... -> <id>` 结束。
    let path = cycle_path_of(&diagnostic.message).expect("message 必须带 | path= 机读尾缀");
    assert_eq!(
        path,
        vec![
            "pv:Device/A",
            "pv:Device/B",
            "pv:Device/C",
            "pv:Device/A"
        ],
        "路径要从最小 id 开头并回到自身: {path:?}"
    );
    assert_eq!(path.first(), path.last(), "首尾必须是同一个 id（环闭合）");
    assert!(diagnostic
        .message
        .ends_with(&format!(" | path={}", path.join(" -> "))));
    assert_locator(diagnostic);

    // 两次运行诊断完全一致（同输入同输出）。
    assert_eq!(diagnostics, check_cycles(&graph, &schema));

    // 断掉一条边 ⇒ 无环。
    let mut acyclic_graph = Graph::new(schema.clone());
    for key in ["A", "B", "C"] {
        acyclic_graph
            .add_entity(Entity::with_key("pv", "Device", key))
            .unwrap();
    }
    for (index, (from, to)) in [("A", "B"), ("B", "C"), ("C", "A")].iter().take(2).enumerate() {
        acyclic_graph
            .add_relation(RelationInstance::new(
                format!("pv:part_of/r{index}"),
                "part_of",
                format!("pv:Device/{from}"),
                format!("pv:Device/{to}"),
            ))
            .unwrap();
    }
    assert!(check_cycles(&acyclic_graph, &schema).is_empty());
}

// 用例 10（结构，v1 不开）：`disjoint` 在 v1 **不产生任何诊断**。
//
// 依据 02 §4.2（`disjoint` 列 v1 不开）与 05 Q-18，04 §三的判据记「不出现」。
// 这一条是**反向用例**：故意造出旧版会红的样本（同一继承链上的两个类型 + `disjoint A A`），
// 断言输出为空。旧版用 `ONTO-CYCLE-001` 报「实例必然重叠」，但那里没有环，码义不符 03 §4。
#[test]
fn constraints_disjoint_is_off_in_v1_and_reports_nothing() {
    let mut schema = demo_schema();
    let mut inverter = TypeDef::new("pv:Inverter", "Inverter", TypeKind::Entity);
    inverter.parent = Some("pv:Device".into());
    schema.add_type(inverter);

    // 旧版会命中：Device 与它的子类型 Inverter 互斥。
    let mut disjoint = ConstraintDef::new("pv:c_disjoint", ConstraintKind::Disjoint, "pv:Device");
    disjoint.params = vec!["pv:Inverter".into()];
    schema.add_constraint(disjoint);
    // 旧版也会命中：类型与自己互斥。
    let mut selfish = ConstraintDef::new("pv:c_self", ConstraintKind::Disjoint, "pv:Device");
    selfish.params = vec!["pv:Device".into()];
    schema.add_constraint(selfish);

    let graph = Graph::new(schema.clone());
    let diagnostics = check_disjoint(&graph, &schema);
    assert!(
        diagnostics.is_empty(),
        "disjoint 在 v1 不开（02 §4.2 / 05 Q-18），必须不产出诊断: {diagnostics:?}"
    );
    // 整条管线也不能借别的码回来（同一现象不许换个码复活）。
    let pipeline = check_graph(&graph, &schema);
    assert!(
        pipeline.is_empty(),
        "v1 不开的谓词不得从其它检查里绕回来: {pipeline:?}"
    );
}

// 用例 11（时间，AC 时间类）：起止倒置与 no_overlap 重叠 ⇒ ONTO-TIME-001。
#[test]
fn constraints_time_checks_report_time_001() {
    let mut schema = demo_schema();
    let mut overlap = ConstraintDef::new("pv:c_no_overlap", ConstraintKind::NoOverlap, "pv:Device");
    overlap.params = vec!["sn".into(), "valid".into()];
    schema.add_constraint(overlap);

    let mut graph = Graph::new(schema.clone());
    // D1：业务时间倒置。
    let mut inverted = Entity::with_key("pv", "Device", "D1");
    inverted.temporal = Bitemporal::new().with_valid(
        Some("2024-06-01T00:00:00Z".into()),
        Some("2024-01-01T00:00:00Z".into()),
    );
    inverted.properties.insert("sn".into(), json!("INV-001"));
    graph.add_entity(inverted).unwrap();

    // D2/D3：同一 sn，生效区间重叠。
    let mut left = Entity::with_key("pv", "Device", "D2");
    left.properties.insert("sn".into(), json!("INV-002"));
    left.temporal = Bitemporal::new().with_valid(
        Some("2024-01-01T00:00:00Z".into()),
        Some("2024-06-01T00:00:00Z".into()),
    );
    graph.add_entity(left).unwrap();
    let mut right = Entity::with_key("pv", "Device", "D3");
    right.properties.insert("sn".into(), json!("INV-002"));
    right.temporal = Bitemporal::new().with_valid(
        Some("2024-05-01T00:00:00Z".into()),
        Some("2025-01-01T00:00:00Z".into()),
    );
    graph.add_entity(right).unwrap();

    let diagnostics = check_graph(&graph, &schema);
    assert!(diagnostics.iter().all(|d| d.code == codes::TIME_001), "{diagnostics:?}");
    assert!(diagnostics
        .iter()
        .any(|d| d.message.contains("业务有效期起止倒置")));
    assert!(diagnostics.iter().any(|d| d.message.contains("不重叠")));
    assert_eq!(
        diagnostics
            .iter()
            .filter(|d| d.message.contains("不重叠"))
            .count(),
        1,
        "同一对只报一次"
    );
    diagnostics.iter().for_each(assert_locator);

    // 区间不重叠 + 时间不倒置 ⇒ 无 TIME 诊断。
    let mut clean = Graph::new(schema.clone());
    for (key, from, to) in [
        ("D4", "2024-01-01T00:00:00Z", "2024-05-01T00:00:00Z"),
        ("D5", "2024-05-01T00:00:00Z", "2025-01-01T00:00:00Z"),
    ] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("sn".into(), json!("INV-003"));
        entity.temporal = Bitemporal::new().with_valid(Some(from.into()), Some(to.into()));
        clean.add_entity(entity).unwrap();
    }
    assert!(check_graph(&clean, &schema).is_empty());
}

// 用例 12：每条诊断都有定位信息，且只用 03 §4 已列的码（R2）。
#[test]
fn constraints_all_diagnostics_have_locator_and_known_codes() {
    let schema = demo_schema();
    let mut graph = Graph::new(schema.clone());
    let mut entity = Entity::with_key("pv", "Device", "D1");
    entity.span = Some(crate::api::SourceSpan::new("model.onto", 1, 1));
    graph.add_entity(entity).unwrap();
    graph
        .add_relation(RelationInstance::new(
            "pv:part_of/r1",
            "part_of",
            "pv:Device/D1",
            "pv:Device/GHOST",
        ))
        .unwrap();

    let diagnostics = check_graph(&graph, &schema);
    assert!(!diagnostics.is_empty());
    let allowed = [
        codes::TYPE_001,
        codes::CARD_001,
        codes::REF_001,
        codes::CYCLE_001,
        codes::KEY_001,
        codes::TIME_001,
    ];
    for diagnostic in &diagnostics {
        assert_locator(diagnostic);
        assert!(
            allowed.contains(&diagnostic.code.as_str()),
            "用了未裁决的码: {}",
            diagnostic.code
        );
        assert!(!diagnostic.message.is_empty());
    }
}

// 用例 13（确定性，R4）：两次运行诊断与 JSON 字节完全相同。
#[test]
fn constraints_two_runs_same_bytes() {
    let mut schema = demo_schema();
    let mut unique = ConstraintDef::new("pv:c_unique", ConstraintKind::Unique, "pv:Device");
    unique.params = vec!["sn".into()];
    schema.add_constraint(unique);

    let mut graph = Graph::new(schema.clone());
    for key in ["D1", "D2"] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("sn".into(), json!("INV-001"));
        graph.add_entity(entity).unwrap();
    }
    let properties = vec![PropertyDef::new(
        "pv:Device.sn",
        "pv:Device",
        "sn",
        DataType::String,
    )];

    let first = check_graph_with_properties(&graph, &schema, &properties);
    let second = check_graph_with_properties(&graph, &schema, &properties);
    assert_eq!(first, second);
    let first_bytes = serde_json::to_vec(&first).expect("诊断可序列化");
    let second_bytes = serde_json::to_vec(&second).expect("诊断可序列化");
    assert_eq!(first_bytes, second_bytes, "同输入两次运行必须字节相同");

    let schema_first = check_schema(&schema);
    let schema_second = check_schema(&schema);
    assert_eq!(
        serde_json::to_vec(&schema_first).unwrap(),
        serde_json::to_vec(&schema_second).unwrap()
    );
}

// 用例 14（裁决 10 / D-3）：`require` / `unique` 在 params 为**裸字段名**后真生效。
// 契约由消费方（本模块）定：`require station` -> params=["station"]、`unique sn` -> params=["sn"]。
// 不写兼容 `field=...` 前缀的分支——那会让同一契约有两个真相。
#[test]
fn constraints_require_and_unique_work_on_bare_field_params() {
    let mut schema = demo_schema();
    let mut require = ConstraintDef::new("pv:c_require", ConstraintKind::Require, "pv:Device");
    require.params = vec!["station".into()];
    schema.add_constraint(require);
    let mut unique = ConstraintDef::new("pv:c_unique", ConstraintKind::Unique, "pv:Device");
    unique.params = vec!["sn".into()];
    schema.add_constraint(unique);

    // (a) require 缺属性：只有缺的那个实体红，带该属性的实体绝不误报。
    let mut graph = Graph::new(schema.clone());
    let mut fill = Entity::with_key("pv", "Device", "D1");
    fill.properties.insert("station".into(), json!("pv:Station/ST-001"));
    graph.add_entity(fill).unwrap();
    graph.add_entity(Entity::with_key("pv", "Device", "D2")).unwrap();

    let diagnostics = check_constraint_predicates(&graph, &schema);
    let missing: Vec<&Diagnostic> = diagnostics
        .iter()
        .filter(|d| d.code == codes::TYPE_001)
        .collect();
    assert_eq!(missing.len(), 1, "缺属性只报一条: {diagnostics:?}");
    assert_eq!(missing[0].subject.as_deref(), Some("pv:Device/D2"));
    assert!(missing[0].message.contains("缺少约束 pv:c_require"));
    assert!(
        !missing[0].message.contains("D1"),
        "带 station 的实体不得误报: {diagnostics:?}"
    );
    assert!(diagnostics.iter().all(|d| d.code != codes::KEY_001));
    diagnostics.iter().for_each(assert_locator);

    // (b) unique 重复值：D1/D2 同值 ⇒ 一条 error；D3 独值不报。
    let mut dup = Graph::new(schema.clone());
    for (key, sn) in [("D1", "INV-001"), ("D2", "INV-001"), ("D3", "INV-002")] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("sn".into(), json!(sn));
        entity.properties.insert("station".into(), json!("pv:Station/ST-001"));
        dup.add_entity(entity).unwrap();
    }
    let dup_diagnostics = check_constraint_predicates(&dup, &schema);
    let keys: Vec<&Diagnostic> = dup_diagnostics
        .iter()
        .filter(|d| d.code == codes::KEY_001)
        .collect();
    assert_eq!(keys.len(), 1, "一条重复值只报一条: {dup_diagnostics:?}");
    assert_eq!(keys[0].subject.as_deref(), Some("pv:Device/D1"));
    assert!(keys[0].message.contains("要求 sn 唯一"));
    assert!(keys[0].message.contains("pv:Device/D1、pv:Device/D2"));
    assert!(
        !keys[0].message.contains("pv:Device/D3"),
        "独值实体不得进冲突清单: {dup_diagnostics:?}"
    );
    // 合法模型（全员有 station、sn 互不相同）⇒ 一条 error 都没有。
    let mut clean = Graph::new(schema.clone());
    for (key, sn) in [("D4", "INV-004"), ("D5", "INV-005")] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("sn".into(), json!(sn));
        entity.properties.insert("station".into(), json!("pv:Station/ST-001"));
        clean.add_entity(entity).unwrap();
    }
    assert!(
        check_constraint_predicates(&clean, &schema).is_empty(),
        "合法模型不得被 require/unique 误报"
    );

    // 确定性（R4）：同输入两次运行完全相同。
    assert_eq!(
        check_constraint_predicates(&dup, &schema),
        dup_diagnostics,
        "两次运行必须一致"
    );
}

// 用例 15（裁决 15 / 03 §3.2）：ONTO-CYCLE-001 的 message 以机读尾缀结束。
#[test]
fn constraints_cycle_message_has_machine_readable_path_tail() {
    let schema = demo_schema();

    // (a) 二元环 A -> B -> A：路径 3 段，首尾同一 id。
    let mut two = Graph::new(schema.clone());
    for key in ["A", "B"] {
        two.add_entity(Entity::with_key("pv", "Device", key)).unwrap();
    }
    for (index, (from, to)) in [("A", "B"), ("B", "A")].iter().enumerate() {
        two.add_relation(RelationInstance::new(
            format!("pv:part_of/r{index}"),
            "part_of",
            format!("pv:Device/{from}"),
            format!("pv:Device/{to}"),
        ))
        .unwrap();
    }
    let two_diagnostics = check_cycles(&two, &schema);
    assert_eq!(two_diagnostics.len(), 1, "{two_diagnostics:?}");
    let path = cycle_path_of(&two_diagnostics[0].message).expect("必须带 | path= 尾缀");
    assert_eq!(path, vec!["pv:Device/A", "pv:Device/B", "pv:Device/A"]);
    assert_eq!(path.first(), path.last());

    // (b) 两个互不相交的环：各自带自己的尾缀，顺序由 id 字典序决定（不是迭代序）。
    let mut many = Graph::new(schema.clone());
    for key in ["A", "B", "C", "D"] {
        many.add_entity(Entity::with_key("pv", "Device", key)).unwrap();
    }
    for (index, (from, to)) in [("C", "D"), ("D", "C"), ("A", "B"), ("B", "A")]
        .iter()
        .enumerate()
    {
        many.add_relation(RelationInstance::new(
            format!("pv:part_of/m{index}"),
            "part_of",
            format!("pv:Device/{from}"),
            format!("pv:Device/{to}"),
        ))
        .unwrap();
    }
    let many_diagnostics = check_cycles(&many, &schema);
    let paths: Vec<Vec<&str>> = many_diagnostics
        .iter()
        .map(|d| cycle_path_of(&d.message).expect("每个环诊断都要带尾缀"))
        .collect();
    assert_eq!(
        paths,
        vec![
            vec!["pv:Device/A", "pv:Device/B", "pv:Device/A"],
            vec!["pv:Device/C", "pv:Device/D", "pv:Device/C"],
        ],
        "环的顺序按起点 id 字典序稳定: {many_diagnostics:?}"
    );

    // (c) 确定性：同输入两次运行 message 逐字节相同。
    let again = check_cycles(&many, &schema);
    let first_bytes = serde_json::to_vec(&many_diagnostics).unwrap();
    let second_bytes = serde_json::to_vec(&again).unwrap();
    assert_eq!(first_bytes, second_bytes, "两次运行必须字节相同");
}

// 用例 14（AC-19 语义，合法模型不许假报）：`require` 引用了类型上**不存在的字段**时，
// 只留前端 `ONTO-REF-001`（约束声明错误），不得按实体逐条假报 `ONTO-TYPE-001`。
//
// 病根：不存在的字段永远无法满足，旧版对**每个**目标实体都报一条「缺少约束要求的属性」，
// 于是 1 个声明错误被放大成 1 + N 条 error（AC-19 要求「各 1 条」）。
#[test]
fn constraints_require_on_undeclared_field_does_not_fake_report() {
    let mut schema = demo_schema();
    // 只注册 sn 一个属性；约束却 require 一个不存在的 nosuch。
    schema.add_property(PropertyDef::new(
        "pv:Device.sn",
        "pv:Device",
        "sn",
        DataType::String,
    ));
    let mut require = ConstraintDef::new("pv:c_bad", ConstraintKind::Require, "pv:Device");
    require.params = vec!["nosuch".into()];
    schema.add_constraint(require);

    let mut graph = Graph::new(schema.clone());
    for key in ["D1", "D2"] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("sn".into(), json!(format!("INV-{key}")));
        graph.add_entity(entity).unwrap();
    }

    let diagnostics = check_constraint_predicates(&graph, &schema);
    assert!(
        diagnostics.is_empty(),
        "未声明字段的 require 不许逐实体假报（前端 ONTO-REF-001 已报）: {diagnostics:?}"
    );

    // 对照组：同一份 schema 把字段注册上、实体真缺它 ⇒ 必须每条实体各 1 条。
    let mut good = demo_schema();
    good.add_property(PropertyDef::new(
        "pv:Device.station",
        "pv:Device",
        "station",
        DataType::String,
    ));
    let mut require = ConstraintDef::new("pv:c_ok", ConstraintKind::Require, "pv:Device");
    require.params = vec!["station".into()];
    good.add_constraint(require);
    let mut graph = Graph::new(good.clone());
    for key in ["D1", "D2"] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("sn".into(), json!(format!("INV-{key}")));
        graph.add_entity(entity).unwrap();
    }
    let red = check_constraint_predicates(&graph, &good);
    assert_eq!(red.len(), 2, "两条实体各缺一次 ⇒ 两条: {red:?}");
    assert!(red.iter().all(|d| d.code == codes::TYPE_001));
    assert!(red
        .iter()
        .all(|d| d.message.contains("pv:c_ok") && d.message.contains("station")));
    red.iter().for_each(assert_locator);
}

// 用例 15（AC-21 语义，声明错误只报一条）：`range` 的边界不是合法数值时，
// 每条**约束**只报一条（旧版在逐实体循环里报，N 个实体 ⇒ N 条同样的 error）。
#[test]
fn constraints_range_bound_error_is_reported_once_per_constraint() {
    let mut schema = demo_schema();
    schema.add_property(PropertyDef::new(
        "pv:Device.level",
        "pv:Device",
        "level",
        DataType::Decimal,
    ));
    let mut range = ConstraintDef::new("pv:c_range", ConstraintKind::Range, "pv:Device");
    range.params = vec!["level".into(), "abc".into(), "100".into()];
    schema.add_constraint(range);

    let mut graph = Graph::new(schema.clone());
    for key in ["D1", "D2", "D3"] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("level".into(), json!(50));
        graph.add_entity(entity).unwrap();
    }

    let diagnostics = check_constraint_predicates(&graph, &schema);
    assert_eq!(
        diagnostics.len(),
        1,
        "三个实体只应看到一条「下界不是合法数值」: {diagnostics:?}"
    );
    assert_eq!(diagnostics[0].code, codes::TYPE_001);
    // subject 指向约束（声明错误），不是某个实体。
    assert_eq!(diagnostics[0].subject.as_deref(), Some("pv:c_range"));
    assert!(diagnostics[0].message.contains("下界 abc"));
    assert_locator(&diagnostics[0]);
}

// 用例 16（AC-21 语义，边界倒置）：下界 > 上界 ⇒ 一条「该约束不可满足」，
// **不再**让每个实体各出「小于下界 / 大于上界」两条互相矛盾的回声（旧版实测两条）。
#[test]
fn constraints_range_inverted_bounds_report_once() {
    let mut schema = demo_schema();
    schema.add_property(PropertyDef::new(
        "pv:Device.level",
        "pv:Device",
        "level",
        DataType::Decimal,
    ));
    let mut range = ConstraintDef::new("pv:c_range", ConstraintKind::Range, "pv:Device");
    range.params = vec!["level".into(), "100".into(), "0".into()];
    schema.add_constraint(range);

    let mut graph = Graph::new(schema.clone());
    for (key, level) in [("D1", 50), ("D2", 40)] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("level".into(), json!(level));
        graph.add_entity(entity).unwrap();
    }

    let diagnostics = check_constraint_predicates(&graph, &schema);
    assert_eq!(diagnostics.len(), 1, "倒置边界只报一条: {diagnostics:?}");
    assert_eq!(diagnostics[0].subject.as_deref(), Some("pv:c_range"));
    assert!(diagnostics[0].message.contains("下界 100"));
    assert!(diagnostics[0].message.contains("上界 0"));
    // 不许有逐实体的回声（旧版形态：「实体 X 的属性 level = 50 小于下界 100」）。
    assert!(
        !diagnostics.iter().any(|d| d.message.starts_with("实体 ")),
        "边界倒置不是实例的毛病: {diagnostics:?}"
    );
    assert_locator(&diagnostics[0]);
}

// 用例 17（AC-19/20/21 合流，合法模型 0 假报）：三条约束都**满足**的合法模型
// 必须 0 诊断。这是「能红」的对照组——只证红不证绿，判据就是单向的。
#[test]
fn constraints_predicates_are_silent_on_a_legal_model() {
    let mut schema = demo_schema();
    for (name, datatype) in [
        ("station", DataType::String),
        ("label", DataType::String),
        ("level", DataType::Decimal),
    ] {
        schema.add_property(PropertyDef::new(
            format!("pv:Device.{name}"),
            "pv:Device",
            name,
            datatype,
        ));
    }
    let mut require = ConstraintDef::new("pv:c_req", ConstraintKind::Require, "pv:Device");
    require.params = vec!["station".into()];
    schema.add_constraint(require);
    let mut unique = ConstraintDef::new("pv:c_uniq", ConstraintKind::Unique, "pv:Device");
    unique.params = vec!["label".into()];
    schema.add_constraint(unique);
    let mut range = ConstraintDef::new("pv:c_range", ConstraintKind::Range, "pv:Device");
    range.params = vec!["level".into(), "0".into(), "100".into()];
    schema.add_constraint(range);

    let mut graph = Graph::new(schema.clone());
    for (key, label, level) in [("D1", "a", 0), ("D2", "b", 100)] {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("station".into(), json!("ST-1"));
        entity.properties.insert("label".into(), json!(label));
        // 边界值（下界 0 / 上界 100）必须**包含**在内，不能把闭区间判成开区间。
        entity.properties.insert("level".into(), json!(level));
        graph.add_entity(entity).unwrap();
    }

    let diagnostics = check_constraint_predicates(&graph, &schema);
    assert!(
        diagnostics.is_empty(),
        "合法模型必须 0 诊断（require 曾在这里恒假报）: {diagnostics:?}"
    );
}
