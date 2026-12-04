//! SHACL 导出（02-设计.md §10.2；有损声明 05 Q-08）。
//!
//! # 为什么是自由函数
//!
//! 与 [`jsonld`](crate::jsonld)、[`sql`](crate::sql) 同口径（R2）：
//! `onto_core::api::Exporter` 的签名在 W2 由 @kernel-api 改定（05 Q-11 裁决 3），
//! 跨分支 `impl trait` 必然编译失败。本模块只出 [`export_shacl`] 自由函数，
//! 接线由 @cli 负责。
//!
//! # 映射表：内核诊断码 ↔ SHACL 约束（brief #187 的 DONE 2）
//!
//! 「与 03 §4 的码对应」不是修辞：每条 shape 都带 `rdfs:comment` 写明它对应哪个内核
//! 码，读者能直接对上「内核会报什么 / SHACL 会报什么」。**每个约束一条 shape**，
//! 约束无法表达时那条 shape 依然存在（写明原因），不会被吞掉。
//!
//! | 内核码 | SHACL（Core 子集） | 是否可表达 |
//! |---|---|---|
//! | `ONTO-TYPE-001`（必填） | `sh:minCount 1` | 是 |
//! | `ONTO-TYPE-001`（数据类型） | `sh:datatype` / `sh:nodeKind` | 是 |
//! | `ONTO-TYPE-001`（枚举） | `sh:in` | 是 |
//! | `ONTO-TYPE-001`（区间） | `sh:minInclusive` / `sh:maxInclusive` | 部分（见 `range-bound-literal`） |
//! | `ONTO-TYPE-001`（正则） | `sh:pattern` | 是（方言 = SPARQL `REGEX`） |
//! | `ONTO-CARD-001` | `sh:minCount` / `sh:maxCount`（含 `sh:inversePath`） | 是 |
//! | `ONTO-REF-001`（引用型属性） | `sh:datatype xsd:string` | **否**（导出把引用写成实体标识的字符串字面量；「指向的节点存在且属于目标类」SHACL Core 表达不了）⇒ 清单项 `dangling-reference` |
//! | `ONTO-CARD-001`（关系实例自身的两端） | 关系类上的 `sh:NodeShape`：`onto:from` / `onto:to` 各 `minCount 1` + `maxCount 1` + `sh:class` | 是 |
//! | `ONTO-CARD-001`（关系跨实例基数 src/dst） | 无（需聚合计数） | 否 ⇒ 清单项 `relation-cardinality` |
//! | `ONTO-KEY-001`（键/字段唯一） | 无 | 否 ⇒ 清单项 `unique-key` |
//! | `ONTO-CYCLE-001`（无环） | 无（需 SHACL-SPARQL，v1 不支持） | 否 ⇒ 清单项 `acyclic-cycle` |
//! | `ONTO-TIME-001`（区间不重叠） | 无 | 否 ⇒ 清单项 `no-overlap-time` |
//! | `ONTO-EVID-001`（证据） | 无（跨「证据图」的关系） | 否 ⇒ 清单项 `evidence` |
//! | 类型互斥（`disjoint`） | 无（需全图计数） | 否 ⇒ 清单项 `disjoint-types` |
//!
//! 02 §10.2 要求「闭世界校验与内核保持一致；不一致时以内核为准并报导出诊断」：
//! 所以表里标「否」的项**一律**报 `ONTO-LINT-008`，绝不假装 SHACL 覆盖到了。
//!
//! # 形状清单
//!
//! | 模型对象 | SHACL |
//! |---|---|
//! | 类型（`TypeDef`） | `sh:NodeShape`：`sh:targetClass`（`<pv:Device>`，与 JSON-LD 的 `@type` 同 IRI）+ `sh:closed true` + `sh:ignoredProperties`（复用 [`crate::jsonld`] 的谓词常量），闭世界对齐 02 §5.3 |
//! | 属性（`PropertyDef`） | `sh:PropertyShape`：`sh:path vocab:<属性名>` + 数据类型 / 必填 / 单值 / 枚举 / 区间 |
//! | 关系（`RelationDef`） | 一条 `sh:NodeShape` 打在**关系实例类**上（JSON-LD 把关系导出成节点）：`onto:from` / `onto:to` 各恰一个 |
//! | 约束（`ConstraintDef`） | 一条 shape（可映射则带断言，不可映射则只带 `rdfs:comment` 说明原因） |
//!
//! # 这些 shapes 真的会开火（不是「看着像 SHACL」）
//!
//! 对齐 JSON-LD 的词表是**可验证**的要求，不是风格：`sh:targetClass` 用 `<pv:Device>`
//! （=`@type` 展开后的 IRI），`sh:path` 用 `vocab:<属性名>`（=`@vocab` + 裸谓词）。
//! 于是「导出 JSON-LD → 用导出的 shapes 校验它」这条路能跑通：干净导出 conforms
//! （唯一例外是 decimal 的词法类型，见下），破坏必填/枚举/闭世界后立刻违规。
//!
//! 已知的**交叉缺口**（不属本模块 OWN，已上板登记）：JSON-LD 把 `decimal` 写成 JSON
//! number，回读工具（实测 rdflib 7.6）给出**无类型**字面量，于是忠实的
//! `sh:datatype xsd:decimal` 会对我们自己的导出报一条 `DatatypeConstraintComponent`。
//! 本模块**不**把断言放宽成 `sh:or(decimal|double|string)` 来换绿灯——放宽就是改松判据（R7）。
//!
//! # IRI 与字面量（确定性 + 无注入）
//!
//! - IRI 用**单一** `onto:` 前缀 + 定长十六进制转义（[`local_name`]）：`_xx` 表示该
//!   UTF-8 字节的十六进制，`_` 自身也转义成 `_5f`。因此映射是**单射**的（两个不同
//!   标识不会撞成同一个 IRI），且结果一定落在 Turtle 的 `PN_LOCAL` 允许字符集里。
//!   不用 schema 的命名空间前缀，是因为前缀本身也可能是不合法的 Turtle 前缀。
//! - 字面量一律双引号 + 转义（[`turtle_literal`]）：`"` / `\` / 换行 / 制表 / 其它
//!   控制字符都转义，所以模型里的任何字符串都不可能截断语句或长出语法成分。
//!
//! # 有损清单与诊断码
//!
//! 清单的权威副本是 [`LOSS_ITEMS`]，导出时原样写进文件头；每一条**真的发生**时
//! 产出一条 `ONTO-LINT-008`（warning，02 §9「导出不兼容」）。
//! 空标识符无法构造成单射 IRI ⇒ `ONTO-EXPORT-001`（error），不做静默净化。
//!
//! # 确定性
//!
//! 容器全是 `BTreeMap`/`Vec`；形状按「类型 → 属性 → 关系 → 约束」分组、组内按标识
//! 字典序（约束按声明顺序）；不写时间戳、不写绝对路径、不生成随机标识。同一 `Graph`
//! 两次导出**逐字节相同**（有用例钉住）。

