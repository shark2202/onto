//! rdfxml —— OWL 2 的 **RDF/XML 读写**（`02-设计.md` §19.3、§19.3.1）。
//!
//! # 与 `turtle.rs` 的关系（先读这段）
//!
//! RDF/XML 与 Turtle 是**同一张图**的两种语法。三元组层与 OWL 2 结构映射在
//! [`crate::turtle`]（`Term` / `Triple` / `Graph` / `to_graph` / `from_graph`），本模块只做
//! **XML 语法**：模型 → 图 → XML，以及 XML → 图 → 模型。
//! 因此"三格式语义等价"不是靠两条映射各写一遍来对（那样两边一错就一起错、还判不出来），
//! 而是**同一张图**渲染两次：Turtle 与 RDF/XML 的差异只可能在语法层，图必然同构。
//!
//! # 边界
//!
//! 只做语法/图 ↔ 结构模型（[`crate::model`]），**不做推理**（NG-01）。
//! 手写 XML 解析器（本 crate 没有 XML 依赖，`Cargo.toml` 是 LOCK）：只实现 RDF/XML 需要的子集
//! （元素/属性/文本/CDATA/注释/PI/DOCTYPE 跳过、实体引用、名字空间作用域）。
//!
//! # RDF/XML 的写法（逐条对上 W3C *RDF/XML Syntax Specification* §7 的 grammar productions）
//!
//! | 产物 | 依据 | 说明 |
//! |---|---|---|
//! | `<rdf:RDF xmlns:owl=… xmlns:rdf=… xmlns:rdfs=… xmlns:xsd=…>` | §7.2.8 | 根元素；固定前缀 + 动态 `ns1,ns2…`（按名字空间字典序分配） |
//! | `<owl:Class rdf:about="…"/>` | §7.2.11 typed node element | "主语只有**一条** `rdf:type` 且宾语是 OWL/RDFS 词表" 时用类型化节点元素 |
//! | `<rdf:Description rdf:about="…">` | §7.2.12 | 其余情况（多条 `rdf:type`、匿名主语） |
//! | `<rdfs:subClassOf rdf:resource="…"/>` | §7.2.5 property element `resource` | 宾语是 IRI |
//! | `<rdfs:subClassOf><owl:Restriction rdf:nodeID="g3">…` | §7.2.5 嵌套节点元素 | 宾语是空白节点时**嵌套**（空白节点是树，不重复展开） |
//! | `<rdfs:comment xml:lang="zh">设备</rdfs:comment>` | §7.2.5 `xml:lang` | 带语言的字面量 |
//! | `<owl:versionInfo rdf:datatype="…">40</owl:versionInfo>` | §7.2.5 `rdf:datatype` | 带数据类型的字面量 |
//!
//! # 与 Protégé / OWL API 的兼容（02 §19.3.1 六条）
//!
//! 1. 关系是**三元组**（`s p o`），没有 `from`/`to` 私有谓词、没有合成 IRI；
//! 2. IRI 一律**绝对**（写不出相对 IRI：`ONTO-EXPORT-001`）；
//! 3. 必有本体头 `<owl:Ontology rdf:about="…">`（含 `owl:versionIRI`/`owl:imports`，有则写）；
//! 4. `Declaration(...)` 一律写成 `rdf:type owl:Class|owl:ObjectProperty|owl:DatatypeProperty|owl:AnnotationProperty|owl:NamedIndividual`；
//! 5. 约束落成 `<owl:Restriction>` + `owl:onProperty` + `owl:someValuesFrom`/`owl:cardinality`…；
//! 6. 空白节点只承载**匿名类表达式/数据范围/具体化**，不承载关系实例。
//!
//! **不声称"已通过 OWL API 验证"**（05 Q-20：`hppcrt` 仍缺）。本模块的判据是
//! `rdflib` 7.6 的 RDF 图层（解析零警告 + 图同构），不是 OWL API 的结构映射层。
//!
//! # 确定性（R4）
//!
//! 主语按 [`Term::key`] 字典序；每个主语的属性按 `(谓词, 宾语键)` 字典序；
//! 动态前缀按名字空间字典序编号 `ns1, ns2…`；空白节点编号继承 [`crate::turtle::to_graph`]
//! （`g0, g1…`，由公理遍历顺序决定）。两次写出**逐字节相同**。
//!
//! # 读入侧支持的子集（其余一律报诊断，不猜）
//!
//! 支持：类型化节点元素 / `rdf:Description`、`rdf:about` / `rdf:nodeID` / `rdf:ID`（需 `xml:base`）、
//! 属性写法（property attributes）、`rdf:resource` / `rdf:nodeID` / `rdf:datatype` / `xml:lang`、
//! 嵌套节点元素、`rdf:parseType="Resource"`、名字空间作用域与实体引用。
//! **不支持**（报 `ONTO-REF-001`）：`rdf:parseType="Literal"` / `"Collection"`、
//! `rdf:li` 容器简写、属性元素上的 `rdf:ID` 重ification 简写。
//!
//! ```
//! use onto_owl::model::{Axiom, AxiomKind, ClassExpression, Entity, Ontology};
//! use onto_owl::rdfxml::{read_rdfxml, write_rdfxml_string};
//!
//! let mut onto = Ontology::new("http://example.org/A");
//! onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::Class(
//!     "http://example.org/A".into(),
//! ))));
//! onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
//!     ClassExpression::Atomic("http://example.org/A".into()),
//!     ClassExpression::Atomic("http://example.org/B".into()),
//! )));
//! let text = write_rdfxml_string(&onto).expect("可写出");
//! let back = read_rdfxml(&text, "model.owl").expect("可读回");
//! assert_eq!(back.iri, onto.iri);
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use onto_core::api::{codes, Diagnostic, OntoError, SourceSpan};

use crate::model::{AnnotationValue, Literal, Ontology};
use crate::turtle::{
    from_graph, is_writable_iri, is_xml_char, to_graph, Graph, Term, Triple, PREFIXES,
    VOCAB_TYPE_OBJECTS,
};

const RDF_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#RDF";
const RDF_DESCRIPTION: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#Description";
const RDF_ABOUT: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#about";
const RDF_NODE_ID: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nodeID";
const RDF_ID: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#ID";
const RDF_RESOURCE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#resource";
const RDF_DATATYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#datatype";
const RDF_PARSE_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#parseType";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";

fn diag(code: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, message)
}

fn export_error(subject: impl Into<String>, message: impl Into<String>, hint: &str) -> Diagnostic {
    diag(codes::EXPORT_001, message)
        .with_subject(subject)
        .with_hint(hint)
}

fn dedup_diags(diags: &mut Vec<Diagnostic>) {
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    diags.retain(|d| seen.insert((d.code.clone(), d.subject.clone().unwrap_or_default())));
}

// ---------------------------------------------------------------------------
// 名字空间 → QName
// ---------------------------------------------------------------------------

/// 把 IRI 拆成 `(名字空间, 本地名)`：按最后一个 `#`（优先）或最后一个 `/` 切。
fn split_iri(iri: &str) -> Option<(&str, &str)> {
    // 先按 `#`，再按 `/`，最后按 URN 形态的最后一个 `:`（`urn:test:dp` → `urn:test:` + `dp`）。
    let index = iri
        .rfind('#')
        .map(|i| i + 1)
        .or_else(|| iri.rfind('/').map(|i| i + 1))
        .or_else(|| iri.rfind(':').map(|i| i + 1))?;
    let (namespace, local) = iri.split_at(index);
    if namespace.is_empty() || local.is_empty() {
        return None;
    }
    Some((namespace, local))
}

