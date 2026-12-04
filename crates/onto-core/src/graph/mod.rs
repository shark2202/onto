//! graph —— 有类型属性图：实例节点、关系实例、稳定标识与确定性遍历。
//!
//! 依据 02-设计.md §3.1（实例对象）、§3.2（标识）、§3.4（双时态）、§5.3（闭世界）。
//!
//! 三条硬约定：
//! 1. **稳定标识**：`stable_id(ns, type, key)` = `ns:Type/key`，纯函数；同输入两次生成
//!    必然一致，不生成随机 ID（§3.2 规则 1、2）。
//! 2. **确定性遍历**：实体/关系存在 `BTreeMap`（按 id 字典序），邻接存在
//!    `BTreeMap<id, BTreeSet<relation_id>>`；`outgoing` / `incoming` 的输出顺序
//!    只由 id 决定，**不依赖** `HashMap` 迭代序。
//! 3. **闭世界引用完整性**：关系目标 / 源、实体与关系的类型未声明 ⇒ `ONTO-REF-001`，
//!    诊断带 `subject`（源实体标识）、`span`（源位置）、`hint`（修复方向）。

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::api::{codes, Diagnostic, ModelView, OntoError, SourceSpan};
use crate::schema::Schema;
use crate::version::Bitemporal;

/// 生成实体的稳定标识（02 §3.2 规则 1）。
///
/// 编码 = `{namespace}:{type}/{key}`，与 03-接口与命令.md §3.2 的 `subject`
/// 示例（`pv:Device/D1`）一致。纯函数：只由三个输入决定。
pub fn stable_id(namespace: &str, type_name: &str, key: &str) -> String {
    format!("{namespace}:{type_name}/{key}")
}

/// 实体实例（02 §3.1 `Entity`）。
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    /// 稳定标识；由 [`stable_id`] 或 DSL 中的显式 `@id` 给出。
    pub id: String,
    /// 类型名（可写短名，按 schema 默认命名空间解析）。
    pub type_name: String,
    /// 用户提供的 `@key`；未提供键时必须有显式 id（§3.2 规则 2）。
    pub key: Option<String>,
    /// 属性值，按属性名字典序。
    pub properties: BTreeMap<String, Value>,
    pub labels: Vec<String>,
    pub evidence_refs: Vec<String>,
    /// 生命周期状态；`None` 表示未声明。
    pub status: Option<String>,
    pub temporal: Bitemporal,
    /// 源位置；用于让 `ONTO-REF-001` 能指回源文件。
    pub span: Option<SourceSpan>,
}

impl Entity {
    /// 构造一个无属性实体。
    pub fn new(id: impl Into<String>, type_name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            type_name: type_name.into(),
            key: None,
            properties: BTreeMap::new(),
            labels: Vec::new(),
            evidence_refs: Vec::new(),
            status: None,
            temporal: Bitemporal::new(),
            span: None,
        }
    }

    /// 用键生成稳定标识并构造实体。
    pub fn with_key(
        namespace: &str,
        type_name: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        let type_name = type_name.into();
        let key = key.into();
        let id = stable_id(namespace, &type_name, &key);
        let mut entity = Self::new(id, type_name);
        entity.key = Some(key);
        entity
    }
}

/// 关系实例（02 §3.1 `RelationInstance`）。
#[derive(Clone, Debug, PartialEq)]
pub struct RelationInstance {
    /// 稳定标识。
    pub id: String,
    /// 关系类型名。
    pub type_name: String,
    /// 源实体标识。
    pub from: String,
    /// 目标实体标识。
    pub to: String,
    /// 关系上的属性，按属性名字典序。
    pub properties: BTreeMap<String, Value>,
    pub evidence_refs: Vec<String>,
    pub temporal: Bitemporal,
    /// 源位置；悬空引用诊断用它报 `span`。
    pub span: Option<SourceSpan>,
}

impl RelationInstance {
    /// 构造一条无属性的关系实例。
    pub fn new(
        id: impl Into<String>,
        type_name: impl Into<String>,
        from: impl Into<String>,
        to: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            type_name: type_name.into(),
            from: from.into(),
            to: to.into(),
            properties: BTreeMap::new(),
            evidence_refs: Vec::new(),
            temporal: Bitemporal::new(),
            span: None,
        }
    }
}

