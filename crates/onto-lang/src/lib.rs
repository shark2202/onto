//! onto 语言前端 crate（`onto-lang`）：lexer、parser、resolver、typecheck。
//!
//! W0 空桩：只占 crate 位置，不写任何解析逻辑（语法见 02-设计.md §4）。

/// 占位符；由 @lang 后续替换为真实前端入口。
pub fn placeholder() -> &'static str {
    "onto-lang"
}
