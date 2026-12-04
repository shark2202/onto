//! model —— OWL 2 结构模型（`02-设计.md` §19.2）。
//!
//! # 定位（先读这段，避免把它读成推理机）
//!
//! 本模块是**结构模型**：只描述"本体里写了什么"，不描述"能推出什么"。
//! **不做** DL 推理（tableau 分类、一致性求解、自动实例化）、**不做** GUI 图形编辑器
//! （NG-01 / NG-04 在 R-17～R-20 精确化后仍然有效）。一致性/分类需要推理时，
//! 由调用方导出 Functional Syntax 交给 ELK / HermiT（§19.4 末段）。
//!
//! # 双模型（为什么不压进 `TypeDef`）
//!
//! OWL 2 的表达力**严格强于**属性图：类表达式可以交、并、补、带基数与值约束，
//! 而 `TypeDef` 只是一个原子类。压扁 = 静默有损（`05` Q-12 的教训），
//! 所以本 crate 保留双模型：`Class(Atomic)` ↔ `TypeDef` 的单向、显式、可审计映射
//! （§19.2 表），**类表达式不映射**，只存在于 OWL 层。
//!
//! # 全部类型一览
//!
//! | 类型 | 变体/字段 | 说明 |
//! |---|---|---|
//! | [`Iri`] | 别名 `String` | 绝对 IRI；本模型不做前缀展开（展开在 [`crate::syntax`] 读入时完成） |
//! | [`Literal`] | `lexical` + 可选 `datatype` / `language` | 二者**互斥**（同时给出是写出失败，见 [`crate::syntax`]） |
//! | [`ClassExpression`] | **18 个变体** | §19.2 的 12 条"概念"展开后的全部语法形态（含枚举类 `ObjectOneOf` 与自反限制 `ObjectHasSelf`） |
//! | [`PropertyExpression`] | 2 个变体（`ObjectProperty` / `ObjectInverseOf`） | 数据属性无逆，见 [`DataPropertyExpression`] 别名 |
//! | [`DataRange`] | 6 个变体 | 数据范围（含 facet 限制） |
//! | [`AxiomKind`] | **34 个变体** | §19.2 的 27 条 + `Declaration`（声明公理，19.4 的"未声明 IRI"需要它）+ 6 条（`EquivalentDataProperties` / `DisjointDataProperties` / `DatatypeDefinition` / `HasKey` / 两条否定断言） |
//! | [`Axiom`] | `kind` + `annotations` | 外壳：OWL 2 允许公理级 `Annotation(...)`，不建模就是静默丢 |
//! | [`Ontology`] | `iri` / `version_iri` / `imports` / `annotations` / `axioms` | 顶层文档 |
//! | [`Annotation`] / [`AnnotationValue`] / [`AnnotationSubject`] | — | 注解（含嵌套注解，OWL 2 允许） |
//! | [`OntologySummary`] | 计数 | AC-25 的"类/属性/个体/断言数量"判定用 |
//!
//! # 确定性排序键（R4：后面三个成员照抄这一节，不要另立一套）
//!
//! 公理排序键 = `(类型 tag, 主语, 谓词, 对象)`，四项都是 `String`，由
//! [`Axiom::sort_key`] 计算，比较即 `Ord` 的字典序：
//!
//! | 列 | 取值 |
//! |---|---|
//! | 类型 tag | [`AxiomKind::tag`] 的固定字符串（如 `"SubClassOf"`） |
//! | 主语 | 首个操作数的**最简确定性渲染**：命名类/属性/个体渲染成自身 IRI；复合类表达式渲染成 [`class_expression_key`] 的前缀式（如 `ObjectSomeValuesFrom(<p> <C>)`） |
//! | 谓词 | 该公理的属性操作数（`ObjectProperty` 公理为自身 IRI；`ObjectInverseOf` 为 `ObjectInverseOf(<p>)`）；无属性操作数时为空串 `""` |
//! | 对象 | 其余操作数按出现顺序用单空格连接；无则为 `""` |
//!
//! 键是**全序**且只依赖结构本身（不依赖 `HashMap` 迭代序、不依赖插入序、不含
//! 时间戳/地址/随机量）。因此 `sort_by_key` 之后两次序列化逐字节相同。
//!
//! ```
//! use onto_owl::model::{Axiom, AxiomKind, ClassExpression, Ontology};
//!
//! let mut onto = Ontology::new("http://example.org/A");
//! onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
//!     ClassExpression::Atomic("http://example.org/A".into()),
//!     ClassExpression::Atomic("http://example.org/B".into()),
//! )));
//! onto.canonicalize();
//! assert_eq!(onto.axioms[0].sort_key().0, "SubClassOf");
//! ```

use serde::{Deserialize, Serialize};

/// 绝对 IRI。
///
/// 本模型**只存绝对 IRI**：前缀展开发生在 [`crate::syntax`] 的读入侧，
/// 序列化侧一律写全 IRI（这样"读到什么就写出什么"，不依赖外部前缀表状态）。
pub type Iri = String;

/// 数据属性表达式。OWL 2 的数据属性**没有逆**，所以它就是 IRI 本身。
pub type DataPropertyExpression = Iri;

/// 注解列表（`Ontology.annotations` 与 `Axiom.annotations` 的元素类型）。
pub type Annotations = Vec<Annotation>;

// ---------------------------------------------------------------------------
// 字面量
// ---------------------------------------------------------------------------

/// OWL 2 字面量：`"lex"` / `"lex"@en` / `"lex"^^<datatype>`。
///
/// `datatype` 与 `language` **互斥**：同时给出表示"不是一个合法字面量"，
/// 由写侧报 `ONTO-EXPORT-001`（[`Literal::is_well_formed`] 为判据）。
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Literal {
    /// 词法形式（未转义；转义在序列化侧做）。
    pub lexical: String,
    /// 数据类型 IRI；省略表示 `xsd:string`。
    #[serde(default)]
    pub datatype: Option<Iri>,
    /// 语言标记（BCP 47，如 `en`、`zh-Hans`）；省略表示无语言。
    #[serde(default)]
    pub language: Option<String>,
}

impl Literal {
    /// 无类型、无语言的字面量（等价于 `xsd:string`）。
    pub fn plain(lexical: impl Into<String>) -> Self {
        Self {
            lexical: lexical.into(),
            datatype: None,
            language: None,
        }
    }

    /// 带数据类型的字面量（如 `"40"^^xsd:integer`）。
    pub fn typed(lexical: impl Into<String>, datatype: impl Into<Iri>) -> Self {
        Self {
            lexical: lexical.into(),
            datatype: Some(datatype.into()),
            language: None,
        }
    }

    /// 带语言标记的字面量（如 `"Device"@en`）。
    pub fn lang(lexical: impl Into<String>, language: impl Into<String>) -> Self {
        Self {
            lexical: lexical.into(),
            datatype: None,
            language: Some(language.into()),
        }
    }

