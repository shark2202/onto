//! onto 导出适配器 crate（`onto-export`）：JSON-LD、SHACL、JSON Schema、SQL、Mermaid、SVG。
//!
//! 本波（W2）交付 JSON-LD（[`jsonld`]）；P1 交付 SQL DDL（[`sql`]）与
//! SHACL（[`shacl`]）与其它 RDF 序列化（[`turtle`] / [`ntriples`]，W11）。
//! 格式与映射依据 02-设计.md §10；同构回读的判据是 04-验收与测试.md AC-07，
//! SQL 的引用/转义判据是 AC-08，RDF 三序列化语义等价的判据是 AC-23。
//!
//! 注：本文件的模块声明由 @export-sql 在 P1 追加两行（`sql` / `shacl`）、
//! 由 @jsonld 在 W11 追加两行（`turtle` / `ntriples`）——不声明就编译不到，
//! 两处越界（本文件不在各自 brief 的 OWN 里）都已在看板登记。

pub mod jsonld;
pub mod jsonschema;
pub mod ntriples;
pub mod shacl;
pub mod sql;
pub mod turtle;

/// 占位符；由 @transport 后续替换为其余导出器实现。
pub fn placeholder() -> &'static str {
    "onto-export"
}