/// QName 的本地名是否合法（NCName 的实用子集）。
fn is_ncname(local: &str) -> bool {
    !local.is_empty()
        && local
            .chars()
            .next()
            .map(|c| c.is_alphabetic() || c == '_')
            .unwrap_or(false)
        && local
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// 名字空间 → 前缀表（固定四个 + 动态 `ns1,ns2…`，按名字空间字典序分配）。
struct Namespaces {
    prefix_of: BTreeMap<String, String>,
}

impl Namespaces {
    fn build(graph: &Graph) -> Self {
        let mut used: BTreeSet<String> = BTreeSet::new();
        for triple in graph.triples() {
            if let Some((namespace, local)) = split_iri(&triple.predicate) {
                if is_ncname(local) {
                    used.insert(namespace.to_string());
                }
            }
            if let Some(iri) = triple.object.as_iri() {
                // 只有类型化节点元素才需要 QName；这里保守地把所有宾语 IRI 也算进来，
                // 结果只是多声明一个前缀，不影响语义。
                if let Some((namespace, local)) = split_iri(iri) {
                    if is_ncname(local) {
                        used.insert(namespace.to_string());
                    }
                }
            }
            if let Term::Literal(literal) = &triple.object {
                if let Some(datatype) = &literal.datatype {
                    if let Some((namespace, local)) = split_iri(datatype) {
                        if is_ncname(local) {
                            used.insert(namespace.to_string());
                        }
                    }
                }
            }
        }
        let mut prefix_of: BTreeMap<String, String> = BTreeMap::new();
        for (prefix, namespace) in PREFIXES {
            prefix_of.insert(namespace.to_string(), prefix.to_string());
        }
        let mut counter = 0usize;
        for namespace in used {
            if prefix_of.contains_key(&namespace) {
                continue;
            }
            counter += 1;
            prefix_of.insert(namespace, format!("ns{counter}"));
        }
        Self { prefix_of }
    }

    /// 全部要声明的 `(前缀, 名字空间)`，按前缀字典序（固定四个 + 动态）。
    fn declarations(&self) -> Vec<(String, String)> {
        let mut items: Vec<(String, String)> = self
            .prefix_of
            .iter()
            .map(|(namespace, prefix)| (prefix.clone(), namespace.clone()))
            .collect();
        items.sort();
        items
    }

    /// IRI → `前缀:本地名`。拆不出来就返回 `None`（调用方报 `ONTO-EXPORT-001`）。
    fn qname(&self, iri: &str) -> Option<String> {
        let (namespace, local) = split_iri(iri)?;
        if !is_ncname(local) {
            return None;
        }
        let prefix = self.prefix_of.get(namespace)?;
        Some(format!("{prefix}:{local}"))
    }
}

/// XML 正文转义。
fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    out
}

/// XML 属性值转义（另需转义引号与空白控制字符，否则回读会丢）。
fn escape_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 写
// ---------------------------------------------------------------------------

/// XML 1.0 不允许控制字符（除 0x09/0x0A/0x0D）：RDF/XML 是 XML 文档，写不进去就报错，
/// **不**悄悄替换成 `\uFFFD`（那会改语义）。
fn check_xml_chars(text: &str, subject: &str, what: &str, diags: &mut Vec<Diagnostic>) {
    if let Some(bad) = text.chars().find(|c| !is_xml_char(*c)) {
        diags.push(export_error(
            subject.to_string(),
            format!(
                "{what} 里含 XML 1.0 不允许的字符 U+{:04X}，写不成 RDF/XML",
                bad as u32
            ),
            "同一条数据可以用 `--format turtle` 写出；RDF/XML 侧必须拒绝而不是替换字符（R3）",
        ));
    }
}

fn validate_xml_chars(graph: &Graph, diags: &mut Vec<Diagnostic>) {
    for triple in graph.triples() {
        let subject = triple.subject.key();
        check_xml_chars(&triple.predicate, &subject, "谓词 IRI", diags);
        for term in [&triple.subject, &triple.object] {
            match term {
                Term::Iri(iri) => check_xml_chars(iri, &subject, "IRI", diags),
                Term::Bnode(id) => {
                    check_xml_chars(id, &subject, "空白节点标签", diags);
                    if !is_ncname(id) {
                        diags.push(export_error(
                            id.clone(),
                            format!("空白节点标签 `_:{id}` 不是合法 NCName，写不成 rdf:nodeID"),
                            "NCName 必须以字母/下划线开头（Turtle 允许纯数字，RDF/XML 不允许）",
                        ));
                    }
                }
                Term::Literal(literal) => {
                    check_xml_chars(&literal.lexical, &subject, "字面量正文", diags);
                    if let Some(language) = &literal.language {
                        check_xml_chars(language, &subject, "语言标记", diags);
                    }
                    if let Some(datatype) = &literal.datatype {
                        check_xml_chars(datatype, &subject, "数据类型 IRI", diags);
                    }
                }
            }
        }
    }
}

/// 写 RDF/XML 到字符串。失败时返回非空诊断（`ONTO-EXPORT-001`），不产生半份产物。
pub fn write_rdfxml_string(onto: &Ontology) -> Result<String, Vec<Diagnostic>> {
    let graph = to_graph(onto)?;
    let mut char_diags: Vec<Diagnostic> = Vec::new();
    validate_xml_chars(&graph, &mut char_diags);
    if !char_diags.is_empty() {
        dedup_diags(&mut char_diags);
        return Err(char_diags);
    }
    let namespaces = Namespaces::build(&graph);
    let mut diags: Vec<Diagnostic> = Vec::new();

    let mut groups: BTreeMap<String, Vec<Triple>> = BTreeMap::new();
    for triple in graph.triples() {
        groups
            .entry(triple.subject.key())
            .or_default()
            .push(triple.clone());
    }

    let mut writer = XmlWriter {
        namespaces,
        groups,
        out: String::new(),
        emitted: BTreeSet::new(),
        diags: Vec::new(),
    };

    writer.out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    writer.out.push_str(
        "<!-- OWL 2 RDF/XML —— 由 onto-owl 写出。确定性（02 §19.3 / R4）：主语按 IRI 字典序、\n\
         属性按 (谓词,宾语) 字典序、动态前缀按名字空间字典序分配、空白节点编号由公理遍历顺序决定。\n\
         两次写出逐字节相同。 -->\n",
    );
    writer.out.push_str("<rdf:RDF");
    for (prefix, namespace) in writer.namespaces.declarations() {
        writer.out.push_str(&format!(
            "\n         xmlns:{prefix}=\"{}\"",
            escape_attr(&namespace)
        ));
    }
    writer.out.push_str(">\n");

    // 只从"根主语"开始写：被别人当宾语引用过的空白节点由嵌套展开（否则会重复展开）。
    let mut referenced: BTreeSet<String> = BTreeSet::new();
    for triple in graph.triples() {
        if let Term::Bnode(_) = triple.object {
            referenced.insert(triple.object.key());
        }
    }
    let subjects: Vec<String> = writer
        .groups
        .keys()
        .filter(|key| !referenced.contains(*key))
        .cloned()
        .collect();
    for key in subjects {
        let Some(triples) = writer.groups.get(&key).cloned() else { continue };
        let subject = triples[0].subject.clone();
        writer.node(&subject, &triples, 1);
    }

    writer.out.push_str("</rdf:RDF>\n");
    diags.extend(writer.diags);
    if !diags.is_empty() {
        dedup_diags(&mut diags);
        return Err(diags);
    }
    Ok(writer.out)
}

/// 写 RDF/XML 到 `out`；返回写入的字节数。校验失败时 `out` 一个字节都不被写。
pub fn write_rdfxml(onto: &Ontology, out: &mut dyn Write) -> Result<usize, Vec<Diagnostic>> {
    let text = write_rdfxml_string(onto)?;
    out.write_all(text.as_bytes())
        .map_err(|e| vec![diag(codes::IO_001, format!("写 RDF/XML 失败：{e}"))])?;
    Ok(text.len())
}

struct XmlWriter {
    namespaces: Namespaces,
    groups: BTreeMap<String, Vec<Triple>>,
    out: String,
    emitted: BTreeSet<String>,
    diags: Vec<Diagnostic>,
}

