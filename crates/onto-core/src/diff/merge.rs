//! 三方合并（02 §7.3；04 AC-10）。
//!
//! 规则（逐条对应 02 §7.3 的原文）：
//! - 「不同主体的修改自动合并」 ⇒ 记录级三方比较；
//! - 「同一主体同一字段的不同值记为冲突」 ⇒ 字段级三方比较，
//!   三方互不相同时产出一条 [`Conflict`]；
//! - 「同一关系两端基数冲突记为冲突」 ⇒ `src_card` / `dst_card` 就是普通字段，
//!   走同一套字段级比较，不另写分支；
//! - 「schema 破坏性修改与实例修改同时出现时记为冲突」 ⇒ 合并完成后做一次
//!   **破坏性检查**（[`destructive_conflicts`]）：一侧删掉类型 / 关系签名 / 属性定义，
//!   另一侧的实例还在用它，就是冲突；
//! - 「v1 不自动选择赢家」 ⇒ 有冲突时**不产出合并结果**（`merged == None`），
//!   不挑赢家、也不「挑一半」。
//!
//! 删除与修改的交叉（一侧删、另一侧改）同样按冲突处理——静默选一侧就是
//! 「自动选择赢家」。
//!
//! 冲突的两份形态：结构化（[`Conflict`]）与诊断（[`Conflict::to_diagnostic`]，
//! 码固定 `ONTO-CONFLICT-001`，带 `subject` / 三方值 / 机读尾缀）。下游应读结构化字段。
//!
//! 冲突对象自带机读位置 [`Conflict::path`]（`entity:pv:Station/ST-1`，字段级再接
//! `/properties.capacity`）。03 §2.2 只写了 `--json`／`--summary`，没有规定冲突位置字段；
//! 没有它，「哪一处冲突」只能解析 message——那正是 03 §3.2 裁决 15 禁止的做法。

use serde_json::{json, Map, Value};

use crate::api::{codes, Diagnostic, ModelView, OntoError};
use crate::graph::Graph;

use super::model::{key_union, Group, ModelRecords};

/// 一条合并冲突：主体 + 字段 + 三方值。
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    /// 记录组（`entity` / `schema.type` / `schema.relation` / …）。
    pub group: Group,
    /// 记录 ID（稳定标识 / 限定名 / 断言三元组）。
    pub id: String,
    /// 冲突字段（点分路径）；整条记录级冲突（删/改交叉）为空串。
    pub field: String,
    pub base: Value,
    pub ours: Value,
    pub theirs: Value,
}

impl Conflict {
    /// 机读冲突位置：记录级 `<组>:<稳定 ID>`（如 `entity:pv:Station/ST-1`），
    /// 字段级再接 `/<点分字段>`（如 `entity:pv:Device/D1/properties.capacity`）。
    ///
    /// 与诊断文本无关：判据读这个字段，不解析 message（03 §3.2 裁决 15）。
    pub fn path(&self) -> String {
        let head = format!("{}:{}", self.group.as_str(), self.id);
        if self.field.is_empty() {
            head
        } else {
            format!("{head}/{}", self.field)
        }
    }

    /// 结构形态（判据应读这个，不解析诊断文本）。
    pub fn to_json(&self) -> Value {
        json!({
            "code": codes::CONFLICT_001,
            "path": self.path(),
            "group": self.group.as_str(),
            "id": self.id,
            "field": self.field,
            "base": self.base,
            "ours": self.ours,
            "theirs": self.theirs,
        })
    }

    /// 排序键：组序 + ID + 字段（保证冲突顺序确定）。
    pub fn sort_key(&self) -> String {
        format!(
            "{:?}\u{1}{}\u{1}{}",
            self.group, self.id, self.field
        )
    }

    /// 诊断形态（`ONTO-CONFLICT-001`，03 §4 已列码）。
    ///
    /// 文本尾部带机读尾缀 ` | field=<f> base=<json> ours=<json> theirs=<json>`，
    /// 与 `ONTO-CYCLE-001` 的 ` | path=…` 同一思路（03 §3.2 裁决 15）：
    /// 需要判「三方值是否明确」的判据不必解析中文话术。
    pub fn to_diagnostic(&self) -> Diagnostic {
        let text = |value: &Value| serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned());
        let field = if self.field.is_empty() {
            "(record)".to_owned()
        } else {
            self.field.clone()
        };
        let (base, ours, theirs) = (text(&self.base), text(&self.ours), text(&self.theirs));
        Diagnostic::error(
            codes::CONFLICT_001,
            format!(
                "合并冲突 {} {} 字段 {field}：base={base} ours={ours} theirs={theirs} | field={field} base={base} ours={ours} theirs={theirs}",
                self.group.as_str(),
                self.id
            ),
        )
        .with_subject(self.id.clone())
        .with_hint("显式选择一侧的值后重新合并；v1 不自动选择赢家（02 §7.3）")
    }
}