pub mod export;

pub use export::export_shacl;

use onto_core::api::{codes, Diagnostic, OntoError};

use crate::sql::LossItem;

pub(crate) use crate::sql::loss::{LossSink};

/// `onto:` 前缀（与 [`crate::jsonld`] 的 `onto` 前缀一致，便于两格式对齐）。
pub const ONTO_PREFIX: &str = "https://onto.example/onto#";

/// 数据图词表前缀，**与 [`crate::jsonld`] 的 `@vocab` 逐字相同**。
///
/// 这条对齐不是风格问题：SHACL shapes 的 `sh:targetClass` / `sh:path` 必须指向
/// 数据图里真实存在的 IRI，否则「导出 shapes → 校验导出的数据」这条路走不通
/// （JSON-LD 导出把类型写成 `@type: Device`、属性写成裸谓词 `sn`，展开后正是
/// `vocab:Device` / `vocab:sn`）。
pub const VOCAB_PREFIX: &str = "https://onto.example/vocab#";

/// Turtle 前缀声明块（固定，不按 schema 动态生成，不联网）。
pub const PREFIXES: &str = "\
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix onto: <https://onto.example/onto#> .
@prefix prov: <http://www.w3.org/ns/prov#> .
@prefix time: <http://www.w3.org/2006/time#> .
@prefix vocab: <https://onto.example/vocab#> .
";

