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
use crate::schema::{
    bad_bytes, json_array, json_object, json_opt_span, json_opt_str, json_str, json_str_array,
    span_json, Schema,
};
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

/// 断言（`Assertion`；05 W2c 裁决 5 推翻 Q-13：断言**落图**）。
///
/// 为什么必须落图：AC-05 是 P0 判据，要求 CLI 级从 `.onto` 文件触发 `ONTO-EVID-001`。
/// 断言若不进 `Graph`，`@evidence` 只能读到 `Entity.status`，“声明了要验证但缺证据”
/// 这件事在文件路径上**根本不可观测**，判据就永远只能停在 crate 级（#65(1)）。
///
/// v1 只收最小集合：`subject` / `predicate` / `value` / `status` / `evidence_refs`。
/// `predicate` 是自由文本（业务谓词名），不做 schema 级闭世界校验——
/// 那是约束层（`@constraints`）的事，不在本结构体内。
#[derive(Clone, Debug, PartialEq)]
pub struct Assertion {
    /// 断言主体：实体稳定标识。
    pub subject: String,
    /// 谓词名（如 `status`、`capacity`）。
    pub predicate: String,
    /// 断言值（JSON）。
    pub value: Value,
    /// 期望的验证状态；`None` = 未声明（R5：新增字段一律可选）。
    pub status: Option<String>,
    /// 支撑该断言的证据引用。
    pub evidence_refs: Vec<String>,
    /// 声明处的源位置，供 `ONTO-EVID-001` 指回行列。
    pub span: Option<SourceSpan>,
}

impl Assertion {
    /// 构造一条未声明状态、无证据的断言。
    pub fn new(
        subject: impl Into<String>,
        predicate: impl Into<String>,
        value: Value,
    ) -> Self {
        Self {
            subject: subject.into(),
            predicate: predicate.into(),
            value,
            status: None,
            evidence_refs: Vec::new(),
            span: None,
        }
    }

    /// 指定验证状态。
    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        self.status = Some(status.into());
        self
    }

    /// 挂一条证据引用。
    pub fn with_evidence(mut self, reference: impl Into<String>) -> Self {
        self.evidence_refs.push(reference.into());
        self
    }

    /// 指定源位置。
    pub fn with_span(mut self, span: SourceSpan) -> Self {
        self.span = Some(span);
        self
    }

    /// 规范排序键（R4：排序键显式写死，两次序列化字节必然相同）。
    ///
    /// 形态：`subject` + `\u{1}` + `predicate` + `\u{1}` + 值的规范 JSON 文本 + `\u{1}` + `status`。
    /// 值的规范文本用 `serde_json::to_string`（对象键由 `BTreeMap` 排序），因此
    /// 与插入顺序无关；`\u{1}` 不可能出现在 JSON 序列化结果的字段分隔位置上，不会撞车。
    pub fn sort_key(&self) -> String {
        const SEP: char = '\u{1}';
        let value = serde_json::to_string(&self.value).unwrap_or_default();
        let status = self.status.as_deref().unwrap_or("");
        format!(
            "{}{SEP}{}{SEP}{}{SEP}{}",
            self.subject, self.predicate, value, status
        )
    }

    /// 规范字节形态。
    pub fn to_json(&self) -> Value {
        json!({
            "subject": self.subject,
            "predicate": self.predicate,
            "value": self.value,
            "status": self.status,
            "evidence_refs": self.evidence_refs,
            "span": span_json(&self.span),
        })
    }

    /// 从规范字节形态重建。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        if !value.is_object() {
            return Err(bad_bytes("assertion 必须是 JSON 对象"));
        }
        Ok(Self {
            subject: json_str(value, "subject")?.to_owned(),
            predicate: json_str(value, "predicate")?.to_owned(),
            value: value.get("value").cloned().unwrap_or(Value::Null),
            status: json_opt_str(value, "status")?,
            evidence_refs: json_str_array(value, "evidence_refs")?,
            span: json_opt_span(value, "span")?,
        })
    }
}

