//! 输出信封（03-接口与命令.md §3.1）。

use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::diagnostic::Diagnostic;

/// 信封的 `meta` 字段。**不含时间戳**（03 §3.1）；`--trace` 模式才追加
/// `duration_ms` 与 `trace_id`，且该模式不承诺字节确定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    /// 工具名，固定 `onto`。
    pub tool: String,
    /// CLI 版本。
    pub version: String,
    /// 模型格式版本。
    pub model_format: String,
}

impl Meta {
    /// 构造 meta。
    pub fn new(
        tool: impl Into<String>,
        version: impl Into<String>,
        model_format: impl Into<String>,
    ) -> Self {
        Self { tool: tool.into(), version: version.into(), model_format: model_format.into() }
    }
}

impl Default for Meta {
    fn default() -> Self {
        Self {
            tool: "onto".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            model_format: "0.1".to_string(),
        }
    }
}

impl Serialize for Meta {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(3))?;
        m.serialize_entry("tool", &self.tool)?;
        m.serialize_entry("version", &self.version)?;
        m.serialize_entry("model_format", &self.model_format)?;
        m.end()
    }
}

impl<'de> Deserialize<'de> for Meta {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        enum Field {
            Tool,
            Version,
            ModelFormat,
            Other,
        }

        impl<'de> Deserialize<'de> for Field {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct FieldVisitor;

                impl<'de> Visitor<'de> for FieldVisitor {
                    type Value = Field;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("meta 的字段名")
                    }

                    fn visit_str<E: de::Error>(self, v: &str) -> Result<Field, E> {
                        Ok(match v {
                            "tool" => Field::Tool,
                            "version" => Field::Version,
                            "model_format" => Field::ModelFormat,
                            _ => Field::Other,
                        })
                    }
                }

                d.deserialize_identifier(FieldVisitor)
            }
        }

        struct MetaVisitor;

        impl<'de> Visitor<'de> for MetaVisitor {
            type Value = Meta;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("meta 对象")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Meta, A::Error> {
                let mut out = Meta::default();
                while let Some(k) = m.next_key()? {
                    match k {
                        Field::Tool => out.tool = m.next_value()?,
                        Field::Version => out.version = m.next_value()?,
                        Field::ModelFormat => out.model_format = m.next_value()?,
                        // meta 允许扩展（--trace 追加字段），未知键忽略。
                        Field::Other => {
                            m.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(out)
            }
        }

        d.deserialize_map(MetaVisitor)
    }
}

/// 统一的 JSON 输出信封。
///
/// ```json
/// { "ok": true, "data": {}, "diagnostics": [], "meta": { ... } }
/// ```
///
/// 语义约束（03 §3.1）：
/// - `ok` 只在**没有 error 级诊断**时为 true —— 用 [`Envelope::new`] 构造时自动计算。
/// - `diagnostics` 始终存在，成功时为空数组。
/// - `data` 的结构由命令决定；为 `None` 时不输出该键。
/// - 默认不包含时间戳、随机 ID、耗时等不确定字段。
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    pub ok: bool,
    /// 命令数据；`None` 表示无数据字段。
    pub data: Option<Value>,
    pub diagnostics: Vec<Diagnostic>,
    pub meta: Meta,
}

/// 信封的别名（文档里也称为 Report）。
pub type Report = Envelope;

impl Envelope {
    /// 由数据与诊断构造，`ok` 按"没有 error 级诊断"自动计算。
    pub fn new(data: Option<Value>, diagnostics: Vec<Diagnostic>) -> Self {
        let ok = !diagnostics.iter().any(Diagnostic::is_error);
        Self { ok, data, diagnostics, meta: Meta::default() }
    }

    /// 成功信封：无诊断。
    pub fn success(data: Option<Value>) -> Self {
        Self::new(data, Vec::new())
    }

    /// 失败信封：只有诊断，无数据。
    pub fn failure(diagnostics: Vec<Diagnostic>) -> Self {
        Self::new(None, diagnostics)
    }

    /// 单条诊断构成的失败信封。
    pub fn error(diagnostic: Diagnostic) -> Self {
        Self::failure(vec![diagnostic])
    }

    /// 覆盖 meta（例如入口层注入版本）。
    pub fn with_meta(mut self, meta: Meta) -> Self {
        self.meta = meta;
        self
    }

    /// 按当前 diagnostics 重算 `ok`；用于诊断被外部追加/过滤之后。
    pub fn recompute_ok(mut self) -> Self {
        self.ok = !self.diagnostics.iter().any(Diagnostic::is_error);
        self
    }

    /// 序列化为 03 §3.1 的 JSON 对象。
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("Envelope 只含可序列化字段")
    }

    /// 序列化为 JSON 文本（单行，供 `--json` 输出）。
    pub fn to_json_string(&self) -> String {
        serde_json::to_string(self).expect("Envelope 只含可序列化字段")
    }
}

impl Serialize for Envelope {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("ok", &self.ok)?;
        if let Some(data) = &self.data {
            m.serialize_entry("data", data)?;
        }
        m.serialize_entry("diagnostics", &self.diagnostics)?;
        m.serialize_entry("meta", &self.meta)?;
        m.end()
    }
}

impl<'de> Deserialize<'de> for Envelope {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        enum Field {
            Ok,
            Data,
            Diagnostics,
            Meta,
            Other,
        }

        impl<'de> Deserialize<'de> for Field {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct FieldVisitor;

                impl<'de> Visitor<'de> for FieldVisitor {
                    type Value = Field;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("信封的字段名")
                    }

                    fn visit_str<E: de::Error>(self, v: &str) -> Result<Field, E> {
                        Ok(match v {
                            "ok" => Field::Ok,
                            "data" => Field::Data,
                            "diagnostics" => Field::Diagnostics,
                            "meta" => Field::Meta,
                            _ => Field::Other,
                        })
                    }
                }

                d.deserialize_identifier(FieldVisitor)
            }
        }

        struct EnvelopeVisitor;

        impl<'de> Visitor<'de> for EnvelopeVisitor {
            type Value = Envelope;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("信封对象")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Envelope, A::Error> {
                let mut ok: Option<bool> = None;
                let mut data: Option<Value> = None;
                let mut diagnostics: Option<Vec<Diagnostic>> = None;
                let mut meta: Option<Meta> = None;
                while let Some(k) = m.next_key()? {
                    match k {
                        Field::Ok => ok = Some(m.next_value()?),
                        Field::Data => data = Some(m.next_value()?),
                        Field::Diagnostics => diagnostics = Some(m.next_value()?),
                        Field::Meta => meta = Some(m.next_value()?),
                        // 未知键忽略（--trace 会追加字段）。
                        Field::Other => {
                            m.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(Envelope {
                    ok: ok.unwrap_or(true),
                    data,
                    diagnostics: diagnostics.unwrap_or_default(),
                    meta: meta.unwrap_or_default(),
                })
            }
        }

        d.deserialize_map(EnvelopeVisitor)
    }
}
