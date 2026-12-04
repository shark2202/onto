//! 导出器适配器接口。

use crate::graph::Graph;

use super::error::OntoError;

/// 导出适配器（02-设计.md §10；目标格式见 03-接口与命令.md §2.2 `export --format`）。
///
/// 具体格式（`jsonld` / `shacl` / `jsonschema` / `sql` / `mermaid` / `svg`）各由
/// `onto-export` 里的独立实现提供，内核不认识它们。
///
/// # 收具体类型（05 Q-11 裁决 3）
///
/// v1 **不做 `dyn` 多态**：导出器直接接收 [`Graph`]（模型的具体类型）而不是
/// `&dyn ModelView`。理由有两条：
/// - W0 的 `dyn ModelView` 是空 trait，导出器拿到后无法读到任何东西；
/// - 若给 `ModelView` 补齐全部只读访问方法，就等于把 `Graph` 的 API 复制一份到
///   `api` 层，两处签名会长期不同步。多态留给 P2 有第二个后端实现时再谈。
///
/// 约定：目标格式无法表达模型（或有损超出声明）时返回 `ONTO-EXPORT-001`，
/// **不得**静默丢字段（05 Q-12 的十条有损项逐条按此处理）。
pub trait Exporter {
    /// 把 `graph` 写到 `out`。
    ///
    /// 写入失败返回 `ONTO-EXPORT-001` 或 `ONTO-IO-001`；已写出的字节不回滚，
    /// 由调用方按失败处理并丢弃目标文件。
    ///
    /// 确定性（02 §11.1）：同一模型两次导出的字节必须完全一致——不写时间戳、
    /// 不带随机 ID、不写绝对路径、不依赖 `HashMap` 迭代序。
    fn export(&self, graph: &Graph, out: &mut dyn std::io::Write) -> Result<(), OntoError>;
}
