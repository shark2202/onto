//! OWL 2 本体读写、结构编辑、DL 结构校验、profile 判定（02-设计.md §19）。
//!
//! **不做推理**（NG-01）：tableau 分类、一致性求解、自动实例化不在范围内。
//! 需要推理时导出 Functional Syntax 交给 ELK/HermiT。

pub mod check;
pub mod diff;
pub mod edit;
pub mod model;
pub mod owlxml;
pub mod profile;
pub mod rdfxml;
pub mod syntax;
pub mod turtle;
