//! diff 与三方合并（02 §7.2、§7.3；04 AC-10）。
//!
//! brief #184 的边界：只有**自由函数**，不 impl 任何 `api` trait（R2），不碰 CLI
//! （`crates/onto-cli/**` 是 LOCK）——入口层把 [`Diff::to_json`] /
//! [`MergeOutcome::conflicts_json`] 塞进 03 §3.1 的信封即可。
//!
//! # 比较的最小单位：记录
//!
//! diff 与 merge 共用同一套「记录」模型（[`Group`]）：把规范字节拆成 9 组按
//! **稳定 ID** 索引的记录，然后逐记录比。schema 与实例因此走同一条代码路径——
//! 不给 schema 单独写一套 diff（两套口径必然漂移）。
//!
//! | 组 | 记录 ID |
//! |---|---|
//! | `schema` | 恒为 `default_namespace` |
//! | `schema.namespace` | `prefix` |
//! | `schema.type` / `schema.property` / `schema.relation` / `schema.constraint` | `id` |
//! | `entity` / `relation` | 稳定标识 `id` |
//! | `assertion` | `subject` + 谓词 + 值的规范文本（改值 = 删除 + 新增，见下） |
//!
//! 断言的身份取「主体 + 谓词 + 值」三元组：一条断言就是一句陈述，把值改掉
//! 等于撤掉旧陈述、加上新陈述。这样同一主体可以并存多条不同谓词/值的断言，
//! 而不会互相顶掉。
//!
//! # 两条可见的取舍
//!
//! 1. **`span` 不参与比较，也不进合并结果**。`span` 是「这行声明在哪个文件的第几行」，
//!    是**位置**不是内容：两个不同源文件里的同一模型，内容相同而位置必然不同。
//!    合并后的模型是两个源文件的三方结果，任何一侧的行号对合并结果都不成立，
//!    因此合并结果里 `span` 为 `null`（不假装知道位置），`to_canonical_bytes()`
//!    会照常把它写成 `null`。
//! 2. **数组整体比较**（`labels` / `evidence_refs` / `params` / `enum_values` …）：
//!    元素位置敏感，长度或顺序变化如实报成整字段变化，不做「元素级拆分」——
//!    拆分会把「顺序变了」伪装成「删一个加一个」，信息反而更少。
//!
//! # 不静默覆盖
//!
//! 任何「三方都不同」的字段都产出 [`Conflict`]（`ONTO-CONFLICT-001`），并且
//! **不产出合并结果**（[`MergeOutcome::merged`] 为 `None`）：02 §7.3 明确
//! 「v1 不自动选择赢家，必须显式解决」。冲突同时给两份形态：
//! 结构化（`conflicts[].base/ours/theirs`）与诊断（`diagnostics()`）——
//! 下游读结构化字段，不要解析诊断的自由文本。

mod merge;
mod model;
mod value;

#[cfg(test)]
mod tests;

use serde_json::{json, Value};

use crate::api::OntoError;
use crate::graph::Graph;

pub use merge::{merge3, Conflict, MergeOutcome};
pub use model::Group;

/// 一条记录的变化类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Removed,
    Modified,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Removed => "removed",
            ChangeKind::Modified => "modified",
        }
    }
}

/// 记录内的一个字段变化（02 §7.2「属性级修改：字段、旧值、新值」）。
///
/// `field` 是点分路径：`properties.capacity`、`temporal.valid_from`、
/// `src_card`、`datatype.enum` …；一侧没有这个键时该侧记为 `null`
/// （02 §6.1 的 schema 各字段恒写，含 `null`，所以不会把「设为 null」与「删键」混淆）。
#[derive(Clone, Debug, PartialEq)]
pub struct FieldChange {
    pub field: String,
    pub base: Value,
    pub target: Value,
}

impl FieldChange {
    pub fn to_json(&self) -> Value {
        json!({
            "field": self.field,
            "base": self.base,
            "target": self.target,
        })
    }
}

