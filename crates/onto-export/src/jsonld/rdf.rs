//! RDF 投影：`Graph` → 三元组集合，供 `jsonld` / `turtle` / `ntriples` 三方共用
//! （02-设计.md §10.1.1；判据 04-验收与测试.md AC-23）。
//!
//! # 为什么投影写在 `jsonld` 里
//!
//! 三种 RDF 序列化必须**同源**：只要有一处自己算 IRI，两边就会漂移，
//! 「语义等价」就变成人工结论。所以展开规则（[`Vocabulary::expand`]）和三元组
//! 构造都在这里实现一次，Turtle / N-Triples 只做渲染。本文件放在 `jsonld/` 下的
//! 原因是本波 OWN 只覆盖 `jsonld/**`、`turtle/**`、`ntriples/**`（brief #281）。
//!
//! # 投影范围（= 有损清单的边界）
//!
//! 投影只覆盖 JSON-LD `@graph` 里的**实例图**：实体 / 关系实例的节点、它们的
//! `rdf:type`、属性谓词、`onto:*` 元数据、证据、双时态。以下三项在 RDF 侧**没有**
//! 对应结构，它们在两个序列化格式的文件头里被逐条声明（AC-23），绝不静默丢：
//!
//! | 清单项 | 说明 |
//! |---|---|
//! | `schema-not-in-rdf` | 类型层（types / properties / relations / constraints / namespaces）只在 JSON-LD 的 `onto:schema` 里 |
//! | `assertions-not-in-rdf` | 断言只在 JSON-LD 的 `onto:assertions` 里 |
//! | `meta-not-in-rdf` | 文件头 `onto:meta` 只描述导出物自身 |
//! | `span-as-literal` | `onto:span` 在 JSON-LD 是对象，RDF 侧压成 `file:line:column[+len]` 字面量 |
//! | `evidence-as-literal` | 证据引用以字面量承载（不解析为节点引用） |
//! | `ref-as-literal` | 属性里的实体引用以字面量承载（JSON-LD 侧亦然，不产生 node reference） |
//! | `time-as-literal` | 业务时间以字面量挂 `time:hasBeginning` / `time:hasEnd`，不展开 `time:Instant` 结构 |
//! | `relation-as-statement` | 关系实例是**标准 RDF 具体化**（`rdf:Statement` + 三个位置），不是一条命名边；具体化主语的 IRI 是关系标识的百分号编码（[`reification_iri`]），双射、可回读 |
//!
//! # 确定性（R4）
//!
//! 三元组按 `(主语, 谓词, 宾语)` 的渲染文本字典序排序、去重（RDF 图是**集合**；
//! 去重只合并完全相同的三元组，不是丢信息），再渲染。同输入两次导出字节完全相同。

use std::collections::BTreeSet;

use onto_core::api::OntoError;
use onto_core::graph::Graph;
use onto_core::version::Bitemporal;

use super::{
    unsupported, Vocabulary, ASSERTIONS_KEY, ENTITY_KEY, EVIDENCE_KEY, FROM_KEY, KIND_ENTITY, KIND_KEY,
    KIND_RELATION, LABEL_KEY, MODEL_FORMAT, OBJECT_KEY, PREDICATE_KEY, SCHEMA_KEY, SPAN_KEY,
    STATUS_KEY, SUBJECT_KEY, TO_KEY, TX_FROM_KEY, TX_TO_KEY, VALID_FROM_KEY, VALID_TO_KEY,
};

/// `rdf:type` 的 IRI。
pub const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
/// `rdf:Statement` 的 IRI（关系实例的具体化节点类型）。
pub const RDF_STATEMENT: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#Statement";
/// `rdf:subject`（具体化的主语位置）。
pub const RDF_SUBJECT: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#subject";
/// `rdf:predicate`（具体化的谓词位置）。
pub const RDF_PREDICATE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#predicate";
/// `rdf:object`（具体化的宾语位置）。
pub const RDF_OBJECT: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#object";
/// 具体化节点的 IRI 基座（见 [`reification_iri`]）。
pub const REIFICATION_BASE: &str = "urn:onto:reif:";

