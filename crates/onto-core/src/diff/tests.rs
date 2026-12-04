//! diff 与三方合并的用例（brief #184：AC-10 的口径逐条断言）。
//!
//! 夹具用「规范字节的 `model` 对象」直接构造（`onto-core` 的依赖里没有 `onto-lang`，
//! 加 dev-dependency 要改共享 `Cargo.toml`，按 R1 不许自己动）。语义与
//! `tests/fixtures/merge/{base,ours,theirs}.onto` 对齐：两侧改同一个 `D1.capacity`
//! 就是冲突；改不同主体（`ST2` 新增 / `A1.level`）就自动合并。

use serde_json::{json, Value};

use crate::api::{codes, ModelView};
use crate::graph::Graph;

use super::{diff, diff_is_empty, merge3, ChangeKind, Group};

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

fn schema() -> Value {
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
            {"id": "pv:Station.name", "owner_type": "pv:Station", "name": "name", "datatype": "string"},
            {"id": "pv:Device.sn", "owner_type": "pv:Device", "name": "sn", "datatype": "string", "required": true, "unique": true},
            {"id": "pv:Device.capacity", "owner_type": "pv:Device", "name": "capacity", "datatype": "decimal"},
            {"id": "pv:Alarm.code", "owner_type": "pv:Alarm", "name": "code", "datatype": "string", "required": true, "unique": true},
            {"id": "pv:Alarm.level", "owner_type": "pv:Alarm", "name": "level", "datatype": "int"}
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

fn station(key: &str, code: &str, name: &str) -> Value {
    json!({"id": format!("pv:Station/{key}"), "type": "Station", "key": key,
           "properties": {"code": code, "name": name}})
}

fn device(key: &str, sn: &str, station: &str, capacity: f64) -> Value {
    json!({"id": format!("pv:Device/{key}"), "type": "Device", "key": key,
           "properties": {"sn": sn, "capacity": capacity, "station": station}})
}

fn alarm(key: &str, code: &str, level: i64) -> Value {
    json!({"id": format!("pv:Alarm/{key}"), "type": "Alarm", "key": key,
           "properties": {"code": code, "level": level}})
}

fn located_at(id: &str, device: &str, station: &str) -> Value {
    json!({"id": id, "type": "located_at", "from": device, "to": station})
}

fn raises(id: &str, device: &str, alarm: &str) -> Value {
    json!({"id": id, "type": "raises", "from": device, "to": alarm})
}

fn graph_of(
    schema: Value,
    entities: Vec<Value>,
    relations: Vec<Value>,
    assertions: Vec<Value>,
) -> Graph {
    Graph::from_canonical_value(&json!({
        "schema": schema,
        "entities": entities,
        "relations": relations,
        "assertions": assertions,
    }))
    .expect("夹具必须是合法 model")
}

/// AC-10 的 base。
fn base() -> Graph {
    graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 2),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    )
}

/// AC-10 的 ours：`D1.capacity=120.0` + 新增 `ST2`。
fn ours() -> Graph {
    graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 120.0),
            alarm("A1", "AL-001", 2),
            station("ST2", "ST-002", "鹭岛储能"),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    )
}

/// AC-10 的 theirs：`D1.capacity=150.0` + `A1.level=3`。
fn theirs() -> Graph {
    graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 150.0),
            alarm("A1", "AL-001", 3),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    )
}

fn find<'a>(
    changes: &'a [super::RecordChange],
    group: Group,
    id: &str,
) -> Vec<&'a super::RecordChange> {
    changes
        .iter()
        .filter(|change| change.group == group && change.id == id)
        .collect()
}

