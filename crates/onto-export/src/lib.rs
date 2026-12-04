//! onto 导出适配器 crate（`onto-export`）：JSON-LD、SHACL、JSON Schema、SQL、Mermaid、SVG。
//!
//! 本波（W2）只交付 JSON-LD（[`jsonld`]），其余格式仍是占位。
//! 格式与映射依据 02-设计.md §10.1；同构回读的判据是 04-验收与测试.md AC-07。

pub mod jsonld;

/// 占位符；由 @transport 后续替换为其余导出器实现。
pub fn placeholder() -> &'static str {
    "onto-export"
}
