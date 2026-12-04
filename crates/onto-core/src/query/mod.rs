//! query —— 路径查询（02 §8.1、§8.2；04 AC-06）与影响分析（02 §8.1 `impact`）。
//!
//! brief #184 的边界：本模块只有**自由函数**，不 impl 任何 `api` trait（R2），
//! 也不碰 CLI（`crates/onto-cli/**` 是 LOCK）——入口层只需把 [`QueryResult::to_json`]
//! 塞进 03 §3.1 的信封 `data`。
//!
//! 三条硬约定：
//! 1. **确定性**（R5）：行按「各段实体标识 + 各段关系标识」的全序排序；容器一律
//!    `BTreeMap`/`Vec`，不依赖 `HashMap` 迭代序，不写时间戳、不写绝对路径。
//!    同一输入两次运行的行序与字节均相同（有用例断言到字节级）。
//! 2. **不静默丢**（R4）：查询语法错、类型未声明、过滤器主体不在路径里、
//!    结果超上限，一律 `ONTO-QUERY-001` / `ONTO-LIMIT-001` 报错，**不返回部分结果**、
//!    不做静默截断（02 §8.2「超过上限返回 ONTO-LIMIT-001，不静默截断」）。
//! 3. **只用已发布的码**：本模块只产出 `ONTO-QUERY-001` 与 `ONTO-LIMIT-001`
//!    （03 §4 已列），不新增诊断码（R3）。

pub mod filter;
pub mod impact;
pub mod path;

#[cfg(test)]
mod tests;

pub use filter::{Filter, Op};
pub use impact::{impact_of_cardinality, AssertionRef, ImpactReport};
pub use path::{
    parse_path, query_path, query_path_is_empty, query_path_with, QueryPath, QueryResult, QueryRow,
    Segment, DEFAULT_LIMIT, RELATIONS_KEY,
};