impl XmlWriter {
    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push_str("  ");
        }
    }

    /// 类型化节点元素：主语只有一条 `rdf:type` 且宾语属于 OWL/RDFS 词表时用它。
    fn typed_element<'a>(&self, triples: &'a [Triple]) -> Option<(&'a str, &'a Triple)> {
        let mut types: Vec<&Triple> = triples
            .iter()
            .filter(|triple| triple.predicate == RDF_TYPE)
            .collect();
        if types.len() != 1 {
            return None;
        }
        let type_triple = types.pop()?;
        let iri = type_triple.object.as_iri()?;
        if !VOCAB_TYPE_OBJECTS.contains(&iri) {
            return None;
        }
        Some((iri, type_triple))
    }

    fn node(&mut self, subject: &Term, triples: &[Triple], depth: usize) {
        self.emitted.insert(subject.key());
        let typed = self.typed_element(triples).map(|(iri, triple)| (iri.to_string(), triple.key()));
        let element = match &typed {
            Some((iri, _)) => iri.clone(),
            None => RDF_DESCRIPTION.to_string(),
        };
        let Some(element_qname) = self.namespaces.qname(&element) else {
            self.diags.push(export_error(
                element.clone(),
                format!("类型 IRI <{element}> 拆不出 XML QName（名字空间 + NCName）"),
                "IRI 需要有 `#` 或 `/` 分段，且本地名以字母/下划线开头",
            ));
            return;
        };
        self.indent(depth);
        match subject {
            Term::Iri(iri) => {
                self.out
                    .push_str(&format!("<{element_qname} rdf:about=\"{}\"", escape_attr(iri)));
            }
            Term::Bnode(id) => {
                self.out.push_str(&format!(
                    "<{element_qname} rdf:nodeID=\"{}\"",
                    escape_attr(id)
                ));
            }
            Term::Literal(_) => {
                self.diags.push(export_error(
                    subject.key(),
                    "字面量不能当主语（RDF 不允许）",
                    "这是映射实现的问题，不是输入问题",
                ));
                return;
            }
        }

        let properties: Vec<&Triple> = triples
            .iter()
            .filter(|triple| match &typed {
                Some((_, type_key)) => triple.key() != *type_key,
                None => true,
            })
            .collect();

        if properties.is_empty() {
            self.out.push_str("/>\n");
            return;
        }
        self.out.push_str(">\n");
        for triple in properties {
            self.property(&triple.predicate, &triple.object, depth + 1);
        }
        self.indent(depth);
        self.out.push_str(&format!("</{element_qname}>\n"));
    }

    fn property(&mut self, predicate: &str, object: &Term, depth: usize) {
        let Some(predicate_qname) = self.namespaces.qname(predicate) else {
            self.diags.push(export_error(
                predicate.to_string(),
                format!("谓词 IRI <{predicate}> 拆不出 XML QName（名字空间 + NCName）"),
                "IRI 需要有 `#` 或 `/` 分段，且本地名以字母/下划线开头",
            ));
            return;
        };
        match object {
            Term::Iri(iri) => {
                self.indent(depth);
                self.out.push_str(&format!(
                    "<{predicate_qname} rdf:resource=\"{}\"/>\n",
                    escape_attr(iri)
                ));
            }
            Term::Literal(literal) => {
                self.indent(depth);
                self.out.push_str(&format!("<{predicate_qname}"));
                if let Some(language) = &literal.language {
                    self.out
                        .push_str(&format!(" xml:lang=\"{}\"", escape_attr(language)));
                } else if let Some(datatype) = &literal.datatype {
                    // RDF/XML 的 `rdf:datatype` 取**URI 引用**（不是 QName）：写全 IRI，
                    // 否则会被当作相对 IRI 解析（rdflib/Jena 都会这么解）。
                    self.out
                        .push_str(&format!(" rdf:datatype=\"{}\"", escape_attr(datatype)));
                }
                self.out
                    .push_str(&format!(">{}</{predicate_qname}>\n", escape_text(&literal.lexical)));
            }
            Term::Bnode(id) => {
                let key = object.key();
                if !self.emitted.insert(key.clone()) {
                    // 已被别处展开过：只写引用（RDF/XML 允许同一个 nodeID 出现多次）
                    self.indent(depth);
                    self.out.push_str(&format!(
                        "<{predicate_qname} rdf:nodeID=\"{}\"/>\n",
                        escape_attr(id)
                    ));
                    return;
                }
                let Some(triples) = self.groups.get(&key).cloned() else {
                    self.diags.push(export_error(
                        id.clone(),
                        format!("空白节点 _:{id} 在图上没有任何三元组，写不成节点元素"),
                        "空空白节点不是合法的 RDF 图",
                    ));
                    return;
                };
                self.indent(depth);
                self.out.push_str(&format!("<{predicate_qname}>\n"));
                self.node(object, &triples, depth + 1);
                self.indent(depth);
                self.out.push_str(&format!("</{predicate_qname}>\n"));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// XML 解析（RDF/XML 需要的子集）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum XmlEvent {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        empty: bool,
    },
    End {
        name: String,
    },
    Text(String),
}

struct XmlParser<'a> {
    src: &'a str,
    pos: usize,
    line: u32,
    col: u32,
    file: &'a str,
}

impl<'a> XmlParser<'a> {
    fn new(src: &'a str, file: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            col: 1,
            file,
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.src[self.pos..].starts_with(prefix)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.src[self.pos..].chars().next()?;
        self.pos += c.len_utf8();
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn error(&self, message: impl Into<String>) -> Diagnostic {
        diag(codes::PARSE_001, message).with_span(SourceSpan::new(self.file, self.line, self.col))
    }

    fn next_event(&mut self, diags: &mut Vec<Diagnostic>) -> Option<XmlEvent> {
        loop {
            // 文本
            let mut text = String::new();
            while let Some(c) = self.peek() {
                if c == '<' {
                    break;
                }
                if c == '&' {
                    match self.entity(diags) {
                        Some(c) => text.push(c),
                        None => return None,
                    }
                } else {
                    text.push(c);
                    self.bump();
                }
            }
            if !text.is_empty() {
                return Some(XmlEvent::Text(text));
            }

            // 标记
            if self.starts_with("<!--") {
                self.skip_until("-->", diags, "注释")?;
                continue;
            }
            if self.starts_with("<![CDATA[") {
                self.skip_bytes(9);
                let start = self.pos;
                while !self.starts_with("]]>") {
                    if self.bump().is_none() {
                        diags.push(self.error("CDATA 未闭合（缺 `]]>`）"));
                        return None;
                    }
                }
                let body = self.src[start..self.pos].to_string();
                self.skip_bytes(3);
                return Some(XmlEvent::Text(body));
            }
            if self.starts_with("<?") {
                self.skip_until("?>", diags, "处理指令")?;
                continue;
            }
            if self.starts_with("<!") {
                // DOCTYPE 等：跳过，允许内部子集 `[ … ]`
                self.skip_bytes(2);
                let mut depth = 0i32;
                loop {
                    match self.bump() {
                        None => {
                            diags.push(self.error("`<!` 声明未闭合"));
                            return None;
                        }
                        Some('[') => depth += 1,
                        Some(']') => depth -= 1,
                        Some('>') if depth <= 0 => break,
                        Some(_) => {}
                    }
                }
                continue;
            }
            if self.starts_with("</") {
                self.skip_bytes(2);
                let name = self.read_name(diags)?;
                self.skip_until(">", diags, "结束标签")?;
                return Some(XmlEvent::End { name });
            }
            if self.peek() == Some('<') {
                self.bump();
                let name = self.read_name(diags)?;
                let mut attrs: Vec<(String, String)> = Vec::new();
                loop {
                    let had_space = matches!(self.peek(), Some(c) if c.is_whitespace());
                    while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                        self.bump();
                    }
                    if self.starts_with("/>") {
                        self.skip_bytes(2);
                        return Some(XmlEvent::Start {
                            name,
                            attrs,
                            empty: true,
                        });
                    }
                    if self.peek() == Some('>') {
                        self.bump();
                        return Some(XmlEvent::Start {
                            name,
                            attrs,
                            empty: false,
                        });
                    }
                    if !had_space {
                        diags.push(self.error(format!("属性之间必须用空白分隔（元素 `{name}`）")));
                        return None;
                    }
                    let attribute = self.read_name(diags)?;
                    while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                        self.bump();
                    }
                    if self.peek() != Some('=') {
                        diags.push(self.error(format!("属性 `{attribute}` 缺 `=`")));
                        return None;
                    }
                    self.bump();
                    while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                        self.bump();
                    }
                    let quote = match self.peek() {
                        Some(c @ ('"' | '\'')) => {
                            self.bump();
                            c
                        }
                        _ => {
                            diags.push(self.error(format!("属性 `{attribute}` 的值必须加引号")));
                            return None;
                        }
                    };
                    let mut value = String::new();
                    loop {
                        match self.peek() {
                            None => {
                                diags.push(self.error(format!("属性 `{attribute}` 的值未闭合")));
                                return None;
                            }
                            Some(c) if c == quote => {
                                self.bump();
                                break;
                            }
                            Some('&') => match self.entity(diags) {
                                Some(c) => value.push(c),
                                None => return None,
                            },
                            Some(c) => {
                                value.push(c);
                                self.bump();
                            }
                        }
                    }
                    attrs.push((attribute, value));
                }
            }
            if self.peek().is_none() {
                return None;
            }
            diags.push(self.error(format!(
                "无法识别的记号 `{}`",
                self.peek().unwrap_or_default()
            )));
            return None;
        }
    }

    fn read_name(&mut self, diags: &mut Vec<Diagnostic>) -> Option<String> {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || matches!(c, ':' | '_' | '-' | '.') {
                name.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if name.is_empty() {
            diags.push(self.error("期望元素/属性名"));
            return None;
        }
        Some(name)
    }

    fn entity(&mut self, diags: &mut Vec<Diagnostic>) -> Option<char> {
        self.bump(); // '&'
        let mut name = String::new();
        loop {
            match self.bump() {
                None => {
                    diags.push(self.error("实体引用未闭合（缺 `;`）"));
                    return None;
                }
                Some(';') => break,
                Some(c) => name.push(c),
            }
        }
        match name.as_str() {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            other => {
                let value = if let Some(hex) = other.strip_prefix("#x").or(other.strip_prefix("#X"))
                {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = other.strip_prefix('#') {
                    dec.parse::<u32>().ok()
                } else {
                    None
                };
                match value.and_then(char::from_u32) {
                    Some(c) => Some(c),
                    None => {
                        diags.push(self.error(format!("不认识的实体引用 `&{other};`")));
                        None
                    }
                }
            }
        }
    }

    fn skip_bytes(&mut self, count: usize) {
        for _ in 0..count {
            self.bump();
        }
    }

    fn skip_until(
        &mut self,
        terminator: &str,
        diags: &mut Vec<Diagnostic>,
        what: &str,
    ) -> Option<()> {
        let mut consumed = 0usize;
        while !self.starts_with(terminator) {
            if self.bump().is_none() {
                diags.push(self.error(format!("{what}未闭合（缺 `{terminator}`）")));
                return None;
            }
            consumed += 1;
            if consumed > self.src.len() {
                break;
            }
        }
        self.skip_bytes(terminator.len());
        Some(())
    }
}

// ---------------------------------------------------------------------------
// RDF/XML → 图
// ---------------------------------------------------------------------------

struct Reader<'a> {
    parser: XmlParser<'a>,
    scopes: Vec<BTreeMap<String, String>>,
    base: Option<String>,
    lang: Option<String>,
    graph: Graph,
    next_bnode: usize,
    diags: Vec<Diagnostic>,
    file: &'a str,
}

