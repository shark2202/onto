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
//! | 命名空间前缀 | [`context_for`]：每个模型 `namespace` 前缀 → 它自己的 `iri_base`，`@vocab` = 默认命名空间的 `iri_base`，含 `"@version": 1.1`（02 §10.1 规则 1–2） |
//! | 实体 | `@graph` 里的节点：`@id` = 实体标识，`@type` = 类型名 |
//! | 关系实例 | `@graph` 里的**标准 RDF 具体化**节点：`@id` = 关系的具体化 IRI（[`rdf::reification_iri`]，关系标识的百分号编码——**不合成新身份**）、`@type` = `rdf:Statement`，`rdf:subject` / `rdf:predicate` / `rdf:object` 指两端与关系类型；`onto:from` / `onto:to` 作为属性图视图的边谓词一并保留 |
//! | 属性 | 节点上的谓词（键名原样保留，不做 IRI 改写，故可无损回读） |
//! | 证据 | `prov:wasDerivedFrom`（02 §10.1 给出的两个选项之一，这里固定用它） |
//! | 业务时间 | OWL-Time 的 `time:hasBeginning` / `time:hasEnd`（02 §10.1） |
//! | 事务时间 | `onto:txFrom` / `onto:txTo`（无标准对应，文件头 `onto:meta` 里声明） |
//! | 键、标签、状态、源位置 | `onto:key` / `onto:label` / `onto:status` / `onto:span` |
//! | 图/关系的区分 | `onto:kind` = `entity` / `relation`（显式，不靠键推断） |
//! | schema（类型/关系/约束/命名空间） | 顶层 `onto:schema`（类型层不塞进 `@graph`，避免与实例同名混淆） |
//! | 属性定义（`Schema.properties`） | `onto:schema.properties` 数组，每项用 `PropertyDef::to_json()`（键名与 02 §6.1 一致） |
//! | 断言（`Graph.assertions`） | 顶层 `onto:assertions` 数组，每项用 `Assertion::to_json()`（键名与 02 §6.1 一致） |
//! | 文件头（格式/版本/有损清单/事务时间声明） | 顶层 `onto:meta`（导入时忽略，它只描述导出物自身） |
//!
//! # `@context` 由模型生成，不再有占位域名（02 §10.1 v1.1 契约）
//!
//! v1 的 `@context` 是 4 条固定前缀，`@vocab` 指向 `https://onto.example/vocab#`，
//! 于是模型里的 `pv:` **没有声明**——自洽但不互操作（AC-22 要的正是这一点）。现在：
//! 每个 `namespace` 前缀映射到它自己的 `iri_base`，`@vocab` 取默认命名空间的
//! `iri_base`，保留前缀 (prov/time/xsd/sh/onto) 固定。模型没给 IRI base、或给了
//! `example.com` / `example.org` / `onto.example` 占位域名时**报 `ONTO-EXPORT-001`**，
//! 不静默造一个（AC-22 的反例判据）。
//!
//! 未在 `@context` 声明的前缀不得出现在 `@id` / `@type` / 谓词里（规则 5）：导出前
//! 逐个展开校验，漏声明即报错而不是写出一个「看起来像 IRI」的相对引用。
//!
//! # 为何属性与断言直用内核的规范字节形态
//!
//! 属性与断言字段多（`datatype` 的 enum/ref/list 嵌套、`range` 双端、`enum_values`、
//! `unit`、`span`；断言的 JSON 值、`status`、`evidence_refs`、`span`）。手写第二套键名
//! 就意味着有两处要同步，历史上 W2a 正是因为这两个字段还没出生而静默丢了它们。
//! 所以这两类直接复用 [`PropertyDef::to_json`] / [`Assertion::to_json`]，**一套键名**。
//!
//! # 有损项：JSON-LD 侧为零；RDF 序列化侧见下
//!
//! 上表覆盖了 `graph::Graph`（含 `schema::Schema`、`Schema.properties`、`Graph.assertions`）
//! 的全部字段，因此导出→导入是 **同构**的：`import_jsonld(export_jsonld(g))` 应与
//! `g` 逐字段相等（`Graph` 的 `PartialEq`），双时态、`span`、类型 `span`、属性定义与
//! 断言也在内。没有丢弃就没有丢弃诊断。
//!
//! [`rdf`] 的投影（供 `turtle` / `ntriples` 共用）**只携带 `@graph` 的实例图**，
//! 类型层（`onto:schema`）、断言（`onto:assertions`）与文件头（`onto:meta`）留在
//! JSON 侧；`onto:span` 在 RDF 侧压成字面量。这些损失不打折地写在两个序列化格式
//! 的文件头里（AC-23 要求的「有损清单」），不是静默丢。
//!
//! 其余任何**无法**表达的结构（属性名与保留谓词冲突、未声明前缀、缺 IRI base、
//! 结构化属性值、导入时遇到未知保留谓词或未知顶层成员），函数**返回**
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
//! - `ONTO-EXPORT-001`：结构无法表达/无法还原模型（`@context` 与模型不一致、
//!   缺 IRI base、占位域名、未声明前缀、顶层或节点出现未知保留谓词、缺
//!   `onto:schema`、属性名撞保留前缀）。
//! - `ONTO-IO-001`：写出失败（由 `io::Error` 转换而来）。
//! - `ONTO-KEY-001`：导入时同一标识重复（来自 [`Graph::add_entity`] /
//!   [`Graph::add_relation`]，不静默合并）。