/// SHACL 的有损清单（05 Q-08 的权威副本；顺序即文件头顺序）。
pub const LOSS_ITEMS: &[LossItem] = &[
    LossItem {
        id: "unique-key",
        summary: "唯一性（ONTO-KEY-001：键/字段唯一）没有 SHACL Core 断言：SHACL 校验单节点，不校验图上的键唯一",
    },
    LossItem {
        id: "acyclic-cycle",
        summary: "无环（ONTO-CYCLE-001）需要全图可达性，SHACL Core 无等价物（SHACL-SPARQL 不在 v1 支持范围）",
    },
    LossItem {
        id: "disjoint-types",
        summary: "类型互斥（disjoint）需要跨节点计数，SHACL Core 无等价物",
    },
    LossItem {
        id: "no-overlap-time",
        summary: "时态区间不重叠（ONTO-TIME-001）需要比较两个属性值，SHACL Core 无等价物",
    },
    LossItem {
        id: "multi-valued",
        summary: "多值属性（DataType::List）的元素类型不可强制：sh:qualifiedValueShape 只能统计、不能拒绝不匹配的值",
    },
    LossItem {
        id: "json-datatype",
        summary: "JSON 属性（DataType::Json）没有对应的 xsd 数据类型：导出时不写 sh:datatype，内部结构不受约束",
    },
    LossItem {
        id: "vocab-collision",
        summary: "数据图 IRI 用短名展开（与 JSON-LD 的 @vocab 对齐）：不同命名空间下的同名类型/属性会撞成同一个 IRI，且含非 PN_CHARS 字符的短名按 `_xx` 转义后可能与原名撞车",
    },
    LossItem {
        id: "range-bound-literal",
        summary: "非数值区间边界以普通字符串字面量输出（不带 xsd 数据类型）：与目标值的比较可能失败",
    },
    LossItem {
        id: "relation-cardinality",
        summary: "关系两端基数（src/dst 至少、至多几条）需要对「同一源/目标上的关系实例」计数，SHACL Core 没有聚合断言；可表达的部分（每条关系实例恰有一个 onto:from / onto:to）已落成 shapes",
    },
    LossItem {
        id: "reference-unresolved",
        summary: "约束/关系引用的类型或属性不在 schema 里：无法生成 sh:path 或 sh:class，只落为说明性 shape",
    },
    LossItem {
        id: "dangling-reference",
        summary: "引用型属性在导出里是实体标识的字符串字面量：SHACL Core 无法校验「该标识指向一个存在且属于目标类的节点」（ONTO-REF-001 的这一面未覆盖；需要 SHACL-SPARQL 或图级检查）",
    },
    LossItem {
        id: "type-metadata",
        summary: "类型元数据（种类 kind、label、description、is_abstract）只落为 rdfs:comment/rdfs:label：机器不可读",
    },
    LossItem {
        id: "abstract-type",
        summary: "抽象类型（is_abstract）没有 SHACL 等价物：仍生成 shape，不阻止它被实例化",
    },
    LossItem {
        id: "namespace-iri-base",
        summary: "命名空间 iri_base 不落 SHACL：IRI 由 onto: 前缀 + 十六进制转义生成，不带业务 IRI 前缀",
    },
    LossItem {
        id: "instance-data",
        summary: "实例数据（实体与关系实例）不在 SHACL 范围内：导出的是 shapes（约束），不是数据图",
    },
    LossItem {
        id: "assertions",
        summary: "断言（Graph.assertions）不在 SHACL 范围内",
    },
    LossItem {
        id: "evidence",
        summary: "证据引用（evidence_refs）与 ONTO-EVID-001 不在 SHACL Core 范围内",
    },
    LossItem {
        id: "temporal",
        summary: "双时态（valid_from/to、tx_from/to）不在 SHACL 范围内",
    },
    LossItem {
        id: "source-span",
        summary: "源位置（SourceSpan）不在 SHACL 范围内",
    },
    LossItem {
        id: "closed-world",
        summary: "闭世界语义只在类型层用 sh:closed 近似：SHACL 的闭包以 shapes 为准，内核的闭世界以 schema 为准，二者不完全等价（02 §10.2：不一致时以内核为准）",
    },
];

