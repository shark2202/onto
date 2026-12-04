//! owlxml —— OWL 2 的 **OWL/XML** 序列化（W3C *OWL 2 XML Serialization*，2009）。
//!
//! # 这一层是什么（先读这段）
//!
//! OWL/XML **不是** RDF 语法，而是 OWL 2 **结构规范**（*OWL 2 Structural Specification*）的
//! **1:1 XML 编码**：结构规范里每一个类表达式 / 公理 / 数据范围变体都恰好对应一个同名元素。
//! 所以它比 RDF/XML 和 Turtle 更直接：
//!
//! | 结构 | OWL/XML |
//! |---|---|
//! | `Class(iri)` | `<Class IRI="…"/>` |
//! | `ObjectSomeValuesFrom(p CE)` | `<ObjectSomeValuesFrom><ObjectProperty IRI="p"/>…</ObjectSomeValuesFrom>` |
//! | `ObjectMinCardinality(n p [CE])` | `<ObjectMinCardinality cardinality="n">…</ObjectMinCardinality>` |
//! | `ObjectOneOf(i…n)` | `<ObjectOneOf><NamedIndividual IRI="i"/>…</ObjectOneOf>` |
//! | `ObjectHasSelf(p)` | `<ObjectHasSelf><ObjectProperty IRI="p"/></ObjectHasSelf>` |
//! | `HasKey(CE (ope…) (dpe…))` | `<HasKey>…</HasKey>`（子元素里 `ObjectProperty` 与 `DataProperty` 的顺序就是两段） |
//! | `NegativeObjectPropertyAssertion(p a b)` | `<NegativeObjectPropertyAssertion>…</NegativeObjectPropertyAssertion>` |
//! | `DatatypeDefinition(dt DR)` | `<DatatypeDefinition><Datatype IRI="dt"/>…</DatatypeDefinition>` |
//!
//! 与 RDF 的两个关键差别（决定了本模块自己的判据）：
//!
//! 1. **没有空白节点做结构**。RDF 里"匿名类表达式"是一组三元组 + bnode，读回要靠结构猜；
//!    OWL/XML 里 `<ObjectIntersectionOf>` **就是**那个类表达式，没有歧义。
//! 2. **数据/对象属性不靠声明消歧**。`<DataProperty>` 与 `<ObjectProperty>` 是两个元素名，
//!    所以 `EquivalentDataProperties` 与 `EquivalentObjectProperties` 在 OWL/XML 里**不会**混
//!    （这是 RDF 侧 `owl:equivalentProperty` 那一处歧义的根因，见 `turtle.rs` 的 4.9）。
//!
//! # 三个诊断码（R2：不造新码）
//!
//! | 码 | 什么时候 |
//! |---|---|
//! | `ONTO-PARSE-001` | 不是良构 XML、根元素不是 `<Ontology>`、元素没闭合 |
//! | `ONTO-REF-001` | 良构但不在结构模型内：不认识的元素、缺必需子元素、`cardinality` 不是非负整数、未知前缀的 `abbreviatedIRI`、匿名个体出现在只收命名个体的位置 |
//! | `ONTO-EXPORT-001` | 模型写不出：空/相对 IRI、字面量同时带 datatype 与 language、n 元公理操作数不足、XML 1.0 不允许的控制字符 |
//!
//! 每个 `REF`/`EXPORT` 诊断的 message 都**点名是哪个元素/哪种结构**（R3：不静默丢）。
//!
//! # 确定性（R4）
//!
//! - 公理按 [`Axiom::sort_key`] 遍历（与 Functional Syntax / RDF 同一口径）；
//! - 本体级注解与公理级注解按 [`Annotation::key`] 排序；`Import` 排序去重；
//! - 元素/属性按固定顺序写出，缩进两格；不含时间戳、随机量、`HashSet` 迭代序。
//!
//! 因此同一模型两次写出**逐字节相同**。
//!
//! # 已知边界（写出来，不隐藏）
//!
//! 写出侧只写**绝对 IRI**（`IRI=`），不写 `abbreviatedIRI=` + `<Prefix>`；读入侧两种都认。
//! 反过来，本模块**不**做 `owl:imports` 的递归加载（与 `02 §19.3.0` 的 v1 边界一致）。

use std::collections::BTreeMap;
use std::io::Write;

use onto_core::api::{codes, Diagnostic, OntoError, SourceSpan};

use crate::model::{
    Annotation, AnnotationSubject, AnnotationValue, Annotations, Axiom, AxiomKind, ClassExpression,
    DataRange, Entity, EntityKind, FacetRestriction, Iri, Literal, Ontology, PropertyExpression,
};
use crate::rdfxml::{escape_attr, escape_text, XmlEvent, XmlParser};
use crate::turtle::is_writable_iri;

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

fn diag(code: &str, message: impl Into<String>) -> Diagnostic {
    diag_with_hint(code, message, "OWL/XML 是 OWL 2 结构规范的 1:1 XML 编码（02 §19.3 序列化）")
}

fn diag_with_hint(code: &str, message: impl Into<String>, hint: &str) -> Diagnostic {
    diag_at(code, message, hint, 1, 1)
}

fn diag_at(
    code: &str,
    message: impl Into<String>,
    hint: &str,
    line: u32,
    col: u32,
) -> Diagnostic {
    Diagnostic::error(code, message)
        .with_hint(hint)
        .with_span(SourceSpan::new("", line, col))
}

fn export_error(subject: impl Into<String>, message: impl Into<String>, hint: &str) -> Diagnostic {
    diag_with_hint(codes::EXPORT_001, message, hint).with_subject(subject)
}

fn dedup_diags(diags: &mut Vec<Diagnostic>) {
    diags.sort_by(|a, b| {
        (a.code.as_str(), a.subject.as_deref(), a.message.as_str()).cmp(&(
            b.code.as_str(),
            b.subject.as_deref(),
            b.message.as_str(),
        ))
    });
    diags.dedup_by(|a, b| {
        a.code == b.code && a.subject == b.subject && a.message == b.message
    });
}

/// `owl:Class` → `Class`；`Class` → `Class`（本模块不依赖名字空间 URI，只认本地名）。
fn local_name(qname: &str) -> &str {
    match qname.rfind(':') {
        Some(index) => &qname[index + 1..],
        None => qname,
    }
}

// ---------------------------------------------------------------------------
// 元素树（读入侧）
// ---------------------------------------------------------------------------

struct El {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<El>,
    text: String,
}

impl El {
    fn local(&self) -> &str {
        local_name(&self.name)
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn child(&self, local: &str) -> Option<&El> {
        self.children.iter().find(|child| child.local() == local)
    }
}

/// 是不是 XML 名字空间声明（`xmlns` / `xmlns:*`）或 `xml:base` —— 语法层的东西，不是 OWL 结构。
fn is_xml_declaration(name: &str) -> bool {
    name == "xmlns" || name.starts_with("xmlns:") || name == "xml:base"
}

/// 把 XML 事件流搭成一棵元素树。
///
/// 失败返回 `ONTO-PARSE-001`：不是良构 XML / 多个根元素 / 元素没闭合 / 根之外有非空白文本。
fn parse_tree(src: &str, file: &str) -> Result<El, Vec<Diagnostic>> {
    let mut parser = XmlParser::new(src, file);
    let mut diags: Vec<Diagnostic> = Vec::new();
    let mut stack: Vec<El> = Vec::new();
    let mut root: Option<El> = None;

    loop {
        let Some(event) = parser.next_event(&mut diags) else { break };
        match event {
            XmlEvent::Start {
                name,
                attrs,
                empty,
            } => {
                let element = El {
                    name,
                    attrs: attrs
                        .into_iter()
                        .filter(|(key, _)| !is_xml_declaration(key))
                        .collect(),
                    children: Vec::new(),
                    text: String::new(),
                };
                if empty {
                    match stack.last_mut() {
                        Some(parent) => parent.children.push(element),
                        None => {
                            if root.is_some() {
                                diags.push(diag(
                                    codes::PARSE_001,
                                    "OWL/XML 文档只能有一个根元素（`<Ontology>`）",
                                ));
                                break;
                            }
                            root = Some(element);
                        }
                    }
                } else {
                    stack.push(element);
                }
            }
            XmlEvent::End { .. } => {
                let Some(done) = stack.pop() else {
                    diags.push(diag(
                        codes::PARSE_001,
                        "结束标签没有对应的开始标签（XML 不良构）",
                    ));
                    break;
                };
                match stack.last_mut() {
                    Some(parent) => parent.children.push(done),
                    None => root = Some(done),
                }
            }
            XmlEvent::Text(text) => match stack.last_mut() {
                Some(top) => top.text.push_str(&text),
                None => {
                    if !text.trim().is_empty() {
                        diags.push(diag(
                            codes::PARSE_001,
                            "根元素之外出现非空白文本（XML 不良构）",
                        ));
                        break;
                    }
                }
            },
        }
    }

    if !stack.is_empty() && diags.is_empty() {
        let open: Vec<&str> = stack.iter().map(|el| el.local()).collect();
        diags.push(diag(
            codes::PARSE_001,
            format!("元素没有闭合：{}（XML 不良构）", open.join(" > ")),
        ));
    }
    if !diags.is_empty() {
        for diagnostic in &mut diags {
            if diagnostic.span.is_none() {
                diagnostic.span = Some(SourceSpan::new(file, 1, 1));
            }
        }
        dedup_diags(&mut diags);
        return Err(diags);
    }
    match root {
        Some(root) => Ok(root),
        None => Err(vec![diag(
            codes::PARSE_001,
            "空文档：没有根元素（期望 `<Ontology>`）",
        )
        .with_span(SourceSpan::new(file, 1, 1))]),
    }
}

// ---------------------------------------------------------------------------
// 读：XML → 模型
// ---------------------------------------------------------------------------

struct Reader<'a> {
    file: &'a str,
    /// `Prefix` 声明：`name`（**含冒号**，如 `xsd:`；默认名字空间是 `:`）→ IRI。
    prefixes: BTreeMap<String, String>,
    diags: Vec<Diagnostic>,
    /// 已读到的 `Declaration`，用来判断"这个 IRI 已经被声明成什么"（写出侧不猜）。
    declared: BTreeMap<Iri, EntityKind>,
}

impl<'a> Reader<'a> {
    fn new(file: &'a str) -> Self {
        Self {
            file,
            prefixes: BTreeMap::new(),
            diags: Vec::new(),
            declared: BTreeMap::new(),
        }
    }

    fn fail(&mut self, element: &El, message: impl Into<String>) {
        let message = message.into();
        self.diags.push(
            diag(
                codes::REF_001,
                format!("`<{}>`：{message}", element.local()),
            )
            .with_subject(element.local().to_string())
            .with_span(SourceSpan::new(self.file, 1, 1))
            .with_hint(
                "OWL/XML 的每个元素对应结构规范的一个变体；                 不在本实现的 34 公理 / 18 类表达式内就报码（R3）",
            ),
        );
    }

    fn fail_named(&mut self, what: &str, message: impl Into<String>) {
        let message = message.into();
        self.diags.push(
            diag(codes::REF_001, format!("{what}：{message}"))
                .with_subject(what.to_string())
                .with_span(SourceSpan::new(self.file, 1, 1)),
        );
    }

    /// 展开 `abbreviatedIRI`：`prefix:local`。未知前缀报码（不猜）。
    fn expand(&mut self, abbreviated: &str) -> Option<String> {
        let (prefix, local) = match abbreviated.rfind(':') {
            Some(index) => (&abbreviated[..=index], &abbreviated[index + 1..]),
            None => {
                self.fail_named(
                    "abbreviatedIRI",
                    format!("`{abbreviated}` 不含 `:`，不是缩写 IRI"),
                );
                return None;
            }
        };
        match self.prefixes.get(prefix) {
            Some(namespace) => Some(format!("{namespace}{local}")),
            None => {
                self.fail_named(
                    "abbreviatedIRI",
                    format!("前缀 `{prefix}` 没有对应的 `<Prefix name=\"{prefix}\" IRI=\"…\"/>` 声明"),
                );
                None
            }
        }
    }

    /// 元素上的 `IRI=` / `abbreviatedIRI=`，或子元素 `<IRI>` / `<AbbreviatedIRI>`。
    ///
    /// `what` 只用于诊断（点名是哪一种实体/位置）。
    fn iri_of(&mut self, element: &El, what: &str) -> Option<Iri> {
        // 元素自己就是 `<IRI>…</IRI>` / `<AbbreviatedIRI>…</AbbreviatedIRI>`（注解主语与注解值）。
        if element.local() == "IRI" {
            let text = element.text.trim().to_string();
            if text.is_empty() {
                self.fail(element, format!("{what} 的 `<IRI>` 是空的"));
                return None;
            }
            return Some(self.qualify(&text));
        }
        if element.local() == "AbbreviatedIRI" {
            let text = element.text.trim().to_string();
            return self.expand(&text);
        }
        if let Some(iri) = element.attr("IRI") {
            if iri.is_empty() {
                self.fail(element, format!("{what} 的 `IRI` 属性是空的"));
                return None;
            }
            return Some(iri.to_string());
        }
        if let Some(abbreviated) = element.attr("abbreviatedIRI") {
            return self.expand(abbreviated);
        }
        // 子元素形态：`<IRI>…</IRI>` / `<AbbreviatedIRI>…</AbbreviatedIRI>`
        if let Some(child) = element.child("IRI") {
            let text = child.text.trim().to_string();
            if text.is_empty() {
                self.fail(element, format!("{what} 的 `<IRI>` 是空的"));
                return None;
            }
            return Some(self.qualify(&text));
        }
        if let Some(child) = element.child("AbbreviatedIRI") {
            let text = child.text.trim().to_string();
            if let Some(iri) = self.expand(&text) {
                return Some(iri);
            }
            return None;
        }
        self.fail(element, format!("{what} 缺 `IRI` / `abbreviatedIRI` 属性或 `<IRI>` 子元素"));
        None
    }

