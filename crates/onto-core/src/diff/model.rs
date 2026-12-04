//! 记录模型：把图切成 9 组「按稳定 ID 索引的记录」，diff 与 merge 共用。
//!
//! 只有一处「取记录」的实现：两个算法读同一份切分，就不会出现
//! 「diff 看到的变化 merge 看不见」这类口径漂移。
//!
//! `span` 在取记录时**去掉**（理由见 [`super`] 模块文档第 1 条取舍）。

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::graph::Graph;

/// 记录组。顺序即 diff 输出顺序（schema 在前、实例在后）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// `default_namespace` 这一条标量记录（组内只有一条）。
    Schema,
    Namespace,
    Type,
    Property,
    RelationDef,
    Constraint,
    Entity,
    Relation,
    Assertion,
}

impl Group {
    /// 全部组，按输出顺序。
    pub fn all() -> [Group; 9] {
        [
            Group::Schema,
            Group::Namespace,
            Group::Type,
            Group::Property,
            Group::RelationDef,
            Group::Constraint,
            Group::Entity,
            Group::Relation,
            Group::Assertion,
        ]
    }

    /// JSON 里的组名。
    pub fn as_str(self) -> &'static str {
        match self {
            Group::Schema => "schema",
            Group::Namespace => "schema.namespace",
            Group::Type => "schema.type",
            Group::Property => "schema.property",
            Group::RelationDef => "schema.relation",
            Group::Constraint => "schema.constraint",
            Group::Entity => "entity",
            Group::Relation => "relation",
            Group::Assertion => "assertion",
        }
    }

    /// schema 里对应的数组键（`Group::Schema` 与实例组没有数组）。
    fn array_key(self) -> Option<&'static str> {
        match self {
            Group::Namespace => Some("namespaces"),
            Group::Type => Some("types"),
            Group::Property => Some("properties"),
            Group::RelationDef => Some("relations"),
            Group::Constraint => Some("constraints"),
            _ => None,
        }
    }
}

/// `default_namespace` 记录的固定 ID（组内只有这一条）。
pub const SCHEMA_ID: &str = "default_namespace";

/// 一组记录的键分隔符（不可能出现在稳定标识里）。
const KEY_SEP: char = '\u{1}';

/// 图的记录化形态。
#[derive(Clone, Debug, PartialEq)]
pub struct ModelRecords {
    groups: BTreeMap<Group, BTreeMap<String, Value>>,
}

impl ModelRecords {
    /// 取图的记录。
    pub fn of(graph: &Graph) -> ModelRecords {
        let schema = graph.schema().to_json();
        let mut groups: BTreeMap<Group, BTreeMap<String, Value>> = BTreeMap::new();
        for group in Group::all() {
            groups.insert(group, BTreeMap::new());
        }

        // schema 标量记录。
        let default_namespace = schema
            .get("default_namespace")
            .cloned()
            .unwrap_or_else(|| json!(""));
        groups
            .entry(Group::Schema)
            .or_default()
            .insert(SCHEMA_ID.to_owned(), default_namespace);

        for group in [
            Group::Namespace,
            Group::Type,
            Group::Property,
            Group::RelationDef,
            Group::Constraint,
        ] {
            let key = group.array_key().expect("schema 组必须有数组键");
            let items = schema
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let bucket = groups.entry(group).or_default();
            for (index, item) in items.into_iter().enumerate() {
                insert_record(bucket, group, strip_span(item), index);
            }
        }

        let mut entities = BTreeMap::new();
        for id in graph.entity_ids() {
            if let Some(entity) = graph.entity(id) {
                entities.insert(id.to_owned(), strip_span(entity.to_json()));
            }
        }
        groups.insert(Group::Entity, entities);

        let mut relations = BTreeMap::new();
        for id in graph.relation_ids() {
            if let Some(relation) = graph.relation(id) {
                relations.insert(id.to_owned(), strip_span(relation.to_json()));
            }
        }
        groups.insert(Group::Relation, relations);

        let mut assertions = BTreeMap::new();
        for (index, assertion) in graph.assertions().iter().enumerate() {
            insert_record(
                &mut assertions,
                Group::Assertion,
                strip_span(assertion.to_json()),
                index,
            );
        }
        groups.insert(Group::Assertion, assertions);

        ModelRecords { groups }
    }