/// 有类型属性图。
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    schema: Schema,
    entities: BTreeMap<String, Entity>,
    relations: BTreeMap<String, RelationInstance>,
    /// 断言，按 [`Assertion::sort_key`] 升序（与插入顺序无关，R4）。
    assertions: Vec<Assertion>,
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
            assertions: Vec::new(),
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

    /// 加入一条断言；保持 [`Assertion::sort_key`] 升序，因此同一集合的字节
    /// 与声明顺序无关（R4）。重复断言（sort_key 相同）保留先插的那条。
    pub fn add_assertion(&mut self, assertion: Assertion) {
        let key = assertion.sort_key();
        match self
            .assertions
            .binary_search_by(|probe| probe.sort_key().cmp(&key))
        {
            Ok(_) => {}
            Err(index) => self.assertions.insert(index, assertion),
        }
    }

    /// 断言，按 [`Assertion::sort_key`] 升序。
    pub fn assertions(&self) -> &[Assertion] {
        &self.assertions
    }

    /// 断言数量。
    pub fn assertion_count(&self) -> usize {
        self.assertions.len()
    }

    /// 某个主体的断言，按 [`Assertion::sort_key`] 升序。
    pub fn assertions_of<'a>(
        &'a self,
        subject: &'a str,
    ) -> impl Iterator<Item = &'a Assertion> + 'a {
        self.assertions
            .iter()
            .filter(move |assertion| assertion.subject == subject)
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

/// 实体的规范字节形态（02 §6.1）。
fn temporal_json(t: &Bitemporal) -> Value {
    json!({
        "valid_from": t.valid_from,
        "valid_to": t.valid_to,
        "tx_from": t.tx_from,
        "tx_to": t.tx_to,
    })
}

fn temporal_from_json(value: &Value) -> Result<Bitemporal, OntoError> {
    Ok(Bitemporal {
        valid_from: json_opt_str(value, "valid_from")?,
        valid_to: json_opt_str(value, "valid_to")?,
        tx_from: json_opt_str(value, "tx_from")?,
        tx_to: json_opt_str(value, "tx_to")?,
    })
}

/// 属性袋 → JSON 对象（键序固定：`serde_json::Map` 底层是 `BTreeMap`）。
fn properties_json(properties: &BTreeMap<String, Value>) -> Value {
    let mut map = serde_json::Map::new();
    for (key, value) in properties {
        map.insert(key.clone(), value.clone());
    }
    Value::Object(map)
}

fn properties_from_json(value: &Value, key: &str) -> Result<BTreeMap<String, Value>, OntoError> {
    let map = json_object(value, key)?;
    Ok(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
}

impl Entity {
    /// 规范字节形态（全字段入字节，含 `properties` / 双时态 / `span`）。
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "type": self.type_name,
            "key": self.key,
            "properties": properties_json(&self.properties),
            "labels": self.labels,
            "evidence_refs": self.evidence_refs,
            "status": self.status,
            "temporal": temporal_json(&self.temporal),
            "span": span_json(&self.span),
        })
    }

    /// 从规范字节形态重建；`id` 与 `type` 必填，其余缺省为空。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        if !value.is_object() {
            return Err(bad_bytes("entity 必须是 JSON 对象"));
        }
        let temporal = match value.get("temporal") {
            None | Some(Value::Null) => Bitemporal::new(),
            Some(temporal) => temporal_from_json(temporal)?,
        };
        Ok(Self {
            id: json_str(value, "id")?.to_owned(),
            type_name: json_str(value, "type")?.to_owned(),
            key: json_opt_str(value, "key")?,
            properties: properties_from_json(value, "properties")?,
            labels: json_str_array(value, "labels")?,
            evidence_refs: json_str_array(value, "evidence_refs")?,
            status: json_opt_str(value, "status")?,
            temporal,
            span: json_opt_span(value, "span")?,
        })
    }
}

impl RelationInstance {
    /// 规范字节形态。
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "type": self.type_name,
            "from": self.from,
            "to": self.to,
            "properties": properties_json(&self.properties),
            "evidence_refs": self.evidence_refs,
            "temporal": temporal_json(&self.temporal),
            "span": span_json(&self.span),
        })
    }

    /// 从规范字节形态重建；`id`/`type`/`from`/`to` 必填。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        if !value.is_object() {
            return Err(bad_bytes("relation 必须是 JSON 对象"));
        }
        let temporal = match value.get("temporal") {
            None | Some(Value::Null) => Bitemporal::new(),
            Some(temporal) => temporal_from_json(temporal)?,
        };
        Ok(Self {
            id: json_str(value, "id")?.to_owned(),
            type_name: json_str(value, "type")?.to_owned(),
            from: json_str(value, "from")?.to_owned(),
            to: json_str(value, "to")?.to_owned(),
            properties: properties_from_json(value, "properties")?,
            evidence_refs: json_str_array(value, "evidence_refs")?,
            temporal,
            span: json_opt_span(value, "span")?,
        })
    }
}