//! # 关系实例：标准 RDF 具体化（缺陷 #26）
//!
//! 关系在模型里是**节点**（带属性、证据、双时态、源位置），但它的标识
//! `pv:located_at@pv:Device/INV-001->pv:Station/ST-001`（onto-lang 的
//! `{relation}@{from}->{to}`）**不是合法 IRI**：`>` 在 `IRIREF` 里根本不能出现。
//! 所以关系落成 RDF 1.1 标准具体化：
//!
//! ```text
//! <urn:onto:reif:pv%3Alocated_at%40…> a rdf:Statement ;
//!     rdf:subject   <urn:onto:pv:Device/INV-001> ;
//!     rdf:predicate <urn:onto:pv:located_at> ;
//!     rdf:object    <urn:onto:pv:Station/ST-001> .
//! ```
//!
//! 具体化主语的 IRI 是关系标识的**百分号编码**（[`rdf::reification_iri`]，双射可还原），
//! 而不是空白节点：02 §19.3.1 第 6 条禁止空白节点承载关系实例，且 rdflib 解析
//! Turtle / N-Triples 时会重新编号空白节点 —— 那样「jsonld 覆盖 turtle 全部三元组」
//! （04 AC-23 第 2 句）永远不成立。
//!
//! 边属性（`onto:kind` / `onto:span` / 关系自己的属性 / 证据 / 双时态）全部挂在
//! 这个具体化节点上；`onto:from` / `onto:to` 作为属性图视图的边谓词一并保留。

pub mod export;
pub mod import;
pub mod rdf;

#[cfg(test)]
mod tests;

pub use export::{export_jsonld, export_jsonld_bytes};
pub use import::import_jsonld;

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use onto_core::api::{codes, Diagnostic, OntoError};
use onto_core::schema::Schema;