    /// 空记录集。
    pub fn empty() -> Self {
        Self {
            groups: BTreeMap::new(),
        }
    }

    /// 某一组的记录（按 ID 升序）。
    pub fn group(&self, group: Group) -> &BTreeMap<String, Value> {
        static EMPTY: std::sync::OnceLock<BTreeMap<String, Value>> = std::sync::OnceLock::new();
        self.groups
            .get(&group)
            .unwrap_or_else(|| EMPTY.get_or_init(BTreeMap::new))
    }

    /// 某一组的可变记录桶。
    pub fn group_mut(&mut self, group: Group) -> &mut BTreeMap<String, Value> {
        self.groups.entry(group).or_default()
    }

    /// `default_namespace`。
    pub fn default_namespace(&self) -> String {
        self.group(Group::Schema)
            .get(SCHEMA_ID)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    /// 还原成 `Graph::from_canonical_value` 接受的 `model` 对象。
    pub fn to_model_json(&self) -> Value {
        let array = |group: Group| -> Value {
            Value::Array(self.group(group).values().cloned().collect())
        };
        json!({
            "schema": {
                "default_namespace": self.default_namespace(),
                "namespaces": array(Group::Namespace),
                "types": array(Group::Type),
                "properties": array(Group::Property),
                "relations": array(Group::RelationDef),
                "constraints": array(Group::Constraint),
            },
            "entities": array(Group::Entity),
            "relations": array(Group::Relation),
            "assertions": array(Group::Assertion),
        })
    }
}

/// 记录 ID：各组按自己的稳定键取（断言是三元组）。
fn record_key(group: Group, record: &Value, index: usize) -> String {
    let text = |value: &Value, key: &str| -> Option<String> {
        value.get(key).and_then(Value::as_str).map(str::to_owned)
    };
    let key = match group {
        Group::Schema => Some(SCHEMA_ID.to_owned()),
        Group::Namespace => text(record, "prefix").or_else(|| text(record, "id")),
        Group::Assertion => {
            let subject = text(record, "subject").unwrap_or_default();
            let predicate = text(record, "predicate").unwrap_or_default();
            let value = record
                .get("value")
                .map(|v| serde_json::to_string(v).unwrap_or_default())
                .unwrap_or_default();
            Some(format!("{subject}{KEY_SEP}{predicate}{KEY_SEP}{value}"))
        }
        _ => text(record, "id"),
    };
    // 记录缺键（坏字节/手工构造）时用序号兜底：绝不把两条不同记录并成一条。
    key.unwrap_or_else(|| format!("#{index}"))
}

/// 插入一条记录；同一 ID 重复出现时追加 `#n` 保留全部（不静默合并）。
fn insert_record(
    bucket: &mut BTreeMap<String, Value>,
    group: Group,
    record: Value,
    index: usize,
) {
    let base = record_key(group, &record, index);
    let mut key = base.clone();
    let mut suffix = 2;
    while bucket.contains_key(&key) {
        key = format!("{base}#{suffix}");
        suffix += 1;
    }
    bucket.insert(key, record);
}

/// 去掉记录自己的顶层 `span`（位置不是内容；见 [`super`] 模块文档）。
fn strip_span(mut record: Value) -> Value {
    if let Value::Object(map) = &mut record {
        map.remove("span");
    }
    record
}

/// 组内键集合（供 merge 求并集）。
pub fn key_union<'a>(
    base: &'a BTreeMap<String, Value>,
    ours: &'a BTreeMap<String, Value>,
    theirs: &'a BTreeMap<String, Value>,
) -> BTreeSet<&'a str> {
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for map in [base, ours, theirs] {
        keys.extend(map.keys().map(String::as_str));
    }
    keys
}