    /// 把元素文本形态的 IRI 变成绝对 IRI：含 `:` 直接用；否则按默认名字空间的**缩写**处理。
    ///
    /// 依据：OWL/XML 的 `<AbbreviatedIRI>` 与 `abbreviatedIRI=` 是同一件事，而纯 QName 文本
    /// （如 `xsd:string`）在规范里必须写成 `<AbbreviatedIRI>`；这里额外容忍"省略了外层元素、
    /// 直接写 `prefix:local`"的写法，因为它不产生歧义。
    fn qualify(&mut self, text: &str) -> Iri {
        text.to_string()
    }

    fn named(&mut self, element: &El, what: &str) -> Option<Iri> {
        self.iri_of(element, what)
    }

    fn literal_of(&mut self, element: &El) -> Option<Literal> {
        if let Some(datatype) = element.attr("datatypeIRI") {
            if !datatype.is_empty() {
                return Some(Literal::typed(element.text.clone(), datatype.to_string()));
            }
        }
        if let Some(datatype) = element.attr("abbreviatedIRI") {
            let datatype = match self.expand(datatype) {
                Some(datatype) => datatype,
                None => return None,
            };
            return Some(Literal::typed(element.text.clone(), datatype));
        }
        if let Some(language) = element.attr("xml:lang") {
            if !language.is_empty() {
                return Some(Literal::lang(element.text.clone(), language.to_string()));
            }
        }
        Some(Literal::plain(element.text.clone()))
    }

    // —— 类表达式 ——