/// 保留前缀及其固定 IRI（02 §10.1 规则 4）。
///
/// `onto` 不在契约的「固定四个」里，但本格式自己的元数据谓词（`onto:key` /
/// `onto:txFrom` / …）必须**有声明**（规则 5：未声明的前缀不得出现在谓词里），
/// 所以它也必须出现在 `@context` 里。取一个不含占位域名、不随模型变化的 URN。
pub const RESERVED_PREFIXES: &[(&str, &str)] = &[
    ("onto", "urn:onto:vocab:"),
    ("prov", "http://www.w3.org/ns/prov#"),
    // 关系实例用 RDF 1.1 标准具体化（`rdf:Statement` + `rdf:subject/predicate/object`，
    // 02 §19.3.1 第 6 条只允许空白节点承载匿名类表达式，所以具体化主语用**命名节点**；
    // 见 [`rdf::reification_iri`]）。`rdf` 因此必须声明（规则 5）。
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("sh", "http://www.w3.org/ns/shacl#"),
    ("time", "http://www.w3.org/2006/time#"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
];

/// 禁止出现在产物里的占位域名（AC-22）。
pub const PLACEHOLDER_DOMAINS: &[&str] = &["example.com", "example.org", "onto.example"];

/// 模型格式版本（03 §十 末：导出文件头里标注）。
pub const MODEL_FORMAT: &str = "0.1";

/// `@context` 的 `@version`（02 §10.1 规则 1）。
pub const CONTEXT_VERSION: f64 = 1.1;

/// 绝对 IRI 的 scheme 白名单。
///
/// 只靠「`x:y` 里有冒号」判绝对 IRI 会把 `pv:Device` 也算成 IRI（`pv` 是合法
/// scheme 语法），于是「未声明前缀」这条永远判不出来。所以只认这些惯用 scheme，
/// 其余带冒号的短前缀一律视为**待声明的紧凑 IRI**。
pub(crate) const ABSOLUTE_SCHEMES: &[&str] = &[
    "http", "https", "urn", "mailto", "did", "tag", "data", "file", "ftp", "ssh", "git",
];

/// 值是不是绝对 IRI（`scheme:` 且 scheme 在白名单里且有非空剩余部分）。
pub(crate) fn is_absolute_iri(value: &str) -> bool {
    match value.split_once(':') {
        Some((scheme, rest)) => {
            !rest.is_empty() && ABSOLUTE_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str())
        }
        None => false,
    }
}

/// 模型的展开基座：`@vocab` 与「前缀 → IRI」。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vocabulary {
    /// `@vocab`：默认命名空间的 `iri_base`。
    pub vocab: String,
    /// 已声明前缀（含保留前缀），按前缀字典序。
    pub prefixes: BTreeMap<String, String>,
}

impl Vocabulary {
    /// 从 schema 生成展开基座；缺 IRI base / 占位域名 / 前缀冲突一律 `ONTO-EXPORT-001`。
    pub fn from_schema(schema: &Schema) -> Result<Self, OntoError> {
        let vocab = default_iri_base(schema)?;
        let mut prefixes: BTreeMap<String, String> = RESERVED_PREFIXES
            .iter()
            .map(|(prefix, iri)| ((*prefix).to_owned(), (*iri).to_owned()))
            .collect();
        for namespace in schema.namespaces() {
            if namespace.prefix.is_empty() {
                return Err(unsupported(
                    "命名空间前缀为空：无法写进 @context",
                    "给该 namespace 一个短前缀（如 pv）后重新导出",
                ));
            }
            check_iri_base(&namespace.prefix, &namespace.iri_base)?;
            match prefixes.get(&namespace.prefix) {
                Some(existing) if existing != &namespace.iri_base => {
                    return Err(unsupported(
                        format!(
                            "命名空间前缀 {} 与保留前缀冲突：{} vs {}",
                            namespace.prefix, existing, namespace.iri_base
                        ),
                        format!(
                            "改掉该命名空间的前缀；保留前缀固定为 {}（02 §10.1 规则 4）",
                            RESERVED_PREFIXES
                                .iter()
                                .map(|(p, _)| *p)
                                .collect::<Vec<_>>()
                                .join(" / ")
                        ),
                    )
                    .with_subject(namespace.prefix.clone()));
                }
                _ => {
                    prefixes.insert(namespace.prefix.clone(), namespace.iri_base.clone());
                }
            }
        }
        Ok(Self { vocab, prefixes })
    }