/// `unreserved`（RFC 3986 §2.3）：百分号编码后**不需要**再转义的那批字符。
fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

/// 关系实例标识 → 具体化节点的 IRI。
///
/// # 为什么不直接把关系标识拼进 IRI（缺陷 #26）
///
/// 关系标识是属性图的名字（`pv:located_at@pv:Device/INV-001->pv:Station/ST-001`，
/// 由 onto-lang 的 `{relation}@{from}->{to}` 生成）。里面的 `@` 与 `>` 让它**不是**合法
/// IRI：`>` 在 `IRIREF` 里根本不能出现，rdflib 会报 `does not look like a valid URI`。
///
/// # 为什么是百分号编码，而不是另造一个身份
///
/// 编码是**双射**（[`relation_id_from_reification`] 是它的逆），所以具体化节点承载的
/// 就是关系实例**原本的身份**，不是一个新发明的标识；换一种写法而已（RFC 3986 §2.1
/// 规定的做法：把不能出现在 IRI 里的字节写成 `%XX`）。因此往返后 `RelationInstance.id`
/// 逐字节不变。
///
/// # 为什么不用空白节点
///
/// 02 §19.3.1 第 6 条：空白节点只允许承载匿名类表达式，**不得**承载关系实例
/// （nodeID 一变化就把语义丢了）。另一条硬约束是判据侧：`04 AC-23` 的
/// 「jsonld 覆盖 turtle 的全部三元组」是**集合包含**，而 rdflib 解析 Turtle / N-Triples
/// 时会给空白节点**重新编号**（每次运行都不同），所以任何空白节点三元组都不可能
/// 出现在「覆盖」关系里。命名节点是能同时满足「身份确定」「三格式同图」「IRI 合法」
/// 的唯一形式。
pub fn reification_iri(relation_id: &str) -> String {
    let mut out = String::with_capacity(REIFICATION_BASE.len() + relation_id.len());
    out.push_str(REIFICATION_BASE);
    for byte in relation_id.as_bytes() {
        if is_unreserved(*byte) {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// [`reification_iri`] 的逆：具体化 IRI → 关系实例标识。
///
/// 不是本格式的具体化 IRI（前缀不对）、或百分号转义坏了 ⇒ `None`（调用方报
/// `ONTO-EXPORT-001`，不静默换一个标识）。
pub fn relation_id_from_reification(iri: &str) -> Option<String> {
    let encoded = iri.strip_prefix(REIFICATION_BASE)?;
    let bytes = encoded.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = encoded.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `xsd:string` 的 IRI。
pub const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";
/// `xsd:integer` 的 IRI。
pub const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";
/// `xsd:double` 的 IRI。
pub const XSD_DOUBLE: &str = "http://www.w3.org/2001/XMLSchema#double";
/// `xsd:boolean` 的 IRI。
pub const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";

/// 三元组的宾语。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Term {
    /// 命名节点（IRI）。
    Iri(String),
    /// 字面量：词汇形态 + 数据类型 IRI。
    Literal { lexical: String, datatype: String },
}

impl Term {
    /// 字面量（`xsd:string`）。
    pub fn string(value: impl Into<String>) -> Self {
        Self::Literal {
            lexical: value.into(),
            datatype: XSD_STRING.to_owned(),
        }
    }

    /// 字面量（指定数据类型）。
    pub fn typed(value: impl Into<String>, datatype: &str) -> Self {
        Self::Literal {
            lexical: value.into(),
            datatype: datatype.to_owned(),
        }
    }
}

/// 一条三元组。主语与谓词总是 IRI（RDF 的三元组形状决定）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Triple {
    /// 主语 IRI。
    pub subject: String,
    /// 谓词 IRI。
    pub predicate: String,
    /// 宾语。
    pub object: Term,
}

impl Triple {
    /// 构造一条三元组。
    pub fn new(subject: impl Into<String>, predicate: impl Into<String>, object: Term) -> Self {
        Self {
            subject: subject.into(),
            predicate: predicate.into(),
            object,
        }
    }

    /// N-Triples 行（不含结尾换行）。
    pub fn ntriples(&self) -> String {
        format!(
            "<{}> <{}> {} .",
            escape_iri(&self.subject),
            escape_iri(&self.predicate),
            render_term(&self.object)
        )
    }
}

/// 把图投影成三元组集合（已按 `(主语, 谓词, 宾语)` 排序并去重）。
///
/// 无法表达的值（结构化对象 / null）返回 `ONTO-EXPORT-001`，**不压扁、不丢弃**。
pub fn project(graph: &Graph) -> Result<Vec<Triple>, OntoError> {
    let vocabulary = Vocabulary::from_schema(graph.schema())?;
    let mut triples: Vec<Triple> = Vec::new();

    for id in graph.entity_ids() {
        let entity = graph
            .entity(id)
            .ok_or_else(|| unsupported(format!("实体 {id} 在图上取不到"), "重试导出；持续失败请报内部缺陷"))?;
        let subject = vocabulary.expand(&entity.id, "@id", &entity.id)?;
        triples.push(Triple::new(
            subject.clone(),
            RDF_TYPE.to_owned(),
            Term::Iri(vocabulary.expand(&entity.type_name, "@type", &entity.id)?),
        ));
        triples.push(Triple::new(
            subject.clone(),
            predicate(&vocabulary, KIND_KEY, &entity.id)?,
            Term::string(KIND_ENTITY),
        ));
        collect_properties(&vocabulary, &subject, &entity.properties, &entity.id, &mut triples)?;

        if let Some(key) = &entity.key {
            triples.push(Triple::new(
                subject.clone(),
                predicate(&vocabulary, ENTITY_KEY, &entity.id)?,
                Term::string(key.clone()),
            ));
        }
        for label in &entity.labels {
            triples.push(Triple::new(
                subject.clone(),
                predicate(&vocabulary, LABEL_KEY, &entity.id)?,
                Term::string(label.clone()),
            ));
        }
        if let Some(status) = &entity.status {
            triples.push(Triple::new(
                subject.clone(),
                predicate(&vocabulary, STATUS_KEY, &entity.id)?,
                Term::string(status.clone()),
            ));
        }
        for reference in &entity.evidence_refs {
            triples.push(Triple::new(
                subject.clone(),
                predicate(&vocabulary, EVIDENCE_KEY, &entity.id)?,
                Term::string(reference.clone()),
            ));
        }
        collect_temporal(&vocabulary, &subject, &entity.temporal, &entity.id, &mut triples)?;
        if let Some(span) = &entity.span {
            triples.push(Triple::new(
                subject.clone(),
                predicate(&vocabulary, SPAN_KEY, &entity.id)?,
                Term::string(span_text(span.file.as_str(), span.line, span.col, span.len)),
            ));
        }
    }

    for id in graph.relation_ids() {
        let relation = graph.relation(id).ok_or_else(|| {
            unsupported(format!("关系 {id} 在图上取不到"), "重试导出；持续失败请报内部缺陷")
        })?;
        // 关系**不是**一条命名边。关系实例是属性图里的一个节点（它带属性、证据、
        // 双时态、源位置），所以用 RDF 1.1 标准具体化表示：一个 `rdf:Statement`
        // 节点，三者位置给它承载的三元组，边属性挂在这个节点上。
        //
        // 主语用**命名节点**（[`reification_iri`] 的百分号编码，双射）而不是空白节点：
        // 空白节点在 rdflib 解析 Turtle/N-Triples 时会被重新编号，于是
        // 「jsonld 覆盖 turtle 全部三元组」（04 AC-23 第 2 句）永远不成立。
        let statement = reification_iri(&relation.id);
        triples.push(Triple::new(
            statement.clone(),
            RDF_TYPE.to_owned(),
            Term::Iri(RDF_STATEMENT.to_owned()),
        ));
        // 第二个类型 = 关系自己的类（与 JSON-LD 侧 `@type` 的两项一一对应；
        // 它也是 SHACL 按关系实例类下形状的靶子）。
        triples.push(Triple::new(
            statement.clone(),
            RDF_TYPE.to_owned(),
            Term::Iri(vocabulary.expand(&relation.type_name, PREDICATE_KEY, &relation.id)?),
        ));
        triples.push(Triple::new(
            statement.clone(),
            RDF_SUBJECT.to_owned(),
            Term::Iri(vocabulary.expand(&relation.from, SUBJECT_KEY, &relation.id)?),
        ));
        triples.push(Triple::new(
            statement.clone(),
            RDF_PREDICATE.to_owned(),
            Term::Iri(vocabulary.expand(&relation.type_name, PREDICATE_KEY, &relation.id)?),
        ));
        triples.push(Triple::new(
            statement.clone(),
            RDF_OBJECT.to_owned(),
            Term::Iri(vocabulary.expand(&relation.to, OBJECT_KEY, &relation.id)?),
        ));
        // 属性图视图的边谓词（02 §10.1 映射表：下游与 SHACL shapes 按 onto:from/onto:to
        // 读边）。它们与 rdf:subject/rdf:object 指的是同一对端点，导入口会校验两者一致，
        // 所以不存在「两个真相」的静默分歧。
        triples.push(Triple::new(
            statement.clone(),
            predicate(&vocabulary, FROM_KEY, &relation.id)?,
            Term::Iri(vocabulary.expand(&relation.from, FROM_KEY, &relation.id)?),
        ));
        triples.push(Triple::new(
            statement.clone(),
            predicate(&vocabulary, TO_KEY, &relation.id)?,
            Term::Iri(vocabulary.expand(&relation.to, TO_KEY, &relation.id)?),
        ));
        triples.push(Triple::new(
            statement.clone(),
            predicate(&vocabulary, KIND_KEY, &relation.id)?,
            Term::string(KIND_RELATION),
        ));
        collect_properties(
            &vocabulary,
            &statement,
            &relation.properties,
            &relation.id,
            &mut triples,
        )?;
        for reference in &relation.evidence_refs {
            triples.push(Triple::new(
                statement.clone(),
                predicate(&vocabulary, EVIDENCE_KEY, &relation.id)?,
                Term::string(reference.clone()),
            ));
        }
        collect_temporal(
            &vocabulary,
            &statement,
            &relation.temporal,
            &relation.id,
            &mut triples,
        )?;
        if let Some(span) = &relation.span {
            triples.push(Triple::new(
                statement.clone(),
                predicate(&vocabulary, SPAN_KEY, &relation.id)?,
                Term::string(span_text(span.file.as_str(), span.line, span.col, span.len)),
            ));
        }
    }

    triples.sort();
    triples.dedup();
    Ok(triples)
}

/// 谓词名字 → 绝对 IRI。
fn predicate(vocabulary: &Vocabulary, name: &str, subject: &str) -> Result<String, OntoError> {
    vocabulary.expand(name, "谓词", subject)
}

/// 属性平铺成三元组；数组值展开成多条，结构化值**报错**而不是压扁。
fn collect_properties(
    vocabulary: &Vocabulary,
    subject: &str,
    properties: &std::collections::BTreeMap<String, serde_json::Value>,
    node: &str,
    out: &mut Vec<Triple>,
) -> Result<(), OntoError> {
    for (name, value) in properties {
        let predicate_iri = predicate(vocabulary, name, node)?;
        push_value(subject, &predicate_iri, value, name, node, out)?;
    }
    Ok(())
}

/// JSON 值 → 三元组宾语（`serde_json` 的容器顺序确定，展开顺序无关）。
fn push_value(
    subject: &str,
    predicate_iri: &str,
    value: &serde_json::Value,
    name: &str,
    node: &str,
    out: &mut Vec<Triple>,
) -> Result<(), OntoError> {
    use serde_json::Value;
    match value {
        Value::String(text) => {
            out.push(Triple::new(subject, predicate_iri, Term::string(text.clone())));
            Ok(())
        }
        Value::Bool(flag) => {
            out.push(Triple::new(
                subject,
                predicate_iri,
                Term::typed(flag.to_string(), XSD_BOOLEAN),
            ));
            Ok(())
        }
        Value::Number(number) => {
            let (lexical, datatype) = if number.is_i64() || number.is_u64() {
                (number.to_string(), XSD_INTEGER)
            } else {
                (number.to_string(), XSD_DOUBLE)
            };
            out.push(Triple::new(subject, predicate_iri, Term::typed(lexical, datatype)));
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                push_value(subject, predicate_iri, item, name, node, out)?;
            }
            Ok(())
        }
        other => Err(unsupported(
            format!(
                "节点 {node} 的属性 {name} 是{}值，RDF 序列化无法表达",
                match other {
                    Value::Null => " null",
                    _ => "结构化对象",
                }
            ),
            "改用 --format jsonld（它保留结构化值）；或把该属性拆成标量属性后重导",
        )
        .with_subject(node.to_owned())),
    }
}

/// 双时态 → 三元组：业务时间走 OWL-Time，事务时间保留 `onto:*`（02 §10.1）。
fn collect_temporal(
    vocabulary: &Vocabulary,
    subject: &str,
    temporal: &Bitemporal,
    node: &str,
    out: &mut Vec<Triple>,
) -> Result<(), OntoError> {
    for (key, value) in [
        (VALID_FROM_KEY, temporal.valid_from.as_ref()),
        (VALID_TO_KEY, temporal.valid_to.as_ref()),
        (TX_FROM_KEY, temporal.tx_from.as_ref()),
        (TX_TO_KEY, temporal.tx_to.as_ref()),
    ] {
        if let Some(text) = value {
            out.push(Triple::new(
                subject,
                predicate(vocabulary, key, node)?,
                Term::string(text.clone()),
            ));
        }
    }
    Ok(())
}

/// `onto:span` 的 RDF 侧字面量形态：`file:line:column`，`len` 非 0 时追加 `+len`。
fn span_text(file: &str, line: u32, col: u32, len: u32) -> String {
    if len == 0 {
        format!("{file}:{line}:{col}")
    } else {
        format!("{file}:{line}:{col}+{len}")
    }
}

/// 文件头（`#` 注释）：格式、模型版本、投影范围与有损清单、事务时间声明、确定性。
pub fn header(format: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!("# onto 导出：{format}（RDF 1.1）\n"));
    out.push_str(&format!("# 模型格式版本: {MODEL_FORMAT}\n"));
    out.push_str("# 投影: 与 --format jsonld 的 @graph 同源（同一张实例图，节点/边/谓词集合一致）\n");
    out.push_str("# 事务时间: onto:txFrom / onto:txTo（无 W3C 标准对应，在此声明）\n");
    out.push_str("# 有损清单（RDF 侧无法表达的 JSON 侧结构，逐条声明）:\n");
    for loss in LOSSES {
        out.push_str(&format!("#   - {loss}\n"));
    }
    out.push_str(&format!(
        "# 确定性: 三元组按 (主语, 谓词, 宾语) 字典序排序并去重（RDF 图是集合）\n"
    ));
    out
}