// ---------------------------------------------------------------------------
// 用例 1：同一模型差异为空（AC-07 / AC-10 的「差异报告为空」）
// ---------------------------------------------------------------------------
#[test]
fn diff_identical_models_is_empty() {
    let graph = base();
    assert!(diff(&graph, &graph).is_empty());
    assert!(diff_is_empty(&graph, &graph));

    // 从规范字节回读（span 丢失/变化）后仍然为空：位置不是内容。
    let restored = Graph::from_canonical_bytes(&graph.to_canonical_bytes().unwrap()).unwrap();
    assert!(diff(&graph, &restored).is_empty(), "{:?}", diff(&graph, &restored));

    let empty = diff(&graph, &graph);
    assert_eq!(empty.counts(), (0, 0, 0));
    assert_eq!(empty.to_json()["summary"]["modified"], json!(0));
    assert_eq!(empty.to_json_bytes().unwrap(), br#"{"changes":[],"summary":{"added":0,"modified":0,"removed":0}}"#.to_vec());
}

// ---------------------------------------------------------------------------
// 用例 2：增删改按稳定 ID 列出，属性级修改带字段/旧值/新值
// ---------------------------------------------------------------------------
#[test]
fn diff_lists_added_and_modified_by_stable_id() {
    let changes = diff(&base(), &ours());

    assert_eq!(changes.counts(), (1, 0, 1), "{:?}", changes.changes);

    let modified = find(&changes.changes, Group::Entity, "pv:Device/D1");
    assert_eq!(modified.len(), 1);
    assert_eq!(modified[0].kind, ChangeKind::Modified);
    assert_eq!(
        modified[0].fields,
        vec![super::FieldChange {
            field: "properties.capacity".to_owned(),
            base: json!(100.0),
            target: json!(120.0),
        }]
    );

    let added = find(&changes.changes, Group::Entity, "pv:Station/ST2");
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].kind, ChangeKind::Added);

    // 反向比较：新增变删除。
    let reversed = diff(&ours(), &base());
    assert_eq!(reversed.counts(), (0, 1, 1));
    assert_eq!(
        find(&reversed.changes, Group::Entity, "pv:Station/ST2")[0].kind,
        ChangeKind::Removed
    );
}

// ---------------------------------------------------------------------------
// 用例 3：关系实例与断言的增删也按稳定 ID 列出
// ---------------------------------------------------------------------------
#[test]
fn diff_lists_relation_and_assertion_changes() {
    let target = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 2),
        ],
        // 少了 raises/1，多了 raises/2。
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/2", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![
            json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0}),
            json!({"subject": "pv:Device/D1", "predicate": "sn", "value": "INV-001"}),
        ],
    );
    let changes = diff(&base(), &target);

    let removed = find(&changes.changes, Group::Relation, "pv:raises/1");
    assert_eq!(removed.len(), 1, "{:?}", changes.changes);
    assert_eq!(removed[0].kind, ChangeKind::Removed);

    let added_relation = find(&changes.changes, Group::Relation, "pv:raises/2");
    assert_eq!(added_relation[0].kind, ChangeKind::Added);

    // 断言的身份 = 主体 + 谓词 + 值；这条是新断言。
    let added_assertion = changes
        .changes
        .iter()
        .filter(|c| c.group == Group::Assertion && c.kind == ChangeKind::Added)
        .count();
    assert_eq!(added_assertion, 1);
    assert_eq!(changes.counts(), (2, 1, 0));
}

// ---------------------------------------------------------------------------
// 用例 4：schema 修改（类型标签、关系基数）同样按 ID + 字段列出
// ---------------------------------------------------------------------------
#[test]
fn diff_lists_schema_changes() {
    let mut changed_schema = schema();
    changed_schema["types"][0]["label"] = json!("站");
    changed_schema["relations"][0]["src_card"] = json!("0..1");

    let target = graph_of(
        changed_schema,
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 2),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );
    let changes = diff(&base(), &target);
    assert_eq!(changes.counts(), (0, 0, 2), "{:?}", changes.changes);

    let type_change = find(&changes.changes, Group::Type, "pv:Station");
    assert_eq!(type_change.len(), 1);
    assert_eq!(type_change[0].kind, ChangeKind::Modified);
    assert_eq!(
        type_change[0].fields,
        vec![super::FieldChange {
            field: "label".to_owned(),
            base: Value::Null,
            target: json!("站"),
        }]
    );

    let relation_change = find(&changes.changes, Group::RelationDef, "pv:located_at");
    assert_eq!(relation_change.len(), 1);
    assert_eq!(
        relation_change[0].fields,
        vec![super::FieldChange {
            field: "src_card".to_owned(),
            base: json!("1..1"),
            target: json!("0..1"),
        }]
    );
}

// ---------------------------------------------------------------------------
// 用例 5：断言改值 = 删除 + 新增（身份含值，见模块文档）
// ---------------------------------------------------------------------------
#[test]
fn diff_assertion_value_change_is_remove_plus_add() {
    let target = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 2),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 120.0})],
    );
    let changes = diff(&base(), &target);
    assert_eq!(changes.counts(), (1, 1, 0), "{:?}", changes.changes);
    for change in &changes.changes {
        assert_eq!(change.group, Group::Assertion);
        assert!(change.id.starts_with("pv:Device/D1\u{1}capacity\u{1}"));
    }
}

