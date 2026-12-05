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
//! 嵌套节点元素、`rdf:parseType="Resource"`、**`rdf:parseType="Collection"`**、
//! **`xml:base`（根元素与任意元素，含相对基址）**、名字空间作用域与实体引用。
//!
//! `rdf:parseType="Collection"` 落成 `rdf:first` / `rdf:rest` / `rdf:nil` 链 —— 与 Turtle 的
//! `( … )` 是**同一份**三元组。这是 Protégé 写 `owl:intersectionOf` / `owl:unionOf` / `owl:oneOf`
//! 的唯一写法；`owl:intersectionOf` / `owl:unionOf` / 数据侧的 `owl:oneOf` 因此都能读
//! （类位置的 `owl:oneOf` 即 `ObjectOneOf` 已在结构模型与 Functional Syntax 中支持——18 个类
//! 表达式变体之一——其 RDF 映射见 [`crate::turtle::from_graph`] 的 `owl:oneOf` 分支）。
//!
//! **不支持**（报确定码并在 message 里点名缺的结构）：
//! `rdf:parseType="Literal"`、`rdf:li` 容器简写、属性元素上的 `rdf:ID` 具体化简写、
//! `rdf:parseType="Collection"` 与属性写法并存、`rdf:parseType` 与 `rdf:resource`/`rdf:nodeID`/`rdf:datatype`
//! 并存（后者是文档非法，不是"后者覆盖前者"）。
//!
//! 写出侧把 RDF 集合写成**嵌套节点元素**（`rdf:first`/`rdf:rest` 的普通三元组），不写
//! `rdf:parseType="Collection"`：两种写法是同一张图（L1 判据是图同构，不是字节相同），
//! 而写全三元组对"任何 RDF 处理器都能读"更稳。
//!
//! 隐式 IRI 的 `Declaration` 由 [`crate::turtle::from_graph`] 统一补（本模块与 Turtle 共用同一张图，
//! 不各写一套）。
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
// RDF 集合的三件套（`rdf:parseType="Collection"` 落成的就是这份三元组形状）。
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";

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
pub(crate) fn escape_text(text: &str) -> String {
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
pub(crate) fn escape_attr(text: &str) -> String {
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
pub(crate) enum XmlEvent {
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

pub(crate) struct XmlParser<'a> {
    src: &'a str,
    pos: usize,
    line: u32,
    col: u32,
    file: &'a str,
}

impl<'a> XmlParser<'a> {
    pub(crate) fn new(src: &'a str, file: &'a str) -> Self {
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

    pub(crate) fn next_event(&mut self, diags: &mut Vec<Diagnostic>) -> Option<XmlEvent> {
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

    /// 简化基址解析（与 Turtle 侧同口径；不做 RFC 3986 的完整相对引用解析，
    /// 只做 RDF/XML 实际会遇到的两类：**片段引用**与**路径引用**）。
    ///
    /// 片段引用（`#Pump`）必须**替换**基址的片段而不是拼在后面：
    /// `xml:base="http://e.org/p#"` + `rdf:about="#Pump"` 的正确答案是
    /// `http://e.org/p#Pump`，不是 `http://e.org/p##Pump`。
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
        if iri.is_empty() {
            return Some(base);
        }
        if let Some(fragment) = iri.strip_prefix('#') {
            let cut = base.find('#').unwrap_or(base.len());
            return Some(format!("{}#{fragment}", &base[..cut]));
        }
        if base.ends_with('#') || base.ends_with('/') {
            return Some(format!("{base}{iri}"));
        }
        match base.rfind('/') {
            Some(index) => Some(format!("{}{iri}", &base[..=index])),
            None => {
                self.error(format!("基址 `{base}` 无法解析相对 IRI `{iri}`"));
                None
            }
        }
    }

    fn triple(&mut self, subject: Term, predicate: &str, object: Term) {
        self.graph.push(Triple {
            subject,
            predicate: predicate.to_string(),
            object,
        });
    }

    /// 第一遍：先把 `xml:base` / `xml:lang` 落到当前作用域上。
    ///
    /// 必须**先扫完再解释 RDF 属性**：`<C rdf:about="#A" xml:base="…">` 与
    /// `<C xml:base="…" rdf:about="#A">` 是同一个元素、同一份文档，属性书写顺序
    /// 不得改变语义（R4）——否则基址生效与否取决于作者把 `xml:base` 写在前面还是后面。
    fn apply_xml_attrs(&mut self, attrs: &[(String, String)]) -> Option<()> {
        for (key, value) in attrs {
            match key.as_str() {
                "xml:lang" => self.lang = Some(value.clone()),
                "xml:base" => self.set_base(value)?,
                _ => {}
            }
        }
        Some(())
    }

    /// `xml:base` 可以是相对引用（相对**当前**基址解析，XML Base §4）；
    /// `xml:base=""` 表示"就用当前基址"（XML Base §3.1）。
    fn set_base(&mut self, value: &str) -> Option<()> {
        if value.is_empty() {
            return Some(());
        }
        let resolved = self.resolve_iri(value)?;
        self.base = Some(resolved);
        Some(())
    }

    /// 把一个节点元素列表落成 RDF 集合（`rdf:first` / `rdf:rest` 链，空集合是 `rdf:nil`）。
    ///
    /// 这是 `rdf:parseType="Collection"` 的产物形状（RDF/XML §7.2.5
    /// `parseTypeCollectionPropertyElt`）；与 Turtle 的 `( … )`、以及 [`crate::turtle`]
    /// 的 `Emit::list` 是**同一份**三元组，不是第二套映射。
    fn build_list(&mut self, items: Vec<Term>) -> Term {
        if items.is_empty() {
            return Term::Iri(RDF_NIL.to_string());
        }
        let total = items.len();
        let head = self.fresh_bnode();
        let mut cursor = head.clone();
        for (index, item) in items.into_iter().enumerate() {
            self.triple(cursor.clone(), RDF_FIRST, item);
            if index + 1 == total {
                self.triple(cursor.clone(), RDF_REST, Term::Iri(RDF_NIL.to_string()));
            } else {
                let next = self.fresh_bnode();
                self.triple(cursor, RDF_REST, next.clone());
                cursor = next;
            }
        }
        head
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
                Some(XmlEvent::Start { name, attrs, empty }) => {
                    let iri = self.expand(&name)?;
                    if iri != RDF_RDF {
                        self.error(format!("根元素必须是 `rdf:RDF`，读到 `{name}`"));
                        return None;
                    }
                    // 根元素上的 `xml:base` / `xml:lang` 是文档级默认值（RDF/XML §7.2.8 + XML Base）。
                    // 不读它，`rdf:about="#Pump"` 这类相对引用就全部落不了地 ——
                    // 而 Protégé 的 RDF/XML 几乎总是把 `xml:base` 写在根元素上。
                    self.apply_xml_attrs(&attrs)?;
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

        self.apply_xml_attrs(attrs)?;
        for (key, value) in attrs {
            if key == "xml:lang" || key == "xml:base" {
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
                    // RDF/XML 只在**属性元素**上定义 `rdf:parseType`，节点元素上没有这条生产式。
                    self.unsupported(format!(
                        "节点元素 `{name}` 上的 `rdf:parseType=\"{value}\"` 不是合法的 RDF/XML（`rdf:parseType` 只能写在属性元素上）"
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

        self.apply_xml_attrs(attrs)?;
        for (key, value) in attrs {
            if key == "xml:lang" || key == "xml:base" {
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
            // RDF/XML 的生产式里 `rdf:parseType` 与 `rdf:resource` / `rdf:nodeID` /
            // `rdf:datatype` 是**互斥**的（§7.2.5 的 propertyElt 各分支）。同时出现不是
            // "后者覆盖前者"，而是文档非法 —— 报码，不静默丢掉其中一个（R3）。
            if resource.is_some() || node_id.is_some() || datatype.is_some() {
                self.error(format!(
                    "属性元素 `{name}` 同时给了 `rdf:parseType=\"{kind}\"` 与 rdf:resource/rdf:nodeID/rdf:datatype —— RDF/XML 里这三者互斥"
                ));
                return None;
            }
            match kind.as_str() {
                "Resource" => {                    let object = self.fresh_bnode();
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
                "Collection" => {
                    // RDF/XML §7.2.5 `parseTypeCollectionPropertyElt`：内容是**节点元素列表**，
                    // 落成 RDF 集合（`rdf:first` / `rdf:rest` / `rdf:nil`）。
                    // 这是 Protégé 写 `owl:intersectionOf` / `owl:unionOf` / `owl:oneOf` 的唯一写法。
                    if !property_attributes.is_empty() {
                        // `parseType="Collection"` 同时带属性写法：这条生产式里属性写法的归属
                        // 有争议（列表头 vs 列表项），宁可不猜，报码并点名缺哪种结构（R3）。
                        self.unsupported(format!(
                            "属性元素 `{name}` 同时带了 `rdf:parseType=\"Collection\"` 与属性写法（propertyAttr）—— 本实现不支持这条组合，缺的是「属性写法归属于哪个节点」的归属规则"
                        ));
                        return None;
                    }
                    let mut items: Vec<Term> = Vec::new();
                    if !empty {
                        loop {
                            match self.next() {
                                None => {
                                    self.error("`rdf:parseType=\"Collection\"` 未闭合");
                                    return None;
                                }
                                Some(XmlEvent::Text(text)) => {
                                    if !text.trim().is_empty() {
                                        self.error(format!(
                                            "`rdf:parseType=\"Collection\"` 里只允许节点元素（非空白文本 `{}` 不合法）",
                                            text.trim()
                                        ));
                                        return None;
                                    }
                                }
                                Some(XmlEvent::End { .. }) => break,
                                Some(XmlEvent::Start {
                                    name: child,
                                    attrs: child_attrs,
                                    empty: child_empty,
                                }) => {
                                    items.push(self.node_element(&child, &child_attrs, child_empty)?);
                                }
                            }
                        }
                    }
                    let head = self.build_list(items);
                    self.triple(subject.clone(), &predicate, head);
                    self.lang = saved_lang;
                    self.base = saved_base;
                    return Some(());
                }
                other => {
                    self.unsupported(format!(
                        "`rdf:parseType=\"{other}\"` 不在本实现的子集内（本实现只支持 Resource / Collection）"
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
    use crate::model::{
        Axiom, AxiomKind, ClassExpression, DataRange, Entity, Iri, Literal, PropertyExpression,
    };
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
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::NamedIndividual(iri("i")),
        )));
        for name in ["dp", "dp2"] {
            onto.axioms.push(Axiom::new(AxiomKind::Declaration(
                Entity::DataProperty(iri(name)),
            )));
        }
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

    // ── Protégé 兼容（02 §19.3.0 的 L0/L1/L2；brief #383）──────────────
    //
    // 判据纪律：**样本按 Protégé 的输出格式手写**，不用 `write_rdfxml_string` 生成 ——
    // 自己导出的文件只能证明"自洽"，不能证明"兼容"（04 AC-29b 第 4 条）。

    /// Protégé 写 `owl:intersectionOf` / `owl:unionOf` / `owl:oneOf` 的**唯一**写法是
    /// `rdf:parseType="Collection"`。本用例逐条对上 OWL 2 RDF 映射。
    #[test]
    fn protege_collections_are_read_through_rdf_lists() {
        let xml = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#"
         xmlns:owl="http://www.w3.org/2002/07/owl#"
         xmlns:xsd="http://www.w3.org/2001/XMLSchema#"
         xml:base="urn:proto:prot#">
  <owl:Ontology rdf:about="urn:proto:prot"/>
  <owl:Class rdf:about="#Pump">
    <rdfs:subClassOf>
      <owl:Class>
        <owl:intersectionOf rdf:parseType="Collection">
          <owl:Class rdf:about="#Device"/>
          <owl:Restriction>
            <owl:onProperty rdf:resource="#hasPart"/>
            <owl:someValuesFrom rdf:resource="#Impeller"/>
          </owl:Restriction>
        </owl:intersectionOf>
      </owl:Class>
    </rdfs:subClassOf>
    <rdfs:subClassOf>
      <owl:Class>
        <owl:unionOf rdf:parseType="Collection">
          <owl:Class rdf:about="#Device"/>
          <owl:Class rdf:about="#Consumable"/>
        </owl:unionOf>
      </owl:Class>
    </rdfs:subClassOf>
  </owl:Class>
  <owl:ObjectProperty rdf:about="#hasPart"/>
  <owl:Class rdf:about="#Device"/>
  <owl:Class rdf:about="#Impeller"/>
  <owl:Class rdf:about="#Consumable"/>
</rdf:RDF>
"##;
        let onto = read_rdfxml(xml, "prot.owl").expect("Protégé 的 Collection 写法必须读得动");
        let base = "urn:proto:prot#";
        let mut expected = vec![
            format!("SubClassOf({base}Pump ObjectIntersectionOf({base}Device ObjectSomeValuesFrom({base}hasPart {base}Impeller)))"),
            format!("SubClassOf({base}Pump ObjectUnionOf({base}Device {base}Consumable))"),
            format!("Declaration(Class({base}Consumable))"),
            format!("Declaration(Class({base}Device))"),
            format!("Declaration(Class({base}Impeller))"),
            format!("Declaration(Class({base}Pump))"),
            format!("Declaration(ObjectProperty({base}hasPart))"),
        ];
        expected.sort();
        assert_eq!(
            axiom_set_key(&onto),
            expected,
            "Collection 必须解成 intersectionOf / unionOf 的 n 元公理"
        );

        // 能红 ①：把列表项换一个，公理必须跟着变（谓词/列表不许写死）。
        let mutated = xml.replace("#Consumable", "#Rotor");
        assert_ne!(mutated, xml, "改写必须真的发生了");
        let back = read_rdfxml(&mutated, "mutated.owl").expect("改坏后仍可解析");
        assert!(
            axiom_set_key(&back)
                .iter()
                .any(|key| key.contains(&format!("{base}Rotor"))),
            "列表项换成 #Rotor 后必须出现在 unionOf 里"
        );
        assert!(
            !axiom_set_key(&back)
                .iter()
                .any(|key| key.contains(&format!("{base}Consumable"))),
            "旧列表项必须消失（不许两份都在）"
        );

        // 能红 ②：**空** Collection 是合法 RDF（落成 `rdf:nil`），必须解成空 n 元操作数
        //         而不是崩溃或静默丢。这里只断言"能读"且不炸 —— 空并集在结构上是合法的。
        let empty = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:proto:empty"/>
  <owl:Class rdf:about="urn:proto:empty#A">
    <owl:equivalentClass>
      <owl:Class>
        <owl:unionOf rdf:parseType="Collection"/>
      </owl:Class>
    </owl:equivalentClass>
  </owl:Class>
</rdf:RDF>
"##;
        let empty_onto = read_rdfxml(empty, "empty.owl").expect("空 Collection 是合法 RDF");
        assert!(
            axiom_set_key(&empty_onto)
                .iter()
                .any(|key| key.contains("ObjectUnionOf()")),
            "空 Collection 必须落成空操作数列表：{:?}",
            axiom_set_key(&empty_onto)
        );
    }

    /// Protégé 带填空的基数只写**限定基数**谓词（`owl:minQualifiedCardinality` + `owl:onClass`）。
    /// 这是 OWL 2 RDF 映射表 10 的写法，也是 04 AC-29b 的 L2「restriction 逐条对上」。
    #[test]
    fn qualified_cardinality_written_by_protege_is_read() {
        let xml = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#"
         xmlns:owl="http://www.w3.org/2002/07/owl#"
         xmlns:xsd="http://www.w3.org/2001/XMLSchema#">
  <owl:Ontology rdf:about="urn:proto:card"/>
  <owl:Class rdf:about="urn:proto:card#Device">
    <rdfs:subClassOf>
      <owl:Restriction>
        <owl:onProperty rdf:resource="urn:proto:card#hasPart"/>
        <owl:minQualifiedCardinality rdf:datatype="http://www.w3.org/2001/XMLSchema#nonNegativeInteger">1</owl:minQualifiedCardinality>
        <owl:onClass rdf:resource="urn:proto:card#Impeller"/>
      </owl:Restriction>
    </rdfs:subClassOf>
    <rdfs:subClassOf>
      <owl:Restriction>
        <owl:onProperty rdf:resource="urn:proto:card#hasPart"/>
        <owl:maxQualifiedCardinality rdf:datatype="http://www.w3.org/2001/XMLSchema#nonNegativeInteger">4</owl:maxQualifiedCardinality>
        <owl:onClass rdf:resource="urn:proto:card#Impeller"/>
      </owl:Restriction>
    </rdfs:subClassOf>
    <rdfs:subClassOf>
      <owl:Restriction>
        <owl:onProperty rdf:resource="urn:proto:card#serial"/>
        <owl:qualifiedCardinality rdf:datatype="http://www.w3.org/2001/XMLSchema#nonNegativeInteger">2</owl:qualifiedCardinality>
        <owl:onDataRange rdf:resource="http://www.w3.org/2001/XMLSchema#string"/>
      </owl:Restriction>
    </rdfs:subClassOf>
  </owl:Class>
  <owl:ObjectProperty rdf:about="urn:proto:card#hasPart"/>
  <owl:DatatypeProperty rdf:about="urn:proto:card#serial"/>
  <owl:Class rdf:about="urn:proto:card#Impeller"/>
</rdf:RDF>
"##;
        let onto = read_rdfxml(xml, "card.owl").expect("限定基数必须读得动");
        let keys = axiom_set_key(&onto);
        let base = "urn:proto:card#";
        assert!(
            keys.contains(&format!(
                "SubClassOf({base}Device ObjectMinCardinality(1 {base}hasPart {base}Impeller))"
            )),
            "minQualifiedCardinality + onClass 必须读成带填空的 ObjectMinCardinality：{keys:?}"
        );
        assert!(
            keys.contains(&format!(
                "SubClassOf({base}Device ObjectMaxCardinality(4 {base}hasPart {base}Impeller))"
            )),
            "maxQualifiedCardinality 必须读成 ObjectMaxCardinality：{keys:?}"
        );
        assert!(
            keys.contains(&format!(
                "SubClassOf({base}Device DataExactCardinality(2 {base}serial http://www.w3.org/2001/XMLSchema#string))"
            )),
            "qualifiedCardinality + onDataRange 必须读成 DataExactCardinality：{keys:?}"
        );

        // 能红：把 min 改成 max，读回必须跟着翻（谓词不许写死成一种）。
        let flipped = xml.replace("minQualifiedCardinality", "maxQualifiedCardinality");
        assert_ne!(flipped, xml);
        let back = read_rdfxml(&flipped, "flipped.owl").expect("改后仍可解析");
        assert!(
            !axiom_set_key(&back)
                .iter()
                .any(|key| key.contains("ObjectMinCardinality")),
            "min 被改成 max 后不许还读成 min：{:?}",
            axiom_set_key(&back)
        );

        // L1：写出必须用**限定**形态（W3C 表 10），再读回来逐字段相同。
        let text = write_rdfxml_string(&onto).expect("可写出");
        assert!(
            text.contains("owl:minQualifiedCardinality") && text.contains("owl:onClass"),
            "带填空的基数必须写成限定基数 + owl:onClass：\n{text}"
        );
        let roundtrip = read_rdfxml(&text, "card-roundtrip.owl").expect("可读回");
        assert_eq!(roundtrip, onto, "限定基数往返必须逐字段相同");
    }

    /// 只在 restriction/表达式里出现的 IRI 必须**自动补 `Declaration`**，
    /// 否则"导入 → 导出 → 再导入"在闭世界（02 §19.3）下断裂。
    #[test]
    fn implicit_iris_used_only_in_restrictions_get_declared() {
        let xml = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:proto:implicit"/>
  <owl:Class rdf:about="urn:proto:implicit#Pump">
    <rdfs:subClassOf>
      <owl:Restriction>
        <owl:onProperty rdf:resource="urn:proto:implicit#hasPart"/>
        <owl:someValuesFrom rdf:resource="urn:proto:implicit#Impeller"/>
      </owl:Restriction>
    </rdfs:subClassOf>
  </owl:Class>
</rdf:RDF>
"##;
        let onto = read_rdfxml(xml, "implicit.owl").expect("可读入");
        let keys = axiom_set_key(&onto);
        // 能红：去掉自动补声明，下面两条就红。
        assert!(
            keys.contains(&"Declaration(ObjectProperty(urn:proto:implicit#hasPart))".to_string()),
            "restriction 里出现的对象属性必须自动声明：{keys:?}"
        );
        assert!(
            keys.contains(&"Declaration(Class(urn:proto:implicit#Impeller))".to_string()),
            "restriction 里出现的类必须自动声明：{keys:?}"
        );
        // 内建词表（xsd/rdfs/owl/rdf）不补声明 —— 那不是缺失的实体。
        assert!(
            !keys.iter().any(|key| key.contains("XMLSchema#string")
                && key.starts_with("Declaration")),
            "内建数据类型不许补声明：{keys:?}"
        );

        // L1：写回 Functional 再读，公理集合必须**完全一致**（闭世界闭合）。
        let functional = crate::turtle::write_turtle_string(&onto).expect("可写出");
        let back = crate::turtle::read_turtle(&functional, "implicit.ttl").expect("可读回");
        assert_eq!(
            axiom_set_key(&back),
            keys,
            "补完声明后必须闭世界闭合（读→写→再读公理集合一致）"
        );
        assert_eq!(back, onto, "往返必须逐字段相同");
    }

    /// `xml:base` 在**根元素**上时（Protégé 的默认写法），相对 IRI 必须解析成绝对 IRI；
    /// 且 `xml:base` 以 `#` 结尾时片段引用**替换**片段，不许拼出 `##`。
    #[test]
    fn xml_base_on_the_root_element_resolves_relative_iris() {
        let xml = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#"
         xml:base="urn:proto:base#">
  <owl:Ontology rdf:about="urn:proto:base"/>
  <owl:Class rdf:about="#Pump"/>
</rdf:RDF>
"##;
        let onto = read_rdfxml(xml, "base.owl").expect("根元素上的 xml:base 必须生效");
        let keys = axiom_set_key(&onto);
        assert!(
            keys.contains(&"Declaration(Class(urn:proto:base#Pump))".to_string()),
            "`#Pump` 必须解析成 `urn:proto:base#Pump`：{keys:?}"
        );
        // 能红：把片段引用拼在基址后面（`##Pump`）就会红在这一条。
        assert!(
            !keys.iter().any(|key| key.contains("##")),
            "片段引用必须替换片段，不许拼出 `##`：{keys:?}"
        );

        // 能红：删掉根元素的 `xml:base`，相对 IRI 必须报 PARSE-001 并点名 xml:base。
        let without_base = xml.replace("         xml:base=\"urn:proto:base#\">", ">");
        assert_ne!(without_base, xml, "改写必须真的发生了");
        let error = read_rdfxml(&without_base, "nobase.owl")
            .expect_err("没有 xml:base 的相对 IRI 必须报错，不许猜基址");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);
        assert!(
            error[0].message.contains("xml:base"),
            "诊断必须点名缺 xml:base：{}",
            error[0].message
        );
    }

    /// 嵌套 `xml:base` 必须**相对外层基址**解析（XML Base §4）；
    /// 且属性的书写顺序不得改变语义（R4：同输入同输出）。
    #[test]
    fn nested_xml_base_resolves_against_the_enclosing_base() {
        let xml = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#"
         xml:base="urn:proto:nested#">
  <owl:Ontology rdf:about="urn:proto:nested"/>
  <owl:Class xml:base="sub/" rdf:about="Inner"/>
</rdf:RDF>
"##;
        let onto = read_rdfxml(xml, "nested.owl").expect("嵌套 xml:base 必须可解析");
        let keys = axiom_set_key(&onto);
        assert!(
            keys.contains(&"Declaration(Class(urn:proto:nested#sub/Inner))".to_string()),
            "嵌套 `xml:base=\"sub/\"` 必须相对外层基址解析：{keys:?}"
        );

        // 属性顺序换一下：模型必须**逐字段相同**（不许"看作者把 xml:base 写在哪"）。
        let reordered = xml.replace(
            "  <owl:Class xml:base=\"sub/\" rdf:about=\"Inner\"/>",
            "  <owl:Class rdf:about=\"Inner\" xml:base=\"sub/\"/>",
        );
        assert_ne!(reordered, xml, "改写必须真的发生了");
        let other = read_rdfxml(&reordered, "nested.owl").expect("换序后仍可解析");
        assert_eq!(other, onto, "属性书写顺序不得改变语义（R4）");
    }

    /// `rdf:nodeID`：同一个空白节点可以被**多处引用**（包括先引用后定义），
    /// 读回来必须是同一个节点（不是各展开一份）。
    #[test]
    fn rdf_node_id_blank_nodes_are_shared_between_references() {
        let xml = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:proto:bnode"/>
  <owl:Class rdf:about="urn:proto:bnode#A">
    <rdfs:subClassOf rdf:nodeID="r1"/>
  </owl:Class>
  <owl:Class rdf:about="urn:proto:bnode#B">
    <rdfs:subClassOf rdf:nodeID="r1"/>
  </owl:Class>
  <owl:Restriction rdf:nodeID="r1">
    <owl:onProperty rdf:resource="urn:proto:bnode#p"/>
    <owl:someValuesFrom rdf:resource="urn:proto:bnode#C"/>
  </owl:Restriction>
  <owl:ObjectProperty rdf:about="urn:proto:bnode#p"/>
  <owl:Class rdf:about="urn:proto:bnode#C"/>
</rdf:RDF>
"##;
        let onto = read_rdfxml(xml, "bnode.owl").expect("rdf:nodeID 必须可解析");
        let keys = axiom_set_key(&onto);
        // "同一个节点"的可判定形式：两条 subClassOf 的宾语是**同一个**空白节点，
        // 所以它的 onProperty/someValuesFrom 只出现一次（若各展开一份，图上就是两份）。
        let restrictions = keys
            .iter()
            .filter(|key| key.contains("ObjectSomeValuesFrom(urn:proto:bnode#p urn:proto:bnode#C)"))
            .count();
        assert_eq!(
            restrictions, 2,
            "两条 subClassOf 必须各自指向同一个 restriction：{keys:?}"
        );
        // 若 `rdf:nodeID` 没被共享（第二条引用变成"没有属性的空白节点"），
        // 上面那次读取就会报 REF_001；能走到这里就说明共享成立。
        // 能红：把第三条引用指向一个**从未定义**的 nodeID，必须报 REF_001 并点名，
        //       不许把它静默丢成空节点。
        let dangling = xml.replace(
            "  <owl:Class rdf:about=\"urn:proto:bnode#B\">\n    <rdfs:subClassOf rdf:nodeID=\"r1\"/>",
            "  <owl:Class rdf:about=\"urn:proto:bnode#B\">\n    <rdfs:subClassOf rdf:nodeID=\"missing\"/>",
        );
        assert_ne!(dangling, xml, "改写必须真的发生了");
        let error = read_rdfxml(&dangling, "dangling.owl")
            .expect_err("指向未定义 nodeID 的空白节点必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error.iter().any(|d| d.message.contains("missing")),
            "诊断必须点名那个空白节点：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    /// R3：读不动的结构必须报**确定码**并**点名缺哪种结构**，不许崩溃、不许静默丢。
    #[test]
    fn unsupported_structures_report_a_code_naming_the_missing_structure() {
        // (a) `rdf:parseType="Literal"`：XML 字面量不在子集内。
        let literal = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <rdf:Description rdf:about="urn:test:A">
    <rdf:value rdf:parseType="Literal">&lt;b&gt;x&lt;/b&gt;</rdf:value>
  </rdf:Description>
</rdf:RDF>
"##;
        let error = read_rdfxml(literal, "literal.owl").expect_err("parseType=Literal 必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error[0].message.contains("Literal"),
            "诊断必须点名 parseType=\"Literal\"：{}",
            error[0].message
        );

        // (b) `rdf:parseType="Collection"` + 属性写法（propertyAttr）：这条组合不猜
        //     （点名缺的是"属性写法归属于哪个节点"的归属规则）。
        let collection_attrs = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <rdf:Description rdf:about="urn:test:A">
    <rdf:value rdf:parseType="Collection" rdfs:label="列表"><rdf:Description rdf:about="urn:test:B"/></rdf:value>
  </rdf:Description>
</rdf:RDF>
"##;
        let error =
            read_rdfxml(collection_attrs, "coll-attrs.owl").expect_err("Collection + 属性必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error[0].message.contains("Collection") && error[0].message.contains("属性写法"),
            "诊断必须点名 Collection + 属性写法：{}",
            error[0].message
        );

        // (b2) `rdf:parseType` 与 `rdf:nodeID` 互斥：同时出现是文档非法，不许静默丢 nodeID。
        let parse_type_and_node = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <rdf:Description rdf:about="urn:test:A">
    <rdf:value rdf:parseType="Resource" rdf:nodeID="n1"/>
  </rdf:Description>
</rdf:RDF>
"##;
        let error = read_rdfxml(parse_type_and_node, "parse-node.owl")
            .expect_err("parseType 与 rdf:nodeID 互斥，必须报错");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);
        assert!(
            error[0].message.contains("rdf:parseType") && error[0].message.contains("互斥"),
            "诊断必须点名互斥：{}",
            error[0].message
        );

        // (c) `rdf:parseType="Collection"` 里的非空白文本：RDF/XML 只允许节点元素。
        let collection_text = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <rdf:Description rdf:about="urn:test:A">
    <rdf:value rdf:parseType="Collection">裸文本</rdf:value>
  </rdf:Description>
</rdf:RDF>
"##;
        let error =
            read_rdfxml(collection_text, "coll-text.owl").expect_err("Collection 里的裸文本必须报错");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);

        // (d) 类位置的 `owl:oneOf`（`ObjectOneOf`）**已支持**，但成员必须是**命名个体**：
        //     匿名个体（`<rdf:Description/>` 无 rdf:about）没有 IRI，结构模型装不下 ⇒ REF_001
        //     并**点名** ObjectOneOf，而不是静默造一个新个体（brief #400）。
        let one_of_anon = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <owl:Class rdf:about="urn:test:A">
    <owl:equivalentClass>
      <rdf:Description>
        <owl:oneOf rdf:parseType="Collection"><rdf:Description/></owl:oneOf>
      </rdf:Description>
    </owl:equivalentClass>
  </owl:Class>
</rdf:RDF>
"##;
        let error =
            read_rdfxml(one_of_anon, "oneof-anon.owl").expect_err("匿名个体成员必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error.iter().any(|d| d.message.contains("ObjectOneOf")),
            "诊断必须点名 ObjectOneOf：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );

        // (d2) `owl:hasSelf` 的值只能是 `true`：收 `false` 必须报码并点名 owl:hasSelf。
        let has_self_false = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#"
         xmlns:xsd="http://www.w3.org/2001/XMLSchema#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <owl:Class rdf:about="urn:test:A">
    <owl:equivalentClass>
      <owl:Restriction>
        <owl:onProperty rdf:resource="urn:test:p"/>
        <owl:hasSelf rdf:datatype="http://www.w3.org/2001/XMLSchema#boolean">false</owl:hasSelf>
      </owl:Restriction>
    </owl:equivalentClass>
  </owl:Class>
</rdf:RDF>
"##;
        let error = read_rdfxml(has_self_false, "hasself-false.owl")
            .expect_err("owl:hasSelf=false 必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error.iter().any(|d| d.message.contains("owl:hasSelf")),
            "诊断必须点名 owl:hasSelf：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    // ── brief #400：8 个新变体的 RDF/XML 双向映射 ──────────────────────

    /// 读仓库里的 Protégé 样本（`tests/fixtures/protege/`）。
    ///
    /// 样本缺失就**明确失败**（缺裁判 ≠ 通过）—— 不静默跳过。
    fn protege_fixture(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/protege")
            .join(name);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读不到 Protégé 样本 {}：{e}", path.display()))
    }

    /// 覆盖全部 8 个新变体的最小模型（声明齐全 ⇒ 往返必须逐字段相等）。
    fn new_variants_sample() -> Ontology {
        let mut onto = Ontology::new(iri("ontology"));
        for name in ["A", "B", "C"] {
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::Class(iri(name)))));
        }
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::ObjectProperty(iri("p")),
        )));
        for name in ["dp", "dp2"] {
            onto.axioms.push(Axiom::new(AxiomKind::Declaration(
                Entity::DataProperty(iri(name)),
            )));
        }
        for name in ["i1", "i2"] {
            onto.axioms.push(Axiom::new(AxiomKind::Declaration(
                Entity::NamedIndividual(iri(name)),
            )));
        }
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::Datatype(iri("D")),
        )));
        // ① 类位置的 `owl:oneOf`（`ObjectOneOf`）
        // 操作数按 `ClassExpression::key()` 排好序（RDF 是无序图，读侧会归一，
        // 未排序的 n 元公理往返后只在**操作数顺序**上不同，见模块文档）。
        onto.axioms.push(Axiom::new(AxiomKind::EquivalentClasses(vec![
            ClassExpression::ObjectOneOf(vec![iri("i1"), iri("i2")]),
            ce("A"),
        ])));
        // ② `owl:hasSelf`
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ce("B"),
            ClassExpression::ObjectHasSelf(pe("p")),
        )));
        // ③④ 数据属性的等价 / 互斥
        onto.axioms.push(Axiom::new(AxiomKind::EquivalentDataProperties(vec![
            iri("dp"),
            iri("dp2"),
        ])));
        onto.axioms.push(Axiom::new(AxiomKind::DisjointDataProperties(vec![
            iri("dp"),
            iri("dp2"),
        ])));
        // ⑤ `DatatypeDefinition`
        onto.axioms.push(Axiom::new(AxiomKind::DatatypeDefinition(
            iri("D"),
            DataRange::Datatype(format!("{NS_XSD}string")),
        )));
        // ⑥ `HasKey`
        onto.axioms.push(Axiom::new(AxiomKind::HasKey(
            ce("C"),
            vec![pe("p")],
            vec![iri("dp")],
        )));
        // ⑦⑧ 两种否定断言
        onto.axioms.push(Axiom::new(AxiomKind::NegativeObjectPropertyAssertion(
            pe("p"),
            iri("i1"),
            iri("i2"),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::NegativeDataPropertyAssertion(
            iri("dp"),
            iri("i1"),
            Literal::plain("x"),
        )));
        onto.canonicalize();
        onto
    }

    #[test]
    fn eight_new_variants_roundtrip_through_rdfxml() {
        let onto = new_variants_sample();
        let first = write_rdfxml_string(&onto).expect("8 个新变体必须能写成 RDF/XML");
        // R4：两次序列化逐字节相同
        let second = write_rdfxml_string(&onto).expect("可写出");
        assert_eq!(first, second, "R4：两次序列化必须逐字节相同");
        let back = read_rdfxml(&first, "new-variants.owl").expect("必须能读回");
        assert_eq!(back, onto, "8 个新变体 RDF/XML 往返必须逐字段相等");
        // 同一个模型写 Turtle 也回到同一份模型（两种语法是同一张图）
        let turtle = write_turtle_string(&onto).expect("可写出");
        let from_turtle = read_turtle(&turtle, "new-variants.ttl").expect("必须能读回");
        assert_eq!(from_turtle, onto, "Turtle 往返必须逐字段相等");
        assert_eq!(
            axiom_set_key(&from_turtle),
            axiom_set_key(&back),
            "两种语法的公理集合必须一致"
        );
    }

    #[test]
    fn protege_collections_oneof_is_read_as_object_oneof() {
        let xml = protege_fixture("collections.owl");
        let onto = read_rdfxml(&xml, "collections.owl")
            .expect("`collections.owl`（含类位置 owl:oneOf）必须读得动");
        let keys = axiom_set_key(&onto);
        assert!(
            keys.iter().any(|key| key.starts_with("EquivalentClasses")
                && key.contains("ObjectOneOf(")
                && key.contains("AL-001")
                && key.contains("AL-002")),
            "`rdf:parseType=\"Collection\"` 的 owl:oneOf 必须解成 ObjectOneOf：{keys:?}"
        );
        assert_eq!(onto.axioms.len(), 25, "collections.owl 必须解出 25 条公理");
        // 往返保真 + R4
        let out1 = write_rdfxml_string(&onto).expect("可写出");
        let out2 = write_rdfxml_string(&onto).expect("可写出");
        assert_eq!(out1, out2, "R4：两次序列化必须逐字节相同");
        let back = read_rdfxml(&out1, "collections.owl").expect("必须能读回");
        assert_eq!(back, onto, "collections.owl 往返必须逐字段相等");
    }

    #[test]
    fn protege_advanced_covers_all_eight_new_structures() {
        let xml = protege_fixture("advanced.owl");
        let onto = read_rdfxml(&xml, "advanced.owl").expect("`advanced.owl` 必须读得动");
        let keys = axiom_set_key(&onto);
        // 计数纪律：数**公理变体**（按 tag 数），不 grep 关键字。
        let mut tags: Vec<&str> = onto.axioms.iter().map(|axiom| axiom.tag()).collect();
        tags.sort_unstable();
        tags.dedup();
        for expected in [
            "DatatypeDefinition",
            "DisjointDataProperties",
            "EquivalentDataProperties",
            "HasKey",
            "NegativeDataPropertyAssertion",
            "NegativeObjectPropertyAssertion",
        ] {
            assert!(
                tags.contains(&expected),
                "advanced.owl 必须解出 {expected}（实际公理种类：{tags:?}）"
            );
        }
        assert!(
            keys.iter().any(|key| key.contains("ObjectOneOf(")),
            "advanced.owl 的类枚举类必须解成 ObjectOneOf：{keys:?}"
        );
        assert!(
            keys.iter().any(|key| key.contains("ObjectHasSelf(")),
            "advanced.owl 的 owl:hasSelf 必须解成 ObjectHasSelf：{keys:?}"
        );
        // 52 = 声明 + 公理；样本改成「n=2 用成对 propertyDisjointWith」后 +1。
        // 这个数字是**变更探测器**：样本一动它就该红，逼人确认变化是有意的（刚刚就红过一次）。
        assert_eq!(
            onto.axioms.len(),
            52,
            "advanced.owl 的公理数（样本变更时这里要同步，别用范围放宽掩盖）"
        );
        // 往返保真（RDF/XML 与 Turtle 两侧都要）+ R4（两次序列化逐字节相同）
        let rdf = write_rdfxml_string(&onto).expect("可写出 RDF/XML");
        assert_eq!(
            rdf,
            write_rdfxml_string(&onto).expect("可写出"),
            "R4：RDF/XML 两次序列化必须逐字节相同"
        );
        let ttl = write_turtle_string(&onto).expect("可写出 Turtle");
        assert_eq!(
            ttl,
            write_turtle_string(&onto).expect("可写出"),
            "R4：Turtle 两次序列化必须逐字节相同"
        );
        assert_eq!(
            read_rdfxml(&rdf, "advanced.owl").expect("必须能读回"),
            onto,
            "RDF/XML 往返必须逐字段相等"
        );
        let ttl = write_turtle_string(&onto).expect("可写出");
        assert_eq!(
            read_turtle(&ttl, "advanced.ttl").expect("必须能读回"),
            onto,
            "Turtle 往返必须逐字段相等"
        );
    }

    #[test]
    fn all_disjoint_classes_is_not_read_as_all_disjoint_properties() {
        // `owl:AllDisjointClasses` 也用 `owl:members` 装一个 rdf:List。只看"有 owl:members"
        // 就会把**类**的不相交静默读成**属性**不相交（改语义）。必须报 REF-001。
        let xml = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <rdf:Description>
    <rdf:type rdf:resource="http://www.w3.org/2002/07/owl#AllDisjointClasses"/>
    <owl:members rdf:parseType="Collection">
      <rdf:Description rdf:about="urn:test:A"/>
      <rdf:Description rdf:about="urn:test:B"/>
    </owl:members>
  </rdf:Description>
</rdf:RDF>
"##;
        let error =
            read_rdfxml(xml, "all-disjoint-classes.owl").expect_err("AllDisjointClasses 必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
    }

    #[test]
    fn negative_assertion_with_both_targets_is_rejected() {
        // `owl:targetIndividual` 与 `owl:targetValue` **互斥**（前者对象断言、后者数据断言）。
        // 两者共存时不许挑一个静默丢掉另一个。
        let xml = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <owl:NegativePropertyAssertion>
    <owl:sourceIndividual rdf:resource="urn:test:i1"/>
    <owl:assertionProperty rdf:resource="urn:test:p"/>
    <owl:targetIndividual rdf:resource="urn:test:i2"/>
    <owl:targetValue rdf:datatype="http://www.w3.org/2001/XMLSchema#string">x</owl:targetValue>
  </owl:NegativePropertyAssertion>
</rdf:RDF>
"##;
        let error = read_rdfxml(xml, "negative-both.owl").expect_err("两者互斥，必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error
                .iter()
                .any(|d| d.message.contains("owl:targetIndividual")
                    && d.message.contains("owl:targetValue")),
            "诊断必须点名两个互斥的谓词：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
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

    /// **Protégé 亲手写的** RDF/XML（绝对 IRI 版）与"我们写回的产物"必须图同构。
    ///
    /// 这一条是 04 AC-29b 第 4 条的正解：**禁止只测自己导出的文件**。上面那条
    /// （`rdflib_parses_rdfxml_and_turtle_as_the_same_graph`）比的是"我们写出的两份产物"，
    /// 只能证明自洽；这里比的是"Protégé 的原件"与"我们的产物"，才叫兼容。
    ///
    /// 为什么样本用**绝对 IRI** 而不是 `xml:base`：rdflib 7.6 的 RDF/XML 解析器**不实现
    /// `xml:base`**（实测：根元素 `xml:base="urn:base:test#"` + `rdf:about="#A"` ⇒ `URIRef('#A')`，
    /// 相对引用被解析到文档 URI 上）。所以带 `xml:base` 的样本**不可能**被 rdflib 判成同构，
    /// 那是裁判的缺陷、不是产品的缺陷。`xml:base` 的 L1 用公理集合/IRI 集合判（见上面的用例）。
    #[test]
    fn rdflib_confirms_the_protege_written_sample_roundtrips_to_the_same_graph() {
        let original = r##"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#"
         xmlns:owl="http://www.w3.org/2002/07/owl#"
         xmlns:xsd="http://www.w3.org/2001/XMLSchema#">
  <owl:Ontology rdf:about="urn:proto:abs">
    <rdfs:label xml:lang="en">Protégé 绝对 IRI 样本</rdfs:label>
    <owl:imports rdf:resource="urn:proto:abs#imported"/>
  </owl:Ontology>
  <owl:Class rdf:about="urn:proto:abs#Pump">
    <rdfs:subClassOf>
      <owl:Class>
        <owl:intersectionOf rdf:parseType="Collection">
          <owl:Class rdf:about="urn:proto:abs#Device"/>
          <owl:Restriction>
            <owl:onProperty rdf:resource="urn:proto:abs#hasPart"/>
            <owl:someValuesFrom rdf:resource="urn:proto:abs#Impeller"/>
          </owl:Restriction>
        </owl:intersectionOf>
      </owl:Class>
    </rdfs:subClassOf>
    <rdfs:subClassOf>
      <owl:Class>
        <owl:unionOf rdf:parseType="Collection">
          <owl:Class rdf:about="urn:proto:abs#Device"/>
          <owl:Class rdf:about="urn:proto:abs#Consumable"/>
        </owl:unionOf>
      </owl:Class>
    </rdfs:subClassOf>
  </owl:Class>
  <owl:Class rdf:about="urn:proto:abs#Device">
    <rdfs:subClassOf>
      <owl:Restriction>
        <owl:onProperty rdf:resource="urn:proto:abs#hasPart"/>
        <owl:minQualifiedCardinality rdf:datatype="http://www.w3.org/2001/XMLSchema#nonNegativeInteger">1</owl:minQualifiedCardinality>
        <owl:onClass rdf:resource="urn:proto:abs#Impeller"/>
      </owl:Restriction>
    </rdfs:subClassOf>
  </owl:Class>
  <owl:ObjectProperty rdf:about="urn:proto:abs#hasPart"/>
  <owl:DatatypeProperty rdf:about="urn:proto:abs#serial"/>
  <owl:Class rdf:about="urn:proto:abs#Impeller"/>
  <owl:Class rdf:about="urn:proto:abs#Consumable"/>
  <owl:NamedIndividual rdf:about="urn:proto:abs#p1"/>
  <owl:Class rdf:about="urn:proto:abs#Grade">
    <rdfs:subClassOf>
      <owl:Restriction>
        <owl:onProperty rdf:resource="urn:proto:abs#serial"/>
        <owl:maxCardinality rdf:datatype="http://www.w3.org/2001/XMLSchema#nonNegativeInteger">2</owl:maxCardinality>
      </owl:Restriction>
    </rdfs:subClassOf>
  </owl:Class>
</rdf:RDF>
"##;
        let onto = read_rdfxml(original, "protege.owl").expect("Protégé 样本必须读得动");
        let written = write_rdfxml_string(&onto).expect("可写出");

        // 先做产品侧 L1：读→写→再读，公理集合与模型都完全一致。
        let back = read_rdfxml(&written, "roundtrip.owl").expect("产物必须可读回");
        assert_eq!(axiom_set_key(&back), axiom_set_key(&onto), "公理集合必须一致");
        assert_eq!(back, onto, "模型必须逐字段相同");

        let dir = std::env::temp_dir().join(format!("onto-protege-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let original_path = dir.join("original.owl");
        let written_path = dir.join("written.owl");
        std::fs::write(&original_path, original).expect("写原件");
        std::fs::write(&written_path, &written).expect("写产物");

        let script = r#"
import io, contextlib, sys, warnings
from rdflib import Graph
from rdflib.compare import isomorphic

graphs = []
notes = 0
for path in (sys.argv[1], sys.argv[2]):
    graph = Graph()
    buffer = io.StringIO()
    with warnings.catch_warnings(record=True) as caught, \
         contextlib.redirect_stdout(buffer), contextlib.redirect_stderr(buffer):
        warnings.simplefilter("always")
        graph.parse(path, format="xml")
    notes += len(caught) + len([l for l in buffer.getvalue().splitlines() if l.strip()])
    graphs.append(graph)
print("OK", len(graphs[0]), len(graphs[1]), notes,
      "iso" if isomorphic(graphs[0], graphs[1]) else "notiso")
"#;
        let output = Command::new("python3")
            .arg("-c")
            .arg(script)
            .arg(&original_path)
            .arg(&written_path)
            .output()
            .expect("需要 python3 才能跑第三方 RDF 判定（rdflib）");
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        assert!(
            stdout.starts_with("OK"),
            "rdflib 判定失败（需要 python3 + rdflib 7.x）：stdout={stdout} stderr={stderr}"
        );
        let fields: Vec<&str> = stdout.split_whitespace().collect();
        assert_eq!(fields.len(), 5, "判定输出字段数不对：{stdout}");
        assert_eq!(fields[3], "0", "rdflib 必须零警告：{stdout}");
        assert_eq!(
            fields[4], "iso",
            "Protégé 原件与我们写回的产物必须图同构：{stdout}"
        );
        assert_eq!(
            fields[1], fields[2],
            "两边三元组数必须相同（读/写都不许丢结构）：{stdout}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ══ 缺陷 #33 / #34：ROBOT（OWL API 4.5.29）语义 diff 抓到的两处 ══════════
    //
    // 裁判命令（Protégé 5.5 自带的 JRE + ROBOT 1.9.11；ROBOT 内置的 OWL API 4.5.29
    // 与 Protégé 5.5 完全同一份，所以它是「Protégé 视角」的忠实代理）：
    //   J="/Applications/Protégé.app/Contents/jre/bin/java"
    //   "$J" -jar tools/acceptance/judge/robot.jar diff --left <样本> --right <产物>
    // 两处差异的根因都在「RDF 图 → 结构模型」这一步，所以判据落在本模块。

    /// 读一段 RDF/XML（失败时把诊断摊开，便于定位）。
    fn read_ok(text: &str, file: &str) -> Ontology {
        match read_rdfxml(text, file) {
            Ok(onto) => onto,
            Err(diags) => panic!(
                "{file} 必须可读：{:?}",
                diags.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
            ),
        }
    }

    /// 模型里的公理 tag 集合（数枚举变体，不 grep 关键字）。
    fn axiom_tags(onto: &Ontology) -> Vec<&'static str> {
        let mut tags: Vec<&'static str> = onto.axioms.iter().map(|a| a.kind.tag()).collect();
        tags.sort_unstable();
        tags.dedup();
        tags
    }

    /// 一条属性种类公理 ⇒ `(侧, 操作数 IRI)`。
    fn property_axiom(kind: &AxiomKind) -> Option<(&'static str, Vec<&str>)> {
        match kind {
            AxiomKind::DisjointDataProperties(items)
            | AxiomKind::EquivalentDataProperties(items) => {
                Some(("Data", items.iter().map(String::as_str).collect()))
            }
            AxiomKind::DisjointObjectProperties(items)
            | AxiomKind::EquivalentObjectProperties(items) => {
                Some(("Object", items.iter().map(|item| item.iri()).collect()))
            }
            _ => None,
        }
    }

    /// 缺陷 #33 的不变式：每条属性种类公理的操作数都必须**已声明成该种类**。
    ///
    /// 「对象属性与数据属性互斥/等价」在 OWL 2 里不存在（两种实体类型的解释域不相交），
    /// OWL API 会把那条三元组当 `could not be parsed` 丢掉 —— 写出它就是写出坏文件。
    fn mixed_kind_violations(onto: &Ontology) -> Vec<String> {
        use std::collections::BTreeSet;
        let mut object_properties: BTreeSet<&str> = BTreeSet::new();
        let mut data_properties: BTreeSet<&str> = BTreeSet::new();
        for axiom in &onto.axioms {
            let AxiomKind::Declaration(entity) = &axiom.kind else {
                continue;
            };
            match entity {
                Entity::ObjectProperty(iri) => {
                    object_properties.insert(iri.as_str());
                }
                Entity::DataProperty(iri) => {
                    data_properties.insert(iri.as_str());
                }
                _ => {}
            }
        }
        let mut violations: Vec<String> = Vec::new();
        for axiom in &onto.axioms {
            let Some((side, members)) = property_axiom(&axiom.kind) else {
                continue;
            };
            let declared = if side == "Data" {
                &data_properties
            } else {
                &object_properties
            };
            for member in members {
                if !declared.contains(member) {
                    violations.push(format!(
                        "{} 的操作数 {member} 没有 {side}Property 声明（混种类的属性公理在 OWL 2 里不存在）",
                        axiom.kind.tag()
                    ));
                }
            }
        }
        violations
    }

    /// 最小图：一条 `owl:propertyDisjointWith` / `owl:equivalentProperty` 边 + 调用方给的声明。
    fn property_edge_graph(predicate: &str, declarations: &str) -> String {
        format!(
            r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:owl="http://www.w3.org/2002/07/owl#"
         xmlns:rdfs="http://www.w3.org/2000/01/rdf-schema#">
  <owl:Ontology rdf:about="urn:test:ontology"/>
  <rdf:Description rdf:about="urn:test:a">
    <owl:{predicate} rdf:resource="urn:test:b"/>
  </rdf:Description>
{declarations}
</rdf:RDF>
"#
        )
    }

    const DECL_OBJECT_A: &str = r#"  <owl:ObjectProperty rdf:about="urn:test:a"/>"#;
    const DECL_OBJECT_B: &str = r#"  <owl:ObjectProperty rdf:about="urn:test:b"/>"#;
    const DECL_DATA_A: &str = r#"  <owl:DatatypeProperty rdf:about="urn:test:a"/>"#;
    const DECL_DATA_B: &str = r#"  <owl:DatatypeProperty rdf:about="urn:test:b"/>"#;

    /// 缺陷 #33：`owl:propertyDisjointWith` 的公理种类**跟随声明**。
    ///
    /// OWL 2 RDF 映射表 11/12 让对象侧与数据侧共用一个谓词，图本身不区分；口径与
    /// OWL API 4.5.29 逐条实测对齐（见 `turtle::Reader::property_sides` 的表）：
    /// 两端都已声明 Data ⇒ 数据侧；两端都已声明 Object ⇒ 对象侧；一端 punning ⇒ 两侧都出；
    /// 任一端没声明 ⇒ **读不成公理**（OWL API 同样丢弃并报 `could not be parsed`）。
    #[test]
    fn property_disjoint_with_kind_follows_declarations() {
        // (a) 一端已声明数据属性、另一端**没声明**：老行为会造出
        //     `DisjointObjectProperties(:a :b)`（数据属性与对象属性互斥）—— OWL 2 里没有这种公理。
        let undeclared = property_edge_graph("propertyDisjointWith", DECL_DATA_A);
        let error = read_rdfxml(&undeclared, "undeclared-side.owl")
            .expect_err("任一端没有声明时读不成公理，必须报诊断而不是默认走对象侧");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error[0].message.contains("种类声明"),
            "诊断必须点名种类：{}",
            error[0].message
        );

        // (b) 两端都已声明数据属性 ⇒ `DisjointDataProperties`，且**不得**同时出对象侧公理。
        let data_both = property_edge_graph(
            "propertyDisjointWith",
            &format!("{DECL_DATA_A}\n{DECL_DATA_B}"),
        );
        let onto = read_ok(&data_both, "data-both.owl");
        let sides: Vec<(&str, Vec<&str>)> = onto
            .axioms
            .iter()
            .filter_map(|a| property_axiom(&a.kind))
            .collect();
        assert_eq!(sides, vec![("Data", vec!["urn:test:a", "urn:test:b"])]);
        assert_eq!(mixed_kind_violations(&onto), Vec::<String>::new());

        // (c) 两端都已声明对象属性 ⇒ `DisjointObjectProperties`。
        let object_both = property_edge_graph(
            "propertyDisjointWith",
            &format!("{DECL_OBJECT_A}\n{DECL_OBJECT_B}"),
        );
        let onto = read_ok(&object_both, "object-both.owl");
        let sides: Vec<(&str, Vec<&str>)> = onto
            .axioms
            .iter()
            .filter_map(|a| property_axiom(&a.kind))
            .collect();
        assert_eq!(sides, vec![("Object", vec!["urn:test:a", "urn:test:b"])]);

        // (d) 一端 punning（两种都声明）+ 另一端只有数据属性声明 ⇒ 只有数据侧（OWL API 实测）。
        let punned_data = property_edge_graph(
            "propertyDisjointWith",
            &format!("{DECL_OBJECT_A}\n{DECL_DATA_A}\n{DECL_DATA_B}"),
        );
        let onto = read_ok(&punned_data, "punned-data.owl");
        let sides: Vec<(&str, Vec<&str>)> = onto
            .axioms
            .iter()
            .filter_map(|a| property_axiom(&a.kind))
            .collect();
        assert_eq!(sides, vec![("Data", vec!["urn:test:a", "urn:test:b"])]);

        // (e) **两端都 punning** ⇒ 两侧公理**都**要出（OWL API 实测也是两条）。
        //     老行为只出对象侧，于是数据侧那条公理静默消失。
        let punned_both = property_edge_graph(
            "propertyDisjointWith",
            &format!("{DECL_OBJECT_A}\n{DECL_DATA_A}\n{DECL_OBJECT_B}\n{DECL_DATA_B}"),
        );
        let onto = read_ok(&punned_both, "punned-both.owl");
        let mut sides: Vec<(&str, Vec<&str>)> = onto
            .axioms
            .iter()
            .filter_map(|a| property_axiom(&a.kind))
            .collect();
        sides.sort();
        assert_eq!(
            sides,
            vec![
                ("Data", vec!["urn:test:a", "urn:test:b"]),
                ("Object", vec!["urn:test:a", "urn:test:b"]),
            ],
            "两端 punning 时两种公理都存在（不能只出对象侧）"
        );
        assert_eq!(mixed_kind_violations(&onto), Vec::<String>::new());
    }

    /// 缺陷 #33 的同一口径也适用于 `owl:equivalentProperty`（同一个谓词共用的另一侧）。
    #[test]
    fn equivalent_property_kind_follows_declarations() {
        let undeclared = property_edge_graph("equivalentProperty", DECL_DATA_A);
        let error = read_rdfxml(&undeclared, "equiv-undeclared.owl")
            .expect_err("owl:equivalentProperty 两端种类无法确定时必须报诊断");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);

        let data_both = property_edge_graph(
            "equivalentProperty",
            &format!("{DECL_DATA_A}\n{DECL_DATA_B}"),
        );
        let onto = read_ok(&data_both, "equiv-data.owl");
        let sides: Vec<(&str, Vec<&str>)> = onto
            .axioms
            .iter()
            .filter_map(|a| property_axiom(&a.kind))
            .collect();
        assert_eq!(sides, vec![("Data", vec!["urn:test:a", "urn:test:b"])]);

        let object_both = property_edge_graph(
            "equivalentProperty",
            &format!("{DECL_OBJECT_A}\n{DECL_OBJECT_B}"),
        );
        let onto = read_ok(&object_both, "equiv-object.owl");
        let sides: Vec<(&str, Vec<&str>)> = onto
            .axioms
            .iter()
            .filter_map(|a| property_axiom(&a.kind))
            .collect();
        assert_eq!(sides, vec![("Object", vec!["urn:test:a", "urn:test:b"])]);
    }

    /// 缺陷 #33 的**终局判据（不变式）**：四份 Protégé 样本读出来后、写出去再读回来后，
    /// 都不许出现混种类的属性公理。
    #[test]
    fn no_mixed_kind_property_axiom_in_fixtures() {
        for name in ["basic.owl", "annotations.owl", "collections.owl", "advanced.owl"] {
            let onto = read_ok(&protege_fixture(name), name);
            assert_eq!(
                mixed_kind_violations(&onto),
                Vec::<String>::new(),
                "{name} 读出来就带了混种类的属性公理"
            );
            let written = write_rdfxml_string(&onto).expect("可写出");
            let back = read_ok(&written, "written.owl");
            assert_eq!(
                mixed_kind_violations(&back),
                Vec::<String>::new(),
                "{name} 的产物里出现了混种类的属性公理（写出侧也不许造）"
            );
        }
    }

    /// 缺陷 #33 的**另一行证据**：punning 的属性（`hasSerialNumber` 同时声明成 Object 与 Data
    /// 属性）的 `rdfs:domain` 必须读成 **`ObjectPropertyDomain`**（对象侧优先）。
    ///
    /// OWL API 4.5.29 实测（`robot convert advanced.owl`）：
    /// `ObjectPropertyDomain(:hasSerialNumber :Wheel)` + `DataPropertyRange(:hasSerialNumber xsd:string)`。
    /// 老行为把 domain 读成 `DataPropertyDomain` —— 那就是 brief 里 `- ObjectPropertyDomain / +
    /// DataPropertyDomain` 那一行的来源。
    #[test]
    fn punned_property_domain_prefers_object_side() {
        let ns = "http://www.semanticweb.org/onto/ontologies/2024/3/protege-advanced#";
        let punned = format!("{ns}hasSerialNumber");
        let onto = read_ok(&protege_fixture("advanced.owl"), "advanced.owl");
        let mut domains: Vec<&'static str> = Vec::new();
        let mut ranges: Vec<&'static str> = Vec::new();
        for axiom in &onto.axioms {
            match &axiom.kind {
                AxiomKind::ObjectPropertyDomain(property, _) if property.iri() == punned => {
                    domains.push("Object")
                }
                AxiomKind::DataPropertyDomain(property, _) if *property == punned => domains.push("Data"),
                AxiomKind::ObjectPropertyRange(property, _) if property.iri() == punned => {
                    ranges.push("Object")
                }
                AxiomKind::DataPropertyRange(property, _) if *property == punned => ranges.push("Data"),
                _ => {}
            }
        }
        assert_eq!(
            domains,
            vec!["Object"],
            "punning 的属性 domain 必须读成 ObjectPropertyDomain（对象侧优先，OWL API 同）"
        );
        assert_eq!(
            ranges,
            vec!["Data"],
            "xsd:string 范围必须读成 DataPropertyRange（OWL API 同）"
        );
    }

    /// 缺陷 #34 的回归判据（brief 原文）：读入**不含** `owl:hasKey` 的样本，产物不得含 `HasKey`。
    #[test]
    fn has_key_is_never_invented() {
        for name in ["basic.owl", "annotations.owl", "collections.owl"] {
            let onto = read_ok(&protege_fixture(name), name);
            assert!(
                !axiom_tags(&onto).contains(&"HasKey"),
                "{name} 里没有 owl:hasKey，模型却读出了 HasKey：{:?}",
                axiom_tags(&onto)
            );
            let written = write_rdfxml_string(&onto).expect("可写出");
            assert!(
                !written.contains("hasKey"),
                "{name} 的产物里凭空多了 owl:hasKey"
            );
            let back = read_ok(&written, "written.owl");
            assert!(
                !axiom_tags(&back).contains(&"HasKey"),
                "{name} 的产物再读一遍又长出了 HasKey"
            );
        }
        // 反向守卫：上面三条会因「永远读不出 HasKey」而假绿，所以必须有一条**有** hasKey 的样本。
        let advanced = read_ok(&protege_fixture("advanced.owl"), "advanced.owl");
        assert!(
            axiom_tags(&advanced).contains(&"HasKey"),
            "advanced.owl 带 owl:hasKey，模型必须读出来（否则上三条是假绿）"
        );
    }

    /// 缺陷 #34 的**真因**：`HasKey` 的两个操作数列表在 RDF 里是**同一个** rdf:List，
    /// 只能按声明拆回两侧。已声明 `owl:ObjectProperty` 的成员（含 punning）必须回**对象侧**。
    ///
    /// 与 OWL API 4.5.29 实测一致：`robot convert advanced.owl` ⇒
    /// `HasKey(:Wheel (:hasSerialNumber) (:hasBatchCode))`。老行为把 punning 的
    /// `hasSerialNumber` 归到数据侧，于是导出成 `HasKey(:Wheel () (:hasBatchCode :hasSerialNumber))`
    /// —— 这正是 brief 里那条「凭空多出」的差异行。
    #[test]
    fn has_key_partition_follows_declarations() {
        let ns = "http://www.semanticweb.org/onto/ontologies/2024/3/protege-advanced#";
        let onto = read_ok(&protege_fixture("advanced.owl"), "advanced.owl");
        let keys: Vec<&AxiomKind> = onto
            .axioms
            .iter()
            .map(|axiom| &axiom.kind)
            .filter(|kind| kind.tag() == "HasKey")
            .collect();
        assert_eq!(keys.len(), 1, "advanced.owl 只有一条 owl:hasKey");
        let AxiomKind::HasKey(class, object_properties, data_properties) = keys[0] else {
            unreachable!("已按 tag 过滤")
        };
        assert_eq!(class, &ClassExpression::Atomic(format!("{ns}Wheel")));
        assert_eq!(
            object_properties
                .iter()
                .map(PropertyExpression::iri)
                .collect::<Vec<_>>(),
            vec![format!("{ns}hasSerialNumber")],
            "punning 的 hasSerialNumber 归对象侧（OWL API 同）"
        );
        assert_eq!(
            data_properties,
            &vec![format!("{ns}hasBatchCode")],
            "数据侧只该有纯数据属性"
        );
    }
}
