//! Turtle（RDF 1.1）导出（02-设计.md §10.1.1；判据 04-验收与测试.md AC-23）。
//!
//! # 与 JSON-LD 的关系
//!
//! 两者**同源**：都从 [`crate::jsonld::rdf::project`] 的同一张实例图出来，
//! 所以「语义等价」不是靠人肉比对，而是构造上唯一。投影范围（哪些 JSON 侧结构
//! 不进 RDF）与全部有损项写在文件头里（[`crate::jsonld::rdf::LOSSES`]）。
//!
//! # 关系实例是具体化，不是命名边
//!
//! 关系落成 `rdf:Statement` + `rdf:subject` / `rdf:predicate` / `rdf:object`，主语是
//! 关系标识的百分号编码（[`crate::jsonld::rdf::reification_iri`]，双射）。关系标识
//! 本身（`pv:located_at@pv:Device/INV-001->pv:Station/ST-001`）含 `@` 与 `>`，
//! 直接拼成 IRI 会被 rdflib 判为非法（缺陷 #26 / 04 AC-23）。
//!
//! # 为什么 IRI 全写 `<...>`
//!
//! 不给 `@prefix` 就不引入 `PN_LOCAL` 的转义层（模型里的名字可以带引号、空格、
//! 尖括号）；同一张图在 N-Triples 里也是完整 IRI，两种序列化的差集只剩语法糖。
//!
//! # 确定性（本波 R4）
//!
//! 三元组先按 `(主语, 谓词, 宾语)` 字典序排序并去重（[`crate::jsonld::rdf::project`]），
//! 本模块只按该顺序分组渲染；不写时间戳、不写路径、不用随机标识。
//! 同输入两次导出字节完全相同（附一个结尾换行）。
//!
//! # 失败语义
//!
//! 与 JSON-LD 同口径：模型缺 IRI base、占位域名、未声明前缀、值无法表达 ⇒
//! `ONTO-EXPORT-001`（不静默丢，也不降级成别的格式）。

use std::io::Write;

use onto_core::api::OntoError;
use onto_core::graph::Graph;

use crate::jsonld::rdf;

/// 把图写成 Turtle 文档。
pub fn export_turtle(g: &Graph, out: &mut dyn Write) -> Result<(), OntoError> {
    let bytes = export_turtle_bytes(g)?;
    out.write_all(&bytes)?;
    Ok(())
}

/// 导出为字节；同输入两次调用返回**完全相同**的字节。
pub fn export_turtle_bytes(g: &Graph) -> Result<Vec<u8>, OntoError> {
    let triples = rdf::project(g)?;
    let mut text = rdf::turtle_document(&triples);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text.into_bytes())
}
