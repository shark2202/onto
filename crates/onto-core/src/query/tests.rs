//! query 模块的用例（brief #184：新增用例 >= 10；AC-06 的口径逐条断言）。
//!
//! 夹具用「规范字节的 `model` 对象」直接构造（不依赖 `onto-lang`：`onto-core`
//! 的依赖里没有它，加 dev-dependency 会改 `Cargo.toml`——那是 LOCK 之外的
//! 共享文件，按 R1 不许自己动）。语义与 `tests/fixtures/valid/pv.onto` 对齐：
//! ST1 → D1 → A1/A2，`located_at` 声明方向是 `Device -> Station`
//! （所以第一跳必须允许逆着声明方向走，否则 AC-06 永远不命中）。

use serde_json::{json, Value};

use crate::graph::Graph;

use super::{impact_of_cardinality, parse_path, query_path, query_path_with, Filter, Op};

/// pv 的 schema（与 fixtures/valid/pv.onto 同构的最小集）。
fn pv_schema() -> Value {
    json!({
        "default_namespace": "pv",
        "namespaces": [
            {"id": "pv", "prefix": "pv", "iri_base": "https://example.com/pv/"}
        ],
        "types": [
            {"id": "pv:Station", "name": "Station", "kind": "entity"},
            {"id": "pv:Device", "name": "Device", "kind": "entity"},
            {"id": "pv:Alarm", "name": "Alarm", "kind": "entity"}
        ],
        "properties": [
            {"id": "pv:Station.code", "owner_type": "pv:Station", "name": "code", "datatype": "string", "required": true, "unique": true},
            {"id": "pv:Device.sn", "owner_type": "pv:Device", "name": "sn", "datatype": "string", "required": true, "unique": true},
            {"id": "pv:Device.kind", "owner_type": "pv:Device", "name": "kind", "datatype": "string"},
            {"id": "pv:Device.capacity", "owner_type": "pv:Device", "name": "capacity", "datatype": "decimal", "unit": "kW"},
            {"id": "pv:Alarm.code", "owner_type": "pv:Alarm", "name": "code", "datatype": "string", "required": true, "unique": true},
            {"id": "pv:Alarm.level", "owner_type": "pv:Alarm", "name": "level", "datatype": "int"},
            {"id": "pv:Alarm.message", "owner_type": "pv:Alarm", "name": "message", "datatype": "string"}
        ],
        "relations": [
            {"id": "pv:located_at", "name": "located_at", "from": "pv:Device", "to": "pv:Station",
             "src_card": "1..1", "dst_card": "0..*", "acyclic": false},
            {"id": "pv:raises", "name": "raises", "from": "pv:Device", "to": "pv:Alarm",
             "src_card": "0..*", "dst_card": "0..*", "acyclic": false}
        ],
        "constraints": []
    })
}

fn pv_entities() -> Vec<Value> {
    vec![
        json!({"id": "pv:Station/ST1", "type": "Station", "key": "ST1",
               "properties": {"code": "ST-001", "name": "海翼光伏", "province": "福建"}}),
        json!({"id": "pv:Device/D1", "type": "Device", "key": "D1",
               "properties": {"sn": "INV-001", "kind": "pv:DeviceKind/INVERTER", "capacity": 100.0}}),
        json!({"id": "pv:Alarm/A1", "type": "Alarm", "key": "A1",
               "properties": {"code": "AL-001", "level": 2, "message": "直流过压"}}),
        json!({"id": "pv:Alarm/A2", "type": "Alarm", "key": "A2",
               "properties": {"code": "AL-002", "level": 3, "message": "通讯中断"}}),
    ]
}

fn pv_relations() -> Vec<Value> {
    vec![
        json!({"id": "pv:located_at/1", "type": "located_at",
               "from": "pv:Device/D1", "to": "pv:Station/ST1"}),
        json!({"id": "pv:raises/1", "type": "raises",
               "from": "pv:Device/D1", "to": "pv:Alarm/A1"}),
        json!({"id": "pv:raises/2", "type": "raises",
               "from": "pv:Device/D1", "to": "pv:Alarm/A2"}),
    ]
}

fn pv_assertions() -> Vec<Value> {
    vec![
        json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0,
               "status": "verified", "evidence_refs": ["ev:1"]}),
        json!({"subject": "pv:Alarm/A1", "predicate": "level", "value": 2}),
    ]
}

