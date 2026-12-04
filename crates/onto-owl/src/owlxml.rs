//! owlxml —— OWL 2 的 **OWL/XML 读写**（`02-设计.md` §19.3、`04` AC-23 格式矩阵）。
//!
//! # 为什么 OWL/XML 是「机械映射」而不是设计工作
//!
//! W3C *OWL 2 XML Serialization* 是 OWL 2 结构规范的 **1:1 XML 编码**：模型里
//! 每一个变体都对应**恰好一个**元素，没有一个元素承载两种结构，也没有一种结构
//! 需要两个元素。所以本模块不做任何"取舍"——凡是 [`crate::model`] 里有的变体，
//! 这里就有一个元素；凡是模型里没有的结构，一律按 R3 报确定码并**点名元素**。
//!
//! # 映射表（元素名 = Functional Syntax 关键字 = [`AxiomKind::tag`]）
//!
//! | 模型 | OWL/XML |
//! |---|---|
//! | [`Ontology`] | `<Ontology xmlns="http://www.w3.org/2002/07/owl#" ontologyIRI="…" versionIRI="…">` |
//! | `imports` | `<Import>IRI</Import>` |
//! | [`Annotation`] | `<Annotation><AnnotationProperty IRI="…"/>值</Annotation>`（嵌套注解排在前） |
//! | [`Entity`] | `<Declaration><Class IRI="…"/></Declaration>`（六种实体元素之一） |
//! | [`ClassExpression::Atomic`] | `<Class IRI="…"/>` |
//! | `ObjectIntersectionOf` / `ObjectUnionOf` / `ObjectComplementOf` | 同名元素 |
//! | `ObjectSomeValuesFrom` / `ObjectAllValuesFrom` | 同名元素，`<ObjectProperty/>` + 类表达式 |
//! | `ObjectHasValue` / `ObjectHasSelf` | 同名元素 |
//! | `ObjectMinCardinality` / `Max` / `Exact` | 同名元素 + `cardinality="n"` 属性（**不是**子元素） |
//! | `ObjectOneOf` | `<ObjectOneOf><NamedIndividual IRI="…"/>…</ObjectOneOf>` |
//! | `DataSomeValuesFrom` / `DataAllValuesFrom` | 同名元素，`<DataProperty/>` + 数据范围 |
//! | `DataMinCardinality` / `Max` / `Exact` / `DataHasValue` | 同名元素 |
//! | [`DataRange`] 6 种 | `<Datatype/>` / `DataIntersectionOf` / `DataUnionOf` / `DataComplementOf` / `DataOneOf` / `DatatypeRestriction` + `<FacetRestriction facet="…">` |
//! | [`PropertyExpression`] | `<ObjectProperty IRI="…"/>` / `<ObjectInverseOf><ObjectProperty …/></ObjectInverseOf>` |
//! | 34 种 [`AxiomKind`] | 元素名 = `tag()`；n 元公理的每个操作数一个子元素；`HasKey` 的三个操作数**直接平铺**（类表达式、`ObjectProperty`*、`DataProperty`*） |
//!
//! # 与 Functional Syntax 的关系（判据是"公理集合 + IRI 集合一致"）
//!
//! 两条序列化路**不复用**渲染代码（Functional 是文本语法、OWL/XML 是树语法），
//! 所以"语义等价"不是靠同一份代码对两次，而是靠**用例对拍**：同一份本体分别用
//! `syntax::read_functional` 与 `read_owlxml` 读入，[`crate::turtle::axiom_set_key`]
//! 与 IRI 集合必须逐项相同（见 `owlxml_and_functional_read_the_same_axioms`）。
//!
//! # 确定性（R4）
//!
//! 公理按 [`Axiom::sort_key`] 排序、`imports` 排序去重、本体级注解按
//! [`Annotation::key`] 排序；缩进固定 2 空格；**不写** `<Prefix>`（IRI 一律写全，
//! 这样产物不依赖外部前缀表状态）。两次写出**逐字节相同**，且与输入顺序无关。
//!
//! # 读入侧边界（读不动的一律报码，不猜、不静默丢）
//!
//! 支持：`<Prefix>`（缩写 IRI 展开）、任意嵌套类表达式/数据范围、公理级注解、
//! 本体级注解、`IRI="…"` / `abbreviatedIRI="…"` 两种 IRI 属性、`<IRI>` /
//! `<AbbreviatedIRI>` 两种 IRI 操作数元素、`<AnonymousIndividual nodeID="…"/>`。
//!
//! **不支持**（报 `ONTO-REF-001` 并在 message / subject 里点名是哪个元素）：
//!
//! | 元素 | 为什么 |
//! |---|---|
//! | `SubAnnotationPropertyOf` / `AnnotationPropertyDomain` / `AnnotationPropertyRange` | 注解属性公理**不在** [`AxiomKind`] 的 34 个变体里（模型缺口，不是本模块的取舍） |
//! | 多元 `DataSomeValuesFrom` / `DataAllValuesFrom` | 模型只存**单个**数据属性 |
//! | `ObjectOneOf` / 断言里的匿名个体 | 模型的 `ObjectOneOf(Vec<Iri>)` / 断言只存**命名**个体 |
//! | `AnnotationAssertion` 的 `AnonymousIndividual` 取值 | 模型有该变体，但匿名个体不产生 IRI，读入侧只保留 id |
//!
//! 另外：`DataSomeValuesFrom` 等元素的操作数个数不对、`cardinality` 缺失、
//! 字面量同时带 `datatypeIRI` 与 `xml:lang` 都属于**文档不合法**，报 `ONTO-PARSE-001`。
//!
//! # 不做的事
//!
//! - **不做推理**（NG-01）：与其它格式一样只描述"写了什么"。
//! - **不做闭世界检查**（不要求 IRI 有 `Declaration`）：OWL/XML 是结构编码，与
//!   RDF/XML 侧口径一致（`read_functional` 的 `require_declared` 是 Functional 的特例）。
//! - **不写 `<Prefix>`**：见上面的确定性说明。
//!
//! ```
//! use onto_owl::model::{Axiom, AxiomKind, ClassExpression, Entity, Ontology};
//! use onto_owl::owlxml::{read_owlxml, write_owlxml_string};
//!
//! let mut onto = Ontology::new("http://example.org/A");
//! onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::Class(
//!     "http://example.org/A".into(),
//! ))));
//! onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
//!     ClassExpression::Atomic("http://example.org/A".into()),
//!     ClassExpression::Atomic("http://example.org/B".into()),
//! )));
//! let text = write_owlxml_string(&onto).expect("可写出");
//! let back = read_owlxml(&text, "model.owx").expect("可读回");
//! assert_eq!(back.iri, onto.iri);
//! assert_eq!(back.axioms.len(), onto.axioms.len());
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use onto_core::api::{codes, Diagnostic, OntoError, SourceSpan};

use crate::model::{
    Annotation, AnnotationSubject, AnnotationValue, Axiom, AxiomKind, ClassExpression,
    DataPropertyExpression, DataRange, Entity, FacetRestriction, Iri, Literal, Ontology,
    PropertyExpression,
};
use crate::turtle::is_writable_iri;

/// OWL 2 名字空间（OWL/XML 的默认名字空间）。
const OWL_NS: &str = "http://www.w3.org/2002/07/owl#";
/// `xml:` 前缀（`xml:lang` 用），按 XML 规范**不需声明**。
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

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
// XML 词法/结构（本 crate 没有 XML 依赖，`Cargo.toml` 是 LOCK）
// ---------------------------------------------------------------------------

/// 一个已解析的元素。
///
/// 只实现 OWL/XML 需要的子集：元素/属性/文本/CDATA/注释/PI/DOCTYPE 跳过、实体引用、
/// **名字空间作用域**（`xmlns` / `xmlns:p`）。OWL/XML 没有混合内容，所以文本与子元素
/// 不会同时有意义。
#[derive(Clone, Debug)]
struct Node {
    /// 名字空间 URI（`""` = 无前缀且无默认名字空间）。
    ns: String,
    /// 本地名（OWL/XML 的判定只按本地名，但名字空间必须对上 [`OWL_NS`]）。
    local: String,
    /// 属性（`xmlns` 声明已被消费，不在这里）。
    attrs: Vec<(String, String)>,
    /// 直接文本（未剪裁；只有 `<Literal>` / `<IRI>` / `<Import>` 这类才看它）。
    text: String,
    children: Vec<Node>,
    line: u32,
    col: u32,
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn is_owl(&self) -> bool {
        self.ns == OWL_NS
    }
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    line: u32,
    col: u32,
    file: &'a str,
}

impl<'a> Parser<'a> {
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

    fn skip_bytes(&mut self, count: usize) {
        for _ in 0..count {
            self.bump();
        }
    }

    fn error(&self, message: impl Into<String>) -> Diagnostic {
        diag(codes::PARSE_001, message).with_span(SourceSpan::new(self.file, self.line, self.col))
    }

    fn skip_until(
        &mut self,
        terminator: &str,
        diags: &mut Vec<Diagnostic>,
        what: &str,
    ) -> Option<()> {
        while !self.starts_with(terminator) {
            if self.bump().is_none() {
                diags.push(self.error(format!("{what}未闭合（缺 `{terminator}`）")));
                return None;
            }
        }
        self.skip_bytes(terminator.len());
        Some(())
    }

    /// 跳过元素之间的空白、注释、处理指令、`<!DOCTYPE …>`。
    fn skip_misc(&mut self, diags: &mut Vec<Diagnostic>) -> Option<()> {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                _ if self.starts_with("<!--") => self.skip_until("-->", diags, "注释")?,
                _ if self.starts_with("<?") => self.skip_until("?>", diags, "处理指令")?,
                _ if self.starts_with("<!") => {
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
                }
                _ => return Some(()),
            }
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

    /// 解析整份文档，返回根元素。
    fn parse_document(&mut self, diags: &mut Vec<Diagnostic>) -> Option<Node> {
        self.skip_misc(diags)?;
        let mut scopes: Vec<BTreeMap<String, String>> = vec![BTreeMap::new()];
        let root = self.parse_element(&mut scopes, diags)?;
        self.skip_misc(diags)?;
        if self.peek().is_some() {
            diags.push(self.error("根元素之后还有内容（XML 文档只有一个根元素）"));
            return None;
        }
        Some(root)
    }

    fn resolve_name(
        &self,
        raw: &str,
        scopes: &[BTreeMap<String, String>],
        diags: &mut Vec<Diagnostic>,
    ) -> (String, String) {
        match raw.split_once(':') {
            Some((prefix, local)) => {
                if prefix == "xml" {
                    return (XML_NS.to_string(), local.to_string());
                }
                for scope in scopes.iter().rev() {
                    if let Some(ns) = scope.get(prefix) {
                        return (ns.clone(), local.to_string());
                    }
                }
                diags.push(self.error(format!(
                    "元素 `<{raw}>` 用了未声明的名字空间前缀 `{prefix}`"
                )));
                (String::new(), raw.to_string())
            }
            None => {
                let ns = scopes
                    .iter()
                    .rev()
                    .find_map(|scope| scope.get("").cloned())
                    .unwrap_or_default();
                (ns, raw.to_string())
            }
        }
    }

    fn parse_element(
        &mut self,
        scopes: &mut Vec<BTreeMap<String, String>>,
        diags: &mut Vec<Diagnostic>,
    ) -> Option<Node> {
        let (line, col) = (self.line, self.col);
        if self.peek() != Some('<') {
            diags.push(self.error("期望元素起始 `<`"));
            return None;
        }
        self.bump();
        let raw_name = self.read_name(diags)?;

        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut declared: BTreeMap<String, String> = BTreeMap::new();
        let empty = loop {
            let had_space = matches!(self.peek(), Some(c) if c.is_whitespace());
            while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                self.bump();
            }
            if self.starts_with("/>") {
                self.skip_bytes(2);
                break true;
            }
            if self.peek() == Some('>') {
                self.bump();
                break false;
            }
            if !had_space {
                diags.push(self.error(format!("属性之间必须用空白分隔（元素 `{raw_name}`）")));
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
                    Some('&') => value.push(self.entity(diags)?),
                    Some(c) => {
                        value.push(c);
                        self.bump();
                    }
                }
            }
            if attribute == "xmlns" {
                declared.insert(String::new(), value);
            } else if let Some(prefix) = attribute.strip_prefix("xmlns:") {
                declared.insert(prefix.to_string(), value);
            } else {
                attrs.push((attribute, value));
            }
        };

        scopes.push(declared);
        let (ns, local) = self.resolve_name(&raw_name, scopes, diags);
        let mut node = Node {
            ns,
            local,
            attrs,
            text: String::new(),
            children: Vec::new(),
            line,
            col,
        };

        if !empty {
            loop {
                // 文本
                while let Some(c) = self.peek() {
                    if c == '<' {
                        break;
                    }
                    if c == '&' {
                        node.text.push(self.entity(diags)?);
                    } else {
                        node.text.push(c);
                        self.bump();
                    }
                }
                if self.starts_with("</") {
                    self.skip_bytes(2);
                    let end = self.read_name(diags)?;
                    if end != raw_name {
                        diags.push(self.error(format!(
                            "结束标签 `</{end}>` 与起始标签 `<{raw_name}>` 不匹配"
                        )));
                        return None;
                    }
                    while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                        self.bump();
                    }
                    if self.peek() != Some('>') {
                        diags.push(self.error(format!("结束标签 `</{end}>` 缺 `>`")));
                        return None;
                    }
                    self.bump();
                    break;
                }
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
                    node.text.push_str(&self.src[start..self.pos]);
                    self.skip_bytes(3);
                    continue;
                }
                if self.starts_with("<?") {
                    self.skip_until("?>", diags, "处理指令")?;
                    continue;
                }
                if self.peek() == Some('<') {
                    let child = self.parse_element(scopes, diags)?;
                    node.children.push(child);
                    continue;
                }
                if self.peek().is_none() {
                    diags.push(self.error(format!("元素 `<{raw_name}>` 未闭合")));
                    return None;
                }
                diags.push(self.error(format!(
                    "无法识别的记号 `{}`",
                    self.peek().unwrap_or_default()
                )));
                return None;
            }
        }

        scopes.pop();
        Some(node)
    }
}