/// 按 `id` 取清单项。
pub fn loss_item(id: &str) -> Option<&'static LossItem> {
    crate::sql::loss::find(LOSS_ITEMS, id)
}

/// 一个 SHACL 导出结果：Turtle 文本 + 有损诊断。
///
/// 与 [`crate::sql::SqlDdl`] 同一条纪律：文本与诊断必须一起交出去（R4），
/// 因此只有 [`into_parts`](Self::into_parts) 这一个拆口。
#[derive(Clone, Debug)]
pub struct Shacl {
    ttl: String,
    diagnostics: Vec<Diagnostic>,
}

impl Shacl {
    /// Turtle 文本。
    pub fn ttl(&self) -> &str {
        &self.ttl
    }

    /// Turtle 字节（UTF-8；确定性判据断言用）。
    pub fn bytes(&self) -> &[u8] {
        self.ttl.as_bytes()
    }

    /// 有损诊断（`ONTO-LINT-008` warning，按首次发生顺序）。
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// 显式拆成 `(Turtle, 诊断)`。
    pub fn into_parts(self) -> (String, Vec<Diagnostic>) {
        (self.ttl, self.diagnostics)
    }
}

/// 标识 → Turtle `PN_LOCAL` 安全且**单射**的局部名。
///
/// 规则：`[A-Za-z0-9-]` 原样；其余每个 UTF-8 字节写成 `_xx`（小写十六进制），
/// `_` 自身写成 `_5f`（因此原串里的 `_xx` 不会被误读成语义等价）。空标识符无法
/// 单射（两个无名结构会撞成同一个 IRI）⇒ `ONTO-EXPORT-001`。
pub fn local_name(raw: &str) -> Result<String, OntoError> {
    if raw.is_empty() {
        return Err(OntoError::new(
            codes::EXPORT_001,
            "SHACL 导出遇到空标识：无法生成单射 IRI",
        )
        .with_hint("给该结构补一个非空名字后重新导出（本导出器不做静默净化）"));
    }
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch);
        } else {
            out.push_str(&format!("_{byte:02x}"));
        }
    }
    Ok(out)
}