// ---------------------------------------------------------------------------
// 用例 6：排序与确定性（组序 + ID；两次字节相同）
// ---------------------------------------------------------------------------
#[test]
fn diff_is_sorted_and_deterministic() {
    let changes = diff(&base(), &ours());
    let keys: Vec<(Group, &str)> = changes
        .changes
        .iter()
        .map(|change| (change.group, change.id.as_str()))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted, "差异必须按（组序、ID）排序");

    let again = diff(&base(), &ours());
    assert_eq!(changes, again);
    assert_eq!(
        changes.to_json_bytes().unwrap(),
        again.to_json_bytes().unwrap()
    );
    assert_eq!(changes.to_json()["changes"].as_array().unwrap().len(), 2);
}

// ---------------------------------------------------------------------------
// 用例 7：AC-10 —— 不同主体的修改自动合并
// ---------------------------------------------------------------------------
#[test]
fn merge_nonconflicting_sides_merges_cleanly() {
    // ours 改 capacity 并新增 ST2；theirs 只改 A1.level（不碰 capacity）。
    let ours = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 120.0),
            alarm("A1", "AL-001", 2),
            station("ST2", "ST-002", "鹭岛储能"),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );
    let theirs = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 3),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );

    let outcome = merge3(&base(), &ours, &theirs).unwrap();
    assert!(!outcome.has_conflicts(), "{:?}", outcome.conflicts);
    let merged = outcome.merged.clone().expect("无冲突时必须产出合并结果");

    assert_eq!(
        merged.entity("pv:Device/D1").unwrap().properties["capacity"],
        json!(120.0),
        "ours 的改动保留"
    );
    assert_eq!(
        merged.entity("pv:Alarm/A1").unwrap().properties["level"],
        json!(3),
        "theirs 的改动保留"
    );
    assert!(merged.entity("pv:Station/ST2").is_some(), "ours 新增保留");
    assert_eq!(merged.relation_count(), 2);

    // 合并结果是派生文件：位置不假装知道（见模块文档取舍 1）。
    assert!(merged.entity("pv:Device/D1").unwrap().span.is_none());
    // 且能直接落盘（规范字节可被快照容器接受）。
    let bytes = outcome.merged_canonical_bytes().unwrap().unwrap();
    Graph::from_canonical_bytes(&bytes).unwrap();
}

// ---------------------------------------------------------------------------
// 用例 8：AC-10 —— 同字段不同值 = ONTO-CONFLICT-001，三方值明确
// ---------------------------------------------------------------------------
#[test]
fn merge_same_field_conflict_reports_conflict_001() {
    let outcome = merge3(&base(), &ours(), &theirs()).unwrap();
    assert!(outcome.has_conflicts());
    assert!(outcome.merged.is_none(), "有冲突时不得产出合并结果");
    assert_eq!(outcome.conflicts.len(), 1, "{:?}", outcome.conflicts);

    let conflict = &outcome.conflicts[0];
    assert_eq!(conflict.group, Group::Entity);
    assert_eq!(conflict.id, "pv:Device/D1");
    assert_eq!(conflict.field, "properties.capacity");
    assert_eq!(conflict.base, json!(100.0));
    assert_eq!(conflict.ours, json!(120.0));
    assert_eq!(conflict.theirs, json!(150.0));

    // 结构化形态（判据读这个）。
    let json = outcome.conflicts_json();
    assert_eq!(json["clean"], json!(false));
    assert_eq!(json["conflicts"][0]["code"], codes::CONFLICT_001);
    assert_eq!(json["conflicts"][0]["subject_or_id"], Value::Null); // 键不存在 ⇒ null
    assert_eq!(json["conflicts"][0]["id"], "pv:Device/D1");
    assert_eq!(json["conflicts"][0]["base"], json!(100.0));
    assert_eq!(json["conflicts"][0]["ours"], json!(120.0));
    assert_eq!(json["conflicts"][0]["theirs"], json!(150.0));
    // 机读位置（03 §2.2 未规定，brief #230 要求）：组 + 稳定 ID + 字段。
    assert_eq!(
        json["conflicts"][0]["path"],
        "entity:pv:Device/D1/properties.capacity"
    );

    // 诊断形态：码 + subject + 机读尾缀（三方值可机读）。
    let diagnostics = outcome.diagnostics();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, codes::CONFLICT_001);
    assert_eq!(diagnostics[0].subject.as_deref(), Some("pv:Device/D1"));
    assert!(diagnostics[0].severity == crate::api::Severity::Error);
    assert!(
        diagnostics[0].message.ends_with(
            " | field=properties.capacity base=100.0 ours=120.0 theirs=150.0"
        ),
        "{}",
        diagnostics[0].message
    );
    assert!(diagnostics[0]
        .hint
        .as_deref()
        .is_some_and(|hint| hint.contains("不自动选择赢家")));
}

