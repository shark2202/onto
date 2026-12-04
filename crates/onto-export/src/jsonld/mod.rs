//! JSON-LD 导出与导入（02-设计.md §10.1；判据 04-验收与测试.md AC-07）。
//!
//! # 为什么是自由函数
//!
//! W2 期间 `onto_core::api::Exporter` 的签名正在被 @kernel-api 改（05 Q-11：改收
//! `&Graph` 具体类型），跨分支 `impl trait` 必然编译失败。本模块因此只出
//! [`export_jsonld`] / [`import_jsonld`] 两个自由函数，接线由 @cli 负责。
//!
//! # 映射表（RSK-05 的缓解手段：映射一次说清）
//!
//! | 模型对象 | JSON-LD 表示 |
//! |---|---|
//! | 命名空间前缀 | [`context`] 的固定 `@context`（**不**按 schema 动态生成，不联网） |
//! | 实体 | `@graph` 里的节点：`@id` = 实体标识，`@type` = 类型名 |
//! | 关系实例 | `@graph` 里的节点：`@id` = 关系标识，`@type` = 关系类型名，两端用 `onto:from` / `onto:to` |
//! | 属性 | 节点上的谓词（键名原样保留，不做 IRI 改写，故可无损回读） |
//! | 证据 | `prov:wasDerivedFrom`（02 §10.1 给出的两个选项之一，这里固定用它） |
//! | 双时态 | `onto:validFrom` / `onto:validTo` / `onto:txFrom` / `onto:txTo` |
//! | 键、标签、状态、源位置 | `onto:key` / `onto:label` / `onto:status` / `onto:span` |
//! | 图/关系的区分 | `onto:kind` = `entity` / `relation`（显式，不靠键推断） |
//! | schema（类型/关系/约束/命名空间） | 顶层 `onto:schema`（类型层不塞进 `@graph`，避免与实例同名混淆） |
//! | 属性定义（`Schema.properties`） | `onto:schema.properties` 数组，每项用 `PropertyDef::to_json()`（键名与 02 §6.1 一致） |
//! | 断言（`Graph.assertions`） | 顶层 `onto:assertions` 数组，每项用 `Assertion::to_json()`（键名与 02 §6.1 一致） |
//!
//! # 为何属性与断言直用内核的规范字节形态
//!
//! 属性与断言字段多（`datatype` 的 enum/ref/list 嵌套、`range` 双端、`enum_values`、
//! `unit`、`span`；断言的 JSON 值、`status`、`evidence_refs`、`span`）。手写第二套键名
//! 就意味着有两处要同步，历史上 W2a 正是因为这两个字段还没出生而静默丢了它们。
//! 所以这两类直接复用 [`PropertyDef::to_json`] / [`Assertion::to_json`]，**一套键名**。
//!
//! # 有损项：本期为零
//!
//! 上表覆盖了 `graph::Graph`（含 `schema::Schema`、`Schema.properties`、`Graph.assertions`）
//! 的全部字段，因此导出→导入是 **同构**的：`import_jsonld(export_jsonld(g))` 应与
//! `g` 逐字段相等（`Graph` 的 `PartialEq`），双时态、`span`、类型 `span`、属性定义与
//! 断言也在内。没有丢弃就没有丢弃诊断。
//!
//! 这不是「静默丢」（05 Q-12 / Q-13）：一旦出现本格式**无法**表达的结构（属性名
//! 与保留谓词冲突、导入时遇到未知保留谓词或未知顶层成员），函数**返回**
//! `ONTO-EXPORT-001` 并给出定位与修复方向，而不是悄悄压扁——签名没有诊断通道，
//! 所以失败即错误，不降级。
//!
//! # 确定性（R-02、本波 R4）
//!
//! - 容器全部是 `BTreeMap` / `serde_json::Map`（默认 `BTreeMap` 后端）⇒ 键按字典序。
//! - 节点顺序取自 [`Graph::entity_ids`] / [`Graph::relation_ids`]（按标识字典序），
//!   与插入顺序无关。
//! - 不写时间戳、不写绝对路径、不生成随机标识；同输入两次导出字节完全相同。
//!
//! # 诊断码
//!
//! 只用 02 §14.1 / 03 §4 已发布的码，本模块**不新增**任何码：
//!
//! - `ONTO-PARSE-001`：导入的字节不是合法 JSON。
//! - `ONTO-EXPORT-001`：JSON-LD 结构无法表达/无法还原模型（`@context` 不匹配、
//!   顶层或节点出现未知保留谓词、缺 `onto:schema`、属性名撞保留谓词）。
//! - `ONTO-IO-001`：写出失败（由 `io::Error` 转换而来）。
//! - `ONTO-KEY-001`：导入时同一标识重复（来自 [`Graph::add_entity`] /
//!   [`Graph::add_relation`]，不静默合并）。