impl<'a> Reader<'a> {
    fn new(src: &'a str, file: &'a str) -> Self {
        Self {
            parser: XmlParser::new(src, file),
            scopes: vec![BTreeMap::new()],
            base: None,
            lang: None,
            graph: Graph::new(),
            next_bnode: 0,
            diags: Vec::new(),
            file,
        }
    }

    fn error(&mut self, message: impl Into<String>) {
        self.diags.push(
            diag(codes::PARSE_001, message)
                .with_span(SourceSpan::new(self.file, self.parser.line, self.parser.col)),
        );
    }

    fn unsupported(&mut self, message: impl Into<String>) {
        self.diags.push(
            diag(codes::REF_001, message)
                .with_span(SourceSpan::new(self.file, self.parser.line, self.parser.col))
                .with_hint("RDF/XML 的这个生产式不在本实现的子集内（见 rdfxml.rs 模块文档的已知边界）"),
        );
    }

    fn fresh_bnode(&mut self) -> Term {
        let id = format!("g{}", self.next_bnode);
        self.next_bnode += 1;
        Term::Bnode(id)
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    /// 读下一个事件，并维护名字空间作用域（Start 压栈、End 弹栈）。
    fn next(&mut self) -> Option<XmlEvent> {
        loop {
            let event = self.parser.next_event(&mut self.diags)?;
            match event {
                XmlEvent::Text(text) => return Some(XmlEvent::Text(text)),
                XmlEvent::Start { name, attrs, empty } => {
                    let mut scope = self.scopes.last().cloned().unwrap_or_default();
                    for (key, value) in &attrs {
                        if let Some(prefix) = key.strip_prefix("xmlns:") {
                            scope.insert(prefix.to_string(), value.clone());
                        } else if key == "xmlns" {
                            scope.insert(String::new(), value.clone());
                        }
                    }
                    self.scopes.push(scope);
                    let _ = empty;
                    return Some(XmlEvent::Start { name, attrs, empty });
                }
                XmlEvent::End { name } => {
                    self.pop_scope();
                    return Some(XmlEvent::End { name });
                }
            }
        }
    }

    fn expand(&mut self, qname: &str) -> Option<String> {
        let (prefix, local) = match qname.find(':') {
            Some(index) => (&qname[..index], &qname[index + 1..]),
            None => ("", qname),
        };
        let scope = self.scopes.last().cloned().unwrap_or_default();
        match scope.get(prefix) {
            Some(namespace) => Some(format!("{namespace}{local}")),
            None => {
                let shown = if prefix.is_empty() { "（默认）" } else { prefix };
                self.error(format!(
                    "名字空间前缀 `{shown}` 未声明（XML 里必须 `xmlns:{prefix}=\"…\"`，RDF/XML 不许猜）"
                ));
                None
            }
        }
    }

    /// 简化基址解析（与 Turtle 侧同口径；不做 RFC 3986 的完整相对引用解析）。
    fn resolve_iri(&mut self, iri: &str) -> Option<String> {
        if iri.contains(':') {
            return Some(iri.to_string());
        }
        let Some(base) = self.base.clone() else {
            self.error(format!(
                "相对 IRI `{iri}` 没有 xml:base 可解析 —— RDF 要求绝对 IRI（02 §19.3.1 第 2 条）"
            ));
            return None;
        };
        if base.ends_with('#') || base.ends_with('/') {
            Some(format!("{base}{iri}"))
        } else if let Some(index) = base.rfind('/') {
            Some(format!("{}{iri}", &base[..=index]))
        } else {
            self.error(format!("基址 `{base}` 无法解析相对 IRI `{iri}`"));
            None
        }
    }

    fn triple(&mut self, subject: Term, predicate: &str, object: Term) {
        self.graph.push(Triple {
            subject,
            predicate: predicate.to_string(),
            object,
        });
    }

    fn read_document(&mut self) -> Option<()> {
        // 根元素
        loop {
            match self.next() {
                None => {
                    self.error("文档里没有 `rdf:RDF` 根元素");
                    return None;
                }
                Some(XmlEvent::Text(text)) => {
                    if !text.trim().is_empty() {
                        self.error("`rdf:RDF` 之前不允许出现非空白文本");
                        return None;
                    }
                }
                Some(XmlEvent::Start { name, empty, .. }) => {
                    let iri = self.expand(&name)?;
                    if iri != RDF_RDF {
                        self.error(format!("根元素必须是 `rdf:RDF`，读到 `{name}`"));
                        return None;
                    }
                    if empty {
                        self.pop_scope();
                        return Some(());
                    }
                    break;
                }
                Some(XmlEvent::End { name }) => {
                    self.error(format!("意外的结束标签 `</{name}>`"));
                    return None;
                }
            }
        }
        loop {
            match self.next() {
                None => {
                    self.error("`rdf:RDF` 未闭合");
                    return None;
                }
                Some(XmlEvent::Text(text)) => {
                    if !text.trim().is_empty() {
                        self.error("`rdf:RDF` 里只允许节点元素（非空白文本不合法）");
                        return None;
                    }
                }
                Some(XmlEvent::End { .. }) => break,
                Some(XmlEvent::Start { name, attrs, empty }) => {
                    self.node_element(&name, &attrs, empty)?;
                }
            }
        }
        Some(())
    }

    fn node_element(
        &mut self,
        name: &str,
        attrs: &[(String, String)],
        empty: bool,
    ) -> Option<Term> {
        let element_iri = self.expand(name)?;
        let mut about: Option<Term> = None;
        let mut node_id: Option<Term> = None;
        let mut property_attributes: Vec<(String, String)> = Vec::new();
        let saved_lang = self.lang.clone();
        let saved_base = self.base.clone();

        for (key, value) in attrs {
            if key == "xml:lang" {
                self.lang = Some(value.clone());
                continue;
            }
            if key == "xml:base" {
                self.base = Some(value.clone());
                continue;
            }
            if key == "xmlns" || key.starts_with("xmlns:") {
                continue;
            }
            let expanded = self.expand(key)?;
            match expanded.as_str() {
                RDF_ABOUT => {
                    let resolved = self.resolve_iri(value)?;
                    about = Some(Term::Iri(resolved));
                }
                RDF_NODE_ID => node_id = Some(Term::Bnode(value.clone())),
                RDF_ID => match self.resolve_iri(&format!("#{value}")) {
                    Some(iri) => about = Some(Term::Iri(iri)),
                    None => return None,
                },
                RDF_PARSE_TYPE => {
                    self.unsupported(format!(
                        "节点元素上的 `rdf:parseType=\"{value}\"` 不在本实现的子集内"
                    ));
                    return None;
                }
                _ => property_attributes.push((expanded, value.clone())),
            }
        }

        if about.is_some() && node_id.is_some() {
            self.error("节点元素同时给了 rdf:about 与 rdf:nodeID（二选一）");
            return None;
        }
        let subject = match (about, node_id) {
            (Some(term), None) => term,
            (None, Some(term)) => term,
            (None, None) => self.fresh_bnode(),
            (Some(_), Some(_)) => unreachable!(),
        };

        if element_iri != RDF_DESCRIPTION {
            self.triple(subject.clone(), RDF_TYPE, Term::Iri(element_iri));
        }
        let lang = self.lang.clone();
        for (predicate, value) in property_attributes {
            self.triple(
                subject.clone(),
                &predicate,
                Term::Literal(match &lang {
                    Some(tag) => Literal::lang(value.clone(), tag.clone()),
                    None => Literal::plain(value.clone()),
                }),
            );
        }

        if empty {
            self.pop_scope();
            self.lang = saved_lang;
            self.base = saved_base;
            return Some(subject);
        }

        loop {
            match self.next() {
                None => {
                    self.error(format!("元素 `{name}` 未闭合"));
                    return None;
                }
                Some(XmlEvent::Text(text)) => {
                    if !text.trim().is_empty() {
                        self.error(format!(
                            "节点元素 `{name}` 里不允许裸文本（`{}`）",
                            text.trim()
                        ));
                        return None;
                    }
                }
                Some(XmlEvent::End { .. }) => break,
                Some(XmlEvent::Start {
                    name: child,
                    attrs,
                    empty: child_empty,
                }) => {
                    self.property_element(&subject, &child, &attrs, child_empty)?;
                }
            }
        }
        self.lang = saved_lang;
        self.base = saved_base;
        Some(subject)
    }

    fn property_element(
        &mut self,
        subject: &Term,
        name: &str,
        attrs: &[(String, String)],
        empty: bool,
    ) -> Option<()> {
        let predicate = self.expand(name)?;
        let mut resource: Option<Term> = None;
        let mut node_id: Option<Term> = None;
        let mut datatype: Option<String> = None;
        let mut parse_type: Option<String> = None;
        let mut property_attributes: Vec<(String, String)> = Vec::new();
        let saved_lang = self.lang.clone();
        let saved_base = self.base.clone();

        for (key, value) in attrs {
            if key == "xml:lang" {
                self.lang = Some(value.clone());
                continue;
            }
            if key == "xml:base" {
                self.base = Some(value.clone());
                continue;
            }
            if key == "xmlns" || key.starts_with("xmlns:") {
                continue;
            }
            let expanded = self.expand(key)?;
            match expanded.as_str() {
                RDF_RESOURCE => {
                    let resolved = self.resolve_iri(value)?;
                    resource = Some(Term::Iri(resolved));
                }
                RDF_NODE_ID => node_id = Some(Term::Bnode(value.clone())),
                RDF_DATATYPE => {
                    let resolved = self.resolve_iri(value)?;
                    datatype = Some(resolved);
                }
                RDF_PARSE_TYPE => parse_type = Some(value.clone()),
                RDF_ID => {
                    self.unsupported(format!(
                        "属性元素上的 `rdf:ID=\"{value}\"`（具体化简写）不在本实现的子集内"
                    ));
                    return None;
                }
                _ => property_attributes.push((expanded, value.clone())),
            }
        }

        if let Some(kind) = parse_type {
            match kind.as_str() {
                "Resource" => {
                    let object = self.fresh_bnode();
                    self.triple(subject.clone(), &predicate, object.clone());
                    for (attribute, value) in property_attributes {
                        let lang = self.lang.clone();
                        self.triple(
                            object.clone(),
                            &attribute,
                            Term::Literal(match lang {
                                Some(tag) => Literal::lang(value, tag),
                                None => Literal::plain(value),
                            }),
                        );
                    }
                    if empty {
                        self.pop_scope();
                        self.lang = saved_lang;
                        self.base = saved_base;
                        return Some(());
                    }
                    loop {
                        match self.next() {
                            None => {
                                self.error("rdf:parseType=\"Resource\" 未闭合");
                                return None;
                            }
                            Some(XmlEvent::Text(text)) => {
                                if !text.trim().is_empty() {
                                    self.error("rdf:parseType=\"Resource\" 里只允许属性元素");
                                    return None;
                                }
                            }
                            Some(XmlEvent::End { .. }) => break,
                            Some(XmlEvent::Start {
                                name,
                                attrs,
                                empty,
                            }) => {
                                self.property_element(&object, &name, &attrs, empty)?;
                            }
                        }
                    }
                    self.lang = saved_lang;
                    self.base = saved_base;
                    return Some(());
                }
                other => {
                    self.unsupported(format!(
                        "`rdf:parseType=\"{other}\"` 不在本实现的子集内（只支持 Resource）"
                    ));
                    return None;
                }
            }
        }

        if let Some(object) = resource.or(node_id) {
            self.triple(subject.clone(), &predicate, object);
            if !empty {
                // 有 rdf:resource/nodeID 又有内容 ⇒ 不合法（RDF/XML §7.2.5 的 propertyElt 生产式）
                self.error(format!(
                    "属性元素 `{name}` 同时给了 rdf:resource/rdf:nodeID 与非空内容"
                ));
                return None;
            }
            self.pop_scope();
            self.lang = saved_lang;
            self.base = saved_base;
            return Some(());
        }

        if !property_attributes.is_empty() {
            // `<p onto:key="v"/>`：宾语是一个只带这些属性的空白节点（§7.2.5 的 propertyAttr）
            let object = self.fresh_bnode();
            self.triple(subject.clone(), &predicate, object.clone());
            let lang = self.lang.clone();
            for (attribute, value) in property_attributes {
                self.triple(
                    object.clone(),
                    &attribute,
                    Term::Literal(match &lang {
                        Some(tag) => Literal::lang(value.clone(), tag.clone()),
                        None => Literal::plain(value.clone()),
                    }),
                );
            }
            if !empty {
                loop {
                    match self.next() {
                        None => {
                            self.error(format!("属性元素 `{name}` 未闭合"));
                            return None;
                        }
                        Some(XmlEvent::Text(text)) => {
                            if !text.trim().is_empty() {
                                self.error("带属性写法的属性元素里不允许文本");
                                return None;
                            }
                        }
                        Some(XmlEvent::End { .. }) => break,
                        Some(XmlEvent::Start { .. }) => {
                            self.unsupported(
                                "带属性写法的属性元素里出现子元素（不在本实现的子集内）",
                            );
                            return None;
                        }
                    }
                }
            }
            if empty {
                self.pop_scope();
            }
            self.lang = saved_lang;
            self.base = saved_base;
            return Some(());
        }

        if let Some(datatype) = datatype {
            if self.lang.is_some() {
                // datatype 与 language 互斥（02 §19.2）：同时给出是输入不合法
                self.unsupported(
                    "属性元素同时给了 rdf:datatype 与 xml:lang（字面量不允许两者并存）",
                );
                return None;
            }
            let text = if empty {
                self.pop_scope();
                String::new()
            } else {
                self.read_text_content(name)?
            };
            self.triple(
                subject.clone(),
                &predicate,
                Term::Literal(Literal::typed(text, datatype)),
            );
            self.lang = saved_lang;
            self.base = saved_base;
            return Some(());
        }

        if empty {
            self.pop_scope();
            let literal = match &self.lang {
                Some(tag) => Literal::lang(String::new(), tag.clone()),
                None => Literal::plain(String::new()),
            };
            self.triple(subject.clone(), &predicate, Term::Literal(literal));
            self.lang = saved_lang;
            self.base = saved_base;
            return Some(());
        }

        // 非空内容：要么是嵌套节点元素（宾语是空白节点/IRI），要么是文本（字面量）。
        // 缩进产生的空白文本要跨过 —— 写出侧就会在 `<p>` 与嵌套节点元素之间换行缩进。
        let mut text = String::new();
        let mut nested: Option<(String, Vec<(String, String)>, bool)> = None;
        loop {
            match self.next() {
                None => {
                    self.error(format!("属性元素 `{name}` 未闭合"));
                    return None;
                }
                Some(XmlEvent::Text(more)) => text.push_str(&more),
                Some(XmlEvent::Start {
                    name: child,
                    attrs,
                    empty,
                }) => {
                    nested = Some((child, attrs, empty));
                    break;
                }
                Some(XmlEvent::End { .. }) => break,
            }
        }

        if let Some((child, attrs, child_empty)) = nested {
            if !text.trim().is_empty() {
                self.error(format!(
                    "属性元素 `{name}` 里既有文本又有子元素（RDF/XML 不允许）"
                ));
                return None;
            }
            let object = self.node_element(&child, &attrs, child_empty)?;
            self.triple(subject.clone(), &predicate, object);
            // 属性元素自己的结束标签（中间只允许空白文本）
            loop {
                match self.next() {
                    Some(XmlEvent::Text(more)) if more.trim().is_empty() => continue,
                    Some(XmlEvent::End { .. }) => break,
                    Some(XmlEvent::Text(_)) => {
                        self.error("嵌套节点元素之后不允许文本");
                        return None;
                    }
                    _ => {
                        self.error(format!("属性元素 `{name}` 未闭合"));
                        return None;
                    }
                }
            }
            self.lang = saved_lang;
            self.base = saved_base;
            return Some(());
        }

        let literal = match &self.lang {
            Some(tag) => Literal::lang(text, tag.clone()),
            None => Literal::plain(text),
        };
        self.triple(subject.clone(), &predicate, Term::Literal(literal));
        self.lang = saved_lang;
        self.base = saved_base;
        Some(())
    }

    /// 读属性元素里的纯文本内容直到它的结束标签（`rdf:datatype` 写法用）。
    fn read_text_content(&mut self, name: &str) -> Option<String> {
        let mut text = String::new();
        loop {
            match self.next() {
                None => {
                    self.error(format!("属性元素 `{name}` 未闭合"));
                    return None;
                }
                Some(XmlEvent::Text(more)) => text.push_str(&more),
                Some(XmlEvent::End { .. }) => break,
                Some(XmlEvent::Start { name, .. }) => {
                    self.unsupported(format!(
                        "`rdf:datatype` 写法的属性元素里出现子元素 `{name}`（只支持纯文本）"
                    ));
                    return None;
                }
            }
        }
        Some(text)
    }
}

/// 读 RDF/XML 文档，转成 OWL 2 结构模型（读出即规范化）。
///
/// 失败时返回**非空**诊断（XML/RDF 语法错 `ONTO-PARSE-001`、模型外内容 `ONTO-REF-001`）。
pub fn read_rdfxml(src: &str, file: &str) -> Result<Ontology, Vec<Diagnostic>> {
    let mut reader = Reader::new(src, file);
    let parsed = reader.read_document();
    if !reader.diags.is_empty() || parsed.is_none() {
        if reader.diags.is_empty() {
            reader.diags.push(
                diag(codes::PARSE_001, "RDF/XML 读入失败")
                    .with_span(SourceSpan::new(file, reader.parser.line, reader.parser.col)),
            );
        }
        dedup_diags(&mut reader.diags);
        return Err(reader.diags);
    }
    let mut graph = reader.graph;
    graph.normalize();
    // 图里出现了本模块写不出的 RDF 结构（比如未被属性元素消费的三元组）时，`from_graph` 会报出来。
    let mut ontology = from_graph(&graph, file)?;
    ontology.canonicalize();
    // 写出侧的可写性检查在 `to_graph` 里；读入侧只需要保证 IRI 是绝对的（见 turtle.rs 的检查）。
    let mut diags: Vec<Diagnostic> = Vec::new();
    for iri in ontology_iris(&ontology) {
        if !is_writable_iri(&iri) {
            diags.push(
                diag(
                    codes::PARSE_001,
                    format!("读到的 IRI <{iri}> 不是绝对 IRI（RDF 要求绝对 IRI）"),
                )
                .with_subject(iri),
            );
        }
    }
    if !diags.is_empty() {
        dedup_diags(&mut diags);
        return Err(diags);
    }
    Ok(ontology)
}

/// 本体里出现的全部 IRI（含公理、注解、字面量数据类型）。
fn ontology_iris(onto: &Ontology) -> BTreeSet<String> {
    let mut iris: BTreeSet<String> = BTreeSet::new();
    iris.insert(onto.iri.clone());
    if let Some(version) = &onto.version_iri {
        iris.insert(version.clone());
    }
    for import in &onto.imports {
        iris.insert(import.clone());
    }
    for value in &onto.annotations {
        collect_annotation_iris(value, &mut iris);
    }
    for axiom in &onto.axioms {
        for value in &axiom.annotations {
            collect_annotation_iris(value, &mut iris);
        }
        let mut push = |iri: &str, _what: &str| {
            iris.insert(iri.to_string());
        };
        crate::turtle::walk_kind_iris(&axiom.kind, &mut push);
    }
    iris
}

fn collect_annotation_iris(
    annotation: &crate::model::Annotation,
    iris: &mut BTreeSet<String>,
) {
    iris.insert(annotation.property.clone());
    match &annotation.value {
        AnnotationValue::Iri(iri) => {
            iris.insert(iri.clone());
        }
        AnnotationValue::Literal(literal) => {
            if let Some(datatype) = &literal.datatype {
                iris.insert(datatype.clone());
            }
        }
        AnnotationValue::AnonymousIndividual(_) => {}
    }
    for nested in &annotation.annotations {
        collect_annotation_iris(nested, iris);
    }
}

/// 读入失败时的主诊断（与 `syntax::primary_error` 同口径）。
pub fn primary_error(diags: &[Diagnostic]) -> OntoError {
    crate::syntax::primary_error(diags)
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Axiom, AxiomKind, ClassExpression, Entity, Iri, PropertyExpression};
    use crate::syntax;
    use crate::turtle::{
        axiom_set_key, read_turtle, write_turtle_string, NS_OWL, NS_RDFS, NS_XSD,
    };
    use std::process::Command;