/// 图的规范字节与反序列化（05 Q-11 + 裁决 7）。
///
/// 规范字节 = 确定性 JSON 快照文档，顶层形态与 `store::snapshot` 的快照文档一致：
///
/// ```text
/// {"format":1,"model":{"schema":{...},"entities":[...],"relations":[...],"assertions":[...]}}\n
/// ```
///
/// 四条契约（R-02、R4、02 §6.1）：
/// 1. **确定性**：数组一律由 `BTreeMap` 迭代（实体/关系/命名空间/类型/属性/关系签名）
///    或显式排序（断言按 `Assertion::sort_key`）产出，对象键由 `serde_json::Map`
///    （底层 `BTreeMap`）排序；不写时间戳、不写绝对路径、不用随机 ID。
/// 2. **无损**：实体/关系的全部字段（含 `properties`、`evidence_refs`、双时态、`span`）、
///    schema 的命名空间/类型/**属性**/关系/约束、以及断言全部入字节。
/// 3. **可逆**（裁决 7）：[`Graph::from_canonical_bytes`] 与 `to_canonical_bytes`
///    互为逆运算——`from(bytes).to_canonical_bytes() == bytes`（用例断言到字节级）。
/// 4. **可落盘**：字节能被 `store::snapshot::SnapshotModel::from_bytes` 接受。
///
/// 不进字节的只有 `out_adj` / `in_adj`：它们是 entities + relations 的派生索引，
/// 由 [`Graph::from_canonical_value`] 原样重建，不携带任何不可恢复的信息。
impl ModelView for Graph {
    fn to_canonical_bytes(&self) -> Result<Vec<u8>, OntoError> {
        // 快照格式号；与 store::snapshot::SNAPSHOT_FORMAT 必须相等（有测试把关）。
        const FORMAT: u32 = 1;

        let entities: Vec<Value> = self.entities.values().map(Entity::to_json).collect();
        let relations: Vec<Value> = self
            .relations
            .values()
            .map(RelationInstance::to_json)
            .collect();
        // 已在 add_assertion 内按 sort_key 升序维护；这里不再二次排序（同一真相只有一处）。
        let assertions: Vec<Value> = self.assertions.iter().map(Assertion::to_json).collect();

        let document = json!({
            "format": FORMAT,
            "model": {
                "schema": self.schema.to_json(),
                "entities": entities,
                "relations": relations,
                "assertions": assertions,
            },
        });

        let mut bytes = serde_json::to_vec(&document)
            .map_err(|e| OntoError::internal(format!("规范字节序列化失败: {e}")))?;
        // 末尾单个换行：与 store::snapshot 一致，保证「文本文件 + 可直接哈希」。
        bytes.push(b'\n');
        Ok(bytes)
    }
}

impl Graph {
    /// 从规范字节重建图（05 W2c 裁决 7：与 `to_canonical_bytes` 互为逆运算）。
    ///
    /// 行为契约：
    /// - 先走 `store::snapshot::SnapshotModel::from_bytes` 的信封校验（`format` 必须是
    ///   [`store::snapshot::SNAPSHOT_FORMAT`](crate::store::snapshot::SNAPSHOT_FORMAT)），
    ///   坏字节一律 `ONTO-STORE-001`，不新增诊断码（R2）。
    /// - 重复的实体/关系标识是错误（`ONTO-KEY-001`），不静默合并（§3.2 规则 3）。
    /// - 向旧字节兼容：`properties` / `assertions` 数组缺省视为空。
    /// - `out_adj` / `in_adj` 由 relations 重建，无需入字节。
    pub fn from_canonical_bytes(bytes: &[u8]) -> Result<Graph, OntoError> {
        let snapshot = crate::store::snapshot::SnapshotModel::from_bytes(bytes)?;
        Self::from_canonical_value(snapshot.model())
    }