/// RDF 侧的有损清单（与 [`crate::jsonld`] 模块文档、两个序列化的文件头逐条一致）。
pub const LOSSES: &[&str] = &[
    "schema-not-in-rdf: 类型层（types/properties/relations/constraints/namespaces）只在 JSON-LD 的 onto:schema 里",
    "assertions-not-in-rdf: 断言只在 JSON-LD 的 onto:assertions 里",
    "meta-not-in-rdf: 文件头 onto:meta 只描述导出物自身",
    "span-as-literal: onto:span 在 JSON-LD 是对象，RDF 侧压成 \"file:line:column[+len]\" 字面量",
    "evidence-as-literal: 证据引用以字面量承载（不解析为节点引用）",
    "ref-as-literal: 属性里的实体引用以字面量承载（不产生 node reference）",
    "time-as-literal: 业务时间以字面量挂 time:hasBeginning / time:hasEnd，不展开 time:Instant 结构",
    "relation-as-statement: 关系实例落成 rdf:Statement 具体化（rdf:subject/predicate/object），不是一条命名边；具体化 IRI = urn:onto:reif: + 关系标识的百分号编码（双射、可回读）",
];

/// N-Triples 文档（文件头 + 每行一条三元组）。
pub fn ntriples_document(triples: &[Triple]) -> String {
    let mut out = header("N-Triples");
    for triple in triples {
        out.push_str(&triple.ntriples());
        out.push('\n');
    }
    out
}