/// 合并结果。
#[derive(Clone, Debug)]
pub struct MergeOutcome {
    /// 合并后的图；有冲突时为 `None`（不自动选择赢家，02 §7.3）。
    pub merged: Option<Graph>,
    /// 合并后的 `model` 对象（与 `merged` 同时存在/同时缺失）。
    pub merged_model: Option<Value>,
    /// 冲突，按（组序、ID、字段）排序。
    pub conflicts: Vec<Conflict>,
}

impl MergeOutcome {
    pub fn has_conflicts(&self) -> bool {
        !self.conflicts.is_empty()
    }

    /// 诊断形态：每条冲突一条 `ONTO-CONFLICT-001`。调用方必须并入信封（R4）。
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.conflicts
            .iter()
            .map(Conflict::to_diagnostic)
            .collect()
    }

    /// `data` 段：`{"conflicts": [...], "clean": bool}`。
    pub fn conflicts_json(&self) -> Value {
        let conflicts: Vec<Value> = self.conflicts.iter().map(Conflict::to_json).collect();
        json!({
            "clean": self.conflicts.is_empty(),
            "conflicts": conflicts,
        })
    }

    /// 合并结果的规范字节；有冲突或未产出结果时为 `Ok(None)`。
    pub fn merged_canonical_bytes(&self) -> Result<Option<Vec<u8>>, OntoError> {
        self.merged
            .as_ref()
            .map(ModelView::to_canonical_bytes)
            .transpose()
    }
}

/// 三方合并：`base` 是共同祖先，`ours` / `theirs` 是两侧。
///
/// 返回 `Err` 只在「记录无法还原成图」时发生（坏字节类问题，`ONTO-STORE-001`）；
/// 语义冲突一律走 [`MergeOutcome::conflicts`]，不借错误通道。
pub fn merge3(base: &Graph, ours: &Graph, theirs: &Graph) -> Result<MergeOutcome, OntoError> {
    let base_records = ModelRecords::of(base);
    let ours_records = ModelRecords::of(ours);
    let theirs_records = ModelRecords::of(theirs);

    let mut conflicts: Vec<Conflict> = Vec::new();
    let mut merged = ModelRecords::empty();
    for group in Group::all() {
        let keys = key_union(
            base_records.group(group),
            ours_records.group(group),
            theirs_records.group(group),
        );
        for key in keys {
            let merged_record = merge_record(
                group,
                key,
                base_records.group(group).get(key),
                ours_records.group(group).get(key),
                theirs_records.group(group).get(key),
                &mut conflicts,
            );
            if let Some(record) = merged_record {
                merged.group_mut(group).insert(key.to_owned(), record);
            }
        }
    }

    // schema 破坏性修改 × 实例修改（02 §7.3 最后一条）。
    conflicts.extend(destructive_conflicts(
        &base_records,
        &ours_records,
        &theirs_records,
    ));
    conflicts.sort_by_key(Conflict::sort_key);

    if !conflicts.is_empty() {
        return Ok(MergeOutcome {
            merged: None,
            merged_model: None,
            conflicts,
        });
    }

    let model = merged.to_model_json();
    let graph = Graph::from_canonical_value(&model)?;
    Ok(MergeOutcome {
        merged: Some(graph),
        merged_model: Some(model),
        conflicts,
    })
}

/// 单条记录的三方合并；返回 `None` = 合并结果里没有这条记录。
fn merge_record(
    group: Group,
    id: &str,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    conflicts: &mut Vec<Conflict>,
) -> Option<Value> {
    match (base, ours, theirs) {
        // 两侧都删了。
        (_, None, None) => None,
        // 只有 ours 侧还有这条记录。
        (_, Some(ours_value), None) => match base {
            // ours 没改、theirs 删了 ⇒ 删。
            Some(base_value) if base_value == ours_value => None,
            // ours 新增、theirs 未动 ⇒ 保留 ours。
            None => Some(ours_value.clone()),
            // 一侧删、一侧改 ⇒ 冲突（删/改交叉）。
            Some(base_value) => {
                conflicts.push(Conflict {
                    group,
                    id: id.to_owned(),
                    field: String::new(),
                    base: base_value.clone(),
                    ours: ours_value.clone(),
                    theirs: Value::Null,
                });
                None
            }
        },
        // 只有 theirs 侧还有这条记录。
        (_, None, Some(theirs_value)) => match base {
            Some(base_value) if base_value == theirs_value => None,
            None => Some(theirs_value.clone()),
            Some(base_value) => {
                conflicts.push(Conflict {
                    group,
                    id: id.to_owned(),
                    field: String::new(),
                    base: base_value.clone(),
                    ours: Value::Null,
                    theirs: theirs_value.clone(),
                });
                None
            }
        },
        // 两侧都还在。
        (Some(base_value), Some(ours_value), Some(theirs_value)) => {
            if ours_value == theirs_value {
                Some(ours_value.clone())
            } else if ours_value == base_value {
                Some(theirs_value.clone())
            } else if theirs_value == base_value {
                Some(ours_value.clone())
            } else {
                merge_fields(group, id, Some(base_value), ours_value, theirs_value, conflicts)
            }
        }
        // 两侧都新增：基线视为空对象，逐字段三方比较。
        (None, Some(ours_value), Some(theirs_value)) => {
            if ours_value == theirs_value {
                Some(ours_value.clone())
            } else {
                merge_fields(group, id, None, ours_value, theirs_value, conflicts)
            }
        }
    }
}