/// 有类型属性图。
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    schema: Schema,
    entities: BTreeMap<String, Entity>,
    relations: BTreeMap<String, RelationInstance>,
    /// 出边邻接：实体 id → 关系 id 集合（`BTreeSet` 保证字典序）。
    out_adj: BTreeMap<String, BTreeSet<String>>,
    /// 入边邻接。
    in_adj: BTreeMap<String, BTreeSet<String>>,
}

impl Graph {
    /// 用给定 schema 构造空图。
    pub fn new(schema: Schema) -> Self {
        Self {
            schema,
            entities: BTreeMap::new(),
            relations: BTreeMap::new(),
            out_adj: BTreeMap::new(),
            in_adj: BTreeMap::new(),
        }
    }

    /// 只读 schema。
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// 加入实体；同一标识重复加入是错误（§3.2 规则 3：不静默合并）。
    pub fn add_entity(&mut self, entity: Entity) -> Result<(), Diagnostic> {
        let id = entity.id.clone();
        if self.entities.contains_key(&id) {
            return Err(duplicate_key(&id, "实体"));
        }
        self.entities.insert(id, entity);
        Ok(())
    }

    /// 加入关系实例并维护双向邻接；重复标识是错误。
    pub fn add_relation(&mut self, relation: RelationInstance) -> Result<(), Diagnostic> {
        let id = relation.id.clone();
        if self.relations.contains_key(&id) {
            return Err(duplicate_key(&id, "关系实例"));
        }
        self.out_adj
            .entry(relation.from.clone())
            .or_default()
            .insert(id.clone());
        self.in_adj
            .entry(relation.to.clone())
            .or_default()
            .insert(id.clone());
        self.relations.insert(id, relation);
        Ok(())
    }

    /// 按标识取实体。
    pub fn entity(&self, id: &str) -> Option<&Entity> {
        self.entities.get(id)
    }

    /// 按标识取关系实例。
    pub fn relation(&self, id: &str) -> Option<&RelationInstance> {
        self.relations.get(id)
    }

    /// 实体标识，按字典序。
    pub fn entity_ids(&self) -> impl Iterator<Item = &str> {
        self.entities.keys().map(String::as_str)
    }

    /// 关系标识，按字典序。
    pub fn relation_ids(&self) -> impl Iterator<Item = &str> {
        self.relations.keys().map(String::as_str)
    }

    /// 实体数量。
    pub fn entity_count(&self) -> usize {
        self.entities.len()
    }

    /// 关系数量。
    pub fn relation_count(&self) -> usize {
        self.relations.len()
    }

    /// 出边迭代器：按关系 id 字典序（02 §8.2「最后按稳定 ID 排序」）。
    pub fn outgoing<'a>(
        &'a self,
        entity_id: &str,
    ) -> impl Iterator<Item = &'a RelationInstance> + 'a {
        self.out_adj
            .get(entity_id)
            .into_iter()
            .flat_map(|ids| ids.iter())
            .filter_map(move |id| self.relations.get(id))
    }

    /// 入边迭代器：按关系 id 字典序。
    pub fn incoming<'a>(
        &'a self,
        entity_id: &str,
    ) -> impl Iterator<Item = &'a RelationInstance> + 'a {
        self.in_adj
            .get(entity_id)
            .into_iter()
            .flat_map(|ids| ids.iter())
            .filter_map(move |id| self.relations.get(id))
    }

    /// 引用完整性校验（02 §5.1「关系两端必须存在」、§5.3 闭世界）。
    ///
    /// 聚合报告，不遇错即停（§5.2）。检查项：
    /// - 实体类型未声明；
    /// - 关系类型未声明；
    /// - 关系源实体不存在；
    /// - 关系目标实体不存在。
    ///
    /// 每条都是 `ONTO-REF-001` error，带 subject（关系源实体，缺源时退回关系 id）、
    /// span（声明处源位置，可为 `None`）与 hint（修复方向）。
    pub fn validate_refs(&self) -> Vec<Diagnostic> {
        let mut out = Vec::new();

        for entity in self.entities.values() {
            if self.schema.resolve_type(&entity.type_name).is_none() {
                out.push(ref_diagnostic(
                    &entity.id,
                    entity.span.clone(),
                    format!("实体 {} 的类型 {} 未声明", entity.id, entity.type_name),
                    format!("先声明 type {}，或修正实体的类型引用", entity.type_name),
                ));
            }
        }

        for relation in self.relations.values() {
            let subject = if relation.from.is_empty() {
                relation.id.as_str()
            } else {
                relation.from.as_str()
            };

            if self.schema.resolve_relation(&relation.type_name).is_none() {
                out.push(ref_diagnostic(
                    subject,
                    relation.span.clone(),
                    format!("关系类型 {} 未声明", relation.type_name),
                    format!("先声明 relation {}: <from> -> <to>", relation.type_name),
                ));
                continue;
            }

            if !self.entities.contains_key(&relation.from) {
                out.push(ref_diagnostic(
                    subject,
                    relation.span.clone(),
                    format!("关系 {} 的源 {} 不存在", relation.type_name, relation.from),
                    format!(
                        "补充 {} 的实体声明，或修正 {} 的 from 引用",
                        relation.from, relation.type_name
                    ),
                ));
            }

            if !self.entities.contains_key(&relation.to) {
                out.push(ref_diagnostic(
                    subject,
                    relation.span.clone(),
                    format!("关系 {} 的目标 {} 不存在", relation.type_name, relation.to),
                    format!(
                        "补充 {} 的实体声明，或修正 {} 的 to 引用",
                        relation.to, relation.type_name
                    ),
                ));
            }
        }

        out
    }
}

