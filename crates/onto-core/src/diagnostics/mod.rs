//! diagnostics —— R-15 诊断模型：诊断码注册表与码格式校验。
//!
//! 依据：
//! - 码格式 `ONTO-<族>-<3位序号>` 与固定 18 个族：`02-设计.md` §14.1
//! - 全部码、默认级别、含义与触发条件：`03-接口与命令.md` §4
//! - 诊断对象与级别取值：`03-接口与命令.md` §3.2、`02-设计.md` §14.2
//! - 人类可读码表（与本注册表一一对应）：`docs/diagnostic-codes.md`
//!
//! 本模块只做**静态码表**：不产生诊断、不做 lint、不碰退出码（退出码映射属 CLI 层）。
//! 码字符串来自 [`crate::api::codes`]，本模块不重复字面量。
//!
//! ```ignore
//! use onto_core::diagnostics;
//!
//! let entry = diagnostics::lookup("ONTO-REF-001").expect("已发布码");
//! assert_eq!(entry.family, diagnostics::Family::Ref);
//! assert_eq!(entry.default_severity, onto_core::api::Severity::Error);
//! ```

mod registry;

#[cfg(test)]
mod tests;

pub use registry::{
    by_severity, lookup, table, validate_code_format, CodeFormatError, DiagnosticCode, Family,
};