    /// 从 `model` 对象（不含 `{"format":..}` 信封）重建图。
    pub fn from_canonical_value(model: &Value) -> Result<Graph, OntoError> {
        let schema_value = model
            .get("schema")
            .ok_or_else(|| bad_bytes("规范字节缺少 model.schema"))?;
        let schema = Schema::from_json(schema_value)?;

        let mut entities: BTreeMap<String, Entity> = BTreeMap::new();
        for item in json_array(model, "entities")? {
            let entity = Entity::from_json(item)?;
            if entities.contains_key(&entity.id) {
                return Err(OntoError::new(
                    codes::KEY_001,
                    format!("实体 {} 重复：同一标识只能出现一次", entity.id),
                )
                .with_subject(entity.id.clone())
                .with_hint("规范字节已损坏，请从源重建"));
            }
            entities.insert(entity.id.clone(), entity);
        }

        let mut relations: BTreeMap<String, RelationInstance> = BTreeMap::new();
        for item in json_array(model, "relations")? {
            let relation = RelationInstance::from_json(item)?;
            if relations.contains_key(&relation.id) {
                return Err(OntoError::new(
                    codes::KEY_001,
                    format!("关系实例 {} 重复：同一标识只能出现一次", relation.id),
                )
                .with_subject(relation.id.clone())
                .with_hint("规范字节已损坏，请从源重建"));
            }
            relations.insert(relation.id.clone(), relation);
        }

        let mut graph = Graph::new(schema);
        for (from, id) in relations
            .values()
            .map(|relation| (relation.from.clone(), relation.id.clone()))
        {
            graph.out_adj.entry(from).or_default().insert(id);
        }
        for (to, id) in relations
            .values()
            .map(|relation| (relation.to.clone(), relation.id.clone()))
        {
            graph.in_adj.entry(to).or_default().insert(id);
        }
        graph.entities = entities;
        graph.relations = relations;

        for item in json_array(model, "assertions")? {
            let assertion = Assertion::from_json(item)?;
            graph.add_assertion(assertion);
        }

        Ok(graph)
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
        Cardinality, DataType, Namespace, PropertyDef, RelationDef, TypeDef, TypeKind,
        ValueRange,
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

    // ---------------------------------------------------------------------
    // W2c（#77）：断言落图、属性注册表进字节、字节↔Graph 互逆
    // ---------------------------------------------------------------------

    fn rich_graph(reversed: bool) -> Graph {
        let mut schema = demo_schema();
        // 声明级 span（DONE 5）：诊断要能指回行列。
        let mut device_def = TypeDef::new("pv:Device", "Device", TypeKind::Entity);
        device_def.span = Some(SourceSpan::new("model.onto", 3, 1));
        schema.add_type(device_def);
        let mut kind = PropertyDef::new(
            "pv:Device.kind",
            "pv:Device",
            "kind",
            DataType::Enum("pv:DeviceKind".into()),
        );
        kind.enum_values = vec!["pv:DeviceKind/A".into()];
        schema.add_property(kind);
        let mut capacity = PropertyDef::new(
            "pv:Device.capacity",
            "pv:Device",
            "capacity",
            DataType::Decimal,
        );
        capacity.required = true;
        capacity.unit = Some("kW".into());
        capacity.range = Some(ValueRange::new(Some("0".into()), Some("100".into())));
        schema.add_property(capacity);
        let mut sn = PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String);
        sn.required = true;
        sn.unique = true;
        sn.span = Some(SourceSpan::new("model.onto", 4, 3));
        schema.add_property(sn);

        let mut graph = Graph::new(schema);
        let mut d1 = device("D1");
        d1.status = Some("verified".into());
        d1.temporal = Bitemporal::new()
            .with_valid(Some("2024-01-01T00:00:00Z".into()), None)
            .with_tx_from("2024-01-02T00:00:00Z");
        d1.span = Some(SourceSpan::new("model.onto", 10, 5));
        graph.add_entity(d1).unwrap();
        graph.add_entity(device("D2")).unwrap();
        graph
            .add_entity(Entity::with_key("pv", "Station", "ST1"))
            .unwrap();
        let mut relation = RelationInstance::new(
            "pv:located_at/1",
            "located_at",
            "pv:Device/D1",
            "pv:Station/ST1",
        );
        relation.span = Some(SourceSpan::new("model.onto", 14, 3));
        relation.properties.insert("since".into(), json!("2024-01-01"));
        graph.add_relation(relation).unwrap();

        let mut assertions = vec![
            Assertion::new("pv:Device/D1", "capacity", json!(3))
                .with_status("verified")
                .with_evidence("ev:1")
                .with_span(SourceSpan::new("model.onto", 12, 3)),
            Assertion::new("pv:Device/D1", "sn", json!("D1")),
            Assertion::new("pv:Device/D2", "sn", json!("D2")),
        ];
        if reversed {
            assertions.reverse();
        }
        for assertion in assertions {
            graph.add_assertion(assertion);
        }
        graph
    }