/// Turtle 文档（文件头 + 按主语分组、同谓词用 `,`、跨谓词用 `;`）。
///
/// 全部 IRI 写成 `<...>` 完整形式：不给 `@prefix` 就不会引入 `PN_LOCAL` 转义这一层
/// 不确定性（模型里的名字带引号/空格时照样是合法 Turtle）。
pub fn turtle_document(triples: &[Triple]) -> String {
    let mut out = header("Turtle");
    let mut index = 0;
    while index < triples.len() {
        let subject = &triples[index].subject;
        out.push_str(&format!("<{}>", escape_iri(subject)));
        let mut first_predicate = true;
        while index < triples.len() && &triples[index].subject == subject {
            let predicate = &triples[index].predicate;
            if first_predicate {
                out.push(' ');
                first_predicate = false;
            } else {
                out.push_str(" ;\n    ");
            }
            if predicate == RDF_TYPE {
                out.push('a');
            } else {
                out.push_str(&format!("<{}>", escape_iri(predicate)));
            }
            out.push(' ');
            let mut first_object = true;
            while index < triples.len()
                && &triples[index].subject == subject
                && &triples[index].predicate == predicate
            {
                if !first_object {
                    out.push_str(" ,\n        ");
                }
                first_object = false;
                out.push_str(&render_term(&triples[index].object));
                index += 1;
            }
        }
        out.push_str(" .\n");
    }
    out
}