// ---------------------------------------------------------------------------
// OWL/XML → 模型
// ---------------------------------------------------------------------------

fn parse_error(file: &str, node: &Node, message: impl Into<String>) -> Diagnostic {
    diag(codes::PARSE_001, message).with_span(SourceSpan::new(file, node.line, node.col))
}

struct Reader<'a> {
    file: &'a str,
    /// `<Prefix name="…" IRI="…"/>` 声明（文档级，见模块文档）。
    prefixes: BTreeMap<String, String>,
    diags: Vec<Diagnostic>,
}

impl<'a> Reader<'a> {
    fn new(file: &'a str) -> Self {
        Self {
            file,
            prefixes: BTreeMap::new(),
            diags: Vec::new(),
        }
    }

    fn parse_error(&mut self, node: &Node, message: impl Into<String>) {
        self.diags.push(parse_error(self.file, node, message));
    }

    /// 读不动的**结构**：`ONTO-REF-001` 且 subject = 元素本地名（点名）。
    fn unsupported(&mut self, node: &Node, message: impl Into<String>, hint: &str) {
        self.diags.push(
            diag(codes::REF_001, message)
                .with_subject(node.local.clone())
                .with_span(SourceSpan::new(self.file, node.line, node.col))
                .with_hint(hint),
        );
    }

    fn expect_children(&mut self, node: &Node, n: usize) -> Option<()> {
        if node.children.len() != n {
            self.parse_error(
                node,
                format!(
                    "元素 <{}> 需要 {n} 个子元素，实际 {} 个",
                    node.local,
                    node.children.len()
                ),
            );
            return None;
        }
        Some(())
    }

    /// 公理操作数个数：**不能**用 `node.children.len()`——那还含公理级注解。
    fn expect_operands(&mut self, node: &Node, expected: usize, actual: usize) -> Option<()> {
        if expected != actual {
            self.parse_error(
                node,
                format!(
                    "元素 <{}> 需要 {expected} 个操作数，实际 {actual} 个",
                    node.local
                ),
            );
            return None;
        }
        Some(())
    }

    fn at_least_operands(&mut self, node: &Node, n: usize, actual: usize) -> Option<()> {
        if actual < n {
            self.parse_error(
                node,
                format!(
                    "元素 <{}> 至少需要 {n} 个操作数，实际 {actual} 个",
                    node.local
                ),
            );
            return None;
        }
        Some(())
    }

    fn at_least_children(&mut self, node: &Node, n: usize) -> Option<()> {
        if node.children.len() < n {
            self.parse_error(
                node,
                format!(
                    "元素 <{}> 至少需要 {n} 个子元素，实际 {} 个",
                    node.local,
                    node.children.len()
                ),
            );
            return None;
        }
        Some(())
    }

    /// 解析 IRI 文本：已声明前缀则展开，绝对 IRI 原样保留，其余报码。
    fn resolve_iri(&mut self, raw: &str, node: &Node, what: &str) -> Option<Iri> {
        let text = raw.trim();
        if text.is_empty() {
            self.parse_error(node, format!("{what} 是空 IRI（元素 <{}>）", node.local));
            return None;
        }
        if let Some((prefix, local)) = text.split_once(':') {
            if let Some(base) = self.prefixes.get(prefix) {
                // 缩写 IRI：`Prefix( ex:=<http://e/> )` + `ex:A` ⇒ `http://e/A`
                return Some(format!("{base}{local}"));
            }
        }
        if is_writable_iri(text) {
            return Some(text.to_string());
        }
        self.diags.push(
            diag(
                codes::REF_001,
                format!("{what} <{text}> 不是绝对 IRI（元素 <{}>）", node.local),
            )
            .with_subject(text.to_string())
            .with_span(SourceSpan::new(self.file, node.line, node.col))
            .with_hint("写绝对 IRI，或用 <Prefix name=\"p\" IRI=\"…\"/> 声明前缀后写 p:local"),
        );
        None
    }

    fn iri_attr(&mut self, node: &Node, what: &str) -> Option<Iri> {
        let raw = node
            .attr("IRI")
            .or_else(|| node.attr("abbreviatedIRI"))
            .map(str::to_string);
        let Some(raw) = raw else {
            self.parse_error(
                node,
                format!("元素 <{}> 缺 IRI/abbreviatedIRI 属性", node.local),
            );
            return None;
        };
        self.resolve_iri(&raw, node, what)
    }

    /// 读一个 `<IRI>…</IRI>` / `<AbbreviatedIRI>…</AbbreviatedIRI>` 操作数元素。
    fn iri_operand(&mut self, node: &Node, what: &str) -> Option<Iri> {
        let raw = node.text.clone();
        self.resolve_iri(&raw, node, what)
    }

    fn literal(&mut self, node: &Node) -> Option<Literal> {
        if !node.children.is_empty() {
            self.parse_error(
                node,
                format!("元素 <{}> 里不允许子元素（字面量只有文本）", node.local),
            );
            return None;
        }
        let datatype = node.attr("datatypeIRI").map(str::to_string);
        let language = node.attr("xml:lang").map(str::to_string);
        if datatype.is_some() && language.is_some() {
            self.parse_error(
                node,
                "字面量同时带 datatypeIRI 与 xml:lang（OWL 2 里二者互斥）",
            );
            return None;
        }
        let datatype = match datatype {
            Some(raw) => Some(self.resolve_iri(&raw, node, "字面量数据类型")?),
            None => None,
        };
        Some(Literal {
            lexical: node.text.clone(),
            datatype,
            language,
        })
    }

    fn annotation(&mut self, node: &Node) -> Option<Annotation> {
        let mut nested: Vec<Annotation> = Vec::new();
        let mut index = 0usize;
        // 嵌套注解排在前面（OWL/XML：`Annotation := 'Annotation' ( 'Annotation' )* …`）
        while let Some(child) = node.children.get(index) {
            if child.local == "Annotation" && child.is_owl() {
                nested.push(self.annotation(child)?);
                index += 1;
            } else {
                break;
            }
        }
        let property_node = node.children.get(index)?;
        if property_node.local != "AnnotationProperty" || !property_node.is_owl() {
            self.parse_error(
                property_node,
                format!(
                    "注解的注解属性必须是 <AnnotationProperty>，实际是 <{}>",
                    property_node.local
                ),
            );
            return None;
        }
        let property = self.iri_attr(property_node, "注解属性")?;
        let value_node = node.children.get(index + 1)?;
        if node.children.len() != index + 2 {
            self.parse_error(node, "注解需要恰好 1 个取值子元素");
            return None;
        }
        let value = self.annotation_value(value_node)?;
        Some(Annotation {
            property,
            value,
            annotations: nested,
        })
    }

    fn annotation_value(&mut self, node: &Node) -> Option<AnnotationValue> {
        if !node.is_owl() {
            self.unsupported(
                node,
                format!("元素 <{}> 不是 OWL 2 名字空间里的注解取值", node.local),
                "只支持 <IRI> / <AbbreviatedIRI> / <Literal> / <AnonymousIndividual>",
            );
            return None;
        }
        match node.local.as_str() {
            "IRI" | "AbbreviatedIRI" => Some(AnnotationValue::Iri(self.iri_operand(node, "IRI")?)),
            "Literal" => Some(AnnotationValue::Literal(self.literal(node)?)),
            "AnonymousIndividual" => {
                let id = node.attr("nodeID")?;
                Some(AnnotationValue::AnonymousIndividual(id.to_string()))
            }
            other => {
                self.unsupported(
                    node,
                    format!("注解取值元素 <{other}> 不在 OWL/XML 的取值形态里"),
                    "只支持 <IRI> / <AbbreviatedIRI> / <Literal> / <AnonymousIndividual>",
                );
                None
            }
        }
    }

    fn entity(&mut self, node: &Node) -> Option<Entity> {
        let iri = self.iri_attr(node, "实体")?;
        match node.local.as_str() {
            "Class" => Some(Entity::Class(iri)),
            "ObjectProperty" => Some(Entity::ObjectProperty(iri)),
            "DataProperty" => Some(Entity::DataProperty(iri)),
            "AnnotationProperty" => Some(Entity::AnnotationProperty(iri)),
            "NamedIndividual" => Some(Entity::NamedIndividual(iri)),
            "Datatype" => Some(Entity::Datatype(iri)),
            other => {
                self.unsupported(
                    node,
                    format!("元素 <{other}> 不是声明公理里允许的实体种类"),
                    "实体的六种元素：Class / ObjectProperty / DataProperty / AnnotationProperty / NamedIndividual / Datatype",
                );
                None
            }
        }
    }

    fn property_expression(&mut self, node: &Node) -> Option<PropertyExpression> {
        if !node.is_owl() {
            self.unsupported(
                node,
                format!(
                    "元素 <{}> 不是 OWL 2 名字空间里的对象属性表达式",
                    node.local
                ),
                "只支持 <ObjectProperty IRI=\"…\"/> 与 <ObjectInverseOf>",
            );
            return None;
        }
        match node.local.as_str() {
            "ObjectProperty" => Some(PropertyExpression::ObjectProperty(
                self.iri_attr(node, "对象属性")?,
            )),
            "ObjectInverseOf" => {
                self.expect_children(node, 1)?;
                let inner = &node.children[0];
                if inner.local != "ObjectProperty" {
                    self.parse_error(
                        inner,
                        format!(
                            "<ObjectInverseOf> 的子元素必须是 <ObjectProperty>，实际是 <{}>",
                            inner.local
                        ),
                    );
                    return None;
                }
                Some(PropertyExpression::ObjectInverseOf(
                    self.iri_attr(inner, "对象属性")?,
                ))
            }
            other => {
                self.unsupported(
                    node,
                    format!("元素 <{other}> 不是对象属性表达式（ObjectPropertyExpression）"),
                    "只支持 <ObjectProperty IRI=\"…\"/> 与 <ObjectInverseOf>",
                );
                None
            }
        }
    }

    fn data_property(&mut self, node: &Node) -> Option<DataPropertyExpression> {
        if !node.is_owl() || node.local != "DataProperty" {
            self.unsupported(
                node,
                format!(
                    "元素 <{}> 不是数据属性表达式（DataPropertyExpression）",
                    node.local
                ),
                "数据属性只有 <DataProperty IRI=\"…\"/>（OWL 2 的数据属性没有逆）",
            );
            return None;
        }
        self.iri_attr(node, "数据属性")
    }

    fn individual(&mut self, node: &Node) -> Option<Iri> {
        if !node.is_owl() {
            self.unsupported(
                node,
                format!("元素 <{}> 不是 OWL 2 名字空间里的个体", node.local),
                "只支持 <NamedIndividual IRI=\"…\"/>",
            );
            return None;
        }
        match node.local.as_str() {
            "NamedIndividual" => self.iri_attr(node, "个体"),
            "AnonymousIndividual" => {
                self.unsupported(
                    node,
                    "匿名个体（AnonymousIndividual）不在结构模型的个体位置（模型的断言与 ObjectOneOf 只存命名个体 IRI）",
                    "把匿名个体换成命名个体（给一个 IRI）",
                );
                None
            }
            other => {
                self.unsupported(
                    node,
                    format!("元素 <{other}> 不是个体（Individual）"),
                    "只支持 <NamedIndividual IRI=\"…\"/>",
                );
                None
            }
        }
    }

    fn cardinality(&mut self, node: &Node) -> Option<u32> {
        match node
            .attr("cardinality")
            .map(str::trim)
            .and_then(|raw| raw.parse::<u32>().ok())
        {
            Some(n) => Some(n),
            None => {
                self.parse_error(
                    node,
                    format!("元素 <{}> 需要非负整数属性 cardinality", node.local),
                );
                None
            }
        }
    }

