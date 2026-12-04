//! 诊断对象（03-接口与命令.md §3.2、02-设计.md §14.2）。

use std::fmt;
use std::str::FromStr;

use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::span::SourceSpan;

/// 诊断级别。JSON 取小写：`error` / `warning` / `info`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    /// 导致退出码 1（02 §14.3）。
    Error,
    /// 默认不影响退出码；`--strict` 时升级为 error。
    Warning,
    /// 仅提示。
    Info,
}

impl Severity {
    /// 文档中的小写取值。
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }

    /// 解析小写取值；接受 `error` / `warning` / `info`，其余返回 `None`。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "error" => Some(Severity::Error),
            "warning" => Some(Severity::Warning),
            "info" => Some(Severity::Info),
            _ => None,
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Severity {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Severity::parse(s).ok_or("severity 只能是 error、warning 或 info")
    }
}

impl Serialize for Severity {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Severity {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct SeverityVisitor;

        impl<'de> Visitor<'de> for SeverityVisitor {
            type Value = Severity;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("error、warning 或 info")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Severity, E> {
                Severity::parse(v)
                    .ok_or_else(|| E::invalid_value(de::Unexpected::Str(v), &"error/warning/info"))
            }
        }

        d.deserialize_str(SeverityVisitor)
    }
}

/// 一条诊断。
///
/// 结构对应 03 §3.2 的诊断对象。`span` 在运行时错误中可省略，`subject` 在 schema
/// 错误中可省略；省略即 `None`，序列化时该键不出现。
///
/// `code` 必须是 `ONTO-<AREA>-<NNN>` 形式（全大写、频道-族-序号），常量见
/// [`codes`](super::codes)。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// 稳定错误码，形如 `ONTO-PARSE-001`。
    pub code: String,
    pub severity: Severity,
    /// 面向人的说明；不得写入 stdout 自由文本，只走 `diagnostics` 数组。
    pub message: String,
    /// 主体 ID，如 `pv:Device/D1`。
    pub subject: Option<String>,
    /// 源位置；运行时错误可为 `None`。
    pub span: Option<SourceSpan>,
    /// 修复提示。
    pub hint: Option<String>,
}

impl Diagnostic {
    /// 构造一条诊断。
    pub fn new(
        code: impl Into<String>,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity,
            message: message.into(),
            subject: None,
            span: None,
            hint: None,
        }
    }

    /// error 级诊断。
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Error, message)
    }

    /// warning 级诊断。
    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Warning, message)
    }

    /// info 级诊断。
    pub fn info(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Info, message)
    }

    /// 附加主体 ID。
    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// 附加源位置。
    pub fn with_span(mut self, span: SourceSpan) -> Self {
        self.span = Some(span);
        self
    }

    /// 附加修复提示。
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// 是否为 error 级（决定退出码与信封 `ok`）。
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// `--strict` 语义：warning 升级为 error（02 §14.3）。
    pub fn escalated(mut self) -> Self {
        if self.severity == Severity::Warning {
            self.severity = Severity::Error;
        }
        self
    }

    /// 生成 03 §3.2 的 JSON 对象。
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("Diagnostic 只含可序列化字段")
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        if let Some(span) = &self.span {
            write!(f, " ({span})")?;
        }
        Ok(())
    }
}

impl Serialize for Diagnostic {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("code", &self.code)?;
        m.serialize_entry("severity", &self.severity)?;
        m.serialize_entry("message", &self.message)?;
        if let Some(span) = &self.span {
            m.serialize_entry("span", span)?;
        }
        if let Some(subject) = &self.subject {
            m.serialize_entry("subject", subject)?;
        }
        if let Some(hint) = &self.hint {
            m.serialize_entry("hint", hint)?;
        }
        m.end()
    }
}

impl<'de> Deserialize<'de> for Diagnostic {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        enum Field {
            Code,
            Severity,
            Message,
            Subject,
            Span,
            Hint,
        }

        impl<'de> Deserialize<'de> for Field {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct FieldVisitor;

                impl<'de> Visitor<'de> for FieldVisitor {
                    type Value = Field;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("Diagnostic 的字段名")
                    }

                    fn visit_str<E: de::Error>(self, v: &str) -> Result<Field, E> {
                        match v {
                            "code" => Ok(Field::Code),
                            "severity" => Ok(Field::Severity),
                            "message" => Ok(Field::Message),
                            "subject" => Ok(Field::Subject),
                            "span" => Ok(Field::Span),
                            "hint" => Ok(Field::Hint),
                            other => Err(E::unknown_field(
                                other,
                                &["code", "severity", "message", "subject", "span", "hint"],
                            )),
                        }
                    }
                }

                d.deserialize_identifier(FieldVisitor)
            }
        }

        struct DiagnosticVisitor;

        impl<'de> Visitor<'de> for DiagnosticVisitor {
            type Value = Diagnostic;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("Diagnostic 对象")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Diagnostic, A::Error> {
                let mut code: Option<String> = None;
                let mut severity: Option<Severity> = None;
                let mut message: Option<String> = None;
                let mut subject: Option<String> = None;
                let mut span: Option<SourceSpan> = None;
                let mut hint: Option<String> = None;
                while let Some(k) = m.next_key()? {
                    match k {
                        Field::Code => code = Some(m.next_value()?),
                        Field::Severity => severity = Some(m.next_value()?),
                        Field::Message => message = Some(m.next_value()?),
                        Field::Subject => subject = Some(m.next_value()?),
                        Field::Span => span = Some(m.next_value()?),
                        Field::Hint => hint = Some(m.next_value()?),
                    }
                }
                Ok(Diagnostic {
                    code: code.ok_or_else(|| <A::Error as de::Error>::missing_field("code"))?,
                    severity: severity.unwrap_or(Severity::Error),
                    message: message
                        .ok_or_else(|| <A::Error as de::Error>::missing_field("message"))?,
                    subject,
                    span,
                    hint,
                })
            }
        }

        d.deserialize_map(DiagnosticVisitor)
    }
}