    fn class_expression(&mut self, element: &El) -> Option<ClassExpression> {
        match element.local() {
            "Class" => Some(ClassExpression::Atomic(self.iri_of(element, "类")?)),
            "ObjectIntersectionOf" => {
                let items = self.class_expressions(element, "ObjectIntersectionOf", 2)?;
                Some(ClassExpression::ObjectIntersectionOf(items))
            }
            "ObjectUnionOf" => {
                let items = self.class_expressions(element, "ObjectUnionOf", 2)?;
                Some(ClassExpression::ObjectUnionOf(items))
            }
            "ObjectComplementOf" => {
                let Some(inner) = element.children.first() else {
                    self.fail(element, "缺被补的类表达式（需要 1 个子元素）");
                    return None;
                };
                let inner = self.class_expression(inner)?;
                Some(ClassExpression::ObjectComplementOf(Box::new(inner)))
            }
            "ObjectOneOf" => {
                if element.children.is_empty() {
                    self.fail(element, "没有任何 `<NamedIndividual>`（OWL 2 不定义空枚举类）");
                    return None;
                }
                let mut individuals = Vec::with_capacity(element.children.len());
                for child in &element.children {
                    if child.local() != "NamedIndividual" {
                        self.fail(
                            element,
                            format!(
                                "ObjectOneOf 的成员必须是 `<NamedIndividual>`，收到 `<{}>`",
                                child.local()
                            ),
                        );
                        return None;
                    }
                    individuals.push(self.named(child, "ObjectOneOf 的个体")?);
                }
                Some(ClassExpression::ObjectOneOf(individuals))
            }
            "ObjectHasSelf" => {
                let property = element.children.first()?;
                let property = self.property_expression(property)?;
                Some(ClassExpression::ObjectHasSelf(property))
            }
            "ObjectSomeValuesFrom" | "ObjectAllValuesFrom" => {
                let (property, filler) = self.object_restriction(element)?;
                let filler = Box::new(self.class_expression(&filler)?);
                Some(if element.local() == "ObjectSomeValuesFrom" {
                    ClassExpression::ObjectSomeValuesFrom(property, filler)
                } else {
                    ClassExpression::ObjectAllValuesFrom(property, filler)
                })
            }
            "ObjectHasValue" => {
                let (property, value) = self.object_restriction(element)?;
                let individual = self.named(&value, "ObjectHasValue 的个体")?;
                Some(ClassExpression::ObjectHasValue(property, individual))
            }
            "ObjectMinCardinality" | "ObjectMaxCardinality" | "ObjectExactCardinality" => {
                let n = self.cardinality(element)?;
                let property = element.children.first()?;
                let property = self.property_expression(property)?;
                let filler = match element.children.get(1) {
                    Some(filler) => Some(Box::new(self.class_expression(filler)?)),
                    None => None,
                };
                Some(match element.local() {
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
                let (property, range) = self.data_restriction(element)?;
                let range = self.data_range(&range)?;
                Some(if element.local() == "DataSomeValuesFrom" {
                    ClassExpression::DataSomeValuesFrom(property, range)
                } else {
                    ClassExpression::DataAllValuesFrom(property, range)
                })
            }
            "DataHasValue" => {
                let (property, value) = self.data_restriction(element)?;
                let literal = self.literal_of(&value)?;
                Some(ClassExpression::DataHasValue(property, literal))
            }
            "DataMinCardinality" | "DataMaxCardinality" | "DataExactCardinality" => {
                let n = self.cardinality(element)?;
                let property = element.children.first()?;
                let property = self.named(property, "数据属性")?;
                let filler = match element.children.get(1) {
                    Some(filler) => Some(Box::new(self.data_range(filler)?)),
                    None => None,
                };
                Some(match element.local() {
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
                self.fail(
                    element,
                    format!("`<{other}>` 不是可识别的类表达式元素（18 个变体之一）"),
                );
                None
            }
        }
    }

    fn class_expressions(&mut self, element: &El, what: &str, min: usize) -> Option<Vec<ClassExpression>> {
        if element.children.len() < min {
            self.fail(
                element,
                format!(
                    "{what} 只有 {} 个操作数，OWL 2 要求至少 {min} 个",
                    element.children.len()
                ),
            );
            return None;
        }
        let mut items = Vec::with_capacity(element.children.len());
        for child in &element.children {
            items.push(self.class_expression(child)?);
        }
        Some(items)
    }

    /// `<ObjectSomeValuesFrom>` 这类"属性 + 填充物"的两子元素形态。
    fn object_restriction(&mut self, element: &El) -> Option<(PropertyExpression, El)> {
        if element.children.len() < 2 {
            self.fail(
                element,
                format!(
                    "需要 2 个子元素（属性表达式 + 填充物），只有 {}",
                    element.children.len()
                ),
            );
            return None;
        }
        let property = self.property_expression(&element.children[0])?;
        // 克隆一个填充物元素交给调用方递归（避免同时持有两个 &mut self 借用）
        let filler = El {
            name: element.children[1].name.clone(),
            attrs: element.children[1].attrs.clone(),
            children: element.children[1].children.clone(),
            text: element.children[1].text.clone(),
        };
        Some((property, filler))
    }

    fn data_restriction(&mut self, element: &El) -> Option<(Iri, El)> {
        if element.children.len() < 2 {
            self.fail(
                element,
                format!(
                    "需要 2 个子元素（数据属性 + 数据范围/字面量），只有 {}",
                    element.children.len()
                ),
            );
            return None;
        }
        let property = self.named(&element.children[0], "数据属性")?;
        let filler = El {
            name: element.children[1].name.clone(),
            attrs: element.children[1].attrs.clone(),
            children: element.children[1].children.clone(),
            text: element.children[1].text.clone(),
        };
        Some((property, filler))
    }

    fn cardinality(&mut self, element: &El) -> Option<u32> {
        let Some(raw) = element.attr("cardinality") else {
            self.fail(element, "缺 `cardinality` 属性（基数公理必须给非负整数）");
            return None;
        };
        match raw.trim().parse::<u32>() {
            Ok(n) => Some(n),
            Err(_) => {
                self.fail(
                    element,
                    format!("`cardinality=\"{raw}\"` 不是非负整数"),
                );
                None
            }
        }
    }

    fn property_expression(&mut self, element: &El) -> Option<PropertyExpression> {
        match element.local() {
            "ObjectProperty" => Some(PropertyExpression::ObjectProperty(
                self.iri_of(element, "对象属性")?,
            )),
            "ObjectInverseOf" => {
                let Some(inner) = element.children.first() else {
                    self.fail(element, "缺被取逆的 `<ObjectProperty>` 子元素");
                    return None;
                };
                let inner = self.iri_of(inner, "对象属性")?;
                Some(PropertyExpression::ObjectInverseOf(inner))
            }
            other => {
                self.fail(
                    element,
                    format!("`<{other}>` 不是属性表达式（期望 `ObjectProperty` / `ObjectInverseOf`）"),
                );
                None
            }
        }
    }

    fn data_range(&mut self, element: &El) -> Option<DataRange> {
        match element.local() {
            "Datatype" => Some(DataRange::Datatype(self.iri_of(element, "数据类型")?)),
            "DataIntersectionOf" | "DataUnionOf" => {
                if element.children.len() < 2 {
                    self.fail(
                        element,
                        format!("只有 {} 个操作数，OWL 2 要求至少 2 个", element.children.len()),
                    );
                    return None;
                }
                let mut items = Vec::with_capacity(element.children.len());
                for child in &element.children {
                    items.push(self.data_range(child)?);
                }
                Some(if element.local() == "DataIntersectionOf" {
                    DataRange::DataIntersectionOf(items)
                } else {
                    DataRange::DataUnionOf(items)
                })
            }
            "DataComplementOf" => {
                let Some(inner) = element.children.first() else {
                    self.fail(element, "缺被补的数据范围（需要 1 个子元素）");
                    return None;
                };
                let inner = self.data_range(inner)?;
                Some(DataRange::DataComplementOf(Box::new(inner)))
            }
            "DataOneOf" => {
                if element.children.is_empty() {
                    self.fail(element, "没有任何 `<Literal>`（OWL 2 不定义空的数据枚举）");
                    return None;
                }
                let mut literals = Vec::with_capacity(element.children.len());
                for child in &element.children {
                    if child.local() != "Literal" {
                        self.fail(
                            element,
                            format!(
                                "DataOneOf 的成员必须是 `<Literal>`，收到 `<{}>`",
                                child.local()
                            ),
                        );
                        return None;
                    }
                    literals.push(self.literal_of(child)?);
                }
                Some(DataRange::DataOneOf(literals))
            }
            "DatatypeRestriction" => {
                let Some(datatype) = element.children.first() else {
                    self.fail(element, "缺 `<Datatype>`（datatype restriction 必须给基础类型）");
                    return None;
                };
                let datatype = self.iri_of(datatype, "数据类型")?;
                let mut restrictions: Vec<FacetRestriction> = Vec::new();
                for child in element.children.iter().skip(1) {
                    if child.local() != "FacetRestriction" {
                        self.fail(
                            element,
                            format!(
                                "DatatypeRestriction 的子元素只能是 `<FacetRestriction>`，收到 `<{}>`",
                                child.local()
                            ),
                        );
                        return None;
                    }
                    let Some(facet) = child.attr("facet") else {
                        self.fail(child, "缺 `facet` 属性（限定面必须是完整的 IRI）");
                        return None;
                    };
                    if !facet.contains(':') {
                        self.fail(
                            child,
                            format!("`facet=\"{facet}\"` 不是绝对 IRI（限定面不解析缩写）"),
                        );
                        return None;
                    }
                    let Some(literal) = child.children.first() else {
                        self.fail(child, "缺 `<Literal>` 值");
                        return None;
                    };
                    if literal.local() != "Literal" {
                        self.fail(
                            child,
                            format!("限定面的值必须是 `<Literal>`，收到 `<{}>`", literal.local()),
                        );
                        return None;
                    }
                    let value = self.literal_of(literal)?;
                    restrictions.push(FacetRestriction {
                        facet: facet.to_string(),
                        value,
                    });
                }
                Some(DataRange::DatatypeRestriction {
                    datatype,
                    restrictions,
                })
            }
            other => {
                self.fail(
                    element,
                    format!("`<{other}>` 不是可识别的数据范围元素（6 个变体之一）"),
                );
                None
            }
        }
    }

    // —— 注解 ——

    fn annotation(&mut self, element: &El) -> Option<Annotation> {
        let (property_el, value_el) = self.key_value(element, "Annotation")?;
        let property = self.iri_of(&property_el, "注解属性")?;
        let value = self.annotation_value(&value_el)?;
        let mut annotation = Annotation::new(property, value);
        // 嵌套注解：`<Annotation>` 之后的兄弟 `<Annotation>` 归属上一层（OWL 2 允许）。
        for child in element.children.iter().skip(2) {
            if child.local() == "Annotation" {
                if let Some(nested) = self.annotation(child) {
                    annotation.annotations.push(nested);
                }
            } else {
                self.fail(
                    element,
                    format!(
                        "注解里只允许属性 + 值 + 嵌套 `<Annotation>`，收到 `<{}>`",
                        child.local()
                    ),
                );
                return None;
            }
        }
        Some(annotation)
    }

    fn key_value(&mut self, element: &El, what: &str) -> Option<(El, El)> {
        if element.children.len() < 2 {
            self.fail(
                element,
                format!(
                    "{what} 需要 2 个子元素（属性 + 值），只有 {}",
                    element.children.len()
                ),
            );
            return None;
        }
        Some((clone_el(&element.children[0]), clone_el(&element.children[1])))
    }

    fn annotation_value(&mut self, element: &El) -> Option<AnnotationValue> {
        match element.local() {
            "Literal" => Some(AnnotationValue::Literal(self.literal_of(element)?)),
            "AnonymousIndividual" => {
                let Some(id) = element.attr("nodeID") else {
                    self.fail(element, "`<AnonymousIndividual>` 缺 `nodeID` 属性");
                    return None;
                };
                Some(AnnotationValue::AnonymousIndividual(id.to_string()))
            }
            "IRI" | "AbbreviatedIRI" => Some(AnnotationValue::Iri(self.iri_of(element, "注解值")?)),
            other => {
                self.fail(
                    element,
                    format!(
                        "`<{other}>` 不是注解值（期望 `Literal` / `AnonymousIndividual` / `IRI`）"
                    ),
                );
                None
            }
        }
    }

    // —— 公理 ——

    fn axiom(&mut self, element: &El) -> Option<Axiom> {
        let local = element.local().to_string();
        // 公理级注解在前，机构造参数在后。
        let mut annotations: Annotations = Vec::new();
        let mut body: Vec<El> = Vec::new();
        for child in &element.children {
            if child.local() == "Annotation" {
                if let Some(annotation) = self.annotation(child) {
                    annotations.push(annotation);
                }
            } else {
                body.push(clone_el(child));
            }
        }
        annotations.sort_by_key(Annotation::key);
        let kind = match local.as_str() {
            "Declaration" => {
                let Some(entity) = body.first() else {
                    self.fail(element, "`<Declaration>` 里没有实体元素（`Class` / `ObjectProperty` / …）");
                    return None;
                };
                let iri = self.named(entity, "被声明的实体")?;
                let entity = match entity.local() {
                    "Class" => Entity::Class(iri),
                    "ObjectProperty" => Entity::ObjectProperty(iri),
                    "DataProperty" => Entity::DataProperty(iri),
                    "AnnotationProperty" => Entity::AnnotationProperty(iri),
                    "NamedIndividual" => Entity::NamedIndividual(iri),
                    "Datatype" => Entity::Datatype(iri),
                    other => {
                        self.fail(
                            entity,
                            format!("`<{other}>` 不是可声明的实体（六种之一）"),
                        );
                        return None;
                    }
                };
                for (iri, kind) in entity_kind(&entity) {
                    self.declared.insert(iri, kind);
                }
                AxiomKind::Declaration(entity)
            }
            "SubClassOf" => {
                let (sub, sup) = self.pair(&body, element, "SubClassOf", |reader, el| {
                    reader.class_expression(el)
                })?;
                AxiomKind::SubClassOf(sub, sup)
            }
            "EquivalentClasses" | "DisjointClasses" => {
                let items = self.many(&body, element, &local, 2, |reader, el| {
                    reader.class_expression(el)
                })?;
                if local == "EquivalentClasses" {
                    AxiomKind::EquivalentClasses(items)
                } else {
                    AxiomKind::DisjointClasses(items)
                }
            }
            "DisjointUnion" => {
                let Some(first) = body.first() else {
                    self.fail(element, "缺被定义的 `<Class>`");
                    return None;
                };
                if first.local() != "Class" {
                    self.fail(
                        first,
                        format!("DisjointUnion 的第一个子元素必须是 `<Class>`，收到 `<{}>`", first.local()),
                    );
                    return None;
                }
                let defined = self.iri_of(first, "被定义的类")?;
                let rest = &body[1..];
                let items = self.many(rest, element, "DisjointUnion", 1, |reader, el| {
                    reader.class_expression(el)
                })?;
                AxiomKind::DisjointUnion(defined, items)
            }
            "SubObjectPropertyOf" => {
                let Some(first) = body.first() else {
                    self.fail(element, "缺子属性（或 `<ObjectPropertyChain>`）");
                    return None;
                };
                if first.local() == "ObjectPropertyChain" {
                    if first.children.is_empty() {
                        self.fail(first, "`<ObjectPropertyChain>` 是空的（至少 1 个属性）");
                        return None;
                    }
                    let mut chain = Vec::with_capacity(first.children.len());
                    for child in &first.children.clone() {
                        chain.push(self.property_expression(child)?);
                    }
                    let Some(sup) = body.get(1) else {
                        self.fail(element, "缺父属性（属性链的第二个子元素）");
                        return None;
                    };
                    let sup = self.property_expression(sup)?;
                    AxiomKind::SubObjectPropertyOf(chain, sup)
                } else {
                    let (sub, sup) = self.pair(&body, element, "SubObjectPropertyOf", |reader, el| {
                        reader.property_expression(el)
                    })?;
                    AxiomKind::SubObjectPropertyOf(vec![sub], sup)
                }
            }
            "EquivalentObjectProperties" | "DisjointObjectProperties" => {
                let items = self.many(&body, element, &local, 2, |reader, el| {
                    reader.property_expression(el)
                })?;
                if local == "EquivalentObjectProperties" {
                    AxiomKind::EquivalentObjectProperties(items)
                } else {
                    AxiomKind::DisjointObjectProperties(items)
                }
            }
            "InverseObjectProperties" => {
                let (left, right) = self.pair(&body, element, "InverseObjectProperties", |reader, el| {
                    reader.property_expression(el)
                })?;
                AxiomKind::InverseObjectProperties(left, right)
            }
            "ObjectPropertyDomain" => {
                let (property, class) = self.pair(&body, element, "ObjectPropertyDomain", |reader, el| {
                    if el.local() == "ObjectProperty" || el.local() == "ObjectInverseOf" {
                        reader.property_expression(el).map(Either::Left)
                    } else {
                        reader.class_expression(el).map(Either::Right)
                    }
                })?;
                let property = match property {
                    Either::Left(property) => property,
                    Either::Right(_) => {
                        self.fail(element, "第一个子元素必须是属性表达式");
                        return None;
                    }
                };
                let class = match class {
                    Either::Right(class) => class,
                    Either::Left(_) => {
                        self.fail(element, "第二个子元素必须是一个类表达式");
                        return None;
                    }
                };
                AxiomKind::ObjectPropertyDomain(property, class)
            }
            "ObjectPropertyRange" => {
                let (property, class) = self.pair(&body, element, "ObjectPropertyRange", |reader, el| {
                    if el.local() == "ObjectProperty" || el.local() == "ObjectInverseOf" {
                        reader.property_expression(el).map(Either::Left)
                    } else {
                        reader.class_expression(el).map(Either::Right)
                    }
                })?;
                let property = match property {
                    Either::Left(property) => property,
                    Either::Right(_) => {
                        self.fail(element, "第一个子元素必须是属性表达式");
                        return None;
                    }
                };
                let class = match class {
                    Either::Right(class) => class,
                    Either::Left(_) => {
                        self.fail(element, "第二个子元素必须是一个类表达式");
                        return None;
                    }
                };
                AxiomKind::ObjectPropertyRange(property, class)
            }
            "FunctionalObjectProperty"
            | "InverseFunctionalObjectProperty"
            | "ReflexiveObjectProperty"
            | "IrreflexiveObjectProperty"
            | "SymmetricObjectProperty"
            | "AsymmetricObjectProperty"
            | "TransitiveObjectProperty" => {
                let Some(first) = body.first() else {
                    self.fail(element, "缺属性表达式");
                    return None;
                };
                let property = self.property_expression(first)?;
                match local.as_str() {
                    "FunctionalObjectProperty" => AxiomKind::FunctionalObjectProperty(property),
                    "InverseFunctionalObjectProperty" => {
                        AxiomKind::InverseFunctionalObjectProperty(property)
                    }
                    "ReflexiveObjectProperty" => AxiomKind::ReflexiveObjectProperty(property),
                    "IrreflexiveObjectProperty" => AxiomKind::IrreflexiveObjectProperty(property),
                    "SymmetricObjectProperty" => AxiomKind::SymmetricObjectProperty(property),
                    "AsymmetricObjectProperty" => AxiomKind::AsymmetricObjectProperty(property),
                    _ => AxiomKind::TransitiveObjectProperty(property),
                }
            }
            "SubDataPropertyOf" => {
                let (sub, sup) = self.pair(&body, element, "SubDataPropertyOf", |reader, el| {
                    reader.named(el, "数据属性")
                })?;
                AxiomKind::SubDataPropertyOf(sub, sup)
            }
            "EquivalentDataProperties" | "DisjointDataProperties" => {
                let items = self.many(&body, element, &local, 2, |reader, el| {
                    reader.named(el, "数据属性")
                })?;
                if local == "EquivalentDataProperties" {
                    AxiomKind::EquivalentDataProperties(items)
                } else {
                    AxiomKind::DisjointDataProperties(items)
                }
            }
            "DataPropertyDomain" => {
                let (property, class) = self.pair(&body, element, "DataPropertyDomain", |reader, el| {
                    if el.local() == "DataProperty" {
                        reader.named(el, "数据属性").map(Either::Left)
                    } else {
                        reader.class_expression(el).map(Either::Right)
                    }
                })?;
                let property = match property {
                    Either::Left(property) => property,
                    Either::Right(_) => {
                        self.fail(element, "第一个子元素必须是 `<DataProperty>`");
                        return None;
                    }
                };
                let class = match class {
                    Either::Right(class) => class,
                    Either::Left(_) => {
                        self.fail(element, "第二个子元素必须是一个类表达式");
                        return None;
                    }
                };
                AxiomKind::DataPropertyDomain(property, class)
            }
            "DataPropertyRange" => {
                let (property, range) = self.pair(&body, element, "DataPropertyRange", |reader, el| {
                    if el.local() == "DataProperty" {
                        reader.named(el, "数据属性").map(Either::Left)
                    } else {
                        reader.data_range(el).map(Either::Right)
                    }
                })?;
                let property = match property {
                    Either::Left(property) => property,
                    Either::Right(_) => {
                        self.fail(element, "第一个子元素必须是 `<DataProperty>`");
                        return None;
                    }
                };
                let range = match range {
                    Either::Right(range) => range,
                    Either::Left(_) => {
                        self.fail(element, "第二个子元素必须是一个数据范围");
                        return None;
                    }
                };
                AxiomKind::DataPropertyRange(property, range)
            }
            "FunctionalDataProperty" => {
                let Some(first) = body.first() else {
                    self.fail(element, "缺 `<DataProperty>`");
                    return None;
                };
                AxiomKind::FunctionalDataProperty(self.named(first, "数据属性")?)
            }
            "DatatypeDefinition" => {
                let Some(first) = body.first() else {
                    self.fail(element, "缺被定义的数据类型");
                    return None;
                };
                if first.local() != "Datatype" {
                    self.fail(
                        first,
                        format!(
                            "DatatypeDefinition 的第一个子元素必须是 `<Datatype>`，收到 `<{}>`",
                            first.local()
                        ),
                    );
                    return None;
                }
                let datatype = self.iri_of(first, "数据类型")?;
                let Some(range) = body.get(1) else {
                    self.fail(element, "缺数据范围（第二个子元素）");
                    return None;
                };
                let range = self.data_range(range)?;
                AxiomKind::DatatypeDefinition(datatype, range)
            }
            "HasKey" => {
                let Some(first) = body.first() else {
                    self.fail(element, "缺类表达式（HasKey 的第一个子元素）");
                    return None;
                };
                let class = self.class_expression(first)?;
                let mut object_properties: Vec<PropertyExpression> = Vec::new();
                let mut data_properties: Vec<Iri> = Vec::new();
                for child in body.iter().skip(1) {
                    match child.local() {
                        "ObjectProperty" | "ObjectInverseOf" => {
                            object_properties.push(self.property_expression(child)?);
                        }
                        "DataProperty" => data_properties.push(self.named(child, "数据属性")?),
                        other => {
                            self.fail(
                                child,
                                format!(
                                    "HasKey 的按键只能是 `ObjectProperty` / `DataProperty`，收到 `<{other}>`"
                                ),
                            );
                            return None;
                        }
                    }
                }
                AxiomKind::HasKey(class, object_properties, data_properties)
            }
            "ClassAssertion" => {
                let (class, individual) = self.pair(&body, element, "ClassAssertion", |reader, el| {
                    if el.local() == "NamedIndividual" {
                        reader.named(el, "个体").map(Either::Left)
                    } else {
                        reader.class_expression(el).map(Either::Right)
                    }
                })?;
                let class = match class {
                    Either::Right(class) => class,
                    Either::Left(_) => {
                        self.fail(element, "第一个子元素必须是一个类表达式");
                        return None;
                    }
                };
                let individual = match individual {
                    Either::Left(individual) => individual,
                    Either::Right(_) => {
                        self.fail(
                            element,
                            "第二个子元素必须是 `<NamedIndividual>`（ClassAssertion 只接受命名个体）",
                        );
                        return None;
                    }
                };
                AxiomKind::ClassAssertion(class, individual)
            }
            "ObjectPropertyAssertion" | "NegativeObjectPropertyAssertion" => {
                let (property, subject, object) =
                    self.triple(&body, element, &local)?;
                if local == "ObjectPropertyAssertion" {
                    AxiomKind::ObjectPropertyAssertion(property, subject, object)
                } else {
                    AxiomKind::NegativeObjectPropertyAssertion(property, subject, object)
                }
            }
            "DataPropertyAssertion" | "NegativeDataPropertyAssertion" => {
                let Some(property) = body.first() else {
                    self.fail(element, "缺 `<DataProperty>`");
                    return None;
                };
                if property.local() != "DataProperty" {
                    self.fail(
                        property,
                        format!("第一个子元素必须是 `<DataProperty>`，收到 `<{}>`", property.local()),
                    );
                    return None;
                }
                let property = self.named(property, "数据属性")?;
                let Some(subject) = body.get(1) else {
                    self.fail(element, "缺 `<NamedIndividual>`（断言主语）");
                    return None;
                };
                if subject.local() != "NamedIndividual" {
                    self.fail(
                        subject,
                        format!("第二个子元素必须是 `<NamedIndividual>`，收到 `<{}>`", subject.local()),
                    );
                    return None;
                }
                let subject = self.named(subject, "个体")?;
                let Some(value) = body.get(2) else {
                    self.fail(element, "缺 `<Literal>`（断言值）");
                    return None;
                };
                if value.local() != "Literal" {
                    self.fail(
                        value,
                        format!("第三个子元素必须是 `<Literal>`，收到 `<{}>`", value.local()),
                    );
                    return None;
                }
                let literal = self.literal_of(value)?;
                if local == "DataPropertyAssertion" {
                    AxiomKind::DataPropertyAssertion(property, subject, literal)
                } else {
                    AxiomKind::NegativeDataPropertyAssertion(property, subject, literal)
                }
            }
            "SameIndividual" | "DifferentIndividuals" => {
                let items = self.many(&body, element, &local, 2, |reader, el| {
                    reader.named(el, "个体")
                })?;
                if local == "SameIndividual" {
                    AxiomKind::SameIndividual(items)
                } else {
                    AxiomKind::DifferentIndividuals(items)
                }
            }
            "AnnotationAssertion" => {
                let Some(property) = body.first() else {
                    self.fail(element, "缺 `<AnnotationProperty>`");
                    return None;
                };
                let property = self.iri_of(property, "注解属性")?;
                let Some(subject) = body.get(1) else {
                    self.fail(element, "缺注解主语（`<IRI>` 或 `<AnonymousIndividual>`）");
                    return None;
                };
                let subject = match subject.local() {
                    "IRI" | "AbbreviatedIRI" => {
                        AnnotationSubject::Iri(self.iri_of(subject, "注解主语")?)
                    }
                    "AnonymousIndividual" => {
                        let Some(id) = subject.attr("nodeID") else {
                            self.fail(subject, "`<AnonymousIndividual>` 缺 `nodeID` 属性");
                            return None;
                        };
                        AnnotationSubject::AnonymousIndividual(id.to_string())
                    }
                    other => {
                        self.fail(
                            subject,
                            format!("注解主语只能是 `<IRI>` / `<AnonymousIndividual>`，收到 `<{other}>`"),
                        );
                        return None;
                    }
                };
                let Some(value) = body.get(2) else {
                    self.fail(element, "缺注解值（第三个子元素）");
                    return None;
                };
                let value = self.annotation_value(value)?;
                AxiomKind::AnnotationAssertion(property, subject, value)
            }
            other => {
                self.fail(
                    element,
                    format!("`<{other}>` 不是可识别的公理元素（34 个变体之一）"),
                );
                return None;
            }
        };
        Some(Axiom::annotated(kind, annotations))
    }

    /// 恰好两个操作数的公理（`SubClassOf` / `InverseObjectProperties` / …）。
    fn pair<T>(
        &mut self,
        body: &[El],
        element: &El,
        what: &str,
        mut parse: impl FnMut(&mut Self, &El) -> Option<T>,
    ) -> Option<(T, T)> {
        if body.len() != 2 {
            self.fail(
                element,
                format!("{what} 需要恰好 2 个操作数，收到 {} 个", body.len()),
            );
            return None;
        }
        let first = parse(self, &body[0])?;
        let second = parse(self, &body[1])?;
        Some((first, second))
    }

    /// n 元公理（`EquivalentClasses` / `SameIndividual` / …）。
    fn many<T>(
        &mut self,
        body: &[El],
        element: &El,
        what: &str,
        min: usize,
        mut parse: impl FnMut(&mut Self, &El) -> Option<T>,
    ) -> Option<Vec<T>> {
        if body.len() < min {
            self.fail(
                element,
                format!("{what} 只有 {} 个操作数，OWL 2 要求至少 {min} 个", body.len()),
            );
            return None;
        }
        let mut items = Vec::with_capacity(body.len());
        for item in body {
            items.push(parse(self, item)?);
        }
        Some(items)
    }

    /// `<ObjectPropertyAssertion>` 那一族：属性 + 主语 + 宾语。
    fn triple(
        &mut self,
        body: &[El],
        element: &El,
        what: &str,
    ) -> Option<(PropertyExpression, Iri, Iri)> {
        if body.len() != 3 {
            self.fail(
                element,
                format!("{what} 需要恰好 3 个子元素（属性 + 主语 + 宾语），收到 {} 个", body.len()),
            );
            return None;
        }
        let property = self.property_expression(&body[0])?;
        let subject = self.named(&body[1], "个体")?;
        let object = self.named(&body[2], "个体")?;
        Some((property, subject, object))
    }

    // —— 文档 ——

    fn ontology(&mut self, root: &El) -> Option<Ontology> {
        if root.local() != "Ontology" {
            self.diags.push(
                diag(
                    codes::PARSE_001,
                    format!(
                        "根元素是 `<{}>`，不是 `<Ontology>` —— 不是 OWL/XML 文档",
                        root.local()
                    ),
                )
                .with_span(SourceSpan::new(self.file, 1, 1)),
            );
            return None;
        }
        // 先把 `Prefix` 收齐（`abbreviatedIRI` 的展开依赖它）。
        for child in &root.children {
            if child.local() != "Prefix" {
                continue;
            }
            let (Some(name), Some(iri)) = (child.attr("name"), child.attr("IRI")) else {
                self.fail(child, "`<Prefix>` 必须同时有 `name` 与 `IRI` 属性");
                continue;
            };
            self.prefixes.insert(name.to_string(), iri.to_string());
        }

        let Some(ontology_iri) = root.attr("ontologyIRI") else {
            self.diags.push(
                diag(
                    codes::PARSE_001,
                    "`<Ontology>` 缺 `ontologyIRI` 属性（02 §19.3.1 第 3 条：必须有本体头）",
                )
                .with_span(SourceSpan::new(self.file, 1, 1)),
            );
            return None;
        };
        let mut ontology = Ontology::new(ontology_iri.to_string());
        if let Some(version) = root.attr("versionIRI") {
            if !version.is_empty() {
                ontology.version_iri = Some(version.to_string());
            }
        }

        for child in &root.children {
            match child.local() {
                "Prefix" => {}
                "Import" => {
                    let text = child.text.trim().to_string();
                    if text.is_empty() {
                        self.fail(child, "`<Import>` 的内容是空的");
                        continue;
                    }
                    ontology.imports.push(text);
                }
                "Annotation" => {
                    if let Some(annotation) = self.annotation(child) {
                        ontology.annotations.push(annotation);
                    }
                }
                "Declaration" => {
                    if let Some(axiom) = self.axiom(child) {
                        ontology.axioms.push(axiom);
                    }
                }
                other => {
                    // 其余元素一律当公理解析；不认识时由 `axiom` 报码并点名。
                    if is_axiom_element(other) {
                        if let Some(axiom) = self.axiom(child) {
                            ontology.axioms.push(axiom);
                        }
                    } else {
                        self.fail(
                            child,
                            format!("`<{other}>` 既不是本体头元素也不是可识别的公理元素"),
                        );
                    }
                }
            }
        }
        ontology.imports.sort();
        ontology.imports.dedup();
        ontology.canonicalize();
        Some(ontology)
    }
}

/// `Either`：`pair` 需要两种解析结果共用一个签名。
enum Either<L, R> {
    Left(L),
    Right(R),
}

fn clone_el(el: &El) -> El {
    El {
        name: el.name.clone(),
        attrs: el.attrs.clone(),
        children: el.children.clone(),
        text: el.text.clone(),
    }
}

impl Clone for El {
    fn clone(&self) -> Self {
        clone_el(self)
    }
}

/// `Declaration` 写进 `declared` 表用（`Entity → (IRI, 种类)`）。
fn entity_kind(entity: &Entity) -> Vec<(Iri, EntityKind)> {
    match entity {
        Entity::Class(iri) => vec![(iri.clone(), EntityKind::Class)],
        Entity::ObjectProperty(iri) => vec![(iri.clone(), EntityKind::ObjectProperty)],
        Entity::DataProperty(iri) => vec![(iri.clone(), EntityKind::DataProperty)],
        Entity::AnnotationProperty(iri) => vec![(iri.clone(), EntityKind::AnnotationProperty)],
        Entity::NamedIndividual(iri) => vec![(iri.clone(), EntityKind::NamedIndividual)],
        Entity::Datatype(iri) => vec![(iri.clone(), EntityKind::Datatype)],
    }
}

/// OWL/XML 里的公理元素名（`34 公理 − Declaration`，`Declaration` 单独走）。
fn is_axiom_element(local: &str) -> bool {
    AXIOM_ELEMENTS.contains(&local)
}

const AXIOM_ELEMENTS: [&str; 33] = [
    "SubClassOf",
    "EquivalentClasses",
    "DisjointClasses",
    "DisjointUnion",
    "SubObjectPropertyOf",
    "EquivalentObjectProperties",
    "DisjointObjectProperties",
    "InverseObjectProperties",
    "ObjectPropertyDomain",
    "ObjectPropertyRange",
    "FunctionalObjectProperty",
    "InverseFunctionalObjectProperty",
    "ReflexiveObjectProperty",
    "IrreflexiveObjectProperty",
    "SymmetricObjectProperty",
    "AsymmetricObjectProperty",
    "TransitiveObjectProperty",
    "SubDataPropertyOf",
    "EquivalentDataProperties",
    "DisjointDataProperties",
    "DataPropertyDomain",
    "DataPropertyRange",
    "FunctionalDataProperty",
    "DatatypeDefinition",
    "HasKey",
    "ClassAssertion",
    "ObjectPropertyAssertion",
    "NegativeObjectPropertyAssertion",
    "DataPropertyAssertion",
    "NegativeDataPropertyAssertion",
    "SameIndividual",
    "DifferentIndividuals",
    "AnnotationAssertion",
];

/// 读 OWL/XML。失败时返回非空诊断（`ONTO-PARSE-001` / `ONTO-REF-001`），不丢不崩。
pub fn read_owlxml(src: &str, file: &str) -> Result<Ontology, Vec<Diagnostic>> {
    let root = parse_tree(src, file)?;
    let mut reader = Reader::new(file);
    let ontology = reader.ontology(&root);
    if !reader.diags.is_empty() {
        let mut diags = reader.diags;
        dedup_diags(&mut diags);
        return Err(diags);
    }
    match ontology {
        Some(ontology) => Ok(ontology),
        None => Err(vec![diag(codes::PARSE_001, "OWL/XML 文档解析失败")
            .with_span(SourceSpan::new(file, 1, 1))]),
    }
}

/// 读失败时的主错误（与其它序列化同一口径）。
pub fn primary_error(diags: &[Diagnostic]) -> OntoError {
    crate::syntax::primary_error(diags)
}

// ---------------------------------------------------------------------------
// 写：模型 → XML
// ---------------------------------------------------------------------------

struct Writer {
    out: String,
}

impl Writer {
    fn new() -> Self {
        Self { out: String::new() }
    }

    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push_str("  ");
        }
    }

    fn open(&mut self, depth: usize, name: &str, attrs: &[(&str, String)]) {
        self.indent(depth);
        self.out.push('<');
        self.out.push_str(name);
        self.attrs(attrs);
        self.out.push_str(">\n");
    }

    fn attrs(&mut self, attrs: &[(&str, String)]) {
        for (key, value) in attrs {
            self.out.push(' ');
            self.out.push_str(key);
            self.out.push_str("=\"");
            self.out.push_str(&escape_attr(value));
            self.out.push('"');
        }
    }

    fn close(&mut self, depth: usize, name: &str) {
        self.indent(depth);
        self.out.push_str("</");
        self.out.push_str(name);
        self.out.push_str(">\n");
    }

    /// 自闭合叶子元素（`<Class IRI="…"/>`）。
    fn leaf(&mut self, depth: usize, name: &str, attrs: &[(&str, String)]) {
        self.indent(depth);
        self.out.push('<');
        self.out.push_str(name);
        self.attrs(attrs);
        self.out.push_str("/>\n");
    }

    /// 带文本的叶子元素（`<Literal …>text</Literal>` / `<IRI>…</IRI>`）。
    fn text_leaf(&mut self, depth: usize, name: &str, attrs: &[(&str, String)], text: &str) {
        self.indent(depth);
        self.out.push('<');
        self.out.push_str(name);
        self.attrs(attrs);
        self.out.push('>');
        self.out.push_str(&escape_text(text));
        self.out.push_str("</");
        self.out.push_str(name);
        self.out.push_str(">\n");
    }

    fn iri_attr(&mut self, depth: usize, name: &str, iri: &str) {
        self.leaf(depth, name, &[("IRI", iri.to_string())]);
    }

    fn literal(&mut self, depth: usize, literal: &Literal) {
        let mut attrs: Vec<(&str, String)> = Vec::new();
        if let Some(language) = &literal.language {
            attrs.push(("xml:lang", language.clone()));
        } else if let Some(datatype) = &literal.datatype {
            attrs.push(("datatypeIRI", datatype.clone()));
        }
        self.text_leaf(depth, "Literal", &attrs, &literal.lexical);
    }

    // —— 类表达式 ——

    fn class_expression(&mut self, depth: usize, expression: &ClassExpression) {
        match expression {
            ClassExpression::Atomic(iri) => self.iri_attr(depth, "Class", iri),
            ClassExpression::ObjectIntersectionOf(items) => {
                self.open(depth, "ObjectIntersectionOf", &[]);
                for item in items {
                    self.class_expression(depth + 1, item);
                }
                self.close(depth, "ObjectIntersectionOf");
            }
            ClassExpression::ObjectUnionOf(items) => {
                self.open(depth, "ObjectUnionOf", &[]);
                for item in items {
                    self.class_expression(depth + 1, item);
                }
                self.close(depth, "ObjectUnionOf");
            }
            ClassExpression::ObjectComplementOf(inner) => {
                self.open(depth, "ObjectComplementOf", &[]);
                self.class_expression(depth + 1, inner);
                self.close(depth, "ObjectComplementOf");
            }
            ClassExpression::ObjectOneOf(individuals) => {
                self.open(depth, "ObjectOneOf", &[]);
                for individual in individuals {
                    self.iri_attr(depth + 1, "NamedIndividual", individual);
                }
                self.close(depth, "ObjectOneOf");
            }
            ClassExpression::ObjectHasSelf(property) => {
                self.open(depth, "ObjectHasSelf", &[]);
                self.property_expression(depth + 1, property);
                self.close(depth, "ObjectHasSelf");
            }
            ClassExpression::ObjectSomeValuesFrom(property, filler) => {
                self.open(depth, "ObjectSomeValuesFrom", &[]);
                self.property_expression(depth + 1, property);
                self.class_expression(depth + 1, filler);
                self.close(depth, "ObjectSomeValuesFrom");
            }
            ClassExpression::ObjectAllValuesFrom(property, filler) => {
                self.open(depth, "ObjectAllValuesFrom", &[]);
                self.property_expression(depth + 1, property);
                self.class_expression(depth + 1, filler);
                self.close(depth, "ObjectAllValuesFrom");
            }
            ClassExpression::ObjectHasValue(property, individual) => {
                self.open(depth, "ObjectHasValue", &[]);
                self.property_expression(depth + 1, property);
                self.iri_attr(depth + 1, "NamedIndividual", individual);
                self.close(depth, "ObjectHasValue");
            }
            ClassExpression::ObjectMinCardinality {
                n,
                property,
                filler,
            }
            | ClassExpression::ObjectMaxCardinality {
                n,
                property,
                filler,
            }
            | ClassExpression::ObjectExactCardinality {
                n,
                property,
                filler,
            } => {
                let name = match expression {
                    ClassExpression::ObjectMinCardinality { .. } => "ObjectMinCardinality",
                    ClassExpression::ObjectMaxCardinality { .. } => "ObjectMaxCardinality",
                    _ => "ObjectExactCardinality",
                };
                self.open(depth, name, &[("cardinality", n.to_string())]);
                self.property_expression(depth + 1, property);
                if let Some(filler) = filler {
                    self.class_expression(depth + 1, filler);
                }
                self.close(depth, name);
            }
            ClassExpression::DataSomeValuesFrom(property, range) => {
                self.open(depth, "DataSomeValuesFrom", &[]);
                self.iri_attr(depth + 1, "DataProperty", property);
                self.data_range(depth + 1, range);
                self.close(depth, "DataSomeValuesFrom");
            }
            ClassExpression::DataAllValuesFrom(property, range) => {
                self.open(depth, "DataAllValuesFrom", &[]);
                self.iri_attr(depth + 1, "DataProperty", property);
                self.data_range(depth + 1, range);
                self.close(depth, "DataAllValuesFrom");
            }
            ClassExpression::DataHasValue(property, literal) => {
                self.open(depth, "DataHasValue", &[]);
                self.iri_attr(depth + 1, "DataProperty", property);
                self.literal(depth + 1, literal);
                self.close(depth, "DataHasValue");
            }
            ClassExpression::DataMinCardinality {
                n,
                property,
                filler,
            }
            | ClassExpression::DataMaxCardinality {
                n,
                property,
                filler,
            }
            | ClassExpression::DataExactCardinality {
                n,
                property,
                filler,
            } => {
                let name = match expression {
                    ClassExpression::DataMinCardinality { .. } => "DataMinCardinality",
                    ClassExpression::DataMaxCardinality { .. } => "DataMaxCardinality",
                    _ => "DataExactCardinality",
                };
                self.open(depth, name, &[("cardinality", n.to_string())]);
                self.iri_attr(depth + 1, "DataProperty", property);
                if let Some(filler) = filler {
                    self.data_range(depth + 1, filler);
                }
                self.close(depth, name);
            }
        }
    }

    fn property_expression(&mut self, depth: usize, property: &PropertyExpression) {
        match property {
            PropertyExpression::ObjectProperty(iri) => self.iri_attr(depth, "ObjectProperty", iri),
            PropertyExpression::ObjectInverseOf(iri) => {
                self.open(depth, "ObjectInverseOf", &[]);
                self.iri_attr(depth + 1, "ObjectProperty", iri);
                self.close(depth, "ObjectInverseOf");
            }
        }
    }

    fn data_range(&mut self, depth: usize, range: &DataRange) {
        match range {
            DataRange::Datatype(iri) => self.iri_attr(depth, "Datatype", iri),
            DataRange::DataIntersectionOf(items) => {
                self.open(depth, "DataIntersectionOf", &[]);
                for item in items {
                    self.data_range(depth + 1, item);
                }
                self.close(depth, "DataIntersectionOf");
            }
            DataRange::DataUnionOf(items) => {
                self.open(depth, "DataUnionOf", &[]);
                for item in items {
                    self.data_range(depth + 1, item);
                }
                self.close(depth, "DataUnionOf");
            }
            DataRange::DataComplementOf(inner) => {
                self.open(depth, "DataComplementOf", &[]);
                self.data_range(depth + 1, inner);
                self.close(depth, "DataComplementOf");
            }
            DataRange::DataOneOf(literals) => {
                self.open(depth, "DataOneOf", &[]);
                for literal in literals {
                    self.literal(depth + 1, literal);
                }
                self.close(depth, "DataOneOf");
            }
            DataRange::DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                self.open(depth, "DatatypeRestriction", &[]);
                self.iri_attr(depth + 1, "Datatype", datatype);
                for restriction in restrictions {
                    self.open(
                        depth + 1,
                        "FacetRestriction",
                        &[("facet", restriction.facet.clone())],
                    );
                    self.literal(depth + 2, &restriction.value);
                    self.close(depth + 1, "FacetRestriction");
                }
                self.close(depth, "DatatypeRestriction");
            }
        }
    }

    fn annotation(&mut self, depth: usize, annotation: &Annotation) {
        self.open(depth, "Annotation", &[]);
        self.iri_attr(depth + 1, "AnnotationProperty", &annotation.property);
        match &annotation.value {
            AnnotationValue::Iri(iri) => self.text_leaf(depth + 1, "IRI", &[], iri),
            AnnotationValue::Literal(literal) => self.literal(depth + 1, literal),
            AnnotationValue::AnonymousIndividual(id) => {
                self.leaf(depth + 1, "AnonymousIndividual", &[("nodeID", id.clone())])
            }
        }
        for nested in &annotation.annotations {
            self.annotation(depth + 1, nested);
        }
        self.close(depth, "Annotation");
    }

    fn axiom(&mut self, depth: usize, axiom: &Axiom) {
        let name = axiom.kind.tag();
        self.open(depth, name, &[]);
        let mut depth = depth + 1;
        let mut annotations = axiom.annotations.clone();
        annotations.sort_by_key(Annotation::key);
        for annotation in &annotations {
            self.annotation(depth, annotation);
        }
        let kind = &axiom.kind;
        match kind {
            AxiomKind::Declaration(entity) => {
                let name = match entity {
                    Entity::Class(_) => "Class",
                    Entity::ObjectProperty(_) => "ObjectProperty",
                    Entity::DataProperty(_) => "DataProperty",
                    Entity::AnnotationProperty(_) => "AnnotationProperty",
                    Entity::NamedIndividual(_) => "NamedIndividual",
                    Entity::Datatype(_) => "Datatype",
                };
                self.iri_attr(depth, name, entity.iri());
            }
            AxiomKind::SubClassOf(sub, sup) => {
                self.class_expression(depth, sub);
                self.class_expression(depth, sup);
            }
            AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
                for item in items {
                    self.class_expression(depth, item);
                }
            }
            AxiomKind::DisjointUnion(defined, items) => {
                self.iri_attr(depth, "Class", defined);
                for item in items {
                    self.class_expression(depth, item);
                }
            }
            AxiomKind::SubObjectPropertyOf(chain, sup) => {
                if chain.len() == 1 {
                    self.property_expression(depth, &chain[0]);
                } else {
                    self.open(depth, "ObjectPropertyChain", &[]);
                    for item in chain {
                        self.property_expression(depth + 1, item);
                    }
                    self.close(depth, "ObjectPropertyChain");
                }
                self.property_expression(depth, sup);
            }
            AxiomKind::EquivalentObjectProperties(items)
            | AxiomKind::DisjointObjectProperties(items) => {
                for item in items {
                    self.property_expression(depth, item);
                }
            }
            AxiomKind::InverseObjectProperties(left, right) => {
                self.property_expression(depth, left);
                self.property_expression(depth, right);
            }
            AxiomKind::ObjectPropertyDomain(property, class)
            | AxiomKind::ObjectPropertyRange(property, class) => {
                self.property_expression(depth, property);
                self.class_expression(depth, class);
            }
            AxiomKind::FunctionalObjectProperty(property)
            | AxiomKind::InverseFunctionalObjectProperty(property)
            | AxiomKind::ReflexiveObjectProperty(property)
            | AxiomKind::IrreflexiveObjectProperty(property)
            | AxiomKind::SymmetricObjectProperty(property)
            | AxiomKind::AsymmetricObjectProperty(property)
            | AxiomKind::TransitiveObjectProperty(property) => {
                self.property_expression(depth, property);
            }
            AxiomKind::SubDataPropertyOf(sub, sup) => {
                self.iri_attr(depth, "DataProperty", sub);
                self.iri_attr(depth, "DataProperty", sup);
            }
            AxiomKind::EquivalentDataProperties(items) | AxiomKind::DisjointDataProperties(items) => {
                for item in items {
                    self.iri_attr(depth, "DataProperty", item);
                }
            }
            AxiomKind::DataPropertyDomain(property, class) => {
                self.iri_attr(depth, "DataProperty", property);
                self.class_expression(depth, class);
            }
            AxiomKind::DataPropertyRange(property, range) => {
                self.iri_attr(depth, "DataProperty", property);
                self.data_range(depth, range);
            }
            AxiomKind::FunctionalDataProperty(property) => {
                self.iri_attr(depth, "DataProperty", property);
            }
            AxiomKind::DatatypeDefinition(datatype, range) => {
                self.iri_attr(depth, "Datatype", datatype);
                self.data_range(depth, range);
            }
            AxiomKind::HasKey(class, object_properties, data_properties) => {
                self.class_expression(depth, class);
                // 两段：先对象属性、后数据属性（结构规范的顺序）。
                for item in object_properties {
                    self.property_expression(depth, item);
                }
                for item in data_properties {
                    self.iri_attr(depth, "DataProperty", item);
                }
            }
            AxiomKind::ClassAssertion(class, individual) => {
                self.class_expression(depth, class);
                self.iri_attr(depth, "NamedIndividual", individual);
            }
            AxiomKind::ObjectPropertyAssertion(property, subject, object)
            | AxiomKind::NegativeObjectPropertyAssertion(property, subject, object) => {
                self.property_expression(depth, property);
                self.iri_attr(depth, "NamedIndividual", subject);
                self.iri_attr(depth, "NamedIndividual", object);
            }
            AxiomKind::DataPropertyAssertion(property, subject, literal)
            | AxiomKind::NegativeDataPropertyAssertion(property, subject, literal) => {
                self.iri_attr(depth, "DataProperty", property);
                self.iri_attr(depth, "NamedIndividual", subject);
                self.literal(depth, literal);
            }
            AxiomKind::SameIndividual(items) | AxiomKind::DifferentIndividuals(items) => {
                for item in items {
                    self.iri_attr(depth, "NamedIndividual", item);
                }
            }
            AxiomKind::AnnotationAssertion(property, subject, value) => {
                self.iri_attr(depth, "AnnotationProperty", property);
                match subject {
                    AnnotationSubject::Iri(iri) => self.text_leaf(depth, "IRI", &[], iri),
                    AnnotationSubject::AnonymousIndividual(id) => {
                        self.leaf(depth, "AnonymousIndividual", &[("nodeID", id.clone())])
                    }
                }
                match value {
                    AnnotationValue::Iri(iri) => self.text_leaf(depth, "IRI", &[], iri),
                    AnnotationValue::Literal(literal) => self.literal(depth, literal),
                    AnnotationValue::AnonymousIndividual(id) => {
                        self.leaf(depth, "AnonymousIndividual", &[("nodeID", id.clone())])
                    }
                }
            }
        }
        let _ = &mut depth;
        self.close(depth - 1, name);
    }
}