    /// 是否是一个合法字面量（`datatype` 与 `language` 不同时存在，且语言标记非空）。
    pub fn is_well_formed(&self) -> bool {
        match (&self.datatype, &self.language) {
            (Some(_), Some(_)) => false,
            (_, Some(tag)) => !tag.is_empty(),
            _ => true,
        }
    }

    /// 排序/去重用的确定性文本（与 Functional Syntax 写法一致的子集）。
    pub fn key(&self) -> String {
        let mut s = String::new();
        s.push('"');
        s.push_str(&self.lexical);
        s.push('"');
        if let Some(tag) = &self.language {
            s.push('@');
            s.push_str(tag);
        } else if let Some(dt) = &self.datatype {
            s.push_str("^^<");
            s.push_str(dt);
            s.push('>');
        }
        s
    }
}

// ---------------------------------------------------------------------------
// 注解
// ---------------------------------------------------------------------------

/// 注解主体：命名个体或匿名个体（`_:a`）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AnnotationSubject {
    Iri(Iri),
    AnonymousIndividual(String),
}

impl AnnotationSubject {
    /// 确定性文本（排序用）。
    pub fn key(&self) -> String {
        match self {
            Self::Iri(iri) => iri.clone(),
            Self::AnonymousIndividual(id) => format!("_:{id}"),
        }
    }
}

/// 注解取值：IRI / 字面量 / 匿名个体。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AnnotationValue {
    Iri(Iri),
    Literal(Literal),
    AnonymousIndividual(String),
}

impl AnnotationValue {
    /// 确定性文本（排序用）。
    pub fn key(&self) -> String {
        match self {
            Self::Iri(iri) => iri.clone(),
            Self::Literal(lit) => lit.key(),
            Self::AnonymousIndividual(id) => format!("_:{id}"),
        }
    }
}

/// 注解：`Annotation( <property> <value> )`，可再嵌套注解（OWL 2 允许）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Annotation {
    /// 注解属性 IRI（如 `rdfs:comment`）。
    pub property: Iri,
    pub value: AnnotationValue,
    /// 该注解自身携带的注解（嵌套时按同一键排序）。
    #[serde(default)]
    pub annotations: Annotations,
}

impl Annotation {
    /// 无嵌套注解的注解。
    pub fn new(property: impl Into<Iri>, value: AnnotationValue) -> Self {
        Self {
            property: property.into(),
            value,
            annotations: Vec::new(),
        }
    }

    /// 确定性文本（排序用）：`<prop>=<value>[/<nested>…]`。
    pub fn key(&self) -> String {
        let mut s = format!("<{}>={}", self.property, self.value.key());
        if !self.annotations.is_empty() {
            let nested: Vec<String> = self.annotations.iter().map(Annotation::key).collect();
            s.push('[');
            s.push_str(&nested.join(" "));
            s.push(']');
        }
        s
    }
}

// ---------------------------------------------------------------------------
// 实体（声明公理的载荷）
// ---------------------------------------------------------------------------

/// 实体的六种 OWL 2 种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EntityKind {
    Class,
    ObjectProperty,
    DataProperty,
    AnnotationProperty,
    NamedIndividual,
    Datatype,
}

impl EntityKind {
    /// Functional Syntax 里的关键字（也是确定性 tag）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Class => "Class",
            Self::ObjectProperty => "ObjectProperty",
            Self::DataProperty => "DataProperty",
            Self::AnnotationProperty => "AnnotationProperty",
            Self::NamedIndividual => "NamedIndividual",
            Self::Datatype => "Datatype",
        }
    }
}

/// 被声明的实体：`Declaration( <kind>( <iri> ) )`。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Entity {
    Class(Iri),
    ObjectProperty(Iri),
    DataProperty(Iri),
    AnnotationProperty(Iri),
    NamedIndividual(Iri),
    Datatype(Iri),
}

impl Entity {
    /// 实体 IRI。
    pub fn iri(&self) -> &str {
        match self {
            Self::Class(i)
            | Self::ObjectProperty(i)
            | Self::DataProperty(i)
            | Self::AnnotationProperty(i)
            | Self::NamedIndividual(i)
            | Self::Datatype(i) => i,
        }
    }

    /// 实体种类。
    pub fn kind(&self) -> EntityKind {
        match self {
            Self::Class(_) => EntityKind::Class,
            Self::ObjectProperty(_) => EntityKind::ObjectProperty,
            Self::DataProperty(_) => EntityKind::DataProperty,
            Self::AnnotationProperty(_) => EntityKind::AnnotationProperty,
            Self::NamedIndividual(_) => EntityKind::NamedIndividual,
            Self::Datatype(_) => EntityKind::Datatype,
        }
    }

    /// 确定性文本（排序用）：`<kind>(<iri>)`。
    pub fn key(&self) -> String {
        format!("{}({})", self.kind().as_str(), self.iri())
    }
}

// ---------------------------------------------------------------------------
// 属性表达式
// ---------------------------------------------------------------------------

/// 对象属性表达式：`ObjectProperty(IRI)` / `ObjectInverseOf(IRI)`。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PropertyExpression {
    ObjectProperty(Iri),
    ObjectInverseOf(Iri),
}

impl PropertyExpression {
    /// 属性 IRI（逆属性的 IRI 就是被逆的那个）。
    pub fn iri(&self) -> &str {
        match self {
            Self::ObjectProperty(i) | Self::ObjectInverseOf(i) => i,
        }
    }

    /// 是否带 `ObjectInverseOf`。
    pub fn is_inverse(&self) -> bool {
        matches!(self, Self::ObjectInverseOf(_))
    }

    /// 确定性文本（排序用）。
    pub fn key(&self) -> String {
        match self {
            Self::ObjectProperty(i) => i.clone(),
            Self::ObjectInverseOf(i) => format!("ObjectInverseOf({i})"),
        }
    }
}

// ---------------------------------------------------------------------------
// 数据范围
// ---------------------------------------------------------------------------

/// facet 限制：`xsd:minInclusive "18"^^xsd:integer`。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FacetRestriction {
    pub facet: Iri,
    pub value: Literal,
}

/// 数据范围（`DataRange`）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DataRange {
    /// 命名数据类型（含 `rdfs:Literal`、`xsd:integer` 等内建类型）。
    Datatype(Iri),
    DataIntersectionOf(Vec<DataRange>),
    DataUnionOf(Vec<DataRange>),
    DataComplementOf(Box<DataRange>),
    /// 枚举：`{"a" "b"}`。
    DataOneOf(Vec<Literal>),
    /// facet 限制：`DatatypeRestriction(xsd:integer xsd:minInclusive "0"^^xsd:integer)`。
    DatatypeRestriction {
        datatype: Iri,
        restrictions: Vec<FacetRestriction>,
    },
}