/// 字段级三方合并（递归进对象，冲突落到最内层字段路径）。
fn merge_fields(
    group: Group,
    id: &str,
    base: Option<&Value>,
    ours: &Value,
    theirs: &Value,
    conflicts: &mut Vec<Conflict>,
) -> Option<Value> {
    merge_at(group, id, "", base, ours, theirs, conflicts)
}

/// 在 `prefix` 这一层的三方合并；返回 `None` = 这一层有冲突/无法合并。
fn merge_at(
    group: Group,
    id: &str,
    prefix: &str,
    base: Option<&Value>,
    ours: &Value,
    theirs: &Value,
    conflicts: &mut Vec<Conflict>,
) -> Option<Value> {
    // 只有一侧变了 ⇒ 取变的那侧（这是「不同主体/不同字段自动合并」的全部机制）。
    if let Some(base_value) = base {
        if base_value == ours {
            return Some(theirs.clone());
        }
        if base_value == theirs {
            return Some(ours.clone());
        }
    }
    if ours == theirs {
        return Some(ours.clone());
    }

    // 两侧都是对象 ⇒ 逐键递归，冲突路径用 `.` 连到最内层。
    if let (Value::Object(ours_map), Value::Object(theirs_map)) = (ours, theirs) {
        let base_map = base.and_then(Value::as_object);
        let mut keys: Vec<&str> = ours_map.keys().map(String::as_str).collect();
        keys.extend(theirs_map.keys().map(String::as_str));
        if let Some(map) = base_map {
            keys.extend(map.keys().map(String::as_str));
        }
        keys.sort_unstable();
        keys.dedup();

        let mut merged = Map::new();
        let mut conflicted = false;
        for key in keys {
            let ours_value = ours_map.get(key);
            let theirs_value = theirs_map.get(key);
            // 两侧都没有这个键：不必凭空造键。
            if ours_value.is_none() && theirs_value.is_none() {
                continue;
            }
            let path = if prefix.is_empty() {
                key.to_owned()
            } else {
                format!("{prefix}.{key}")
            };
            let merged_value = merge_at(
                group,
                id,
                &path,
                base_map.and_then(|map| map.get(key)),
                &ours_value.cloned().unwrap_or(Value::Null),
                &theirs_value.cloned().unwrap_or(Value::Null),
                conflicts,
            );
            match merged_value {
                Some(value) => merged.insert(key.to_owned(), value),
                None => {
                    conflicted = true;
                    None
                }
            };
        }
        return if conflicted {
            None
        } else {
            Some(Value::Object(merged))
        };
    }

    // 标量/数组/类型不同的值：三方互不相同 ⇒ 冲突（不挑赢家）。
    conflicts.push(Conflict {
        group,
        id: id.to_owned(),
        field: prefix.to_owned(),
        base: base.cloned().unwrap_or(Value::Null),
        ours: ours.clone(),
        theirs: theirs.clone(),
    });
    None
}

