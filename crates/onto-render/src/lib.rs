//! onto 渲染适配器 crate（`onto-render`）：确定性分层布局、SVG、Mermaid。
//!
//! W0 空桩：只占 crate 位置，不写任何布局/渲染逻辑（布局见 02-设计.md §11.1）。

/// 占位符；由 @graph 后续替换为真实渲染器实现。
pub fn placeholder() -> &'static str {
    "onto-render"
}