    fn iri(text: &str) -> Iri {
        format!("urn:test:{text}")
    }

    fn ce(text: &str) -> ClassExpression {
        ClassExpression::Atomic(iri(text))
    }

    fn pe(text: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri(text))
    }

    /// AC-25 的样本本体（与验收样本 `tools/acceptance/samples/owl/ac25-roundtrip.ofn` 同内容）。
    ///
    /// 其中 `SubClassOf(:Sensor ObjectSomeValuesFrom(:attachedTo :Gateway))` 是
    /// **`owl:Restriction` 结构**，AC-25/AC-29 都要求它落成 `owl:onProperty` + `owl:someValuesFrom`。
    fn ac25_sample() -> Ontology {
        let ofn = r#"
Prefix(:=<urn:onto:ac25#>)
Ontology(<urn:onto:ac25/ontology>
  Declaration(Class(:Device))
  Declaration(Class(:Sensor))
  Declaration(Class(:Gateway))
  Declaration(ObjectProperty(:attachedTo))
  Declaration(DataProperty(:serial))
  Declaration(NamedIndividual(:d1))
  Declaration(NamedIndividual(:g1))
  SubClassOf(:Sensor :Device)
  SubClassOf(:Sensor ObjectSomeValuesFrom(:attachedTo :Gateway))
  DisjointClasses(:Device :Gateway)
  ObjectPropertyDomain(:attachedTo :Device)
  ObjectPropertyRange(:attachedTo :Gateway)
  ClassAssertion(:Device :d1)
  ObjectPropertyAssertion(:attachedTo :d1 :g1)
  DataPropertyAssertion(:serial :d1 "SN-0001")
)
"#;
        let mut onto = syntax::read_functional(ofn, "ac25-roundtrip.ofn").expect("AC-25 样本必须可读");
        onto.canonicalize();
        onto
    }

    /// 更宽的样本：逆属性、公理级注解、字面量语言/类型、匿名类表达式。
    fn wider_sample() -> Ontology {
        let mut onto = Ontology::new(iri("ontology"));
        onto.version_iri = Some(iri("ontology/1.0"));
        onto.imports = vec![iri("imported")];
        onto.axioms
            .push(Axiom::new(AxiomKind::Declaration(Entity::Class(iri("A")))));
        onto.axioms
            .push(Axiom::new(AxiomKind::Declaration(Entity::Class(iri("B")))));
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::ObjectProperty(iri("p")),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::DataProperty(iri("dp")),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::NamedIndividual(iri("i")),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::AnnotationProperty(iri("note")),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ce("A"),
            ClassExpression::ObjectIntersectionOf(vec![
                ce("B"),
                ClassExpression::ObjectSomeValuesFrom(
                    PropertyExpression::ObjectInverseOf(iri("p")),
                    Box::new(ClassExpression::ObjectHasValue(pe("p"), iri("i"))),
                ),
            ]),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::ObjectPropertyDomain(
            PropertyExpression::ObjectInverseOf(iri("p")),
            ce("A"),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::DataPropertyRange(
            iri("dp"),
            crate::model::DataRange::DatatypeRestriction {
                datatype: format!("{NS_XSD_LITERAL}"),
                restrictions: vec![crate::model::FacetRestriction {
                    facet: format!("{NS_XSD}minInclusive"),
                    value: Literal::typed("0", format!("{NS_XSD}integer")),
                }],
            },
        )));
        let mut nested = crate::model::Annotation::new(
            format!("{NS_RDFS}seeAlso"),
            crate::model::AnnotationValue::Literal(Literal::plain("嵌套")),
        );
        nested.annotations.push(crate::model::Annotation::new(
            iri("note"),
            crate::model::AnnotationValue::Literal(Literal::plain("第二层")),
        ));
        onto.axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(ce("B"), ce("A")),
            vec![
                crate::model::Annotation::new(
                    format!("{NS_RDFS}comment"),
                    crate::model::AnnotationValue::Literal(Literal::lang("为什 么 & <这样>", "zh")),
                ),
                nested,
            ],
        ));
        onto.annotations.push(crate::model::Annotation::new(
            iri("note"),
            crate::model::AnnotationValue::Literal(Literal::plain("本体级注解")),
        ));
        onto.canonicalize();
        onto
    }

    const NS_XSD_LITERAL: &str = "http://www.w3.org/2001/XMLSchema#integer";

    // ── 基础 ────────────────────────────────────────────────────────────

    #[test]
    fn rdfxml_write_is_byte_identical_across_runs() {
        let onto = wider_sample();
        let first = write_rdfxml_string(&onto).expect("可写出");
        let second = write_rdfxml_string(&onto).expect("可写出");
        assert_eq!(first, second, "R4：两次序列化必须逐字节相同");
        let mut reversed = onto.clone();
        reversed.axioms.reverse();
        assert_eq!(
            write_rdfxml_string(&reversed).expect("可写出"),
            first,
            "R4：写出与输入顺序无关"
        );
    }

    #[test]
    fn restriction_is_written_as_owl_restriction_structure() {
        // 02 §19.3.1 第 5 条：约束必须落成 owl:Restriction（onProperty + someValuesFrom），
        // 不是把谓词压平成字符串属性。用**图**判（不看文本的正则）。
        let graph = to_graph(&ac25_sample()).expect("可建图");
        let types: Vec<&str> = graph
            .triples()
            .iter()
            .filter(|t| t.predicate == RDF_TYPE)
            .filter_map(|t| t.object.as_iri())
            .collect();
        assert!(
            types.contains(&"http://www.w3.org/2002/07/owl#Restriction"),
            "必须有 owl:Restriction 节点：{types:?}"
        );
        for predicate in [
            "http://www.w3.org/2002/07/owl#onProperty",
            "http://www.w3.org/2002/07/owl#someValuesFrom",
        ] {
            assert!(
                graph.triples().iter().any(|t| t.predicate == predicate),
                "restriction 必须有 {predicate}"
            );
        }
        // 关系断言必须是单条三元组（§19.3.1 第 1 条：禁止具体化节点与 from/to）
        let assertions: Vec<&Triple> = graph
            .triples()
            .iter()
            .filter(|t| t.predicate == "urn:onto:ac25#attachedTo")
            .filter(|t| t.subject.as_iri() == Some("urn:onto:ac25#d1"))
            .collect();
        assert_eq!(assertions.len(), 1, "ObjectPropertyAssertion 是一条三元组");
    }

    // ── 往返 ────────────────────────────────────────────────────────────

    #[test]
    fn ac25_sample_roundtrips_through_rdfxml_and_matches_turtle() {
        let onto = ac25_sample();
        let xml = write_rdfxml_string(&onto).expect("可写出");
        let from_xml = read_rdfxml(&xml, "m.owl").expect("可读回");
        assert_eq!(from_xml, onto, "AC-25 样本 RDF/XML 往返必须逐字段相等");

        let turtle = write_turtle_string(&onto).expect("可写出");
        let from_turtle = read_turtle(&turtle, "m.ttl").expect("可读回");
        assert_eq!(
            axiom_set_key(&from_xml),
            axiom_set_key(&from_turtle),
            "rdfxml 与 turtle 的公理集合必须一致"
        );
        assert_eq!(from_xml, from_turtle, "两种序列化读回来必须是同一个模型");
    }

    #[test]
    fn wider_sample_roundtrips_through_rdfxml() {
        let onto = wider_sample();
        let xml = write_rdfxml_string(&onto).expect("可写出");
        let back = read_rdfxml(&xml, "wider.owl").expect("可读回");
        assert_eq!(back, onto, "宽样本 RDF/XML 往返必须逐字段相等");
        // 同一模型走 Turtle 也必须得到同一份模型（语义等价，不是"各自能读"）
        let turtle = write_turtle_string(&onto).expect("可写出");
        let from_turtle = read_turtle(&turtle, "wider.ttl").expect("可读回");
        assert_eq!(from_turtle, back, "rdfxml 与 turtle 必须读回同一个模型");
    }

    // ── 能红的用例 ①：改坏 restriction（XML 层）─────────────────────────

    #[test]
    fn broken_restriction_in_xml_is_detected() {
        let onto = ac25_sample();
        let xml = write_rdfxml_string(&onto).expect("可写出");
        let some = "owl:someValuesFrom";
        let all = "owl:allValuesFrom";
        assert!(xml.contains(some), "AC-25 样本必须写出 owl:someValuesFrom：\n{xml}");

        // (a) someValuesFrom → allValuesFrom：读回必须是 ObjectAllValuesFrom
        let mutated = xml.replace(some, all);
        let back = read_rdfxml(&mutated, "mutated.owl").expect("改坏后仍可解析");
        let keys = axiom_set_key(&back);
        assert!(
            keys.iter().any(|key| key.contains("ObjectAllValuesFrom")),
            "改 someValuesFrom 为 allValuesFrom 后必须读成 ObjectAllValuesFrom：{keys:?}"
        );
        assert!(
            !keys.iter().any(|key| key.contains("ObjectSomeValuesFrom")),
            "不许还读成 ObjectSomeValuesFrom：{keys:?}"
        );

        // (b) 删掉 owl:onProperty 元素：必须报 REF-001（不许静默退化）
        let without_on_property: String = xml
            .lines()
            .filter(|line| !line.contains("owl:onProperty"))
            .collect::<Vec<_>>()
            .join("\n");
        let error = read_rdfxml(&without_on_property, "broken.owl")
            .expect_err("缺 owl:onProperty 的 owl:Restriction 必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);

        // (c) 把 owl:someValuesFrom 换成未识别的谓词：必须报错，不许把约束静默丢成"空 restriction"
        let broken = xml.replace(some, "owl:bogusValuesFrom");
        assert_ne!(broken, xml, "改写必须真的发生了");
        let error = read_rdfxml(&broken, "broken2.owl")
            .expect_err("未识别的 restriction 谓词必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
    }

    // ── 能红的用例 ②：改坏前缀/名字空间绑定（XML 层）───────────────────

    #[test]
    fn broken_namespace_binding_is_detected() {
        let onto = ac25_sample();
        let xml = write_rdfxml_string(&onto).expect("可写出");

        // (a) 把 owl 前缀改绑到别的名字空间：必须报错（读侧不得无视绑定）
        let rebased = xml.replace(
            &format!("xmlns:owl=\"{NS_OWL}\""),
            "xmlns:owl=\"urn:bogus:owl#\"",
        );
        assert_ne!(rebased, xml, "改写必须真的发生了");
        let error = read_rdfxml(&rebased, "rebased.owl").expect_err("改绑后不再是 OWL 文档");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);

        // (b) 删掉 xmlns:owl 声明：必须报 PARSE-001「前缀未声明」
        let without_declaration = xml.replace(&format!("xmlns:owl=\"{NS_OWL}\""), "");
        assert_ne!(without_declaration, xml);
        let error = read_rdfxml(&without_declaration, "nons.owl")
            .expect_err("前缀未声明必须报错");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);
        assert!(
            error[0].message.contains("未声明"),
            "诊断必须说清名字空间未声明：{}",
            error[0].message
        );

        // (c) 前缀名改掉但绑定不变：模型必须完全不变（前缀名不携带语义）
        let renamed = xml.replace("xmlns:owl=", "xmlns:w=").replace("owl:", "w:");
        let back = read_rdfxml(&renamed, "renamed.owl").expect("改名后仍可解析");
        assert_eq!(back, onto, "前缀名改名后模型必须完全不变");
    }

    // ── 能红的用例 ③：改坏往返（丢一条三元组）───────────────────────────

    #[test]
    fn broken_roundtrip_is_detected() {
        let onto = ac25_sample();
        let xml = write_rdfxml_string(&onto).expect("可写出");
        let without_subclass: String = xml
            .lines()
            .filter(|line| !line.contains("rdfs:subClassOf rdf:resource"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_ne!(without_subclass, xml, "改写必须真的发生了");
        let back = read_rdfxml(&without_subclass, "no-subclass.owl").expect("删掉后仍可解析");
        let before = axiom_set_key(&onto)
            .into_iter()
            .filter(|key| key.starts_with("SubClassOf"))
            .count();
        let after = axiom_set_key(&back)
            .into_iter()
            .filter(|key| key.starts_with("SubClassOf"))
            .count();
        assert_eq!(before, 2, "AC-25 样本恰好 2 条 SubClassOf");
        assert_eq!(
            after,
            before - 1,
            "删掉一条 rdfs:subClassOf 后必须恰好少一条（少/多都说明往返不可判）"
        );
    }

    // ── 丢弃必报 ───────────────────────────────────────────────────────

    #[test]
    fn xml_illegal_characters_are_rejected_not_replaced() {
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms.push(Axiom::new(AxiomKind::DataPropertyAssertion(
            iri("dp"),
            iri("i"),
            Literal::plain("控制字符 \u{1}"),
        )));
        let error = write_rdfxml_string(&onto).expect_err("XML 1.0 不允许的字符必须报错");
        assert_eq!(error[0].code, codes::EXPORT_001);
        // 同一个模型走 Turtle 是可以的（Turtle 允许 \u0001 转义）—— 两条格式的能力差别要写清楚
        assert!(
            crate::turtle::write_turtle_string(&onto).is_ok(),
            "Turtle 侧应能写出（用 \\u0001 转义）"
        );
    }

    #[test]
    fn xml_literal_and_iri_escaping_survives() {
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms.push(Axiom::new(AxiomKind::DataPropertyAssertion(
            iri("dp"),
            iri("i"),
            Literal::plain("尖括号 < > 与 & 与 \" 引号"),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::DataPropertyAssertion(
            iri("dp2"),
            iri("i"),
            Literal::lang("换行\n与制表\t", "zh"),
        )));
        onto.canonicalize();
        let xml = write_rdfxml_string(&onto).expect("可写出");
        assert!(xml.contains("&lt;"), "文本里的 `<` 必须转义：\n{xml}");
        let back = read_rdfxml(&xml, "escape.owl").expect("可读回");
        assert_eq!(back, onto, "XML 转义必须无损");
    }

    #[test]
    fn rdfxml_requires_an_ontology_header() {
        // 02 §19.3.1 第 3 条：必须有本体头。没有 `rdf:type owl:Ontology` 就不是本体文档。
        let xml = r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Class rdf:about="urn:test:A"/>
</rdf:RDF>
"#;
        let error = read_rdfxml(xml, "noheader.owl").expect_err("缺本体头必须报错");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);
        assert!(error[0].message.contains("owl:Ontology"), "诊断必须点名本体头");
    }

    #[test]
    fn unsupported_parse_type_is_reported_not_guessed() {
        let xml = r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <rdf:Description rdf:about="urn:test:A">
    <rdf:value rdf:parseType="Collection"><rdf:Description rdf:about="urn:test:B"/></rdf:value>
  </rdf:Description>
</rdf:RDF>
"#;
        let error = read_rdfxml(xml, "collection.owl").expect_err("parseType=Collection 必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
    }

    // ── 第三方判定：rdflib 零警告 + 图同构（04 AC-25 / AC-29 的判据面）──────

    /// 用第三方 `rdflib` 当裁判：两种产物都能解析、**零警告**、且图**同构**。
    ///
    /// 这是 AC-25/AC-29 的判据面（RDF 用 RDF 处理器判，不用正则读产物）。
    /// `rdflib` 不在本机时测试**明确失败**（缺裁判 ≠ 通过，见 04 §一 第 6 条）。
    #[test]
    fn rdflib_parses_rdfxml_and_turtle_as_the_same_graph() {
        let onto = ac25_sample();
        let xml = write_rdfxml_string(&onto).expect("可写出");
        let turtle = write_turtle_string(&onto).expect("可写出");

        let dir = std::env::temp_dir().join(format!("onto-rdflib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let xml_path = dir.join("m.owl");
        let turtle_path = dir.join("m.ttl");
        std::fs::write(&xml_path, &xml).expect("写 XML");
        std::fs::write(&turtle_path, &turtle).expect("写 Turtle");

        let script = r#"
import io, contextlib, sys
from rdflib import Graph
from rdflib.compare import isomorphic

paths = [(sys.argv[1], "xml"), (sys.argv[2], "turtle")]
graphs = []
warnings = 0
for path, fmt in paths:
    graph = Graph()
    buffer = io.StringIO()
    with contextlib.redirect_stdout(buffer), contextlib.redirect_stderr(buffer):
        graph.parse(path, format=fmt)
    notes = buffer.getvalue().strip()
    if notes:
        warnings += len(notes.splitlines())
    graphs.append(graph)

iris = set()
for graph in graphs:
    for triple in graph:
        for term in triple:
            if hasattr(term, "toPython") or term.__class__.__name__ == "URIRef":
                iris.add(str(term))
bad = [i for i in sorted(iris) if " " in i or "<" in i or ">" in i]
print("OK", len(graphs[0]), len(graphs[1]), warnings, len(iris), len(bad),
      "iso" if isomorphic(graphs[0], graphs[1]) else "notiso")
"#;
        let output = Command::new("python3")
            .arg("-c")
            .arg(script)
            .arg(&xml_path)
            .arg(&turtle_path)
            .output()
            .expect("需要 python3 才能跑第三方 RDF 判定（rdflib）");
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        assert!(
            stdout.starts_with("OK"),
            "rdflib 判定失败（需要 python3 + rdflib 7.x）：stdout={stdout} stderr={stderr}"
        );
        let fields: Vec<&str> = stdout.split_whitespace().collect();
        assert_eq!(fields.len(), 7, "判定输出字段数不对：{stdout}");
        let xml_triples: usize = fields[1].parse().expect("三元组数");
        let turtle_triples: usize = fields[2].parse().expect("三元组数");
        assert_eq!(fields[3], "0", "rdflib 必须零警告（无无效 IRI）：{stdout}");
        assert!(xml_triples > 0 && turtle_triples > 0, "两图都不能为空：{stdout}");
        assert_eq!(fields[5], "0", "IRI 必须全部合法：{stdout}");
        assert_eq!(fields[6], "iso", "rdfxml 与 turtle 必须图同构：{stdout}");
        assert_eq!(
            xml_triples, turtle_triples,
            "两种序列化的三元组数必须相同：{stdout}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