    // 用例 8：断言按显式排序键入图（R4），与声明顺序无关；并进规范字节。
    #[test]
    fn graph_assertions_sorted_and_order_independent() {
        let forward = rich_graph(false);
        let backward = rich_graph(true);

        // 排序键升序，且键序与插入顺序无关 ⇒ 两个图的断言序列逐项相同。
        let keys: Vec<String> = forward.assertions().iter().map(Assertion::sort_key).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "断言必须按显式排序键升序存放");
        assert_eq!(forward.assertions(), backward.assertions());
        assert_eq!(forward, backward);
        assert_eq!(
            forward.to_canonical_bytes().unwrap(),
            backward.to_canonical_bytes().unwrap(),
            "声明顺序不同的同一断言集合必须产出同一串字节（R4）"
        );

        // 断言确实进了字节（裁决 5：不落图就永远触发不到 ONTO-EVID-001）。
        let bytes = forward.to_canonical_bytes().unwrap();
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        let assertions = doc["model"]["assertions"].as_array().unwrap();
        assert_eq!(assertions.len(), 3);
        assert_eq!(assertions[0]["subject"], "pv:Device/D1");
        assert_eq!(assertions[0]["predicate"], "capacity");
        assert_eq!(assertions[0]["value"], json!(3));
        assert_eq!(assertions[0]["status"], "verified");
        assert_eq!(assertions[0]["evidence_refs"], json!(["ev:1"]));
        assert_eq!(
            assertions[0]["span"],
            json!({"file": "model.onto", "line": 12, "column": 3})
        );