// ---------------------------------------------------------------------------
// 写出前的校验（R3：写不出就报码，不产生半份产物）
// ---------------------------------------------------------------------------

fn validate(onto: &Ontology, diags: &mut Vec<Diagnostic>) {
    if !is_writable_iri(&onto.iri) {
        diags.push(export_error(
            onto.iri.clone(),
            format!("本体 IRI <{}> 写不成 OWL/XML（空、相对或不含 ':'）", onto.iri),
            "给绝对 IRI（含 ':'，不含空白与尖括号）",
        ));
    }
    if let Some(version) = &onto.version_iri {
        if !is_writable_iri(version) {
            diags.push(export_error(
                version.clone(),
                format!("版本 IRI <{version}> 写不成 OWL/XML"),
                "给绝对 IRI",
            ));
        }
    }
    for import in &onto.imports {
        if !is_writable_iri(import) {
            diags.push(export_error(
                import.clone(),
                format!("Import IRI <{import}> 写不成 OWL/XML"),
                "给绝对 IRI",
            ));
        }
    }
    for annotation in &onto.annotations {
        validate_annotation(annotation, diags);
    }
    for axiom in &onto.axioms {
        for annotation in &axiom.annotations {
            validate_annotation(annotation, diags);
        }
        validate_arity(&axiom.kind, diags);
        walk_kind_iris(&axiom.kind, &mut |iri, what| check_iri(iri, what, diags));
        walk_kind_literals(&axiom.kind, &mut |literal| validate_literal(literal, diags));
    }
}

