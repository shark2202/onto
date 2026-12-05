//! syntax —— OWL 2 Functional Syntax 的**读**与**写**（`02-设计.md` §19.3）。
//!
//! # 边界（先读这段）
//!
//! 本模块只做**语法 ↔ 结构模型**的搬运（[`crate::model`]）。
//! **不做推理**（NG-01）：不判蕴含、不做分类、不求解一致性；需要推理请把
//! [`write_functional_string`] 的产物交给 ELK / HermiT。**不做** GUI 编辑器（NG-04）。
//!
//! # 三个诊断码，别混用（R2：不造新码）
//!
//! | 码 | 什么时候 | 例子 |
//! |---|---|---|
//! | `ONTO-PARSE-001` | 文本本身读不动，或结构不符合 Functional Syntax 文法 | 括号不闭合、IRI 缺 `>`、前缀未声明、相对 IRI、操作数个数不对 |
//! | `ONTO-REF-001` | 文法合法，但**不在 §19.2 的结构模型内**或**引用了未声明的 IRI** | `HasKey(...)`（未建模的公理类型）、`DataSomeValuesFrom` 挂多个数据属性、`Annotation` 出现在类表达式里、用到没 `Declaration` 过的 IRI |
//! | `ONTO-EXPORT-001` | 模型**写不出来** | 空 IRI、字面量同时带 `datatype` 与 `language`、`ObjectIntersectionOf` 少于 2 个操作数 |
//!
//! 三条硬约束都落在这三个码上，**没有**"丢掉算了"的分支（R3）：
//! 读到的公理要么进模型，要么进 `diagnostics`；写不出的模型不写半份产物
//! （先渲染进内存，失败时 `out` 一个字节都没动）。
//!
//! # 保真（AC-25 的判据）
//!
//! `read(write(m)) == m.canonicalize()`，逐字段相等（读出侧即规范化，见 [`read_functional`]）：
//!
//! - IRI 一律**写全**（`<http://…>`），不使用 `Prefix(...)`；读入侧**接受**前缀名，
//!   并按 `Prefix(...)` 声明展开成绝对 IRI（内建 `owl:`/`rdf:`/`rdfs:`/`xsd:` 无需声明）。
//!   因此"写出的文档"再读回来不依赖任何外部前缀表状态。
//! - `ObjectMinCardinality( 1 <p> )` 的**省略填空**保持省略（不补成 `owl:Thing`），
//!   否则往返会改写字面。
//! - `SubObjectPropertyOf` 的链形态按操作数个数区分：1 个 → 单属性；
//!   ≥2 个 → `ObjectPropertyChain(...)`。读写两侧一致。
//! - 公理级注解（`SubClassOf(Annotation(<p> "x") …)`）进 [`crate::model::Axiom::annotations`]，
//!   **不丢**。
//!
//! # 确定性（R4）
//!
//! 写出顺序固定：本体 IRI → 版本 IRI → `Import(...)`（IRI 字典序）→ 本体级注解（按
//! [`crate::model::Annotation::key`]）→ 公理（按 [`crate::model::Axiom::sort_key`] 的
//! `(类型, 主语, 谓词, 对象)`）。全程不出现时间戳、随机量、进程地址、`HashMap` 迭代序，
//! 所以同一模型两次写出**逐字节相同**，且与输入的公理顺序无关。
//!
//! # 未声明 IRI（闭世界，§19.3）
//!
//! 读入默认 `require_declared = true`：用到却没 `Declaration(...)` 过的 IRI 报
//! `ONTO-REF-001`。内建词表（`owl:`/`rdf:`/`rdfs:`/`xsd:` 四族）不要求声明。
//! 需要放宽时用 [`read_functional_with_options`] 传 `ReadOptions { require_declared: false }`。
//!
//! ```
//! use onto_owl::model::{Ontology, Axiom, AxiomKind, ClassExpression};
//! use onto_owl::syntax::{read_functional, write_functional_string};
//!
//! let mut onto = Ontology::new("http://example.org/A");
//! onto.axioms.push(Axiom::new(AxiomKind::Declaration(
//!     onto_owl::model::Entity::Class("http://example.org/A".into()),
//! )));
//! let text = write_functional_string(&onto).expect("可写出");
//! let back = read_functional(&text, "model.ofn").expect("可读回");
//! assert_eq!(back, onto);
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use onto_core::api::{codes, Diagnostic, OntoError, SourceSpan};
use serde::{Deserialize, Serialize};

use crate::model::{
    Annotation, AnnotationSubject, AnnotationValue, Annotations, Axiom, AxiomKind, ClassExpression,
    DataPropertyExpression, DataRange, Entity, FacetRestriction, Iri, Literal, Ontology,
    PropertyExpression,
};

// ---------------------------------------------------------------------------
// 读选项
// ---------------------------------------------------------------------------

/// 读入选项。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadOptions {
    /// 已使用但未 `Declaration(...)` 的 IRI 是否报 `ONTO-REF-001`（默认 `true`，§19.3 闭世界）。
    pub require_declared: bool,
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self {
            require_declared: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 诊断构造
// ---------------------------------------------------------------------------

/// `Result<T, Diagnostic>` → `Result<T, Vec<Diagnostic>>`（R3：失败必有诊断）。
fn one(d: Diagnostic) -> Vec<Diagnostic> {
    vec![d]
}

fn diag(code: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, message)
}

fn parse_error(file: &str, line: u32, col: u32, message: impl Into<String>) -> Diagnostic {
    diag(codes::PARSE_001, message).with_span(SourceSpan::new(file, line, col))
}

/// 读/写失败时的**主诊断**：取第一条（每条失败路径都保证非空，见 R3）。
///
/// 内部错误兜底用 `ONTO-INTERNAL-001`，但正常路径不会走到——
/// 调用方若要完整诊断列表，直接用 `Result` 的 `Err(Vec<Diagnostic>)`。
pub fn primary_error(diags: &[Diagnostic]) -> OntoError {
    match diags.first() {
        Some(d) => {
            let mut err = OntoError::new(d.code.clone(), d.message.clone());
            if let Some(subject) = &d.subject {
                err = err.with_subject(subject.clone());
            }
            if let Some(span) = &d.span {
                err = err.with_span(span.clone());
            }
            if let Some(hint) = &d.hint {
                err = err.with_hint(hint.clone());
            }
            err
        }
        None => OntoError::internal("语法层报告了失败但没有诊断（不应发生）"),
    }
}

// ---------------------------------------------------------------------------
// 词法
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    LParen,
    RParen,
    Iri(String),
    Str(String),
    Atom(String),
}

#[derive(Clone, Debug)]
struct Spanned {
    token: Token,
    line: u32,
    col: u32,
    /// 该 atom 与紧随其后的 `(` **无空白相邻**（Functional Syntax 的 `Head(...)` 形态）。
    adjacent_lparen: bool,
}

fn is_delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, '(' | ')' | '<' | '"' | '#')
}

fn tokenize(src: &str, file: &str) -> Result<Vec<Spanned>, Diagnostic> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Spanned> = Vec::new();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut col = 1u32;

    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            col += 1;
            continue;
        }
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }

        let (start_line, start_col) = (line, col);
        match c {
            '(' => {
                out.push(Spanned { token: Token::LParen, line, col, adjacent_lparen: false });
                i += 1;
                col += 1;
            }
            ')' => {
                out.push(Spanned { token: Token::RParen, line, col, adjacent_lparen: false });
                i += 1;
                col += 1;
            }
            '<' => {
                i += 1;
                col += 1;
                let mut content = String::new();
                let mut closed = false;
                while i < chars.len() {
                    let ch = chars[i];
                    if ch == '>' {
                        i += 1;
                        col += 1;
                        closed = true;
                        break;
                    }
                    if ch == '\n' {
                        break;
                    }
                    content.push(ch);
                    i += 1;
                    col += 1;
                }
                if !closed {
                    return Err(parse_error(
                        file,
                        start_line,
                        start_col,
                        "IRI 缺少右尖括号 '>'（IRI 不能跨行）",
                    ));
                }
                out.push(Spanned {
                    token: Token::Iri(content),
                    line: start_line,
                    col: start_col,
                    adjacent_lparen: false,
                });
            }
            '"' => {
                i += 1;
                col += 1;
                let mut content = String::new();
                let mut closed = false;
                while i < chars.len() {
                    let ch = chars[i];
                    if ch == '"' {
                        i += 1;
                        col += 1;
                        closed = true;
                        break;
                    }
                    if ch == '\n' {
                        break;
                    }
                    if ch == '\\' {
                        if i + 1 >= chars.len() {
                            break;
                        }
                        let next = chars[i + 1];
                        content.push(match next {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            'b' => '\u{8}',
                            'f' => '\u{c}',
                            '0' => '\0',
                            other => other,
                        });
                        i += 2;
                        col += 2;
                        continue;
                    }
                    content.push(ch);
                    i += 1;
                    col += 1;
                }
                if !closed {
                    return Err(parse_error(
                        file,
                        start_line,
                        start_col,
                        "字符串字面量缺少右引号 '\"'（不能用换行续行）",
                    ));
                }
                out.push(Spanned {
                    token: Token::Str(content),
                    line: start_line,
                    col: start_col,
                    adjacent_lparen: false,
                });
            }
            _ => {
                let mut atom = String::new();
                while i < chars.len() && !is_delimiter(chars[i]) {
                    atom.push(chars[i]);
                    i += 1;
                    col += 1;
                }
                if atom.is_empty() {
                    // 理论上不可达（上面的分支已覆盖全部定界字符）。
                    return Err(parse_error(
                        file,
                        start_line,
                        start_col,
                        format!("无法识别的字符 {c:?}"),
                    ));
                }
                let adjacent_lparen = i < chars.len() && chars[i] == '(';
                out.push(Spanned {
                    token: Token::Atom(atom),
                    line: start_line,
                    col: start_col,
                    adjacent_lparen,
                });
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// S-表达式
// ---------------------------------------------------------------------------

/// 字面量里的数据类型在解析阶段还是"原样文本"：可能是 `<iri>` 也可能是前缀名。
#[derive(Clone, Debug)]
enum DatatypeRef {
    Iri(String),
    Curie(String),
}

#[derive(Clone, Debug)]
enum NodeKind {
    Atom(String),
    Iri(String),
    Literal {
        lexical: String,
        language: Option<String>,
        datatype: Option<DatatypeRef>,
    },
    List(Vec<Node>),
}

#[derive(Clone, Debug)]
struct Node {
    kind: NodeKind,
    line: u32,
    col: u32,
}

impl Node {
    fn atom(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Atom(a) => Some(a),
            _ => None,
        }
    }

    fn list(&self) -> Option<&[Node]> {
        match &self.kind {
            NodeKind::List(items) => Some(items),
            _ => None,
        }
    }

    /// 若本节点是 `Head(...)` 形式则给出 head 关键字。
    fn head(&self) -> Option<&str> {
        self.list().and_then(|items| items.first()).and_then(Node::atom)
    }
}

struct Parser<'a> {
    tokens: Vec<Spanned>,
    pos: usize,
    file: &'a str,
}

impl<'a> Parser<'a> {
    fn new(tokens: Vec<Spanned>, file: &'a str) -> Self {
        Self {
            tokens,
            pos: 0,
            file,
        }
    }

    fn peek(&self) -> Option<&Spanned> {
        self.tokens.get(self.pos)
    }

    fn parse_all(&mut self) -> Result<Vec<Node>, Diagnostic> {
        let mut nodes = Vec::new();
        while self.pos < self.tokens.len() {
            nodes.push(self.parse_node()?);
        }
        Ok(nodes)
    }