    fn data_range(&mut self, node: &Node) -> Option<DataRange> {
        if !node.is_owl() {
            self.unsupported(
                node,
                format!("元素 <{}> 不是 OWL 2 名字空间里的数据范围", node.local),
                "数据范围：Datatype / DataIntersectionOf / DataUnionOf / DataComplementOf / DataOneOf / DatatypeRestriction",
            );
            return None;
        }
        match node.local.as_str() {
            "Datatype" => Some(DataRange::Datatype(self.iri_attr(node, "数据类型")?)),
            "DataIntersectionOf" | "DataUnionOf" => {
                self.at_least_children(node, 1)?;
                let mut items = Vec::with_capacity(node.children.len());
                for child in &node.children {
                    items.push(self.data_range(child)?);
                }
                if node.local == "DataIntersectionOf" {
                    Some(DataRange::DataIntersectionOf(items))
                } else {
                    Some(DataRange::DataUnionOf(items))
                }
            }
            "DataComplementOf" => {
                self.expect_children(node, 1)?;
                Some(DataRange::DataComplementOf(Box::new(
                    self.data_range(&node.children[0])?,
                )))
            }
            "DataOneOf" => {
                self.at_least_children(node, 1)?;
                let mut literals = Vec::with_capacity(node.children.len());
                for child in &node.children {
                    if !child.is_owl() || child.local != "Literal" {
                        self.parse_error(
                            child,
                            format!(
                                "<DataOneOf> 的子元素必须是 <Literal>，实际是 <{}>",
                                child.local
                            ),
                        );
                        return None;
                    }
                    literals.push(self.literal(child)?);
                }
                Some(DataRange::DataOneOf(literals))
            }
            "DatatypeRestriction" => {
                self.at_least_children(node, 2)?;
                let head = &node.children[0];
                if head.local != "Datatype" {
                    self.parse_error(
                        head,
                        format!(
                            "<DatatypeRestriction> 的第一个子元素必须是 <Datatype>，实际是 <{}>",
                            head.local
                        ),
                    );
                    return None;
                }
                let datatype = self.iri_attr(head, "数据类型")?;
                let mut restrictions = Vec::with_capacity(node.children.len() - 1);
                for child in &node.children[1..] {
                    if child.local != "FacetRestriction" {
                        self.parse_error(
                            child,
                            format!(
                                "<DatatypeRestriction> 的子元素必须是 <FacetRestriction>，实际是 <{}>",
                                child.local
                            ),
                        );
                        return None;
                    }
                    self.expect_children(child, 1)?;
                    let facet = match child.attr("facet") {
                        Some(raw) => self.resolve_iri(raw, child, "facet")?,
                        None => {
                            self.parse_error(child, "元素 <FacetRestriction> 缺 facet 属性");
                            return None;
                        }
                    };
                    let value_node = &child.children[0];
                    if value_node.local != "Literal" {
                        self.parse_error(
                            value_node,
                            format!(
                                "<FacetRestriction> 的子元素必须是 <Literal>，实际是 <{}>",
                                value_node.local
                            ),
                        );
                        return None;
                    }
                    restrictions.push(FacetRestriction {
                        facet,
                        value: self.literal(value_node)?,
                    });
                }
                Some(DataRange::DatatypeRestriction {
                    datatype,
                    restrictions,
                })
            }
            other => {
                self.unsupported(
                    node,
                    format!("数据范围元素 <{other}> 不在模型的 6 个数据范围变体里"),
                    "数据范围：Datatype / DataIntersectionOf / DataUnionOf / DataComplementOf / DataOneOf / DatatypeRestriction",
                );
                None
            }
        }
    }

    fn class_expression(&mut self, node: &Node) -> Option<ClassExpression> {
        if !node.is_owl() {
            self.unsupported(
                node,
                format!("元素 <{}> 不是 OWL 2 名字空间里的类表达式", node.local),
                "类表达式见 02 §19.2（18 个变体）",
            );
            return None;
        }
        match node.local.as_str() {
            "Class" => Some(ClassExpression::Atomic(self.iri_attr(node, "类")?)),
            "ObjectIntersectionOf" | "ObjectUnionOf" => {
                self.at_least_children(node, 1)?;
                let mut items = Vec::with_capacity(node.children.len());
                for child in &node.children {
                    items.push(self.class_expression(child)?);
                }
                if node.local == "ObjectIntersectionOf" {
                    Some(ClassExpression::ObjectIntersectionOf(items))
                } else {
                    Some(ClassExpression::ObjectUnionOf(items))
                }
            }
            "ObjectComplementOf" => {
                self.expect_children(node, 1)?;
                Some(ClassExpression::ObjectComplementOf(Box::new(
                    self.class_expression(&node.children[0])?,
                )))
            }
            "ObjectSomeValuesFrom" | "ObjectAllValuesFrom" => {
                self.expect_children(node, 2)?;
                let property = self.property_expression(&node.children[0])?;
                let filler = Box::new(self.class_expression(&node.children[1])?);
                if node.local == "ObjectSomeValuesFrom" {
                    Some(ClassExpression::ObjectSomeValuesFrom(property, filler))
                } else {
                    Some(ClassExpression::ObjectAllValuesFrom(property, filler))
                }
            }
            "ObjectHasValue" => {
                self.expect_children(node, 2)?;
                let property = self.property_expression(&node.children[0])?;
                let individual = self.individual(&node.children[1])?;
                Some(ClassExpression::ObjectHasValue(property, individual))
            }
            "ObjectHasSelf" => {
                self.expect_children(node, 1)?;
                Some(ClassExpression::ObjectHasSelf(
                    self.property_expression(&node.children[0])?,
                ))
            }
            "ObjectOneOf" => {
                self.at_least_children(node, 1)?;
                let mut individuals = Vec::with_capacity(node.children.len());
                for child in &node.children {
                    individuals.push(self.individual(child)?);
                }
                Some(ClassExpression::ObjectOneOf(individuals))
            }
            "ObjectMinCardinality" | "ObjectMaxCardinality" | "ObjectExactCardinality" => {
                if !(1..=2).contains(&node.children.len()) {
                    self.parse_error(
                        node,
                        format!(
                            "元素 <{}> 需要 1 个属性子元素（可再带 1 个填空），实际 {} 个",
                            node.local,
                            node.children.len()
                        ),
                    );
                    return None;
                }
                let n = self.cardinality(node)?;
                let property = self.property_expression(&node.children[0])?;
                let filler = match node.children.get(1) {
                    Some(child) => Some(Box::new(self.class_expression(child)?)),
                    None => None,
                };
                Some(match node.local.as_str() {
                    "ObjectMinCardinality" => ClassExpression::ObjectMinCardinality {
                        n,
                        property,
                        filler,
                    },
                    "ObjectMaxCardinality" => ClassExpression::ObjectMaxCardinality {
                        n,
                        property,
                        filler,
                    },
                    _ => ClassExpression::ObjectExactCardinality {
                        n,
                        property,
                        filler,
                    },
                })
            }
            "DataSomeValuesFrom" | "DataAllValuesFrom" => {
                if node.children.len() < 2 {
                    self.parse_error(
                        node,
                        format!(
                            "元素 <{}> 至少需要 2 个子元素（数据属性 + 数据范围），实际 {} 个",
                            node.local,
                            node.children.len()
                        ),
                    );
                    return None;
                }
                if node.children.len() > 2 {
                    self.unsupported(
                        node,
                        format!(
                            "多元 <{}>（{} 个操作数）不在结构模型内",
                            node.local,
                            node.children.len() - 1
                        ),
                        "模型的 DataSomeValuesFrom/DataAllValuesFrom 只存单个数据属性；拆成多条公理",
                    );
                    return None;
                }
                let property = self.data_property(&node.children[0])?;
                let range = self.data_range(&node.children[1])?;
                if node.local == "DataSomeValuesFrom" {
                    Some(ClassExpression::DataSomeValuesFrom(property, range))
                } else {
                    Some(ClassExpression::DataAllValuesFrom(property, range))
                }
            }
            "DataHasValue" => {
                self.expect_children(node, 2)?;
                let property = self.data_property(&node.children[0])?;
                let value_node = &node.children[1];
                if value_node.local != "Literal" {
                    self.parse_error(
                        value_node,
                        format!(
                            "<DataHasValue> 的第二个子元素必须是 <Literal>，实际是 <{}>",
                            value_node.local
                        ),
                    );
                    return None;
                }
                Some(ClassExpression::DataHasValue(
                    property,
                    self.literal(value_node)?,
                ))
            }
            "DataMinCardinality" | "DataMaxCardinality" | "DataExactCardinality" => {
                if !(1..=2).contains(&node.children.len()) {
                    self.parse_error(
                        node,
                        format!(
                            "元素 <{}> 需要 1 个数据属性子元素（可再带 1 个数据范围），实际 {} 个",
                            node.local,
                            node.children.len()
                        ),
                    );
                    return None;
                }
                let n = self.cardinality(node)?;
                let property = self.data_property(&node.children[0])?;
                let filler = match node.children.get(1) {
                    Some(child) => Some(Box::new(self.data_range(child)?)),
                    None => None,
                };
                Some(match node.local.as_str() {
                    "DataMinCardinality" => ClassExpression::DataMinCardinality {
                        n,
                        property,
                        filler,
                    },
                    "DataMaxCardinality" => ClassExpression::DataMaxCardinality {
                        n,
                        property,
                        filler,
                    },
                    _ => ClassExpression::DataExactCardinality {
                        n,
                        property,
                        filler,
                    },
                })
            }
            other => {
                self.unsupported(
                    node,
                    format!("类表达式元素 <{other}> 不在模型的 18 个类表达式变体里"),
                    "类表达式见 02 §19.2；读不动的元素不会静默丢（R3）",
                );
                None
            }
        }
    }

    fn axiom(&mut self, node: &Node) -> Option<Axiom> {
        // 公理级注解：`<SubClassOf><Annotation>…</Annotation><Class/><Class/></SubClassOf>`
        let mut annotations: Vec<Annotation> = Vec::new();
        let mut operands: Vec<&Node> = Vec::new();
        for child in &node.children {
            if operands.is_empty() && child.local == "Annotation" && child.is_owl() {
                annotations.push(self.annotation(child)?);
            } else {
                operands.push(child);
            }
        }
        let kind = self.axiom_kind(&node.local, &operands, node)?;
        Some(Axiom { annotations, kind })
    }