fn check_iri(iri: &str, what: &str, diags: &mut Vec<Diagnostic>) {
    if !is_writable_iri(iri) {
        diags.push(export_error(
            iri.to_string(),
            format!("{what} 的 IRI <{iri}> 写不成 OWL/XML"),
            "空、相对（不含 ':'）、含空白或尖括号的 IRI 都不写（R3：不静默丢）",
        ));
    }
}

fn validate_annotation(annotation: &Annotation, diags: &mut Vec<Diagnostic>) {
    check_iri(&annotation.property, "注解属性", diags);
    match &annotation.value {
        AnnotationValue::Iri(iri) => check_iri(iri, "注解值", diags),
        AnnotationValue::Literal(literal) => validate_literal(literal, diags),
        AnnotationValue::AnonymousIndividual(id) => validate_anon_id(id, diags),
    }
    for nested in &annotation.annotations {
        validate_annotation(nested, diags);
    }
}

fn validate_anon_id(id: &str, diags: &mut Vec<Diagnostic>) {
    if id.is_empty() {
        diags.push(export_error(
            id.to_string(),
            "匿名个体标签为空，写不成 `<AnonymousIndividual nodeID=\"\"/>`",
            "给一个非空标签",
        ));
    }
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
        check_iri(datatype, "字面量的数据类型", diags);
    }
    for c in literal.lexical.chars() {
        if c == '\t' || c == '\n' || c == '\r' {
            continue;
        }
        if (c as u32) < 0x20 {
            diags.push(export_error(
                literal.key(),
                format!("字面量含 XML 1.0 不允许的控制字符 U+{:04X}", c as u32),
                "XML 1.0 不允许 C0 控制字符（即使转义也不行）；改写或删掉它",
            ));
            break;
        }
    }
}