    fn parse_node(&mut self) -> Result<Node, Diagnostic> {
        let Some(spanned) = self.tokens.get(self.pos).cloned() else {
            return Err(parse_error(
                self.file,
                1,
                1,
                "文档意外结束（期望一个表达式）",
            ));
        };
        self.pos += 1;
        match spanned.token {
            Token::LParen => {
                let mut items = Vec::new();
                loop {
                    match self.peek() {
                        Some(next) if next.token == Token::RParen => {
                            self.pos += 1;
                            break;
                        }
                        Some(_) => items.push(self.parse_node()?),
                        None => {
                            return Err(parse_error(
                                self.file,
                                spanned.line,
                                spanned.col,
                                "括号不闭合：缺少 ')'",
                            ))
                        }
                    }
                }
                Ok(Node {
                    kind: NodeKind::List(items),
                    line: spanned.line,
                    col: spanned.col,
                })
            }
            Token::RParen => Err(parse_error(
                self.file,
                spanned.line,
                spanned.col,
                "多余的 ')'",
            )),
            Token::Iri(content) => Ok(Node {
                kind: NodeKind::Iri(content),
                line: spanned.line,
                col: spanned.col,
            }),
            Token::Atom(text) => {
                // `Head(...)`：关键字直接贴着 '('，把紧随的列表并进来，
                // 这样 S-表达式就是 `List([Atom("Head"), 操作数…])`。
                let adjacent_list = spanned.adjacent_lparen
                    && matches!(self.peek().map(|s| &s.token), Some(Token::LParen));
                if adjacent_list {
                    let list = self.parse_node()?;
                    let NodeKind::List(items) = list.kind else {
                        return Err(parse_error(
                            self.file,
                            spanned.line,
                            spanned.col,
                            "内部错误：相邻 ')' 未解析成列表",
                        ));
                    };
                    let mut all = Vec::with_capacity(items.len() + 1);
                    all.push(Node {
                        kind: NodeKind::Atom(text),
                        line: spanned.line,
                        col: spanned.col,
                    });
                    all.extend(items);
                    Ok(Node {
                        kind: NodeKind::List(all),
                        line: spanned.line,
                        col: spanned.col,
                    })
                } else {
                    Ok(Node {
                        kind: NodeKind::Atom(text),
                        line: spanned.line,
                        col: spanned.col,
                    })
                }
            }
            Token::Str(lexical) => {
                let mut language = None;
                let mut datatype = None;
                if let Some(next) = self.peek().cloned() {
                    if let Token::Atom(atom) = &next.token {
                        if let Some(tag) = atom.strip_prefix('@') {
                            if tag.is_empty() {
                                return Err(parse_error(
                                    self.file,
                                    next.line,
                                    next.col,
                                    "语言标记为空（'@' 后缺少标记）",
                                ));
                            }
                            language = Some(tag.to_string());
                            self.pos += 1;
                        } else if let Some(rest) = atom.strip_prefix("^^") {
                            self.pos += 1;
                            if rest.is_empty() {
                                // `^^<iri>`：数据类型是独立的 IRI 节点。
                                match self.tokens.get(self.pos).cloned() {
                                    Some(Spanned {
                                        token: Token::Iri(iri), ..
                                    }) => {
                                        datatype = Some(DatatypeRef::Iri(iri));
                                        self.pos += 1;
                                    }
                                    _ => {
                                        return Err(parse_error(
                                            self.file,
                                            next.line,
                                            next.col,
                                            "'^^' 后缺少数据类型 IRI",
                                        ))
                                    }
                                }
                            } else {
                                datatype = Some(DatatypeRef::Curie(rest.to_string()));
                            }
                        }
                    }
                }
                Ok(Node {
                    kind: NodeKind::Literal {
                        lexical,
                        language,
                        datatype,
                    },
                    line: spanned.line,
                    col: spanned.col,
                })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 解释
// ---------------------------------------------------------------------------

/// 内建前缀：`owl:`/`rdf:`/`rdfs:`/`xsd:` 无需 `Prefix(...)` 声明。
fn builtin_prefixes() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("owl".to_string(), "http://www.w3.org/2002/07/owl#".to_string());
    map.insert(
        "rdf".to_string(),
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#".to_string(),
    );
    map.insert(
        "rdfs".to_string(),
        "http://www.w3.org/2000/01/rdf-schema#".to_string(),
    );
    map.insert(
        "xsd".to_string(),
        "http://www.w3.org/2001/XMLSchema#".to_string(),
    );
    map
}

/// 内建词表前缀（不需要 `Declaration` 的 IRI 族）。
fn is_builtin_vocabulary(iri: &str) -> bool {
    const BUILTIN: [&str; 4] = [
        "http://www.w3.org/2002/07/owl#",
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
        "http://www.w3.org/2000/01/rdf-schema#",
        "http://www.w3.org/2001/XMLSchema#",
    ];
    BUILTIN.iter().any(|prefix| iri.starts_with(prefix))
}

struct Interp<'a> {
    file: &'a str,
    prefixes: BTreeMap<String, String>,
    /// 每个 IRI 的**首次出现位置**（`ONTO-REF-001` 的 span 用它，别指向 (1,1)）。
    sites: std::cell::RefCell<BTreeMap<String, (u32, u32)>>,
}

impl Interp<'_> {
    // —— IRI 与前缀 ——

    fn parse_error(&self, node: &Node, message: impl Into<String>) -> Diagnostic {
        parse_error(self.file, node.line, node.col, message)
    }

    fn ref_error(&self, node: &Node, subject: impl Into<String>, message: impl Into<String>) -> Diagnostic {
        diag(codes::REF_001, message)
            .with_subject(subject)
            .with_span(SourceSpan::new(self.file, node.line, node.col))
    }

    fn resolve(&self, node: &Node) -> Result<String, Diagnostic> {
        let iri = self.resolve_inner(node)?;
        self.sites
            .borrow_mut()
            .entry(iri.clone())
            .or_insert((node.line, node.col));
        Ok(iri)
    }

    fn resolve_inner(&self, node: &Node) -> Result<String, Diagnostic> {
        match &node.kind {
            NodeKind::Iri(content) => {
                if content.contains(':') {
                    Ok(content.clone())
                } else {
                    Err(self.parse_error(
                        node,
                        format!("相对 IRI <{content}> 不支持：本模型只收绝对 IRI（02 §19.2）"),
                    ))
                }
            }
            NodeKind::Atom(atom) => {
                if atom.starts_with("_:") {
                    return Err(self.parse_error(
                        node,
                        format!("'{atom}' 是匿名个体，此处要求 IRI"),
                    ));
                }
                let Some((prefix, local)) = atom.split_once(':') else {
                    return Err(self.parse_error(
                        node,
                        format!("'{atom}' 既不是 <IRI> 也不是前缀名（缺少 ':'）"),
                    ));
                };
                let Some(base) = self.prefixes.get(prefix) else {
                    return Err(self.parse_error(
                        node,
                        format!("前缀 '{prefix}:' 未声明（用 Prefix({prefix}:=<…>) 声明）"),
                    ));
                };
                if local.is_empty() {
                    return Err(self.parse_error(
                        node,
                        format!("前缀名 '{atom}' 的本地名为空"),
                    ));
                }
                Ok(format!("{base}{local}"))
            }
            _ => Err(self.parse_error(node, "此处要求 IRI，却读到列表或字面量")),
        }
    }

    fn literal(&self, node: &Node) -> Result<Literal, Diagnostic> {
        match &node.kind {
            NodeKind::Literal {
                lexical,
                language,
                datatype,
            } => {
                let datatype = match datatype {
                    None => None,
                    Some(DatatypeRef::Iri(iri)) => Some(iri.clone()),
                    Some(DatatypeRef::Curie(curie)) => Some(self.resolve_curie(node, curie)?),
                };
                let lit = Literal {
                    lexical: lexical.clone(),
                    datatype,
                    language: language.clone(),
                };
                if !lit.is_well_formed() {
                    return Err(self.parse_error(
                        node,
                        "字面量同时带 datatype 与 language（不是合法 OWL 2 字面量）",
                    ));
                }
                Ok(lit)
            }
            _ => Err(self.parse_error(node, "此处要求字面量")),
        }
    }

    fn resolve_curie(&self, node: &Node, curie: &str) -> Result<String, Diagnostic> {
        let Some((prefix, local)) = curie.split_once(':') else {
            return Err(self.parse_error(
                node,
                format!("'{curie}' 既不是 <IRI> 也不是前缀名"),
            ));
        };
        let Some(base) = self.prefixes.get(prefix) else {
            return Err(self.parse_error(
                node,
                format!("前缀 '{prefix}:' 未声明（用 Prefix({prefix}:=<…>) 声明）"),
            ));
        };
        let iri = format!("{base}{local}");
        self.sites
            .borrow_mut()
            .entry(iri.clone())
            .or_insert((node.line, node.col));
        Ok(iri)
    }

    fn individual(&self, node: &Node) -> Result<Iri, Diagnostic> {
        match &node.kind {
            NodeKind::Atom(atom) if atom.starts_with("_:") => Err(self.ref_error(
                node,
                atom.clone(),
                "匿名个体不在 02 §19.2 的结构模型内（断言只收命名个体）",
            )),
            _ => self.resolve(node),
        }
    }

    fn annotation_subject(&self, node: &Node) -> Result<AnnotationSubject, Diagnostic> {
        match &node.kind {
            NodeKind::Atom(atom) if atom.starts_with("_:") => Ok(
                AnnotationSubject::AnonymousIndividual(atom.trim_start_matches("_:").to_string()),
            ),
            _ => Ok(AnnotationSubject::Iri(self.resolve(node)?)),
        }
    }

    fn annotation_value(&self, node: &Node) -> Result<AnnotationValue, Diagnostic> {
        match &node.kind {
            NodeKind::Literal { .. } => Ok(AnnotationValue::Literal(self.literal(node)?)),
            NodeKind::Atom(atom) if atom.starts_with("_:") => Ok(
                AnnotationValue::AnonymousIndividual(atom.trim_start_matches("_:").to_string()),
            ),
            _ => Ok(AnnotationValue::Iri(self.resolve(node)?)),
        }
    }

    fn cardinality(&self, node: &Node, keyword: &str) -> Result<u32, Diagnostic> {
        match node.atom().map(str::to_string) {
            Some(text) => text.parse::<u32>().map_err(|_| {
                self.parse_error(
                    node,
                    format!("{keyword} 的基数字面量 '{text}' 不是非负整数"),
                )
            }),
            None => Err(self.parse_error(node, format!("{keyword} 的基数位置不是整数"))),
        }
    }

    // —— 操作数形状 ——

    fn expect_operands<'n>(
        &self,
        node: &'n Node,
        keyword: &str,
        n: usize,
    ) -> Result<&'n [Node], Diagnostic> {
        let items = node
            .list()
            .ok_or_else(|| self.parse_error(node, format!("{keyword} 必须是 Head(...) 形式")))?;
        let operands = &items[1..];
        if operands.len() != n {
            return Err(self.parse_error(
                node,
                format!(
                    "{keyword} 需要 {n} 个操作数，实际 {} 个",
                    operands.len()
                ),
            ));
        }
        Ok(operands)
    }

    fn expect_min_operands<'n>(
        &self,
        node: &'n Node,
        keyword: &str,
        min: usize,
    ) -> Result<&'n [Node], Diagnostic> {
        let items = node
            .list()
            .ok_or_else(|| self.parse_error(node, format!("{keyword} 必须是 Head(...) 形式")))?;
        let operands = &items[1..];
        if operands.len() < min {
            return Err(self.parse_error(
                node,
                format!(
                    "{keyword} 至少需要 {min} 个操作数，实际 {} 个",
                    operands.len()
                ),
            ));
        }
        Ok(operands)
    }

    /// 括号列表操作数（`HasKey` 的两个属性列表）：`( <a> <b> )` 与 `()` 都合法。
    ///
    /// **不跳过首元素**（与 [`Self::expect_operands`] 不同）：裸括号列表没有关键字头，
    /// 所以 `(<p> <q>)` 的两个元素都是操作数。
    fn bare_list<'n>(
        &self,
        node: &'n Node,
        keyword: &str,
        what: &str,
    ) -> Result<&'n [Node], Diagnostic> {
        node.list().ok_or_else(|| {
            self.parse_error(node, format!("{keyword} 的{what}必须是 ( … ) 括号列表"))
        })
    }

    fn reject_embedded_annotation(&self, node: &Node, what: &str) -> Result<(), Diagnostic> {
        if node.head() == Some("Annotation") {
            return Err(self.ref_error(
                node,
                "Annotation",
                format!("{what}上的 Annotation(...) 不在 02 §19.2 的结构模型内"),
            ));
        }
        Ok(())
    }

    // —— 类表达式 ——

    fn class_expression(&self, node: &Node) -> Result<ClassExpression, Diagnostic> {
        match &node.kind {
            NodeKind::Iri(_) => Ok(ClassExpression::Atomic(self.resolve(node)?)),
            NodeKind::Atom(atom) if !atom.starts_with("_:") => {
                Ok(ClassExpression::Atomic(self.resolve(node)?))
            }
            NodeKind::List(_) => {
                self.reject_embedded_annotation(node, "类表达式")?;
                let head = node.head().map(str::to_string).ok_or_else(|| {
                    self.parse_error(node, "类表达式列表的第一个元素必须是关键字")
                })?;
                match head.as_str() {
                    "ObjectIntersectionOf" => {
                        let ops = self.expect_min_operands(node, "ObjectIntersectionOf", 2)?;
                        Ok(ClassExpression::ObjectIntersectionOf(
                            ops.iter()
                                .map(|n| self.class_expression(n))
                                .collect::<Result<Vec<_>, _>>()?,
                        ))
                    }
                    "ObjectUnionOf" => {
                        let ops = self.expect_min_operands(node, "ObjectUnionOf", 2)?;
                        Ok(ClassExpression::ObjectUnionOf(
                            ops.iter()
                                .map(|n| self.class_expression(n))
                                .collect::<Result<Vec<_>, _>>()?,
                        ))
                    }
                    "ObjectComplementOf" => {
                        let ops = self.expect_operands(node, "ObjectComplementOf", 1)?;
                        Ok(ClassExpression::ObjectComplementOf(Box::new(
                            self.class_expression(&ops[0])?,
                        )))
                    }
                    "ObjectSomeValuesFrom" => {
                        let ops = self.expect_operands(node, "ObjectSomeValuesFrom", 2)?;
                        Ok(ClassExpression::ObjectSomeValuesFrom(
                            self.property_expression(&ops[0])?,
                            Box::new(self.class_expression(&ops[1])?),
                        ))
                    }
                    "ObjectAllValuesFrom" => {
                        let ops = self.expect_operands(node, "ObjectAllValuesFrom", 2)?;
                        Ok(ClassExpression::ObjectAllValuesFrom(
                            self.property_expression(&ops[0])?,
                            Box::new(self.class_expression(&ops[1])?),
                        ))
                    }
                    "ObjectMinCardinality" | "ObjectMaxCardinality" | "ObjectExactCardinality" => {
                        let items = node.list().unwrap_or(&[]);
                        let ops = &items[1..];
                        if ops.is_empty() || ops.len() > 3 {
                            return Err(self.parse_error(
                                node,
                                format!(
                                    "{head} 需要 2 或 3 个操作数（n, 属性[, 填空]），实际 {} 个",
                                    ops.len()
                                ),
                            ));
                        }
                        let n = self.cardinality(&ops[0], &head)?;
                        let property = self.property_expression(&ops[1])?;
                        let filler = match ops.get(2) {
                            Some(f) => Some(Box::new(self.class_expression(f)?)),
                            None => None,
                        };
                        Ok(match head.as_str() {
                            "ObjectMinCardinality" => {
                                ClassExpression::ObjectMinCardinality { n, property, filler }
                            }
                            "ObjectMaxCardinality" => {
                                ClassExpression::ObjectMaxCardinality { n, property, filler }
                            }
                            _ => ClassExpression::ObjectExactCardinality { n, property, filler },
                        })
                    }
                    "ObjectHasValue" => {
                        let ops = self.expect_operands(node, "ObjectHasValue", 2)?;
                        Ok(ClassExpression::ObjectHasValue(
                            self.property_expression(&ops[0])?,
                            self.individual(&ops[1])?,
                        ))
                    }
                    "ObjectOneOf" => {
                        // 类位置的 `owl:oneOf`：枚举类的成员是**命名个体**。
                        let ops = self.expect_min_operands(node, "ObjectOneOf", 1)?;
                        Ok(ClassExpression::ObjectOneOf(
                            ops.iter()
                                .map(|n| self.individual(n))
                                .collect::<Result<Vec<_>, _>>()?,
                        ))
                    }
                    "ObjectHasSelf" => {
                        let ops = self.expect_operands(node, "ObjectHasSelf", 1)?;
                        Ok(ClassExpression::ObjectHasSelf(
                            self.property_expression(&ops[0])?,
                        ))
                    }
                    "DataSomeValuesFrom" | "DataAllValuesFrom" => {
                        let items = node.list().unwrap_or(&[]);
                        let ops = &items[1..];
                        if ops.len() > 2 {
                            return Err(self.ref_error(
                                node,
                                head.clone(),
                                format!(
                                    "{head} 挂多个数据属性（{} 个）不在 02 §19.2 的结构模型内",
                                    ops.len() - 1
                                ),
                            ));
                        }
                        let ops = self.expect_operands(node, &head, 2)?;
                        let property = self.resolve(&ops[0])?;
                        let range = self.data_range(&ops[1])?;
                        Ok(if head == "DataSomeValuesFrom" {
                            ClassExpression::DataSomeValuesFrom(property, range)
                        } else {
                            ClassExpression::DataAllValuesFrom(property, range)
                        })
                    }
                    "DataMinCardinality" | "DataMaxCardinality" | "DataExactCardinality" => {
                        let items = node.list().unwrap_or(&[]);
                        let ops = &items[1..];
                        if ops.is_empty() || ops.len() > 3 {
                            return Err(self.parse_error(
                                node,
                                format!(
                                    "{head} 需要 2 或 3 个操作数（n, 数据属性[, 填空]），实际 {} 个",
                                    ops.len()
                                ),
                            ));
                        }
                        let n = self.cardinality(&ops[0], &head)?;
                        let property: DataPropertyExpression = self.resolve(&ops[1])?;
                        let filler = match ops.get(2) {
                            Some(f) => Some(Box::new(self.data_range(f)?)),
                            None => None,
                        };
                        Ok(match head.as_str() {
                            "DataMinCardinality" => {
                                ClassExpression::DataMinCardinality { n, property, filler }
                            }
                            "DataMaxCardinality" => {
                                ClassExpression::DataMaxCardinality { n, property, filler }
                            }
                            _ => ClassExpression::DataExactCardinality { n, property, filler },
                        })
                    }
                    "DataHasValue" => {
                        let ops = self.expect_operands(node, "DataHasValue", 2)?;
                        Ok(ClassExpression::DataHasValue(
                            self.resolve(&ops[0])?,
                            self.literal(&ops[1])?,
                        ))
                    }
                    other => Err(self.ref_error(
                        node,
                        other,
                        format!("'{other}' 不是 02 §19.2 的 18 个类表达式变体之一"),
                    )),
                }
            }
            _ => Err(self.parse_error(node, "类表达式位置出现字面量")),
        }
    }

    fn property_expression(&self, node: &Node) -> Result<PropertyExpression, Diagnostic> {
        match &node.kind {
            NodeKind::Iri(_) => Ok(PropertyExpression::ObjectProperty(self.resolve(node)?)),
            NodeKind::Atom(atom) if !atom.starts_with("_:") => {
                Ok(PropertyExpression::ObjectProperty(self.resolve(node)?))
            }
            NodeKind::List(_) => {
                let head = node.head().map(str::to_string).ok_or_else(|| {
                    self.parse_error(node, "对象属性表达式列表的第一个元素必须是关键字")
                })?;
                if head == "ObjectInverseOf" {
                    let ops = self.expect_operands(node, "ObjectInverseOf", 1)?;
                    Ok(PropertyExpression::ObjectInverseOf(self.resolve(&ops[0])?))
                } else {
                    Err(self.ref_error(
                        node,
                        head.clone(),
                        format!("'{head}' 不是 ObjectProperty/ObjectInverseOf 之一"),
                    ))
                }
            }
            _ => Err(self.parse_error(node, "对象属性表达式位置出现字面量")),
        }
    }

    fn data_range(&self, node: &Node) -> Result<DataRange, Diagnostic> {
        match &node.kind {
            NodeKind::Iri(_) => Ok(DataRange::Datatype(self.resolve(node)?)),
            NodeKind::Atom(atom) if !atom.starts_with("_:") => {
                Ok(DataRange::Datatype(self.resolve(node)?))
            }
            NodeKind::List(_) => {
                self.reject_embedded_annotation(node, "数据范围")?;
                let head = node.head().map(str::to_string).ok_or_else(|| {
                    self.parse_error(node, "数据范围列表的第一个元素必须是关键字")
                })?;
                match head.as_str() {
                    "DataIntersectionOf" => {
                        let ops = self.expect_min_operands(node, "DataIntersectionOf", 2)?;
                        Ok(DataRange::DataIntersectionOf(
                            ops.iter()
                                .map(|n| self.data_range(n))
                                .collect::<Result<Vec<_>, _>>()?,
                        ))
                    }
                    "DataUnionOf" => {
                        let ops = self.expect_min_operands(node, "DataUnionOf", 2)?;
                        Ok(DataRange::DataUnionOf(
                            ops.iter()
                                .map(|n| self.data_range(n))
                                .collect::<Result<Vec<_>, _>>()?,
                        ))
                    }
                    "DataComplementOf" => {
                        let ops = self.expect_operands(node, "DataComplementOf", 1)?;
                        Ok(DataRange::DataComplementOf(Box::new(
                            self.data_range(&ops[0])?,
                        )))
                    }
                    "DataOneOf" => {
                        let ops = self.expect_min_operands(node, "DataOneOf", 1)?;
                        Ok(DataRange::DataOneOf(
                            ops.iter()
                                .map(|n| self.literal(n))
                                .collect::<Result<Vec<_>, _>>()?,
                        ))
                    }
                    "DatatypeRestriction" => {
                        let ops = self.expect_min_operands(node, "DatatypeRestriction", 3)?;
                        let datatype = self.resolve(&ops[0])?;
                        let tail = &ops[1..];
                        if tail.len() % 2 != 0 {
                            return Err(self.parse_error(
                                node,
                                "DatatypeRestriction 的 facet 必须成对出现（facet, 字面量）",
                            ));
                        }
                        let mut restrictions = Vec::new();
                        for pair in tail.chunks(2) {
                            restrictions.push(FacetRestriction {
                                facet: self.resolve(&pair[0])?,
                                value: self.literal(&pair[1])?,
                            });
                        }
                        Ok(DataRange::DatatypeRestriction {
                            datatype,
                            restrictions,
                        })
                    }
                    other => Err(self.ref_error(
                        node,
                        other,
                        format!("'{other}' 不是 02 §19.2 的数据范围形态之一"),
                    )),
                }
            }
            _ => Err(self.parse_error(node, "数据范围位置出现字面量")),
        }
    }

    // —— 注解 ——

    fn annotation(&self, node: &Node) -> Result<Annotation, Diagnostic> {
        let items = node
            .list()
            .ok_or_else(|| self.parse_error(node, "Annotation 必须是 Annotation(...) 形式"))?;
        if items.first().and_then(Node::atom) != Some("Annotation") {
            return Err(self.parse_error(node, "期望 Annotation(...)"));
        }
        let mut rest = &items[1..];
        let mut nested: Annotations = Vec::new();
        while let Some(first) = rest.first() {
            if first.head() == Some("Annotation") {
                nested.push(self.annotation(first)?);
                rest = &rest[1..];
            } else {
                break;
            }
        }
        if rest.len() != 2 {
            return Err(self.parse_error(
                node,
                format!(
                    "Annotation 需要 2 个操作数（注解属性, 取值），实际 {} 个",
                    rest.len()
                ),
            ));
        }
        Ok(Annotation {
            property: self.resolve(&rest[0])?,
            value: self.annotation_value(&rest[1])?,
            annotations: nested,
        })
    }

    // —— 公理 ——

    fn axiom(&self, node: &Node) -> Result<Axiom, Diagnostic> {
        let items = node
            .list()
            .ok_or_else(|| self.parse_error(node, "公理必须是 Head(...) 形式"))?;
        let keyword = items
            .first()
            .and_then(Node::atom)
            .map(str::to_string)
            .ok_or_else(|| self.parse_error(node, "公理列表的第一个元素必须是关键字"))?;

        // 公理级注解：`SubClassOf(Annotation(..) ..)`
        let mut annotations: Annotations = Vec::new();
        let mut rest = &items[1..];
        while let Some(first) = rest.first() {
            if first.head() == Some("Annotation") {
                annotations.push(self.annotation(first)?);
                rest = &rest[1..];
            } else {
                break;
            }
        }

        let kind = self.axiom_kind(node, &keyword, rest)?;
        Ok(Axiom { annotations, kind })
    }

    fn axiom_kind(
        &self,
        node: &Node,
        keyword: &str,
        ops: &[Node],
    ) -> Result<AxiomKind, Diagnostic> {
        let want = |n: usize| -> Result<(), Diagnostic> {
            if ops.len() == n {
                Ok(())
            } else {
                Err(self.parse_error(
                    node,
                    format!("{keyword} 需要 {n} 个操作数，实际 {} 个", ops.len()),
                ))
            }
        };
        let at_least = |n: usize| -> Result<(), Diagnostic> {
            if ops.len() >= n {
                Ok(())
            } else {
                Err(self.parse_error(
                    node,
                    format!("{keyword} 至少需要 {n} 个操作数，实际 {} 个", ops.len()),
                ))
            }
        };

        match keyword {
            "SubClassOf" => {
                want(2)?;
                Ok(AxiomKind::SubClassOf(
                    self.class_expression(&ops[0])?,
                    self.class_expression(&ops[1])?,
                ))
            }
            "EquivalentClasses" => {
                at_least(2)?;
                Ok(AxiomKind::EquivalentClasses(
                    ops.iter()
                        .map(|n| self.class_expression(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "DisjointClasses" => {
                at_least(2)?;
                Ok(AxiomKind::DisjointClasses(
                    ops.iter()
                        .map(|n| self.class_expression(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "DisjointUnion" => {
                at_least(3)?;
                Ok(AxiomKind::DisjointUnion(
                    self.resolve(&ops[0])?,
                    ops[1..]
                        .iter()
                        .map(|n| self.class_expression(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "SubObjectPropertyOf" => {
                want(2)?;
                let chain = match ops[0].head() {
                    Some("ObjectPropertyChain") => {
                        let items = ops[0].list().unwrap_or(&[]);
                        let members = &items[1..];
                        if members.is_empty() {
                            return Err(self.parse_error(
                                &ops[0],
                                "ObjectPropertyChain 至少要有 1 个属性",
                            ));
                        }
                        members
                            .iter()
                            .map(|n| self.property_expression(n))
                            .collect::<Result<Vec<_>, _>>()?
                    }
                    _ => vec![self.property_expression(&ops[0])?],
                };
                Ok(AxiomKind::SubObjectPropertyOf(
                    chain,
                    self.property_expression(&ops[1])?,
                ))
            }
            "EquivalentObjectProperties" => {
                at_least(2)?;
                Ok(AxiomKind::EquivalentObjectProperties(
                    ops.iter()
                        .map(|n| self.property_expression(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "DisjointObjectProperties" => {
                at_least(2)?;
                Ok(AxiomKind::DisjointObjectProperties(
                    ops.iter()
                        .map(|n| self.property_expression(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "InverseObjectProperties" => {
                want(2)?;
                Ok(AxiomKind::InverseObjectProperties(
                    self.property_expression(&ops[0])?,
                    self.property_expression(&ops[1])?,
                ))
            }
            "ObjectPropertyDomain" => {
                want(2)?;
                Ok(AxiomKind::ObjectPropertyDomain(
                    self.property_expression(&ops[0])?,
                    self.class_expression(&ops[1])?,
                ))
            }
            "ObjectPropertyRange" => {
                want(2)?;
                Ok(AxiomKind::ObjectPropertyRange(
                    self.property_expression(&ops[0])?,
                    self.class_expression(&ops[1])?,
                ))
            }
            "FunctionalObjectProperty" => {
                want(1)?;
                Ok(AxiomKind::FunctionalObjectProperty(
                    self.property_expression(&ops[0])?,
                ))
            }
            "InverseFunctionalObjectProperty" => {
                want(1)?;
                Ok(AxiomKind::InverseFunctionalObjectProperty(
                    self.property_expression(&ops[0])?,
                ))
            }
            "ReflexiveObjectProperty" => {
                want(1)?;
                Ok(AxiomKind::ReflexiveObjectProperty(
                    self.property_expression(&ops[0])?,
                ))
            }
            "IrreflexiveObjectProperty" => {
                want(1)?;
                Ok(AxiomKind::IrreflexiveObjectProperty(
                    self.property_expression(&ops[0])?,
                ))
            }
            "SymmetricObjectProperty" => {
                want(1)?;
                Ok(AxiomKind::SymmetricObjectProperty(
                    self.property_expression(&ops[0])?,
                ))
            }
            "AsymmetricObjectProperty" => {
                want(1)?;
                Ok(AxiomKind::AsymmetricObjectProperty(
                    self.property_expression(&ops[0])?,
                ))
            }
            "TransitiveObjectProperty" => {
                want(1)?;
                Ok(AxiomKind::TransitiveObjectProperty(
                    self.property_expression(&ops[0])?,
                ))
            }
            "SubDataPropertyOf" => {
                want(2)?;
                Ok(AxiomKind::SubDataPropertyOf(
                    self.resolve(&ops[0])?,
                    self.resolve(&ops[1])?,
                ))
            }
            "EquivalentDataProperties" => {
                at_least(2)?;
                Ok(AxiomKind::EquivalentDataProperties(
                    ops.iter()
                        .map(|n| self.resolve(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "DisjointDataProperties" => {
                at_least(2)?;
                Ok(AxiomKind::DisjointDataProperties(
                    ops.iter()
                        .map(|n| self.resolve(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "DataPropertyDomain" => {
                want(2)?;
                Ok(AxiomKind::DataPropertyDomain(
                    self.resolve(&ops[0])?,
                    self.class_expression(&ops[1])?,
                ))
            }
            "DataPropertyRange" => {
                want(2)?;
                Ok(AxiomKind::DataPropertyRange(
                    self.resolve(&ops[0])?,
                    self.data_range(&ops[1])?,
                ))
            }
            "FunctionalDataProperty" => {
                want(1)?;
                Ok(AxiomKind::FunctionalDataProperty(self.resolve(&ops[0])?))
            }
            "DatatypeDefinition" => {
                want(2)?;
                Ok(AxiomKind::DatatypeDefinition(
                    self.resolve(&ops[0])?,
                    self.data_range(&ops[1])?,
                ))
            }
            // `HasKey( CE ( OPE* ) ( DPE* ) )`：两个括号列表是**不同的语法位置**，
            // 分别按对象属性 / 数据属性解释（压扁成一条字符串会把两端弄混）。
            "HasKey" => {
                want(3)?;
                let class = self.class_expression(&ops[0])?;
                let object_properties = self
                    .bare_list(&ops[1], "HasKey", "对象属性列表")?
                    .iter()
                    .map(|n| self.property_expression(n))
                    .collect::<Result<Vec<_>, _>>()?;
                let data_properties = self
                    .bare_list(&ops[2], "HasKey", "数据属性列表")?
                    .iter()
                    .map(|n| self.resolve(n))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(AxiomKind::HasKey(
                    class,
                    object_properties,
                    data_properties,
                ))
            }
            "ClassAssertion" => {
                want(2)?;
                Ok(AxiomKind::ClassAssertion(
                    self.class_expression(&ops[0])?,
                    self.individual(&ops[1])?,
                ))
            }
            "ObjectPropertyAssertion" => {
                want(3)?;
                Ok(AxiomKind::ObjectPropertyAssertion(
                    self.property_expression(&ops[0])?,
                    self.individual(&ops[1])?,
                    self.individual(&ops[2])?,
                ))
            }
            "NegativeObjectPropertyAssertion" => {
                want(3)?;
                Ok(AxiomKind::NegativeObjectPropertyAssertion(
                    self.property_expression(&ops[0])?,
                    self.individual(&ops[1])?,
                    self.individual(&ops[2])?,
                ))
            }
            "NegativeDataPropertyAssertion" => {
                want(3)?;
                Ok(AxiomKind::NegativeDataPropertyAssertion(
                    self.resolve(&ops[0])?,
                    self.individual(&ops[1])?,
                    self.literal(&ops[2])?,
                ))
            }
            "DataPropertyAssertion" => {
                want(3)?;
                Ok(AxiomKind::DataPropertyAssertion(
                    self.resolve(&ops[0])?,
                    self.individual(&ops[1])?,
                    self.literal(&ops[2])?,
                ))
            }
            "SameIndividual" => {
                at_least(2)?;
                Ok(AxiomKind::SameIndividual(
                    ops.iter()
                        .map(|n| self.individual(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "DifferentIndividuals" => {
                at_least(2)?;
                Ok(AxiomKind::DifferentIndividuals(
                    ops.iter()
                        .map(|n| self.individual(n))
                        .collect::<Result<Vec<_>, _>>()?,
                ))
            }
            "AnnotationAssertion" => {
                want(3)?;
                Ok(AxiomKind::AnnotationAssertion(
                    self.resolve(&ops[0])?,
                    self.annotation_subject(&ops[1])?,
                    self.annotation_value(&ops[2])?,
                ))
            }
            "Declaration" => {
                want(1)?;
                Ok(AxiomKind::Declaration(self.entity(&ops[0])?))
            }
            other => Err(self
                .ref_error(
                    node,
                    other,
                    format!(
                        "'{other}' 不在 02 §19.2 的 34 种公理结构内：本产品只做结构读写，\
                         不做推理；需要该公理形态请扩充模型，不要静默丢弃"
                    ),
                )
                .with_hint(
                    "改用已建模的 34 种公理；或先扩充 model::AxiomKind 再导出给 ELK/HermiT（NG-01：本产品不做推理）",
                )),
        }
    }

    fn entity(&self, node: &Node) -> Result<Entity, Diagnostic> {
        let items = node
            .list()
            .ok_or_else(|| self.parse_error(node, "Declaration 的操作数必须是 <kind>(<iri>)"))?;
        let kind_keyword = items
            .first()
            .and_then(Node::atom)
            .map(str::to_string)
            .ok_or_else(|| self.parse_error(node, "实体种类必须是关键字"))?;
        if items.len() != 2 {
            return Err(self.parse_error(
                node,
                format!("{kind_keyword}(...) 需要 1 个 IRI，实际 {} 个", items.len() - 1),
            ));
        }
        let iri = self.resolve(&items[1])?;
        match kind_keyword.as_str() {
            "Class" => Ok(Entity::Class(iri)),
            "ObjectProperty" => Ok(Entity::ObjectProperty(iri)),
            "DataProperty" => Ok(Entity::DataProperty(iri)),
            "AnnotationProperty" => Ok(Entity::AnnotationProperty(iri)),
            "NamedIndividual" => Ok(Entity::NamedIndividual(iri)),
            "Datatype" => Ok(Entity::Datatype(iri)),
            other => Err(self.ref_error(
                node,
                other,
                format!("'{other}' 不是 OWL 2 的 6 种实体之一"),
            )),
        }
    }
}

// ---------------------------------------------------------------------------
// 读
// ---------------------------------------------------------------------------

/// 读 Functional Syntax 文档（默认 `require_declared = true`）。
///
/// 失败时返回**非空**诊断列表（R3）；成功时不会有被丢弃的公理。
///
/// **读出即规范化**：返回前调用 [`Ontology::canonicalize`]，所以公理顺序是
/// `(类型, 主语, 谓词, 对象)` 的字典序，而不是文档里的书写顺序（R4：写出顺序必须与
/// 输入无关）。因此 `read_functional(write_functional_string(&m)) == m.canonicalize()`。
pub fn read_functional(src: &str, file: &str) -> Result<Ontology, Vec<Diagnostic>> {
    read_functional_with_options(src, file, &ReadOptions::default())
}

/// 读 Functional Syntax 文档（可配置是否要求 IRI 已声明）。
pub fn read_functional_with_options(
    src: &str,
    file: &str,
    options: &ReadOptions,
) -> Result<Ontology, Vec<Diagnostic>> {
    let tokens = tokenize(src, file).map_err(|d| vec![d])?;
    let mut parser = Parser::new(tokens, file);
    let nodes = parser.parse_all().map_err(|d| vec![d])?;

    let mut prefixes = builtin_prefixes();
    let mut ontology_node: Option<&Node> = None;
    let mut diags: Vec<Diagnostic> = Vec::new();

    for node in &nodes {
        match node.head() {
            Some("Prefix") => {
                let items = node.list().unwrap_or(&[]);
                if items.len() != 3 {
                    diags.push(parse_error(
                        file,
                        node.line,
                        node.col,
                        "Prefix(...) 需要 2 个操作数（'name:=' 与 <iri>）",
                    ));
                    continue;
                }
                let Some(atom) = items[1].atom() else {
                    diags.push(parse_error(
                        file,
                        items[1].line,
                        items[1].col,
                        "Prefix 的名称必须是 'name:=' 形式",
                    ));
                    continue;
                };
                let Some(name) = atom.strip_suffix(":=") else {
                    diags.push(parse_error(
                        file,
                        items[1].line,
                        items[1].col,
                        format!("Prefix 的名称 '{atom}' 必须以 ':=' 结尾"),
                    ));
                    continue;
                };
                let NodeKind::Iri(base) = &items[2].kind else {
                    diags.push(parse_error(
                        file,
                        items[2].line,
                        items[2].col,
                        "Prefix 的取值必须是 <iri>",
                    ));
                    continue;
                };
                prefixes.insert(name.to_string(), base.clone());
            }
            Some("Ontology") => {
                if ontology_node.is_some() {
                    diags.push(parse_error(
                        file,
                        node.line,
                        node.col,
                        "一个文档只能有 1 个 Ontology(...)",
                    ));
                } else {
                    ontology_node = Some(node);
                }
            }
            _ => diags.push(parse_error(
                file,
                node.line,
                node.col,
                "顶层只允许 Prefix(...) 与 Ontology(...)",
            )),
        }
    }

    if !diags.is_empty() {
        return Err(diags);
    }

    let Some(ontology_node) = ontology_node else {
        return Err(vec![parse_error(
            file,
            1,
            1,
            "缺少 Ontology(...)：文档里没有本体",
        )]);
    };

    let interp = Interp {
        file,
        prefixes,
        sites: std::cell::RefCell::new(BTreeMap::new()),
    };
    let items = ontology_node.list().unwrap_or(&[]);
    let mut rest = &items[1..];

    // 本体 IRI / 版本 IRI：按规范顺序，前两个 IRI 位置。
    let iri = match rest.first().map(|n| &n.kind) {
        Some(NodeKind::Iri(_)) => {
            let iri = interp.resolve(&rest[0]).map_err(one)?;
            rest = &rest[1..];
            iri
        }
        _ => {
            return Err(vec![parse_error(
                file,
                ontology_node.line,
                ontology_node.col,
                "匿名本体（Ontology(...) 后没有 IRI）不在 02 §19.2 的结构模型内",
            )])
        }
    };
    let mut version_iri = None;
    if let Some(NodeKind::Iri(_)) = rest.first().map(|n| &n.kind) {
        version_iri = Some(interp.resolve(&rest[0]).map_err(one)?);
        rest = &rest[1..];
    }

    let mut ontology = Ontology {
        iri,
        version_iri,
        imports: Vec::new(),
        annotations: Vec::new(),
        axioms: Vec::new(),
    };

    for node in rest {
        match node.head() {
            Some("Import") => {
                let ops = interp.expect_operands(node, "Import", 1).map_err(one)?;
                ontology.imports.push(interp.resolve(&ops[0]).map_err(one)?);
            }
            Some("Annotation") => ontology.annotations.push(interp.annotation(node).map_err(one)?),
            _ => match interp.axiom(node) {
                Ok(axiom) => ontology.axioms.push(axiom),
                Err(d) => diags.push(d),
            },
        }
    }

    if !diags.is_empty() {
        return Err(diags);
    }

    if options.require_declared {
        diags.extend(undeclared_iri_diagnostics(&ontology, file, &interp.sites.borrow()));
    }

    if !diags.is_empty() {
        return Err(diags);
    }

    // 读出即规范化（R4）：公理按 `(类型, 主语, 谓词, 对象)`、imports 去重排序、
    // 注解按 key 排序。因此 `read(write(m))` 与 `m.canonicalize()` 逐字段相等，
    // 且与文档里的书写顺序无关。
    ontology.canonicalize();
    Ok(ontology)
}

/// 闭世界检查（§19.3）：用到但没 `Declaration(...)` 的 IRI。
fn undeclared_iri_diagnostics(
    ontology: &Ontology,
    file: &str,
    sites: &BTreeMap<String, (u32, u32)>,
) -> Vec<Diagnostic> {
    let mut declared: BTreeSet<String> = BTreeSet::new();
    for axiom in &ontology.axioms {
        if let AxiomKind::Declaration(entity) = &axiom.kind {
            declared.insert(entity.iri().to_string());
        }
        for annotation in &axiom.annotations {
            declared.insert(annotation.property.clone());
        }
    }
    for annotation in &ontology.annotations {
        declared.insert(annotation.property.clone());
    }

    let mut used: BTreeSet<String> = BTreeSet::new();
    for axiom in &ontology.axioms {
        walk_axiom_iris(axiom, &mut |iri, is_declaration_target| {
            if !is_declaration_target {
                used.insert(iri.to_string());
            }
        });
        for annotation in &axiom.annotations {
            walk_annotation_iris(annotation, &mut |iri| {
                used.insert(iri.to_string());
            });
        }
    }
    for annotation in &ontology.annotations {
        walk_annotation_iris(annotation, &mut |iri| {
            used.insert(iri.to_string());
        });
    }

    let mut diags = Vec::new();
    for iri in used {
        if declared.contains(&iri) || is_builtin_vocabulary(&iri) {
            continue;
        }
        let (line, col) = sites.get(&iri).copied().unwrap_or((1, 1));
        diags.push(
            diag(
                codes::REF_001,
                format!("IRI <{iri}> 被引用但未声明"),
            )
            .with_subject(iri.clone())
            .with_span(SourceSpan::new(file, line, col))
            .with_hint(
                "补一条 Declaration(...)，或用 ReadOptions{require_declared:false} 放宽（02 §19.3 闭世界）",
            ),
        );
    }
    diags
}

// ---------------------------------------------------------------------------
// IRI 遍历（读侧的闭世界检查、写侧的空 IRI 检查共用一份）
// ---------------------------------------------------------------------------

fn walk_class_expression_iris(expr: &ClassExpression, f: &mut dyn FnMut(&str)) {
    match expr {
        ClassExpression::Atomic(iri) => f(iri),
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            for item in items {
                walk_class_expression_iris(item, f);
            }
        }
        ClassExpression::ObjectComplementOf(inner) => walk_class_expression_iris(inner, f),
        ClassExpression::ObjectSomeValuesFrom(p, c)
        | ClassExpression::ObjectAllValuesFrom(p, c) => {
            f(p.iri());
            walk_class_expression_iris(c, f);
        }
        ClassExpression::ObjectMinCardinality {
            property, filler, ..
        }
        | ClassExpression::ObjectMaxCardinality {
            property, filler, ..
        }
        | ClassExpression::ObjectExactCardinality {
            property, filler, ..
        } => {
            f(property.iri());
            if let Some(inner) = filler {
                walk_class_expression_iris(inner, f);
            }
        }
        ClassExpression::ObjectHasValue(p, individual) => {
            f(p.iri());
            f(individual);
        }
        ClassExpression::ObjectOneOf(individuals) => {
            for individual in individuals {
                f(individual);
            }
        }
        ClassExpression::ObjectHasSelf(p) => f(p.iri()),
        ClassExpression::DataSomeValuesFrom(p, range)
        | ClassExpression::DataAllValuesFrom(p, range) => {
            f(p);
            walk_data_range_iris(range, f);
        }
        ClassExpression::DataMinCardinality {
            property, filler, ..
        }
        | ClassExpression::DataMaxCardinality {
            property, filler, ..
        }
        | ClassExpression::DataExactCardinality {
            property, filler, ..
        } => {
            f(property);
            if let Some(inner) = filler {
                walk_data_range_iris(inner, f);
            }
        }
        ClassExpression::DataHasValue(p, literal) => {
            f(p);
            walk_literal_iris(literal, f);
        }
    }
}

fn walk_data_range_iris(range: &DataRange, f: &mut dyn FnMut(&str)) {
    match range {
        DataRange::Datatype(iri) => f(iri),
        DataRange::DataIntersectionOf(items) | DataRange::DataUnionOf(items) => {
            for item in items {
                walk_data_range_iris(item, f);
            }
        }
        DataRange::DataComplementOf(inner) => walk_data_range_iris(inner, f),
        DataRange::DataOneOf(literals) => {
            for literal in literals {
                walk_literal_iris(literal, f);
            }
        }
        DataRange::DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            f(datatype);
            for restriction in restrictions {
                f(&restriction.facet);
                walk_literal_iris(&restriction.value, f);
            }
        }
    }
}

fn walk_literal_iris(literal: &Literal, f: &mut dyn FnMut(&str)) {
    if let Some(datatype) = &literal.datatype {
        f(datatype);
    }
}

fn walk_annotation_iris(annotation: &Annotation, f: &mut dyn FnMut(&str)) {
    f(&annotation.property);
    match &annotation.value {
        AnnotationValue::Iri(iri) | AnnotationValue::AnonymousIndividual(iri) => f(iri),
        AnnotationValue::Literal(literal) => walk_literal_iris(literal, f),
    }
    for nested in &annotation.annotations {
        walk_annotation_iris(nested, f);
    }
}

/// 遍历一条公理里出现的全部 IRI；`is_declaration_target` 为 `true` 表示该 IRI 是
/// `Declaration(...)` 的**被声明者**（不是"引用"）。
fn walk_axiom_iris(axiom: &Axiom, f: &mut dyn FnMut(&str, bool)) {
    walk_axiom_kind_iris(&axiom.kind, f);
}

fn walk_axiom_kind_iris(kind: &AxiomKind, f: &mut dyn FnMut(&str, bool)) {
    let mut used = |iri: &str| f(iri, false);
    match kind {
        AxiomKind::SubClassOf(sub, sup) => {
            walk_class_expression_iris(sub, &mut used);
            walk_class_expression_iris(sup, &mut used);
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            for item in items {
                walk_class_expression_iris(item, &mut used);
            }
        }
        AxiomKind::DisjointUnion(iri, items) => {
            used(iri);
            for item in items {
                walk_class_expression_iris(item, &mut used);
            }
        }
        AxiomKind::SubObjectPropertyOf(chain, sup) => {
            for member in chain {
                used(member.iri());
            }
            used(sup.iri());
        }
        AxiomKind::EquivalentObjectProperties(items) | AxiomKind::DisjointObjectProperties(items) => {
            for item in items {
                used(item.iri());
            }
        }
        AxiomKind::InverseObjectProperties(a, b) => {
            used(a.iri());
            used(b.iri());
        }
        AxiomKind::ObjectPropertyDomain(p, c) | AxiomKind::ObjectPropertyRange(p, c) => {
            used(p.iri());
            walk_class_expression_iris(c, &mut used);
        }
        AxiomKind::FunctionalObjectProperty(p)
        | AxiomKind::InverseFunctionalObjectProperty(p)
        | AxiomKind::ReflexiveObjectProperty(p)
        | AxiomKind::IrreflexiveObjectProperty(p)
        | AxiomKind::SymmetricObjectProperty(p)
        | AxiomKind::AsymmetricObjectProperty(p)
        | AxiomKind::TransitiveObjectProperty(p) => used(p.iri()),
        AxiomKind::SubDataPropertyOf(sub, sup) => {
            used(sub);
            used(sup);
        }
        AxiomKind::EquivalentDataProperties(items) | AxiomKind::DisjointDataProperties(items) => {
            for item in items {
                used(item);
            }
        }
        AxiomKind::DatatypeDefinition(datatype, range) => {
            used(datatype);
            walk_data_range_iris(range, &mut used);
        }
        AxiomKind::HasKey(class, object_properties, data_properties) => {
            walk_class_expression_iris(class, &mut used);
            for property in object_properties {
                used(property.iri());
            }
            for property in data_properties {
                used(property);
            }
        }
        AxiomKind::DataPropertyDomain(p, c) => {
            used(p);
            walk_class_expression_iris(c, &mut used);
        }
        AxiomKind::DataPropertyRange(p, range) => {
            used(p);
            walk_data_range_iris(range, &mut used);
        }
        AxiomKind::FunctionalDataProperty(p) => used(p),
        AxiomKind::ClassAssertion(c, individual) => {
            walk_class_expression_iris(c, &mut used);
            used(individual);
        }
        AxiomKind::ObjectPropertyAssertion(p, s, o) => {
            used(p.iri());
            used(s);
            used(o);
        }
        AxiomKind::NegativeObjectPropertyAssertion(p, s, o) => {
            used(p.iri());
            used(s);
            used(o);
        }
        AxiomKind::DataPropertyAssertion(p, s, literal) => {
            used(p);
            used(s);
            walk_literal_iris(literal, &mut used);
        }
        AxiomKind::NegativeDataPropertyAssertion(p, s, literal) => {
            used(p);
            used(s);
            walk_literal_iris(literal, &mut used);
        }
        AxiomKind::SameIndividual(items) | AxiomKind::DifferentIndividuals(items) => {
            for item in items {
                used(item);
            }
        }
        AxiomKind::AnnotationAssertion(p, s, v) => {
            used(p);
            match s {
                AnnotationSubject::Iri(iri) | AnnotationSubject::AnonymousIndividual(iri) => {
                    used(iri)
                }
            }
            match v {
                AnnotationValue::Iri(iri) | AnnotationValue::AnonymousIndividual(iri) => used(iri),
                AnnotationValue::Literal(literal) => walk_literal_iris(literal, &mut used),
            }
        }
        AxiomKind::Declaration(entity) => f(entity.iri(), true),
    }
}

// ---------------------------------------------------------------------------
// 写
// ---------------------------------------------------------------------------

/// IRI 是否可以写进 `<...>`（空、相对、含空白/尖括号都不行）。
fn is_writable_iri(iri: &str) -> bool {
    !iri.is_empty()
        && iri.contains(':')
        && !iri.starts_with("_:")
        && !iri.chars().any(|c| c.is_whitespace() || c == '<' || c == '>' || c == '"')
}

fn export_error(subject: impl Into<String>, message: impl Into<String>, hint: &str) -> Diagnostic {
    diag(codes::EXPORT_001, message)
        .with_subject(subject)
        .with_hint(hint)
}

fn validate_literal(literal: &Literal, diags: &mut Vec<Diagnostic>) {
    if !literal.is_well_formed() {
        diags.push(export_error(
            literal.key(),
            "字面量同时带 datatype 与 language，写出来不是合法 OWL 2",
            "去掉其中一个（xsd:string 用省略 datatype 表达）",
        ));
    }
    if let Some(datatype) = &literal.datatype {
        if !is_writable_iri(datatype) {
            diags.push(export_error(
                datatype.clone(),
                format!("字面量的数据类型 IRI <{datatype}> 写不出来"),
                "给绝对 IRI（含 ':'，不含空白与尖括号）",
            ));
        }
    }
}

fn validate_annotation(annotation: &Annotation, diags: &mut Vec<Diagnostic>) {
    if !is_writable_iri(&annotation.property) {
        diags.push(export_error(
            annotation.property.clone(),
            format!("注解属性 IRI <{}> 写不出来", annotation.property),
            "给绝对 IRI",
        ));
    }
    if let AnnotationValue::Literal(literal) = &annotation.value {
        validate_literal(literal, diags);
    }
    for nested in &annotation.annotations {
        validate_annotation(nested, diags);
    }
}

fn validate_axiom(axiom: &Axiom, diags: &mut Vec<Diagnostic>) {
    for annotation in &axiom.annotations {
        validate_annotation(annotation, diags);
    }

    // 空/相对/不可写 IRI
    walk_axiom_iris(axiom, &mut |iri, _| {
        if !is_writable_iri(iri) {
            diags.push(export_error(
                iri.to_string(),
                format!("IRI <{iri}> 写不出 Functional Syntax"),
                "空、相对（不含 ':'）、含空白或尖括号的 IRI 都不写（R3：不静默丢）",
            ));
        }
    });

    // 操作数个数（Functional Syntax 的 n≥2 约束）
    let at_least = |items: usize, min: usize, tag: &str, diags: &mut Vec<Diagnostic>| {
        if items < min {
            diags.push(export_error(
                tag,
                format!("{tag} 至少需要 {min} 个操作数，实际 {items} 个"),
                "补齐操作数；只有一个成员的对称公理没有 OWL 2 语义",
            ));
        }
    };
    match &axiom.kind {
        AxiomKind::EquivalentClasses(items) => at_least(items.len(), 2, "EquivalentClasses", diags),
        AxiomKind::DisjointClasses(items) => at_least(items.len(), 2, "DisjointClasses", diags),
        AxiomKind::DisjointUnion(_, items) => at_least(items.len(), 2, "DisjointUnion", diags),
        AxiomKind::EquivalentObjectProperties(items) => {
            at_least(items.len(), 2, "EquivalentObjectProperties", diags)
        }
        AxiomKind::DisjointObjectProperties(items) => {
            at_least(items.len(), 2, "DisjointObjectProperties", diags)
        }
        AxiomKind::EquivalentDataProperties(items) => {
            at_least(items.len(), 2, "EquivalentDataProperties", diags)
        }
        AxiomKind::DisjointDataProperties(items) => {
            at_least(items.len(), 2, "DisjointDataProperties", diags)
        }
        AxiomKind::SameIndividual(items) => at_least(items.len(), 2, "SameIndividual", diags),
        AxiomKind::DifferentIndividuals(items) => {
            at_least(items.len(), 2, "DifferentIndividuals", diags)
        }
        AxiomKind::SubObjectPropertyOf(chain, _) => {
            at_least(chain.len(), 1, "SubObjectPropertyOf", diags)
        }
        _ => {}
    }

    // 类表达式/数据范围内部的操作数个数
    match &axiom.kind {
        AxiomKind::SubClassOf(sub, sup) => {
            validate_class_expression(sub, diags);
            validate_class_expression(sup, diags);
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            for item in items {
                validate_class_expression(item, diags);
            }
        }
        AxiomKind::DisjointUnion(_, items) => {
            for item in items {
                validate_class_expression(item, diags);
            }
        }
        AxiomKind::ObjectPropertyDomain(_, c) | AxiomKind::ObjectPropertyRange(_, c) => {
            validate_class_expression(c, diags);
        }
        AxiomKind::DataPropertyDomain(_, c) => validate_class_expression(c, diags),
        AxiomKind::DataPropertyRange(_, range) => validate_data_range(range, diags),
        AxiomKind::DatatypeDefinition(_, range) => validate_data_range(range, diags),
        AxiomKind::HasKey(class, _, _) => validate_class_expression(class, diags),
        AxiomKind::NegativeDataPropertyAssertion(_, _, literal) => validate_literal(literal, diags),
        AxiomKind::ClassAssertion(c, _) => validate_class_expression(c, diags),
        _ => {}
    }
}

fn validate_class_expression(expr: &ClassExpression, diags: &mut Vec<Diagnostic>) {
    match expr {
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    "ObjectIntersectionOf/ObjectUnionOf",
                    format!("交/并至少需要 2 个操作数，实际 {} 个", items.len()),
                    "只有一个成员的并/交没有 OWL 2 语义",
                ));
            }
            for item in items {
                validate_class_expression(item, diags);
            }
        }
        ClassExpression::ObjectComplementOf(inner) => validate_class_expression(inner, diags),
        ClassExpression::ObjectSomeValuesFrom(_, c)
        | ClassExpression::ObjectAllValuesFrom(_, c) => validate_class_expression(c, diags),
        ClassExpression::ObjectMinCardinality { filler, .. }
        | ClassExpression::ObjectMaxCardinality { filler, .. }
        | ClassExpression::ObjectExactCardinality { filler, .. } => {
            if let Some(inner) = filler {
                validate_class_expression(inner, diags);
            }
        }
        ClassExpression::DataSomeValuesFrom(_, range)
        | ClassExpression::DataAllValuesFrom(_, range) => validate_data_range(range, diags),
        ClassExpression::DataMinCardinality { filler, .. }
        | ClassExpression::DataMaxCardinality { filler, .. }
        | ClassExpression::DataExactCardinality { filler, .. } => {
            if let Some(inner) = filler {
                validate_data_range(inner, diags);
            }
        }
        ClassExpression::DataHasValue(_, literal) => validate_literal(literal, diags),
        ClassExpression::ObjectOneOf(individuals) => {
            if individuals.is_empty() {
                diags.push(export_error(
                    "ObjectOneOf",
                    "ObjectOneOf 至少需要 1 个个体",
                    "空枚举类没有 OWL 2 语义（要表达空类请用 owl:Nothing）",
                ));
            }
        }
        ClassExpression::Atomic(_) | ClassExpression::ObjectHasValue(..) => {}
        ClassExpression::ObjectHasSelf(_) => {}
    }
}

fn validate_data_range(range: &DataRange, diags: &mut Vec<Diagnostic>) {
    match range {
        DataRange::Datatype(_) => {}
        DataRange::DataIntersectionOf(items) | DataRange::DataUnionOf(items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    "DataIntersectionOf/DataUnionOf",
                    format!("数据范围的交/并至少需要 2 个操作数，实际 {} 个", items.len()),
                    "补齐操作数",
                ));
            }
            for item in items {
                validate_data_range(item, diags);
            }
        }
        DataRange::DataComplementOf(inner) => validate_data_range(inner, diags),
        DataRange::DataOneOf(literals) => {
            if literals.is_empty() {
                diags.push(export_error(
                    "DataOneOf",
                    "DataOneOf 至少需要 1 个字面量",
                    "空枚举没有 OWL 2 语义",
                ));
            }
            for literal in literals {
                validate_literal(literal, diags);
            }
        }
        DataRange::DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            if !is_writable_iri(datatype) {
                diags.push(export_error(
                    datatype.clone(),
                    format!("数据类型 IRI <{datatype}> 写不出来"),
                    "给绝对 IRI",
                ));
            }
            if restrictions.is_empty() {
                diags.push(export_error(
                    "DatatypeRestriction",
                    "DatatypeRestriction 至少需要 1 个 facet 限制",
                    "去掉它，直接写数据类型 IRI",
                ));
            }
            for restriction in restrictions {
                if !is_writable_iri(&restriction.facet) {
                    diags.push(export_error(
                        restriction.facet.clone(),
                        format!("facet IRI <{}> 写不出来", restriction.facet),
                        "给绝对 IRI",
                    ));
                }
                validate_literal(&restriction.value, diags);
            }
        }
    }
}

fn render_iri(iri: &str) -> String {
    format!("<{iri}>")
}

fn escape_literal(lexical: &str) -> String {
    let mut out = String::with_capacity(lexical.len() + 2);
    for c in lexical.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn render_literal(literal: &Literal) -> String {
    let mut s = format!("\"{}\"", escape_literal(&literal.lexical));
    if let Some(tag) = &literal.language {
        s.push('@');
        s.push_str(tag);
    } else if let Some(datatype) = &literal.datatype {
        s.push_str("^^");
        s.push_str(&render_iri(datatype));
    }
    s
}

fn render_property_expression(p: &PropertyExpression) -> String {
    match p {
        PropertyExpression::ObjectProperty(iri) => render_iri(iri),
        PropertyExpression::ObjectInverseOf(iri) => {
            format!("ObjectInverseOf({})", render_iri(iri))
        }
    }
}

fn render_data_range(range: &DataRange) -> String {
    let join = |items: &[DataRange], head: &str| {
        let parts: Vec<String> = items.iter().map(render_data_range).collect();
        format!("{head}({})", parts.join(" "))
    };
    match range {
        DataRange::Datatype(iri) => render_iri(iri),
        DataRange::DataIntersectionOf(items) => join(items, "DataIntersectionOf"),
        DataRange::DataUnionOf(items) => join(items, "DataUnionOf"),
        DataRange::DataComplementOf(inner) => {
            format!("DataComplementOf({})", render_data_range(inner))
        }
        DataRange::DataOneOf(literals) => {
            let parts: Vec<String> = literals.iter().map(render_literal).collect();
            format!("DataOneOf({})", parts.join(" "))
        }
        DataRange::DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            let mut parts = vec![render_iri(datatype)];
            for restriction in restrictions {
                parts.push(render_iri(&restriction.facet));
                parts.push(render_literal(&restriction.value));
            }
            format!("DatatypeRestriction({})", parts.join(" "))
        }
    }
}

fn render_class_expression(expr: &ClassExpression) -> String {
    match expr {
        ClassExpression::Atomic(iri) => render_iri(iri),
        ClassExpression::ObjectIntersectionOf(items) => {
            let parts: Vec<String> = items.iter().map(render_class_expression).collect();
            format!("ObjectIntersectionOf({})", parts.join(" "))
        }
        ClassExpression::ObjectUnionOf(items) => {
            let parts: Vec<String> = items.iter().map(render_class_expression).collect();
            format!("ObjectUnionOf({})", parts.join(" "))
        }
        ClassExpression::ObjectComplementOf(inner) => {
            format!("ObjectComplementOf({})", render_class_expression(inner))
        }
        ClassExpression::ObjectSomeValuesFrom(p, c) => format!(
            "ObjectSomeValuesFrom({} {})",
            render_property_expression(p),
            render_class_expression(c)
        ),
        ClassExpression::ObjectAllValuesFrom(p, c) => format!(
            "ObjectAllValuesFrom({} {})",
            render_property_expression(p),
            render_class_expression(c)
        ),
        ClassExpression::ObjectMinCardinality {
            n,
            property,
            filler,
        } => cardinality_text("ObjectMinCardinality", *n, property, filler.as_deref()),
        ClassExpression::ObjectMaxCardinality {
            n,
            property,
            filler,
        } => cardinality_text("ObjectMaxCardinality", *n, property, filler.as_deref()),
        ClassExpression::ObjectExactCardinality {
            n,
            property,
            filler,
        } => cardinality_text("ObjectExactCardinality", *n, property, filler.as_deref()),
        ClassExpression::ObjectHasValue(p, individual) => format!(
            "ObjectHasValue({} {})",
            render_property_expression(p),
            render_iri(individual)
        ),
        ClassExpression::ObjectOneOf(individuals) => format!(
            "ObjectOneOf({})",
            individuals.iter().map(|i| render_iri(i)).collect::<Vec<_>>().join(" ")
        ),
        ClassExpression::ObjectHasSelf(p) => {
            format!("ObjectHasSelf({})", render_property_expression(p))
        }
        ClassExpression::DataSomeValuesFrom(p, range) => format!(
            "DataSomeValuesFrom({} {})",
            render_iri(p),
            render_data_range(range)
        ),
        ClassExpression::DataAllValuesFrom(p, range) => format!(
            "DataAllValuesFrom({} {})",
            render_iri(p),
            render_data_range(range)
        ),
        ClassExpression::DataMinCardinality {
            n,
            property,
            filler,
        } => data_cardinality_text("DataMinCardinality", *n, property, filler.as_deref()),
        ClassExpression::DataMaxCardinality {
            n,
            property,
            filler,
        } => data_cardinality_text("DataMaxCardinality", *n, property, filler.as_deref()),
        ClassExpression::DataExactCardinality {
            n,
            property,
            filler,
        } => data_cardinality_text("DataExactCardinality", *n, property, filler.as_deref()),
        ClassExpression::DataHasValue(p, literal) => format!(
            "DataHasValue({} {})",
            render_iri(p),
            render_literal(literal)
        ),
    }
}

fn cardinality_text(
    head: &str,
    n: u32,
    property: &PropertyExpression,
    filler: Option<&ClassExpression>,
) -> String {
    match filler {
        Some(inner) => format!(
            "{head}({n} {} {})",
            render_property_expression(property),
            render_class_expression(inner)
        ),
        None => format!("{head}({n} {})", render_property_expression(property)),
    }
}

fn data_cardinality_text(
    head: &str,
    n: u32,
    property: &DataPropertyExpression,
    filler: Option<&DataRange>,
) -> String {
    match filler {
        Some(inner) => format!("{head}({n} {} {})", render_iri(property), render_data_range(inner)),
        None => format!("{head}({n} {})", render_iri(property)),
    }
}

fn render_annotation(annotation: &Annotation) -> String {
    let mut parts: Vec<String> = annotation.annotations.iter().map(render_annotation).collect();
    parts.push(render_iri(&annotation.property));
    parts.push(match &annotation.value {
        AnnotationValue::Iri(iri) => render_iri(iri),
        AnnotationValue::Literal(literal) => render_literal(literal),
        AnnotationValue::AnonymousIndividual(id) => format!("_:{id}"),
    });
    format!("Annotation({})", parts.join(" "))
}

fn render_axiom_kind(kind: &AxiomKind) -> String {
    let ce = render_class_expression;
    let pe = render_property_expression;
    let iri = render_iri;
    match kind {
        AxiomKind::SubClassOf(sub, sup) => {
            format!("SubClassOf({} {})", ce(sub), ce(sup))
        }
        AxiomKind::EquivalentClasses(items) => format!(
            "EquivalentClasses({})",
            items.iter().map(ce).collect::<Vec<_>>().join(" ")
        ),
        AxiomKind::DisjointClasses(items) => format!(
            "DisjointClasses({})",
            items.iter().map(ce).collect::<Vec<_>>().join(" ")
        ),
        AxiomKind::DisjointUnion(class, items) => {
            let mut parts = vec![iri(class)];
            parts.extend(items.iter().map(ce));
            format!("DisjointUnion({})", parts.join(" "))
        }
        AxiomKind::SubObjectPropertyOf(chain, sup) => {
            let first = if chain.len() == 1 {
                pe(&chain[0])
            } else {
                format!(
                    "ObjectPropertyChain({})",
                    chain.iter().map(pe).collect::<Vec<_>>().join(" ")
                )
            };
            format!("SubObjectPropertyOf({first} {})", pe(sup))
        }
        AxiomKind::EquivalentObjectProperties(items) => format!(
            "EquivalentObjectProperties({})",
            items.iter().map(pe).collect::<Vec<_>>().join(" ")
        ),
        AxiomKind::DisjointObjectProperties(items) => format!(
            "DisjointObjectProperties({})",
            items.iter().map(pe).collect::<Vec<_>>().join(" ")
        ),
        AxiomKind::InverseObjectProperties(a, b) => {
            format!("InverseObjectProperties({} {})", pe(a), pe(b))
        }
        AxiomKind::ObjectPropertyDomain(p, c) => {
            format!("ObjectPropertyDomain({} {})", pe(p), ce(c))
        }
        AxiomKind::ObjectPropertyRange(p, c) => {
            format!("ObjectPropertyRange({} {})", pe(p), ce(c))
        }
        AxiomKind::FunctionalObjectProperty(p) => {
            format!("FunctionalObjectProperty({})", pe(p))
        }
        AxiomKind::InverseFunctionalObjectProperty(p) => {
            format!("InverseFunctionalObjectProperty({})", pe(p))
        }
        AxiomKind::ReflexiveObjectProperty(p) => {
            format!("ReflexiveObjectProperty({})", pe(p))
        }
        AxiomKind::IrreflexiveObjectProperty(p) => {
            format!("IrreflexiveObjectProperty({})", pe(p))
        }
        AxiomKind::SymmetricObjectProperty(p) => {
            format!("SymmetricObjectProperty({})", pe(p))
        }
        AxiomKind::AsymmetricObjectProperty(p) => {
            format!("AsymmetricObjectProperty({})", pe(p))
        }
        AxiomKind::TransitiveObjectProperty(p) => {
            format!("TransitiveObjectProperty({})", pe(p))
        }
        AxiomKind::SubDataPropertyOf(sub, sup) => {
            format!("SubDataPropertyOf({} {})", iri(sub), iri(sup))
        }
        AxiomKind::EquivalentDataProperties(items) => format!(
            "EquivalentDataProperties({})",
            items.iter().map(|i| iri(i)).collect::<Vec<_>>().join(" ")
        ),
        AxiomKind::DisjointDataProperties(items) => format!(
            "DisjointDataProperties({})",
            items.iter().map(|i| iri(i)).collect::<Vec<_>>().join(" ")
        ),
        AxiomKind::DatatypeDefinition(datatype, range) => format!(
            "DatatypeDefinition({} {})",
            iri(datatype),
            render_data_range(range)
        ),
        AxiomKind::HasKey(class, object_properties, data_properties) => {
            let ope = object_properties.iter().map(pe).collect::<Vec<_>>().join(" ");
            let dpe = data_properties.iter().map(|i| iri(i)).collect::<Vec<_>>().join(" ");
            // `HasKey( CE ( OPE* ) ( DPE* ) )`：两个列表各写一对括号（空列表写 `()`），
            // 否则读侧面分不出哪端是对象属性。
            format!("HasKey({} ({ope}) ({dpe}))", ce(class))
        }
        AxiomKind::DataPropertyDomain(p, c) => {
            format!("DataPropertyDomain({} {})", iri(p), ce(c))
        }
        AxiomKind::DataPropertyRange(p, r) => {
            format!("DataPropertyRange({} {})", iri(p), render_data_range(r))
        }
        AxiomKind::FunctionalDataProperty(p) => format!("FunctionalDataProperty({})", iri(p)),
        AxiomKind::ClassAssertion(c, individual) => {
            format!("ClassAssertion({} {})", ce(c), iri(individual))
        }
        AxiomKind::ObjectPropertyAssertion(p, s, o) => {
            format!("ObjectPropertyAssertion({} {} {})", pe(p), iri(s), iri(o))
        }
        AxiomKind::NegativeObjectPropertyAssertion(p, s, o) => {
            format!(
                "NegativeObjectPropertyAssertion({} {} {})",
                pe(p),
                iri(s),
                iri(o)
            )
        }
        AxiomKind::NegativeDataPropertyAssertion(p, s, literal) => format!(
            "NegativeDataPropertyAssertion({} {} {})",
            iri(p),
            iri(s),
            render_literal(literal)
        ),
        AxiomKind::DataPropertyAssertion(p, s, literal) => format!(
            "DataPropertyAssertion({} {} {})",
            iri(p),
            iri(s),
            render_literal(literal)
        ),
        AxiomKind::SameIndividual(items) => format!(
            "SameIndividual({})",
            items.iter().map(|i| iri(i)).collect::<Vec<_>>().join(" ")
        ),
        AxiomKind::DifferentIndividuals(items) => format!(
            "DifferentIndividuals({})",
            items.iter().map(|i| iri(i)).collect::<Vec<_>>().join(" ")
        ),
        AxiomKind::AnnotationAssertion(p, subject, value) => {
            let subject = match subject {
                AnnotationSubject::Iri(i) => iri(i),
                AnnotationSubject::AnonymousIndividual(id) => format!("_:{id}"),
            };
            let value = match value {
                AnnotationValue::Iri(i) => iri(i),
                AnnotationValue::Literal(literal) => render_literal(literal),
                AnnotationValue::AnonymousIndividual(id) => format!("_:{id}"),
            };
            format!("AnnotationAssertion({} {subject} {value})", iri(p))
        }
        AxiomKind::Declaration(entity) => format!(
            "Declaration({}({}))",
            entity.kind().as_str(),
            iri(entity.iri())
        ),
    }
}

fn render_axiom(axiom: &Axiom) -> String {
    let rendered = render_axiom_kind(&axiom.kind);
    if axiom.annotations.is_empty() {
        return rendered;
    }
    // 有注解时整个公理仍是一行：`Tag(Annotation(...) 操作数 …)`
    //
    // 只剥掉**恰好一层**外层括号（`Tag(` 与行尾的 `)`）。不能用
    // `trim_start_matches('(')`/`trim_end_matches(')')`：那会剥掉**所有**连续的
    // 括号，于是“有公理级注解 + 末操作数是复合表达式”时，末操作数自己的闭合
    // 括号被一起剥掉，公理少写右括号、往返不保真。
    // 来源：@owl-edit 上板 #338 的跨 OWN 上报（他自己未越界改本文件）。
    let head_end = rendered.find('(').unwrap_or(rendered.len());
    let (head, tail) = rendered.split_at(head_end);
    let inner = tail
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(tail);
    format!(
        "{head}({} {inner})",
        axiom
            .annotations
            .iter()
            .map(render_annotation)
            .collect::<Vec<_>>()
            .join(" ")
    )
}

/// 写 Functional Syntax 到字符串。失败时返回非空诊断列表，且**不产生半份产物**。
pub fn write_functional_string(onto: &Ontology) -> Result<String, Vec<Diagnostic>> {
    let mut diags: Vec<Diagnostic> = Vec::new();

    if !is_writable_iri(&onto.iri) {
        diags.push(export_error(
            onto.iri.clone(),
            format!("本体 IRI <{}> 写不出来", onto.iri),
            "给绝对 IRI（含 ':'，不含空白与尖括号）",
        ));
    }
    if let Some(version_iri) = &onto.version_iri {
        if !is_writable_iri(version_iri) {
            diags.push(export_error(
                version_iri.clone(),
                format!("版本 IRI <{version_iri}> 写不出来"),
                "给绝对 IRI",
            ));
        }
    }
    for import in &onto.imports {
        if !is_writable_iri(import) {
            diags.push(export_error(
                import.clone(),
                format!("Import IRI <{import}> 写不出来"),
                "给绝对 IRI",
            ));
        }
    }
    for annotation in &onto.annotations {
        validate_annotation(annotation, &mut diags);
    }
    for axiom in &onto.axioms {
        validate_axiom(axiom, &mut diags);
    }

    if !diags.is_empty() {
        // 去重（同一 IRI 被多条公理引用时只报一次），保序。
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        diags.retain(|d| seen.insert((d.code.clone(), d.subject.clone().unwrap_or_default())));
        return Err(diags);
    }

    let mut out = String::new();
    out.push_str("Ontology(");
    out.push_str(&render_iri(&onto.iri));
    if let Some(version_iri) = &onto.version_iri {
        out.push(' ');
        out.push_str(&render_iri(version_iri));
    }
    out.push('\n');

    let mut imports = onto.imports.clone();
    imports.sort();
    imports.dedup();
    for import in &imports {
        out.push_str("  Import(");
        out.push_str(&render_iri(import));
        out.push_str(")\n");
    }

    let mut annotations = onto.annotations.clone();
    annotations.sort_by_key(Annotation::key);
    for annotation in &annotations {
        out.push_str("  ");
        out.push_str(&render_annotation(annotation));
        out.push('\n');
    }

    for axiom in onto.sorted_axioms() {
        out.push_str("  ");
        out.push_str(&render_axiom(&axiom));
        out.push('\n');
    }

    out.push_str(")\n");
    Ok(out)
}

/// 写 Functional Syntax 到 `out`；返回写入的字节数。
///
/// 校验失败时 `out` **一个字节都不被写**（先整体渲染进内存，见模板块的 R3 说明）。
pub fn write_functional(
    onto: &Ontology,
    out: &mut dyn Write,
) -> Result<usize, Vec<Diagnostic>> {
    let text = write_functional_string(onto)?;
    out.write_all(text.as_bytes()).map_err(|e| {
        vec![diag(
            codes::IO_001,
            format!("写 Functional Syntax 失败：{e}"),
        )]
    })?;
    Ok(text.len())
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Entity;

    fn iri(s: &str) -> Iri {
        s.to_string()
    }

    fn pe(s: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri(s))
    }

    fn ce(s: &str) -> ClassExpression {
        ClassExpression::Atomic(iri(s))
    }

    fn decl(entity: Entity) -> Axiom {
        Axiom::new(AxiomKind::Declaration(entity))
    }

    /// AC-25 的形状：SubClassOf / DisjointClasses / ObjectProperty 带 domain+range / ClassAssertion。
    fn ac25_model() -> Ontology {
        let mut onto = Ontology::new("http://e/pv");
        onto.version_iri = Some(iri("http://e/pv/1.0"));
        onto.imports = vec![iri("http://e/base")];
        onto.annotations.push(Annotation::new(
            "http://www.w3.org/2000/01/rdf-schema#label",
            AnnotationValue::Literal(Literal::lang("设备本体", "zh")),
        ));
        for class in ["http://e/Device", "http://e/Equipment", "http://e/Metric", "http://e/Station"] {
            onto.axioms.push(decl(Entity::Class(iri(class))));
        }
        onto.axioms
            .push(decl(Entity::ObjectProperty(iri("http://e/locatedAt"))));
        onto.axioms.push(decl(Entity::NamedIndividual(iri("http://e/INV-001"))));
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ce("http://e/Device"),
            ce("http://e/Equipment"),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::DisjointClasses(vec![
            ce("http://e/Device"),
            ce("http://e/Metric"),
        ])));
        onto.axioms.push(Axiom::new(AxiomKind::ObjectPropertyDomain(
            pe("http://e/locatedAt"),
            ce("http://e/Equipment"),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::ObjectPropertyRange(
            pe("http://e/locatedAt"),
            ce("http://e/Station"),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::ClassAssertion(
            ce("http://e/Device"),
            iri("http://e/INV-001"),
        )));
        onto
    }

    fn canon(mut onto: Ontology) -> Ontology {
        onto.canonicalize();
        onto
    }

    #[test]
    fn ac25_roundtrip_preserves_axioms_and_iris() {
        let onto = canon(ac25_model());
        let text = write_functional_string(&onto).expect("写出");
        let back = read_functional(&text, "ac25.ofn").expect("读回");

        // 逐字段相等 = 公理集合与 IRI 一致（AC-25 的判据）
        assert_eq!(back, onto);
        assert_eq!(back.version_iri, onto.version_iri);
        assert_eq!(back.imports, onto.imports);
        assert_eq!(back.axioms.len(), onto.axioms.len());

        let before = onto.summary();
        let after = back.summary();
        assert_eq!(before, after);
        assert_eq!(after.classes, 4);
        assert_eq!(after.object_properties, 1);
        assert_eq!(after.named_individuals, 1);
        assert_eq!(after.sub_class_of, 1);
        assert_eq!(after.disjoint_classes, 1);
        assert_eq!(after.class_assertions, 1);
    }

    #[test]
    fn write_is_byte_identical_and_order_independent() {
        let onto = ac25_model();
        let first = write_functional_string(&onto).expect("第一次写入");
        let second = write_functional_string(&onto).expect("第二次写入");
        assert_eq!(first, second, "同一模型两次写出必须逐字节相同");

        // 打乱顺序 + 打乱 import 顺序 + 打乱注解顺序，写出仍应相同
        let mut shuffled = onto.clone();
        shuffled.axioms.reverse();
        shuffled.imports = vec![iri("http://e/base"), iri("http://e/aaa")];
        let mut expected = onto.clone();
        expected.imports = vec![iri("http://e/aaa"), iri("http://e/base")];
        assert_eq!(
            write_functional_string(&shuffled).expect("写入"),
            write_functional_string(&expected).expect("写入"),
            "写出顺序必须与输入顺序无关（R4）"
        );
    }

    #[test]
    fn write_returns_byte_count_and_matches_string() {
        let onto = ac25_model();
        let text = write_functional_string(&onto).expect("写出");
        let mut buf: Vec<u8> = Vec::new();
        let n = write_functional(&onto, &mut buf).expect("写缓冲");
        assert_eq!(n, text.len());
        assert_eq!(buf, text.as_bytes());
    }

    #[test]
    fn read_unknown_axiom_kind_reports_ref_001() {
        // 本轮补上 `HasKey` / `NegativeObjectPropertyAssertion` 之后，仍未建模的是
        // OWL 2 的**注解属性公理**三兄弟；判据不变（未建模 ⇒ REF_001 + 点名 + 提示 + span），
        // 只把样本换成当前真正未建模的结构（缺陷 #29 的反向：不许用已支持的结构假装能红）。
        let src = "Ontology(<http://e/A>\n  Declaration(Class(<http://e/A>))\n  \
                   SubAnnotationPropertyOf(<http://e/p> <http://e/q>)\n)\n";
        let err = read_functional(src, "unknown.ofn").expect_err("未建模的公理类型必须报错");
        assert_eq!(err.len(), 1, "不许静默丢：一条公理一条诊断");
        assert_eq!(err[0].code, codes::REF_001);
        assert_eq!(err[0].subject.as_deref(), Some("SubAnnotationPropertyOf"));
        assert!(err[0].hint.is_some(), "R2：给修复提示");
        assert!(err[0].span.is_some(), "给源位置");
    }

    #[test]
    fn read_undeclared_iri_reports_ref_001_and_lenient_option_works() {
        let src = "Ontology(<http://e/A>\n  Declaration(Class(<http://e/A>))\n  \
                   SubClassOf(<http://e/A> <http://e/Undeclared>)\n)\n";
        let err = read_functional(src, "undeclared.ofn").expect_err("闭世界：未声明必须报");
        assert!(err.iter().any(|d| d.code == codes::REF_001
            && d.subject.as_deref() == Some("http://e/Undeclared")));

        let lenient = read_functional_with_options(
            src,
            "undeclared.ofn",
            &ReadOptions {
                require_declared: false,
            },
        )
        .expect("放宽后应读得进来");
        assert_eq!(lenient.axioms.len(), 2);
    }

    #[test]
    fn write_rejects_unwritable_iri_with_export_001_and_writes_nothing() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri(""))));
        let err = write_functional_string(&onto).expect_err("空 IRI 写不出来");
        assert_eq!(err[0].code, codes::EXPORT_001);

        let mut buf: Vec<u8> = Vec::new();
        assert!(write_functional(&onto, &mut buf).is_err());
        assert!(buf.is_empty(), "R3：失败时不许写半份产物");
    }

    #[test]
    fn write_rejects_singleton_disjoint_classes() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/A"))));
        onto.axioms.push(Axiom::new(AxiomKind::DisjointClasses(vec![ce(
            "http://e/A",
        )])));
        let err = write_functional_string(&onto).expect_err("单个成员的互斥没有 OWL 2 语义");
        assert_eq!(err[0].code, codes::EXPORT_001);
        assert!(err[0].message.contains("DisjointClasses"));
    }

    #[test]
    fn read_malformed_text_reports_parse_001() {
        let cases = [
            "Ontology(<http://e/A>\n  Declaration(Class(<http://e/A>))\n",
            "Ontology(<http://e/A)>\n",
            "Ontology(<http://e/A>\n  Declaration(Class(<http://e/A>))\n  )\n  )\n",
            "Ontology(<http://e/A>\n  Declaration(Class(<http://e/A>))\n  \
             SubClassOf(<http://e/A>)\n)\n",
            "Ontology(<http://e/A>\n  Declaration(Class(<http://e/A>))\n  \
             Declaration(Class(<relative>))\n)\n",
        ];
        // 逐条点名：上面每一条都必须被拒（用 Err 判定，不吞掉）
        let mut rejected = 0;
        for src in cases {
            if read_functional(src, "bad.ofn").is_err() {
                rejected += 1;
            }
        }
        assert_eq!(rejected, cases.len(), "每条畸形输入都必须报 PARSE-001/PARSE 类错误");
        let err = read_functional(cases[0], "bad.ofn").expect_err("括号不闭合");
        assert_eq!(err[0].code, codes::PARSE_001);
        assert!(err[0].span.is_some());
    }

    #[test]
    fn class_expression_variants_roundtrip() {
        let expressions = vec![
            ce("http://e/C"),
            ClassExpression::ObjectIntersectionOf(vec![ce("http://e/A"), ce("http://e/B")]),
            ClassExpression::ObjectUnionOf(vec![ce("http://e/A"), ce("http://e/B")]),
            ClassExpression::ObjectComplementOf(Box::new(ce("http://e/A"))),
            ClassExpression::ObjectSomeValuesFrom(pe("http://e/p"), Box::new(ce("http://e/A"))),
            ClassExpression::ObjectAllValuesFrom(
                PropertyExpression::ObjectInverseOf(iri("http://e/p")),
                Box::new(ce("http://e/A")),
            ),
            ClassExpression::ObjectMinCardinality {
                n: 1,
                property: pe("http://e/p"),
                filler: None,
            },
            ClassExpression::ObjectMaxCardinality {
                n: 2,
                property: pe("http://e/p"),
                filler: Some(Box::new(ce("http://e/A"))),
            },
            ClassExpression::ObjectExactCardinality {
                n: 3,
                property: pe("http://e/p"),
                filler: Some(Box::new(ce("http://e/A"))),
            },
            ClassExpression::ObjectHasValue(pe("http://e/p"), iri("http://e/i")),
            ClassExpression::DataSomeValuesFrom(
                iri("http://e/dp"),
                DataRange::Datatype(iri("http://www.w3.org/2001/XMLSchema#integer")),
            ),
            ClassExpression::DataAllValuesFrom(
                iri("http://e/dp"),
                DataRange::DataOneOf(vec![Literal::plain("a"), Literal::lang("b", "en")]),
            ),
            ClassExpression::DataMinCardinality {
                n: 1,
                property: iri("http://e/dp"),
                filler: None,
            },
            ClassExpression::DataMaxCardinality {
                n: 2,
                property: iri("http://e/dp"),
                filler: Some(Box::new(DataRange::Datatype(iri("http://e/D")))),
            },
            ClassExpression::DataExactCardinality {
                n: 3,
                property: iri("http://e/dp"),
                filler: Some(Box::new(DataRange::DatatypeRestriction {
                    datatype: iri("http://www.w3.org/2001/XMLSchema#integer"),
                    restrictions: vec![FacetRestriction {
                        facet: iri("http://www.w3.org/2001/XMLSchema#minInclusive"),
                        value: Literal::typed("0", "http://www.w3.org/2001/XMLSchema#integer"),
                    }],
                })),
            },
            ClassExpression::DataHasValue(
                iri("http://e/dp"),
                Literal::typed("40", "http://www.w3.org/2001/XMLSchema#integer"),
            ),
        ];
        for expression in expressions {
            let mut onto = Ontology::new("http://e/A");
            onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
                expression.clone(),
                ce("http://e/B"),
            )));
            let text = write_functional_string(&onto).expect("写出");
            let back = read_functional_with_options(
                &text,
                "expr.ofn",
                &ReadOptions {
                    require_declared: false,
                },
            )
            .unwrap_or_else(|d| panic!("读回失败 {d:?}\n{text}"));
            assert_eq!(back.axioms, onto.axioms, "类表达式往返丢信息:\n{text}");
        }
    }

    #[test]
    fn omitted_cardinality_filler_stays_omitted() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/A"))));
        onto.axioms.push(decl(Entity::ObjectProperty(iri("http://e/p"))));
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ce("http://e/A"),
            ClassExpression::ObjectMinCardinality {
                n: 1,
                property: pe("http://e/p"),
                filler: None,
            },
        )));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains("ObjectMinCardinality(1 <http://e/p>)"),
            "省略填空必须保持省略（不补 owl:Thing）:\n{text}"
        );
        assert_eq!(read_functional(&text, "ofn").expect("读回"), onto);
    }

    #[test]
    fn literal_forms_and_escapes_roundtrip() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/A"))));
        onto.axioms.push(decl(Entity::NamedIndividual(iri("http://e/i"))));
        onto.axioms.push(decl(Entity::DataProperty(iri("http://e/dp"))));
        let literals = vec![
            Literal::plain("plain"),
            Literal::lang("设备", "zh-Hans"),
            Literal::typed("40", "http://www.w3.org/2001/XMLSchema#integer"),
            Literal::plain("引号 \" 与反斜杠 \\ 与换行 \n"),
        ];
        for literal in literals {
            onto.axioms.push(Axiom::new(AxiomKind::DataPropertyAssertion(
                iri("http://e/dp"),
                iri("http://e/i"),
                literal,
            )));
        }
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        let back = read_functional(&text, "lit.ofn").expect("读回");
        assert_eq!(back, onto, "字面量往返丢信息:\n{text}");
    }

    #[test]
    fn prefixes_are_expanded_on_read_and_never_needed_on_write() {
        let src = "Prefix(ex:=<http://e/>)\nPrefix(:=<http://e/core#>)\n\
                   Ontology(<http://e/A>\n  Declaration(Class(ex:Device))\n  \
                   Declaration(Class(:Local))\n  Declaration(ObjectProperty(ex:locatedAt))\n  \
                   SubClassOf(ex:Device :Local)\n  \
                   ObjectPropertyDomain(ex:locatedAt ex:Device)\n)\n";
        let onto = read_functional(src, "prefix.ofn").expect("前缀名应可读");
        assert_eq!(onto.iri, "http://e/A");
        let declared: Vec<Entity> = onto.declarations();
        assert!(declared.contains(&Entity::Class(iri("http://e/Device"))));
        assert!(declared.contains(&Entity::Class(iri("http://e/core#Local"))));
        assert_eq!(declared.len(), 3);

        // 写出侧不写 Prefix(...)，一律全 IRI
        let text = write_functional_string(&onto).expect("写出");
        assert!(!text.contains("Prefix("));
        assert!(text.contains("<http://e/Device>"));
    }

    #[test]
    fn undeclared_prefix_reports_parse_001() {
        let src = "Ontology(<http://e/A>\n  Declaration(Class(nope:Device))\n)\n";
        let err = read_functional(src, "ofn").expect_err("前缀未声明");
        assert_eq!(err[0].code, codes::PARSE_001);
        assert!(err[0].message.contains("nope:"));
    }

    #[test]
    fn sub_object_property_chain_roundtrip() {
        let mut onto = Ontology::new("http://e/A");
        for p in ["http://e/hasFather", "http://e/hasBrother", "http://e/hasUncle", "http://e/p"] {
            onto.axioms
                .push(decl(Entity::ObjectProperty(iri(p))));
        }
        onto.axioms.push(Axiom::new(AxiomKind::SubObjectPropertyOf(
            vec![pe("http://e/hasFather"), pe("http://e/hasBrother")],
            pe("http://e/hasUncle"),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::SubObjectPropertyOf(
            vec![pe("http://e/p")],
            pe("http://e/hasUncle"),
        )));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(text.contains("ObjectPropertyChain(<http://e/hasFather> <http://e/hasBrother>)"));
        assert_eq!(read_functional(&text, "chain.ofn").expect("读回"), onto);
    }

    #[test]
    fn axiom_level_annotations_are_not_dropped() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/A"))));
        onto.axioms.push(decl(Entity::Class(iri("http://e/B"))));
        onto.axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")),
            vec![Annotation::new(
                "http://www.w3.org/2000/01/rdf-schema#comment",
                AnnotationValue::Literal(Literal::lang("因为", "zh")),
            )],
        ));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(text.contains("SubClassOf(Annotation(<http://www.w3.org/2000/01/rdf-schema#comment> \"因为\"@zh)"));
        let back = read_functional(&text, "ann.ofn").expect("读回");
        assert_eq!(back, onto, "公理级注解不许丢:\n{text}");
    }

    /// 回归：`render_axiom` 曾用 `trim_end_matches(')')`，会剥掉**全部**
    /// 右括号，于是「有公理级注解 + 末操作数是复合表达式」时少写括号、往返失败。
    ///
    /// 判据 = **括号配平 + 往返保真**。既有的
    /// `axiom_level_annotations_are_not_dropped` 虽然也回读比对，但它的末操作数是
    /// 原子类（尾部只有一个 `)`），过度剥离不会显现，所以它一直绿而没有覆盖这里。
    #[test]
    fn axiom_level_annotation_with_composite_tail_roundtrips() {
        let mut onto = Ontology::new("http://e/A");
        for class in ["http://e/A", "http://e/B", "http://e/C"] {
            onto.axioms.push(decl(Entity::Class(iri(class))));
        }
        onto.axioms
            .push(decl(Entity::ObjectProperty(iri("http://e/p"))));
        onto.axioms
            .push(decl(Entity::ObjectProperty(iri("http://e/q"))));
        // 末操作数是**嵌套的复合表达式**：两个 ObjectSomeValuesFrom 相套。
        let nested = ClassExpression::ObjectSomeValuesFrom(
            pe("http://e/p"),
            Box::new(ClassExpression::ObjectSomeValuesFrom(
                pe("http://e/q"),
                Box::new(ce("http://e/C")),
            )),
        );
        let annotated = Axiom::annotated(
            AxiomKind::SubClassOf(ce("http://e/A"), nested),
            vec![Annotation::new(
                "http://www.w3.org/2000/01/rdf-schema#comment",
                AnnotationValue::Literal(Literal::plain("x")),
            )],
        );
        let bare = Axiom::new(annotated.kind.clone());
        onto.axioms.push(annotated);
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");

        // 判据 1：整份文档括号配平（少写右括号即红）。
        assert_eq!(
            text.matches('(').count(),
            text.matches(')').count(),
            "括号必须配平:\n{text}"
        );
        // 判据 2：该公理行必须**完整**结尾——外层 SubClassOf 与内层两个
        // ObjectSomeValuesFrom 各一个右括号，注解不多不少一个括号对。
        let line = text
            .lines()
            .find(|l| l.contains("rdf-schema#comment"))
            .expect("必须有注解那一行")
            .trim();
        let rendered_bare = render_axiom(&bare);
        assert_eq!(rendered_bare.matches('(').count(), rendered_bare.matches(')').count());
        assert_eq!(
            line.matches('(').count(),
            rendered_bare.matches('(').count() + 1,
            "注解只该多出一对括号:\n{line}"
        );
        assert_eq!(
            line.matches(')').count(),
            rendered_bare.matches(')').count() + 1,
            "注解只该多出一个右括号，不许因为逐字剥掉而少写:\n{line}"
        );
        assert!(
            line.ends_with("ObjectSomeValuesFrom(<http://e/q> <http://e/C>)))"),
            "外层与内层的右括号都要写出来:\n{line}"
        );

        // 判据 3：往返保真（旧用例缺的这一步）。
        let back = read_functional(&text, "ann-nested.ofn").expect("读回");
        assert_eq!(back, onto, "带注解 + 复合末操作数必须往返保真:\n{text}");
    }

    #[test]
    fn diagnostics_are_deterministic_and_deduplicated() {
        let src = "Ontology(<http://e/A>\n  Declaration(Class(<http://e/A>))\n  \
                   SubAnnotationPropertyOf(<http://e/p> <http://e/q>)\n  \
                   AnnotationPropertyDomain(<http://e/p> <http://e/A>)\n)\n";
        let first = read_functional(src, "ofn").expect_err("两条未建模公理");
        let second = read_functional(src, "ofn").expect_err("两条未建模公理");
        assert_eq!(first, second, "同一输入两次读出的诊断必须相同");
        let subjects: Vec<&str> = first
            .iter()
            .filter_map(|d| d.subject.as_deref())
            .collect();
        assert_eq!(
            subjects,
            vec!["SubAnnotationPropertyOf", "AnnotationPropertyDomain"]
        );
    }

    #[test]
    fn primary_error_maps_first_diagnostic() {
        let err = primary_error(&[Diagnostic::error(codes::PARSE_001, "坏输入")
            .with_subject("x")
            .with_hint("修一下")]);
        assert_eq!(err.code, codes::PARSE_001);
        assert_eq!(err.subject.as_deref(), Some("x"));
        assert_eq!(err.hint.as_deref(), Some("修一下"));
    }

    // -----------------------------------------------------------------------
    // 本轮新增的 8 个变体：Functional Syntax 双向 + 结构不被压扁
    // -----------------------------------------------------------------------

    fn decl_dp(iri: &str) -> Axiom {
        decl(Entity::DataProperty(iri.to_string()))
    }

    fn decl_individual(iri: &str) -> Axiom {
        decl(Entity::NamedIndividual(iri.to_string()))
    }

    #[test]
    fn object_one_of_roundtrips_and_keeps_member_order_insensitive_set() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/C"))));
        onto.axioms.push(decl_individual("http://e/a"));
        onto.axioms.push(decl_individual("http://e/b"));
        onto.axioms.push(Axiom::new(AxiomKind::EquivalentClasses(vec![
            ce("http://e/C"),
            ClassExpression::ObjectOneOf(vec![iri("http://e/a"), iri("http://e/b")]),
        ])));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains("ObjectOneOf(<http://e/a> <http://e/b>)"),
            "枚举类必须写成 ObjectOneOf(<i1> <i2>)：\n{text}"
        );
        assert_eq!(read_functional(&text, "oneof.ofn").expect("读回"), onto);
    }

    #[test]
    fn object_has_self_roundtrips_including_inverse_property() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/C"))));
        onto.axioms.push(decl(Entity::ObjectProperty(iri("http://e/p"))));
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ce("http://e/C"),
            ClassExpression::ObjectHasSelf(PropertyExpression::ObjectInverseOf(iri("http://e/p"))),
        )));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains("ObjectHasSelf(ObjectInverseOf(<http://e/p>))"),
            "自反限制必须写全属性表达式：\n{text}"
        );
        assert_eq!(read_functional(&text, "self.ofn").expect("读回"), onto);
    }

    #[test]
    fn equivalent_data_properties_roundtrip() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl_dp("http://e/dp1"));
        onto.axioms.push(decl_dp("http://e/dp2"));
        onto.axioms.push(Axiom::new(AxiomKind::EquivalentDataProperties(vec![
            iri("http://e/dp1"),
            iri("http://e/dp2"),
        ])));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains("EquivalentDataProperties(<http://e/dp1> <http://e/dp2>)"),
            "{text}"
        );
        assert_eq!(read_functional(&text, "edp.ofn").expect("读回"), onto);
    }

    #[test]
    fn disjoint_data_properties_roundtrip() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl_dp("http://e/dp1"));
        onto.axioms.push(decl_dp("http://e/dp2"));
        onto.axioms.push(Axiom::new(AxiomKind::DisjointDataProperties(vec![
            iri("http://e/dp1"),
            iri("http://e/dp2"),
        ])));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains("DisjointDataProperties(<http://e/dp1> <http://e/dp2>)"),
            "{text}"
        );
        assert_eq!(read_functional(&text, "ddp.ofn").expect("读回"), onto);
    }

    #[test]
    fn datatype_definition_keeps_the_nested_data_range() {
        let xsd = "http://www.w3.org/2001/XMLSchema#";
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Datatype(iri("http://e/Code"))));
        onto.axioms.push(Axiom::new(AxiomKind::DatatypeDefinition(
            iri("http://e/Code"),
            DataRange::DatatypeRestriction {
                datatype: iri(&format!("{xsd}string")),
                restrictions: vec![FacetRestriction {
                    facet: iri(&format!("{xsd}length")),
                    value: Literal::typed("4", format!("{xsd}integer")),
                }],
            },
        )));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains("DatatypeDefinition(<http://e/Code> DatatypeRestriction("),
            "第二个操作数必须是完整 DataRange，不是字符串：\n{text}"
        );
        let back = read_functional(&text, "dtd.ofn").expect("读回");
        assert_eq!(back, onto);
        // 结构断言：不允许被压扁成 `Datatype(iri)` 之类的字符串形态。
        // （按 tag 找而不是按下标：`canonicalize` 后公理顺序是排序键的字典序。）
        let datatype_definition = back
            .axioms
            .iter()
            .find(|a| a.tag() == "DatatypeDefinition")
            .expect("DatatypeDefinition 被丢了");
        match &datatype_definition.kind {
            AxiomKind::DatatypeDefinition(datatype, DataRange::DatatypeRestriction { .. }) => {
                assert_eq!(datatype, "http://e/Code")
            }
            other => panic!("DatatypeDefinition 的 data range 被压扁了：{other:?}"),
        }
    }

    #[test]
    fn has_key_keeps_class_expression_and_both_property_lists_apart() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/C"))));
        onto.axioms.push(decl(Entity::Class(iri("http://e/D"))));
        onto.axioms.push(decl(Entity::ObjectProperty(iri("http://e/p"))));
        onto.axioms.push(decl_dp("http://e/dp"));
        onto.axioms.push(Axiom::new(AxiomKind::HasKey(
            ClassExpression::ObjectIntersectionOf(vec![ce("http://e/C"), ce("http://e/D")]),
            vec![
                pe("http://e/p"),
                PropertyExpression::ObjectInverseOf(iri("http://e/p")),
            ],
            vec![iri("http://e/dp")],
        )));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains(
                "HasKey(ObjectIntersectionOf(<http://e/C> <http://e/D>) \
                 (<http://e/p> ObjectInverseOf(<http://e/p>)) (<http://e/dp>))"
            ),
            "HasKey 必须是「类表达式 + 对象属性列表 + 数据属性列表」三段：\n{text}"
        );
        let back = read_functional(&text, "haskey.ofn").expect("读回");
        assert_eq!(back, onto);
        let has_key = back
            .axioms
            .iter()
            .find(|a| a.tag() == "HasKey")
            .expect("HasKey 被丢了");
        match &has_key.kind {
            AxiomKind::HasKey(
                ClassExpression::ObjectIntersectionOf(_),
                object_properties,
                data_properties,
            ) => {
                assert_eq!(object_properties.len(), 2, "对象属性列表不能与数据属性混在一起");
                assert_eq!(data_properties, &vec![iri("http://e/dp")]);
            }
            other => panic!("HasKey 被压扁了：{other:?}"),
        }
    }

    #[test]
    fn has_key_with_empty_lists_roundtrips_as_two_empty_lists() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/C"))));
        onto.axioms.push(Axiom::new(AxiomKind::HasKey(
            ce("http://e/C"),
            Vec::new(),
            Vec::new(),
        )));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(text.contains("HasKey(<http://e/C> () ())"), "{text}");
        assert_eq!(read_functional(&text, "haskey-empty.ofn").expect("读回"), onto);
    }

    #[test]
    fn negative_object_property_assertion_roundtrip() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::ObjectProperty(iri("http://e/p"))));
        onto.axioms.push(decl_individual("http://e/a"));
        onto.axioms.push(decl_individual("http://e/b"));
        onto.axioms.push(Axiom::new(AxiomKind::NegativeObjectPropertyAssertion(
            PropertyExpression::ObjectInverseOf(iri("http://e/p")),
            iri("http://e/a"),
            iri("http://e/b"),
        )));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains(
                "NegativeObjectPropertyAssertion(ObjectInverseOf(<http://e/p>) \
                 <http://e/a> <http://e/b>)"
            ),
            "{text}"
        );
        assert_eq!(read_functional(&text, "nopa.ofn").expect("读回"), onto);
    }

    #[test]
    fn negative_data_property_assertion_roundtrip() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl_dp("http://e/dp"));
        onto.axioms.push(decl_individual("http://e/a"));
        onto.axioms.push(Axiom::new(AxiomKind::NegativeDataPropertyAssertion(
            iri("http://e/dp"),
            iri("http://e/a"),
            Literal::typed("40", "http://www.w3.org/2001/XMLSchema#integer"),
        )));
        let onto = canon(onto);
        let text = write_functional_string(&onto).expect("写出");
        assert!(
            text.contains(
                "NegativeDataPropertyAssertion(<http://e/dp> <http://e/a> \
                 \"40\"^^<http://www.w3.org/2001/XMLSchema#integer>)"
            ),
            "{text}"
        );
        assert_eq!(read_functional(&text, "ndpa.ofn").expect("读回"), onto);
    }

    // —— 能红的用例（判据不许只绿不红） ——

    #[test]
    fn has_key_rejects_the_flattened_form() {
        // 把「类表达式 + 属性列表」压成三个扁平操作数（或漏掉一个括号列表）必须红：
        // 否则「哪一端是对象属性」就静默丢了。
        let src = "Ontology(<http://e/A>\n  Declaration(Class(<http://e/C>))\n  \
                   Declaration(ObjectProperty(<http://e/p>))\n  \
                   Declaration(DataProperty(<http://e/dp>))\n  \
                   HasKey(<http://e/C> <http://e/p> <http://e/dp>)\n)\n";
        let err = read_functional(src, "haskey-bad.ofn").expect_err("括号列表不能省");
        assert_eq!(err[0].code, codes::PARSE_001);
        assert!(
            err[0].message.contains("括号列表"),
            "必须说明缺的是括号列表：{}",
            err[0].message
        );
    }

    #[test]
    fn object_one_of_rejects_anonymous_individuals() {
        let src = "Ontology(<http://e/A>\n  Declaration(Class(<http://e/C>))\n  \
                   EquivalentClasses(<http://e/C> ObjectOneOf(_:b0))\n)\n";
        let err = read_functional(src, "oneof-anon.ofn").expect_err("匿名个体必须报码");
        assert_eq!(err[0].code, codes::REF_001);
        assert_eq!(err[0].subject.as_deref(), Some("_:b0"));
    }

    #[test]
    fn empty_object_one_of_is_not_writable() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/C"))));
        onto.axioms.push(Axiom::new(AxiomKind::EquivalentClasses(vec![
            ce("http://e/C"),
            ClassExpression::ObjectOneOf(Vec::new()),
        ])));
        let err = write_functional_string(&onto).expect_err("空枚举类写不出来");
        assert_eq!(err[0].code, codes::EXPORT_001);
        assert!(err[0].message.contains("ObjectOneOf"), "{}", err[0].message);
    }

    #[test]
    fn single_member_equivalent_data_properties_is_not_writable() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl_dp("http://e/dp1"));
        onto.axioms
            .push(Axiom::new(AxiomKind::EquivalentDataProperties(vec![iri(
                "http://e/dp1",
            )])));
        let err = write_functional_string(&onto).expect_err("只有一个成员的等价公理没有语义");
        assert_eq!(err[0].code, codes::EXPORT_001);
    }

    #[test]
    fn new_variants_write_is_byte_identical() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(decl(Entity::Class(iri("http://e/C"))));
        onto.axioms.push(decl_dp("http://e/dp"));
        onto.axioms.push(Axiom::new(AxiomKind::HasKey(
            ce("http://e/C"),
            Vec::new(),
            vec![iri("http://e/dp")],
        )));
        onto.axioms.push(Axiom::new(AxiomKind::DatatypeDefinition(
            iri("http://e/D"),
            DataRange::DataOneOf(vec![Literal::plain("a")]),
        )));
        let first = write_functional_string(&onto).expect("第一次写出");
        let second = write_functional_string(&onto).expect("第二次写出");
        assert_eq!(first, second, "R4：同一模型两次写出必须逐字节相同");
    }

    #[test]
    fn rdf_mapping_now_covers_formerly_missing_structures() {
        // 这条用例原先是「RDF 映射未实现时必须报码并点名」的守卫（R3）。
        // 8 个变体在 RDF/XML 与 Turtle 都实现之后，它的前提消失了 —— 过期断言不能靠删掉，
        // 要改成新契约：**能写出来，且写出来的能被读回**（能力边界前移，判据跟着前移）。
        for kind in [
            AxiomKind::HasKey(ce("http://e/C"), Vec::new(), Vec::new()),
            AxiomKind::EquivalentDataProperties(vec![iri("http://e/dp1"), iri("http://e/dp2")]),
            AxiomKind::NegativeDataPropertyAssertion(
                iri("http://e/dp"),
                iri("http://e/i"),
                Literal::plain("40"),
            ),
        ] {
            let tag = kind.tag();
            let mut onto = Ontology::new("http://e/A");
            // RDF 里 `owl:equivalentProperty` 不区分对象/数据属性 —— 区分**只能靠 Declaration**。
            // 真实本体（Protégé 写的）一定声明属性，所以这里也要声明，否则往返本就不可判。
            onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::DataProperty(iri(
                "http://e/dp1",
            )))));
            onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::DataProperty(iri(
                "http://e/dp2",
            )))));
            onto.axioms.push(Axiom::new(kind));
            let ttl = crate::turtle::write_turtle_string(&onto)
                .unwrap_or_else(|d| panic!("{tag} 的 Turtle 映射应已实现：{d:?}"));
            let back = crate::turtle::read_turtle(&ttl, "t")
                .unwrap_or_else(|d| panic!("{tag} 写出的 Turtle 必须读得回：{d:?}"));
            // 读回时会为**隐式引用的 IRI 自动补 Declaration**（02 §19.3.0 L2 的要求），
            // 所以比"非声明公理数"；目标公理本身必须还在（这才是往返保真的实质）。
            let non_decl = |o: &Ontology| {
                o.axioms
                    .iter()
                    .filter(|a| !matches!(a.kind, AxiomKind::Declaration(_)))
                    .count()
            };
            assert_eq!(non_decl(&back), non_decl(&onto), "{tag} 往返后非声明公理数必须相等");
            assert!(
                back.axioms.iter().any(|a| a.kind.tag() == tag),
                "{tag} 往返后必须还在：{:?}",
                back.axioms.iter().map(|a| a.kind.tag()).collect::<Vec<_>>()
            );
            assert!(write_functional_string(&onto).is_ok(), "{tag} 的 Functional 侧不受影响");
        }
    }
}
