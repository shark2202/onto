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
//! # W2 签名收口（05 Q-11，裁决见 org/board.jsonl #37 / brief #44）
//!
//! W0 冻结的四条签名在 W2 由 @kernel-api 改定，四处改动彼此关联，必须一起看：
//! 1. [`ModelView`] 增加 `to_canonical_bytes()`：规范字节由模型侧产出，存储侧不解释；
//! 2. [`Storage`] 改为字节级 `load_bytes()` / `save_bytes(&[u8])`：原子性与并发由实现负责；
//! 3. [`Exporter`] / [`Renderer`] 改收具体类型 `&Graph`：v1 不做 `dyn` 多态；
//! 4. 以上四条同步到本目录内各处文档注释（本条即第 4 条）。
//!
//! 为什么不是「加几个方法就完事」：W0 的 `ModelView` 是空 trait，`dyn ModelView`
//! 拿不到任何字段也做不了向下转型，所以 `Storage::save(&dyn ModelView)` 在实现侧
//! 只能拒绝（实测见 `store::file` 与 05 Q-11）。改字节级是唯一不引入
//! 「类型级反射 / 隐式全局注册表」这类脏设计的解法。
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