impl DataRange {
    /// 确定性文本（排序用）。
    pub fn key(&self) -> String {
        match self {
            Self::Datatype(iri) => iri.clone(),
            Self::DataIntersectionOf(items) => format!("DataIntersectionOf({})", key_list(items)),
            Self::DataUnionOf(items) => format!("DataUnionOf({})", key_list(items)),
            Self::DataComplementOf(inner) => format!("DataComplementOf({})", inner.key()),
            Self::DataOneOf(lits) => {
                let items: Vec<String> = lits.iter().map(Literal::key).collect();
                format!("DataOneOf({})", items.join(" "))
            }
            Self::DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                let items: Vec<String> = restrictions
                    .iter()
                    .map(|r| format!("<{}> {}", r.facet, r.value.key()))
                    .collect();
                format!("DatatypeRestriction({datatype} {})", items.join(" "))
            }
        }
    }
}

fn key_list(items: &[DataRange]) -> String {
    items
        .iter()
        .map(DataRange::key)
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// 类表达式
// ---------------------------------------------------------------------------

/// 类表达式（`ClassExpression`），**16 个变体**。
///
/// §19.2 的写法里 `ObjectMinCardinality(n, OPE[, CE])` 的填空可选，
/// 这里用 `filler: Option<...>` 表达"省略 = `owl:Thing`"；**不**把它补成
/// `Atomic(owl:Thing)`，否则往返会改写字面（AC-25 要求公理集合一致）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ClassExpression {
    /// 命名类（含 `owl:Thing` / `owl:Nothing`）。
    Atomic(Iri),
    ObjectIntersectionOf(Vec<ClassExpression>),
    ObjectUnionOf(Vec<ClassExpression>),
    ObjectComplementOf(Box<ClassExpression>),
    ObjectSomeValuesFrom(PropertyExpression, Box<ClassExpression>),
    ObjectAllValuesFrom(PropertyExpression, Box<ClassExpression>),
    ObjectMinCardinality {
        n: u32,
        property: PropertyExpression,
        #[serde(default)]
        filler: Option<Box<ClassExpression>>,
    },
    ObjectMaxCardinality {
        n: u32,
        property: PropertyExpression,
        #[serde(default)]
        filler: Option<Box<ClassExpression>>,
    },
    ObjectExactCardinality {
        n: u32,
        property: PropertyExpression,
        #[serde(default)]
        filler: Option<Box<ClassExpression>>,
    },
    ObjectHasValue(PropertyExpression, Iri),
    /// 枚举类（类位置的 `owl:oneOf`）：`ObjectOneOf( <i1> … <in> )`，如 `{ <#A> <#B> }`。
    ///
    /// Protégé 的"枚举类"写法。至少 1 个个体（空枚举没有 OWL 2 语义，写侧报
    /// `ONTO-EXPORT-001`）；成员是**命名个体**，匿名个体按 R3 报 `ONTO-REF-001`。
    ObjectOneOf(Vec<Iri>),
    /// 自反限制（`owl:hasSelf`）：`ObjectHasSelf( <p> )` = "每个实例都通过 p 指向自己"。
    ///
    /// 非简单属性（传递属性、属性链、它们的超/逆属性）不得用于此（§19.4 第 1 行），
    /// 由 [`crate::check`] 判 `ONTO-TYPE-001`。
    ObjectHasSelf(PropertyExpression),
    DataSomeValuesFrom(DataPropertyExpression, DataRange),
    DataAllValuesFrom(DataPropertyExpression, DataRange),
    DataMinCardinality {
        n: u32,
        property: DataPropertyExpression,
        #[serde(default)]
        filler: Option<Box<DataRange>>,
    },
    DataMaxCardinality {
        n: u32,
        property: DataPropertyExpression,
        #[serde(default)]
        filler: Option<Box<DataRange>>,
    },
    DataExactCardinality {
        n: u32,
        property: DataPropertyExpression,
        #[serde(default)]
        filler: Option<Box<DataRange>>,
    },
    DataHasValue(DataPropertyExpression, Literal),
}

/// 类表达式变体数（`04 AC-25` 的签名盘点用；改模型必须同时改这里）。
///
/// **18 = OWL 2 结构规范 §8 的全部类表达式形态**（含 `ObjectOneOf` 与 `ObjectHasSelf`）。
/// 数口径是**枚举变体**，不是关键字出现次数（缺陷 #29：grep 会命中注释）。
pub const CLASS_EXPRESSION_VARIANT_COUNT: usize = 18;

impl ClassExpression {
    /// 命名类构造简写。
    pub fn atomic(iri: impl Into<Iri>) -> Self {
        Self::Atomic(iri.into())
    }

    /// 是命名类则给出 IRI。
    pub fn as_atomic(&self) -> Option<&Iri> {
        match self {
            Self::Atomic(iri) => Some(iri),
            _ => None,
        }
    }

    /// 是否命名类（用于 Class↔TypeDef 的单向映射判定，§19.2 表）。
    pub fn is_atomic(&self) -> bool {
        matches!(self, Self::Atomic(_))
    }

    /// 确定性文本（排序用）：命名类就是自身 IRI，复合形态是前缀式。
    pub fn key(&self) -> String {
        match self {
            Self::Atomic(iri) => iri.clone(),
            Self::ObjectIntersectionOf(items) => {
                format!("ObjectIntersectionOf({})", ce_list(items))
            }
            Self::ObjectUnionOf(items) => format!("ObjectUnionOf({})", ce_list(items)),
            Self::ObjectComplementOf(inner) => format!("ObjectComplementOf({})", inner.key()),
            Self::ObjectSomeValuesFrom(p, c) => {
                format!("ObjectSomeValuesFrom({} {})", p.key(), c.key())
            }
            Self::ObjectAllValuesFrom(p, c) => {
                format!("ObjectAllValuesFrom({} {})", p.key(), c.key())
            }
            Self::ObjectMinCardinality { n, property, filler } => {
                format!("ObjectMinCardinality({n} {}{})", property.key(), filler_key(filler.as_deref().map(|c| c.key())))
            }
            Self::ObjectMaxCardinality { n, property, filler } => {
                format!("ObjectMaxCardinality({n} {}{})", property.key(), filler_key(filler.as_deref().map(|c| c.key())))
            }
            Self::ObjectExactCardinality { n, property, filler } => {
                format!("ObjectExactCardinality({n} {}{})", property.key(), filler_key(filler.as_deref().map(|c| c.key())))
            }
            Self::ObjectHasValue(p, i) => format!("ObjectHasValue({} {i})", p.key()),
            Self::ObjectOneOf(individuals) => {
                format!("ObjectOneOf({})", individuals.join(" "))
            }
            Self::ObjectHasSelf(p) => format!("ObjectHasSelf({})", p.key()),
            Self::DataSomeValuesFrom(p, r) => format!("DataSomeValuesFrom({p} {})", r.key()),
            Self::DataAllValuesFrom(p, r) => format!("DataAllValuesFrom({p} {})", r.key()),
            Self::DataMinCardinality { n, property, filler } => {
                format!("DataMinCardinality({n} {property}{})", filler_key(filler.as_deref().map(DataRange::key)))
            }
            Self::DataMaxCardinality { n, property, filler } => {
                format!("DataMaxCardinality({n} {property}{})", filler_key(filler.as_deref().map(DataRange::key)))
            }
            Self::DataExactCardinality { n, property, filler } => {
                format!("DataExactCardinality({n} {property}{})", filler_key(filler.as_deref().map(DataRange::key)))
            }
            Self::DataHasValue(p, lit) => format!("DataHasValue({p} {})", lit.key()),
        }
    }
}