    /// 把 `@id` / `@type` / 谓词位置上的名字展开为绝对 IRI。
    ///
    /// - 前缀已声明 ⇒ 前缀 IRI + 本地名；
    /// - 无冒号 ⇒ `@vocab` + 名字；
    /// - 白名单 scheme ⇒ 原样（已经是绝对 IRI）；
    /// - 其余带冒号 ⇒ **未声明前缀**，报 `ONTO-EXPORT-001`（规则 5）。
    pub fn expand(&self, value: &str, position: &str, subject: &str) -> Result<String, OntoError> {
        if value.trim().is_empty() {
            return Err(unsupported(
                format!("{position} 出现空名字：无法展开为 IRI"),
                "给该对象一个标识后重新导出",
            )
            .with_subject(subject.to_owned()));
        }
        match value.split_once(':') {
            Some((prefix, local)) => {
                if let Some(base) = self.prefixes.get(prefix) {
                    return Ok(format!("{base}{local}"));
                }
                if is_absolute_iri(value) {
                    return Ok(value.to_owned());
                }
                Err(unsupported(
                    format!("{position} 里的前缀 `{prefix}` 未在 @context 声明：{value}"),
                    "给该前缀声明一个 namespace（含 iri_base），或改用已声明的前缀（02 §10.1 规则 5）",
                )
                .with_subject(subject.to_owned()))
            }
            None => Ok(format!("{}{value}", self.vocab)),
        }
    }
}

/// 默认命名空间的 `iri_base`（= `@vocab`）。
fn default_iri_base(schema: &Schema) -> Result<String, OntoError> {
    let default = schema.default_namespace();
    let found = schema
        .namespace(default)
        .map(|n| n.iri_base.clone())
        .or_else(|| {
            schema
                .namespaces()
                .find(|n| n.prefix == default)
                .map(|n| n.iri_base.clone())
        });
    let Some(iri_base) = found else {
        return Err(unsupported(
            format!("默认命名空间 {default} 没有 IRI base：无法生成 @vocab"),
            "给该 namespace 一个绝对 IRI；本导出器不造占位域名（02 §10.1 规则 3）",
        )
        .with_subject(default.to_owned()));
    };
    check_iri_base(default, &iri_base)?;
    Ok(iri_base)
}

/// 校验一个 `iri_base`：非空、绝对 IRI、不含占位域名。
fn check_iri_base(prefix: &str, iri_base: &str) -> Result<(), OntoError> {
    let trimmed = iri_base.trim();
    if trimmed.is_empty() {
        return Err(unsupported(
            format!("命名空间 {prefix} 的 iri_base 为空：无法生成绝对 IRI"),
            "给该 namespace 一个绝对 IRI（如 urn:onto:pv:）后重新导出",
        )
        .with_subject(prefix.to_owned()));
    }
    let lowered = trimmed.to_ascii_lowercase();
    for placeholder in PLACEHOLDER_DOMAINS {
        if lowered.contains(placeholder) {
            return Err(unsupported(
                format!("命名空间 {prefix} 的 iri_base 含占位域名 `{placeholder}`：{trimmed}"),
                "换成真实的 IRI base；02 §10.1 规则 3 禁止 example.com / example.org / onto.example",
            )
            .with_subject(prefix.to_owned()));
        }
    }
    if !is_absolute_iri(trimmed) {
        return Err(unsupported(
            format!("命名空间 {prefix} 的 iri_base 不是绝对 IRI：{trimmed}"),
            "写成带 scheme 的绝对 IRI（如 urn:onto:pv: 或 https://data.example.org/pv/ 之外的自身域名）",
        )
        .with_subject(prefix.to_owned()));
    }
    Ok(())
}

/// 由 [`Vocabulary`] 生成 `@context`（02 §10.1 规则 1–4）。
///
/// 容器是 `serde_json::Map`（`BTreeMap` 后端）⇒ 键按字典序，`@version` / `@vocab`
/// 自然排在前面；同输入两次导出的 `@context` 字节相同（R4）。
pub fn context_for(vocabulary: &Vocabulary) -> Value {
    let mut context = Map::new();
    context.insert("@version".to_owned(), json!(CONTEXT_VERSION));
    context.insert("@vocab".to_owned(), json!(vocabulary.vocab));
    for (prefix, iri) in &vocabulary.prefixes {
        context.insert(prefix.clone(), json!(iri));
    }
    // JSON 侧的顶层成员（类型层 / 断言 / 文件头）用 `@type: @json` 声明成**不透明**
    // JSON 载荷：否则真 JSON-LD 处理器会钻进 `onto:schema` 的 JSON 键，
    // 把 `types` / `iriBase` 这些名字按 `@vocab` 展开成一堆假谓词
    // （实测：不声明时 expansion 会多出 40+ 条与本图无关的三元组）。
    for (term, iri) in JSON_SIDE_TERMS {
        context.insert(
            (*term).to_owned(),
            json!({ "@id": iri, "@type": "@json" }),
        );
    }
    Value::Object(context)
}