pub mod export;
pub mod import;

pub use export::{export_jsonld, export_jsonld_bytes};
pub use import::import_jsonld;

use serde_json::{json, Value};

use onto_core::api::{codes, Diagnostic, OntoError};

/// 固定的 `@context`（02 §10.1「`@context` 固定，不依赖网络」）。
///
/// 前缀声明是**常量**：schema 的命名空间只写进 `onto:schema`，不进 `@context`，
/// 这样同一图表的 `@context` 永远一致，也不会因加载环境不同而变化。
/// `@vocab` 让裸属性名（如 `sn`）有确定的展开基准，不需要为每个属性声明前缀。
pub fn context() -> Value {
    json!({
        "@vocab": "https://onto.example/vocab#",
        "onto": "https://onto.example/onto#",
        "prov": "http://www.w3.org/ns/prov#",
        "xsd": "http://www.w3.org/2001/XMLSchema#",
    })
}

/// 顶层 schema 成员名。
pub const SCHEMA_KEY: &str = "onto:schema";
/// 顶层断言数组（`Graph.assertions`；W2c 裁决 5：断言落图，必须可导出）。
pub const ASSERTIONS_KEY: &str = "onto:assertions";
/// 节点的对象种类（`entity` / `relation`）。
pub const KIND_KEY: &str = "onto:kind";
/// 关系的源端。
pub const FROM_KEY: &str = "onto:from";
/// 关系的目标端。
pub const TO_KEY: &str = "onto:to";
/// 实体（或关系）的用户键。
pub const ENTITY_KEY: &str = "onto:key";
/// 标签。
pub const LABEL_KEY: &str = "onto:label";
/// 生命周期状态。
pub const STATUS_KEY: &str = "onto:status";
/// 源位置。
pub const SPAN_KEY: &str = "onto:span";
/// 证据引用；按 02 §10.1 固定选 `prov:wasDerivedFrom`。
pub const EVIDENCE_KEY: &str = "prov:wasDerivedFrom";
/// 业务时间起点。
pub const VALID_FROM_KEY: &str = "onto:validFrom";
/// 业务时间终点。
pub const VALID_TO_KEY: &str = "onto:validTo";
/// 系统时间起点。
pub const TX_FROM_KEY: &str = "onto:txFrom";
/// 系统时间终点。
pub const TX_TO_KEY: &str = "onto:txTo";

/// [`KIND_KEY`] 的实体取值。
pub const KIND_ENTITY: &str = "entity";
/// [`KIND_KEY`] 的关系取值。
pub const KIND_RELATION: &str = "relation";

/// 节点上被本格式占用的谓词；属性名撞上它们即无法表达，必须报错而非覆盖。
pub const RESERVED_NODE_KEYS: &[&str] = &[
    "@id",
    "@type",
    KIND_KEY,
    FROM_KEY,
    TO_KEY,
    ENTITY_KEY,
    LABEL_KEY,
    STATUS_KEY,
    SPAN_KEY,
    EVIDENCE_KEY,
    VALID_FROM_KEY,
    VALID_TO_KEY,
    TX_FROM_KEY,
    TX_TO_KEY,
];

/// 顶层被本格式占用的成员。
pub const RESERVED_TOP_KEYS: &[&str] = &["@context", "@graph", SCHEMA_KEY, ASSERTIONS_KEY];

/// 把 [`Diagnostic`] 折叠成 [`OntoError`]，不丢 subject/span/hint。
pub(crate) fn diagnostic_to_error(diagnostic: Diagnostic) -> OntoError {
    let mut error = OntoError::new(diagnostic.code, diagnostic.message);
    error.subject = diagnostic.subject;
    error.span = diagnostic.span;
    error.hint = diagnostic.hint;
    error
}

/// 构造 `ONTO-EXPORT-001`：结构无法表达/还原。
pub(crate) fn unsupported(message: impl Into<String>, hint: impl Into<String>) -> OntoError {
    OntoError::new(codes::EXPORT_001, message).with_hint(hint)
}

/// 构造 `ONTO-PARSE-001`：导入字节不是合法 JSON。
pub(crate) fn parse_error(message: impl Into<String>) -> OntoError {
    OntoError::new(codes::PARSE_001, message)
}