// ---------------------------------------------------------------------------
// 用例 8b：AC-10 —— 冲突对象的四字段齐（path/base/ours/theirs 均非空、可机读）
// ---------------------------------------------------------------------------
#[test]
fn merge_conflict_object_carries_path_and_three_values() {
    // (1) 字段级冲突（AC-10 的 fixtures/merge/{base,ours,theirs} 形态）：
    //     path 必须是非空字符串（位置机读）；base/ours/theirs 必须真给值（非缺键、非 null）。
    //     值的 JSON 类型跟随模型本身（字符串属性 ⇒ 字符串；数值属性 ⇒ 数值），
    //     本模块不把数值类型化成文本，否则下游就不能按类型比较了。
    let out = merge3(&base(), &ours(), &theirs()).unwrap();
    let json = out.conflicts_json();
    let item = &json["conflicts"][0];
    let path = item["path"]
        .as_str()
        .unwrap_or_else(|| panic!("conflicts[0].path 必须是非空字符串：{item}"));
    assert!(!path.trim().is_empty(), "conflicts[0].path 不得为空：{item}");
    for key in ["base", "ours", "theirs"] {
        assert!(
            item.get(key).is_some_and(|value| !value.is_null()),
            "conflicts[0].{key} 必须真给值（不得缺键/空）：{item}"
        );
    }
    assert_eq!(item["base"], json!(100.0));
    assert_eq!(item["ours"], json!(120.0));
    assert_eq!(item["theirs"], json!(150.0));
    assert_eq!(item["path"], "entity:pv:Device/D1/properties.capacity");

    // (2) 记录级冲突（删/改交叉，field 为空）：path 仍非空，且不带 `/<字段>`。
    let ours_side = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
        ],
        vec![located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1")],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );
    let theirs_side = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 3),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );
    let out = merge3(&base(), &ours_side, &theirs_side).unwrap();
    let json = out.conflicts_json();
    let record_level = json["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|conflict| conflict["id"] == "pv:Alarm/A1")
        .expect("删/改交叉必须报 pv:Alarm/A1 的冲突");
    assert_eq!(record_level["field"], "");
    assert_eq!(record_level["path"], "entity:pv:Alarm/A1");

    // (3) 每条冲突的 path 唯一（path 是位置，不是种类）：重复即说明两处冲突无法区分。
    let paths: Vec<String> = out
        .conflicts
        .iter()
        .map(|conflict| conflict.path())
        .collect();
    let mut sorted = paths.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), paths.len(), "冲突 path 必须两两不同：{paths:?}");

    // (4) 确定性：同一个 merge3 跑两次，冲突 JSON 逐字节相同。
    let again = merge3(&base(), &ours_side, &theirs_side).unwrap();
    assert_eq!(
        serde_json::to_string(&json).unwrap(),
        serde_json::to_string(&again.conflicts_json()).unwrap()
    );
}

// ---------------------------------------------------------------------------
// 用例 9：两侧改成同一个值 = 无冲突（不是冲突，也不是「抽签」）
// ---------------------------------------------------------------------------
#[test]
fn merge_equal_change_is_clean() {
    let mut both_schema = schema();
    both_schema["relations"][0]["dst_card"] = json!("1..*");
    let side = |capacity: f64| {
        graph_of(
            both_schema.clone(),
            vec![
                station("ST1", "ST-001", "海翼光伏"),
                device("D1", "INV-001", "pv:Station/ST1", capacity),
                alarm("A1", "AL-001", 2),
            ],
            vec![
                located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
                raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
            ],
            vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
        )
    };
    let mut base_schema = schema();
    base_schema["relations"][0]["dst_card"] = json!("1..*");
    let base = graph_of(
        base_schema,
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 2),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );

    let outcome = merge3(&base, &side(120.0), &side(120.0)).unwrap();
    assert!(!outcome.has_conflicts(), "{:?}", outcome.conflicts);
    assert_eq!(
        outcome
            .merged
            .unwrap()
            .entity("pv:Device/D1")
            .unwrap()
            .properties["capacity"],
        json!(120.0)
    );
}