/// 只属于 JSON 侧的顶层成员：`(键名, 展开后的谓词 IRI)`。
///
/// 它们随 `@type: @json` 成为单个不透明字面量，于是 RDF 侧与 JSON 侧的差集
/// 收敛成「文件级」的三条，而不是把 schema 的 JSON 键摊成几十条伪三元组。
pub const JSON_SIDE_TERMS: &[(&str, &str)] = &[
    (ASSERTIONS_KEY, "urn:onto:vocab:assertions"),
    (META_KEY, "urn:onto:vocab:meta"),
    (SCHEMA_KEY, "urn:onto:vocab:schema"),
];

/// 文件头 `onto:meta`：格式、版本、有损清单与事务时间声明（AC-23 / AC-24）。
pub fn meta_json() -> Value {
    json!({
        "format": "jsonld",
        "modelFormat": MODEL_FORMAT,
        "conformance": "JSON-LD 1.1",
        "losses": [],
        "transactionTime": {
            "predicates": [TX_FROM_KEY, TX_TO_KEY],
            "note": "事务时间（系统时间）无 W3C 标准对应，保留 onto:* 谓词，并在本文件头声明（02 §10.1）",
        },
        "businessTime": {
            "predicates": [VALID_FROM_KEY, VALID_TO_KEY],
            "standard": "OWL-Time",
        },
        "projection": "本文件同时携带类型层（onto:schema）与断言（onto:assertions）；turtle / ntriples 与本文件的 @graph 同源投影，只承载实例图，有损清单见那两个文件头",
    })
}

/// 顶层 schema 成员名。
pub const SCHEMA_KEY: &str = "onto:schema";
/// 文件头：格式/版本/有损清单/事务时间声明（导出物自身的元数据，导入时忽略）。
pub const META_KEY: &str = "onto:meta";
/// 顶层断言数组（`Graph.assertions`；W2c 裁决 5：断言落图，必须可导出）。
pub const ASSERTIONS_KEY: &str = "onto:assertions";
/// 节点的对象种类（`entity` / `relation`）。
pub const KIND_KEY: &str = "onto:kind";
/// 关系的源端（属性图视图的边谓词；概念上与 [`SUBJECT_KEY`] 同一件事）。
pub const FROM_KEY: &str = "onto:from";
/// 关系的目标端（概念上与 [`OBJECT_KEY`] 同一件事）。
pub const TO_KEY: &str = "onto:to";
/// 具体化声明的类型名（`rdf:Statement`）。
pub const STATEMENT_TYPE_KEY: &str = "rdf:Statement";
/// 具体化的三元组位置（RDF 1.1 标准谓词）。
pub const SUBJECT_KEY: &str = "rdf:subject";
/// 具体化的谓词位置（= 关系类型）。
pub const PREDICATE_KEY: &str = "rdf:predicate";
/// 具体化的宾语位置。
pub const OBJECT_KEY: &str = "rdf:object";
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
/// 业务时间起点（OWL-Time，02 §10.1）。
pub const VALID_FROM_KEY: &str = "time:hasBeginning";
/// 业务时间终点（OWL-Time，02 §10.1）。
pub const VALID_TO_KEY: &str = "time:hasEnd";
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
    SUBJECT_KEY,
    PREDICATE_KEY,
    OBJECT_KEY,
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
pub const RESERVED_TOP_KEYS: &[&str] =
    &["@context", "@graph", SCHEMA_KEY, ASSERTIONS_KEY, META_KEY];

/// 保留前缀：属性名撞上它们即无法表达（会与 `@context` 的声明打架）。
pub fn is_reserved_prefix(name: &str) -> bool {
    RESERVED_PREFIXES
        .iter()
        .any(|(prefix, _)| name.starts_with(prefix) && name[prefix.len()..].starts_with(':'))
}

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