fn filler_key(inner: Option<String>) -> String {
    match inner {
        Some(k) => format!(" {k}"),
        None => String::new(),
    }
}

fn ce_list(items: &[ClassExpression]) -> String {
    items
        .iter()
        .map(ClassExpression::key)
        .collect::<Vec<_>>()
        .join(" ")
}

/// 类表达式的确定性排序键（供其它模块复用，避免各自另立一套）。
pub fn class_expression_key(expr: &ClassExpression) -> String {
    expr.key()
}

// ---------------------------------------------------------------------------
// 公理
// ---------------------------------------------------------------------------

/// 公理类型（`Axiom` 的 34 种结构，§19.2 的 27 条 + `Declaration` + 6 条数据属性/键/否定断言）。
///
/// 变体名与 Functional Syntax 关键字**逐字一致**（[`AxiomKind::tag`]），
/// 这样 `syntax` 的读写两侧都能按关键字直查，不需要额外的映射表。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AxiomKind {
    // —— 类公理 ——
    SubClassOf(ClassExpression, ClassExpression),
    EquivalentClasses(Vec<ClassExpression>),
    DisjointClasses(Vec<ClassExpression>),
    DisjointUnion(Iri, Vec<ClassExpression>),
    // —— 对象属性公理 ——
    /// 链式包含：`SubObjectPropertyOf( ObjectPropertyChain( :p :q ) :r )`。
    /// 单属性形态存成**长度为 1 的 Vec**（读写保真，见 `syntax`）。
    SubObjectPropertyOf(Vec<PropertyExpression>, PropertyExpression),
    EquivalentObjectProperties(Vec<PropertyExpression>),
    DisjointObjectProperties(Vec<PropertyExpression>),
    InverseObjectProperties(PropertyExpression, PropertyExpression),
    ObjectPropertyDomain(PropertyExpression, ClassExpression),
    ObjectPropertyRange(PropertyExpression, ClassExpression),
    FunctionalObjectProperty(PropertyExpression),
    InverseFunctionalObjectProperty(PropertyExpression),
    ReflexiveObjectProperty(PropertyExpression),
    IrreflexiveObjectProperty(PropertyExpression),
    SymmetricObjectProperty(PropertyExpression),
    AsymmetricObjectProperty(PropertyExpression),
    TransitiveObjectProperty(PropertyExpression),
    // —— 数据属性公理 ——
    SubDataPropertyOf(DataPropertyExpression, DataPropertyExpression),
    /// 等价数据属性：`EquivalentDataProperties( <dp1> … <dpn> )`（n ≥ 2）。
    EquivalentDataProperties(Vec<DataPropertyExpression>),
    /// 互斥数据属性：`DisjointDataProperties( <dp1> … <dpn> )`（n ≥ 2）。
    DisjointDataProperties(Vec<DataPropertyExpression>),
    DataPropertyDomain(DataPropertyExpression, ClassExpression),
    DataPropertyRange(DataPropertyExpression, DataRange),
    FunctionalDataProperty(DataPropertyExpression),
    /// 数据类型定义：`DatatypeDefinition( <dt> DataRange )`。
    ///
    /// **不是**"数据类型 IRI + 字符串"：第二个操作数是完整的 [`DataRange`]（可以是
    /// `DataOneOf` / `DatatypeRestriction` / 交并补），压扁成字符串会把嵌套结构丢掉。
    DatatypeDefinition(Iri, DataRange),
    /// 键公理：`HasKey( ClassExpression ( <ope>* ) ( <dpe>* ) )`。
    ///
    /// 三个操作数**分三份**存：类表达式、对象属性列表、数据属性列表。压扁成字符串
    /// 会把"哪一端是对象属性"丢掉（OWL 2 的两个列表是不同的语法位置）。
    HasKey(ClassExpression, Vec<PropertyExpression>, Vec<DataPropertyExpression>),
    // —— 断言（个体公理）——
    ClassAssertion(ClassExpression, Iri),
    ObjectPropertyAssertion(PropertyExpression, Iri, Iri),
    /// 否定对象属性断言：`NegativeObjectPropertyAssertion( <ope> <a> <b> )`。
    NegativeObjectPropertyAssertion(PropertyExpression, Iri, Iri),
    DataPropertyAssertion(DataPropertyExpression, Iri, Literal),
    /// 否定数据属性断言：`NegativeDataPropertyAssertion( <dpe> <a> <literal> )`。
    NegativeDataPropertyAssertion(DataPropertyExpression, Iri, Literal),
    SameIndividual(Vec<Iri>),
    DifferentIndividuals(Vec<Iri>),
    // —— 注解与声明 ——
    AnnotationAssertion(Iri, AnnotationSubject, AnnotationValue),
    Declaration(Entity),
}

/// 公理类型数（`04 AC-25` 的签名盘点用；改模型必须同时改这里）。
///
/// **34** 个变体 = OWL 2 结构规范的 **34 种公理类型**（含 `Declaration` 与
/// `AnnotationAssertion`）。非注解公理 **33 种全覆盖**（34 − `AnnotationAssertion`）。
/// 数口径是**枚举变体**，不是关键字出现次数（缺陷 #29）。
pub const AXIOM_KIND_COUNT: usize = 34;

impl AxiomKind {
    /// 固定关键字 tag（= Functional Syntax 关键字 = 排序键第一列）。
    pub fn tag(&self) -> &'static str {
        match self {
            Self::SubClassOf(..) => "SubClassOf",
            Self::EquivalentClasses(..) => "EquivalentClasses",
            Self::DisjointClasses(..) => "DisjointClasses",
            Self::DisjointUnion(..) => "DisjointUnion",
            Self::SubObjectPropertyOf(..) => "SubObjectPropertyOf",
            Self::EquivalentObjectProperties(..) => "EquivalentObjectProperties",
            Self::DisjointObjectProperties(..) => "DisjointObjectProperties",
            Self::InverseObjectProperties(..) => "InverseObjectProperties",
            Self::ObjectPropertyDomain(..) => "ObjectPropertyDomain",
            Self::ObjectPropertyRange(..) => "ObjectPropertyRange",
            Self::FunctionalObjectProperty(..) => "FunctionalObjectProperty",
            Self::InverseFunctionalObjectProperty(..) => "InverseFunctionalObjectProperty",
            Self::ReflexiveObjectProperty(..) => "ReflexiveObjectProperty",
            Self::IrreflexiveObjectProperty(..) => "IrreflexiveObjectProperty",
            Self::SymmetricObjectProperty(..) => "SymmetricObjectProperty",
            Self::AsymmetricObjectProperty(..) => "AsymmetricObjectProperty",
            Self::TransitiveObjectProperty(..) => "TransitiveObjectProperty",
            Self::SubDataPropertyOf(..) => "SubDataPropertyOf",
            Self::EquivalentDataProperties(..) => "EquivalentDataProperties",
            Self::DisjointDataProperties(..) => "DisjointDataProperties",
            Self::DataPropertyDomain(..) => "DataPropertyDomain",
            Self::DataPropertyRange(..) => "DataPropertyRange",
            Self::FunctionalDataProperty(..) => "FunctionalDataProperty",
            Self::DatatypeDefinition(..) => "DatatypeDefinition",
            Self::HasKey(..) => "HasKey",
            Self::ClassAssertion(..) => "ClassAssertion",
            Self::ObjectPropertyAssertion(..) => "ObjectPropertyAssertion",
            Self::NegativeObjectPropertyAssertion(..) => "NegativeObjectPropertyAssertion",
            Self::DataPropertyAssertion(..) => "DataPropertyAssertion",
            Self::NegativeDataPropertyAssertion(..) => "NegativeDataPropertyAssertion",
            Self::SameIndividual(..) => "SameIndividual",
            Self::DifferentIndividuals(..) => "DifferentIndividuals",
            Self::AnnotationAssertion(..) => "AnnotationAssertion",
            Self::Declaration(..) => "Declaration",
        }
    }
}