        // 重复断言（排序键完全相同）不重复入：保留先插的那条。
        let mut duplicated = forward.clone();
        duplicated.add_assertion(forward.assertions()[0].clone());
        assert_eq!(duplicated.assertion_count(), 3);
        // 排序键不同（这里差的是 status）就是另一条断言，不去重。
        duplicated.add_assertion(Assertion::new("pv:Device/D1", "capacity", json!(3)));
        assert_eq!(duplicated.assertion_count(), 4);
        assert_eq!(forward.assertions_of("pv:Device/D1").count(), 2);
        assert_eq!(forward.assertion_count(), 3);
    }

    // 用例 9：from_canonical_bytes 是 to_canonical_bytes 的严格逆运算（裁决 7）。
    #[test]
    fn graph_from_canonical_bytes_is_exact_inverse() {
        let graph = rich_graph(false);
        let bytes = graph.to_canonical_bytes().unwrap();
        let restored = Graph::from_canonical_bytes(&bytes).unwrap();

        // (1) 往返字节一致（DONE 4 的判据）。
        assert_eq!(restored.to_canonical_bytes().unwrap(), bytes);
        // (2) 且结构相等（断言序已规范化，所以不只是字节碰巧相同）。
        assert_eq!(restored, graph);

        // (3) schema 的属性注册表与声明级 span 都回来了。
        assert_eq!(restored.schema().property_count(), 3);
        assert_eq!(restored.schema().to_json(), graph.schema().to_json());
        assert_eq!(
            restored.schema().resolve_type("Device").unwrap().span,
            Some(SourceSpan::new("model.onto", 3, 1))
        );
        assert_eq!(
            restored.schema().property("Device.sn").and_then(|p| p.span.clone()),
            Some(SourceSpan::new("model.onto", 4, 3))
        );

        // (4) 实例的 status / 双时态 / span / 属性 都无损。
        let d1 = restored.entity("pv:Device/D1").unwrap();
        assert_eq!(d1.status.as_deref(), Some("verified"));
        assert_eq!(d1.properties["sn"], json!("D1"));
        assert_eq!(d1.span, Some(SourceSpan::new("model.onto", 10, 5)));
        assert_eq!(d1.temporal.tx_from.as_deref(), Some("2024-01-02T00:00:00Z"));
        assert_eq!(
            d1.temporal.valid_from.as_deref(),
            Some("2024-01-01T00:00:00Z")
        );
        let relation = restored.relation("pv:located_at/1").unwrap();
        assert_eq!(relation.properties["since"], json!("2024-01-01"));
        assert_eq!(relation.span, Some(SourceSpan::new("model.onto", 14, 3)));

        // (5) 邻接表（派生索引）按 relations 原样重建。
        assert_eq!(restored.outgoing("pv:Device/D1").count(), 1);
        assert_eq!(restored.incoming("pv:Station/ST1").count(), 1);
        assert_eq!(restored.outgoing("pv:Device/D2").count(), 0);

        // (6) 断言也回来了。
        assert_eq!(restored.assertions(), graph.assertions());

        // (7) 字节仍是快照容器认识的形态，可直接落盘。
        crate::store::snapshot::SnapshotModel::from_bytes(&bytes).unwrap();
    }

    // 用例 10：坏载荷一律拒绝，不产半图、不新增诊断码（R2）。
    #[test]
    fn graph_from_canonical_bytes_rejects_bad_payload() {
        for bad in [
            &b"{"[..],
            &b"[]"[..],
            &br#"{"format":2,"model":{}}"#[..],
            &br#"{"format":1}"#[..],
            &br#"{"format":1,"model":{}}"#[..],
        ] {
            assert_eq!(
                Graph::from_canonical_bytes(bad).unwrap_err().code,
                codes::STORE_001,
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }

        // 重复实体标识 ⇒ ONTO-KEY-001，不静默合并（§3.2 规则 3）。
        let duplicated = json!({
            "format": 1,
            "model": {
                "schema": {"default_namespace": "pv"},
                "entities": [
                    {"id": "pv:Device/D1", "type": "Device"},
                    {"id": "pv:Device/D1", "type": "Device"}
                ]
            }
        });
        let err = Graph::from_canonical_bytes(serde_json::to_vec(&duplicated).unwrap().as_slice())
            .unwrap_err();
        assert_eq!(err.code, codes::KEY_001);
        assert_eq!(err.subject.as_deref(), Some("pv:Device/D1"));

        // 坏 datatype ⇒ ONTO-STORE-001（不猜、不静默降级成 string）。
        let bad_datatype = json!({
            "format": 1,
            "model": {
                "schema": {
                    "default_namespace": "pv",
                    "properties": [
                        {"id": "pv:D.a", "owner_type": "pv:D", "name": "a",
                         "datatype": {"weird": "x"}}
                    ]
                }
            }
        });
        assert_eq!(
            Graph::from_canonical_bytes(
                serde_json::to_vec(&bad_datatype).unwrap().as_slice()
            )
            .unwrap_err()
            .code,
            codes::STORE_001
        );
    }

    // 用例 11：属性注册表进字节，且带类型名的数据类型不被压扁（裁决 4）。
    #[test]
    fn graph_canonical_bytes_carry_schema_properties() {
        let graph = rich_graph(false);
        let doc: Value = serde_json::from_slice(&graph.to_canonical_bytes().unwrap()).unwrap();
        let properties = doc["model"]["schema"]["properties"].as_array().unwrap();
        assert_eq!(properties.len(), 3, "{properties:?}");
        // 键序 = 限定名字典序：capacity < kind < sn
        assert_eq!(properties[0]["id"], "pv:Device.capacity");
        assert_eq!(properties[0]["datatype"], json!("decimal"));
        assert_eq!(properties[0]["required"], json!(true));
        assert_eq!(properties[0]["unit"], "kW");
        assert_eq!(properties[0]["range"], json!({"min": "0", "max": "100"}));
        assert_eq!(properties[1]["datatype"], json!({"enum": "pv:DeviceKind"}));
        assert_eq!(properties[1]["enum_values"], json!(["pv:DeviceKind/A"]));
        assert_eq!(properties[2]["datatype"], json!("string"));
        assert_eq!(
            properties[2]["span"],
            json!({"file": "model.onto", "line": 4, "column": 3})
        );

        // 声明级 span 在 types 里也明写（Device 那条非 null，其余为 null 而非缺键）。
        let types = doc["model"]["schema"]["types"].as_array().unwrap();
        let device = types
            .iter()
            .find(|t| t["id"] == "pv:Device")
            .expect("Device 必须在 types 里");
        assert_eq!(
            device["span"],
            json!({"file": "model.onto", "line": 3, "column": 1})
        );
        let station = types
            .iter()
            .find(|t| t["id"] == "pv:Station")
            .expect("Station 必须在 types 里");
        assert_eq!(station["span"], Value::Null);
    }
}