/// 构造 pv 图，但关系实例标识与目标标识**反序**（遍历序 ≠ 结果序）。
fn pv_with_inverted_relation_ids() -> Graph {
    Graph::from_canonical_value(&json!({
        "schema": pv_schema(),
        "entities": pv_entities(),
        "relations": [
            json!({"id": "pv:located_at/1", "type": "located_at",
                   "from": "pv:Device/D1", "to": "pv:Station/ST1"}),
            // raises/1 → A2、raises/2 → A1：按关系 ID 遍历出来的顺序与按目标 ID 排序相反。
            json!({"id": "pv:raises/1", "type": "raises",
                   "from": "pv:Device/D1", "to": "pv:Alarm/A2"}),
            json!({"id": "pv:raises/2", "type": "raises",
                   "from": "pv:Device/D1", "to": "pv:Alarm/A1"}),
        ],
        "assertions": pv_assertions(),
    }))
    .expect("夹具必须是合法 model")
}

/// 构造 pv 图；`reversed = true` 时把三个数组倒序（验证顺序无关）。
fn pv(reversed: bool) -> Graph {
    let (mut entities, mut relations, mut assertions) =
        (pv_entities(), pv_relations(), pv_assertions());
    if reversed {
        entities.reverse();
        relations.reverse();
        assertions.reverse();
    }
    Graph::from_canonical_value(&json!({
        "schema": pv_schema(),
        "entities": entities,
        "relations": relations,
        "assertions": assertions,
    }))
    .expect("夹具必须是合法 model")
}

// ---------------------------------------------------------------------------
// 用例 1：AC-06 —— 每行三类实体标识、按 ID 排序
// ---------------------------------------------------------------------------
#[test]
fn path_query_ac06_returns_three_columns_sorted() {
    let graph = pv(false);
    let result = query_path(&graph, "Station -> Device -> Alarm").unwrap();

    assert_eq!(result.columns, vec!["Station", "Device", "Alarm"]);
    assert_eq!(result.row_count(), 2, "{:?}", result.rows);

    // 按 ID 排序：A1 在 A2 之前。
    assert_eq!(
        result.rows[0].cells,
        vec!["pv:Station/ST1", "pv:Device/D1", "pv:Alarm/A1"]
    );
    assert_eq!(
        result.rows[1].cells,
        vec!["pv:Station/ST1", "pv:Device/D1", "pv:Alarm/A2"]
    );

    // 行形态就是 03 §5.4 的对象：段名 → 稳定标识（外加 relations 列）。
    let row = result.to_json();
    assert_eq!(row["total"], json!(2));
    assert_eq!(row["rows"][0]["Station"], "pv:Station/ST1");
    assert_eq!(row["rows"][0]["Device"], "pv:Device/D1");
    assert_eq!(row["rows"][0]["Alarm"], "pv:Alarm/A1");
}

// ---------------------------------------------------------------------------
// 用例 2：确定性 —— 两次运行字节相同；插入顺序不影响结果（R5）
// ---------------------------------------------------------------------------
#[test]
fn path_query_bytes_are_deterministic() {
    let graph = pv(false);
    let first = query_path(&graph, "Station -> Device -> Alarm").unwrap();
    let second = query_path(&graph, "Station -> Device -> Alarm").unwrap();
    assert_eq!(
        first.to_json_bytes().unwrap(),
        second.to_json_bytes().unwrap(),
        "同一输入两次运行必须字节相同"
    );

    // 声明顺序倒过来：`BTreeMap` 决定顺序 ⇒ 字节仍相同。
    let reversed = pv(true);
    let third = query_path(&reversed, "Station -> Device -> Alarm").unwrap();
    assert_eq!(first.to_json_bytes().unwrap(), third.to_json_bytes().unwrap());
}

