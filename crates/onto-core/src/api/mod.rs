//! onto 内核对外 API —— W0 冻结层。
//!
//! 这一层的签名在 W0 冻结，后面四个成员的并行实现都按它对齐。改动规则：
//! **先上板说明、再改这里**；不得为了让某个实现更顺手而私自加宽/收窄签名。
//!
//! 依据文档：
//! - 信封与诊断对象：03-接口与命令.md §3.1、§3.2
//! - 错误码与退出码：02-设计.md §14、03-接口与命令.md §3.2、§2.3
//! - 快照与原子写入：02-设计.md §6.1、§6.2
//! - 视图：02-设计.md §11.2、03-接口与命令.md §2.2（`render --view`）
//!
//! 本层只放**类型与 trait 签名**，不放实现逻辑。

mod diagnostic;
mod envelope;
mod error;
mod exporter;
mod model;
mod renderer;
mod span;
mod storage;

pub mod codes;

pub use diagnostic::{Diagnostic, Severity};
pub use envelope::{Envelope, Meta, Report};
pub use error::OntoError;
pub use exporter::Exporter;
pub use model::ModelView;
pub use renderer::{Renderer, View};
pub use span::SourceSpan;
pub use storage::Storage;

#[cfg(test)]
mod api_smoke;