/// 破坏性 schema 修改 × 实例修改（02 §7.3 最后一条）。
///
/// 判据：某一侧**删掉**了类型 / 关系签名 / 属性定义，而**另一侧**的实例
/// 仍在用它 ⇒ 冲突。只按限定名相等判定（不含继承后代）；继承链上的破坏性删除
/// 需要单独的判据，本函数不假装覆盖。
fn destructive_conflicts(
    base: &ModelRecords,
    ours: &ModelRecords,
    theirs: &ModelRecords,
) -> Vec<Conflict> {
    let mut out = Vec::new();

    // 1) 类型定义被删，而另一侧还有该类型的实体。
    for (id, base_record) in base.group(Group::Type) {
        let ours_removed = !ours.group(Group::Type).contains_key(id);
        let theirs_removed = !theirs.group(Group::Type).contains_key(id);
        if !ours_removed && !theirs_removed {
            continue;
        }
        let used_by_ours = uses_type(ours, id);
        let used_by_theirs = uses_type(theirs, id);
        if (ours_removed && used_by_theirs) || (theirs_removed && used_by_ours) {
            out.push(Conflict {
                group: Group::Type,
                id: id.clone(),
                field: String::new(),
                base: base_record.clone(),
                ours: if ours_removed {
                    Value::Null
                } else {
                    ours.group(Group::Type)
                        .get(id)
                        .cloned()
                        .unwrap_or(Value::Null)
                },
                theirs: if theirs_removed {
                    Value::Null
                } else {
                    theirs
                        .group(Group::Type)
                        .get(id)
                        .cloned()
                        .unwrap_or(Value::Null)
                },
            });
        }
    }

    // 2) 关系签名被删，而另一侧还有该关系类型的实例。
    for (id, base_record) in base.group(Group::RelationDef) {
        let ours_removed = !ours.group(Group::RelationDef).contains_key(id);
        let theirs_removed = !theirs.group(Group::RelationDef).contains_key(id);
        if !ours_removed && !theirs_removed {
            continue;
        }
        let used_by_ours = uses_relation(ours, id);
        let used_by_theirs = uses_relation(theirs, id);
        if (ours_removed && used_by_theirs) || (theirs_removed && used_by_ours) {
            out.push(Conflict {
                group: Group::RelationDef,
                id: id.clone(),
                field: String::new(),
                base: base_record.clone(),
                ours: if ours_removed {
                    Value::Null
                } else {
                    ours.group(Group::RelationDef)
                        .get(id)
                        .cloned()
                        .unwrap_or(Value::Null)
                },
                theirs: if theirs_removed {
                    Value::Null
                } else {
                    theirs
                        .group(Group::RelationDef)
                        .get(id)
                        .cloned()
                        .unwrap_or(Value::Null)
                },
            });
        }
    }

    // 3) 属性定义被删，而另一侧该类型（同名）的实例上还有这个属性值。
    for (id, base_record) in base.group(Group::Property) {
        let ours_removed = !ours.group(Group::Property).contains_key(id);
        let theirs_removed = !theirs.group(Group::Property).contains_key(id);
        if !ours_removed && !theirs_removed {
            continue;
        }
        let owner = owner_of_property(id);
        let name = property_name(id);
        let used_by_ours = uses_property(ours, &owner, &name);
        let used_by_theirs = uses_property(theirs, &owner, &name);
        if (ours_removed && used_by_theirs) || (theirs_removed && used_by_ours) {
            out.push(Conflict {
                group: Group::Property,
                id: id.clone(),
                field: String::new(),
                base: base_record.clone(),
                ours: if ours_removed {
                    Value::Null
                } else {
                    ours.group(Group::Property)
                        .get(id)
                        .cloned()
                        .unwrap_or(Value::Null)
                },
                theirs: if theirs_removed {
                    Value::Null
                } else {
                    theirs
                        .group(Group::Property)
                        .get(id)
                        .cloned()
                        .unwrap_or(Value::Null)
                },
            });
        }
    }

    out
}

fn uses_type(records: &ModelRecords, type_id: &str) -> bool {
    let namespace = records.default_namespace();
    records.group(Group::Entity).values().any(|entity| {
        entity
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|name| qualify(&namespace, name) == type_id)
    })
}

fn uses_relation(records: &ModelRecords, relation_id: &str) -> bool {
    let namespace = records.default_namespace();
    records.group(Group::Relation).values().any(|relation| {
        relation
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|name| qualify(&namespace, name) == relation_id)
    })
}

fn uses_property(records: &ModelRecords, owner_type: &str, property: &str) -> bool {
    let namespace = records.default_namespace();
    records.group(Group::Entity).values().any(|entity| {
        let type_matches = entity
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|name| qualify(&namespace, name) == owner_type);
        type_matches
            && entity
                .get("properties")
                .and_then(Value::as_object)
                .is_some_and(|map| map.contains_key(property))
    })
}

fn qualify(namespace: &str, name: &str) -> String {
    if name.contains(':') || namespace.is_empty() {
        name.to_owned()
    } else {
        format!("{namespace}:{name}")
    }
}

/// 属性定义的所属类型（`pv:Device.sn` → `pv:Device`）。
fn owner_of_property(id: &str) -> String {
    match id.split_once('.') {
        Some((owner, _)) => owner.to_owned(),
        None => String::new(),
    }
}

/// 属性名（`pv:Device.sn` → `sn`）。
fn property_name(id: &str) -> String {
    match id.split_once('.') {
        Some((_, name)) => name.to_owned(),
        None => id.to_owned(),
    }
}