// ---------------------------------------------------------------------------
// 用例 2b：排序真的由 ID 决定，而不是「遍历顺序碰巧是对的」
// （夹具故意让关系 ID 序与目标 ID 序相反：按关系 ID 遍历先出 A2，排序后必须先出 A1）
// ---------------------------------------------------------------------------
#[test]
fn path_query_sorts_by_id_not_by_traversal_order() {
    let graph = pv_with_inverted_relation_ids();
    let result = query_path(&graph, "Station -> Device -> Alarm").unwrap();
    let alarms: Vec<&str> = result
        .rows
        .iter()
        .map(|row| row.cells.last().map(String::as_str).unwrap_or_default())
        .collect();
    assert_eq!(alarms, vec!["pv:Alarm/A1", "pv:Alarm/A2"], "{:?}", result.rows);
    // 关系回溯跟着行走（不是把关系 ID 也排序后再贴回去）。
    assert_eq!(result.rows[0].relations, vec!["pv:located_at/1", "pv:raises/2"]);
    assert_eq!(result.rows[1].relations, vec!["pv:located_at/1", "pv:raises/1"]);
}

// ---------------------------------------------------------------------------
// 用例 3：关系可回溯 —— 每行带逐跳关系标识，且都能在图里找到
// ---------------------------------------------------------------------------
#[test]
fn path_query_relations_are_traceable() {
    let graph = pv(false);
    let result = query_path(&graph, "Station -> Device -> Alarm").unwrap();
    for row in &result.rows {
        assert_eq!(
            row.relations.len(),
            result.columns.len() - 1,
            "逐跳关系数 = 段数 - 1"
        );
        for relation_id in &row.relations {
            assert!(
                graph.relation(relation_id).is_some(),
                "关系 {relation_id} 必须真实存在于图里"
            );
        }
    }
    // 第一跳逆着 located_at 的声明方向（Device -> Station），第二跳顺着 raises。
    assert_eq!(result.rows[0].relations, vec!["pv:located_at/1", "pv:raises/1"]);
    let json_row = &result.to_json()["rows"][0];
    assert_eq!(json_row["relations"], json!(["pv:located_at/1", "pv:raises/1"]));
}

// ---------------------------------------------------------------------------
// 用例 4：语法错报 ONTO-QUERY-001（不静默返回空结果）
// ---------------------------------------------------------------------------
#[test]
fn path_query_rejects_bad_syntax() {
    for bad in [
        "",
        "   ",
        "Station ->",
        "-> Device",
        "Station Device",
        "Station[] -> Device",
        "Station[X -> Device",
        "Station -> Device] -> Alarm",
    ] {
        let err = parse_path(bad).expect_err(&format!("`{bad}` 必须报错"));
        assert_eq!(err.code, crate::api::codes::QUERY_001, "`{bad}`");
        assert!(err.is_error());
        assert!(err.hint.is_some(), "`{bad}` 必须给修复方向");
    }
}

// ---------------------------------------------------------------------------
// 用例 5：未声明类型 / 重复列名 / 别名
// ---------------------------------------------------------------------------
#[test]
fn path_query_rejects_unknown_type_and_duplicate_columns() {
    let graph = pv(false);

    let err = query_path(&graph, "Station -> Nope").unwrap_err();
    assert_eq!(err.code, crate::api::codes::QUERY_001);
    assert!(err.message.contains("Nope"));

    // 同名段会在 JSON 行里互相覆盖 ⇒ 必须报错，不静默丢一列。
    let err = query_path(&graph, "Device -> Device").unwrap_err();
    assert_eq!(err.code, crate::api::codes::QUERY_001);

    // 保留列名 `relations` 同样不许占用。
    let err = parse_path("Station[relations] -> Device").unwrap_err();
    assert_eq!(err.code, crate::api::codes::QUERY_001);

    // 别名可用，列名取别名。
    let result = query_path(&graph, "Station[S] -> Device[D] -> Alarm").unwrap();
    assert_eq!(result.columns, vec!["S", "D", "Alarm"]);
    assert_eq!(result.row_count(), 2);
    assert_eq!(parse_path("Station[S] -> Device[D] -> Alarm").unwrap().as_text(),
               "Station[S] -> Device[D] -> Alarm");
}

// ---------------------------------------------------------------------------
// 用例 6：超上限报 ONTO-LIMIT-001，不返回部分结果
// ---------------------------------------------------------------------------
#[test]
fn path_query_limit_is_limit_001() {
    let graph = pv(false);
    let path = parse_path("Station -> Device -> Alarm").unwrap();

    let err = query_path_with(&graph, &path, &[], 1).unwrap_err();
    assert_eq!(err.code, crate::api::codes::LIMIT_001, "{err:?}");
    assert!(err.hint.is_some());

    let ok = query_path_with(&graph, &path, &[], 2).unwrap();
    assert_eq!(ok.row_count(), 2);
}

