//! 源位置。

use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 源文件中的一段位置，行列均为 **1 基**。
///
/// 序列化为 03-接口与命令.md §3.2 的 `span` 对象：
/// `{"file": "model.onto", "line": 88, "column": 5}`。Rust 字段 `col` 对应 JSON 键
/// `column`（与文档一致），反序列化同时接受 `col` 与 `column`。
///
/// `len` 是可选元数据（该位置覆盖的字符数），**为 0 时不出现在 JSON 中**，
/// 这样默认输出与文档示例的键集合完全一致。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceSpan {
    /// 相对于 `--root` 的源文件路径（03 §1.2：输出中不出现绝对路径）。
    pub file: String,
    /// 1 基行号。
    pub line: u32,
    /// 1 基列号。
    pub col: u32,
    /// 覆盖的字符数；0 表示未给出。
    pub len: u32,
}

impl SourceSpan {
    /// 构造一个源位置；`len` 为 0（表示未给出覆盖长度）。
    pub fn new(file: impl Into<String>, line: u32, col: u32) -> Self {
        Self { file: file.into(), line, col, len: 0 }
    }

    /// 补上覆盖长度。
    pub fn with_len(mut self, len: u32) -> Self {
        self.len = len;
        self
    }
}

impl fmt::Display for SourceSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.col)
    }
}

impl Serialize for SourceSpan {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(if self.len == 0 { 3 } else { 4 }))?;
        m.serialize_entry("file", &self.file)?;
        m.serialize_entry("line", &self.line)?;
        m.serialize_entry("column", &self.col)?;
        if self.len != 0 {
            m.serialize_entry("len", &self.len)?;
        }
        m.end()
    }
}

impl<'de> Deserialize<'de> for SourceSpan {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        enum Field {
            File,
            Line,
            Column,
            Len,
        }

        impl<'de> Deserialize<'de> for Field {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct FieldVisitor;

                impl<'de> Visitor<'de> for FieldVisitor {
                    type Value = Field;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("SourceSpan 的字段名")
                    }

                    fn visit_str<E: de::Error>(self, v: &str) -> Result<Field, E> {
                        match v {
                            "file" => Ok(Field::File),
                            "line" => Ok(Field::Line),
                            "column" | "col" => Ok(Field::Column),
                            "len" => Ok(Field::Len),
                            other => Err(E::unknown_field(
                                other,
                                &["file", "line", "column", "len"],
                            )),
                        }
                    }
                }

                d.deserialize_identifier(FieldVisitor)
            }
        }

        struct SpanVisitor;

        impl<'de> Visitor<'de> for SpanVisitor {
            type Value = SourceSpan;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("SourceSpan 对象")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<SourceSpan, A::Error> {
                let mut file: Option<String> = None;
                let mut line: Option<u32> = None;
                let mut col: Option<u32> = None;
                let mut len: Option<u32> = None;
                while let Some(k) = m.next_key()? {
                    match k {
                        Field::File => file = Some(m.next_value()?),
                        Field::Line => line = Some(m.next_value()?),
                        Field::Column => col = Some(m.next_value()?),
                        Field::Len => len = Some(m.next_value()?),
                    }
                }
                Ok(SourceSpan {
                    file: file.ok_or_else(|| <A::Error as de::Error>::missing_field("file"))?,
                    line: line.ok_or_else(|| <A::Error as de::Error>::missing_field("line"))?,
                    col: col.ok_or_else(|| <A::Error as de::Error>::missing_field("column"))?,
                    len: len.unwrap_or(0),
                })
            }
        }

        d.deserialize_map(SpanVisitor)
    }
}