    fn axiom_kind(&mut self, local: &str, operands: &[&Node], node: &Node) -> Option<AxiomKind> {
        let class_expressions = |this: &mut Self, count: usize| -> Option<Vec<ClassExpression>> {
            this.expect_operands(node, count, operands.len())?;
            let mut items = Vec::with_capacity(count);
            for child in operands {
                items.push(this.class_expression(child)?);
            }
            Some(items)
        };
        match local {
            "Declaration" => {
                self.expect_operands(node, 1, operands.len())?;
                Some(AxiomKind::Declaration(self.entity(operands[0])?))
            }
            "SubClassOf" => {
                let items = class_expressions(self, 2)?;
                Some(AxiomKind::SubClassOf(items[0].clone(), items[1].clone()))
            }
            "EquivalentClasses" => {
                self.at_least_operands(node, 2, operands.len())?;
                let items = class_expressions(self, operands.len())?;
                Some(AxiomKind::EquivalentClasses(items))
            }
            "DisjointClasses" => {
                self.at_least_operands(node, 2, operands.len())?;
                let items = class_expressions(self, operands.len())?;
                Some(AxiomKind::DisjointClasses(items))
            }
            "DisjointUnion" => {
                self.at_least_operands(node, 3, operands.len())?;
                let head = operands[0];
                if head.local != "Class" {
                    self.parse_error(
                        head,
                        format!(
                            "<DisjointUnion> 的第一个子元素必须是 <Class>，实际是 <{}>",
                            head.local
                        ),
                    );
                    return None;
                }
                let class = self.iri_attr(head, "类")?;
                let mut items = Vec::with_capacity(operands.len() - 1);
                for child in &operands[1..] {
                    items.push(self.class_expression(child)?);
                }
                Some(AxiomKind::DisjointUnion(class, items))
            }
            "SubObjectPropertyOf" => {
                self.expect_operands(node, 2, operands.len())?;
                let (chain, sup_node) = if operands[0].local == "ObjectPropertyChain" {
                    let chain_node = operands[0];
                    self.at_least_children(chain_node, 1)?;
                    let mut chain = Vec::with_capacity(chain_node.children.len());
                    for child in &chain_node.children {
                        chain.push(self.property_expression(child)?);
                    }
                    (chain, operands[1])
                } else {
                    (vec![self.property_expression(operands[0])?], operands[1])
                };
                let sup = self.property_expression(sup_node)?;
                Some(AxiomKind::SubObjectPropertyOf(chain, sup))
            }
            "EquivalentObjectProperties" | "DisjointObjectProperties" => {
                self.at_least_operands(node, 2, operands.len())?;
                let mut items = Vec::with_capacity(operands.len());
                for child in operands {
                    items.push(self.property_expression(child)?);
                }
                if local == "EquivalentObjectProperties" {
                    Some(AxiomKind::EquivalentObjectProperties(items))
                } else {
                    Some(AxiomKind::DisjointObjectProperties(items))
                }
            }
            "InverseObjectProperties" => {
                self.expect_operands(node, 2, operands.len())?;
                Some(AxiomKind::InverseObjectProperties(
                    self.property_expression(operands[0])?,
                    self.property_expression(operands[1])?,
                ))
            }
            "ObjectPropertyDomain" | "ObjectPropertyRange" => {
                self.expect_operands(node, 2, operands.len())?;
                let property = self.property_expression(operands[0])?;
                let class = self.class_expression(operands[1])?;
                if local == "ObjectPropertyDomain" {
                    Some(AxiomKind::ObjectPropertyDomain(property, class))
                } else {
                    Some(AxiomKind::ObjectPropertyRange(property, class))
                }
            }
            "FunctionalObjectProperty"
            | "InverseFunctionalObjectProperty"
            | "ReflexiveObjectProperty"
            | "IrreflexiveObjectProperty"
            | "SymmetricObjectProperty"
            | "AsymmetricObjectProperty"
            | "TransitiveObjectProperty" => {
                self.expect_operands(node, 1, operands.len())?;
                let property = self.property_expression(operands[0])?;
                Some(match local {
                    "FunctionalObjectProperty" => AxiomKind::FunctionalObjectProperty(property),
                    "InverseFunctionalObjectProperty" => {
                        AxiomKind::InverseFunctionalObjectProperty(property)
                    }
                    "ReflexiveObjectProperty" => AxiomKind::ReflexiveObjectProperty(property),
                    "IrreflexiveObjectProperty" => AxiomKind::IrreflexiveObjectProperty(property),
                    "SymmetricObjectProperty" => AxiomKind::SymmetricObjectProperty(property),
                    "AsymmetricObjectProperty" => AxiomKind::AsymmetricObjectProperty(property),
                    _ => AxiomKind::TransitiveObjectProperty(property),
                })
            }
            "SubDataPropertyOf" => {
                self.expect_operands(node, 2, operands.len())?;
                Some(AxiomKind::SubDataPropertyOf(
                    self.data_property(operands[0])?,
                    self.data_property(operands[1])?,
                ))
            }
            "EquivalentDataProperties" | "DisjointDataProperties" => {
                self.at_least_operands(node, 2, operands.len())?;
                let mut items = Vec::with_capacity(operands.len());
                for child in operands {
                    items.push(self.data_property(child)?);
                }
                if local == "EquivalentDataProperties" {
                    Some(AxiomKind::EquivalentDataProperties(items))
                } else {
                    Some(AxiomKind::DisjointDataProperties(items))
                }
            }
            "DataPropertyDomain" => {
                self.expect_operands(node, 2, operands.len())?;
                Some(AxiomKind::DataPropertyDomain(
                    self.data_property(operands[0])?,
                    self.class_expression(operands[1])?,
                ))
            }
            "DataPropertyRange" => {
                self.expect_operands(node, 2, operands.len())?;
                Some(AxiomKind::DataPropertyRange(
                    self.data_property(operands[0])?,
                    self.data_range(operands[1])?,
                ))
            }
            "FunctionalDataProperty" => {
                self.expect_operands(node, 1, operands.len())?;
                Some(AxiomKind::FunctionalDataProperty(
                    self.data_property(operands[0])?,
                ))
            }
            "DatatypeDefinition" => {
                self.expect_operands(node, 2, operands.len())?;
                let head = operands[0];
                if head.local != "Datatype" {
                    self.parse_error(
                        head,
                        format!(
                            "<DatatypeDefinition> 的第一个子元素必须是 <Datatype>，实际是 <{}>",
                            head.local
                        ),
                    );
                    return None;
                }
                let datatype = self.iri_attr(head, "数据类型")?;
                Some(AxiomKind::DatatypeDefinition(
                    datatype,
                    self.data_range(operands[1])?,
                ))
            }
            "HasKey" => {
                self.at_least_operands(node, 1, operands.len())?;
                let class = self.class_expression(operands[0])?;
                let mut object_properties = Vec::new();
                let mut data_properties = Vec::new();
                for child in &operands[1..] {
                    match child.local.as_str() {
                        "DataProperty" => data_properties.push(self.data_property(child)?),
                        "ObjectProperty" | "ObjectInverseOf" if data_properties.is_empty() => {
                            object_properties.push(self.property_expression(child)?)
                        }
                        _ => {
                            self.parse_error(
                                child,
                                format!(
                                    "<HasKey> 的子元素必须是 ObjectPropertyExpression* 接 DataPropertyExpression*，实际遇到 <{}>",
                                    child.local
                                ),
                            );
                            return None;
                        }
                    }
                }
                Some(AxiomKind::HasKey(class, object_properties, data_properties))
            }
            "ClassAssertion" => {
                self.expect_operands(node, 2, operands.len())?;
                Some(AxiomKind::ClassAssertion(
                    self.class_expression(operands[0])?,
                    self.individual(operands[1])?,
                ))
            }
            "ObjectPropertyAssertion" | "NegativeObjectPropertyAssertion" => {
                self.expect_operands(node, 3, operands.len())?;
                let property = self.property_expression(operands[0])?;
                let subject = self.individual(operands[1])?;
                let object = self.individual(operands[2])?;
                if local == "ObjectPropertyAssertion" {
                    Some(AxiomKind::ObjectPropertyAssertion(
                        property, subject, object,
                    ))
                } else {
                    Some(AxiomKind::NegativeObjectPropertyAssertion(
                        property, subject, object,
                    ))
                }
            }
            "DataPropertyAssertion" | "NegativeDataPropertyAssertion" => {
                self.expect_operands(node, 3, operands.len())?;
                let property = self.data_property(operands[0])?;
                let subject = self.individual(operands[1])?;
                let value_node = operands[2];
                if value_node.local != "Literal" {
                    self.parse_error(
                        value_node,
                        format!(
                            "<{local}> 的第三个子元素必须是 <Literal>，实际是 <{}>",
                            value_node.local
                        ),
                    );
                    return None;
                }
                let value = self.literal(value_node)?;
                if local == "DataPropertyAssertion" {
                    Some(AxiomKind::DataPropertyAssertion(property, subject, value))
                } else {
                    Some(AxiomKind::NegativeDataPropertyAssertion(
                        property, subject, value,
                    ))
                }
            }
            "SameIndividual" | "DifferentIndividuals" => {
                self.at_least_operands(node, 2, operands.len())?;
                let mut items = Vec::with_capacity(operands.len());
                for child in operands {
                    items.push(self.individual(child)?);
                }
                if local == "SameIndividual" {
                    Some(AxiomKind::SameIndividual(items))
                } else {
                    Some(AxiomKind::DifferentIndividuals(items))
                }
            }
            "AnnotationAssertion" => {
                self.expect_operands(node, 3, operands.len())?;
                let property_node = operands[0];
                if property_node.local != "AnnotationProperty" {
                    self.parse_error(
                        property_node,
                        format!(
                            "<AnnotationAssertion> 的第一个子元素必须是 <AnnotationProperty>，实际是 <{}>",
                            property_node.local
                        ),
                    );
                    return None;
                }
                let property = self.iri_attr(property_node, "注解属性")?;
                let subject_node = operands[1];
                let subject = match subject_node.local.as_str() {
                    "IRI" | "AbbreviatedIRI" => {
                        AnnotationSubject::Iri(self.iri_operand(subject_node, "IRI")?)
                    }
                    "AnonymousIndividual" => AnnotationSubject::AnonymousIndividual(
                        subject_node.attr("nodeID")?.to_string(),
                    ),
                    other => {
                        self.unsupported(
                            subject_node,
                            format!("注解主语元素 <{other}> 不在 OWL/XML 的主语形态里"),
                            "只支持 <IRI> / <AbbreviatedIRI> / <AnonymousIndividual>",
                        );
                        return None;
                    }
                };
                let value = self.annotation_value(operands[2])?;
                Some(AxiomKind::AnnotationAssertion(property, subject, value))
            }
            other => {
                self.unsupported(
                    node,
                    format!("公理元素 <{other}> 不在模型的 34 个公理变体里"),
                    "OWL/XML 是 1:1 编码：模型没有的结构不静默丢（R3），要么补模型、要么改文档",
                );
                None
            }
        }
    }

    fn document(&mut self, root: &Node) -> Option<Ontology> {
        if !root.is_owl() || root.local != "Ontology" {
            self.unsupported(
                root,
                format!(
                    "根元素必须是 OWL 2 名字空间里的 <Ontology>，实际是 <{}>（名字空间 `{}`）",
                    root.local,
                    if root.ns.is_empty() {
                        "（无）"
                    } else {
                        &root.ns
                    }
                ),
                "加 xmlns=\"http://www.w3.org/2002/07/owl#\"（Protégé 的 .owx 默认就有）",
            );
            return None;
        }

        // 前缀声明是文档级的：先收集，再解析其余（顺序无关）。
        for child in &root.children {
            if child.is_owl() && child.local == "Prefix" {
                let (Some(name), Some(base)) = (child.attr("name"), child.attr("IRI")) else {
                    self.parse_error(child, "元素 <Prefix> 需要 name 与 IRI 两个属性");
                    return None;
                };
                self.prefixes.insert(name.to_string(), base.to_string());
            }
        }

        let iri = match root.attr("ontologyIRI") {
            Some(raw) => {
                let raw = raw.to_string();
                self.resolve_iri(&raw, root, "本体 IRI")?
            }
            None => {
                self.parse_error(
                    root,
                    "匿名本体（<Ontology> 缺 ontologyIRI 属性）不在 02 §19.2 的结构模型内",
                );
                return None;
            }
        };
        let version_iri = match root.attr("versionIRI") {
            Some(raw) => {
                let raw = raw.to_string();
                Some(self.resolve_iri(&raw, root, "版本 IRI")?)
            }
            None => None,
        };

        let mut ontology = Ontology {
            iri,
            version_iri,
            imports: Vec::new(),
            annotations: Vec::new(),
            axioms: Vec::new(),
        };

        for child in &root.children {
            if child.is_owl() && child.local == "Prefix" {
                continue;
            }
            if child.is_owl() && child.local == "Import" {
                let import = self.iri_operand(child, "Import IRI")?;
                ontology.imports.push(import);
                continue;
            }
            if !child.is_owl() {
                self.unsupported(
                    child,
                    format!("元素 <{}> 不在 OWL 2 名字空间 `{OWL_NS}` 里", child.local),
                    "OWL/XML 的结构元素必须在 OWL 2 名字空间（xmlns=\"…owl#\"）",
                );
                return None;
            }
            if child.local == "Annotation" {
                ontology.annotations.push(self.annotation(child)?);
                continue;
            }
            ontology.axioms.push(self.axiom(child)?);
        }

        if !self.diags.is_empty() {
            return None;
        }
        // 读出即规范化（R4）：与 `read_functional` 同口径。
        ontology.canonicalize();
        Some(ontology)
    }
}

/// 读 OWL/XML 文档。失败时返回**非空**诊断列表（R3：不静默丢）。
pub fn read_owlxml(src: &str, file: &str) -> Result<Ontology, Vec<Diagnostic>> {
    let mut parser = Parser::new(src, file);
    let mut diags: Vec<Diagnostic> = Vec::new();
    let root = parser.parse_document(&mut diags);
    if !diags.is_empty() {
        dedup_diags(&mut diags);
        return Err(diags);
    }
    let Some(root) = root else {
        return Err(vec![diag(codes::PARSE_001, "OWL/XML 读入失败：文档为空")
            .with_span(SourceSpan::new(file, 1, 1))]);
    };
    let mut reader = Reader::new(file);
    let ontology = reader.document(&root);
    if !reader.diags.is_empty() {
        let mut diags = reader.diags;
        dedup_diags(&mut diags);
        return Err(diags);
    }
    match ontology {
        Some(ontology) => Ok(ontology),
        None => Err(vec![
            diag(codes::PARSE_001, "OWL/XML 读入失败").with_span(SourceSpan::new(file, 1, 1))
        ]),
    }
}

/// 读入失败时的主诊断（与 `syntax::primary_error` 同口径）。
pub fn primary_error(diags: &[Diagnostic]) -> OntoError {
    crate::syntax::primary_error(diags)
}

// ---------------------------------------------------------------------------
// 模型 → OWL/XML
// ---------------------------------------------------------------------------