// ---------------------------------------------------------------------------
// 用例 7：过滤器 8 个运算符 + 报错口径（02 §8.1）
// ---------------------------------------------------------------------------
#[test]
fn filter_operators() {
    let graph = pv(false);
    let device = graph.entity("pv:Device/D1").unwrap();
    let alarm = graph.entity("pv:Alarm/A1").unwrap();

    // 枚举短名命中限定名（02 §8.1 的示例写法）。
    let filter = Filter::parse("Device.kind=INVERTER").unwrap();
    assert_eq!(filter.op, Op::Eq);
    assert!(filter.matches(device).unwrap());
    assert!(!Filter::parse("Device.kind=METER").unwrap().matches(device).unwrap());

    // 数值比较（`100` 命中 `100.0`）。
    assert!(Filter::parse("Device.capacity>=100").unwrap().matches(device).unwrap());
    assert!(!Filter::parse("Device.capacity>100").unwrap().matches(device).unwrap());
    assert!(Filter::parse("Device.capacity=100").unwrap().matches(device).unwrap());

    // in / contains / !=
    assert!(Filter::parse("Alarm.level in (2,3)").unwrap().matches(alarm).unwrap());
    assert!(!Filter::parse("Alarm.level in (3)").unwrap().matches(alarm).unwrap());
    assert!(Filter::parse("Alarm.message contains 过压").unwrap().matches(alarm).unwrap());
    assert!(!Filter::parse("Alarm.message contains 无关").unwrap().matches(alarm).unwrap());
    assert!(!Filter::parse("Alarm.level!=2").unwrap().matches(alarm).unwrap());

    // 闭世界：没有这个属性 ⇒ 不匹配（含 `!=`，不把「未知」算进结果）。
    assert!(!Filter::parse("Device.nope=1").unwrap().matches(device).unwrap());
    assert!(!Filter::parse("Device.nope!=1").unwrap().matches(device).unwrap());

    // 语法错 / 用非数值比较 ⇒ ONTO-QUERY-001，不静默判假。
    for bad in ["", "Device", "Device.kind", "Device.kind==", "Device.capacity>=x",
                "Alarm.level in ()", "Alarm.level in 2,3", "=x", "Device.kind nx 1"] {
        assert_eq!(
            Filter::parse(bad).unwrap_err().code,
            crate::api::codes::QUERY_001,
            "`{bad}` 必须报错"
        );
    }
    let err = Filter::parse("Alarm.message>=1")
        .unwrap()
        .matches(alarm)
        .unwrap_err();
    assert_eq!(err.code, crate::api::codes::QUERY_001);
    assert_eq!(err.subject.as_deref(), Some("pv:Alarm/A1"));
}

// ---------------------------------------------------------------------------
// 用例 8：过滤器绑定到段（别名优先）；绑不上就是拼错，报错
// ---------------------------------------------------------------------------
#[test]
fn query_applies_filters_and_rejects_unbound_subject() {
    let graph = pv(false);
    let path = parse_path("Station -> Device -> Alarm").unwrap();

    let filters = vec![Filter::parse("Alarm.level=3").unwrap()];
    let result = query_path_with(&graph, &path, &filters, super::DEFAULT_LIMIT).unwrap();
    assert_eq!(result.row_count(), 1);
    assert_eq!(result.rows[0].cells.last().unwrap(), "pv:Alarm/A2");

    // 绑到别名。
    let aliased = parse_path("Station -> Device -> Alarm[X]").unwrap();
    let result = query_path_with(
        &graph,
        &aliased,
        &[Filter::parse("X.level=2").unwrap()],
        super::DEFAULT_LIMIT,
    )
    .unwrap();
    assert_eq!(result.columns, vec!["Station", "Device", "X"]);
    assert_eq!(result.row_count(), 1);

    // 主体不在路径里 ⇒ 报错（否则过滤条件被静默无视，行数骗人）。
    let err = query_path_with(
        &graph,
        &path,
        &[Filter::parse("Contract.kind=lease").unwrap()],
        super::DEFAULT_LIMIT,
    )
    .unwrap_err();
    assert_eq!(err.code, crate::api::codes::QUERY_001);
    assert!(err.message.contains("Contract"));
}