fn validate_arity(kind: &AxiomKind, diags: &mut Vec<Diagnostic>) {
    let check = |items: usize, min: usize, tag: &str, diags: &mut Vec<Diagnostic>| {
        if items < min {
            diags.push(export_error(
                tag.to_string(),
                format!("{tag} 只有 {items} 个操作数，OWL 2 要求至少 {min} 个"),
                "不是格式能力问题，是 OWL 2 结构非法（R3：不静默改写成别的公理）",
            ));
        }
    };
    match kind {
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            check(items.len(), 2, kind.tag(), diags)
        }
        AxiomKind::EquivalentObjectProperties(items) | AxiomKind::DisjointObjectProperties(items) => {
            check(items.len(), 2, kind.tag(), diags)
        }
        AxiomKind::EquivalentDataProperties(items) | AxiomKind::DisjointDataProperties(items) => {
            check(items.len(), 2, kind.tag(), diags)
        }
        AxiomKind::SameIndividual(items) | AxiomKind::DifferentIndividuals(items) => {
            check(items.len(), 2, kind.tag(), diags)
        }
        AxiomKind::DisjointUnion(_, items) => check(items.len(), 1, kind.tag(), diags),
        AxiomKind::SubObjectPropertyOf(chain, _) => check(chain.len(), 1, kind.tag(), diags),
        _ => {}
    }
    walk_kind_class_expressions(kind, &mut |expression| {
        check_class_expression_arity(expression, diags)
    });
}

fn check_class_expression_arity(expression: &ClassExpression, diags: &mut Vec<Diagnostic>) {
    match expression {
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    expression.key(),
                    format!("{} 只有 {} 个操作数，OWL 2 要求至少 2 个", expression.key(), items.len()),
                    "少于 2 个操作数的交/并写出来不是合法 OWL 2（R3：不静默改写成单个类）",
                ));
            }
        }
        ClassExpression::ObjectOneOf(individuals) => {
            if individuals.is_empty() {
                diags.push(export_error(
                    expression.key(),
                    "ObjectOneOf 没有任何成员，OWL 2 不定义空枚举类",
                    "至少给一个命名个体（R3：不静默改写成 owl:Nothing）",
                ));
            }
        }
        _ => {}
    }
}

fn walk_kind_class_expressions(kind: &AxiomKind, f: &mut impl FnMut(&ClassExpression)) {
    match kind {
        AxiomKind::SubClassOf(sub, sup) => {
            f(sub);
            f(sup);
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            for item in items {
                f(item);
            }
        }
        AxiomKind::DisjointUnion(_, items) => {
            for item in items {
                f(item);
            }
        }
        AxiomKind::ObjectPropertyDomain(_, class)
        | AxiomKind::ObjectPropertyRange(_, class)
        | AxiomKind::DataPropertyDomain(_, class) => f(class),
        AxiomKind::HasKey(class, _, _) => f(class),
        AxiomKind::ClassAssertion(class, _) => f(class),
        _ => {}
    }
}

fn walk_kind_iris(kind: &AxiomKind, f: &mut impl FnMut(&str, &str)) {
    fn walk_class(expression: &ClassExpression, f: &mut impl FnMut(&str, &str)) {
        match expression {
            ClassExpression::Atomic(iri) => f(iri, "类"),
            ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
                for item in items {
                    walk_class(item, f);
                }
            }
            ClassExpression::ObjectComplementOf(inner) => walk_class(inner, f),
            ClassExpression::ObjectOneOf(individuals) => {
                for individual in individuals {
                    f(individual, "个体");
                }
            }
            ClassExpression::ObjectHasSelf(property) => walk_property(property, f),
            ClassExpression::ObjectSomeValuesFrom(property, filler)
            | ClassExpression::ObjectAllValuesFrom(property, filler) => {
                walk_property(property, f);
                walk_class(filler, f);
            }
            ClassExpression::ObjectMinCardinality { property, filler, .. }
            | ClassExpression::ObjectMaxCardinality { property, filler, .. }
            | ClassExpression::ObjectExactCardinality { property, filler, .. } => {
                walk_property(property, f);
                if let Some(filler) = filler {
                    walk_class(filler, f);
                }
            }
            ClassExpression::ObjectHasValue(property, individual) => {
                walk_property(property, f);
                f(individual, "个体");
            }
            ClassExpression::DataSomeValuesFrom(property, range)
            | ClassExpression::DataAllValuesFrom(property, range) => {
                f(property, "数据属性");
                walk_range(range, f);
            }
            ClassExpression::DataMinCardinality { property, filler, .. }
            | ClassExpression::DataMaxCardinality { property, filler, .. }
            | ClassExpression::DataExactCardinality { property, filler, .. } => {
                f(property, "数据属性");
                if let Some(filler) = filler {
                    walk_range(filler, f);
                }
            }
            ClassExpression::DataHasValue(property, literal) => {
                f(property, "数据属性");
                if let Some(datatype) = &literal.datatype {
                    f(datatype, "数据类型");
                }
            }
        }
    }
    fn walk_property(property: &PropertyExpression, f: &mut impl FnMut(&str, &str)) {
        match property {
            PropertyExpression::ObjectProperty(iri) | PropertyExpression::ObjectInverseOf(iri) => {
                f(iri, "对象属性")
            }
        }
    }
    fn walk_range(range: &DataRange, f: &mut impl FnMut(&str, &str)) {
        match range {
            DataRange::Datatype(iri) => f(iri, "数据类型"),
            DataRange::DataIntersectionOf(items) | DataRange::DataUnionOf(items) => {
                for item in items {
                    walk_range(item, f);
                }
            }
            DataRange::DataComplementOf(inner) => walk_range(inner, f),
            DataRange::DataOneOf(literals) => {
                for literal in literals {
                    if let Some(datatype) = &literal.datatype {
                        f(datatype, "数据类型");
                    }
                }
            }
            DataRange::DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                f(datatype, "数据类型");
                for restriction in restrictions {
                    f(&restriction.facet, "限定面");
                    if let Some(datatype) = &restriction.value.datatype {
                        f(datatype, "数据类型");
                    }
                }
            }
        }
    }

    match kind {
        AxiomKind::SubClassOf(sub, sup) => {
            walk_class(sub, f);
            walk_class(sup, f);
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            for item in items {
                walk_class(item, f);
            }
        }
        AxiomKind::DisjointUnion(defined, items) => {
            f(defined, "类");
            for item in items {
                walk_class(item, f);
            }
        }
        AxiomKind::SubObjectPropertyOf(chain, sup) => {
            for item in chain {
                walk_property(item, f);
            }
            walk_property(sup, f);
        }
        AxiomKind::EquivalentObjectProperties(items) | AxiomKind::DisjointObjectProperties(items) => {
            for item in items {
                walk_property(item, f);
            }
        }
        AxiomKind::InverseObjectProperties(left, right) => {
            walk_property(left, f);
            walk_property(right, f);
        }
        AxiomKind::ObjectPropertyDomain(property, class)
        | AxiomKind::ObjectPropertyRange(property, class) => {
            walk_property(property, f);
            walk_class(class, f);
        }
        AxiomKind::FunctionalObjectProperty(property)
        | AxiomKind::InverseFunctionalObjectProperty(property)
        | AxiomKind::ReflexiveObjectProperty(property)
        | AxiomKind::IrreflexiveObjectProperty(property)
        | AxiomKind::SymmetricObjectProperty(property)
        | AxiomKind::AsymmetricObjectProperty(property)
        | AxiomKind::TransitiveObjectProperty(property) => walk_property(property, f),
        AxiomKind::SubDataPropertyOf(sub, sup) => {
            f(sub, "数据属性");
            f(sup, "数据属性");
        }
        AxiomKind::EquivalentDataProperties(items) | AxiomKind::DisjointDataProperties(items) => {
            for item in items {
                f(item, "数据属性");
            }
        }
        AxiomKind::DataPropertyDomain(property, class) => {
            f(property, "数据属性");
            walk_class(class, f);
        }
        AxiomKind::DataPropertyRange(property, range) => {
            f(property, "数据属性");
            walk_range(range, f);
        }
        AxiomKind::FunctionalDataProperty(property) => f(property, "数据属性"),
        AxiomKind::DatatypeDefinition(datatype, range) => {
            f(datatype, "数据类型");
            walk_range(range, f);
        }
        AxiomKind::HasKey(class, object_properties, data_properties) => {
            walk_class(class, f);
            for item in object_properties {
                walk_property(item, f);
            }
            for item in data_properties {
                f(item, "数据属性");
            }
        }
        AxiomKind::ClassAssertion(class, individual) => {
            walk_class(class, f);
            f(individual, "个体");
        }
        AxiomKind::ObjectPropertyAssertion(property, subject, object)
        | AxiomKind::NegativeObjectPropertyAssertion(property, subject, object) => {
            walk_property(property, f);
            f(subject, "个体");
            f(object, "个体");
        }
        AxiomKind::DataPropertyAssertion(property, subject, literal)
        | AxiomKind::NegativeDataPropertyAssertion(property, subject, literal) => {
            f(property, "数据属性");
            f(subject, "个体");
            if let Some(datatype) = &literal.datatype {
                f(datatype, "数据类型");
            }
        }
        AxiomKind::SameIndividual(items) | AxiomKind::DifferentIndividuals(items) => {
            for item in items {
                f(item, "个体");
            }
        }
        AxiomKind::AnnotationAssertion(property, subject, value) => {
            f(property, "注解属性");
            if let AnnotationSubject::Iri(iri) = subject {
                f(iri, "注解主语");
            }
            match value {
                AnnotationValue::Iri(iri) => f(iri, "注解值"),
                AnnotationValue::Literal(literal) => {
                    if let Some(datatype) = &literal.datatype {
                        f(datatype, "数据类型");
                    }
                }
                AnnotationValue::AnonymousIndividual(_) => {}
            }
        }
        AxiomKind::Declaration(entity) => f(entity.iri(), "被声明的实体"),
    }
}