/// 一条记录的变化。
#[derive(Clone, Debug, PartialEq)]
pub struct RecordChange {
    /// 记录组（`entity` / `schema.type` / …）。
    pub group: Group,
    /// 记录 ID（稳定标识 / 限定名 / 断言三元组）。
    pub id: String,
    pub kind: ChangeKind,
    /// `Modified` 时的字段级变化；`Added` / `Removed` 时为空（整条记录本身已足够）。
    pub fields: Vec<FieldChange>,
}

impl RecordChange {
    pub fn to_json(&self) -> Value {
        let fields: Vec<Value> = self.fields.iter().map(FieldChange::to_json).collect();
        json!({
            "group": self.group.as_str(),
            "id": self.id,
            "kind": self.kind.as_str(),
            "fields": fields,
        })
    }
}

/// 两个图的差异，按（组序、ID）排序 ⇒ 确定性。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diff {
    pub changes: Vec<RecordChange>,
}

impl Diff {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// （新增、删除、修改）记录数。
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut added = 0;
        let mut removed = 0;
        let mut modified = 0;
        for change in &self.changes {
            match change.kind {
                ChangeKind::Added => added += 1,
                ChangeKind::Removed => removed += 1,
                ChangeKind::Modified => modified += 1,
            }
        }
        (added, removed, modified)
    }

    /// `data` 段（03 §3.1 信封里的 `data`）。
    pub fn to_json(&self) -> Value {
        let changes: Vec<Value> = self.changes.iter().map(RecordChange::to_json).collect();
        let (added, removed, modified) = self.counts();
        json!({
            "changes": changes,
            "summary": {
                "added": added,
                "removed": removed,
                "modified": modified,
            },
        })
    }

    /// `--summary` 形态：只有计数。
    pub fn to_summary_json(&self) -> Value {
        let (added, removed, modified) = self.counts();
        json!({
            "summary": {
                "added": added,
                "removed": removed,
                "modified": modified,
            },
        })
    }

    /// 确定性字节（同一对输入两次调用必然相同）。
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, OntoError> {
        serde_json::to_vec(&self.to_json())
            .map_err(|e| OntoError::internal(format!("差异序列化失败: {e}")))
    }

    /// 从两组记录算差异。
    fn of_records(base: &model::ModelRecords, target: &model::ModelRecords) -> Diff {
        let mut changes = Vec::new();
        for group in Group::all() {
            let base_group = base.group(group);
            let target_group = target.group(group);
            for (key, target_value) in target_group {
                match base_group.get(key) {
                    None => changes.push(RecordChange {
                        group,
                        id: key.clone(),
                        kind: ChangeKind::Added,
                        fields: Vec::new(),
                    }),
                    Some(base_value) if base_value == target_value => {}
                    Some(base_value) => {
                        let mut fields = Vec::new();
                        value::collect_changes("", base_value, target_value, &mut fields);
                        changes.push(RecordChange {
                            group,
                            id: key.clone(),
                            kind: ChangeKind::Modified,
                            fields,
                        });
                    }
                }
            }
            for key in base_group.keys() {
                if !target_group.contains_key(key) {
                    changes.push(RecordChange {
                        group,
                        id: key.clone(),
                        kind: ChangeKind::Removed,
                        fields: Vec::new(),
                    });
                }
            }
        }
        Diff { changes }
    }
}

/// 两个图按稳定 ID 的差异（02 §7.2）。
pub fn diff(base: &Graph, target: &Graph) -> Diff {
    Diff::of_records(&model::ModelRecords::of(base), &model::ModelRecords::of(target))
}

/// 便捷判据：同一模型自比必然无差异（AC-07 / AC-10 的「差异报告为空」）。
pub fn diff_is_empty(base: &Graph, target: &Graph) -> bool {
    diff(base, target).is_empty()
}