/// 一棵待序列化的 XML 树（元素名一律 `&'static str` 且不带前缀：默认名字空间是 OWL）。
struct X {
    name: &'static str,
    attrs: Vec<(&'static str, String)>,
    text: Option<String>,
    children: Vec<X>,
}

fn el(name: &'static str) -> X {
    X {
        name,
        attrs: Vec::new(),
        text: None,
        children: Vec::new(),
    }
}

fn el_children(name: &'static str, children: Vec<X>) -> X {
    X {
        name,
        attrs: Vec::new(),
        text: None,
        children,
    }
}

fn check_xml_chars(text: &str, subject: &str, diags: &mut Vec<Diagnostic>) {
    if let Some(bad) = text.chars().find(|c| !crate::turtle::is_xml_char(*c)) {
        diags.push(export_error(
            subject,
            format!("文本里含 XML 1.0 不允许的字符 U+{:04X}", bad as u32),
            "去掉控制字符（XML 1.0 只允许 \\t \\n \\r 与 U+0020 以上）",
        ));
    }
}

fn iri_node(name: &'static str, iri: &str, diags: &mut Vec<Diagnostic>) -> X {
    if !is_writable_iri(iri) {
        diags.push(export_error(
            iri,
            format!("IRI <{iri}> 写不出 OWL/XML"),
            "给绝对 IRI（含 ':'，不含空白/尖括号/引号/大括号/竖线）",
        ));
    }
    check_xml_chars(iri, iri, diags);
    X {
        name,
        attrs: vec![("IRI", iri.to_string())],
        text: None,
        children: Vec::new(),
    }
}

fn literal_node(literal: &Literal, diags: &mut Vec<Diagnostic>) -> X {
    if !literal.is_well_formed() {
        diags.push(export_error(
            literal.key(),
            "字面量同时带 datatype 与 language，写出来不是合法 OWL 2",
            "去掉其中一个（xsd:string 用省略 datatype 表达）",
        ));
    }
    let mut attrs: Vec<(&'static str, String)> = Vec::new();
    if let Some(tag) = &literal.language {
        attrs.push(("xml:lang", tag.clone()));
    } else if let Some(datatype) = &literal.datatype {
        if !is_writable_iri(datatype) {
            diags.push(export_error(
                datatype,
                format!("字面量的数据类型 IRI <{datatype}> 写不出来"),
                "给绝对 IRI",
            ));
        }
        attrs.push(("datatypeIRI", datatype.clone()));
    }
    check_xml_chars(&literal.lexical, &literal.key(), diags);
    X {
        name: "Literal",
        attrs,
        text: Some(literal.lexical.clone()),
        children: Vec::new(),
    }
}

fn property_expression_node(property: &PropertyExpression, diags: &mut Vec<Diagnostic>) -> X {
    match property {
        PropertyExpression::ObjectProperty(iri) => iri_node("ObjectProperty", iri, diags),
        PropertyExpression::ObjectInverseOf(iri) => el_children(
            "ObjectInverseOf",
            vec![iri_node("ObjectProperty", iri, diags)],
        ),
    }
}

fn individual_node(iri: &str, diags: &mut Vec<Diagnostic>) -> X {
    iri_node("NamedIndividual", iri, diags)
}

fn data_range_node(range: &DataRange, diags: &mut Vec<Diagnostic>) -> X {
    match range {
        DataRange::Datatype(iri) => iri_node("Datatype", iri, diags),
        DataRange::DataIntersectionOf(items) => el_children(
            "DataIntersectionOf",
            items
                .iter()
                .map(|item| data_range_node(item, diags))
                .collect(),
        ),
        DataRange::DataUnionOf(items) => el_children(
            "DataUnionOf",
            items
                .iter()
                .map(|item| data_range_node(item, diags))
                .collect(),
        ),
        DataRange::DataComplementOf(inner) => {
            el_children("DataComplementOf", vec![data_range_node(inner, diags)])
        }
        DataRange::DataOneOf(literals) => el_children(
            "DataOneOf",
            literals
                .iter()
                .map(|literal| literal_node(literal, diags))
                .collect(),
        ),
        DataRange::DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            if restrictions.is_empty() {
                diags.push(export_error(
                    "DatatypeRestriction",
                    "DatatypeRestriction 至少需要 1 个 facet 限制",
                    "去掉它，直接写数据类型 IRI",
                ));
            }
            let mut children = vec![iri_node("Datatype", datatype, diags)];
            for restriction in restrictions {
                let facet = if is_writable_iri(&restriction.facet) {
                    restriction.facet.clone()
                } else {
                    diags.push(export_error(
                        &restriction.facet,
                        format!("facet IRI <{}> 写不出来", restriction.facet),
                        "给绝对 IRI",
                    ));
                    restriction.facet.clone()
                };
                let mut node = el_children(
                    "FacetRestriction",
                    vec![literal_node(&restriction.value, diags)],
                );
                node.attrs.push(("facet", facet));
                children.push(node);
            }
            el_children("DatatypeRestriction", children)
        }
    }
}

fn class_expression_node(expr: &ClassExpression, diags: &mut Vec<Diagnostic>) -> X {
    match expr {
        ClassExpression::Atomic(iri) => iri_node("Class", iri, diags),
        ClassExpression::ObjectIntersectionOf(items) => el_children(
            "ObjectIntersectionOf",
            items
                .iter()
                .map(|item| class_expression_node(item, diags))
                .collect(),
        ),
        ClassExpression::ObjectUnionOf(items) => el_children(
            "ObjectUnionOf",
            items
                .iter()
                .map(|item| class_expression_node(item, diags))
                .collect(),
        ),
        ClassExpression::ObjectComplementOf(inner) => el_children(
            "ObjectComplementOf",
            vec![class_expression_node(inner, diags)],
        ),
        ClassExpression::ObjectSomeValuesFrom(property, filler) => el_children(
            "ObjectSomeValuesFrom",
            vec![
                property_expression_node(property, diags),
                class_expression_node(filler, diags),
            ],
        ),
        ClassExpression::ObjectAllValuesFrom(property, filler) => el_children(
            "ObjectAllValuesFrom",
            vec![
                property_expression_node(property, diags),
                class_expression_node(filler, diags),
            ],
        ),
        ClassExpression::ObjectMinCardinality {
            n,
            property,
            filler,
        } => cardinality_node(
            "ObjectMinCardinality",
            *n,
            property,
            filler.as_deref(),
            diags,
        ),
        ClassExpression::ObjectMaxCardinality {
            n,
            property,
            filler,
        } => cardinality_node(
            "ObjectMaxCardinality",
            *n,
            property,
            filler.as_deref(),
            diags,
        ),
        ClassExpression::ObjectExactCardinality {
            n,
            property,
            filler,
        } => cardinality_node(
            "ObjectExactCardinality",
            *n,
            property,
            filler.as_deref(),
            diags,
        ),
        ClassExpression::ObjectHasValue(property, iri) => el_children(
            "ObjectHasValue",
            vec![
                property_expression_node(property, diags),
                individual_node(iri, diags),
            ],
        ),
        ClassExpression::ObjectOneOf(individuals) => {
            if individuals.is_empty() {
                diags.push(export_error(
                    "ObjectOneOf",
                    "ObjectOneOf 至少需要 1 个个体",
                    "空枚举类没有 OWL 2 语义（要表达空类请用 owl:Nothing）",
                ));
            }
            el_children(
                "ObjectOneOf",
                individuals
                    .iter()
                    .map(|iri| individual_node(iri, diags))
                    .collect(),
            )
        }
        ClassExpression::ObjectHasSelf(property) => el_children(
            "ObjectHasSelf",
            vec![property_expression_node(property, diags)],
        ),
        ClassExpression::DataSomeValuesFrom(property, range) => el_children(
            "DataSomeValuesFrom",
            vec![
                iri_node("DataProperty", property, diags),
                data_range_node(range, diags),
            ],
        ),
        ClassExpression::DataAllValuesFrom(property, range) => el_children(
            "DataAllValuesFrom",
            vec![
                iri_node("DataProperty", property, diags),
                data_range_node(range, diags),
            ],
        ),
        ClassExpression::DataMinCardinality {
            n,
            property,
            filler,
        } => data_cardinality_node("DataMinCardinality", *n, property, filler.as_deref(), diags),
        ClassExpression::DataMaxCardinality {
            n,
            property,
            filler,
        } => data_cardinality_node("DataMaxCardinality", *n, property, filler.as_deref(), diags),
        ClassExpression::DataExactCardinality {
            n,
            property,
            filler,
        } => data_cardinality_node(
            "DataExactCardinality",
            *n,
            property,
            filler.as_deref(),
            diags,
        ),
        ClassExpression::DataHasValue(property, literal) => el_children(
            "DataHasValue",
            vec![
                iri_node("DataProperty", property, diags),
                literal_node(literal, diags),
            ],
        ),
    }
}

fn cardinality_node(
    name: &'static str,
    n: u32,
    property: &PropertyExpression,
    filler: Option<&ClassExpression>,
    diags: &mut Vec<Diagnostic>,
) -> X {
    let mut children = vec![property_expression_node(property, diags)];
    if let Some(filler) = filler {
        children.push(class_expression_node(filler, diags));
    }
    let mut node = el_children(name, children);
    node.attrs.push(("cardinality", n.to_string()));
    node
}

fn data_cardinality_node(
    name: &'static str,
    n: u32,
    property: &DataPropertyExpression,
    filler: Option<&DataRange>,
    diags: &mut Vec<Diagnostic>,
) -> X {
    let mut children = vec![iri_node("DataProperty", property, diags)];
    if let Some(filler) = filler {
        children.push(data_range_node(filler, diags));
    }
    let mut node = el_children(name, children);
    node.attrs.push(("cardinality", n.to_string()));
    node
}

fn annotation_node(annotation: &Annotation, diags: &mut Vec<Diagnostic>) -> X {
    let mut children: Vec<X> = annotation
        .annotations
        .iter()
        .map(|nested| annotation_node(nested, diags))
        .collect();
    children.push(iri_node("AnnotationProperty", &annotation.property, diags));
    children.push(match &annotation.value {
        AnnotationValue::Iri(iri) => {
            let mut node = el("IRI");
            check_xml_chars(iri, iri, diags);
            node.text = Some(iri.clone());
            node
        }
        AnnotationValue::Literal(literal) => literal_node(literal, diags),
        AnnotationValue::AnonymousIndividual(id) => anonymous_individual_node(id, diags),
    });
    el_children("Annotation", children)
}

fn anonymous_individual_node(id: &str, diags: &mut Vec<Diagnostic>) -> X {
    let mut node = el("AnonymousIndividual");
    check_xml_chars(id, id, diags);
    node.attrs.push(("nodeID", id.to_string()));
    node
}

fn iri_operand_node(iri: &str, diags: &mut Vec<Diagnostic>) -> X {
    let mut node = el("IRI");
    if !is_writable_iri(iri) {
        diags.push(export_error(
            iri,
            format!("IRI <{iri}> 写不出 OWL/XML"),
            "给绝对 IRI",
        ));
    }
    check_xml_chars(iri, iri, diags);
    node.text = Some(iri.to_string());
    node
}

fn axiom_node(axiom: &Axiom, diags: &mut Vec<Diagnostic>) -> X {
    let name = axiom.kind.tag();
    let mut children: Vec<X> = axiom
        .annotations
        .iter()
        .map(|annotation| annotation_node(annotation, diags))
        .collect();
    match &axiom.kind {
        AxiomKind::Declaration(entity) => {
            let element = match entity {
                Entity::Class(iri) => iri_node("Class", iri, diags),
                Entity::ObjectProperty(iri) => iri_node("ObjectProperty", iri, diags),
                Entity::DataProperty(iri) => iri_node("DataProperty", iri, diags),
                Entity::AnnotationProperty(iri) => iri_node("AnnotationProperty", iri, diags),
                Entity::NamedIndividual(iri) => iri_node("NamedIndividual", iri, diags),
                Entity::Datatype(iri) => iri_node("Datatype", iri, diags),
            };
            children.push(element);
        }
        AxiomKind::SubClassOf(sub, sup) => {
            children.push(class_expression_node(sub, diags));
            children.push(class_expression_node(sup, diags));
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    name,
                    format!("{name} 至少需要 2 个操作数，实际 {} 个", items.len()),
                    "只有一个成员的对称公理没有 OWL 2 语义",
                ));
            }
            for item in items {
                children.push(class_expression_node(item, diags));
            }
        }
        AxiomKind::DisjointUnion(class, items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    name,
                    format!(
                        "DisjointUnion 至少需要 2 个类表达式，实际 {} 个",
                        items.len()
                    ),
                    "只有一个成员的并集没有 OWL 2 语义",
                ));
            }
            children.push(iri_node("Class", class, diags));
            for item in items {
                children.push(class_expression_node(item, diags));
            }
        }
        AxiomKind::SubObjectPropertyOf(chain, sup) => {
            if chain.is_empty() {
                diags.push(export_error(
                    name,
                    "SubObjectPropertyOf 至少需要 1 个链成员",
                    "单属性形态存成长度为 1 的 Vec（见 model.rs）",
                ));
            } else if chain.len() == 1 {
                children.push(property_expression_node(&chain[0], diags));
            } else {
                children.push(el_children(
                    "ObjectPropertyChain",
                    chain
                        .iter()
                        .map(|item| property_expression_node(item, diags))
                        .collect(),
                ));
            }
            children.push(property_expression_node(sup, diags));
        }
        AxiomKind::EquivalentObjectProperties(items)
        | AxiomKind::DisjointObjectProperties(items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    name,
                    format!("{name} 至少需要 2 个操作数，实际 {} 个", items.len()),
                    "只有一个成员的对称公理没有 OWL 2 语义",
                ));
            }
            for item in items {
                children.push(property_expression_node(item, diags));
            }
        }
        AxiomKind::InverseObjectProperties(a, b) => {
            children.push(property_expression_node(a, diags));
            children.push(property_expression_node(b, diags));
        }
        AxiomKind::ObjectPropertyDomain(property, class)
        | AxiomKind::ObjectPropertyRange(property, class) => {
            children.push(property_expression_node(property, diags));
            children.push(class_expression_node(class, diags));
        }
        AxiomKind::FunctionalObjectProperty(property)
        | AxiomKind::InverseFunctionalObjectProperty(property)
        | AxiomKind::ReflexiveObjectProperty(property)
        | AxiomKind::IrreflexiveObjectProperty(property)
        | AxiomKind::SymmetricObjectProperty(property)
        | AxiomKind::AsymmetricObjectProperty(property)
        | AxiomKind::TransitiveObjectProperty(property) => {
            children.push(property_expression_node(property, diags));
        }
        AxiomKind::SubDataPropertyOf(sub, sup) => {
            children.push(iri_node("DataProperty", sub, diags));
            children.push(iri_node("DataProperty", sup, diags));
        }
        AxiomKind::EquivalentDataProperties(items) | AxiomKind::DisjointDataProperties(items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    name,
                    format!("{name} 至少需要 2 个操作数，实际 {} 个", items.len()),
                    "只有一个成员的对称公理没有 OWL 2 语义",
                ));
            }
            for item in items {
                children.push(iri_node("DataProperty", item, diags));
            }
        }
        AxiomKind::DataPropertyDomain(property, class) => {
            children.push(iri_node("DataProperty", property, diags));
            children.push(class_expression_node(class, diags));
        }
        AxiomKind::DataPropertyRange(property, range) => {
            children.push(iri_node("DataProperty", property, diags));
            children.push(data_range_node(range, diags));
        }
        AxiomKind::FunctionalDataProperty(property) => {
            children.push(iri_node("DataProperty", property, diags));
        }
        AxiomKind::DatatypeDefinition(datatype, range) => {
            children.push(iri_node("Datatype", datatype, diags));
            children.push(data_range_node(range, diags));
        }
        AxiomKind::HasKey(class, object_properties, data_properties) => {
            children.push(class_expression_node(class, diags));
            for property in object_properties {
                children.push(property_expression_node(property, diags));
            }
            for property in data_properties {
                children.push(iri_node("DataProperty", property, diags));
            }
        }
        AxiomKind::ClassAssertion(class, individual) => {
            children.push(class_expression_node(class, diags));
            children.push(individual_node(individual, diags));
        }
        AxiomKind::ObjectPropertyAssertion(property, subject, object)
        | AxiomKind::NegativeObjectPropertyAssertion(property, subject, object) => {
            children.push(property_expression_node(property, diags));
            children.push(individual_node(subject, diags));
            children.push(individual_node(object, diags));
        }
        AxiomKind::DataPropertyAssertion(property, subject, literal)
        | AxiomKind::NegativeDataPropertyAssertion(property, subject, literal) => {
            children.push(iri_node("DataProperty", property, diags));
            children.push(individual_node(subject, diags));
            children.push(literal_node(literal, diags));
        }
        AxiomKind::SameIndividual(items) | AxiomKind::DifferentIndividuals(items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    name,
                    format!("{name} 至少需要 2 个操作数，实际 {} 个", items.len()),
                    "只有一个成员的对称公理没有 OWL 2 语义",
                ));
            }
            for item in items {
                children.push(individual_node(item, diags));
            }
        }
        AxiomKind::AnnotationAssertion(property, subject, value) => {
            children.push(iri_node("AnnotationProperty", property, diags));
            children.push(match subject {
                AnnotationSubject::Iri(iri) => iri_operand_node(iri, diags),
                AnnotationSubject::AnonymousIndividual(id) => anonymous_individual_node(id, diags),
            });
            children.push(match value {
                AnnotationValue::Iri(iri) => iri_operand_node(iri, diags),
                AnnotationValue::Literal(literal) => literal_node(literal, diags),
                AnnotationValue::AnonymousIndividual(id) => anonymous_individual_node(id, diags),
            });
        }
    }
    el_children(name, children)
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            other => out.push(other),
        }
    }
    out
}