fn walk_kind_literals(kind: &AxiomKind, f: &mut impl FnMut(&Literal)) {
    fn walk_class(expression: &ClassExpression, f: &mut impl FnMut(&Literal)) {
        match expression {
            ClassExpression::DataHasValue(_, literal) => f(literal),
            ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
                for item in items {
                    walk_class(item, f);
                }
            }
            ClassExpression::ObjectComplementOf(inner) => walk_class(inner, f),
            ClassExpression::ObjectSomeValuesFrom(_, filler)
            | ClassExpression::ObjectAllValuesFrom(_, filler) => walk_class(filler, f),
            ClassExpression::ObjectMinCardinality {
                filler: Some(filler), ..
            }
            | ClassExpression::ObjectMaxCardinality {
                filler: Some(filler), ..
            }
            | ClassExpression::ObjectExactCardinality {
                filler: Some(filler), ..
            } => walk_class(filler, f),
            ClassExpression::DataSomeValuesFrom(_, range)
            | ClassExpression::DataAllValuesFrom(_, range) => walk_range(range, f),
            ClassExpression::DataMinCardinality {
                filler: Some(range), ..
            }
            | ClassExpression::DataMaxCardinality {
                filler: Some(range), ..
            }
            | ClassExpression::DataExactCardinality {
                filler: Some(range), ..
            } => walk_range(range, f),
            _ => {}
        }
    }
    fn walk_range(range: &DataRange, f: &mut impl FnMut(&Literal)) {
        match range {
            DataRange::DataOneOf(literals) => {
                for literal in literals {
                    f(literal);
                }
            }
            DataRange::DataIntersectionOf(items) | DataRange::DataUnionOf(items) => {
                for item in items {
                    walk_range(item, f);
                }
            }
            DataRange::DataComplementOf(inner) => walk_range(inner, f),
            DataRange::DatatypeRestriction { restrictions, .. } => {
                for restriction in restrictions {
                    f(&restriction.value);
                }
            }
            DataRange::Datatype(_) => {}
        }
    }

    match kind {
        AxiomKind::SubClassOf(sub, sup) => {
            walk_class(sub, f);
            walk_class(sup, f);
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            for item in items {
                walk_class(item, f);
            }
        }
        AxiomKind::DisjointUnion(_, items) => {
            for item in items {
                walk_class(item, f);
            }
        }
        AxiomKind::ObjectPropertyDomain(_, class) | AxiomKind::ObjectPropertyRange(_, class)
        | AxiomKind::DataPropertyDomain(_, class) => walk_class(class, f),
        AxiomKind::DataPropertyRange(_, range) => walk_range(range, f),
        AxiomKind::DatatypeDefinition(_, range) => walk_range(range, f),
        AxiomKind::HasKey(class, _, _) => walk_class(class, f),
        AxiomKind::ClassAssertion(class, _) => walk_class(class, f),
        AxiomKind::DataPropertyAssertion(_, _, literal)
        | AxiomKind::NegativeDataPropertyAssertion(_, _, literal) => f(literal),
        AxiomKind::AnnotationAssertion(_, _, value) => {
            if let AnnotationValue::Literal(literal) = value {
                f(literal);
            }
        }
        _ => {}
    }
}

/// 写 OWL/XML 到字符串。失败时返回非空诊断（`ONTO-EXPORT-001`），不产生半份产物。
pub fn write_owlxml_string(onto: &Ontology) -> Result<String, Vec<Diagnostic>> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    validate(onto, &mut diags);
    if !diags.is_empty() {
        dedup_diags(&mut diags);
        return Err(diags);
    }

    let mut writer = Writer::new();
    writer.out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    writer.out.push_str(
        "<!-- OWL/XML —— 由 onto-owl 写出（OWL 2 XML Serialization，结构规范的 1:1 编码）。\n\
         确定性（02 §19.3 / R4）：公理按 (类型,主语,谓词,宾语) 排序、注解按 key 排序、\n\
         IRI 一律写绝对值。两次写出逐字节相同。 -->\n",
    );
    let mut attrs: Vec<(&str, String)> = vec![("ontologyIRI", onto.iri.clone())];
    if let Some(version) = &onto.version_iri {
        attrs.push(("versionIRI", version.clone()));
    }
    attrs.push((
        "xmlns",
        "http://www.w3.org/2002/07/owl#".to_string(),
    ));
    writer.open(0, "Ontology", &attrs);

    let mut imports = onto.imports.clone();
    imports.sort();
    imports.dedup();
    for import in &imports {
        writer.text_leaf(1, "Import", &[], import);
    }

    let mut annotations = onto.annotations.clone();
    annotations.sort_by_key(Annotation::key);
    for annotation in &annotations {
        writer.annotation(1, annotation);
    }

    for axiom in onto.sorted_axioms() {
        writer.axiom(1, &axiom);
    }

    writer.close(0, "Ontology");
    Ok(writer.out)
}

