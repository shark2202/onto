//! 内部错误类型。

use super::codes;
use super::diagnostic::{Diagnostic, Severity};
use super::span::SourceSpan;

/// 内核内部错误：一个**总是**能转成 [`Diagnostic`] 的错误。
///
/// 约定（03 §5.6）：不把裸异常/`panic` 抛给入口层；所有失败都收敛成一个诊断码 +
/// 一条消息，由入口层决定退出码（02 §14.3）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OntoError {
    /// 稳定错误码，见 [`codes`](super::codes)。
    pub code: String,
    pub message: String,
    /// 主体 ID；与 schema 无关的错误可为 `None`。
    pub subject: Option<String>,
    /// 源位置；运行时错误可为 `None`。
    pub span: Option<SourceSpan>,
    /// 修复提示。
    pub hint: Option<String>,
}

impl OntoError {
    /// 用错误码与消息构造。
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            subject: None,
            span: None,
            hint: None,
        }
    }

    /// IO 类失败（`ONTO-IO-001`）：文件不存在、权限不足。
    pub fn io(message: impl Into<String>) -> Self {
        Self::new(codes::IO_001, message)
    }

    /// 存储类失败（`ONTO-STORE-001`）：锁占用、快照损坏、写入失败。
    pub fn store(message: impl Into<String>) -> Self {
        Self::new(codes::STORE_001, message)
    }

    /// 安全类失败（`ONTO-SEC-001`）：路径越界、符号链接逃逸、输入超限。
    pub fn security(message: impl Into<String>) -> Self {
        Self::new(codes::SEC_001, message)
    }

    /// 未预期错误（`ONTO-INTERNAL-001`）。
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(codes::INTERNAL_001, message)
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

    /// 转成诊断对象；级别固定为 error。
    pub fn into_diagnostic(self) -> Diagnostic {
        Diagnostic {
            code: self.code,
            severity: Severity::Error,
            message: self.message,
            subject: self.subject,
            span: self.span,
            hint: self.hint,
        }
    }
}

impl std::fmt::Display for OntoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for OntoError {}

impl From<OntoError> for Diagnostic {
    fn from(e: OntoError) -> Self {
        e.into_diagnostic()
    }
}

impl From<std::io::Error> for OntoError {
    fn from(e: std::io::Error) -> Self {
        OntoError::io(e.to_string())
    }
}