/// 宾语渲染（N-Triples 与 Turtle 的字面量写法在本投影里一致）。
pub fn render_term(term: &Term) -> String {
    match term {
        Term::Iri(iri) => format!("<{}>", escape_iri(iri)),
        Term::Literal { lexical, datatype } if datatype == XSD_STRING => {
            format!("\"{}\"", escape_literal(lexical))
        }
        Term::Literal { lexical, datatype } => format!(
            "\"{}\"^^<{}>",
            escape_literal(lexical),
            escape_iri(datatype)
        ),
    }
}

/// 字面量转义（N-Triples / Turtle 共用的子集）。
pub fn escape_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 0x20 || other as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04X}", other as u32));
            }
            other => out.push(other),
        }
    }
    out
}

/// IRI 转义：`IRIREF` 里不允许的字符一律 `\uXXXX`（不产生无效 Turtle/N-Triples）。
pub fn escape_iri(iri: &str) -> String {
    let mut out = String::with_capacity(iri.len());
    for ch in iri.chars() {
        match ch {
            '\\' => out.push_str("\\u005C"),
            '<' => out.push_str("\\u003C"),
            '>' => out.push_str("\\u003E"),
            '"' => out.push_str("\\u0022"),
            '{' => out.push_str("\\u007B"),
            '}' => out.push_str("\\u007D"),
            '|' => out.push_str("\\u007C"),
            '^' => out.push_str("\\u005E"),
            '`' => out.push_str("\\u0060"),
            other if (other as u32) <= 0x20 => out.push_str(&format!("\\u{:04X}", other as u32)),
            other if other as u32 == 0x7f => out.push_str("\\u007F"),
            other => out.push(other),
        }
    }
    out
}

/// 谓词集合（等价性判据的一侧：AC-23「谓词集合一致」）。
pub fn predicate_set(triples: &[Triple]) -> BTreeSet<String> {
    triples.iter().map(|t| t.predicate.clone()).collect()
}

/// JSON-LD 侧不参与 RDF 投影、但确实出现在样本里的顶层成员（供测试说明差集）。
pub const JSON_ONLY_TOP_KEYS: &[&str] = &[SCHEMA_KEY, ASSERTIONS_KEY, super::META_KEY];