/// Turtle 字符串字面量（双引号 + 转义；控制字符走 `\uXXXX`，因此不可能截断语句）。
pub fn turtle_literal(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => out.push_str(&format!("\\u{:04X}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// `sh:closed` 的豁免谓词：JSON-LD 导出在节点上写的 `onto:*` 元数据与证据谓词。
///
/// 直接复用 [`crate::jsonld`] 的常量而不是手抄字符串——两处漂移会让「用导出的 shapes
/// 校验导出的数据」立刻假红（或更糟：闭世界变哑巴）。`rdf:type` 是 SHACL 的惯例豁免。
pub fn ignored_properties() -> String {
    use crate::jsonld;
    let mut parts: Vec<String> = vec!["rdf:type".to_owned()];
    for key in [
        jsonld::KIND_KEY,
        jsonld::FROM_KEY,
        jsonld::TO_KEY,
        jsonld::ENTITY_KEY,
        jsonld::LABEL_KEY,
        jsonld::STATUS_KEY,
        jsonld::SPAN_KEY,
        jsonld::EVIDENCE_KEY,
        jsonld::VALID_FROM_KEY,
        jsonld::VALID_TO_KEY,
        jsonld::TX_FROM_KEY,
        jsonld::TX_TO_KEY,
    ] {
        parts.push(key.to_owned());
    }
    format!("( {} )", parts.join(" "))
}

/// 数据图里的**类** IRI：JSON-LD 导出的 `@type` 是类型的限定名原样（`pv:Device`），
/// 所以这里用 IRI 引用形式 `<pv:Device>`，两者展开后是同一个 IRI。
pub(crate) fn class_iri(type_id: &str) -> Result<String, OntoError> {
    if type_id.is_empty() {
        return Err(OntoError::new(
            codes::EXPORT_001,
            "SHACL 导出遇到空类型名：无法生成类 IRI",
        )
        .with_hint("给该类型补一个名字后重新导出（本导出器不做静默净化）"));
    }
    // IRIREF 禁止的字符（`<` `>` `"` `{` `}` `|` `^` `` ` `` `\` 与控制字符）一律百分号转义。
    let mut out = String::with_capacity(type_id.len() + 2);
    out.push('<');
    for byte in type_id.as_bytes() {
        let ch = *byte as char;
        match ch {
            '<' | '>' | '"' | '{' | '}' | '|' | '^' | '`' | '\\' => {
                out.push_str(&format!("%{byte:02X}"))
            }
            ch if ch.is_control() || ch == ' ' => out.push_str(&format!("%{byte:02X}")),
            ch => out.push(ch),
        }
    }
    out.push('>');
    Ok(out)
}

/// 数据图里的**谓词** IRI：`vocab:` + 属性短名（与 JSON-LD 的 `@vocab` 对齐）。
///
/// 用的是**短名**（`Device`、`sn`）而不是限定名，因为 JSON-LD 导出的 `@type` 与
/// 谓词就是短名；两个命名空间下的同名短名会撞成同一个 IRI，这是清单项
/// `vocab-collision`（已声明，不静默）。
pub(crate) fn vocab_iri(short_name: &str) -> Result<String, OntoError> {
    if short_name.is_empty() {
        return Err(OntoError::new(
            codes::EXPORT_001,
            "SHACL 导出遇到空标识：无法生成数据图 IRI",
        )
        .with_hint("给该结构补一个非空名字后重新导出（本导出器不做静默净化）"));
    }
    let mut out = String::with_capacity(short_name.len());
    for byte in short_name.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            // `_` 是合法的 `PN_CHARS`，**不能**转义：JSON-LD 的谓词就是裸名
            // （`located_at`），转义后 shapes 与数据图就对不上了。
            out.push(ch);
        } else {
            out.push_str(&format!("_{byte:02x}"));
        }
    }
    Ok(format!("vocab:{out}"))
}

pub(crate) fn type_shape_iri(id: &str) -> Result<String, OntoError> {
    Ok(format!("onto:ts_{}", local_name(id)?))
}

pub(crate) fn property_shape_iri(id: &str) -> Result<String, OntoError> {
    Ok(format!("onto:ps_{}", local_name(id)?))
}

pub(crate) fn relation_shape_iri(id: &str) -> Result<String, OntoError> {
    Ok(format!("onto:rs_{}", local_name(id)?))
}

pub(crate) fn constraint_shape_iri(id: &str) -> Result<String, OntoError> {
    Ok(format!("onto:cs_{}", local_name(id)?))
}

/// 有损清单的文件头块（Turtle 用 `#`）。
pub(crate) fn loss_header() -> String {
    crate::sql::loss::header(LOSS_ITEMS, "#")
}

#[cfg(test)]
mod tests;
