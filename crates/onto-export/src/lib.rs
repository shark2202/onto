//! onto 导出适配器 crate（`onto-export`）：JSON-LD、SHACL、JSON Schema、SQL、Mermaid、SVG。
//!
//! W0 空桩：只占 crate 位置，不写任何导出逻辑（格式见 02-设计.md §10）。

/// 占位符；由 @transport 后续替换为真实导出器实现。
pub fn placeholder() -> &'static str {
    "onto-export"
}