/// 图的只读视图实现（05 Q-11）。
///
/// 规范字节 = 确定性 JSON 快照文档，顶层形态与 `store::snapshot` 的快照文档一致：
///
/// ```text
/// {"format":1,"model":{"schema":{...},"entities":[...],"relations":[...]}}\n
/// ```
///
/// 三条契约（R-02、R4、02 §6.1）：
/// 1. **确定性**：数组一律由 `BTreeMap` 迭代产出（即按 id 字典序），对象键由
///    `serde_json::Map`（底层 `BTreeMap`）排序；不写时间戳、不写绝对路径、不用随机 ID。
/// 2. **无损**：实体/关系的全部字段（含 `properties`、`evidence_refs`、双时态、`span`）
///    与 schema 的命名空间/类型/关系/约束全部入字节，不为「好序列化」而丢字段。
/// 3. **可落盘**：字节能被 `store::snapshot::SnapshotModel::from_bytes` 接受，因此
///    `Storage::save_bytes` 能原样接住它（`graph::tests` 有对这一条的断言，
///    防止两处 format 号各改各的）。
///
/// 已知边界（如实登记，不在本块内假装做完）：
/// - Q-11 裁决的签名只有 `to_canonical_bytes`，**没有**反向的 `from_canonical_bytes`，
///   因此「字节 → Graph」的重建不在本块能力范围内。
/// - `Schema` 当前不持有 `PropertyDef`（只有 `add_type` / `add_relation` / `add_constraint`），
///   所以属性定义（datatype / range / enum_values / unit）不在字节里。这不是本块丢字段，
///   而是上游还没有这条数据；上游补上后本块随之补齐，否则就是静默有损（R3）。
impl ModelView for Graph {
    fn to_canonical_bytes(&self) -> Result<Vec<u8>, OntoError> {
        // 快照格式号；与 store::snapshot::SNAPSHOT_FORMAT 必须相等（有测试把关）。
        const FORMAT: u32 = 1;

        // 以下都是本块内的局部函数：brief #44 只授权改「impl ModelView for Graph 这一个块」，
        // 所以规范化逻辑全部落在块内，不在 graph/mod.rs 里新增自由函数。
        fn temporal_json(t: &Bitemporal) -> Value {
            json!({
                "valid_from": t.valid_from,
                "valid_to": t.valid_to,
                "tx_from": t.tx_from,
                "tx_to": t.tx_to,
            })
        }

        fn span_json(span: &Option<SourceSpan>) -> Value {
            match span {
                // SourceSpan 自带 Serialize：{"file","line","column"[,"len"]}。
                Some(span) => serde_json::to_value(span).unwrap_or(Value::Null),
                None => Value::Null,
            }
        }

        fn properties_json(properties: &BTreeMap<String, Value>) -> Value {
            // 逐项插入 serde_json::Map（底层 BTreeMap）⇒ 键序固定。
            let mut map = serde_json::Map::new();
            for (key, value) in properties {
                map.insert(key.clone(), value.clone());
            }
            Value::Object(map)
        }

        fn schema_json(schema: &Schema) -> Value {
            let namespaces: Vec<Value> = schema
                .namespaces()
                .map(|ns| {
                    json!({
                        "id": ns.id,
                        "prefix": ns.prefix,
                        "iri_base": ns.iri_base,
                    })
                })
                .collect();

            let types: Vec<Value> = schema
                .types()
                .map(|t| {
                    json!({
                        "id": t.id,
                        "name": t.name,
                        "kind": t.kind.as_str(),
                        "label": t.label,
                        "description": t.description,
                        "parent": t.parent,
                        "is_abstract": t.is_abstract,
                    })
                })
                .collect();

            let relations: Vec<Value> = schema
                .relations()
                .map(|r| {
                    json!({
                        "id": r.id,
                        "name": r.name,
                        "from": r.from_type,
                        "to": r.to_type,
                        "src_card": r.src_card.to_string(),
                        "dst_card": r.dst_card.to_string(),
                        "acyclic": r.acyclic,
                        "inverse": r.inverse,
                    })
                })
                .collect();

            let constraints: Vec<Value> = schema
                .constraints()
                .iter()
                .map(|c| {
                    json!({
                        "id": c.id,
                        "kind": c.kind.as_str(),
                        "target": c.target,
                        "params": c.params,
                        "severity": c.severity.as_str(),
                        "message": c.message,
                    })
                })
                .collect();

            json!({
                "default_namespace": schema.default_namespace(),
                "namespaces": namespaces,
                "types": types,
                "relations": relations,
                "constraints": constraints,
            })
        }

        fn entity_json(entity: &Entity) -> Value {
            json!({
                "id": entity.id,
                "type": entity.type_name,
                "key": entity.key,
                "properties": properties_json(&entity.properties),
                "labels": entity.labels,
                "evidence_refs": entity.evidence_refs,
                "status": entity.status,
                "temporal": temporal_json(&entity.temporal),
                "span": span_json(&entity.span),
            })
        }

        fn relation_json(relation: &RelationInstance) -> Value {
            json!({
                "id": relation.id,
                "type": relation.type_name,
                "from": relation.from,
                "to": relation.to,
                "properties": properties_json(&relation.properties),
                "evidence_refs": relation.evidence_refs,
                "temporal": temporal_json(&relation.temporal),
                "span": span_json(&relation.span),
            })
        }

        // 邻接表（out_adj / in_adj）是 entities + relations 的派生索引，可由后两组数组重建，
        // 因此不入字节：它不携带任何不能从上面两组数组恢复的信息。
        let entities: Vec<Value> = self.entities.values().map(entity_json).collect();
        let relations: Vec<Value> = self.relations.values().map(relation_json).collect();

        let document = json!({
            "format": FORMAT,
            "model": {
                "schema": schema_json(&self.schema),
                "entities": entities,
                "relations": relations,
            },
        });

        let mut bytes = serde_json::to_vec(&document)
            .map_err(|e| OntoError::internal(format!("规范字节序列化失败: {e}")))?;
        // 末尾单个换行：与 store::snapshot 一致，保证「文本文件 + 可直接哈希」。
        bytes.push(b'\n');
        Ok(bytes)
    }
}