// ---------------------------------------------------------------------------
// 用例 9：影响分析 —— 列的出受影响类型/关系/断言，并给出违规
// ---------------------------------------------------------------------------
#[test]
fn impact_of_cardinality_lists_affected_and_violations() {
    let graph = pv(false);
    let report = impact_of_cardinality(&graph, "raises", Some("1..1"), None).unwrap();

    assert_eq!(report.relation, "pv:raises");
    assert_eq!(report.base_src, "0..*");
    assert_eq!(report.new_src, "1..1");
    assert_eq!(report.new_dst, "0..*");

    assert_eq!(report.affected_types, vec!["pv:Alarm", "pv:Device"]);
    assert_eq!(
        report.affected_relations,
        vec!["pv:located_at", "pv:raises"]
    );
    assert_eq!(
        report.affected_entities,
        vec!["pv:Alarm/A1", "pv:Alarm/A2", "pv:Device/D1"]
    );

    // 受影响实体上的断言都在（A1.level 与 D1.capacity），按 subject 升序。
    assert_eq!(report.affected_assertions.len(), 2);
    assert_eq!(report.affected_assertions[0].subject, "pv:Alarm/A1");
    assert_eq!(report.affected_assertions[1].subject, "pv:Device/D1");
    assert_eq!(report.affected_assertions[1].predicate, "capacity");

    // D1 有 2 条 raises 实例，src 收紧到 1..1 必然违规，且是内核同一批 CARD-001。
    assert!(report.breaking);
    assert!(!report.violations.is_empty());
    assert!(report
        .violations
        .iter()
        .all(|d| d.code == crate::api::codes::CARD_001));
    assert!(report
        .violations
        .iter()
        .any(|d| d.subject.as_deref() == Some("pv:Device/D1")));
    assert_eq!(report.diagnostics(), report.violations.clone());

    // 报告里三方值都有（不靠解析话术）。
    let json = report.to_json();
    assert_eq!(json["base"]["src"], "0..*");
    assert_eq!(json["new"]["src"], "1..1");
    assert_eq!(json["breaking"], json!(true));
    assert_eq!(json["violations"].as_array().unwrap().len(), report.violations.len());
}

// ---------------------------------------------------------------------------
// 用例 10：不破坏的改动 —— affected 照样列，violations 为空
// ---------------------------------------------------------------------------
#[test]
fn impact_of_cardinality_can_be_non_breaking() {
    let graph = pv(false);
    // dst 0..* → 1..1：每个 Alarm 只有 1 条 raises 入边，不违规。
    let report = impact_of_cardinality(&graph, "pv:raises", None, Some("1..1")).unwrap();
    assert_eq!(report.new_src, "0..*");
    assert_eq!(report.new_dst, "1..1");
    assert!(!report.breaking, "{:?}", report.violations);
    assert!(report.violations.is_empty());
    assert_eq!(report.affected_entities.len(), 3, "受影响集合与是否违规无关");
}

// ---------------------------------------------------------------------------
// 用例 11：影响分析的入参校验（不猜、不返回空报告冒充结论）
// ---------------------------------------------------------------------------
#[test]
fn impact_of_cardinality_rejects_bad_input() {
    let graph = pv(false);

    let err = impact_of_cardinality(&graph, "nope", Some("1..1"), None).unwrap_err();
    assert_eq!(err.code, crate::api::codes::QUERY_001);

    let err = impact_of_cardinality(&graph, "raises", None, None).unwrap_err();
    assert_eq!(err.code, crate::api::codes::QUERY_001);

    let err = impact_of_cardinality(&graph, "raises", Some("2..1"), None).unwrap_err();
    assert_eq!(err.code, crate::api::codes::QUERY_001);
    assert!(err.hint.is_some());
}

// ---------------------------------------------------------------------------
// 用例 12：影响分析报告确定性
// ---------------------------------------------------------------------------
#[test]
fn impact_report_bytes_are_deterministic() {
    let first = impact_of_cardinality(&pv(false), "raises", Some("1..1"), None).unwrap();
    let second = impact_of_cardinality(&pv(true), "raises", Some("1..1"), None).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        first.to_json_bytes().unwrap(),
        second.to_json_bytes().unwrap()
    );
}