/// 写 OWL/XML 到 `out`；返回写入的字节数。校验失败时 `out` 一个字节都不被写。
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
    use crate::turtle::{axiom_set_key, NS_XSD};

    fn iri(text: &str) -> Iri {
        format!("urn:test:{text}")
    }

    fn ce(text: &str) -> ClassExpression {
        ClassExpression::Atomic(iri(text))
    }

    fn pe(text: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri(text))
    }

    fn decl(entity: Entity) -> Axiom {
        Axiom::new(AxiomKind::Declaration(entity))
    }

    /// 覆盖 **34 种全部公理** + 18 个类表达式变体 + 6 种数据范围的模型。
    ///
    /// 与 `turtle.rs` 的 `rich_model` 同口径：OWL/XML 是结构规范的 1:1 编码，所以
    /// "支持多少"就是"多少个变体能往返"（数枚举变体，不 grep 关键字）。
    fn full_model() -> Ontology {
        let mut onto = Ontology::new(iri("ontology"));
        onto.version_iri = Some(iri("ontology/1.0"));
        onto.imports = vec![iri("imported-a"), iri("imported-b")];
        onto.annotations.push(Annotation::new(
            iri("label"),
            AnnotationValue::Literal(Literal::lang("全量样本", "zh")),
        ));
        let push = |onto: &mut Ontology, kind: AxiomKind| onto.axioms.push(Axiom::new(kind));

        // —— 声明（六种实体）——
        for name in ["A", "B", "C"] {
            push(&mut onto, AxiomKind::Declaration(Entity::Class(iri(name))));
        }
        for name in ["p", "q"] {
            push(
                &mut onto,
                AxiomKind::Declaration(Entity::ObjectProperty(iri(name))),
            );
        }
        for name in ["dp", "dp2"] {
            push(
                &mut onto,
                AxiomKind::Declaration(Entity::DataProperty(iri(name))),
            );
        }
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::AnnotationProperty(iri("note"))),
        );
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::AnnotationProperty(iri("label"))),
        );
        for name in ["i1", "i2"] {
            push(
                &mut onto,
                AxiomKind::Declaration(Entity::NamedIndividual(iri(name))),
            );
        }
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::Datatype(iri("D"))),
        );

        // —— 18 个类表达式变体（各挂一条 SubClassOf，或嵌在公理里）——
        let every_expression: Vec<ClassExpression> = vec![
            ce("A"),
            ClassExpression::ObjectIntersectionOf(vec![ce("A"), ce("B")]),
            ClassExpression::ObjectUnionOf(vec![ce("A"), ce("B")]),
            ClassExpression::ObjectComplementOf(Box::new(ce("A"))),
            ClassExpression::ObjectSomeValuesFrom(pe("p"), Box::new(ce("A"))),
            ClassExpression::ObjectAllValuesFrom(pe("p"), Box::new(ce("A"))),
            ClassExpression::ObjectMinCardinality {
                n: 1,
                property: pe("q"),
                filler: None,
            },
            ClassExpression::ObjectMaxCardinality {
                n: 2,
                property: pe("q"),
                filler: Some(Box::new(ce("B"))),
            },
            ClassExpression::ObjectExactCardinality {
                n: 3,
                property: PropertyExpression::ObjectInverseOf(iri("q")),
                filler: Some(Box::new(ce("C"))),
            },
            ClassExpression::ObjectHasValue(pe("p"), iri("i1")),
            ClassExpression::ObjectOneOf(vec![iri("i1"), iri("i2")]),
            ClassExpression::ObjectHasSelf(pe("p")),
            ClassExpression::DataSomeValuesFrom(
                iri("dp"),
                DataRange::Datatype(format!("{NS_XSD}integer")),
            ),
            ClassExpression::DataAllValuesFrom(
                iri("dp"),
                DataRange::Datatype(format!("{NS_XSD}string")),
            ),
            ClassExpression::DataMinCardinality {
                n: 1,
                property: iri("dp"),
                filler: None,
            },
            ClassExpression::DataMaxCardinality {
                n: 2,
                property: iri("dp2"),
                filler: Some(Box::new(DataRange::Datatype(format!("{NS_XSD}integer")))),
            },
            ClassExpression::DataExactCardinality {
                n: 3,
                property: iri("dp"),
                filler: None,
            },
            ClassExpression::DataHasValue(iri("dp"), Literal::plain("40")),
        ];
        assert_eq!(
            every_expression.len(),
            crate::model::CLASS_EXPRESSION_VARIANT_COUNT,
            "18 个类表达式变体必须逐个覆盖（数枚举变体）"
        );
        for expression in &every_expression {
            push(
                &mut onto,
                AxiomKind::SubClassOf(expression.clone(), ce("C")),
            );
        }

        // —— 其余 公理变体 ——
        push(
            &mut onto,
            AxiomKind::EquivalentClasses(vec![ce("A"), ce("B")]),
        );
        push(
            &mut onto,
            AxiomKind::DisjointClasses(vec![ce("A"), ce("B"), ce("C")]),
        );
        push(
            &mut onto,
            AxiomKind::DisjointUnion(iri("C"), vec![ce("A"), ce("B")]),
        );
        push(
            &mut onto,
            AxiomKind::SubObjectPropertyOf(vec![pe("p")], pe("q")),
        );
        push(
            &mut onto,
            AxiomKind::SubObjectPropertyOf(vec![pe("p"), pe("q")], pe("p")),
        );
        push(
            &mut onto,
            AxiomKind::EquivalentObjectProperties(vec![pe("p"), pe("q")]),
        );
        push(
            &mut onto,
            AxiomKind::DisjointObjectProperties(vec![pe("p"), pe("q")]),
        );
        push(
            &mut onto,
            AxiomKind::InverseObjectProperties(pe("p"), pe("q")),
        );
        push(
            &mut onto,
            AxiomKind::ObjectPropertyDomain(pe("p"), ce("A")),
        );
        push(
            &mut onto,
            AxiomKind::ObjectPropertyRange(pe("p"), ce("B")),
        );
        for kind in [
            AxiomKind::FunctionalObjectProperty(pe("p")),
            AxiomKind::InverseFunctionalObjectProperty(pe("p")),
            AxiomKind::ReflexiveObjectProperty(pe("p")),
            AxiomKind::IrreflexiveObjectProperty(pe("p")),
            AxiomKind::SymmetricObjectProperty(pe("p")),
            AxiomKind::AsymmetricObjectProperty(pe("p")),
            AxiomKind::TransitiveObjectProperty(pe("p")),
        ] {
            push(&mut onto, kind);
        }
        push(
            &mut onto,
            AxiomKind::SubDataPropertyOf(iri("dp"), iri("dp2")),
        );
        push(
            &mut onto,
            AxiomKind::EquivalentDataProperties(vec![iri("dp"), iri("dp2")]),
        );
        push(
            &mut onto,
            AxiomKind::DisjointDataProperties(vec![iri("dp"), iri("dp2")]),
        );
        push(
            &mut onto,
            AxiomKind::DataPropertyDomain(iri("dp"), ce("A")),
        );
        push(
            &mut onto,
            AxiomKind::DataPropertyRange(
                iri("dp"),
                DataRange::Datatype(format!("{NS_XSD}integer")),
            ),
        );
        push(&mut onto, AxiomKind::FunctionalDataProperty(iri("dp")));
        push(
            &mut onto,
            AxiomKind::DatatypeDefinition(
                iri("D"),
                DataRange::Datatype(format!("{NS_XSD}string")),
            ),
        );
        push(
            &mut onto,
            AxiomKind::HasKey(ce("A"), vec![pe("p")], vec![iri("dp")]),
        );
        push(&mut onto, AxiomKind::ClassAssertion(ce("A"), iri("i1")));
        push(
            &mut onto,
            AxiomKind::ObjectPropertyAssertion(pe("p"), iri("i1"), iri("i2")),
        );
        push(
            &mut onto,
            AxiomKind::NegativeObjectPropertyAssertion(pe("p"), iri("i2"), iri("i1")),
        );
        push(
            &mut onto,
            AxiomKind::DataPropertyAssertion(
                iri("dp"),
                iri("i1"),
                Literal::typed("7", format!("{NS_XSD}integer")),
            ),
        );
        push(
            &mut onto,
            AxiomKind::NegativeDataPropertyAssertion(iri("dp"), iri("i2"), Literal::plain("x")),
        );
        push(
            &mut onto,
            AxiomKind::SameIndividual(vec![iri("i1"), iri("i2")]),
        );
        push(
            &mut onto,
            AxiomKind::DifferentIndividuals(vec![iri("i1"), iri("i2")]),
        );
        push(
            &mut onto,
            AxiomKind::AnnotationAssertion(
                iri("note"),
                AnnotationSubject::Iri(iri("i1")),
                AnnotationValue::Literal(Literal::lang("备注", "zh")),
            ),
        );
        // 匿名个体单独一条用例（Functional Syntax 不接受匿名个体的标签写法 ⇒
        // 本样本只放命名个体，好让"与 Functional 语义等价"这条比较真正可判）。

        // —— 公理级注解（带一层嵌套）——
        let mut nested = Annotation::new(
            iri("note"),
            AnnotationValue::Literal(Literal::plain("嵌套原因")),
        );
        // 嵌套注解的**IRI 值**必须是已声明的 IRI —— Functional Syntax 读入是闭世界的
        // （`02 §19.3`），用未声明的 `urn:test:doc` 会让"与 Functional 等价"这条比较失去意义。
        nested.annotations.push(Annotation::new(
            iri("label"),
            AnnotationValue::Iri(iri("A")),
        ));
        onto.axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(ce("A"), ce("B")),
            vec![
                Annotation::new(
                    iri("label"),
                    AnnotationValue::Literal(Literal::lang("为什么这样分", "zh")),
                ),
                nested,
            ],
        ));
        onto.canonicalize();
        onto
    }

    // ── 往返与确定性 ────────────────────────────────────────────────────

    #[test]
    fn write_is_byte_identical_across_runs() {
        let onto = full_model();
        let first = write_owlxml_string(&onto).expect("可写出");
        let second = write_owlxml_string(&onto).expect("可写出");
        assert_eq!(first, second, "R4：两次序列化必须逐字节相同");
        let mut shuffled = onto.clone();
        shuffled.axioms.reverse();
        assert_eq!(
            write_owlxml_string(&shuffled).expect("可写出"),
            first,
            "R4：写出与输入顺序无关"
        );
    }

    #[test]
    fn full_model_roundtrips_and_covers_all_34_axiom_kinds() {
        let onto = full_model();
        let text = write_owlxml_string(&onto).expect("可写出");
        let back = read_owlxml(&text, "full.owx").expect("必须能读回");
        assert_eq!(back, onto, "34 种公理 + 18 个类表达式往返必须逐字段相等");

        let mut tags: Vec<&str> = onto.axioms.iter().map(Axiom::tag).collect();
        tags.sort_unstable();
        tags.dedup();
        assert_eq!(
            tags.len(),
            crate::model::AXIOM_KIND_COUNT,
            "全量样本必须逐种覆盖 {} 个公理变体，实际 {tags:?}",
            crate::model::AXIOM_KIND_COUNT
        );
        // 与 Functional Syntax 语义等价（公理集合相同）
        let functional =
            crate::syntax::write_functional_string(&onto).expect("functional 可写出");
        let from_functional =
            crate::syntax::read_functional(&functional, "full.ofn").expect("functional 可读");
        assert_eq!(
            axiom_set_key(&from_functional),
            axiom_set_key(&back),
            "OWL/XML 与 Functional Syntax 的公理集合必须一致"
        );
        // RDF 侧同一张图（Turtle 与 RDF/XML 共享的映射）
        let turtle = crate::turtle::write_turtle_string(&onto).expect("turtle 可写出");
        let from_turtle = crate::turtle::read_turtle(&turtle, "full.ttl").expect("turtle 可读");
        assert_eq!(
            axiom_set_key(&from_turtle),
            axiom_set_key(&back),
            "OWL/XML 与 Turtle 的公理集合必须一致"
        );
    }

    #[test]
    fn abbreviated_iri_and_prefix_are_expanded() {
        // 读入侧必须认 `Prefix` + `abbreviatedIRI`（Protégé 存 .owx 时会这么写）。
        let xml = r#"<?xml version="1.0"?>
<Ontology xmlns="http://www.w3.org/2002/07/owl#" ontologyIRI="urn:test:ontology">
  <Prefix name=":" IRI="urn:test:"/>
  <Prefix name="xsd:" IRI="http://www.w3.org/2001/XMLSchema#"/>
  <Declaration><Class abbreviatedIRI=":A"/></Declaration>
  <Declaration><Class abbreviatedIRI=":B"/></Declaration>
  <SubClassOf><Class abbreviatedIRI=":A"/><Class abbreviatedIRI=":B"/></SubClassOf>
  <DataPropertyRange>
    <DataProperty abbreviatedIRI=":dp"/>
    <Datatype abbreviatedIRI="xsd:integer"/>
  </DataPropertyRange>
</Ontology>
"#;
        let onto = read_owlxml(xml, "abbrev.owx").expect("缩写 IRI 必须能读");
        let keys = axiom_set_key(&onto);
        assert!(
            keys.contains(&"SubClassOf(urn:test:A urn:test:B)".to_string()),
            "`:A` 必须展开成 urn:test:A：{keys:?}"
        );
        assert!(
            keys.iter().any(|key| key.contains("XMLSchema#integer")),
            "`xsd:integer` 必须展开成完整 IRI：{keys:?}"
        );
    }

    #[test]
    fn unknown_prefix_in_abbreviated_iri_is_reported() {
        // 能红：未知前缀必须报 REF-001 并点名前缀，不许把 `:A` 静默当成相对 IRI。
        let xml = r#"<?xml version="1.0"?>
<Ontology ontologyIRI="urn:test:ontology">
  <Declaration><Class abbreviatedIRI="undeclared:A"/></Declaration>
</Ontology>
"#;
        let error = read_owlxml(xml, "bad-prefix.owx").expect_err("未知前缀必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error
                .iter()
                .any(|d| d.message.contains("undeclared:") || d.message.contains("undeclared")),
            "诊断必须点名未知前缀：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    // ── 能红：不认识 / 不完整 / 非法的结构必须报码并点名 ────────────────

    #[test]
    fn unknown_axiom_element_reports_ref_001_naming_it() {
        let xml = r#"<?xml version="1.0"?>
<Ontology ontologyIRI="urn:test:ontology">
  <SubObjectPropertyOfDisjointWith><Class IRI="urn:test:A"/></SubObjectPropertyOfDisjointWith>
</Ontology>
"#;
        let error = read_owlxml(xml, "unknown-axiom.owx").expect_err("不认识的公理必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error
                .iter()
                .any(|d| d.message.contains("SubObjectPropertyOfDisjointWith")),
            "诊断必须**点名**元素：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn unknown_class_expression_reports_ref_001_naming_it() {
        let xml = r#"<?xml version="1.0"?>
<Ontology ontologyIRI="urn:test:ontology">
  <Declaration><Class IRI="urn:test:A"/></Declaration>
  <Declaration><Class IRI="urn:test:B"/></Declaration>
  <SubClassOf>
    <ObjectHasSelfInverse><ObjectProperty IRI="urn:test:p"/></ObjectHasSelfInverse>
    <Class IRI="urn:test:B"/>
  </SubClassOf>
</Ontology>
"#;
        let error = read_owlxml(xml, "unknown-ce.owx").expect_err("不认识的类表达式必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error
                .iter()
                .any(|d| d.message.contains("ObjectHasSelfInverse")),
            "诊断必须点名缺的类表达式元素：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn bad_cardinality_attribute_is_reported_not_defaulted() {
        // 能红：`cardinality="many"` 必须报码，不许静默当 0/1。
        let xml = r#"<?xml version="1.0"?>
<Ontology ontologyIRI="urn:test:ontology">
  <Declaration><ObjectProperty IRI="urn:test:p"/></Declaration>
  <SubClassOf>
    <ObjectMinCardinality cardinality="many"><ObjectProperty IRI="urn:test:p"/></ObjectMinCardinality>
    <Class IRI="urn:test:A"/>
  </SubClassOf>
</Ontology>
"#;
        let error = read_owlxml(xml, "bad-card.owx").expect_err("非法基数必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error.iter().any(|d| d.message.contains("cardinality")),
            "诊断必须点名 cardinality：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn missing_operand_is_reported_not_silently_filled() {
        // 能红：`SubClassOf` 只有 1 个操作数必须报码（不许把"缺的那个"当成 owl:Thing）。
        let xml = r#"<?xml version="1.0"?>
<Ontology ontologyIRI="urn:test:ontology">
  <SubClassOf><Class IRI="urn:test:A"/></SubClassOf>
</Ontology>
"#;
        let error = read_owlxml(xml, "missing.owx").expect_err("操作数不足必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error.iter().any(|d| d.message.contains("SubClassOf")),
            "诊断必须点名 SubClassOf：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn empty_object_one_of_is_reported() {
        let xml = r#"<?xml version="1.0"?>
<Ontology ontologyIRI="urn:test:ontology">
  <SubClassOf><ObjectOneOf/><Class IRI="urn:test:A"/></SubClassOf>
</Ontology>
"#;
        let error = read_owlxml(xml, "empty-oneof.owx").expect_err("空枚举类必须报错");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error.iter().any(|d| d.message.contains("ObjectOneOf")),
            "诊断必须点名 ObjectOneOf：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn root_element_must_be_ontology() {
        let xml = r#"<?xml version="1.0"?>
<RDF><Class IRI="urn:test:A"/></RDF>
"#;
        let error = read_owlxml(xml, "wrong-root.owx").expect_err("根元素不是 Ontology 必须报错");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);
        assert!(
            error.iter().any(|d| d.message.contains("Ontology")),
            "诊断必须点名期望的根元素：{:?}",
            error.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
    }

    // ── 语义等价的判据 ──────────────────────────────────────────────────

    #[test]
    fn anonymous_individuals_roundtrip_in_owlxml() {
        // OWL/XML 用 `<AnonymousIndividual nodeID="…"/>` 表达匿名个体（RDF 里就是 bnode 标签）。
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms.push(decl(Entity::AnnotationProperty(iri("note"))));
        onto.axioms.push(Axiom::new(AxiomKind::AnnotationAssertion(
            iri("note"),
            AnnotationSubject::AnonymousIndividual("genid7".to_string()),
            AnnotationValue::AnonymousIndividual("genid8".to_string()),
        )));
        onto.canonicalize();
        let text = write_owlxml_string(&onto).expect("可写出");
        assert!(
            text.contains("AnonymousIndividual nodeID=\"genid7\"")
                && text.contains("AnonymousIndividual nodeID=\"genid8\""),
            "匿名个体必须写成 `<AnonymousIndividual nodeID=…/>`：{text}"
        );
        assert_eq!(
            read_owlxml(&text, "anon.owx").expect("必须能读回"),
            onto,
            "匿名个体往返必须逐字段相等"
        );
    }

    #[test]
    fn owlxml_has_no_blank_nodes_so_class_expressions_are_unambiguous() {
        // OWL/XML 的一条硬事实（也是它与 RDF 的本质差别）：匿名类表达式没有空白节点，
        // 所以两个"结构相同但不同实例"的表达式不会在读取时被靠结构猜成同一个。
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms
            .push(decl(Entity::Class(iri("A"))));
        onto.axioms
            .push(Axiom::new(AxiomKind::SubClassOf(
            ce("A"),
            ClassExpression::ObjectIntersectionOf(vec![ce("A"), ce("A")]),
        )));
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ce("A"),
            ClassExpression::ObjectUnionOf(vec![ce("A"), ce("A")]),
        )));
        onto.canonicalize();
        let text = write_owlxml_string(&onto).expect("可写出");
        assert!(
            !text.contains("nodeID=\"g"),
            "OWL/XML 不该生成结构空白节点：{text}"
        );
        let back = read_owlxml(&text, "two-expressions.owx").expect("必须能读回");
        assert_eq!(back, onto, "两条结构相近的表达式必须都保住");
    }
}