fn duplicate_key(id: &str, what: &str) -> Diagnostic {
    Diagnostic::error(
        codes::KEY_001,
        format!("{what} {id} 重复：同一标识只能加入一次"),
    )
    .with_subject(id)
    .with_hint("改用新的稳定标识（namespace + type + key），或先关闭旧版本再写入")
}

fn ref_diagnostic(
    subject: &str,
    span: Option<SourceSpan>,
    message: String,
    hint: String,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::error(codes::REF_001, message)
        .with_subject(subject)
        .with_hint(hint);
    if let Some(span) = span {
        diagnostic = diagnostic.with_span(span);
    }
    diagnostic
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{
        Cardinality, Namespace, RelationDef, TypeDef, TypeKind,
    };
    use serde_json::json;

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
        schema.add_relation(located_at);
        schema
    }

    fn device(key: &str) -> Entity {
        let mut entity = Entity::with_key("pv", "Device", key);
        entity.properties.insert("sn".into(), json!(key));
        entity
    }

    // 用例 1：同一输入两次生成标识必须一致；插入顺序不影响遍历顺序。
    #[test]
    fn graph_stable_id_same_input_same_id() {
        let a = stable_id("pv", "Device", "D1");
        let b = stable_id("pv", "Device", "D1");
        assert_eq!(a, b);
        assert_eq!(a, "pv:Device/D1");

        let forward = {
            let mut g = Graph::new(demo_schema());
            g.add_entity(device("D1")).unwrap();
            g.add_entity(device("D2")).unwrap();
            g
        };
        let backward = {
            let mut g = Graph::new(demo_schema());
            g.add_entity(device("D2")).unwrap();
            g.add_entity(device("D1")).unwrap();
            g
        };
        let left: Vec<&str> = forward.entity_ids().collect();
        let right: Vec<&str> = backward.entity_ids().collect();
        assert_eq!(left, right);
        assert_eq!(left, vec!["pv:Device/D1", "pv:Device/D2"]);
    }

    // 用例 2：悬空引用 ⇒ ONTO-REF-001，带 subject + span + hint。
    #[test]
    fn graph_dangling_ref_has_subject_span_and_hint() {
        let mut graph = Graph::new(demo_schema());
        graph.add_entity(device("D1")).unwrap();
        let mut relation =
            RelationInstance::new("pv:located_at/1", "located_at", "pv:Device/D1", "pv:Station/ST9");
        relation.span = Some(SourceSpan::new("model.onto", 42, 3));
        graph.add_relation(relation).unwrap();

        let diagnostics = graph.validate_refs();
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic.code, codes::REF_001);
        assert!(diagnostic.is_error());
        assert_eq!(diagnostic.subject.as_deref(), Some("pv:Device/D1"));
        assert_eq!(
            diagnostic.span,
            Some(SourceSpan::new("model.onto", 42, 3))
        );
        assert!(diagnostic
            .hint
            .as_deref()
            .is_some_and(|h| h.contains("pv:Station/ST9")));
        assert!(diagnostic.message.contains("pv:Station/ST9"));
    }

    // 用例 3：命名空间解析 —— 短名按默认命名空间，限定名原样解析。
    #[test]
    fn graph_namespace_resolution() {
        let schema = demo_schema();
        assert_eq!(
            schema.resolve_type("Device").map(|t| t.id.as_str()),
            Some("pv:Device")
        );
        assert_eq!(
            schema.resolve_type("pv:Station").map(|t| t.id.as_str()),
            Some("pv:Station")
        );
        assert!(schema.resolve_type("other:Station").is_none());
        assert_eq!(schema.qualify("Alarm"), "pv:Alarm");
        assert_eq!(schema.qualify("x:Meter"), "x:Meter");
        assert_eq!(
            schema.resolve_relation("located_at").map(|r| r.id.as_str()),
            Some("pv:located_at")
        );
    }

    // 用例 4：impl ModelView for Graph —— 规范字节确定性 + 可被快照容器接受 + 无损。
    #[test]
    fn graph_implements_model_view() {
        fn build(reversed: bool) -> Graph {
            let mut graph = Graph::new(demo_schema());
            let keys = if reversed {
                vec!["ST1", "D2", "D1"]
            } else {
                vec!["D1", "D2", "ST1"]
            };
            for key in keys {
                if key.starts_with('S') {
                    graph
                        .add_entity(Entity::with_key("pv", "Station", key))
                        .unwrap();
                } else {
                    graph.add_entity(device(key)).unwrap();
                }
            }
            graph
                .add_relation(RelationInstance::new(
                    "pv:located_at/1",
                    "located_at",
                    "pv:Device/D1",
                    "pv:Station/ST1",
                ))
                .unwrap();
            graph
        }

        let graph = build(false);
        let bytes = graph.to_canonical_bytes().unwrap();

        // (1) 确定性：同一模型两次调用字节完全相同（R4）。
        assert_eq!(bytes, graph.to_canonical_bytes().unwrap());
        // 插入顺序不影响字节：遍历只由 BTreeMap 的 id 字典序决定。
        assert_eq!(bytes, build(true).to_canonical_bytes().unwrap());

        // (2) 顶层形态 = 快照文档，末尾单换行 ⇒ Storage::save_bytes 能原样接住。
        assert_eq!(&bytes[bytes.len() - 1..], b"\n");
        crate::store::snapshot::SnapshotModel::from_bytes(&bytes)
            .expect("规范字节必须能被快照容器接受");
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc["format"], json!(crate::store::snapshot::SNAPSHOT_FORMAT));

        // (3) 无损：schema 三类实体 + 关系 + 实体属性值都在字节里。
        let model = &doc["model"];
        assert_eq!(model["schema"]["types"].as_array().unwrap().len(), 3);
        assert_eq!(model["schema"]["relations"].as_array().unwrap().len(), 1);
        assert_eq!(model["schema"]["relations"][0]["src_card"], "1..1");
        assert_eq!(model["entities"].as_array().unwrap().len(), 3);
        assert_eq!(model["entities"][0]["id"], "pv:Device/D1");
        assert_eq!(model["entities"][0]["properties"]["sn"], "D1");
        assert_eq!(model["relations"].as_array().unwrap().len(), 1);
        assert_eq!(model["relations"][0]["to"], "pv:Station/ST1");

        // (4) 仍是 object-safe：dyn ModelView 也能调规范字节。
        let boxed: Box<dyn ModelView> = Box::new(graph);
        assert_eq!(boxed.to_canonical_bytes().unwrap(), bytes);
    }

    // 用例 5：邻接迭代按关系 id 字典序，与插入顺序无关。
    #[test]
    fn graph_adjacency_sorted_by_id() {
        let mut graph = Graph::new(demo_schema());
        for key in ["D1", "D2", "D3", "D4"] {
            graph.add_entity(device(key)).unwrap();
        }
        let relations = [
            ("pv:r/3", "pv:Device/D1", "pv:Device/D2"),
            ("pv:r/1", "pv:Device/D1", "pv:Device/D3"),
            ("pv:r/2", "pv:Device/D1", "pv:Device/D4"),
        ];
        for (id, from, to) in relations {
            graph
                .add_relation(RelationInstance::new(id, "located_at", from, to))
                .unwrap();
        }

        let out: Vec<&str> = graph
            .outgoing("pv:Device/D1")
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(out, vec!["pv:r/1", "pv:r/2", "pv:r/3"]);

        let inbound: Vec<&str> = graph
            .incoming("pv:Device/D2")
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(inbound, vec!["pv:r/3"]);
        assert_eq!(graph.outgoing("pv:Device/D3").count(), 0);
    }

    // 用例 6：重复标识不静默合并（§3.2 规则 3）。
    #[test]
    fn graph_duplicate_id_is_key_error() {
        let mut graph = Graph::new(demo_schema());
        graph.add_entity(device("D1")).unwrap();
        let err = graph.add_entity(device("D1")).unwrap_err();
        assert_eq!(err.code, codes::KEY_001);
        assert_eq!(err.subject.as_deref(), Some("pv:Device/D1"));
        assert_eq!(graph.entity_count(), 1);
    }

    // 用例 7：双时态默认未声明、可关闭 tx_to（逻辑删除）。
    #[test]
    fn graph_bitemporal_roundtrip() {
        let mut entity = device("D1");
        assert_eq!(entity.temporal, Bitemporal::new());
        assert!(entity.temporal.is_tx_open());

        entity.temporal = Bitemporal::new()
            .with_valid(Some("2024-01-01T00:00:00Z".into()), None)
            .with_tx_from("2024-01-02T00:00:00Z");
        assert!(entity.temporal.is_tx_open());
        assert!(!entity.temporal.is_valid_closed());

        entity.temporal.close_tx("2024-02-01T00:00:00Z");
        assert!(!entity.temporal.is_tx_open());
        assert_eq!(
            entity.temporal.tx_to.as_deref(),
            Some("2024-02-01T00:00:00Z")
        );
    }
}
