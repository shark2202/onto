//! 快照的规范字节形态（02-设计.md §6.1：`snapshot.json` 是派生结果，可哈希、可重建）。
//!
//! 规范字节 = `serde_json` 紧凑序列化（`serde_json::Map` 默认按 BTreeMap 排序键）+ 末尾单个换行。
//! 同一 `serde_json::Value` 必然产生同一串字节，所以快照可哈希、可逐字节比较。

use serde_json::{Map, Value};

use crate::api::{ModelView, OntoError};

/// 快照格式版本；不认识的值按 `ONTO-STORE-001` 拒绝，不猜。
pub const SNAPSHOT_FORMAT: u32 = 1;

/// 能产出规范快照字节的模型视图。
///
/// W0 冻结的 `api::ModelView` 是空 trait；Q-11 裁决后它有了
/// `to_canonical_bytes()`，本 trait 保留为**快照形态**的专用入口（把 `model` 包进
/// `{"format":1,...}` 并校验），而 `to_canonical_bytes` 是 `ModelView` 的一等方法。
/// 两者对 `SnapshotModel` 是同一个产出（见下方的 impl）。
pub trait SnapshotView: ModelView {
    /// 规范快照字节（确定性、可直接哈希）。
    fn to_snapshot_bytes(&self) -> Result<Vec<u8>, OntoError>;
}

/// 规范快照的内存形态：一个带 `format` 的 JSON 对象。
///
/// ```json
/// { "format": 1, "model": { ... } }
/// ```
///
/// `model` 是模型自身的内容，本层不解释它（解释权在内核 schema/graph）。
#[derive(Clone, Debug)]
pub struct SnapshotModel {
    doc: Value,
}

impl SnapshotModel {
    /// 从 JSON 对象构造；`format` 必须是 [`SNAPSHOT_FORMAT`]。
    pub fn from_value(value: Value) -> Result<Self, OntoError> {
        let Value::Object(doc) = value else {
            return Err(OntoError::store("快照必须是 JSON 对象").with_hint(
                "顶层形态固定为 {\"format\":1,\"model\":{...}}，见 02-设计.md §6.1",
            ));
        };
        match doc.get("format") {
            Some(Value::Number(n)) if n.as_u64() == Some(SNAPSHOT_FORMAT as u64) => {}
            Some(other) => {
                return Err(OntoError::store(format!(
                    "快照格式版本不支持: {other}（只认 {SNAPSHOT_FORMAT}）"
                ))
                .with_hint("快照是派生结果，请从源重建：onto eval model.onto"))
            }
            None => {
                return Err(
                    OntoError::store("快照缺少 format 字段").with_hint("快照已损坏，请从源重建")
                )
            }
        }
        if !doc.contains_key("model") {
            return Err(OntoError::store("快照缺少 model 字段").with_hint("快照已损坏，请从源重建"));
        }
        Ok(Self {
            doc: Value::Object(doc),
        })
    }

    /// 从字节解析（`load` 与 `tx::stage` 共用同一条校验）。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, OntoError> {
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|e| OntoError::store(format!("快照 JSON 解析失败: {e}")))?;
        Self::from_value(value)
    }

    /// 用模型内容构造（`model` 不解释）。
    pub fn with_model(model: Value) -> Self {
        let mut doc = Map::new();
        doc.insert("format".to_string(), Value::from(SNAPSHOT_FORMAT));
        doc.insert("model".to_string(), model);
        Self {
            doc: Value::Object(doc),
        }
    }

    /// 只读访问整个文档。
    pub fn to_value(&self) -> &Value {
        &self.doc
    }

    /// 只读访问 `model` 部分。
    pub fn model(&self) -> &Value {
        self.doc
            .get("model")
            .expect("from_value 已校验 model 存在")
    }

    /// 格式版本（构造时已校验，恒为 [`SNAPSHOT_FORMAT`]）。
    pub fn format(&self) -> u32 {
        SNAPSHOT_FORMAT
    }
}

impl ModelView for SnapshotModel {
    /// Q-11 裁决 1：规范字节就是快照字节（本层原本就有这条派生，无需另算）。
    fn to_canonical_bytes(&self) -> Result<Vec<u8>, OntoError> {
        self.to_snapshot_bytes()
    }
}

impl SnapshotView for SnapshotModel {
    fn to_snapshot_bytes(&self) -> Result<Vec<u8>, OntoError> {
        let mut bytes = serde_json::to_vec(&self.doc)
            .map_err(|e| OntoError::internal(format!("快照序列化失败: {e}")))?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn store_snapshot_canonical_bytes_are_key_sorted_and_stable() {
        let a = SnapshotModel::with_model(json!({"b": 2, "a": 1}));
        let b = SnapshotModel::with_model(json!({"a": 1, "b": 2}));
        let ba = a.to_snapshot_bytes().unwrap();
        let bb = b.to_snapshot_bytes().unwrap();
        assert_eq!(ba, bb, "键序不同的同一内容必须产出同一串字节");
        assert_eq!(&ba[ba.len() - 1..], b"\n");
        assert!(String::from_utf8(ba.clone()).unwrap().contains("\"a\":1,\"b\":2"));
        // 往返：字节 → 模型 → 字节
        let back = SnapshotModel::from_bytes(&ba).unwrap();
        assert_eq!(back.to_snapshot_bytes().unwrap(), ba);
    }

    #[test]
    fn store_snapshot_rejects_bad_shape() {
        assert_eq!(
            SnapshotModel::from_bytes(b"{").unwrap_err().code,
            crate::api::codes::STORE_001
        );
        assert_eq!(
            SnapshotModel::from_bytes(b"[]").unwrap_err().code,
            crate::api::codes::STORE_001
        );
        assert_eq!(
            SnapshotModel::from_bytes(br#"{"format":2,"model":{}}"#)
                .unwrap_err()
                .code,
            crate::api::codes::STORE_001
        );
        assert_eq!(
            SnapshotModel::from_bytes(br#"{"format":1}"#).unwrap_err().code,
            crate::api::codes::STORE_001
        );
    }
}
