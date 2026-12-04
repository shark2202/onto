//! onto 内核 crate（`onto-core`）。
//!
//! 边界（02-设计.md §2）：内核只依赖纯内存数据结构，**不依赖** CLI、MCP 或任何具体
//! 导出/渲染格式。适配器（快照存储、导出器、渲染器）通过 [`api::Storage`]、
//! [`api::Exporter`]、[`api::Renderer`] 注册进来，内核不认识它们的实现。
//!
//! W0 阶段本 crate 只冻结对外接口签名（[`api`]），具体实现由后续成员填充。

pub mod api;

// W0b：一次铺好十个模块声明，避免 W1 四成员并行时争抢本文件。
pub mod schema;
pub mod graph;
pub mod version;
pub mod store;
pub mod tx;
pub mod diagnostics;
pub mod constraints;
pub mod evidence;
pub mod query;
pub mod lint;
pub mod diff;

pub use api::*;
