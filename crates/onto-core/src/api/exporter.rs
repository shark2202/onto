//! 导出器适配器接口。

use super::error::OntoError;
use super::model::ModelView;

/// 导出适配器（02-设计.md §10；目标格式见 03-接口与命令.md §2.2 `export --format`）。
///
/// 具体格式（`jsonld` / `shacl` / `jsonschema` / `sql` / `mermaid` / `svg`）各由
/// `onto-export` 里的独立实现提供，内核不认识它们。
///
/// 约定：目标格式无法表达模型（或有损超出声明）时返回 `ONTO-EXPORT-001`，
/// **不得**静默丢字段。
pub trait Exporter {
    /// 把模型写到 `out`。
    ///
    /// 写入失败返回 `ONTO-EXPORT-001` 或 `ONTO-IO-001`；已写出的字节不回滚，
    /// 由调用方按失败处理并丢弃目标文件。
    fn export(&self, model: &dyn ModelView, out: &mut dyn std::io::Write)
        -> Result<(), OntoError>;
}
