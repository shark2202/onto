//! onto 导出适配器 crate（`onto-export`）：JSON-LD、SHACL、JSON Schema、SQL、Mermaid、SVG。
//!
//! 本波（W2）交付 JSON-LD（[`jsonld`]）；P1 交付 SQL DDL（[`sql`]）与
//! SHACL（[`shacl`]），其余格式仍是占位。
//! 格式与映射依据 02-设计.md §10；同构回读的判据是 04-验收与测试.md AC-07，
//! SQL 的引用/转义判据是 AC-08。
//!
//! 注：本文件的模块声明由 @export-sql 在 P1 追加两行（`sql` / `shacl`）——
//! 不声明就编译不到，已在看板登记该越界（brief #187 的 OWN 不含本文件）。

pub mod jsonld;
pub mod jsonschema;
pub mod shacl;
pub mod sql;

/// 占位符；由 @transport 后续替换为其余导出器实现。
pub fn placeholder() -> &'static str {
    "onto-export"
}