fn escape_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            other => out.push(other),
        }
    }
    out
}

fn serialize(node: &X, depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push('<');
    out.push_str(node.name);
    for (key, value) in &node.attrs {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        out.push_str(&escape_attr(value));
        out.push('"');
    }
    if node.children.is_empty() && node.text.is_none() {
        out.push_str("/>\n");
        return;
    }
    out.push('>');
    if let Some(text) = &node.text {
        out.push_str(&escape_text(text));
    }
    if node.children.is_empty() {
        out.push_str("</");
        out.push_str(node.name);
        out.push_str(">\n");
        return;
    }
    out.push('\n');
    for child in &node.children {
        serialize(child, depth + 1, out);
    }
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str("</");
    out.push_str(node.name);
    out.push_str(">\n");
}

/// 写 OWL/XML 到字符串。失败时返回非空诊断列表，且**不产生半份产物**。
pub fn write_owlxml_string(onto: &Ontology) -> Result<String, Vec<Diagnostic>> {
    let mut diags: Vec<Diagnostic> = Vec::new();

    let mut attrs: Vec<(&'static str, String)> = vec![("xmlns", OWL_NS.to_string())];
    if !is_writable_iri(&onto.iri) {
        diags.push(export_error(
            &onto.iri,
            format!("本体 IRI <{}> 写不出来", onto.iri),
            "给绝对 IRI（含 ':'，不含空白与尖括号）",
        ));
    }
    check_xml_chars(&onto.iri, &onto.iri, &mut diags);
    attrs.push(("ontologyIRI", onto.iri.clone()));
    if let Some(version_iri) = &onto.version_iri {
        if !is_writable_iri(version_iri) {
            diags.push(export_error(
                version_iri,
                format!("版本 IRI <{version_iri}> 写不出来"),
                "给绝对 IRI",
            ));
        }
        check_xml_chars(version_iri, version_iri, &mut diags);
        attrs.push(("versionIRI", version_iri.clone()));
    }

    let mut children: Vec<X> = Vec::new();

    let mut imports = onto.imports.clone();
    imports.sort();
    imports.dedup();
    for import in &imports {
        if !is_writable_iri(import) {
            diags.push(export_error(
                import,
                format!("Import IRI <{import}> 写不出来"),
                "给绝对 IRI",
            ));
        }
        check_xml_chars(import, import, &mut diags);
        let mut node = el("Import");
        node.text = Some(import.clone());
        children.push(node);
    }

    let mut annotations = onto.annotations.clone();
    annotations.sort_by_key(Annotation::key);
    for annotation in &annotations {
        children.push(annotation_node(annotation, &mut diags));
    }

    for axiom in onto.sorted_axioms() {
        children.push(axiom_node(&axiom, &mut diags));
    }

    if !diags.is_empty() {
        dedup_diags(&mut diags);
        return Err(diags);
    }

    let root = X {
        name: "Ontology",
        attrs,
        text: None,
        children,
    };
    let mut out = String::from("<?xml version=\"1.0\"?>\n");
    serialize(&root, 0, &mut out);
    Ok(out)
}

/// 写 OWL/XML 到 `out`；返回写入的字节数。
///
/// 校验失败时 `out` **一个字节都不被写**（先整体渲染进内存，见模板块的 R3 说明）。
pub fn write_owlxml(onto: &Ontology, out: &mut dyn Write) -> Result<usize, Vec<Diagnostic>> {
    let text = write_owlxml_string(onto)?;
    out.write_all(text.as_bytes())
        .map_err(|e| vec![diag(codes::IO_001, format!("写 OWL/XML 失败：{e}"))])?;
    Ok(text.len())
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AXIOM_KIND_COUNT, CLASS_EXPRESSION_VARIANT_COUNT};
    use crate::syntax;
    use crate::turtle::axiom_set_key;

    const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

    fn iri(text: &str) -> Iri {
        format!("urn:test:{text}")
    }

    fn ce(text: &str) -> ClassExpression {
        ClassExpression::Atomic(iri(text))
    }

    fn pe(text: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri(text))
    }

    fn dt_int() -> DataRange {
        DataRange::Datatype(format!("{XSD}integer"))
    }

    fn dt_str() -> DataRange {
        DataRange::Datatype(format!("{XSD}string"))
    }

    // ── 样本：模型全部变体各一份 ─────────────────────────────────────────

    /// 18 个类表达式变体各一份（顺序 = model.rs 的变体顺序）。
    fn all_class_expressions() -> Vec<ClassExpression> {
        vec![
            ce("A"),
            ClassExpression::ObjectIntersectionOf(vec![ce("B"), ce("C")]),
            ClassExpression::ObjectUnionOf(vec![ce("B"), ce("C")]),
            ClassExpression::ObjectComplementOf(Box::new(ce("B"))),
            ClassExpression::ObjectSomeValuesFrom(pe("p"), Box::new(ce("B"))),
            ClassExpression::ObjectAllValuesFrom(
                PropertyExpression::ObjectInverseOf(iri("p")),
                Box::new(ce("B")),
            ),
            ClassExpression::ObjectMinCardinality {
                n: 1,
                property: pe("p"),
                filler: None,
            },
            ClassExpression::ObjectMaxCardinality {
                n: 2,
                property: pe("p"),
                filler: Some(Box::new(ce("B"))),
            },
            ClassExpression::ObjectExactCardinality {
                n: 3,
                property: PropertyExpression::ObjectInverseOf(iri("p")),
                filler: Some(Box::new(ce("B"))),
            },
            ClassExpression::ObjectHasValue(pe("p"), iri("i")),
            ClassExpression::ObjectOneOf(vec![iri("i"), iri("j")]),
            ClassExpression::ObjectHasSelf(pe("p")),
            ClassExpression::DataSomeValuesFrom(iri("dp"), dt_int()),
            ClassExpression::DataAllValuesFrom(
                iri("dp"),
                DataRange::DataUnionOf(vec![dt_int(), dt_str()]),
            ),
            ClassExpression::DataMinCardinality {
                n: 1,
                property: iri("dp"),
                filler: None,
            },
            ClassExpression::DataMaxCardinality {
                n: 2,
                property: iri("dp"),
                filler: Some(Box::new(dt_int())),
            },
            ClassExpression::DataExactCardinality {
                n: 1,
                property: iri("dp"),
                filler: Some(Box::new(DataRange::DataComplementOf(Box::new(dt_str())))),
            },
            ClassExpression::DataHasValue(iri("dp"), Literal::plain("x")),
        ]
    }

    /// 6 个数据范围变体各一份。
    fn all_data_ranges() -> Vec<DataRange> {
        vec![
            dt_int(),
            DataRange::DataIntersectionOf(vec![dt_int(), dt_str()]),
            DataRange::DataUnionOf(vec![dt_int(), dt_str()]),
            DataRange::DataComplementOf(Box::new(dt_int())),
            DataRange::DataOneOf(vec![
                Literal::typed("1", format!("{XSD}integer")),
                Literal::plain("z"),
            ]),
            DataRange::DatatypeRestriction {
                datatype: format!("{XSD}integer"),
                restrictions: vec![FacetRestriction {
                    facet: format!("{XSD}minInclusive"),
                    value: Literal::typed("0", format!("{XSD}integer")),
                }],
            },
        ]
    }

    /// 34 个公理变体各一份（`Declaration` 声明的是 `dt`，其余实体的声明由
    /// [`full_sample`] 的 `entities()` 提供——合起来每个 IRI 恰好声明一次）。
    fn all_axiom_kinds() -> Vec<AxiomKind> {
        let p = pe("p");
        let q = pe("q");
        let r = pe("r");
        vec![
            AxiomKind::Declaration(Entity::Datatype(iri("dt"))),
            AxiomKind::SubClassOf(ce("A"), ce("B")),
            AxiomKind::EquivalentClasses(all_class_expressions()),
            AxiomKind::DisjointClasses(vec![ce("A"), ce("B")]),
            AxiomKind::DisjointUnion(iri("A"), vec![ce("B"), ce("C")]),
            // 单属性形态（长度为 1 的 Vec）与链形态各一条
            AxiomKind::SubObjectPropertyOf(vec![p.clone()], q.clone()),
            AxiomKind::SubObjectPropertyOf(vec![p.clone(), q.clone()], r.clone()),
            AxiomKind::EquivalentObjectProperties(vec![p.clone(), q.clone()]),
            AxiomKind::DisjointObjectProperties(vec![p.clone(), q.clone()]),
            AxiomKind::InverseObjectProperties(p.clone(), q.clone()),
            AxiomKind::ObjectPropertyDomain(p.clone(), ce("A")),
            AxiomKind::ObjectPropertyRange(p.clone(), ce("A")),
            AxiomKind::FunctionalObjectProperty(p.clone()),
            AxiomKind::InverseFunctionalObjectProperty(p.clone()),
            AxiomKind::ReflexiveObjectProperty(p.clone()),
            AxiomKind::IrreflexiveObjectProperty(p.clone()),
            AxiomKind::SymmetricObjectProperty(p.clone()),
            AxiomKind::AsymmetricObjectProperty(p.clone()),
            AxiomKind::TransitiveObjectProperty(p.clone()),
            AxiomKind::SubDataPropertyOf(iri("dp"), iri("dq")),
            AxiomKind::EquivalentDataProperties(vec![iri("dp"), iri("dq")]),
            AxiomKind::DisjointDataProperties(vec![iri("dp"), iri("dq")]),
            AxiomKind::DataPropertyDomain(iri("dp"), ce("A")),
            AxiomKind::DataPropertyRange(
                iri("dp"),
                DataRange::DataIntersectionOf(vec![dt_int(), dt_str()]),
            ),
            AxiomKind::FunctionalDataProperty(iri("dp")),
            AxiomKind::DatatypeDefinition(
                iri("dt"),
                DataRange::DataOneOf(vec![Literal::typed("1", format!("{XSD}integer"))]),
            ),
            AxiomKind::HasKey(ce("A"), vec![p.clone()], vec![iri("dp")]),
            AxiomKind::ClassAssertion(ce("A"), iri("i")),
            AxiomKind::ObjectPropertyAssertion(p.clone(), iri("i"), iri("j")),
            AxiomKind::NegativeObjectPropertyAssertion(p.clone(), iri("i"), iri("j")),
            AxiomKind::DataPropertyAssertion(
                iri("dp"),
                iri("i"),
                Literal::typed("1", format!("{XSD}integer")),
            ),
            AxiomKind::NegativeDataPropertyAssertion(iri("dp"), iri("i"), Literal::plain("x")),
            AxiomKind::SameIndividual(vec![iri("i"), iri("j")]),
            AxiomKind::DifferentIndividuals(vec![iri("i"), iri("j")]),
            AxiomKind::AnnotationAssertion(
                iri("note"),
                AnnotationSubject::Iri(iri("A")),
                AnnotationValue::Literal(Literal::lang("设备", "zh")),
            ),
        ]
    }

    fn entities() -> Vec<Entity> {
        vec![
            Entity::Class(iri("A")),
            Entity::Class(iri("B")),
            Entity::Class(iri("C")),
            Entity::ObjectProperty(iri("p")),
            Entity::ObjectProperty(iri("q")),
            Entity::ObjectProperty(iri("r")),
            Entity::DataProperty(iri("dp")),
            Entity::DataProperty(iri("dq")),
            Entity::AnnotationProperty(iri("note")),
            Entity::NamedIndividual(iri("i")),
            Entity::NamedIndividual(iri("j")),
        ]
    }

    /// 宽样本：模型 18/34/6 变体全覆盖 + 公理级注解 + 本体级注解 + import + 版本 IRI。
    fn full_sample() -> Ontology {
        let mut onto = Ontology::new(iri("ontology"));
        onto.version_iri = Some(iri("ontology/1.0"));
        onto.imports = vec![iri("imported")];
        onto.annotations.push(Annotation {
            property: iri("note"),
            value: AnnotationValue::Literal(Literal::plain("本体级注解")),
            annotations: vec![Annotation::new(iri("note"), AnnotationValue::Iri(iri("A")))],
        });
        for entity in entities() {
            onto.axioms.push(Axiom::new(AxiomKind::Declaration(entity)));
        }
        for kind in all_axiom_kinds() {
            onto.axioms.push(Axiom::new(kind));
        }
        // 剩下的数据范围（第 6 个：facet 限制）挂到 dq 上
        let ranges = all_data_ranges();
        onto.axioms.push(Axiom::new(AxiomKind::DataPropertyRange(
            iri("dq"),
            ranges[5].clone(),
        )));
        // 公理级注解（含嵌套注解）
        let mut nested = Annotation::new(iri("note"), AnnotationValue::Iri(iri("B")));
        nested.annotations.push(Annotation::new(
            iri("note"),
            AnnotationValue::Literal(Literal::plain("第二层")),
        ));
        onto.axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(ce("B"), ce("A")),
            vec![
                Annotation::new(
                    format!("http://www.w3.org/2000/01/rdf-schema#comment"),
                    AnnotationValue::Literal(Literal::lang("设备 & <这样>", "zh")),
                ),
                nested,
            ],
        ));
        // 注解取值是 IRI 的形态
        onto.axioms.push(Axiom::new(AxiomKind::AnnotationAssertion(
            iri("note"),
            AnnotationSubject::Iri(iri("B")),
            AnnotationValue::Iri(iri("A")),
        )));
        onto.canonicalize();
        onto
    }

    /// 本体里出现的全部 IRI（含公理、注解、字面量数据类型）。
    fn iri_set(onto: &Ontology) -> BTreeSet<String> {
        fn push_annotation(annotation: &Annotation, set: &mut BTreeSet<String>) {
            set.insert(annotation.property.clone());
            match &annotation.value {
                AnnotationValue::Iri(value) => {
                    set.insert(value.clone());
                }
                AnnotationValue::Literal(literal) => {
                    if let Some(datatype) = &literal.datatype {
                        set.insert(datatype.clone());
                    }
                }
                AnnotationValue::AnonymousIndividual(_) => {}
            }
            for nested in &annotation.annotations {
                push_annotation(nested, set);
            }
        }

        let mut set: BTreeSet<String> = BTreeSet::new();
        set.insert(onto.iri.clone());
        if let Some(version) = &onto.version_iri {
            set.insert(version.clone());
        }
        for import in &onto.imports {
            set.insert(import.clone());
        }
        for annotation in &onto.annotations {
            push_annotation(annotation, &mut set);
        }
        for axiom in &onto.axioms {
            for annotation in &axiom.annotations {
                push_annotation(annotation, &mut set);
            }
            crate::turtle::walk_kind_iris(&axiom.kind, &mut |value, _what| {
                set.insert(value.to_string());
            });
        }
        set
    }

    /// 类表达式 → OWL/XML 元素名（**穷尽匹配**：model.rs 加变体这里就编译不过）。
    fn class_expression_element(expr: &ClassExpression) -> &'static str {
        match expr {
            ClassExpression::Atomic(_) => "Class",
            ClassExpression::ObjectIntersectionOf(_) => "ObjectIntersectionOf",
            ClassExpression::ObjectUnionOf(_) => "ObjectUnionOf",
            ClassExpression::ObjectComplementOf(_) => "ObjectComplementOf",
            ClassExpression::ObjectSomeValuesFrom(..) => "ObjectSomeValuesFrom",
            ClassExpression::ObjectAllValuesFrom(..) => "ObjectAllValuesFrom",
            ClassExpression::ObjectMinCardinality { .. } => "ObjectMinCardinality",
            ClassExpression::ObjectMaxCardinality { .. } => "ObjectMaxCardinality",
            ClassExpression::ObjectExactCardinality { .. } => "ObjectExactCardinality",
            ClassExpression::ObjectHasValue(..) => "ObjectHasValue",
            ClassExpression::ObjectOneOf(_) => "ObjectOneOf",
            ClassExpression::ObjectHasSelf(_) => "ObjectHasSelf",
            ClassExpression::DataSomeValuesFrom(..) => "DataSomeValuesFrom",
            ClassExpression::DataAllValuesFrom(..) => "DataAllValuesFrom",
            ClassExpression::DataMinCardinality { .. } => "DataMinCardinality",
            ClassExpression::DataMaxCardinality { .. } => "DataMaxCardinality",
            ClassExpression::DataExactCardinality { .. } => "DataExactCardinality",
            ClassExpression::DataHasValue(..) => "DataHasValue",
        }
    }

    /// 数据范围 → 元素名（穷尽匹配）。
    fn data_range_element(range: &DataRange) -> &'static str {
        match range {
            DataRange::Datatype(_) => "Datatype",
            DataRange::DataIntersectionOf(_) => "DataIntersectionOf",
            DataRange::DataUnionOf(_) => "DataUnionOf",
            DataRange::DataComplementOf(_) => "DataComplementOf",
            DataRange::DataOneOf(_) => "DataOneOf",
            DataRange::DatatypeRestriction { .. } => "DatatypeRestriction",
        }
    }

    fn roundtrip(kinds: Vec<AxiomKind>) -> (String, Ontology, Ontology) {
        let mut onto = Ontology::new(iri("ontology"));
        for kind in kinds {
            onto.axioms.push(Axiom::new(kind));
        }
        onto.canonicalize();
        let text = write_owlxml_string(&onto).expect("可写出");
        let back = read_owlxml(&text, "test.owx").expect("可读回");
        (text, onto, back)
    }

    // ── 确定性（R4） ────────────────────────────────────────────────────

    #[test]
    fn write_is_byte_identical_across_runs_and_order_independent() {
        let onto = full_sample();
        let first = write_owlxml_string(&onto).expect("可写出");
        let second = write_owlxml_string(&onto).expect("可写出");
        assert_eq!(first, second, "R4：两次写出必须逐字节相同");
        let mut reversed = onto.clone();
        reversed.axioms.reverse();
        reversed.imports.reverse();
        assert_eq!(
            write_owlxml_string(&reversed).expect("可写出"),
            first,
            "R4：写出与输入顺序无关"
        );
        assert!(first.starts_with("<?xml version=\"1.0\"?>\n<Ontology "));
    }

    // ── 往返 ────────────────────────────────────────────────────────────

    #[test]
    fn empty_ontology_roundtrips() {
        let onto = Ontology::new(iri("empty"));
        let text = write_owlxml_string(&onto).expect("可写出");
        assert!(text.ends_with("/>\n"), "没有子元素时写自闭合根元素：{text}");
        let back = read_owlxml(&text, "empty.owx").expect("可读回");
        assert_eq!(back, onto);
    }

    #[test]
    fn full_sample_roundtrips_through_owlxml() {
        let onto = full_sample();
        let text = write_owlxml_string(&onto).expect("可写出");
        let back = read_owlxml(&text, "full.owx").expect("可读回");
        assert_eq!(back.iri, onto.iri);
        assert_eq!(back.version_iri, onto.version_iri);
        assert_eq!(back.imports, onto.imports);
        assert_eq!(back.annotations, onto.annotations);
        assert_eq!(
            axiom_set_key(&back),
            axiom_set_key(&onto),
            "往返必须逐条保住公理集合"
        );
        assert_eq!(iri_set(&back), iri_set(&onto));
        assert_eq!(back, onto, "读完即规范化 ⇒ 整个模型逐字段相等");
    }

    // ── 与 Functional Syntax 语义等价（brief 的第 2 条）─────────────────

    #[test]
    fn owlxml_and_functional_read_the_same_axioms() {
        let onto = full_sample();
        let functional_text = syntax::write_functional_string(&onto).expect("Functional 可写出");
        let via_functional =
            syntax::read_functional(&functional_text, "full.ofn").expect("Functional 可读回");
        let owlxml_text = write_owlxml_string(&onto).expect("OWL/XML 可写出");
        let via_owlxml = read_owlxml(&owlxml_text, "full.owx").expect("OWL/XML 可读回");

        assert_eq!(
            axiom_set_key(&via_functional),
            axiom_set_key(&via_owlxml),
            "同一本体经两条路读入，公理集合必须一致"
        );
        assert_eq!(
            iri_set(&via_functional),
            iri_set(&via_owlxml),
            "同一本体经两条路读入，IRI 集合必须一致"
        );
        assert_eq!(via_functional.iri, via_owlxml.iri);
        assert_eq!(via_functional.version_iri, via_owlxml.version_iri);
        assert_eq!(via_functional.imports, via_owlxml.imports);
    }

    // ── 覆盖：每个变体一个元素（数枚举变体，不 grep 关键字）─────────────

    #[test]
    fn every_model_variant_has_an_element() {
        let onto = full_sample();
        let text = write_owlxml_string(&onto).expect("可写出");

        // 18 个类表达式变体
        let class_expressions = all_class_expressions();
        assert_eq!(class_expressions.len(), CLASS_EXPRESSION_VARIANT_COUNT);
        let ce_names: BTreeSet<&str> = class_expressions
            .iter()
            .map(class_expression_element)
            .collect();
        assert_eq!(ce_names.len(), CLASS_EXPRESSION_VARIANT_COUNT);
        for name in &ce_names {
            assert!(
                text.contains(&format!("<{name}")),
                "缺少类表达式元素 <{name}>"
            );
        }

        // 6 个数据范围变体
        let ranges = all_data_ranges();
        assert_eq!(ranges.len(), 6);
        for range in &ranges {
            let name = data_range_element(range);
            assert!(
                text.contains(&format!("<{name}")),
                "缺少数据范围元素 <{name}>"
            );
        }

        // 34 个公理变体
        let kinds = all_axiom_kinds();
        // 35 个实例 = 34 个变体 + `SubObjectPropertyOf` 的两种形态（单属性 / 链）
        assert_eq!(kinds.len(), AXIOM_KIND_COUNT + 1);
        let tags: BTreeSet<&str> = kinds.iter().map(AxiomKind::tag).collect();
        assert_eq!(tags.len(), AXIOM_KIND_COUNT, "34 个公理变体必须各出现一次");
        for tag in &tags {
            assert!(text.contains(&format!("<{tag}")), "缺少公理元素 <{tag}>");
        }
    }

    // ── 7 个「新变体」各一条往返 ────────────────────────────────────────

    #[test]
    fn object_one_of_roundtrips() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::SubClassOf(
            ce("A"),
            ClassExpression::ObjectOneOf(vec![iri("i"), iri("j")]),
        )]);
        assert!(text.contains("<ObjectOneOf>"));
        assert!(text.contains("<NamedIndividual IRI=\"urn:test:i\"/>"));
        assert_eq!(back, onto);
    }

    #[test]
    fn object_has_self_roundtrips() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::SubClassOf(
            ce("A"),
            ClassExpression::ObjectHasSelf(PropertyExpression::ObjectInverseOf(iri("p"))),
        )]);
        assert!(text.contains("<ObjectHasSelf>"));
        assert!(text.contains("<ObjectInverseOf>"));
        assert_eq!(back, onto);
    }

    #[test]
    fn has_key_roundtrips() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::HasKey(
            ce("A"),
            vec![pe("p")],
            vec![iri("dp"), iri("dq")],
        )]);
        assert!(text.contains("<HasKey>"));
        // 三个操作数平铺：类表达式 + ObjectProperty* + DataProperty*
        assert!(text.contains("<DataProperty IRI=\"urn:test:dp\"/>"));
        assert_eq!(back, onto);
    }

    #[test]
    fn negative_object_property_assertion_roundtrips() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::NegativeObjectPropertyAssertion(
            pe("p"),
            iri("i"),
            iri("j"),
        )]);
        assert!(text.contains("<NegativeObjectPropertyAssertion>"));
        assert_eq!(back, onto);
    }

    #[test]
    fn negative_data_property_assertion_roundtrips() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::NegativeDataPropertyAssertion(
            iri("dp"),
            iri("i"),
            Literal::typed("1", format!("{XSD}integer")),
        )]);
        assert!(text.contains("<NegativeDataPropertyAssertion>"));
        assert!(text.contains("datatypeIRI=\"http://www.w3.org/2001/XMLSchema#integer\""));
        assert_eq!(back, onto);
    }

    #[test]
    fn datatype_definition_roundtrips() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::DatatypeDefinition(
            iri("dt"),
            all_data_ranges()[5].clone(),
        )]);
        assert!(text.contains("<DatatypeDefinition>"));
        assert!(text.contains(
            "<FacetRestriction facet=\"http://www.w3.org/2001/XMLSchema#minInclusive\">"
        ));
        assert_eq!(back, onto);
    }

    #[test]
    fn equivalent_data_properties_roundtrips() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::EquivalentDataProperties(vec![
            iri("dp"),
            iri("dq"),
        ])]);
        assert!(text.contains("<EquivalentDataProperties>"));
        assert_eq!(back, onto);
    }

    #[test]
    fn disjoint_data_properties_roundtrips() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::DisjointDataProperties(vec![
            iri("dp"),
            iri("dq"),
        ])]);
        assert!(text.contains("<DisjointDataProperties>"));
        assert_eq!(back, onto);
    }

    // ── 结构细节 ────────────────────────────────────────────────────────

    #[test]
    fn cardinality_is_written_as_an_attribute_not_a_child_element() {
        let (text, onto, back) = roundtrip(vec![AxiomKind::SubClassOf(
            ce("A"),
            ClassExpression::ObjectMinCardinality {
                n: 2,
                property: pe("p"),
                filler: Some(Box::new(ce("B"))),
            },
        )]);
        assert!(text.contains("<ObjectMinCardinality cardinality=\"2\">"));
        assert!(!text.contains("<cardinality>"));
        assert_eq!(back, onto);
    }

    #[test]
    fn abbreviated_iris_are_expanded_through_prefix_declarations() {
        let doc = r#"<?xml version="1.0"?>
<Ontology xmlns="http://www.w3.org/2002/07/owl#" ontologyIRI="urn:test:ontology">
  <Prefix name="ex" IRI="urn:test:"/>
  <Declaration><Class IRI="ex:A"/></Declaration>
  <Declaration><Class abbreviatedIRI="ex:B"/></Declaration>
  <Declaration><AnnotationProperty IRI="ex:note"/></Declaration>
  <SubClassOf>
    <Class IRI="ex:A"/>
    <Class abbreviatedIRI="ex:B"/>
  </SubClassOf>
  <AnnotationAssertion>
    <AnnotationProperty abbreviatedIRI="ex:note"/>
    <AbbreviatedIRI>ex:A</AbbreviatedIRI>
    <Literal xml:lang="zh">设备</Literal>
  </AnnotationAssertion>
</Ontology>
"#;
        let onto = read_owlxml(doc, "prefix.owx").expect("带 Prefix 的文档必须可读");
        assert!(onto.axioms.iter().any(
            |a| matches!(&a.kind, AxiomKind::Declaration(Entity::Class(i)) if i == "urn:test:A")
        ));
        assert!(onto.axioms.iter().any(|a| matches!(
            &a.kind,
            AxiomKind::SubClassOf(ClassExpression::Atomic(i), _) if i == "urn:test:A"
        )));
        // 读进来就是绝对 IRI；写出去不再产生 Prefix
        let text = write_owlxml_string(&onto).expect("可写出");
        assert!(!text.contains("<Prefix"));
        assert!(text.contains("<Class IRI=\"urn:test:B\"/>"));
    }

    #[test]
    fn anonymous_individual_annotation_roundtrips() {
        // 只在 OWL/XML 侧覆盖：Functional 写侧的 IRI 校验把 `_:a1` 当 IRI 拒绝（见 handoff 的观察项）。
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms.push(Axiom::new(AxiomKind::AnnotationAssertion(
            iri("note"),
            AnnotationSubject::AnonymousIndividual("a1".into()),
            AnnotationValue::AnonymousIndividual("v1".into()),
        )));
        onto.canonicalize();
        let text = write_owlxml_string(&onto).expect("可写出");
        assert!(text.contains("<AnonymousIndividual nodeID=\"a1\"/>"));
        let back = read_owlxml(&text, "anon.owx").expect("可读回");
        assert_eq!(back, onto);
    }

    // ── 能红用例（判据必须会红，不是装饰）────────────────────────────────

    #[test]
    fn renamed_element_reports_ref_001_naming_it() {
        let onto = full_sample();
        let text = write_owlxml_string(&onto).expect("可写出");
        let broken = text
            .replace("<SubClassOf>", "<SubClassOfX>")
            .replace("</SubClassOf>", "</SubClassOfX>");
        assert_ne!(broken, text, "改坏必须真的改到文本");
        let diags = read_owlxml(&broken, "broken.owx").expect_err("改坏元素名必须报错");
        assert!(
            diags.iter().any(|d| d.code == codes::REF_001
                && d.message.contains("SubClassOfX")
                && d.subject.as_deref() == Some("SubClassOfX")),
            "必须报 ONTO-REF-001 并点名元素，实际：{diags:?}"
        );
    }

    #[test]
    fn dropped_axiom_is_visible_to_the_equality_criterion() {
        let onto = full_sample();
        let text = write_owlxml_string(&onto).expect("可写出");
        let broken = remove_element(&text, "DisjointClasses");
        assert_ne!(broken, text, "删元素必须真的删到文本");
        let back = read_owlxml(&broken, "dropped.owx").expect("结构仍然合法，可读回");
        assert_eq!(
            back.axioms.len(),
            onto.axioms.len() - 1,
            "少一条公理必须真的少一条（读侧不许凭空补）"
        );
        assert_ne!(
            axiom_set_key(&back),
            axiom_set_key(&onto),
            "往返判据必须对『少一条公理』变红"
        );
    }

    #[test]
    fn broken_iri_in_the_product_is_visible_to_the_equality_criterion() {
        let onto = full_sample();
        let text = write_owlxml_string(&onto).expect("可写出");
        let broken = text.replacen("IRI=\"urn:test:B\"", "IRI=\"urn:test:BROKEN\"", 1);
        assert_ne!(broken, text, "改坏 IRI 必须真的改到文本");
        let back = read_owlxml(&broken, "iri.owx").expect("结构仍然合法，可读回");
        assert_ne!(
            axiom_set_key(&back),
            axiom_set_key(&onto),
            "往返判据必须对『改坏 IRI』变红"
        );
        assert_ne!(iri_set(&back), iri_set(&onto));
    }

    #[test]
    fn annotation_property_axioms_report_ref_001_naming_the_element() {
        // 这三种公理不在 AxiomKind 的 34 个变体里（模型缺口）：必须报码并点名，不静默丢。
        for element in [
            "SubAnnotationPropertyOf",
            "AnnotationPropertyDomain",
            "AnnotationPropertyRange",
        ] {
            let doc = format!(
                "<?xml version=\"1.0\"?>\n<Ontology xmlns=\"{OWL_NS}\" ontologyIRI=\"urn:test:o\">\n  <{element}>\n    <AnnotationProperty IRI=\"urn:test:note\"/>\n    <AnnotationProperty IRI=\"urn:test:note2\"/>\n  </{element}>\n</Ontology>\n"
            );
            let diags = read_owlxml(&doc, "annotation.owx").expect_err("必须报错");
            assert!(
                diags.iter().any(|d| d.code == codes::REF_001
                    && d.subject.as_deref() == Some(element)
                    && d.message.contains(element)),
                "元素 <{element}> 必须被点名，实际：{diags:?}"
            );
        }
    }

    #[test]
    fn root_outside_the_owl_namespace_reports_ref_001_naming_ontology() {
        let doc = "<?xml version=\"1.0\"?>\n<Ontology ontologyIRI=\"urn:test:o\"/>\n";
        let diags = read_owlxml(doc, "nons.owx").expect_err("缺 xmlns 必须报错");
        assert!(diags.iter().any(|d| d.code == codes::REF_001
            && d.subject.as_deref() == Some("Ontology")
            && d.message.contains("Ontology")));
    }

    #[test]
    fn relative_iri_reports_a_code_naming_it() {
        let doc = format!(
            "<?xml version=\"1.0\"?>\n<Ontology xmlns=\"{OWL_NS}\" ontologyIRI=\"urn:test:o\">\n  <Declaration><Class IRI=\"A\"/></Declaration>\n</Ontology>\n"
        );
        let diags = read_owlxml(&doc, "relative.owx").expect_err("相对 IRI 必须报错");
        assert!(diags
            .iter()
            .any(|d| d.code == codes::REF_001 && d.subject.as_deref() == Some("A")));
    }

    #[test]
    fn unwritable_input_is_rejected_by_the_writer() {
        let mut onto = Ontology::new("relative-no-colon");
        onto.axioms
            .push(Axiom::new(AxiomKind::Declaration(Entity::Class(iri("A")))));
        let diags = write_owlxml_string(&onto).expect_err("相对本体 IRI 必须写不出去");
        assert_eq!(diags[0].code, codes::EXPORT_001);
    }

    /// 第三方裁判（python3 的 `xml.etree`，只用标准库）：产物必须是**合法 XML**，
    /// 且每个结构元素都解析到 OWL 2 名字空间。
    ///
    /// 为什么需要它：手写的序列化器（转义/缩进/嵌套）自己测自己只能证明自洽。
    /// 与 `rdfxml.rs` 用 rdflib 当裁判同口径——不给自己发证。
    #[test]
    fn third_party_xml_parser_accepts_the_product() {
        use std::process::Command;

        let onto = full_sample();
        let text = write_owlxml_string(&onto).expect("可写出");
        let dir = std::env::temp_dir().join(format!("onto-owlxml-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let path = dir.join("full.owx");
        std::fs::write(&path, &text).expect("写临时文件");

        let script = r#"
import sys, xml.etree.ElementTree as ET
owl = "{http://www.w3.org/2002/07/owl#}"
root = ET.parse(sys.argv[1]).getroot()
elements = list(root.iter())
outside = [e.tag for e in elements if not e.tag.startswith(owl)]
print("OK", root.tag == owl + "Ontology", len(elements), len(outside))
"#;
        let output = Command::new("python3")
            .arg("-c")
            .arg(script)
            .arg(&path)
            .output()
            .expect("需要 python3 才能跑第三方 XML 判定（xml.etree）");
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            stdout.starts_with("OK"),
            "xml.etree 判不出合法 XML：stdout={stdout} stderr={stderr}"
        );
        let fields: Vec<&str> = stdout.split_whitespace().collect();
        assert_eq!(fields.len(), 4, "判定输出字段数不对：{stdout}");
        assert_eq!(fields[1], "True", "根元素必须是 owl:Ontology：{stdout}");
        assert_eq!(
            fields[3], "0",
            "所有元素都必须在 OWL 2 名字空间里：{stdout}"
        );
        let elements: usize = fields[2].parse().expect("元素数");
        assert!(elements > 40, "产物元素数太少（样本是全变体）：{elements}");
    }

    /// 删掉文档里第一个 `<name>…</name>` 块（顶层公理，缩进 2 空格）。
    fn remove_element(text: &str, name: &str) -> String {
        let open = format!("  <{name}>\n");
        let close = format!("  </{name}>\n");
        let start = text.find(&open).expect("样本里必须有该元素");
        let end = text[start..].find(&close).expect("必须有对应结束标签") + start + close.len();
        format!("{}{}", &text[..start], &text[end..])
    }
}