/// 一条公理 = 28 种结构之一 + 可选的**公理级注解**。
///
/// 外壳存在的理由：OWL 2 允许 `SubClassOf(Annotation(rdfs:comment "x") :A :B)`，
/// 把注解丢掉就是静默有损（R3）。下游匹配用 `axiom.kind`。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Axiom {
    #[serde(default)]
    pub annotations: Annotations,
    pub kind: AxiomKind,
}

impl Axiom {
    /// 无注解公理。
    pub fn new(kind: AxiomKind) -> Self {
        Self {
            annotations: Vec::new(),
            kind,
        }
    }

    /// 带注解公理。
    pub fn annotated(kind: AxiomKind, annotations: Annotations) -> Self {
        Self {
            annotations,
            kind,
        }
    }

    /// 公理类型 tag。
    pub fn tag(&self) -> &'static str {
        self.kind.tag()
    }

    /// 排序键 `(类型, 主语, 谓词, 对象)`（R4；定义见模块文档表格）。
    pub fn sort_key(&self) -> (String, String, String, String) {
        self.kind.sort_key()
    }
}

impl From<AxiomKind> for Axiom {
    fn from(kind: AxiomKind) -> Self {
        Self::new(kind)
    }
}

impl AxiomKind {
    /// 排序键 `(类型, 主语, 谓词, 对象)`（R4）。逐变体写死，避免"默认分支"掩盖新增变体。
    pub fn sort_key(&self) -> (String, String, String, String) {
        let tag = self.tag().to_string();
        match self {
            Self::SubClassOf(sub, sup) => (tag, sub.key(), String::new(), sup.key()),
            Self::EquivalentClasses(items) => (tag, first_ce(items), String::new(), rest_ce(items)),
            Self::DisjointClasses(items) => (tag, first_ce(items), String::new(), rest_ce(items)),
            Self::DisjointUnion(iri, items) => (tag, iri.clone(), String::new(), rest_ce(items)),
            Self::SubObjectPropertyOf(chain, sup) => (
                tag,
                chain.first().map(PropertyExpression::key).unwrap_or_default(),
                sup.key(),
                chain
                    .iter()
                    .skip(1)
                    .map(PropertyExpression::key)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            Self::EquivalentObjectProperties(items) => (
                tag,
                first_pe(items),
                String::new(),
                items
                    .iter()
                    .skip(1)
                    .map(PropertyExpression::key)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            Self::DisjointObjectProperties(items) => (
                tag,
                first_pe(items),
                String::new(),
                items
                    .iter()
                    .skip(1)
                    .map(PropertyExpression::key)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            Self::InverseObjectProperties(a, b) => (tag, a.key(), b.key(), String::new()),
            Self::ObjectPropertyDomain(p, c) => (tag, p.key(), String::new(), c.key()),
            Self::ObjectPropertyRange(p, c) => (tag, p.key(), String::new(), c.key()),
            Self::FunctionalObjectProperty(p)
            | Self::InverseFunctionalObjectProperty(p)
            | Self::ReflexiveObjectProperty(p)
            | Self::IrreflexiveObjectProperty(p)
            | Self::SymmetricObjectProperty(p)
            | Self::AsymmetricObjectProperty(p)
            | Self::TransitiveObjectProperty(p) => (tag, p.key(), String::new(), String::new()),
            Self::SubDataPropertyOf(sub, sup) => (tag, sub.clone(), sup.clone(), String::new()),
            Self::EquivalentDataProperties(items) => (
                tag,
                first_dpe(items),
                String::new(),
                rest_dpe(items),
            ),
            Self::DisjointDataProperties(items) => (
                tag,
                first_dpe(items),
                String::new(),
                rest_dpe(items),
            ),
            Self::DataPropertyDomain(p, c) => (tag, p.clone(), String::new(), c.key()),
            Self::DataPropertyRange(p, r) => (tag, p.clone(), String::new(), r.key()),
            Self::FunctionalDataProperty(p) => (tag, p.clone(), String::new(), String::new()),
            Self::DatatypeDefinition(datatype, range) => {
                (tag, datatype.clone(), String::new(), range.key())
            }
            // 三份操作数各占一列：类表达式 → 主语，对象属性列表 → 谓词，数据属性列表 → 对象。
            // 两列都参与比较，所以 `HasKey(:C (<p>) ())` 与 `HasKey(:C () (<p>))` 不同键。
            Self::HasKey(class, object_properties, data_properties) => (
                tag,
                class.key(),
                object_properties
                    .iter()
                    .map(PropertyExpression::key)
                    .collect::<Vec<_>>()
                    .join(" "),
                data_properties.join(" "),
            ),
            Self::ClassAssertion(c, i) => (tag, i.clone(), String::new(), c.key()),
            Self::ObjectPropertyAssertion(p, s, o) => (tag, s.clone(), p.key(), o.clone()),
            Self::NegativeObjectPropertyAssertion(p, s, o) => (tag, s.clone(), p.key(), o.clone()),
            Self::DataPropertyAssertion(p, s, lit) => (tag, s.clone(), p.clone(), lit.key()),
            Self::NegativeDataPropertyAssertion(p, s, lit) => {
                (tag, s.clone(), p.clone(), lit.key())
            }
            Self::SameIndividual(items) => (tag, first_iri(items), String::new(), rest_iri(items)),
            Self::DifferentIndividuals(items) => (tag, first_iri(items), String::new(), rest_iri(items)),
            Self::AnnotationAssertion(p, s, v) => (tag, s.key(), p.clone(), v.key()),
            Self::Declaration(e) => (tag, e.iri().to_string(), e.kind().as_str().to_string(), String::new()),
        }
    }
}

fn first_ce(items: &[ClassExpression]) -> String {
    items.first().map(ClassExpression::key).unwrap_or_default()
}

fn rest_ce(items: &[ClassExpression]) -> String {
    items
        .iter()
        .skip(1)
        .map(ClassExpression::key)
        .collect::<Vec<_>>()
        .join(" ")
}

fn first_pe(items: &[PropertyExpression]) -> String {
    items.first().map(PropertyExpression::key).unwrap_or_default()
}

fn first_dpe(items: &[DataPropertyExpression]) -> String {
    items.first().cloned().unwrap_or_default()
}

fn rest_dpe(items: &[DataPropertyExpression]) -> String {
    items.iter().skip(1).cloned().collect::<Vec<_>>().join(" ")
}

fn first_iri(items: &[Iri]) -> String {
    items.first().cloned().unwrap_or_default()
}

fn rest_iri(items: &[Iri]) -> String {
    items.iter().skip(1).cloned().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------------------
// 本体
// ---------------------------------------------------------------------------

/// OWL 2 本体文档（`Ontology`）。
///
/// 字段顺序 = Functional Syntax 的写出顺序，序列化因此是确定性的。
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Ontology {
    /// 本体 IRI（Functional Syntax 里 `Ontology(` 后的第一个 IRI）。
    pub iri: Iri,
    /// 版本 IRI（可省略）。
    #[serde(default)]
    pub version_iri: Option<Iri>,
    /// `Import(...)` 列表（只存 IRI，不解析目标文档）。
    #[serde(default)]
    pub imports: Vec<Iri>,
    /// 本体级注解。
    #[serde(default)]
    pub annotations: Annotations,
    /// 公理集合（未排序的原始顺序；写出前由 [`Ontology::sorted_axioms`] 排序）。
    #[serde(default)]
    pub axioms: Vec<Axiom>,
}

impl Ontology {
    /// 空本体。
    pub fn new(iri: impl Into<Iri>) -> Self {
        Self {
            iri: iri.into(),
            ..Self::default()
        }
    }

    /// 全部 `Declaration(...)` 公理里的实体（声明顺序）。
    pub fn declarations(&self) -> Vec<Entity> {
        self.axioms
            .iter()
            .filter_map(|a| match &a.kind {
                AxiomKind::Declaration(e) => Some(e.clone()),
                _ => None,
            })
            .collect()
    }

    /// 计数（AC-25 的"类/属性/个体/断言数量"判据；只数**声明**，不数出现次数）。
    ///
    /// `assertions` 是按公理类型分别计数的，避免"断言总数"这种口径漂移。
    pub fn summary(&self) -> OntologySummary {
        let mut s = OntologySummary {
            axioms: self.axioms.len(),
            imports: self.imports.len(),
            ..OntologySummary::default()
        };
        for axiom in &self.axioms {
            match axiom.kind {
                AxiomKind::Declaration(Entity::Class(_)) => s.classes += 1,
                AxiomKind::Declaration(Entity::ObjectProperty(_)) => s.object_properties += 1,
                AxiomKind::Declaration(Entity::DataProperty(_)) => s.data_properties += 1,
                AxiomKind::Declaration(Entity::AnnotationProperty(_)) => s.annotation_properties += 1,
                AxiomKind::Declaration(Entity::NamedIndividual(_)) => s.named_individuals += 1,
                AxiomKind::Declaration(Entity::Datatype(_)) => s.datatypes += 1,
                AxiomKind::SubClassOf(..) => s.sub_class_of += 1,
                AxiomKind::DisjointClasses(..) => s.disjoint_classes += 1,
                AxiomKind::ClassAssertion(..) => s.class_assertions += 1,
                AxiomKind::ObjectPropertyAssertion(..) => s.object_property_assertions += 1,
                AxiomKind::DataPropertyAssertion(..) => s.data_property_assertions += 1,
                AxiomKind::AnnotationAssertion(..) => s.annotation_assertions += 1,
                _ => {}
            }
        }
        s
    }

    /// 按 [`Axiom::sort_key`] 排好序的**副本**（写出用；不改 `self`）。
    pub fn sorted_axioms(&self) -> Vec<Axiom> {
        let mut axioms = self.axioms.clone();
        axioms.sort_by_key(Axiom::sort_key);
        axioms
    }

    /// 就地排序公理（R4）。
    pub fn sort_axioms(&mut self) {
        self.axioms.sort_by_key(Axiom::sort_key);
    }

    /// 规范化：`imports` 排序去重、注解按 key 排序、公理按 R4 排序。
    ///
    /// 幂等：`canonicalize()` 两次的结果逐字节相同。
    pub fn canonicalize(&mut self) {
        self.imports.sort();
        self.imports.dedup();
        self.annotations.sort_by_key(Annotation::key);
        for annotation in &mut self.annotations {
            annotation.annotations.sort_by_key(Annotation::key);
        }
        self.sort_axioms();
    }
}

/// 本体的计数摘要（`Ontology::summary`）。字段名即 `--json` 输出的键。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OntologySummary {
    pub classes: usize,
    pub object_properties: usize,
    pub data_properties: usize,
    pub annotation_properties: usize,
    pub named_individuals: usize,
    pub datatypes: usize,
    pub sub_class_of: usize,
    pub disjoint_classes: usize,
    pub class_assertions: usize,
    pub object_property_assertions: usize,
    pub data_property_assertions: usize,
    pub annotation_assertions: usize,
    pub axioms: usize,
    pub imports: usize,
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn iri(s: &str) -> Iri {
        s.to_string()
    }

    fn pe(s: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri(s))
    }

    /// 18 个类表达式变体各一份（构造顺序 = 变体顺序，改模型时漏一个就编译不过）。
    fn all_class_expressions() -> Vec<ClassExpression> {
        vec![
            ClassExpression::Atomic(iri("http://e/C")),
            ClassExpression::ObjectIntersectionOf(vec![
                ClassExpression::Atomic(iri("http://e/A")),
                ClassExpression::Atomic(iri("http://e/B")),
            ]),
            ClassExpression::ObjectUnionOf(vec![
                ClassExpression::Atomic(iri("http://e/A")),
                ClassExpression::Atomic(iri("http://e/B")),
            ]),
            ClassExpression::ObjectComplementOf(Box::new(ClassExpression::Atomic(iri("http://e/A")))),
            ClassExpression::ObjectSomeValuesFrom(
                pe("http://e/p"),
                Box::new(ClassExpression::Atomic(iri("http://e/A"))),
            ),
            ClassExpression::ObjectAllValuesFrom(
                PropertyExpression::ObjectInverseOf(iri("http://e/p")),
                Box::new(ClassExpression::Atomic(iri("http://e/A"))),
            ),
            ClassExpression::ObjectMinCardinality {
                n: 1,
                property: pe("http://e/p"),
                filler: None,
            },
            ClassExpression::ObjectMaxCardinality {
                n: 2,
                property: pe("http://e/p"),
                filler: Some(Box::new(ClassExpression::Atomic(iri("http://e/A")))),
            },
            ClassExpression::ObjectExactCardinality {
                n: 3,
                property: pe("http://e/p"),
                filler: Some(Box::new(ClassExpression::Atomic(iri("http://e/A")))),
            },
            ClassExpression::ObjectHasValue(pe("http://e/p"), iri("http://e/i")),
            ClassExpression::ObjectOneOf(vec![iri("http://e/i"), iri("http://e/j")]),
            ClassExpression::ObjectHasSelf(pe("http://e/p")),
            ClassExpression::DataSomeValuesFrom(iri("http://e/dp"), DataRange::Datatype(iri("http://e/D"))),
            ClassExpression::DataAllValuesFrom(
                iri("http://e/dp"),
                DataRange::Datatype(iri("http://www.w3.org/2001/XMLSchema#integer")),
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
                filler: Some(Box::new(DataRange::Datatype(iri("http://e/D")))),
            },
            ClassExpression::DataHasValue(
                iri("http://e/dp"),
                Literal::typed("40", "http://www.w3.org/2001/XMLSchema#integer"),
            ),
        ]
    }

    /// 34 个公理变体各一份。
    fn all_axiom_kinds() -> Vec<AxiomKind> {
        let a = ClassExpression::Atomic(iri("http://e/A"));
        let b = ClassExpression::Atomic(iri("http://e/B"));
        let p = pe("http://e/p");
        let q = pe("http://e/q");
        vec![
            AxiomKind::SubClassOf(a.clone(), b.clone()),
            AxiomKind::EquivalentClasses(vec![a.clone(), b.clone()]),
            AxiomKind::DisjointClasses(vec![a.clone(), b.clone()]),
            AxiomKind::DisjointUnion(iri("http://e/A"), vec![b.clone(), a.clone()]),
            AxiomKind::SubObjectPropertyOf(vec![p.clone()], q.clone()),
            AxiomKind::EquivalentObjectProperties(vec![p.clone(), q.clone()]),
            AxiomKind::DisjointObjectProperties(vec![p.clone(), q.clone()]),
            AxiomKind::InverseObjectProperties(p.clone(), q.clone()),
            AxiomKind::ObjectPropertyDomain(p.clone(), a.clone()),
            AxiomKind::ObjectPropertyRange(p.clone(), b.clone()),
            AxiomKind::FunctionalObjectProperty(p.clone()),
            AxiomKind::EquivalentDataProperties(vec![iri("http://e/dp1"), iri("http://e/dp2")]),
            AxiomKind::DisjointDataProperties(vec![iri("http://e/dp1"), iri("http://e/dp2")]),
            AxiomKind::DatatypeDefinition(
                iri("http://e/D"),
                DataRange::DataOneOf(vec![Literal::typed("1", "http://www.w3.org/2001/XMLSchema#integer")]),
            ),
            AxiomKind::HasKey(
                a.clone(),
                vec![p.clone(), q.clone()],
                vec![iri("http://e/dp")],
            ),
            AxiomKind::InverseFunctionalObjectProperty(p.clone()),
            AxiomKind::ReflexiveObjectProperty(p.clone()),
            AxiomKind::IrreflexiveObjectProperty(p.clone()),
            AxiomKind::SymmetricObjectProperty(p.clone()),
            AxiomKind::AsymmetricObjectProperty(p.clone()),
            AxiomKind::TransitiveObjectProperty(p.clone()),
            AxiomKind::SubDataPropertyOf(iri("http://e/dp1"), iri("http://e/dp2")),
            AxiomKind::DataPropertyDomain(iri("http://e/dp"), a.clone()),
            AxiomKind::DataPropertyRange(iri("http://e/dp"), DataRange::Datatype(iri("http://e/D"))),
            AxiomKind::FunctionalDataProperty(iri("http://e/dp")),
            AxiomKind::ClassAssertion(a.clone(), iri("http://e/i")),
            AxiomKind::ObjectPropertyAssertion(p.clone(), iri("http://e/i"), iri("http://e/j")),
            AxiomKind::NegativeObjectPropertyAssertion(
                p.clone(),
                iri("http://e/i"),
                iri("http://e/j"),
            ),
            AxiomKind::NegativeDataPropertyAssertion(
                iri("http://e/dp"),
                iri("http://e/i"),
                Literal::plain("40"),
            ),
            AxiomKind::DataPropertyAssertion(iri("http://e/dp"), iri("http://e/i"), Literal::plain("40")),
            AxiomKind::SameIndividual(vec![iri("http://e/i"), iri("http://e/j")]),
            AxiomKind::DifferentIndividuals(vec![iri("http://e/i"), iri("http://e/j")]),
            AxiomKind::AnnotationAssertion(
                iri("http://www.w3.org/2000/01/rdf-schema#comment"),
                AnnotationSubject::Iri(iri("http://e/A")),
                AnnotationValue::Literal(Literal::lang("设备", "zh")),
            ),
            AxiomKind::Declaration(Entity::Class(iri("http://e/A"))),
        ]
    }

    #[test]
    fn variant_counts_are_pinned() {
        // 改模型必须同时改文档与这两个常量（04 AC-25 的签名盘点）。
        assert_eq!(all_class_expressions().len(), CLASS_EXPRESSION_VARIANT_COUNT);
        assert_eq!(all_axiom_kinds().len(), AXIOM_KIND_COUNT);
    }

    #[test]
    fn class_expression_serde_roundtrip() {
        for expr in all_class_expressions() {
            let json = serde_json::to_string(&expr).expect("序列化");
            let back: ClassExpression = serde_json::from_str(&json).expect("反序列化");
            assert_eq!(back, expr, "类表达式往返丢信息: {json}");
        }
    }

    #[test]
    fn axiom_kind_serde_roundtrip() {
        for kind in all_axiom_kinds() {
            let json = serde_json::to_string(&kind).expect("序列化");
            let back: AxiomKind = serde_json::from_str(&json).expect("反序列化");
            assert_eq!(back, kind, "公理往返丢信息: {json}");
        }
    }

    #[test]
    fn axiom_tags_are_unique() {
        let mut tags: Vec<&str> = all_axiom_kinds().iter().map(AxiomKind::tag).collect();
        tags.sort_unstable();
        let n = tags.len();
        tags.dedup();
        assert_eq!(tags.len(), n, "tag 必须一一对应变体（排序键第一列）");
    }

    #[test]
    fn property_expression_inverse_roundtrip() {
        let inverse = PropertyExpression::ObjectInverseOf(iri("http://e/p"));
        assert!(inverse.is_inverse());
        assert_eq!(inverse.iri(), "http://e/p");
        let json = serde_json::to_string(&inverse).expect("序列化");
        assert_eq!(
            serde_json::from_str::<PropertyExpression>(&json).expect("反序列化"),
            inverse
        );
    }

    #[test]
    fn data_range_variants_roundtrip() {
        let ranges = vec![
            DataRange::Datatype(iri("http://e/D")),
            DataRange::DataIntersectionOf(vec![
                DataRange::Datatype(iri("http://e/D1")),
                DataRange::Datatype(iri("http://e/D2")),
            ]),
            DataRange::DataUnionOf(vec![DataRange::Datatype(iri("http://e/D1"))]),
            DataRange::DataComplementOf(Box::new(DataRange::Datatype(iri("http://e/D")))),
            DataRange::DataOneOf(vec![Literal::plain("a"), Literal::typed("1", "http://e/D")]),
            DataRange::DatatypeRestriction {
                datatype: iri("http://www.w3.org/2001/XMLSchema#integer"),
                restrictions: vec![FacetRestriction {
                    facet: iri("http://www.w3.org/2001/XMLSchema#minInclusive"),
                    value: Literal::typed("0", "http://www.w3.org/2001/XMLSchema#integer"),
                }],
            },
        ];
        for range in ranges {
            let json = serde_json::to_string(&range).expect("序列化");
            assert_eq!(
                serde_json::from_str::<DataRange>(&json).expect("反序列化"),
                range
            );
        }
    }

    #[test]
    fn ontology_serde_roundtrip_keeps_every_field() {
        let mut onto = Ontology::new("http://e/A");
        onto.version_iri = Some(iri("http://e/A/1.0"));
        onto.imports = vec![iri("http://e/other")];
        onto.annotations.push(Annotation::new(
            "http://www.w3.org/2000/01/rdf-schema#label",
            AnnotationValue::Literal(Literal::lang("设备", "zh")),
        ));
        onto.axioms = all_axiom_kinds().into_iter().map(Axiom::new).collect();

        let json = serde_json::to_string(&onto).expect("序列化");
        let back: Ontology = serde_json::from_str(&json).expect("反序列化");
        assert_eq!(back, onto);
        // 逐字段点名，避免"整体相等"掩盖字段顺序类的静默漂移
        assert_eq!(back.iri, "http://e/A");
        assert_eq!(back.version_iri.as_deref(), Some("http://e/A/1.0"));
        assert_eq!(back.imports, vec![iri("http://e/other")]);
        assert_eq!(back.axioms.len(), AXIOM_KIND_COUNT);
    }

    #[test]
    fn axiom_level_annotations_roundtrip() {
        let axiom = Axiom::annotated(
            AxiomKind::SubClassOf(
                ClassExpression::Atomic(iri("http://e/A")),
                ClassExpression::Atomic(iri("http://e/B")),
            ),
            vec![Annotation::new(
                "http://www.w3.org/2000/01/rdf-schema#comment",
                AnnotationValue::Literal(Literal::plain("为什么")),
            )],
        );
        let json = serde_json::to_string(&axiom).expect("序列化");
        let back: Axiom = serde_json::from_str(&json).expect("反序列化");
        assert_eq!(back, axiom);
        assert_eq!(back.annotations.len(), 1);
    }

    #[test]
    fn nested_annotation_roundtrip() {
        let mut outer = Annotation::new(
            "http://www.w3.org/2000/01/rdf-schema#comment",
            AnnotationValue::Literal(Literal::plain("外")),
        );
        outer.annotations.push(Annotation::new(
            "http://www.w3.org/2000/01/rdf-schema#seeAlso",
            AnnotationValue::Iri(iri("http://e/doc")),
        ));
        let json = serde_json::to_string(&outer).expect("序列化");
        assert_eq!(
            serde_json::from_str::<Annotation>(&json).expect("反序列化"),
            outer
        );
    }

    #[test]
    fn sort_key_is_type_then_subject_then_predicate_then_object() {
        let sub = Axiom::new(AxiomKind::SubClassOf(
            ClassExpression::Atomic(iri("http://e/A")),
            ClassExpression::Atomic(iri("http://e/B")),
        ));
        assert_eq!(
            sub.sort_key(),
            (
                "SubClassOf".to_string(),
                "http://e/A".to_string(),
                String::new(),
                "http://e/B".to_string()
            )
        );

        let assertion = Axiom::new(AxiomKind::ObjectPropertyAssertion(
            pe("http://e/p"),
            iri("http://e/i"),
            iri("http://e/j"),
        ));
        assert_eq!(
            assertion.sort_key(),
            (
                "ObjectPropertyAssertion".to_string(),
                "http://e/i".to_string(),
                "http://e/p".to_string(),
                "http://e/j".to_string()
            )
        );

        let decl = Axiom::new(AxiomKind::Declaration(Entity::Class(iri("http://e/A"))));
        assert_eq!(
            decl.sort_key(),
            (
                "Declaration".to_string(),
                "http://e/A".to_string(),
                "Class".to_string(),
                String::new()
            )
        );
    }

    #[test]
    fn sort_key_of_composite_subject_is_structural() {
        let axiom = Axiom::new(AxiomKind::SubClassOf(
            ClassExpression::ObjectSomeValuesFrom(
                pe("http://e/p"),
                Box::new(ClassExpression::Atomic(iri("http://e/A"))),
            ),
            ClassExpression::Atomic(iri("http://e/B")),
        ));
        let (tag, subject, predicate, object) = axiom.sort_key();
        assert_eq!(tag, "SubClassOf");
        assert_eq!(subject, "ObjectSomeValuesFrom(http://e/p http://e/A)");
        assert_eq!(predicate, "");
        assert_eq!(object, "http://e/B");
    }

    #[test]
    fn canonicalize_is_idempotent_and_byte_identical() {
        let mut onto = Ontology::new("http://e/A");
        onto.imports = vec![iri("http://e/z"), iri("http://e/a"), iri("http://e/z")];
        onto.axioms = all_axiom_kinds().into_iter().rev().map(Axiom::new).collect();
        onto.canonicalize();
        let first = serde_json::to_string(&onto).expect("序列化");
        onto.canonicalize();
        let second = serde_json::to_string(&onto).expect("序列化");
        assert_eq!(first, second, "两次规范化必须逐字节相同");
        assert_eq!(onto.imports, vec![iri("http://e/a"), iri("http://e/z")]);
    }

    #[test]
    fn summary_counts_each_kind_separately() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::Class(iri(
            "http://e/A",
        )))));
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::ObjectProperty(
            iri("http://e/p"),
        ))));
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::NamedIndividual(
            iri("http://e/i"),
        ))));
        onto.axioms.push(Axiom::new(AxiomKind::ClassAssertion(
            ClassExpression::Atomic(iri("http://e/A")),
            iri("http://e/i"),
        )));
        let s = onto.summary();
        assert_eq!(s.classes, 1);
        assert_eq!(s.object_properties, 1);
        assert_eq!(s.named_individuals, 1);
        assert_eq!(s.class_assertions, 1);
        assert_eq!(s.axioms, 4);
        assert_eq!(onto.declarations().len(), 3);
    }

    #[test]
    fn literal_well_formedness_and_key() {
        assert!(Literal::plain("x").is_well_formed());
        assert!(Literal::lang("x", "en").is_well_formed());
        assert!(!Literal::lang("x", "").is_well_formed());
        let both = Literal {
            lexical: "x".into(),
            datatype: Some(iri("http://e/D")),
            language: Some("en".into()),
        };
        assert!(!both.is_well_formed(), "datatype 与 language 互斥");
        assert_eq!(Literal::lang("a", "en").key(), "\"a\"@en");
        assert_eq!(Literal::typed("1", "http://e/D").key(), "\"1\"^^<http://e/D>");
    }
}