// ---------------------------------------------------------------------------
// 用例 10：一侧删、一侧改 = 冲突（删/改交叉不许静默选一侧）
// ---------------------------------------------------------------------------
#[test]
fn merge_delete_modify_is_conflict() {
    // ours 删掉 A1 与它的 raises 边；theirs 把 A1.level 改成 3。
    let ours = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
        ],
        vec![located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1")],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );
    let theirs = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 3),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );

    let outcome = merge3(&base(), &ours, &theirs).unwrap();
    assert!(outcome.has_conflicts());
    assert!(outcome.merged.is_none());
    let a1 = find_conflicts(&outcome, Group::Entity, "pv:Alarm/A1");
    assert_eq!(a1.len(), 1, "{:?}", outcome.conflicts);
    assert_eq!(a1[0].field, "", "删/改交叉是整条记录级冲突");
    assert_eq!(a1[0].ours, Value::Null);
    assert_eq!(a1[0].theirs["properties"]["level"], json!(3));
}

// ---------------------------------------------------------------------------
// 用例 11：两侧都删 = 干净删除
// ---------------------------------------------------------------------------
#[test]
fn merge_both_delete_is_clean() {
    let without_a1 = || {
        graph_of(
            schema(),
            vec![
                station("ST1", "ST-001", "海翼光伏"),
                device("D1", "INV-001", "pv:Station/ST1", 100.0),
            ],
            vec![located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1")],
            vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
        )
    };
    let outcome = merge3(&base(), &without_a1(), &without_a1()).unwrap();
    assert!(!outcome.has_conflicts(), "{:?}", outcome.conflicts);
    let merged = outcome.merged.unwrap();
    assert!(merged.entity("pv:Alarm/A1").is_none());
    assert_eq!(merged.relation_count(), 1);
}

// ---------------------------------------------------------------------------
// 用例 12：schema 破坏性修改 × 实例修改 = 冲突（02 §7.3 最后一条）
// ---------------------------------------------------------------------------
#[test]
fn merge_destructive_schema_change_is_conflict() {
    let mut schema_without_station = schema();
    schema_without_station["types"] = json!([
        {"id": "pv:Device", "name": "Device", "kind": "entity"},
        {"id": "pv:Alarm", "name": "Alarm", "kind": "entity"}
    ]);
    let ours = graph_of(
        schema_without_station,
        vec![
            station("ST1", "ST-001", "海翼光伏"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 2),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );
    // theirs 只改实例（ST1.name），没动 schema。
    let theirs = graph_of(
        schema(),
        vec![
            station("ST1", "ST-001", "海翼光伏电站"),
            device("D1", "INV-001", "pv:Station/ST1", 100.0),
            alarm("A1", "AL-001", 2),
        ],
        vec![
            located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
            raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
        ],
        vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
    );

    let outcome = merge3(&base(), &ours, &theirs).unwrap();
    assert!(outcome.has_conflicts());
    assert!(outcome.merged.is_none());
    let conflict = find_conflicts(&outcome, Group::Type, "pv:Station");
    assert_eq!(conflict.len(), 1, "{:?}", outcome.conflicts);
    assert_eq!(conflict[0].field, "");
    assert_eq!(conflict[0].ours, Value::Null, "ours 删了类型");
    assert!(conflict[0].theirs["id"] == json!("pv:Station"));
}

// ---------------------------------------------------------------------------
// 用例 13：无静默覆盖 —— 每个三方互不相同的字段都单独报一条
// ---------------------------------------------------------------------------
#[test]
fn merge_reports_every_differing_field() {
    let side = |capacity: f64, status: &str| {
        let mut device = device("D1", "INV-001", "pv:Station/ST1", capacity);
        device["status"] = json!(status);
        graph_of(
            schema(),
            vec![
                station("ST1", "ST-001", "海翼光伏"),
                device,
                alarm("A1", "AL-001", 2),
            ],
            vec![
                located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
                raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
            ],
            vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
        )
    };
    let outcome = merge3(&base(), &side(120.0, "verified"), &side(150.0, "draft")).unwrap();
    assert!(outcome.merged.is_none());
    let fields: Vec<&str> = outcome
        .conflicts
        .iter()
        .map(|conflict| conflict.field.as_str())
        .collect();
    assert_eq!(fields, vec!["properties.capacity", "status"], "{:?}", outcome.conflicts);
    // 每条冲突的三方值都在，且 base 侧是 base 的真实值。
    assert_eq!(outcome.conflicts[1].base, Value::Null);
    assert_eq!(outcome.conflicts[1].ours, json!("verified"));
    assert_eq!(outcome.conflicts[1].theirs, json!("draft"));
}

// ---------------------------------------------------------------------------
// 用例 14：合并结果确定性（两次字节相同、回读同构）
// ---------------------------------------------------------------------------
#[test]
fn merge_result_is_deterministic() {
    let outcome = merge3(&base(), &ours(), &ours()).unwrap();
    assert!(!outcome.has_conflicts());
    let bytes = outcome.merged_canonical_bytes().unwrap().unwrap();
    let again = merge3(&base(), &ours(), &ours()).unwrap();
    assert_eq!(bytes, again.merged_canonical_bytes().unwrap().unwrap());

    let merged = outcome.merged.clone().unwrap();
    let restored = Graph::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(restored, merged);
    assert!(diff(&merged, &restored).is_empty());
}

// ---------------------------------------------------------------------------
// 用例 15：标量记录（default_namespace）也走同一套三方比较
// ---------------------------------------------------------------------------
#[test]
fn merge_default_namespace_conflict() {
    let side = |namespace: &str| {
        let mut schema = schema();
        schema["default_namespace"] = json!(namespace);
        graph_of(
            schema,
            vec![
                station("ST1", "ST-001", "海翼光伏"),
                device("D1", "INV-001", "pv:Station/ST1", 100.0),
                alarm("A1", "AL-001", 2),
            ],
            vec![
                located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
                raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
            ],
            vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
        )
    };
    let outcome = merge3(&base(), &side("ours"), &side("theirs")).unwrap();
    let conflict = find_conflicts(&outcome, Group::Schema, "default_namespace");
    assert_eq!(conflict.len(), 1, "{:?}", outcome.conflicts);
    assert_eq!(conflict[0].base, json!("pv"));
    assert_eq!(conflict[0].ours, json!("ours"));
    assert_eq!(conflict[0].theirs, json!("theirs"));
    assert!(outcome.merged.is_none());
}

// ---------------------------------------------------------------------------
// 用例 16：两侧都新增同一实体但字段不同 = 逐字段冲突
// ---------------------------------------------------------------------------
#[test]
fn merge_both_added_same_entity_conflict() {
    let side = |level: i64| {
        graph_of(
            schema(),
            vec![
                station("ST1", "ST-001", "海翼光伏"),
                device("D1", "INV-001", "pv:Station/ST1", 100.0),
                alarm("A1", "AL-001", 2),
                alarm("A2", "AL-002", level),
            ],
            vec![
                located_at("pv:located_at/1", "pv:Device/D1", "pv:Station/ST1"),
                raises("pv:raises/1", "pv:Device/D1", "pv:Alarm/A1"),
            ],
            vec![json!({"subject": "pv:Device/D1", "predicate": "capacity", "value": 100.0})],
        )
    };
    let outcome = merge3(&base(), &side(1), &side(5)).unwrap();
    let conflict = find_conflicts(&outcome, Group::Entity, "pv:Alarm/A2");
    assert_eq!(conflict.len(), 1, "{:?}", outcome.conflicts);
    assert_eq!(conflict[0].field, "properties.level");
    assert_eq!(conflict[0].base, Value::Null, "base 侧没有这条记录");
    assert_eq!(conflict[0].ours, json!(1));
    assert_eq!(conflict[0].theirs, json!(5));
}

fn find_conflicts<'a>(
    outcome: &'a super::MergeOutcome,
    group: Group,
    id: &str,
) -> Vec<&'a super::Conflict> {
    outcome
        .conflicts
        .iter()
        .filter(|conflict| conflict.group == group && conflict.id == id)
        .collect()
}
