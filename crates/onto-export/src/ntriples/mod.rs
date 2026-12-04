//! N-Triples（RDF 1.1）导出（02-设计.md §10.1.1；判据 04-验收与测试.md AC-23）。
//!
//! 一行一条三元组，主语/谓词/宾语全部完整 IRI，字面量按 N-Triples 规则转义；
//! 文件头是 `#` 注释（格式、模型版本、投影范围、有损清单、事务时间声明）。
//!
//! 与 Turtle / JSON-LD **同源**：三者都出自 [`crate::jsonld::rdf::project`] 的
//! 同一张实例图，顺序按 `(主语, 谓词, 宾语)` 字典序排序并去重 ⇒ 确定性（R4）。
//!
//! 关系实例落成 `rdf:Statement` 具体化（`rdf:subject` / `rdf:predicate` / `rdf:object`），
//! 主语是关系标识的百分号编码（[`crate::jsonld::rdf::reification_iri`]，双射）；
//! 不把 `@` / `->` 直接拼进 IRI（缺陷 #26）。
//!
//! 失败语义与 JSON-LD 一致：无法表达 ⇒ `ONTO-EXPORT-001`。

use std::io::Write;

use onto_core::api::OntoError;
use onto_core::graph::Graph;

use crate::jsonld::rdf;

/// 把图写成 N-Triples 文档。
pub fn export_ntriples(g: &Graph, out: &mut dyn Write) -> Result<(), OntoError> {
    let bytes = export_ntriples_bytes(g)?;
    out.write_all(&bytes)?;
    Ok(())
}

/// 导出为字节；同输入两次调用返回**完全相同**的字节。
pub fn export_ntriples_bytes(g: &Graph) -> Result<Vec<u8>, OntoError> {
    let triples = rdf::project(g)?;
    Ok(rdf::ntriples_document(&triples).into_bytes())
}
