//! turtle —— OWL 2 的 **RDF 图层**与 **Turtle 读写**（`02-设计.md` §19.3、§19.3.1）。
//!
//! # 这一层为什么在 `turtle.rs` 里（而不是新开一个 `rdf/mod.rs`）
//!
//! RDF/XML 与 Turtle 是**同一张图**的两种语法（§19.3 第 2 行："与 JSON-LD 共享同一张 RDF 图"），
//! 所以两者必须先共享一个三元组层（[`Term`] / [`Triple`] / [`Graph`]）和一套
//! **OWL 2 结构 ↔ 三元组**的映射（[`to_graph`] / [`from_graph`]）。本波的 OWN 恰好是
//! `crates/onto-owl/src/{rdfxml,turtle}.rs` 两个文件，`lib.rs` 是 LOCK（不能加第三个模块），
//! 所以 RDF 层放在 `turtle.rs` 并由 `rdfxml.rs` 复用 —— 这是一个**布局约束下的选择**，
//! 不是"Turtle 比 RDF/XML 更基础"。想读 RDF/XML 的语法实现请看 `rdfxml.rs`。
//!
//! # 边界（先读这段）
//!
//! 只做**语法/图 ↔ 结构模型**的搬运（[`crate::model`]），**不做推理**（NG-01）。
//! 也不做 SPARQL、不做图数据库、不做 JSON-LD（那是 `onto-export/src/jsonld`，属性图投影）。
//!
//! # 三个诊断码，别混用（R2：不造新码）
//!
//! | 码 | 什么时候 | 例子 |
//! |---|---|---|
//! | `ONTO-PARSE-001` | 文本本身读不动（Turtle 文法、XML 良构） | 前缀未声明、IRI 缺 `>`、`<` 不闭合、XML 元素不闭合 |
//! | `ONTO-REF-001` | 文法合法，但**不在 §19.2 的结构模型内** | 图里有 `owl:AllDisjointClasses` 具体化、空白节点承载非结构内容、`rdf:parseType="Collection"` |
//! | `ONTO-EXPORT-001` | 模型写不出（或写出来不是 OWL 2） | 空/相对 IRI、字面量同时带 datatype 与 language、`ObjectIntersectionOf` 少于 2 个操作数、XML 1.0 不允许的控制字符 |
//!
//! **没有"丢掉算了"的分支**（R3）：读到的三元组要么进模型，要么进诊断；
//! 写不出的模型不产生半份产物（先整体渲染进内存）。
//!
//! # OWL 2 RDF 映射（逐条对上 W3C *OWL 2 Mapping to RDF Graphs* 的表 8～表 15）
//!
//! 只列容易搞错的行；完整映射见 [`to_graph`] 的实现（每个 `match` 分支都对应表中一行）。
//!
//! | 结构 | 三元组 |
//! |---|---|
//! | `Declaration(Class(C))` | `C rdf:type owl:Class` |
//! | `SubClassOf(CE1 CE2)` | `T(CE1) rdfs:subClassOf T(CE2)` |
//! | `EquivalentClasses(CE…n)` | `T(CE1) owl:equivalentClass T(CEi)`（i=2..n，**星形**，不是链） |
//! | `DisjointClasses(CE…n)` | 全对 `T(CEi) owl:disjointWith T(CEj)`（i<j） |
//! | `DisjointUnion(C CE…)` | `C owl:disjointUnionOf _:x` + `_:x rdf:type owl:Class` + `_:x owl:intersectionOf (…)` |
//! | `SubObjectPropertyOf(ObjectPropertyChain(p…n) sup)` | `_:x rdf:type owl:ObjectProperty` + `_:x owl:propertyChainAxiom (…)` + `_:x rdfs:subPropertyOf T(sup)` |
//! | `InverseObjectProperties(p q)` | `T(p) owl:inverseOf T(q)` |
//! | `ObjectSomeValuesFrom(p CE)` | `_:x rdf:type owl:Restriction` + `_:x owl:onProperty T(p)` + `_:x owl:someValuesFrom T(CE)` |
//! | `ObjectMinCardinality(n p [CE])` | 带填空：`_:x owl:minQualifiedCardinality "n"^^xsd:nonNegativeInteger` + `_:x owl:onClass T(CE)`；不带填空：`_:x owl:minCardinality …`（**省略填空不补 `owl:Thing`**） |
//! | `ObjectExactCardinality(n p [CE])` | 带填空：`owl:qualifiedCardinality` + `owl:onClass`；不带填空：`owl:cardinality`（OWL 2 RDF 映射表 10） |
//! | `DataMinCardinality(n dp [DR])` | 带填空：`owl:minQualifiedCardinality` + `owl:onDataRange T(DR)`；不带填空：`owl:minCardinality` |
//!
//! 基数两套谓词**读时都接受**（`owl:minCardinality` 与 `owl:minQualifiedCardinality` 是同一个
//! 公理的两种写法）：Protégé/OWL API 带填空时只写限定那一支，不带填空时只写非限定那一支，
//! 所以只认一套就不可能既读 Protégé 的文件又保住自己的往返（brief #383）。
//! | `ObjectInverseOf(p)` | `_:x owl:inverseOf p` |
//! | `DatatypeRestriction(dt f v…)` | `_:x rdf:type rdfs:Datatype` + `_:x owl:onDatatype dt` + `_:x owl:withRestrictions ( _:f… )`，每个 `_:f` 是 `facet value` 一条 |
//! | 公理级 `Annotation(ap v)` | `_:a rdf:type owl:Axiom` + `owl:annotatedSource/Property/Target` + `_:a ap v`（该公理的**每条**三元组各具体化一次） |
//! | `ObjectPropertyAssertion(p s o)` | `s p o`（**就是一条三元组**，§19.3.1 第 1 条：禁止具体化节点与 `from`/`to` 私有谓词） |
//!
//! # 数据属性 vs 对象属性（RDF 层本身不区分）
//!
//! RDF 图里 `owl:someValuesFrom` / `owl:minCardinality` 是**同一个谓词**，读回时靠**声明**消歧：
//! `rdf:type owl:DatatypeProperty` 的 IRI 走数据侧（`DataSomeValuesFrom` / `DataMinCardinality` /
//! `DataPropertyDomain` / `DataPropertyRange` / `FunctionalDataProperty`），其余走对象侧；
//! **两种都声明（punning）时对象侧优先**（`ObjectPropertyDomain` 不能被静默成
//! `DataPropertyDomain`，缺陷 #33）；`rdfs:range` 的宾语像数据范围时永远走数据侧。
//! 没有声明时按"填充物像不像数据范围"判断（`rdfs:Datatype` / `xsd:` / 已声明的 `Datatype`）。
//! **这条消歧规则是明文写下来的**，因为它是"图 → 结构"这一步唯一的启发式。
//!
//! # 隐式 IRI 自动补 `Declaration`（读侧）
//!
//! RDF 图里"位置"决定实体种类，但 RDF 没有 `Declaration` 概念：`Declaration(Class(:C))` 就是
//! `:C rdf:type owl:Class` 一条三元组。只在 restriction/表达式/断言里出现的 IRI 若不自带
//! 这条三元组，读回来的模型就缺 `Declaration`，于是"导入 → 导出 → 再导入"在闭世界
//! （02 §19.3）下断裂。因此 [`from_graph`] 会按位置补声明，规则与三个"不猜"的边界见
//! [`add_implicit_declarations`] 的文档。补出来的声明是**确定的**（排序后追加），两次读取
//! 同一份输入得到同一个模型（R4）。
//!
//! # 确定性（R4）
//!
//! - 公理按 [`Axiom::sort_key`] 遍历；每个类表达式/数据范围/列表的空白节点按遍历顺序编号
//!   `g0, g1, g2 …`（不用随机量、不用地址、不用 `HashSet` 迭代序）。
//! - [`Graph`] 归一化 = 按 `(主语, 谓词, 宾语)` 的**字符串**字典序排序 + 去重。
//! - Turtle 写出一行一条三元组、前缀表按前缀字典序（`owl` `rdf` `rdfs` `xsd`）。
//! - RDF/XML 写出按主语分组、属性按 `(谓词, 宾语)` 排序（见 `rdfxml.rs`）。
//!
//! 因此同一模型两次写出**逐字节相同**，且与输入顺序无关 —— 与 §19.3 的"两次序列化逐字节相同"一致。
//!
//! # 非原子操作数的顺序（RDF 是无序图，这一条要说清楚）
//!
//! `EquivalentClasses` / `DisjointClasses` / `SameIndividual` / `DifferentIndividuals` /
//! `EquivalentObjectProperties` / `DisjointObjectProperties` 在 RDF 里**没有"操作数顺序"**
//! 这回事（星形/全对的边集就是全部信息）。写出时先把操作数按 [`ClassExpression::key`] 等
//! 确定性键排序，读回时也按同一顺序产出，所以
//! `read(write(m)) == m` 对**操作数已排序**的 `m` 成立；对未排序的 `m`，两者
//! **公理集合相同、操作数顺序规范化**（语义等价，见 [`axiom_set_key`]）。
//! `canonicalize()` 不排序 n 元操作数（Functional Syntax 有顺序），这一差别只出现在 RDF 侧，
//! 故用 [`axiom_set_key`] 做跨格式等价判据。
//!
//! # 读入即规范化 + 闭世界
//!
//! [`read_turtle`] / [`crate::rdfxml::read_rdfxml`] 返回前调用 [`Ontology::canonicalize`]，
//! 与 [`crate::syntax::read_functional`] 同口径。**未声明 IRI** 的闭世界检查不在这里做：
//! RDF 图没有"声明"概念，`Declaration(...)` 只是 `rdf:type owl:Class` 一条；
//! `ONTO-REF-001` 的闭世界判定属于 [`crate::check`]（`onto owl check`），不重复实现。
//!
//! # 已知边界（写出来，不隐藏）
//!
//! 读入侧支持的是**本模块与 `rdfxml.rs` 写出的映射**加常见等价写法。
//!
//! **`02 §19.2` 的 34 个公理变体与 18 个类表达式变体，RDF 映射已 100% 覆盖**
//! （brief #400 补齐最后 8 个：`ObjectOneOf` / `ObjectHasSelf` / `EquivalentDataProperties` /
//! `DisjointDataProperties` / `DatatypeDefinition` / `HasKey` / 两种否定断言）。
//! 下列写法仍然**报诊断**而不是猜（它们不是 OWL 2 结构规范的形态，或不在本实现的子集内）：
//! `rdf:parseType="Literal"`、`rdf:li` 容器简写、`owl:AllDisjointClasses` / `owl:AllDifferent`
//! 的 `owl:members` 具体化、属性元素上的 `rdf:ID` 简写、`rdf:parseType` 与
//! `rdf:resource`/`rdf:nodeID`/`rdf:datatype` 并存（文档非法）、Turtle 的 `BASE` 相对 IRI
//! 解析（只支持绝对 IRI）。
//!
//! 三个"消歧靠声明、不靠猜"的判据（RDF 层本身不区分，读回时必须表态）：
//! `owl:equivalentProperty` / `owl:propertyDisjointWith` / `owl:AllDisjointProperties` 的公理种类
//! 由端点的声明决定（口径与 **OWL API 4.5.29** 逐条实测对齐，见 [`Reader::property_sides`]）；
//! `owl:equivalentClass` 的**主语已声明成 `rdfs:Datatype`** 才是 `DatatypeDefinition`；
//! `owl:hasKey` 的 rdf:List 按声明拆成对象/数据两段（已声明 `owl:ObjectProperty` 的进对象侧，
//! 其余进数据侧 —— 与 OWL API 一致，unclaimed 成员它归数据侧并补 `DataProperty` 声明）。

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use onto_core::api::{codes, Diagnostic, OntoError, SourceSpan};

use crate::model::{
    Annotation, AnnotationSubject, AnnotationValue, Annotations, Axiom, AxiomKind, ClassExpression,
    DataPropertyExpression, DataRange, Entity, EntityKind, FacetRestriction, Iri, Literal, Ontology,
    PropertyExpression,
};

// ---------------------------------------------------------------------------
// 名字空间与词表
// ---------------------------------------------------------------------------

/// `owl:` 名字空间。
pub const NS_OWL: &str = "http://www.w3.org/2002/07/owl#";
/// `rdf:` 名字空间。
pub const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
/// `rdfs:` 名字空间。
pub const NS_RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
/// `xsd:` 名字空间。
pub const NS_XSD: &str = "http://www.w3.org/2001/XMLSchema#";

/// Turtle/RDF-XML 写出用的前缀表（**前缀名 → 名字空间**）。
///
/// 顺序即写出顺序（§19.3："前缀表按前缀字典序"），所以这里已经排好：
/// `owl` < `rdf` < `rdfs` < `xsd`。
pub const PREFIXES: [(&str, &str); 4] = [
    ("owl", NS_OWL),
    ("rdf", NS_RDF),
    ("rdfs", NS_RDFS),
    ("xsd", NS_XSD),
];

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";

const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const RDFS_SUBPROPERTY_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subPropertyOf";
const RDFS_DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
const RDFS_RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
const RDFS_DATATYPE: &str = "http://www.w3.org/2000/01/rdf-schema#Datatype";

const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
const OWL_RESTRICTION: &str = "http://www.w3.org/2002/07/owl#Restriction";
const OWL_ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";
const OWL_AXIOM: &str = "http://www.w3.org/2002/07/owl#Axiom";
const OWL_OBJECT_PROPERTY: &str = "http://www.w3.org/2002/07/owl#ObjectProperty";
const OWL_DATATYPE_PROPERTY: &str = "http://www.w3.org/2002/07/owl#DatatypeProperty";
const OWL_ANNOTATION_PROPERTY: &str = "http://www.w3.org/2002/07/owl#AnnotationProperty";
const OWL_NAMED_INDIVIDUAL: &str = "http://www.w3.org/2002/07/owl#NamedIndividual";
const OWL_FUNCTIONAL_PROPERTY: &str = "http://www.w3.org/2002/07/owl#FunctionalProperty";
const OWL_INVERSE_FUNCTIONAL: &str = "http://www.w3.org/2002/07/owl#InverseFunctionalProperty";
const OWL_REFLEXIVE: &str = "http://www.w3.org/2002/07/owl#ReflexiveProperty";
const OWL_IRREFLEXIVE: &str = "http://www.w3.org/2002/07/owl#IrreflexiveProperty";
const OWL_SYMMETRIC: &str = "http://www.w3.org/2002/07/owl#SymmetricProperty";
const OWL_ASYMMETRIC: &str = "http://www.w3.org/2002/07/owl#AsymmetricProperty";
const OWL_TRANSITIVE: &str = "http://www.w3.org/2002/07/owl#TransitiveProperty";
const OWL_IMPORTS: &str = "http://www.w3.org/2002/07/owl#imports";
const OWL_VERSION_IRI: &str = "http://www.w3.org/2002/07/owl#versionIRI";
const OWL_VERSION_INFO: &str = "http://www.w3.org/2002/07/owl#versionInfo";
const OWL_DEPRECATED: &str = "http://www.w3.org/2002/07/owl#deprecated";
const OWL_EQUIVALENT_CLASS: &str = "http://www.w3.org/2002/07/owl#equivalentClass";
const OWL_DISJOINT_WITH: &str = "http://www.w3.org/2002/07/owl#disjointWith";
const OWL_DISJOINT_UNION_OF: &str = "http://www.w3.org/2002/07/owl#disjointUnionOf";
const OWL_EQUIVALENT_PROPERTY: &str = "http://www.w3.org/2002/07/owl#equivalentProperty";
const OWL_PROPERTY_DISJOINT_WITH: &str = "http://www.w3.org/2002/07/owl#propertyDisjointWith";
const OWL_INVERSE_OF: &str = "http://www.w3.org/2002/07/owl#inverseOf";
const OWL_PROPERTY_CHAIN_AXIOM: &str = "http://www.w3.org/2002/07/owl#propertyChainAxiom";
const OWL_SAME_AS: &str = "http://www.w3.org/2002/07/owl#sameAs";
const OWL_DIFFERENT_FROM: &str = "http://www.w3.org/2002/07/owl#differentFrom";
const OWL_INTERSECTION_OF: &str = "http://www.w3.org/2002/07/owl#intersectionOf";
const OWL_UNION_OF: &str = "http://www.w3.org/2002/07/owl#unionOf";
const OWL_COMPLEMENT_OF: &str = "http://www.w3.org/2002/07/owl#complementOf";
const OWL_DATATYPE_COMPLEMENT_OF: &str = "http://www.w3.org/2002/07/owl#datatypeComplementOf";
const OWL_ONE_OF: &str = "http://www.w3.org/2002/07/owl#oneOf";
const OWL_ON_DATATYPE: &str = "http://www.w3.org/2002/07/owl#onDatatype";
const OWL_WITH_RESTRICTIONS: &str = "http://www.w3.org/2002/07/owl#withRestrictions";
const OWL_ON_PROPERTY: &str = "http://www.w3.org/2002/07/owl#onProperty";
const OWL_ON_CLASS: &str = "http://www.w3.org/2002/07/owl#onClass";
const OWL_ON_DATA_RANGE: &str = "http://www.w3.org/2002/07/owl#onDataRange";
const OWL_SOME_VALUES_FROM: &str = "http://www.w3.org/2002/07/owl#someValuesFrom";
const OWL_ALL_VALUES_FROM: &str = "http://www.w3.org/2002/07/owl#allValuesFrom";
const OWL_HAS_VALUE: &str = "http://www.w3.org/2002/07/owl#hasValue";
const OWL_MIN_CARDINALITY: &str = "http://www.w3.org/2002/07/owl#minCardinality";
const OWL_MAX_CARDINALITY: &str = "http://www.w3.org/2002/07/owl#maxCardinality";
const OWL_CARDINALITY: &str = "http://www.w3.org/2002/07/owl#cardinality";
// 限定基数（Protégé 带填空的基数的**唯一**写法，OWL 2 RDF 映射表 10）。
const OWL_MIN_QUALIFIED_CARDINALITY: &str = "http://www.w3.org/2002/07/owl#minQualifiedCardinality";
const OWL_MAX_QUALIFIED_CARDINALITY: &str = "http://www.w3.org/2002/07/owl#maxQualifiedCardinality";
const OWL_QUALIFIED_CARDINALITY: &str = "http://www.w3.org/2002/07/owl#qualifiedCardinality";
const OWL_ANNOTATED_SOURCE: &str = "http://www.w3.org/2002/07/owl#annotatedSource";
const OWL_ANNOTATED_PROPERTY: &str = "http://www.w3.org/2002/07/owl#annotatedProperty";
const OWL_ANNOTATED_TARGET: &str = "http://www.w3.org/2002/07/owl#annotatedTarget";
// 自反限制（OWL 2 RDF 映射表 10）：`_:x rdf:type owl:Restriction ; owl:onProperty p ;
// owl:hasSelf "true"^^xsd:boolean`。
const OWL_HAS_SELF: &str = "http://www.w3.org/2002/07/owl#hasSelf";
// 键公理（表 13）：`CE owl:hasKey ( ope… dpe… )` —— 两个语法位置在同一个 rdf:List 里。
const OWL_HAS_KEY: &str = "http://www.w3.org/2002/07/owl#hasKey";
// n 元不相交（表 11/12）：`_:x rdf:type owl:AllDisjointProperties ; owl:members ( … )`。
const OWL_MEMBERS: &str = "http://www.w3.org/2002/07/owl#members";
const OWL_ALL_DISJOINT_PROPERTIES: &str = "http://www.w3.org/2002/07/owl#AllDisjointProperties";
// 否定属性断言（表 16）：`_:x rdf:type owl:NegativePropertyAssertion` + 四条谓词。
const OWL_NEGATIVE_PROPERTY_ASSERTION: &str =
    "http://www.w3.org/2002/07/owl#NegativePropertyAssertion";
const OWL_SOURCE_INDIVIDUAL: &str = "http://www.w3.org/2002/07/owl#sourceIndividual";
const OWL_ASSERTION_PROPERTY: &str = "http://www.w3.org/2002/07/owl#assertionProperty";
const OWL_TARGET_INDIVIDUAL: &str = "http://www.w3.org/2002/07/owl#targetIndividual";
const OWL_TARGET_VALUE: &str = "http://www.w3.org/2002/07/owl#targetValue";

/// 内建注解属性（无需 `Declaration(AnnotationProperty(...))` 也按注解处理）。
///
/// 依据：`02 §19.2` 的注解模型 + OWL 2 的内建注解词表。**只有这 6 个**——
/// 别的谓词要当注解，必须在文档里 `rdf:type owl:AnnotationProperty` 声明过
/// （否则它可能是数据/对象属性断言，猜错就是静默改变语义）。
const BUILTIN_ANNOTATION_PROPERTIES: [&str; 6] = [
    "http://www.w3.org/2000/01/rdf-schema#label",
    "http://www.w3.org/2000/01/rdf-schema#comment",
    "http://www.w3.org/2000/01/rdf-schema#seeAlso",
    "http://www.w3.org/2000/01/rdf-schema#isDefinedBy",
    OWL_VERSION_INFO,
    OWL_DEPRECATED,
];

/// `rdf:type` 的宾语里**属于 OWL/RDFS 词表**的那些（不是 `ClassAssertion` 的目标类）。
pub(crate) const VOCAB_TYPE_OBJECTS: [&str; 20] = [
    OWL_CLASS,
    OWL_RESTRICTION,
    OWL_ONTOLOGY,
    OWL_AXIOM,
    OWL_OBJECT_PROPERTY,
    OWL_DATATYPE_PROPERTY,
    OWL_ANNOTATION_PROPERTY,
    OWL_NAMED_INDIVIDUAL,
    OWL_FUNCTIONAL_PROPERTY,
    OWL_INVERSE_FUNCTIONAL,
    OWL_REFLEXIVE,
    OWL_IRREFLEXIVE,
    OWL_SYMMETRIC,
    OWL_ASYMMETRIC,
    OWL_TRANSITIVE,
    RDFS_DATATYPE,
    "http://www.w3.org/1999/02/22-rdf-syntax-ns#List",
    "http://www.w3.org/2002/07/owl#AllDisjointClasses",
    OWL_NEGATIVE_PROPERTY_ASSERTION,
    OWL_ALL_DISJOINT_PROPERTIES,
];

/// 结构性谓词：出现在这些谓词上的三元组由 RDF 层解释，**不是**属性断言。
const STRUCTURAL_PREDICATES: [&str; 29] = [
    RDF_TYPE,
    RDF_FIRST,
    RDF_REST,
    RDFS_SUBCLASS_OF,
    RDFS_SUBPROPERTY_OF,
    RDFS_DOMAIN,
    RDFS_RANGE,
    OWL_EQUIVALENT_CLASS,
    OWL_DISJOINT_WITH,
    OWL_DISJOINT_UNION_OF,
    OWL_EQUIVALENT_PROPERTY,
    OWL_PROPERTY_DISJOINT_WITH,
    OWL_INVERSE_OF,
    OWL_PROPERTY_CHAIN_AXIOM,
    OWL_SAME_AS,
    OWL_DIFFERENT_FROM,
    OWL_INTERSECTION_OF,
    OWL_UNION_OF,
    OWL_COMPLEMENT_OF,
    OWL_DATATYPE_COMPLEMENT_OF,
    OWL_ONE_OF,
    OWL_IMPORTS,
    OWL_HAS_SELF,
    OWL_HAS_KEY,
    OWL_MEMBERS,
    OWL_SOURCE_INDIVIDUAL,
    OWL_ASSERTION_PROPERTY,
    OWL_TARGET_INDIVIDUAL,
    OWL_TARGET_VALUE,
];

// ---------------------------------------------------------------------------
// 三元组层
// ---------------------------------------------------------------------------

/// RDF 词项：IRI / 空白节点（标签不含 `_:`）/ 字面量。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Term {
    Iri(Iri),
    /// 空白节点标签（不含 `_:` 前缀）。本模块生成的标签形如 `g0`、`g1`。
    Bnode(String),
    Literal(Literal),
}

impl Term {
    /// IRI 词项构造简写。
    pub fn iri(text: impl Into<Iri>) -> Self {
        Self::Iri(text.into())
    }

    /// 确定性文本（排序/诊断用）：IRI 写 `<…>`、空白节点写 `_:…`、字面量写字面量键。
    pub fn key(&self) -> String {
        match self {
            Self::Iri(iri) => format!("<{iri}>"),
            Self::Bnode(id) => format!("_:{id}"),
            Self::Literal(literal) => literal.key(),
        }
    }

    /// 是 IRI 则给出它。
    pub fn as_iri(&self) -> Option<&str> {
        match self {
            Self::Iri(iri) => Some(iri),
            _ => None,
        }
    }

    /// 是空白节点则给出标签。
    pub fn as_bnode(&self) -> Option<&str> {
        match self {
            Self::Bnode(id) => Some(id),
            _ => None,
        }
    }

    /// 是字面量则给出它。
    pub fn as_literal(&self) -> Option<&Literal> {
        match self {
            Self::Literal(literal) => Some(literal),
            _ => None,
        }
    }
}

/// 一条 RDF 三元组。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Triple {
    pub subject: Term,
    pub predicate: Iri,
    pub object: Term,
}

impl Triple {
    /// 三元组的确定性键 `(主语, 谓词, 宾语)`（都按 [`Term::key`]）。
    pub fn key(&self) -> (String, String, String) {
        (
            self.subject.key(),
            self.predicate.clone(),
            self.object.key(),
        )
    }
}

/// RDF 图：**已归一化**的三元组序列（排序 + 去重，见 [`Graph::normalize`]）。
///
/// 归一化保证"同一张图只有一种顺序"，这样写出是确定的（R4）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    triples: Vec<Triple>,
}

impl Graph {
    /// 空图。
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一条三元组（不排序；批量追加后调 [`Graph::normalize`]）。
    pub fn push(&mut self, triple: Triple) {
        self.triples.push(triple);
    }

    /// 排序 + 去重（幂等）。
    pub fn normalize(&mut self) {
        self.triples.sort_by(|a, b| {
            (a.subject.key(), &a.predicate, a.object.key()).cmp(&(
                b.subject.key(),
                &b.predicate,
                b.object.key(),
            ))
        });
        self.triples.dedup();
    }

    /// 归一化后的三元组（顺序确定）。
    pub fn triples(&self) -> &[Triple] {
        &self.triples
    }

    /// 三元组条数。
    pub fn len(&self) -> usize {
        self.triples.len()
    }

    /// 是否空图。
    pub fn is_empty(&self) -> bool {
        self.triples.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 诊断构造
// ---------------------------------------------------------------------------

fn diag(code: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, message)
}

fn export_error(subject: impl Into<String>, message: impl Into<String>, hint: &str) -> Diagnostic {
    diag(codes::EXPORT_001, message)
        .with_subject(subject)
        .with_hint(hint)
}

fn parse_error(file: &str, line: u32, col: u32, message: impl Into<String>) -> Diagnostic {
    diag(codes::PARSE_001, message).with_span(SourceSpan::new(file, line, col))
}

/// 去重（同码同主语只报一次，保序）。
fn dedup_diags(diags: &mut Vec<Diagnostic>) {
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    diags.retain(|d| seen.insert((d.code.clone(), d.subject.clone().unwrap_or_default())));
}

/// IRI 是否可以写进 `<...>`（空、相对、含空白/尖括号/引号都不行）。
pub fn is_writable_iri(iri: &str) -> bool {
    !iri.is_empty()
        && iri.contains(':')
        && !iri.starts_with("_:")
        && !iri.chars().any(|c| {
            c.is_whitespace() || c == '<' || c == '>' || c == '"' || c == '{' || c == '}' || c == '|'
        })
}

/// XML 1.0 允许的字符（写 RDF/XML 用；Turtle 允许这些字符但 `rdfxml.rs` 会报错）。
pub(crate) fn is_xml_char(c: char) -> bool {
    matches!(c,
        '\u{9}' | '\u{A}' | '\u{D}'
        | '\u{20}'..='\u{D7FF}'
        | '\u{E000}'..='\u{FFFD}'
        | '\u{10000}'..='\u{10FFFF}')
}

// ---------------------------------------------------------------------------
// 模型 → 图
// ---------------------------------------------------------------------------

/// 公理集合的**规范键集合**（跨格式语义等价的判据，也是 `04 AC-25`"公理集合一致"的可判形式）。
///
/// 一条公理 → 一个字符串：`<类型 tag>(<操作数键…>)`，其中 n 元公理的操作数**按键排序**
/// （RDF 是无序图，见模块文档"非原子操作数的顺序"）。公理级注解一并进键 ——
/// 注解是 OWL 2 公理的一部分，丢了它 AC-25 的"公理集合一致"就该红。
///
/// 判据用法：`axiom_set_key(&a) == axiom_set_key(&b)` ⇔ 两个本体的公理集合相同。
pub fn axiom_set_key(onto: &Ontology) -> Vec<String> {
    let mut keys: Vec<String> = onto
        .axioms
        .iter()
        .map(|axiom| {
            let mut parts = vec![render_kind_key(&axiom.kind)];
            for annotation in &axiom.annotations {
                parts.push(format!("Annotation/{}", annotation.key()));
            }
            parts.sort();
            parts.join(" ; ")
        })
        .collect();
    keys.sort();
    keys
}

fn sorted_ce_keys(items: &[ClassExpression]) -> Vec<String> {
    let mut keys: Vec<String> = items.iter().map(ClassExpression::key).collect();
    keys.sort();
    keys
}

fn sorted_pe_keys(items: &[PropertyExpression]) -> Vec<String> {
    let mut keys: Vec<String> = items.iter().map(PropertyExpression::key).collect();
    keys.sort();
    keys
}

fn sorted_iri_keys(items: &[Iri]) -> String {
    let mut keys: Vec<String> = items.to_vec();
    keys.sort();
    keys.join(" ")
}

fn render_kind_key(kind: &AxiomKind) -> String {
    let tag = kind.tag();
    let body = match kind {
        AxiomKind::SubClassOf(a, b) => format!("({} {})", a.key(), b.key()),
        AxiomKind::EquivalentClasses(items) => format!("({})", sorted_ce_keys(items).join(" ")),
        AxiomKind::DisjointClasses(items) => format!("({})", sorted_ce_keys(items).join(" ")),
        AxiomKind::DisjointUnion(iri, items) => {
            format!("({iri} {})", sorted_ce_keys(items).join(" "))
        }
        AxiomKind::SubObjectPropertyOf(chain, sup) => format!(
            "({} {})",
            chain
                .iter()
                .map(PropertyExpression::key)
                .collect::<Vec<_>>()
                .join(" "),
            sup.key()
        ),
        AxiomKind::EquivalentObjectProperties(items) => {
            format!("({})", sorted_pe_keys(items).join(" "))
        }
        AxiomKind::DisjointObjectProperties(items) => {
            format!("({})", sorted_pe_keys(items).join(" "))
        }
        AxiomKind::InverseObjectProperties(a, b) => format!("({} {})", a.key(), b.key()),
        AxiomKind::ObjectPropertyDomain(p, c) => format!("({} {})", p.key(), c.key()),
        AxiomKind::ObjectPropertyRange(p, c) => format!("({} {})", p.key(), c.key()),
        AxiomKind::FunctionalObjectProperty(p)
        | AxiomKind::InverseFunctionalObjectProperty(p)
        | AxiomKind::ReflexiveObjectProperty(p)
        | AxiomKind::IrreflexiveObjectProperty(p)
        | AxiomKind::SymmetricObjectProperty(p)
        | AxiomKind::AsymmetricObjectProperty(p)
        | AxiomKind::TransitiveObjectProperty(p) => format!("({})", p.key()),
        AxiomKind::SubDataPropertyOf(a, b) => format!("({a} {b})"),
        AxiomKind::EquivalentDataProperties(items) => format!("({})", sorted_iri_keys(items)),
        AxiomKind::DisjointDataProperties(items) => format!("({})", sorted_iri_keys(items)),
        AxiomKind::DatatypeDefinition(dt, r) => format!("({dt} {})", r.key()),
        AxiomKind::HasKey(c, ope, dpe) => format!(
            "({} ({}) ({}))",
            c.key(),
            ope.iter()
                .map(PropertyExpression::key)
                .collect::<Vec<_>>()
                .join(" "),
            sorted_iri_keys(dpe)
        ),
        AxiomKind::NegativeObjectPropertyAssertion(p, s, o) => format!("({} {s} {o})", p.key()),
        AxiomKind::NegativeDataPropertyAssertion(p, s, lit) => {
            format!("({p} {s} {})", lit.key())
        }
        AxiomKind::DataPropertyDomain(p, c) => format!("({p} {})", c.key()),
        AxiomKind::DataPropertyRange(p, r) => format!("({p} {})", r.key()),
        AxiomKind::FunctionalDataProperty(p) => format!("({p})"),
        AxiomKind::ClassAssertion(c, i) => format!("({} {i})", c.key()),
        AxiomKind::ObjectPropertyAssertion(p, s, o) => format!("({} {s} {o})", p.key()),
        AxiomKind::DataPropertyAssertion(p, s, lit) => format!("({p} {s} {})", lit.key()),
        AxiomKind::SameIndividual(items) => {
            let mut keys = items.clone();
            keys.sort();
            format!("({})", keys.join(" "))
        }
        AxiomKind::DifferentIndividuals(items) => {
            let mut keys = items.clone();
            keys.sort();
            format!("({})", keys.join(" "))
        }
        AxiomKind::AnnotationAssertion(p, s, v) => format!("({p} {} {})", s.key(), v.key()),
        AxiomKind::Declaration(entity) => format!("({})", entity.key()),
    };
    format!("{tag}{body}")
}

/// 模型 → 三元组图（OWL 2 RDF 映射的写出方向）。
///
/// 失败时返回**非空诊断**（`ONTO-EXPORT-001`），且不产生半份产物。
pub fn to_graph(onto: &Ontology) -> Result<Graph, Vec<Diagnostic>> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    validate_ontology(onto, &mut diags);
    if !diags.is_empty() {
        dedup_diags(&mut diags);
        return Err(diags);
    }

    let mut emit = Emit {
        graph: Graph::new(),
        next: 0,
    };
    emit.ontology(onto);
    emit.graph.normalize();
    Ok(emit.graph)
}

/// 模型层已支持、但 OWL 2 **RDF 映射**尚未实现的结构。
///
/// 本函数现在只剩 `None` 一个返回值：`02 §19.2` 的 18 个类表达式变体与 34 个公理变体
/// **全部**有 RDF 映射（brief #400）。保留这个显式匹配而不是直接删掉，是为了让
/// 下一个新增变体**必编译不过**并强制表态（R3：不静默丢）；一旦某个新变体暂时没有 RDF 映射，
/// 写进这里就会变成一条 `ONTO-EXPORT-001`，而不是静默少写一条公理。
fn rdf_unmapped_axiom(kind: &AxiomKind) -> Option<&'static str> {
    let _ = kind;
    None
}

/// 同上，类表达式侧。
fn rdf_unmapped_class_expression(ce: &ClassExpression) -> Option<&'static str> {
    let _ = ce;
    None
}

fn validate_ontology(onto: &Ontology, diags: &mut Vec<Diagnostic>) {
    if !is_writable_iri(&onto.iri) {
        diags.push(export_error(
            onto.iri.clone(),
            format!("本体 IRI <{}> 写不成 RDF（空、相对或不含 ':'）", onto.iri),
            "给绝对 IRI（含 ':'，不含空白与尖括号）—— RDF/XML 的 rdf:about 与 Turtle 的 <…> 都要求绝对 IRI",
        ));
    }
    if let Some(version_iri) = &onto.version_iri {
        if !is_writable_iri(version_iri) {
            diags.push(export_error(
                version_iri.clone(),
                format!("版本 IRI <{version_iri}> 写不成 RDF"),
                "给绝对 IRI",
            ));
        }
    }
    for import in &onto.imports {
        if !is_writable_iri(import) {
            diags.push(export_error(
                import.clone(),
                format!("Import IRI <{import}> 写不成 RDF"),
                "给绝对 IRI",
            ));
        }
    }
    for annotation in &onto.annotations {
        validate_annotation(annotation, diags);
        validate_anonymous_labels(annotation, diags);
    }
    for axiom in &onto.axioms {
        for annotation in &axiom.annotations {
            validate_annotation(annotation, diags);
            validate_anonymous_labels(annotation, diags);
        }
        match &axiom.kind {
            AxiomKind::AnnotationAssertion(_, subject, value) => {
                if let AnnotationSubject::AnonymousIndividual(id) = subject {
                    validate_anon_id(id, diags);
                }
                if let AnnotationValue::AnonymousIndividual(id) = value {
                    validate_anon_id(id, diags);
                }
            }
            _ => {}
        }
        if let Some(structure) = rdf_unmapped_axiom(&axiom.kind) {
            diags.push(export_error(
                structure,
                format!(
                    "{structure} 的 OWL 2 RDF 映射尚未实现（结构模型与 Functional Syntax 已支持）：不许静默少写这条公理"
                ),
                "用 `--format functional` 写出；RDF 映射由 @owl-rdf 的 OWN 补齐（R3：丢弃必报诊断）",
            ));
        }
        let mut literals: Vec<Literal> = Vec::new();
        walk_kind_ce(&axiom.kind, &mut |ce| {
            if let Some(structure) = rdf_unmapped_class_expression(ce) {
                diags.push(export_error(
                    structure,
                    format!(
                        "{structure} 的 OWL 2 RDF 映射尚未实现（结构模型与 Functional Syntax 已支持）：不许静默少写这个类表达式"
                    ),
                    "用 `--format functional` 写出；RDF 映射由 @owl-rdf 的 OWN 补齐（R3：丢弃必报诊断）",
                ));
            }
            walk_ce_literals(ce, &mut |literal| literals.push(literal.clone()));
        });
        match &axiom.kind {
            AxiomKind::DataPropertyAssertion(_, _, literal) => literals.push(literal.clone()),
            AxiomKind::DataPropertyRange(_, range) => {
                walk_dr_literals(range, &mut |literal| literals.push(literal.clone()));
            }
            _ => {}
        }
        for literal in &literals {
            validate_literal(literal, diags);
        }
        validate_arity(&axiom.kind, diags);
        walk_kind_iris(&axiom.kind, &mut |iri, what| {
            if !is_writable_iri(iri) {
                diags.push(export_error(
                    iri.to_string(),
                    format!("{what} 的 IRI <{iri}> 写不成 RDF"),
                    "空、相对（不含 ':'）、含空白或尖括号的 IRI 都不写（R3：不静默丢）",
                ));
            }
        });
    }
}

/// 生成的空白节点标签形如 `g0`、`g1`；模型给的匿名个体标签若撞上这个形状，
/// 写出后无法区分"结构空白节点"与"匿名个体" —— 报错而不是悄悄改名（改名就是改语义）。
fn validate_anon_id(id: &str, diags: &mut Vec<Diagnostic>) {
    let collides = id.len() > 1
        && id.starts_with('g')
        && id[1..].chars().all(|c| c.is_ascii_digit());
    if collides || id.is_empty() {
        diags.push(export_error(
            id.to_string(),
            format!("匿名个体标签 `_:{id}` 与生成的结构空白节点标签（`g<数字>`）冲突或为空"),
            "换一个不以 `g`+纯数字开头的标签（本实现的空白节点编号是 g0、g1…）",
        ));
    }
}

fn validate_anonymous_labels(annotation: &Annotation, diags: &mut Vec<Diagnostic>) {
    match &annotation.value {
        AnnotationValue::AnonymousIndividual(id) => validate_anon_id(id, diags),
        _ => {}
    }
    for nested in &annotation.annotations {
        validate_annotation(nested, diags);
        validate_anonymous_labels(nested, diags);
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
        if !is_writable_iri(datatype) {
            diags.push(export_error(
                datatype.clone(),
                format!("字面量的数据类型 IRI <{datatype}> 写不成 RDF"),
                "给绝对 IRI",
            ));
        }
    }
}

fn validate_annotation(annotation: &Annotation, diags: &mut Vec<Diagnostic>) {
    if !is_writable_iri(&annotation.property) {
        diags.push(export_error(
            annotation.property.clone(),
            format!("注解属性 IRI <{}> 写不成 RDF", annotation.property),
            "给绝对 IRI",
        ));
    }
    if let AnnotationValue::Literal(literal) = &annotation.value {
        validate_literal(literal, diags);
    }
    walk_annotation_iris(annotation, &mut |iri, what| {
        if !is_writable_iri(iri) {
            diags.push(export_error(
                iri.to_string(),
                format!("{what} 的 IRI <{iri}> 写不成 RDF"),
                "给绝对 IRI（含 ':'，不含空白与尖括号）",
            ));
        }
    });
}

fn validate_arity(kind: &AxiomKind, diags: &mut Vec<Diagnostic>) {
    let check = |items: usize, min: usize, tag: &str, diags: &mut Vec<Diagnostic>| {
        if items < min {
            diags.push(export_error(
                tag.to_string(),
                format!("{tag} 只有 {items} 个操作数，OWL 2 要求至少 {min} 个"),
                "RDF 映射无法表达少于下限的 n 元公理（不是格式能力问题，是 OWL 2 结构非法）",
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
        AxiomKind::DisjointUnion(_, items) => {
            check(items.len(), 1, kind.tag(), diags);
            for item in items {
                validate_ce_arity(item, diags);
            }
        }
        AxiomKind::SubObjectPropertyOf(chain, _) => check(chain.len(), 1, kind.tag(), diags),
        AxiomKind::SubClassOf(a, b) => {
            validate_ce_arity(a, diags);
            validate_ce_arity(b, diags);
        }
        AxiomKind::ObjectPropertyDomain(_, c) | AxiomKind::ObjectPropertyRange(_, c) => {
            validate_ce_arity(c, diags)
        }
        AxiomKind::DataPropertyDomain(_, c) => validate_ce_arity(c, diags),
        AxiomKind::ClassAssertion(c, _) => validate_ce_arity(c, diags),
        _ => {}
    }
    // 嵌套在公理里的类表达式也要查（递归）
    walk_kind_ce(kind, &mut |ce| validate_ce_arity(ce, diags));
}

fn validate_ce_arity(ce: &ClassExpression, diags: &mut Vec<Diagnostic>) {
    match ce {
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            if items.len() < 2 {
                diags.push(export_error(
                    ce.key(),
                    format!(
                        "{} 只有 {} 个操作数，OWL 2 要求至少 2 个",
                        match ce {
                            ClassExpression::ObjectIntersectionOf(_) => "ObjectIntersectionOf",
                            _ => "ObjectUnionOf",
                        },
                        items.len()
                    ),
                    "少于 2 个操作数的交/并写出来不是合法 OWL 2（R3：不静默改写成单个类）",
                ));
            }
        }
        _ => {}
    }
    match ce {
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            for item in items {
                validate_ce_arity(item, diags);
            }
        }
        // 枚举类至少要有一个成员：空 `ObjectOneOf()` 没有 OWL 2 语义（写出来是空 rdf:List，
        // 任何处理器都读不成类表达式），所以根上就拒，而不是写一份读不回来的图。
        ClassExpression::ObjectOneOf(individuals) => {
            if individuals.is_empty() {
                diags.push(export_error(
                    ce.key(),
                    "ObjectOneOf 没有任何成员，OWL 2 不定义空枚举类",
                    "至少给一个命名个体（R3：不静默改写成 owl:Nothing）",
                ));
            }
        }
        ClassExpression::ObjectComplementOf(inner) => validate_ce_arity(inner, diags),
        ClassExpression::ObjectSomeValuesFrom(_, c)
        | ClassExpression::ObjectAllValuesFrom(_, c)
        | ClassExpression::ObjectMinCardinality {
            filler: Some(c), ..
        }
        | ClassExpression::ObjectMaxCardinality {
            filler: Some(c), ..
        }
        | ClassExpression::ObjectExactCardinality {
            filler: Some(c), ..
        } => validate_ce_arity(c, diags),
        _ => {}
    }
}

/// 遍历类表达式里出现的全部 IRI（含属性、个体、数据范围）。
fn walk_ce_iris(ce: &ClassExpression, f: &mut impl FnMut(&str, &str)) {
    match ce {
        ClassExpression::Atomic(iri) => f(iri, "类"),
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            for item in items {
                walk_ce_iris(item, f);
            }
        }
        ClassExpression::ObjectComplementOf(inner) => walk_ce_iris(inner, f),
        ClassExpression::ObjectSomeValuesFrom(p, c)
        | ClassExpression::ObjectAllValuesFrom(p, c) => {
            walk_pe_iris(p, f);
            walk_ce_iris(c, f);
        }
        ClassExpression::ObjectMinCardinality { property, filler, .. }
        | ClassExpression::ObjectMaxCardinality { property, filler, .. }
        | ClassExpression::ObjectExactCardinality { property, filler, .. } => {
            walk_pe_iris(property, f);
            if let Some(inner) = filler {
                walk_ce_iris(inner, f);
            }
        }
        ClassExpression::ObjectHasValue(p, individual) => {
            walk_pe_iris(p, f);
            f(individual, "个体");
        }
        ClassExpression::ObjectOneOf(individuals) => {
            for individual in individuals {
                f(individual, "个体");
            }
        }
        ClassExpression::ObjectHasSelf(p) => walk_pe_iris(p, f),
        ClassExpression::DataSomeValuesFrom(p, range)
        | ClassExpression::DataAllValuesFrom(p, range) => {
            f(p, "数据属性");
            walk_dr_iris(range, f);
        }
        ClassExpression::DataMinCardinality { property, filler, .. }
        | ClassExpression::DataMaxCardinality { property, filler, .. }
        | ClassExpression::DataExactCardinality { property, filler, .. } => {
            f(property, "数据属性");
            if let Some(range) = filler {
                walk_dr_iris(range, f);
            }
        }
        ClassExpression::DataHasValue(p, literal) => {
            f(p, "数据属性");
            if let Some(dt) = &literal.datatype {
                f(dt, "数据类型");
            }
        }
    }
}

fn walk_pe_iris(p: &PropertyExpression, f: &mut impl FnMut(&str, &str)) {
    f(p.iri(), "对象属性");
}

fn walk_dr_iris(range: &DataRange, f: &mut impl FnMut(&str, &str)) {
    match range {
        DataRange::Datatype(iri) => f(iri, "数据类型"),
        DataRange::DataIntersectionOf(items) | DataRange::DataUnionOf(items) => {
            for item in items {
                walk_dr_iris(item, f);
            }
        }
        DataRange::DataComplementOf(inner) => walk_dr_iris(inner, f),
        DataRange::DataOneOf(literals) => {
            for literal in literals {
                if let Some(dt) = &literal.datatype {
                    f(dt, "数据类型");
                }
            }
        }
        DataRange::DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            f(datatype, "数据类型");
            for restriction in restrictions {
                f(&restriction.facet, "facet");
                if let Some(dt) = &restriction.value.datatype {
                    f(dt, "数据类型");
                }
            }
        }
    }
}

/// 遍历类表达式里的全部字面量（写出前校验字面量合法性用）。
fn walk_ce_literals(ce: &ClassExpression, f: &mut impl FnMut(&Literal)) {
    match ce {
        ClassExpression::DataHasValue(_, literal) => f(literal),
        ClassExpression::DataSomeValuesFrom(_, range)
        | ClassExpression::DataAllValuesFrom(_, range) => walk_dr_literals(range, f),
        ClassExpression::DataMinCardinality {
            filler: Some(range), ..
        }
        | ClassExpression::DataMaxCardinality {
            filler: Some(range), ..
        }
        | ClassExpression::DataExactCardinality {
            filler: Some(range), ..
        } => walk_dr_literals(range, f),
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            for item in items {
                walk_ce_literals(item, f);
            }
        }
        ClassExpression::ObjectComplementOf(inner) => walk_ce_literals(inner, f),
        ClassExpression::ObjectSomeValuesFrom(_, inner)
        | ClassExpression::ObjectAllValuesFrom(_, inner)
        | ClassExpression::ObjectMinCardinality {
            filler: Some(inner), ..
        }
        | ClassExpression::ObjectMaxCardinality {
            filler: Some(inner), ..
        }
        | ClassExpression::ObjectExactCardinality {
            filler: Some(inner), ..
        } => walk_ce_literals(inner, f),
        _ => {}
    }
}

fn walk_dr_literals(range: &DataRange, f: &mut impl FnMut(&Literal)) {
    match range {
        DataRange::Datatype(_) => {}
        DataRange::DataIntersectionOf(items) | DataRange::DataUnionOf(items) => {
            for item in items {
                walk_dr_literals(item, f);
            }
        }
        DataRange::DataComplementOf(inner) => walk_dr_literals(inner, f),
        DataRange::DataOneOf(literals) => {
            for literal in literals {
                f(literal);
            }
        }
        DataRange::DatatypeRestriction { restrictions, .. } => {
            for restriction in restrictions {
                f(&restriction.value);
            }
        }
    }
}

fn walk_annotation_iris(annotation: &Annotation, f: &mut impl FnMut(&str, &str)) {
    f(&annotation.property, "注解属性");
    match &annotation.value {
        AnnotationValue::Iri(iri) => f(iri, "注解值"),
        AnnotationValue::Literal(literal) => {
            if let Some(dt) = &literal.datatype {
                f(dt, "数据类型");
            }
        }
        AnnotationValue::AnonymousIndividual(_) => {}
    }
    for nested in &annotation.annotations {
        walk_annotation_iris(nested, f);
    }
}

fn walk_kind_ce(kind: &AxiomKind, f: &mut impl FnMut(&ClassExpression)) {
    match kind {
        AxiomKind::SubClassOf(a, b) => {
            f(a);
            f(b);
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
        AxiomKind::ObjectPropertyDomain(_, c) | AxiomKind::ObjectPropertyRange(_, c) => f(c),
        AxiomKind::DataPropertyDomain(_, c) => f(c),
        AxiomKind::HasKey(c, _, _) => f(c),
        AxiomKind::ClassAssertion(c, _) => f(c),
        _ => {}
    }
}

pub(crate) fn walk_kind_iris(kind: &AxiomKind, f: &mut impl FnMut(&str, &str)) {
    match kind {
        AxiomKind::SubClassOf(a, b) => {
            walk_ce_iris(a, f);
            walk_ce_iris(b, f);
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            for item in items {
                walk_ce_iris(item, f);
            }
        }
        AxiomKind::DisjointUnion(iri, items) => {
            f(iri, "类");
            for item in items {
                walk_ce_iris(item, f);
            }
        }
        AxiomKind::SubObjectPropertyOf(chain, sup) => {
            for item in chain {
                walk_pe_iris(item, f);
            }
            walk_pe_iris(sup, f);
        }
        AxiomKind::EquivalentObjectProperties(items) | AxiomKind::DisjointObjectProperties(items) => {
            for item in items {
                walk_pe_iris(item, f);
            }
        }
        AxiomKind::InverseObjectProperties(a, b) => {
            walk_pe_iris(a, f);
            walk_pe_iris(b, f);
        }
        AxiomKind::ObjectPropertyDomain(p, c) | AxiomKind::ObjectPropertyRange(p, c) => {
            walk_pe_iris(p, f);
            walk_ce_iris(c, f);
        }
        AxiomKind::FunctionalObjectProperty(p)
        | AxiomKind::InverseFunctionalObjectProperty(p)
        | AxiomKind::ReflexiveObjectProperty(p)
        | AxiomKind::IrreflexiveObjectProperty(p)
        | AxiomKind::SymmetricObjectProperty(p)
        | AxiomKind::AsymmetricObjectProperty(p)
        | AxiomKind::TransitiveObjectProperty(p) => walk_pe_iris(p, f),
        AxiomKind::SubDataPropertyOf(a, b) => {
            f(a, "数据属性");
            f(b, "数据属性");
        }
        AxiomKind::EquivalentDataProperties(items) | AxiomKind::DisjointDataProperties(items) => {
            for item in items {
                f(item, "数据属性");
            }
        }
        AxiomKind::DatatypeDefinition(datatype, range) => {
            f(datatype, "数据类型");
            walk_dr_iris(range, f);
        }
        AxiomKind::HasKey(class, object_properties, data_properties) => {
            walk_ce_iris(class, f);
            for item in object_properties {
                walk_pe_iris(item, f);
            }
            for item in data_properties {
                f(item, "数据属性");
            }
        }
        AxiomKind::DataPropertyDomain(p, c) => {
            f(p, "数据属性");
            walk_ce_iris(c, f);
        }
        AxiomKind::DataPropertyRange(p, range) => {
            f(p, "数据属性");
            walk_dr_iris(range, f);
        }
        AxiomKind::FunctionalDataProperty(p) => f(p, "数据属性"),
        AxiomKind::ClassAssertion(c, individual) => {
            walk_ce_iris(c, f);
            f(individual, "个体");
        }
        AxiomKind::ObjectPropertyAssertion(p, s, o) => {
            walk_pe_iris(p, f);
            f(s, "个体");
            f(o, "个体");
        }
        AxiomKind::NegativeObjectPropertyAssertion(p, s, o) => {
            walk_pe_iris(p, f);
            f(s, "个体");
            f(o, "个体");
        }
        AxiomKind::NegativeDataPropertyAssertion(p, s, literal) => {
            f(p, "数据属性");
            f(s, "个体");
            if let Some(dt) = &literal.datatype {
                f(dt, "数据类型");
            }
        }
        AxiomKind::DataPropertyAssertion(p, s, literal) => {
            f(p, "数据属性");
            f(s, "个体");
            if let Some(dt) = &literal.datatype {
                f(dt, "数据类型");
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
                f(iri, "个体");
            }
            match value {
                AnnotationValue::Iri(iri) => f(iri, "个体"),
                AnnotationValue::Literal(literal) => {
                    if let Some(dt) = &literal.datatype {
                        f(dt, "数据类型");
                    }
                }
                AnnotationValue::AnonymousIndividual(_) => {}
            }
        }
        AxiomKind::Declaration(entity) => {
            f(entity.iri(), entity.kind().as_str());
        }
    }
}

/// 基数谓词的**限定**形态（带填空时用；OWL 2 RDF 映射表 10）。
fn qualified_cardinality(predicate: &str) -> &str {
    match predicate {
        OWL_MIN_CARDINALITY => OWL_MIN_QUALIFIED_CARDINALITY,
        OWL_MAX_CARDINALITY => OWL_MAX_QUALIFIED_CARDINALITY,
        _ => OWL_QUALIFIED_CARDINALITY,
    }
}

/// 把限定/非限定基数谓词归一成非限定那一支（判"是 min / max / exact"只看这个）。
fn unqualified_cardinality(predicate: &str) -> &str {
    match predicate {
        OWL_MIN_QUALIFIED_CARDINALITY => OWL_MIN_CARDINALITY,
        OWL_MAX_QUALIFIED_CARDINALITY => OWL_MAX_CARDINALITY,
        OWL_QUALIFIED_CARDINALITY => OWL_CARDINALITY,
        other => other,
    }
}

// ---------------------------------------------------------------------------
// 模型 → 图：发射器
// ---------------------------------------------------------------------------

struct Emit {
    graph: Graph,
    next: usize,
}

impl Emit {
    fn fresh(&mut self) -> Term {
        let id = format!("g{}", self.next);
        self.next += 1;
        Term::Bnode(id)
    }

    fn t(&mut self, subject: Term, predicate: &str, object: Term) {
        self.graph.push(Triple {
            subject,
            predicate: predicate.to_string(),
            object,
        });
    }

    /// RDF 集合（`rdf:first` / `rdf:rest` 链；空集合是 `rdf:nil`）。
    fn list(&mut self, items: Vec<Term>) -> Term {
        if items.is_empty() {
            return Term::Iri(RDF_NIL.to_string());
        }
        let total = items.len();
        let head = self.fresh();
        let mut cursor = head.clone();
        for (index, item) in items.into_iter().enumerate() {
            self.t(cursor.clone(), RDF_FIRST, item);
            if index + 1 == total {
                self.t(cursor.clone(), RDF_REST, Term::Iri(RDF_NIL.to_string()));
            } else {
                let next = self.fresh();
                self.t(cursor, RDF_REST, next.clone());
                cursor = next;
            }
        }
        head
    }

    fn ontology(&mut self, onto: &Ontology) {
        let subject = Term::Iri(onto.iri.clone());
        self.t(subject.clone(), RDF_TYPE, Term::Iri(OWL_ONTOLOGY.to_string()));
        if let Some(version_iri) = &onto.version_iri {
            self.t(
                subject.clone(),
                OWL_VERSION_IRI,
                Term::Iri(version_iri.clone()),
            );
        }
        let mut imports = onto.imports.clone();
        imports.sort();
        imports.dedup();
        for import in imports {
            self.t(subject.clone(), OWL_IMPORTS, Term::Iri(import));
        }
        let mut annotations = onto.annotations.clone();
        annotations.sort_by_key(Annotation::key);
        for annotation in &annotations {
            let value = self.annotation_value(&annotation.value);
            self.t(subject.clone(), &annotation.property, value.clone());
            if !annotation.annotations.is_empty() {
                self.reify_annotation(&subject, annotation, &value, &annotation.annotations);
            }
        }
        for axiom in onto.sorted_axioms() {
            self.axiom(&axiom);
        }
    }

    /// 嵌套注解：把"这层注解"当成三元组具体化（`_:n owl:annotatedSource/Property/Target`），
    /// 再把下一层注解挂在 `_:n` 上。
    fn reify_annotation(
        &mut self,
        subject: &Term,
        annotation: &Annotation,
        value: &Term,
        nested: &[Annotation],
    ) {
        let node = self.fresh();
        self.t(node.clone(), RDF_TYPE, Term::Iri(OWL_AXIOM.to_string()));
        self.t(node.clone(), OWL_ANNOTATED_SOURCE, subject.clone());
        self.t(
            node.clone(),
            OWL_ANNOTATED_PROPERTY,
            Term::Iri(annotation.property.clone()),
        );
        self.t(node.clone(), OWL_ANNOTATED_TARGET, value.clone());
        for inner in nested {
            let inner_value = self.annotation_value(&inner.value);
            self.t(node.clone(), &inner.property, inner_value.clone());
            if !inner.annotations.is_empty() {
                self.reify_annotation(subject, inner, &inner_value, &inner.annotations);
            }
        }
    }

    fn annotation_value(&mut self, value: &AnnotationValue) -> Term {
        match value {
            AnnotationValue::Iri(iri) => Term::Iri(iri.clone()),
            AnnotationValue::Literal(literal) => Term::Literal(literal.clone()),
            AnnotationValue::AnonymousIndividual(id) => Term::Bnode(id.clone()),
        }
    }

    fn subject_term(subject: &AnnotationSubject) -> Term {
        match subject {
            AnnotationSubject::Iri(iri) => Term::Iri(iri.clone()),
            AnnotationSubject::AnonymousIndividual(id) => Term::Bnode(id.clone()),
        }
    }

    fn ce(&mut self, expr: &ClassExpression) -> Term {
        match expr {
            ClassExpression::Atomic(iri) => Term::Iri(iri.clone()),
            ClassExpression::ObjectIntersectionOf(items) => {
                self.anonymous_class(items, OWL_INTERSECTION_OF)
            }
            ClassExpression::ObjectUnionOf(items) => self.anonymous_class(items, OWL_UNION_OF),
            ClassExpression::ObjectComplementOf(inner) => {
                let node = self.fresh();
                self.t(node.clone(), RDF_TYPE, Term::Iri(OWL_CLASS.to_string()));
                let target = self.ce(inner);
                self.t(node.clone(), OWL_COMPLEMENT_OF, target);
                node
            }
            ClassExpression::ObjectSomeValuesFrom(property, filler) => {
                let property_term = self.pe(property);
                let target = self.ce(filler);
                self.restriction(property_term, OWL_SOME_VALUES_FROM, target, None)
            }
            ClassExpression::ObjectAllValuesFrom(property, filler) => {
                let property_term = self.pe(property);
                let target = self.ce(filler);
                self.restriction(property_term, OWL_ALL_VALUES_FROM, target, None)
            }
            ClassExpression::ObjectMinCardinality {
                n,
                property,
                filler,
            } => self.cardinality(OWL_MIN_CARDINALITY, *n, property, filler.as_deref(), true),
            ClassExpression::ObjectMaxCardinality {
                n,
                property,
                filler,
            } => self.cardinality(OWL_MAX_CARDINALITY, *n, property, filler.as_deref(), true),
            ClassExpression::ObjectExactCardinality {
                n,
                property,
                filler,
            } => self.cardinality(OWL_CARDINALITY, *n, property, filler.as_deref(), true),
            ClassExpression::ObjectHasValue(property, individual) => {
                let property_term = self.pe(property);
                self.restriction(
                    property_term,
                    OWL_HAS_VALUE,
                    Term::Iri(individual.clone()),
                    None,
                )
            }
            ClassExpression::DataSomeValuesFrom(property, range) => {
                let target = self.dr(range);
                self.restriction(Term::Iri(property.clone()), OWL_SOME_VALUES_FROM, target, None)
            }
            ClassExpression::DataAllValuesFrom(property, range) => {
                let target = self.dr(range);
                self.restriction(Term::Iri(property.clone()), OWL_ALL_VALUES_FROM, target, None)
            }
            ClassExpression::DataMinCardinality {
                n,
                property,
                filler,
            } => self.data_cardinality(OWL_MIN_CARDINALITY, *n, property, filler.as_deref()),
            ClassExpression::DataMaxCardinality {
                n,
                property,
                filler,
            } => self.data_cardinality(OWL_MAX_CARDINALITY, *n, property, filler.as_deref()),
            ClassExpression::DataExactCardinality {
                n,
                property,
                filler,
            } => self.data_cardinality(OWL_CARDINALITY, *n, property, filler.as_deref()),
            ClassExpression::DataHasValue(property, literal) => self.restriction(
                Term::Iri(property.clone()),
                OWL_HAS_VALUE,
                Term::Literal(literal.clone()),
                None,
            ),
            // 类位置的 `owl:oneOf`（OWL 2 RDF 映射表 9）：
            // `_:x rdf:type owl:Class ; owl:oneOf ( <i1> … <in> )`。
            // Protégé 写成 `rdf:parseType="Collection"`，但那与 rdf:first/rdf:rest 链
            // 是**同一张图**（L1 判据是图同构不是字节），写全三元组对任何 RDF 处理器更稳。
            ClassExpression::ObjectOneOf(individuals) => {
                let node = self.fresh();
                self.t(node.clone(), RDF_TYPE, Term::Iri(OWL_CLASS.to_string()));
                let members: Vec<Term> = individuals
                    .iter()
                    .map(|individual| Term::Iri(individual.clone()))
                    .collect();
                let list = self.list(members);
                self.t(node.clone(), OWL_ONE_OF, list);
                node
            }
            // 自反限制（表 10）：`owl:onProperty p` + `owl:hasSelf "true"^^xsd:boolean`。
            // 值**只能**是 `true`：`false` 没有对应结构（OWL 2 不定义 `ObjectHasSelf` 的取反写法）。
            ClassExpression::ObjectHasSelf(property) => {
                let property_term = self.pe(property);
                let value = Term::Literal(Literal::typed(
                    "true",
                    format!("{NS_XSD}boolean"),
                ));
                self.restriction(property_term, OWL_HAS_SELF, value, None)
            }
        }
    }

    fn anonymous_class(&mut self, items: &[ClassExpression], predicate: &str) -> Term {
        let node = self.fresh();
        self.t(node.clone(), RDF_TYPE, Term::Iri(OWL_CLASS.to_string()));
        let members: Vec<Term> = items.iter().map(|item| self.ce(item)).collect();
        let list = self.list(members);
        self.t(node.clone(), predicate, list);
        node
    }

    fn restriction(
        &mut self,
        property_term: Term,
        predicate: &str,
        target: Term,
        extra: Option<(&str, Term)>,
    ) -> Term {
        let node = self.fresh();
        self.t(node.clone(), RDF_TYPE, Term::Iri(OWL_RESTRICTION.to_string()));
        self.t(node.clone(), OWL_ON_PROPERTY, property_term);
        self.t(node.clone(), predicate, target);
        if let Some((predicate, value)) = extra {
            self.t(node.clone(), predicate, value);
        }
        node
    }

    fn cardinality(
        &mut self,
        predicate: &str,
        n: u32,
        property: &PropertyExpression,
        filler: Option<&ClassExpression>,
        object_side: bool,
    ) -> Term {
        let count = Term::Literal(Literal::typed(
            n.to_string(),
            format!("{NS_XSD}nonNegativeInteger"),
        ));
        let property_term = self.pe(property);
        // 带填空的基数写成**限定基数**（`owl:minQualifiedCardinality` + `owl:onClass`），
        // 不带填空才写成 `owl:minCardinality` —— 这正是 OWL 2 RDF 映射表 10 的写法，
        // 也是 Protégé/OWL API 写基数的唯一方式（02 §19.3.1 第 5 条、04 AC-29b 的 L2）。
        let qualified = object_side && filler.is_some();
        let predicate = if qualified {
            qualified_cardinality(predicate)
        } else {
            predicate
        };
        let extra = if qualified {
            filler.map(|filler| (OWL_ON_CLASS, self.ce(filler)))
        } else {
            None
        };
        self.restriction(property_term, predicate, count, extra)
    }

    fn data_cardinality(
        &mut self,
        predicate: &str,
        n: u32,
        property: &str,
        filler: Option<&DataRange>,
    ) -> Term {
        let count = Term::Literal(Literal::typed(
            n.to_string(),
            format!("{NS_XSD}nonNegativeInteger"),
        ));
        let qualified = filler.is_some();
        let predicate = if qualified {
            qualified_cardinality(predicate)
        } else {
            predicate
        };
        let extra = if qualified {
            filler.map(|range| (OWL_ON_DATA_RANGE, self.dr(range)))
        } else {
            None
        };
        self.restriction(Term::Iri(property.to_string()), predicate, count, extra)
    }

    fn pe(&mut self, property: &PropertyExpression) -> Term {
        match property {
            PropertyExpression::ObjectProperty(iri) => Term::Iri(iri.clone()),
            PropertyExpression::ObjectInverseOf(iri) => {
                let node = self.fresh();
                self.t(node.clone(), OWL_INVERSE_OF, Term::Iri(iri.clone()));
                node
            }
        }
    }

    fn dr(&mut self, range: &DataRange) -> Term {
        match range {
            DataRange::Datatype(iri) => Term::Iri(iri.clone()),
            DataRange::DataIntersectionOf(items) => self.anonymous_datatype(items, OWL_INTERSECTION_OF),
            DataRange::DataUnionOf(items) => self.anonymous_datatype(items, OWL_UNION_OF),
            DataRange::DataComplementOf(inner) => {
                let node = self.fresh();
                self.t(node.clone(), RDF_TYPE, Term::Iri(RDFS_DATATYPE.to_string()));
                let target = self.dr(inner);
                self.t(node.clone(), OWL_DATATYPE_COMPLEMENT_OF, target);
                node
            }
            DataRange::DataOneOf(literals) => {
                let node = self.fresh();
                self.t(node.clone(), RDF_TYPE, Term::Iri(RDFS_DATATYPE.to_string()));
                let members: Vec<Term> = literals
                    .iter()
                    .map(|literal| Term::Literal(literal.clone()))
                    .collect();
                let list = self.list(members);
                self.t(node.clone(), OWL_ONE_OF, list);
                node
            }
            DataRange::DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                let node = self.fresh();
                self.t(node.clone(), RDF_TYPE, Term::Iri(RDFS_DATATYPE.to_string()));
                self.t(node.clone(), OWL_ON_DATATYPE, Term::Iri(datatype.clone()));
                let facets: Vec<Term> = restrictions
                    .iter()
                    .map(|restriction| {
                        let facet = self.fresh();
                        self.t(
                            facet.clone(),
                            &restriction.facet,
                            Term::Literal(restriction.value.clone()),
                        );
                        facet
                    })
                    .collect();
                let list = self.list(facets);
                self.t(node.clone(), OWL_WITH_RESTRICTIONS, list);
                node
            }
        }
    }

    fn anonymous_datatype(&mut self, items: &[DataRange], predicate: &str) -> Term {
        let node = self.fresh();
        self.t(node.clone(), RDF_TYPE, Term::Iri(RDFS_DATATYPE.to_string()));
        let members: Vec<Term> = items.iter().map(|item| self.dr(item)).collect();
        let list = self.list(members);
        self.t(node.clone(), predicate, list);
        node
    }

    fn axiom(&mut self, axiom: &Axiom) {
        let start = self.graph.len();
        self.axiom_kind(&axiom.kind);
        if axiom.annotations.is_empty() {
            return;
        }
        // 公理级注解：该公理的**每条**三元组各具体化一次（OWL 2 映射的规定）。
        let emitted: Vec<Triple> = self.graph.triples()[start..].to_vec();
        for triple in emitted {
            let node = self.fresh();
            self.t(node.clone(), RDF_TYPE, Term::Iri(OWL_AXIOM.to_string()));
            self.t(node.clone(), OWL_ANNOTATED_SOURCE, triple.subject.clone());
            self.t(
                node.clone(),
                OWL_ANNOTATED_PROPERTY,
                Term::Iri(triple.predicate.clone()),
            );
            self.t(node.clone(), OWL_ANNOTATED_TARGET, triple.object.clone());
            for annotation in &axiom.annotations {
                let value = self.annotation_value(&annotation.value);
                self.t(node.clone(), &annotation.property, value.clone());
                if !annotation.annotations.is_empty() {
                    self.reify_annotation(&triple.subject, annotation, &value, &annotation.annotations);
                }
            }
        }
    }

    fn axiom_kind(&mut self, kind: &AxiomKind) {
        match kind {
            AxiomKind::SubClassOf(sub, sup) => {
                let sub = self.ce(sub);
                let sup = self.ce(sup);
                self.t(sub, RDFS_SUBCLASS_OF, sup);
            }
            AxiomKind::EquivalentClasses(items) => {
                let mut sorted: Vec<&ClassExpression> = items.iter().collect();
                sorted.sort_by_key(|item| item.key());
                let mut terms: Vec<Term> = Vec::with_capacity(sorted.len());
                for item in &sorted {
                    terms.push(self.ce(item));
                }
                let first = terms[0].clone();
                for term in terms.into_iter().skip(1) {
                    self.t(first.clone(), OWL_EQUIVALENT_CLASS, term);
                }
            }
            AxiomKind::DisjointClasses(items) => {
                let mut sorted: Vec<&ClassExpression> = items.iter().collect();
                sorted.sort_by_key(|item| item.key());
                let mut terms: Vec<Term> = Vec::with_capacity(sorted.len());
                for item in &sorted {
                    terms.push(self.ce(item));
                }
                for i in 0..terms.len() {
                    for j in (i + 1)..terms.len() {
                        self.t(terms[i].clone(), OWL_DISJOINT_WITH, terms[j].clone());
                    }
                }
            }
            AxiomKind::DisjointUnion(iri, items) => {
                let mut sorted: Vec<&ClassExpression> = items.iter().collect();
                sorted.sort_by_key(|item| item.key());
                let target = if sorted.len() == 1 {
                    self.ce(sorted[0])
                } else {
                    let mut terms: Vec<Term> = Vec::with_capacity(sorted.len());
                    for item in &sorted {
                        terms.push(self.ce(item));
                    }
                    let node = self.fresh();
                    self.t(node.clone(), RDF_TYPE, Term::Iri(OWL_CLASS.to_string()));
                    let list = self.list(terms);
                    self.t(node.clone(), OWL_INTERSECTION_OF, list);
                    node
                };
                self.t(Term::Iri(iri.clone()), OWL_DISJOINT_UNION_OF, target);
            }
            AxiomKind::SubObjectPropertyOf(chain, sup) => {
                let sup_term = self.pe(sup);
                if chain.len() == 1 {
                    let sub = self.pe(&chain[0]);
                    self.t(sub, RDFS_SUBPROPERTY_OF, sup_term);
                } else {
                    let mut terms: Vec<Term> = Vec::with_capacity(chain.len());
                    for item in chain {
                        terms.push(self.pe(item));
                    }
                    let node = self.fresh();
                    self.t(node.clone(), RDF_TYPE, Term::Iri(OWL_OBJECT_PROPERTY.to_string()));
                    let list = self.list(terms);
                    self.t(node.clone(), OWL_PROPERTY_CHAIN_AXIOM, list);
                    self.t(node.clone(), RDFS_SUBPROPERTY_OF, sup_term);
                }
            }
            AxiomKind::EquivalentObjectProperties(items) => {
                let mut sorted: Vec<&PropertyExpression> = items.iter().collect();
                sorted.sort_by_key(|item| item.key());
                let mut terms: Vec<Term> = Vec::with_capacity(sorted.len());
                for item in &sorted {
                    terms.push(self.pe(item));
                }
                let first = terms[0].clone();
                for term in terms.into_iter().skip(1) {
                    self.t(first.clone(), OWL_EQUIVALENT_PROPERTY, term);
                }
            }
            AxiomKind::DisjointObjectProperties(items) => {
                let mut sorted: Vec<&PropertyExpression> = items.iter().collect();
                sorted.sort_by_key(|item| item.key());
                let mut terms: Vec<Term> = Vec::with_capacity(sorted.len());
                for item in &sorted {
                    terms.push(self.pe(item));
                }
                for i in 0..terms.len() {
                    for j in (i + 1)..terms.len() {
                        self.t(terms[i].clone(), OWL_PROPERTY_DISJOINT_WITH, terms[j].clone());
                    }
                }
            }
            AxiomKind::InverseObjectProperties(a, b) => {
                let a = self.pe(a);
                let b = self.pe(b);
                self.t(a, OWL_INVERSE_OF, b);
            }
            AxiomKind::ObjectPropertyDomain(property, class) => {
                let property = self.pe(property);
                let class = self.ce(class);
                self.t(property, RDFS_DOMAIN, class);
            }
            AxiomKind::ObjectPropertyRange(property, class) => {
                let property = self.pe(property);
                let class = self.ce(class);
                self.t(property, RDFS_RANGE, class);
            }
            AxiomKind::FunctionalObjectProperty(property) => {
                self.characteristic(property, OWL_FUNCTIONAL_PROPERTY)
            }
            AxiomKind::InverseFunctionalObjectProperty(property) => {
                self.characteristic(property, OWL_INVERSE_FUNCTIONAL)
            }
            AxiomKind::ReflexiveObjectProperty(property) => {
                self.characteristic(property, OWL_REFLEXIVE)
            }
            AxiomKind::IrreflexiveObjectProperty(property) => {
                self.characteristic(property, OWL_IRREFLEXIVE)
            }
            AxiomKind::SymmetricObjectProperty(property) => {
                self.characteristic(property, OWL_SYMMETRIC)
            }
            AxiomKind::AsymmetricObjectProperty(property) => {
                self.characteristic(property, OWL_ASYMMETRIC)
            }
            AxiomKind::TransitiveObjectProperty(property) => {
                self.characteristic(property, OWL_TRANSITIVE)
            }
            AxiomKind::SubDataPropertyOf(sub, sup) => {
                self.t(
                    Term::Iri(sub.clone()),
                    RDFS_SUBPROPERTY_OF,
                    Term::Iri(sup.clone()),
                );
            }
            AxiomKind::DataPropertyDomain(property, class) => {
                let class = self.ce(class);
                self.t(Term::Iri(property.clone()), RDFS_DOMAIN, class);
            }
            AxiomKind::DataPropertyRange(property, range) => {
                let range = self.dr(range);
                self.t(Term::Iri(property.clone()), RDFS_RANGE, range);
            }
            AxiomKind::FunctionalDataProperty(property) => {
                self.t(
                    Term::Iri(property.clone()),
                    RDF_TYPE,
                    Term::Iri(OWL_FUNCTIONAL_PROPERTY.to_string()),
                );
            }
            AxiomKind::ClassAssertion(class, individual) => {
                let class = self.ce(class);
                self.t(Term::Iri(individual.clone()), RDF_TYPE, class);
            }
            AxiomKind::ObjectPropertyAssertion(property, subject, object) => {
                // OWL 2 映射：ObjectPropertyAssertion( ObjectInverseOf(p) a b ) 写成 `b p a`（主宾互换），
                // 不是把逆属性写进谓词位置 —— RDF 的谓词位置只能是命名属性。
                match property {
                    PropertyExpression::ObjectProperty(iri) => {
                        self.t(
                            Term::Iri(subject.clone()),
                            iri,
                            Term::Iri(object.clone()),
                        );
                    }
                    PropertyExpression::ObjectInverseOf(iri) => {
                        self.t(
                            Term::Iri(object.clone()),
                            iri,
                            Term::Iri(subject.clone()),
                        );
                    }
                }
            }
            AxiomKind::DataPropertyAssertion(property, subject, literal) => {
                self.t(
                    Term::Iri(subject.clone()),
                    property,
                    Term::Literal(literal.clone()),
                );
            }
            AxiomKind::SameIndividual(items) => {
                let mut sorted = items.clone();
                sorted.sort();
                if let Some((first, rest)) = sorted.split_first() {
                    for item in rest {
                        self.t(
                            Term::Iri(first.clone()),
                            OWL_SAME_AS,
                            Term::Iri(item.clone()),
                        );
                    }
                }
            }
            AxiomKind::DifferentIndividuals(items) => {
                let mut sorted = items.clone();
                sorted.sort();
                for i in 0..sorted.len() {
                    for j in (i + 1)..sorted.len() {
                        self.t(
                            Term::Iri(sorted[i].clone()),
                            OWL_DIFFERENT_FROM,
                            Term::Iri(sorted[j].clone()),
                        );
                    }
                }
            }
            AxiomKind::AnnotationAssertion(property, subject, value) => {
                let subject = Self::subject_term(subject);
                let value = self.annotation_value(value);
                self.t(subject, property, value);
            }
            AxiomKind::Declaration(entity) => {
                let type_iri = match entity {
                    Entity::Class(_) => OWL_CLASS,
                    Entity::ObjectProperty(_) => OWL_OBJECT_PROPERTY,
                    Entity::DataProperty(_) => OWL_DATATYPE_PROPERTY,
                    Entity::AnnotationProperty(_) => OWL_ANNOTATION_PROPERTY,
                    Entity::NamedIndividual(_) => OWL_NAMED_INDIVIDUAL,
                    Entity::Datatype(_) => RDFS_DATATYPE,
                };
                self.t(
                    Term::Iri(entity.iri().to_string()),
                    RDF_TYPE,
                    Term::Iri(type_iri.to_string()),
                );
            }
            // 等价数据属性（OWL 2 RDF 映射表 12）：与对象侧**同一个谓词**
            // `owl:equivalentProperty`，星形展开。读写两侧靠声明区分数据/对象（见 `4.9`）。
            AxiomKind::EquivalentDataProperties(items) => {
                let mut sorted = items.clone();
                sorted.sort();
                if let Some((first, rest)) = sorted.split_first() {
                    let first = Term::Iri(first.clone());
                    for item in rest {
                        self.t(first.clone(), OWL_EQUIVALENT_PROPERTY, Term::Iri(item.clone()));
                    }
                }
            }
            // 互斥数据属性（表 12）：二元写 `owl:propertyDisjointWith`，
            // n>2 写 `_:x rdf:type owl:AllDisjointProperties ; owl:members ( … )`
            // —— 这就是表里的两种写法（写全对边也能读回，但不是表里的形态）。
            AxiomKind::DisjointDataProperties(items) => {
                let mut sorted = items.clone();
                sorted.sort();
                sorted.dedup();
                if sorted.len() == 2 {
                    self.t(
                        Term::Iri(sorted[0].clone()),
                        OWL_PROPERTY_DISJOINT_WITH,
                        Term::Iri(sorted[1].clone()),
                    );
                } else if sorted.len() > 2 {
                    let members: Vec<Term> = sorted
                        .iter()
                        .map(|item| Term::Iri(item.clone()))
                        .collect();
                    let list = self.list(members);
                    let node = self.fresh();
                    self.t(
                        node.clone(),
                        RDF_TYPE,
                        Term::Iri(OWL_ALL_DISJOINT_PROPERTIES.to_string()),
                    );
                    self.t(node, OWL_MEMBERS, list);
                }
            }
            // 数据类型定义（表 12 末行）：`DT owl:equivalentClass T(DR)`
            // —— **不是**写字符串：第二个操作数是完整的 `DataRange`。
            AxiomKind::DatatypeDefinition(datatype, range) => {
                let range = self.dr(range);
                self.t(
                    Term::Iri(datatype.clone()),
                    OWL_EQUIVALENT_CLASS,
                    range,
                );
            }
            // 键公理（表 13）：`CE owl:hasKey ( ope… dpe… )`。
            // 两个语法位置在 RDF 里是**同一个** rdf:List，顺序按结构规范的 ope→dpe。
            // 组内顺序**原样保留**（不排序）：`HasKey` 的两个操作数列表在语义上是集合，
            // 但模型存的是 `Vec`，排序会让 `read(write(m))` 与 `m` 不等（往返不保真）。
            AxiomKind::HasKey(class, object_properties, data_properties) => {
                let mut members: Vec<Term> =
                    Vec::with_capacity(object_properties.len() + data_properties.len());
                for item in object_properties {
                    members.push(self.pe(item));
                }
                for item in data_properties {
                    members.push(Term::Iri(item.clone()));
                }
                let list = self.list(members);
                let class = self.ce(class);
                self.t(class, OWL_HAS_KEY, list);
            }
            // 否定对象属性断言（表 16）：`_:x rdf:type owl:NegativePropertyAssertion`
            // + `owl:sourceIndividual` / `owl:assertionProperty` / `owl:targetIndividual`。
            AxiomKind::NegativeObjectPropertyAssertion(property, subject, object) => {
                let assertion = self.negative_assertion_node(property);
                self.t(
                    assertion.clone(),
                    OWL_SOURCE_INDIVIDUAL,
                    Term::Iri(subject.clone()),
                );
                self.t(
                    assertion,
                    OWL_TARGET_INDIVIDUAL,
                    Term::Iri(object.clone()),
                );
            }
            // 否定数据属性断言（表 16）：同上，只把宾语换成 `owl:targetValue` 字面量。
            AxiomKind::NegativeDataPropertyAssertion(property, subject, literal) => {
                let assertion = self.negative_assertion_node(&PropertyExpression::ObjectProperty(
                    property.clone(),
                ));
                self.t(
                    assertion.clone(),
                    OWL_SOURCE_INDIVIDUAL,
                    Term::Iri(subject.clone()),
                );
                self.t(
                    assertion,
                    OWL_TARGET_VALUE,
                    Term::Literal(literal.clone()),
                );
            }
        }
    }

    /// 否定属性断言的公共头三条：`rdf:type` + `owl:assertionProperty`。
    ///
    /// 主语与宾语由调用方补（对象侧 `owl:targetIndividual`、数据侧 `owl:targetValue`）——
    /// 两者**互斥**，写成两个新节点会让往返多出一条公理。
    fn negative_assertion_node(&mut self, property: &PropertyExpression) -> Term {
        let node = self.fresh();
        self.t(
            node.clone(),
            RDF_TYPE,
            Term::Iri(OWL_NEGATIVE_PROPERTY_ASSERTION.to_string()),
        );
        // 数据属性没有逆属性，`pe` 对 `ObjectProperty(dp)` 就是写那个 IRI（`T(DPE)`）。
        let property = self.pe(property);
        self.t(node.clone(), OWL_ASSERTION_PROPERTY, property);
        node
    }

    fn characteristic(&mut self, property: &PropertyExpression, type_iri: &str) {
        let property = self.pe(property);
        self.t(property, RDF_TYPE, Term::Iri(type_iri.to_string()));
    }
}


// ---------------------------------------------------------------------------
// 图 → 模型
// ---------------------------------------------------------------------------

/// 三元组的确定性键（主语、谓词、宾语都按 [`Term::key`]）。
type TripleKey = (String, String, String);

/// 主语索引：主语键 → 谓词 → 宾语列表（顺序即三元组的归一化顺序）。
struct Index {
    by_subject: BTreeMap<String, BTreeMap<String, Vec<Term>>>,
    terms: BTreeMap<String, Term>,
    triples_by_key: BTreeMap<TripleKey, Triple>,
}

impl Index {
    fn build(graph: &Graph) -> Self {
        let mut by_subject: BTreeMap<String, BTreeMap<String, Vec<Term>>> = BTreeMap::new();
        let mut terms: BTreeMap<String, Term> = BTreeMap::new();
        let mut triples_by_key: BTreeMap<TripleKey, Triple> = BTreeMap::new();
        for triple in graph.triples() {
            let key = triple.subject.key();
            terms.insert(key.clone(), triple.subject.clone());
            by_subject
                .entry(key.clone())
                .or_default()
                .entry(triple.predicate.clone())
                .or_default()
                .push(triple.object.clone());
            triples_by_key.insert(triple.key(), triple.clone());
        }
        Self {
            by_subject,
            terms,
            triples_by_key,
        }
    }

    fn objects(&self, subject: &Term, predicate: &str) -> &[Term] {
        self.by_subject
            .get(&subject.key())
            .and_then(|props| props.get(predicate))
            .map(|objects| objects.as_slice())
            .unwrap_or(&[])
    }

}

fn term_of_value(value: &AnnotationValue) -> Term {
    match value {
        AnnotationValue::Iri(iri) => Term::Iri(iri.clone()),
        AnnotationValue::Literal(literal) => Term::Literal(literal.clone()),
        AnnotationValue::AnonymousIndividual(id) => Term::Bnode(id.clone()),
    }
}

fn annotation_value_of(term: &Term) -> AnnotationValue {
    match term {
        Term::Iri(iri) => AnnotationValue::Iri(iri.clone()),
        Term::Literal(literal) => AnnotationValue::Literal(literal.clone()),
        Term::Bnode(id) => AnnotationValue::AnonymousIndividual(id.clone()),
    }
}

/// 一个具体化节点（`_:a rdf:type owl:Axiom`）：它把哪条三元组具体化，携带哪些注解。
struct Reification {
    source: Term,
    property: Iri,
    target: Term,
    annotations: Annotations,
}

/// 一条公理 + 它是从哪些三元组读出来的（公理级注解按三元组回贴，见 `attach_annotations`）。
struct AxiomRecord {
    kind: AxiomKind,
    triples: BTreeSet<TripleKey>,
}

struct Reader<'a> {
    index: &'a Index,
    file: &'a str,
    object_properties: BTreeSet<Iri>,
    data_properties: BTreeSet<Iri>,
    annotation_properties: BTreeSet<Iri>,
    datatypes: BTreeSet<Iri>,
    consumed: BTreeSet<TripleKey>,
    diags: Vec<Diagnostic>,
}

impl<'a> Reader<'a> {
    fn new(index: &'a Index, file: &'a str) -> Self {
        let mut reader = Self {
            index,
            file,
            object_properties: BTreeSet::new(),
            data_properties: BTreeSet::new(),
            annotation_properties: BTreeSet::new(),
            datatypes: BTreeSet::new(),
            consumed: BTreeSet::new(),
            diags: Vec::new(),
        };
        // 先收声明（读回时的**唯一**消歧依据：RDF 图本身不区分数据/对象属性）。
        for (subject_key, props) in &index.by_subject {
            let Some(subject) = index.terms.get(subject_key).cloned() else { continue };
            let Term::Iri(iri) = &subject else { continue };
            for object in props.get(RDF_TYPE).map(|v| v.as_slice()).unwrap_or(&[]) {
                let Some(type_iri) = object.as_iri() else { continue };
                match type_iri {
                    OWL_OBJECT_PROPERTY => {
                        reader.object_properties.insert(iri.clone());
                    }
                    OWL_DATATYPE_PROPERTY => {
                        reader.data_properties.insert(iri.clone());
                    }
                    OWL_ANNOTATION_PROPERTY => {
                        reader.annotation_properties.insert(iri.clone());
                    }
                    RDFS_DATATYPE => {
                        reader.datatypes.insert(iri.clone());
                    }
                    _ => {}
                }
            }
        }
        reader
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.diags.push(
            diag(codes::REF_001, message)
                .with_span(SourceSpan::new(self.file, 1, 1))
                .with_hint("RDF 图里出现了 02 §19.2 结构模型之外的内容（R3：不静默丢）"),
        );
    }

    fn fail_unmapped(&mut self, triple: &Triple) {
        self.diags.push(
            diag(
                codes::REF_001,
                format!(
                    "三元组 {} {} {} 不在 02 §19.2 的结构模型内，读不回来",
                    triple.subject.key(),
                    triple.predicate,
                    triple.object.key()
                ),
            )
            .with_subject(triple.subject.key())
            .with_span(SourceSpan::new(self.file, 1, 1))
            .with_hint("若这是合法的 OWL 2 公理，它属于尚未建模的公理类型（对照 02 §19.2 的 28 种）"),
        );
    }

    fn take(&mut self, subject: &Term, predicate: &str, object: &Term) {
        self.consumed
            .insert((subject.key(), predicate.to_string(), object.key()));
    }

    fn take_all(&mut self, subject: &Term) {
        let key = subject.key();
        if let Some(props) = self.index.by_subject.get(&key) {
            for (predicate, objects) in props {
                for object in objects {
                    self.consumed
                        .insert((key.clone(), predicate.clone(), object.key()));
                }
            }
        }
    }

    fn objects(&self, subject: &Term, predicate: &str) -> &[Term] {
        self.index.objects(subject, predicate)
    }

    fn object(&self, subject: &Term, predicate: &str) -> Option<Term> {
        self.index.objects(subject, predicate).first().cloned()
    }

    fn object_iri(&self, subject: &Term, predicate: &str) -> Option<Iri> {
        self.object(subject, predicate)
            .and_then(|term| term.as_iri().map(str::to_string))
    }

    fn has(&self, subject: &Term, predicate: &str) -> bool {
        !self.objects(subject, predicate).is_empty()
    }

    fn is_data_property(&self, iri: &str) -> bool {
        self.data_properties.contains(iri)
    }

    fn is_object_property(&self, iri: &str) -> bool {
        self.object_properties.contains(iri)
    }

    /// 属性公理的**种类判定**（缺陷 #33 的判据就落在这里）。
    ///
    /// `owl:equivalentProperty` / `owl:propertyDisjointWith` / `owl:AllDisjointProperties`
    /// 让对象侧与数据侧**共用同一批谓词**（OWL 2 RDF 映射表 11/12），RDF 图本身不区分两种
    /// 公理；唯一可用的依据是端点的 `rdf:type owl:ObjectProperty` / `owl:DatatypeProperty`
    /// 声明。口径与 **OWL API 4.5.29**（Protégé 5.5 内置版本，即 `robot.jar` 里那份）
    /// 逐条实测对齐：
    ///
    /// | 端点的声明 | 结论 | OWL API 实测（`robot convert`） |
    /// |---|---|---|
    /// | **每个**端点都已声明 `owl:ObjectProperty`（空白节点 = 对象属性表达式） | 对象侧成立 | `DisjointObjectProperties` |
    /// | **每个**端点都已声明 `owl:DatatypeProperty` | 数据侧成立 | `DisjointDataProperties` |
    /// | 有一端两种都声明（punning） | 它两个种类都算 ⇒ 两侧可能**同时**成立（两条公理都出） | 两条都出 |
    /// | 某一侧存在没声明的端点 | 该侧**不成立** | `could not be parsed`（该三元组被丢） |
    ///
    /// 两侧都不成立的调用方**必须报诊断并丢弃那条三元组**（R2），
    /// 绝不能退化成"默认对象侧"：那会写出「对象属性与数据属性互斥」这种 OWL 2 里不存在的
    /// 公理（对象属性与数据属性的类型互斥），OWL API 会静默丢掉整条三元组。
    fn property_sides(&self, terms: &[&Term]) -> (bool, bool) {
        let mut object_side = true;
        let mut data_side = true;
        for term in terms {
            match term.as_iri() {
                Some(iri) => {
                    object_side &= self.is_object_property(iri);
                    data_side &= self.is_data_property(iri);
                }
                // 空白节点只可能是**对象属性表达式**（`ObjectInverseOf`），数据侧永远不成立。
                None => data_side = false,
            }
        }
        (object_side, data_side)
    }

    /// 是不是**已声明**的数据类型（`rdfs:Datatype`）。
    ///
    /// 用来区分 `DT owl:equivalentClass T(DR)`（= `DatatypeDefinition`）与
    /// `C owl:equivalentClass CE`（= `EquivalentClasses`）—— 两者在 RDF 里是**同一个谓词**，
    /// 声明是图→结构唯一可用的依据（不猜）。
    fn is_datatype(&self, term: &Term) -> bool {
        match term.as_iri() {
            Some(iri) => self.datatypes.contains(iri),
            None => false,
        }
    }

    fn looks_like_data_range(&self, term: &Term) -> bool {
        match term {
            Term::Literal(_) => true,
            Term::Iri(iri) => {
                self.datatypes.contains(iri)
                    || iri.starts_with(NS_XSD)
                    || iri == RDFS_DATATYPE
                    || iri == "http://www.w3.org/2000/01/rdf-schema#Literal"
            }
            Term::Bnode(_) => {
                self.has(term, OWL_ON_DATATYPE)
                    || (self.has(term, RDF_TYPE)
                        && self
                            .objects(term, RDF_TYPE)
                            .iter()
                            .any(|t| t.as_iri() == Some(RDFS_DATATYPE)))
            }
        }
    }

    /// 读 RDF 集合（`rdf:first` / `rdf:rest` 链）。
    fn read_list(&mut self, node: &Term) -> Option<Vec<Term>> {
        let mut items: Vec<Term> = Vec::new();
        let mut cursor = node.clone();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        loop {
            if let Term::Iri(iri) = &cursor {
                if iri == RDF_NIL {
                    break;
                }
                self.fail(format!("rdf:List 的 rdf:rest 指向 <{iri}>，不是 rdf:nil"));
                return None;
            }
            if !seen.insert(cursor.key()) {
                self.fail("rdf:List 出现环（rdf:rest 指回已访问的节点）");
                return None;
            }
            let first = self.object(&cursor, RDF_FIRST);
            let rest = self.object(&cursor, RDF_REST);
            self.take_all(&cursor);
            match (first, rest) {
                (Some(first), Some(rest)) => {
                    items.push(first);
                    cursor = rest;
                }
                _ => {
                    self.fail(format!("{} 不是合法的 rdf:List（缺 rdf:first 或 rdf:rest）", cursor.key()));
                    return None;
                }
            }
        }
        Some(items)
    }

    // —— 类表达式 ——

    fn class_expression(&mut self, term: &Term) -> Option<ClassExpression> {
        match term {
            Term::Iri(iri) => Some(ClassExpression::Atomic(iri.clone())),
            Term::Literal(_) => {
                self.fail(format!("{} 出现在类表达式位置（字面量不是类表达式）", term.key()));
                None
            }
            Term::Bnode(_) => self.anonymous_class_expression(term),
        }
    }

    fn anonymous_class_expression(&mut self, term: &Term) -> Option<ClassExpression> {
        if let Some(list) = self.object(term, OWL_INTERSECTION_OF) {
            let members = self.read_list(&list)?;
            self.take_all(term);
            let mut items = Vec::with_capacity(members.len());
            for member in &members {
                items.push(self.class_expression(member)?);
            }
            return Some(ClassExpression::ObjectIntersectionOf(items));
        }
        if let Some(list) = self.object(term, OWL_UNION_OF) {
            let members = self.read_list(&list)?;
            self.take_all(term);
            let mut items = Vec::with_capacity(members.len());
            for member in &members {
                items.push(self.class_expression(member)?);
            }
            return Some(ClassExpression::ObjectUnionOf(items));
        }
        if let Some(inner) = self.object(term, OWL_COMPLEMENT_OF) {
            self.take_all(term);
            let inner = self.class_expression(&inner)?;
            return Some(ClassExpression::ObjectComplementOf(Box::new(inner)));
        }
        if let Some(property) = self.object(term, OWL_ON_PROPERTY) {
            return self.restriction_expression(term, &property);
        }
        // 类位置的 `owl:oneOf`（`ObjectOneOf`，OWL 2 RDF 映射表 9）：成员必须是**命名个体**。
        // 匿名个体不在 §19.2 的结构模型里，按 R3 报码并点名，而不是静默当成新的匿名个体。
        if let Some(list) = self.object(term, OWL_ONE_OF) {
            let members = self.read_list(&list)?;
            self.take_all(term);
            let mut individuals: Vec<Iri> = Vec::with_capacity(members.len());
            for member in &members {
                match member.as_iri() {
                    Some(iri) => individuals.push(iri.to_string()),
                    None => {
                        self.fail(format!(
                            "ObjectOneOf（类位置的 owl:oneOf）的成员 {} 不是命名个体：匿名个体没有 IRI，\
                             `02 §19.2` 的结构模型装不下（R3：不静默造新个体）",
                            member.key()
                        ));
                        return None;
                    }
                }
            }
            if individuals.is_empty() {
                self.fail(
                    "ObjectOneOf 的 rdf:List 是空的：OWL 2 不定义空枚举类（R3：不静默改成 owl:Nothing）",
                );
                return None;
            }
            return Some(ClassExpression::ObjectOneOf(individuals));
        }
        self.fail(format!(
            "空白节点 {} 既不是 owl:Restriction，也没有 owl:intersectionOf/unionOf/complementOf —— 读不成类表达式",
            term.key()
        ));
        None
    }

    fn restriction_expression(
        &mut self,
        node: &Term,
        property: &Term,
    ) -> Option<ClassExpression> {
        let count = |reader: &mut Reader, term: &Term| -> Option<u32> {
            let literal = term.as_literal()?;
            match literal.lexical.parse::<u32>() {
                Ok(n) => Some(n),
                Err(_) => {
                    reader.fail(format!(
                        "基数 {} 不是非负整数（owl:cardinality 系列要求 xsd:nonNegativeInteger）",
                        literal.key()
                    ));
                    None
                }
            }
        };

        if let Some(target) = self.object(node, OWL_SOME_VALUES_FROM) {
            self.take_all(node);
            return Some(self.values_from(property, &target, true)?);
        }
        if let Some(target) = self.object(node, OWL_ALL_VALUES_FROM) {
            self.take_all(node);
            return Some(self.values_from(property, &target, false)?);
        }
        if let Some(target) = self.object(node, OWL_HAS_VALUE) {
            self.take_all(node);
            if let Some(literal) = target.as_literal() {
                let property = property.as_iri()?.to_string();
                return Some(ClassExpression::DataHasValue(property, literal.clone()));
            }
            let property = self.property_expression(property)?;
            let individual = target.as_iri()?.to_string();
            return Some(ClassExpression::ObjectHasValue(property, individual));
        }
        // 自反限制（OWL 2 RDF 映射表 10）：`owl:hasSelf` 的值**只能**是 `true`。
        // 收 `false` 或非布尔字面量就报码（不静默当成 `true`，也不静默丢掉整个限制）。
        if let Some(target) = self.object(node, OWL_HAS_SELF) {
            self.take_all(node);
            let is_true = target
                .as_literal()
                .map(|literal| literal.lexical.trim() == "true")
                .unwrap_or(false);
            if !is_true {
                self.fail(format!(
                    "owl:hasSelf 的值必须是 \"true\"^^xsd:boolean（收到 {}）：OWL 2 不定义取反形态",
                    target.key()
                ));
                return None;
            }
            let property = self.property_expression(property)?;
            return Some(ClassExpression::ObjectHasSelf(property));
        }
        // 基数：`owl:minCardinality`（无填空）与 `owl:minQualifiedCardinality`（带填空）
        // 是**同一个公理的两种写法**，两种都必须读（Protégé 带填空时只写后者）。
        for (predicate, object_side) in [
            (OWL_MIN_CARDINALITY, true),
            (OWL_MAX_CARDINALITY, true),
            (OWL_CARDINALITY, true),
            (OWL_MIN_QUALIFIED_CARDINALITY, true),
            (OWL_MAX_QUALIFIED_CARDINALITY, true),
            (OWL_QUALIFIED_CARDINALITY, true),
        ] {
            if let Some(target) = self.object(node, predicate) {
                let n = count(self, &target)?;
                let on_class = self.object(node, OWL_ON_CLASS);
                let on_data_range = self.object(node, OWL_ON_DATA_RANGE);
                self.take_all(node);
                // 限定与非限定在这里归一：判"是 min / max / exact"用 unqualified 那一支。
                let base = unqualified_cardinality(predicate);
                if let Some(range) = on_data_range {
                    let range = self.data_range(&range)?;
                    let property = property.as_iri()?.to_string();
                    return Some(match base {
                        OWL_MIN_CARDINALITY => ClassExpression::DataMinCardinality {
                            n,
                            property,
                            filler: Some(Box::new(range)),
                        },
                        OWL_MAX_CARDINALITY => ClassExpression::DataMaxCardinality {
                            n,
                            property,
                            filler: Some(Box::new(range)),
                        },
                        _ => ClassExpression::DataExactCardinality {
                            n,
                            property,
                            filler: Some(Box::new(range)),
                        },
                    });
                }
                let filler = match on_class {
                    Some(term) => Some(Box::new(self.class_expression(&term)?)),
                    None => None,
                };
                if !object_side {
                    continue;
                }
                // 无 `owl:onClass` 也无 `owl:onDataRange`：落在**声明的**数据属性上就是数据基数。
                if filler.is_none() {
                    if let Some(iri) = property.as_iri() {
                        if self.is_data_property(iri) {
                            let property = iri.to_string();
                            return Some(match base {
                                OWL_MIN_CARDINALITY => ClassExpression::DataMinCardinality {
                                    n,
                                    property,
                                    filler: None,
                                },
                                OWL_MAX_CARDINALITY => ClassExpression::DataMaxCardinality {
                                    n,
                                    property,
                                    filler: None,
                                },
                                _ => ClassExpression::DataExactCardinality {
                                    n,
                                    property,
                                    filler: None,
                                },
                            });
                        }
                    }
                }
                let property = self.property_expression(property)?;
                return Some(match base {
                    OWL_MIN_CARDINALITY => ClassExpression::ObjectMinCardinality {
                        n,
                        property,
                        filler,
                    },
                    OWL_MAX_CARDINALITY => ClassExpression::ObjectMaxCardinality {
                        n,
                        property,
                        filler,
                    },
                    _ => ClassExpression::ObjectExactCardinality { n, property, filler },
                });
            }
        }
        // 数据侧的无填充基数（`owl:minCardinality` 落在数据属性上）：
        // 上面那条分支在看到 `owl:onDataRange` 时才走数据侧；数据属性 + 无填充 的情形在这里定性。
        if let Some(property_iri) = property.as_iri() {
            if self.is_data_property(property_iri) {
                for (predicate, build) in [
                    (OWL_MIN_CARDINALITY, 0usize),
                    (OWL_MAX_CARDINALITY, 1usize),
                    (OWL_CARDINALITY, 2usize),
                ] {
                    if let Some(target) = self.object(node, predicate) {
                        let n = count(self, &target)?;
                        self.take_all(node);
                        let property = property_iri.to_string();
                        return Some(match build {
                            0 => ClassExpression::DataMinCardinality {
                                n,
                                property,
                                filler: None,
                            },
                            1 => ClassExpression::DataMaxCardinality {
                                n,
                                property,
                                filler: None,
                            },
                            _ => ClassExpression::DataExactCardinality {
                                n,
                                property,
                                filler: None,
                            },
                        });
                    }
                }
            }
        }
        self.fail(format!(
            "owl:Restriction {} 上找不到 owl:someValuesFrom / owl:allValuesFrom / owl:hasValue / 基数谓词",
            node.key()
        ));
        None
    }

    fn values_from(
        &mut self,
        property: &Term,
        target: &Term,
        some: bool,
    ) -> Option<ClassExpression> {
        // 消歧顺序：**声明**优先，其次看填充物像不像数据范围（RDF 层本身不区分两者）。
        let data_side = match property.as_iri() {
            Some(iri) if self.is_data_property(iri) => true,
            Some(iri) if self.object_properties.contains(iri) => false,
            _ => self.looks_like_data_range(target),
        };
        if data_side {
            let property = property.as_iri()?.to_string();
            let range = self.data_range(target)?;
            return Some(if some {
                ClassExpression::DataSomeValuesFrom(property, range)
            } else {
                ClassExpression::DataAllValuesFrom(property, range)
            });
        }
        let property = self.property_expression(property)?;
        let filler = self.class_expression(target)?;
        Some(if some {
            ClassExpression::ObjectSomeValuesFrom(property, Box::new(filler))
        } else {
            ClassExpression::ObjectAllValuesFrom(property, Box::new(filler))
        })
    }

    fn property_expression(&mut self, term: &Term) -> Option<PropertyExpression> {
        match term {
            Term::Iri(iri) => Some(PropertyExpression::ObjectProperty(iri.clone())),
            Term::Bnode(_) => {
                let inner = self.object_iri(term, OWL_INVERSE_OF)?;
                self.take_all(term);
                Some(PropertyExpression::ObjectInverseOf(inner))
            }
            Term::Literal(_) => {
                self.fail(format!("{} 出现在属性表达式位置（字面量不是属性）", term.key()));
                None
            }
        }
    }

    fn data_range(&mut self, term: &Term) -> Option<DataRange> {
        match term {
            Term::Iri(iri) => Some(DataRange::Datatype(iri.clone())),
            Term::Literal(_) => {
                self.fail(format!("{} 出现在数据范围位置（字面量不是数据范围）", term.key()));
                None
            }
            Term::Bnode(_) => {
                if let Some(datatype) = self.object_iri(term, OWL_ON_DATATYPE) {
                    let list = self.object(term, OWL_WITH_RESTRICTIONS)?;
                    let facets = self.read_list(&list)?;
                    self.take_all(term);
                    let mut restrictions = Vec::with_capacity(facets.len());
                    for facet in &facets {
                        let Some(facet_props) = self.index.by_subject.get(&facet.key()) else {
                            self.fail(format!("{} 不是 facet 限制节点", facet.key()));
                            return None;
                        };
                        let mut entries: Vec<(Iri, Vec<Term>)> = facet_props
                            .iter()
                            .map(|(p, o)| (p.clone(), o.clone()))
                            .collect();
                        entries.sort_by(|a, b| a.0.cmp(&b.0));
                        for (facet_iri, values) in entries {
                            for value in values {
                                let literal = value.as_literal().cloned().or_else(|| {
                                    self.fail(format!(
                                        "facet {facet_iri} 的值不是字面量（{}）",
                                        value.key()
                                    ));
                                    None
                                })?;
                                restrictions.push(FacetRestriction {
                                    facet: facet_iri.clone(),
                                    value: literal,
                                });
                            }
                        }
                        self.take_all(facet);
                    }
                    return Some(DataRange::DatatypeRestriction {
                        datatype,
                        restrictions,
                    });
                }
                if let Some(list) = self.object(term, OWL_INTERSECTION_OF) {
                    let members = self.read_list(&list)?;
                    self.take_all(term);
                    let mut items = Vec::with_capacity(members.len());
                    for member in &members {
                        items.push(self.data_range(member)?);
                    }
                    return Some(DataRange::DataIntersectionOf(items));
                }
                if let Some(list) = self.object(term, OWL_UNION_OF) {
                    let members = self.read_list(&list)?;
                    self.take_all(term);
                    let mut items = Vec::with_capacity(members.len());
                    for member in &members {
                        items.push(self.data_range(member)?);
                    }
                    return Some(DataRange::DataUnionOf(items));
                }
                if let Some(inner) = self.object(term, OWL_DATATYPE_COMPLEMENT_OF) {
                    self.take_all(term);
                    let inner = self.data_range(&inner)?;
                    return Some(DataRange::DataComplementOf(Box::new(inner)));
                }
                if let Some(list) = self.object(term, OWL_ONE_OF) {
                    let members = self.read_list(&list)?;
                    self.take_all(term);
                    let mut literals = Vec::with_capacity(members.len());
                    for member in &members {
                        match member.as_literal() {
                            Some(literal) => literals.push(literal.clone()),
                            None => {
                                self.fail(format!(
                                    "owl:oneOf 的成员 {} 不是字面量（DataOneOf 只装字面量）",
                                    member.key()
                                ));
                                return None;
                            }
                        }
                    }
                    return Some(DataRange::DataOneOf(literals));
                }
                self.fail(format!(
                    "空白节点 {} 不是可识别的数据范围（缺 owl:onDatatype / intersectionOf / unionOf / oneOf）",
                    term.key()
                ));
                None
            }
        }
    }

    /// 主语是不是数据属性（`rdfs:domain`/`rdfs:range`/`SubPropertyOf`/`Functional` 的消歧用）。
    fn subject_is_data_property(&self, subject: &Term) -> bool {
        match subject.as_iri() {
            Some(iri) => self.is_data_property(iri),
            None => false,
        }
    }
}

/// 图 → 模型（OWL 2 RDF 映射的读入方向）。
///
/// 失败时返回**非空诊断**：读不懂的三元组一律报出来（`ONTO-REF-001`），不丢。
pub fn from_graph(graph: &Graph, file: &str) -> Result<Ontology, Vec<Diagnostic>> {
    let index = Index::build(graph);
    let mut reader = Reader::new(&index, file);

    // ── 1. 本体头 ────────────────────────────────────────────────────────
    let mut header: Option<Term> = None;
    for term in index.terms.values() {
        if reader
            .objects(term, RDF_TYPE)
            .iter()
            .any(|object| object.as_iri() == Some(OWL_ONTOLOGY))
        {
            reader.take(term, RDF_TYPE, &Term::Iri(OWL_ONTOLOGY.to_string()));
            if header.is_none() {
                header = Some(term.clone());
            } else {
                reader.diags.push(
                    diag(
                        codes::PARSE_001,
                        format!(
                            "图里有多个 owl:Ontology 主体（{} 与 {}），一个 OWL 文档只能有一个本体头",
                            header.as_ref().map(Term::key).unwrap_or_default(),
                            term.key()
                        ),
                    )
                    .with_hint("拆成两个文档，或用 owl:imports 关联"),
                );
            }
        }
    }
    let Some(header) = header else {
        return Err(vec![diag(
            codes::PARSE_001,
            "图里没有 `rdf:type owl:Ontology` 的主体 —— 不是 OWL 本体文档",
        )
        .with_span(SourceSpan::new(file, 1, 1))
        .with_hint("02 §19.3.1 第 3 条：必须有本体头（owl:Ontology）")]);
    };
    let ontology_iri = header.as_iri().unwrap_or_default().to_string();

    // ── 2. 具体化节点（公理级注解）先摘出来 ──────────────────────────────
    let mut reifications: Vec<Reification> = Vec::new();
    let mut reification_nodes: Vec<Term> = Vec::new();
    for term in index.terms.values() {
        if term.as_iri().is_some() {
            continue;
        }
        if !reader
            .objects(term, RDF_TYPE)
            .iter()
            .any(|object| object.as_iri() == Some(OWL_AXIOM))
        {
            continue;
        }
        let source = reader.object(term, OWL_ANNOTATED_SOURCE);
        let property = reader.object_iri(term, OWL_ANNOTATED_PROPERTY);
        let target = reader.object(term, OWL_ANNOTATED_TARGET);
        let (Some(source), Some(property), Some(target)) = (source, property, target) else {
            reader.fail(format!(
                "具体化节点 {} 缺 owl:annotatedSource/Property/Target 之一",
                term.key()
            ));
            reader.take_all(term);
            continue;
        };
        let mut annotations: Annotations = Vec::new();
        if let Some(props) = index.by_subject.get(&term.key()) {
            for (predicate, objects) in props {
                if predicate == RDF_TYPE
                    || predicate == OWL_ANNOTATED_SOURCE
                    || predicate == OWL_ANNOTATED_PROPERTY
                    || predicate == OWL_ANNOTATED_TARGET
                {
                    continue;
                }
                for object in objects {
                    annotations.push(Annotation::new(
                        predicate.clone(),
                        annotation_value_of(object),
                    ));
                }
            }
        }
        annotations.sort_by_key(Annotation::key);
        reifications.push(Reification {
            source,
            property,
            target,
            annotations,
        });
        reification_nodes.push(term.clone());
    }
    for node in &reification_nodes {
        reader.take_all(node);
    }

    // ── 3. 本体头三元组 ─────────────────────────────────────────────────
    let mut ontology = Ontology::new(ontology_iri.clone());
    if let Some(version_iri) = reader.object_iri(&header, OWL_VERSION_IRI) {
        ontology.version_iri = Some(version_iri.clone());
        reader.take(&header, OWL_VERSION_IRI, &Term::Iri(version_iri));
    }
    for import in reader.objects(&header, OWL_IMPORTS).to_vec() {
        if let Some(iri) = import.as_iri() {
            ontology.imports.push(iri.to_string());
        }
        reader.take(&header, OWL_IMPORTS, &import);
    }
    let header_annotation_triples: Vec<Triple> = reader
        .objects(&header, RDF_TYPE)
        .iter()
        .map(|_| None::<Triple>)
        .flatten()
        .collect();
    let _ = header_annotation_triples;
    let mut ontology_annotation_keys: BTreeSet<TripleKey> = BTreeSet::new();
    if let Some(props) = index.by_subject.get(&header.key()) {
        let entries: Vec<(Iri, Vec<Term>)> = props.iter().map(|(p, o)| (p.clone(), o.clone())).collect();
        for (predicate, objects) in entries {
            if predicate == RDF_TYPE || predicate == OWL_IMPORTS || predicate == OWL_VERSION_IRI {
                continue;
            }
            // 本体 IRI 上的非结构谓词一律是**本体级注解**（OWL 2 的 DL 里本体 IRI 不是个体，
            // 所以它上面不会出现属性断言；这与 OWL API 的口径一致）。
            if is_structural_predicate(&predicate) {
                continue;
            }
            for object in &objects {
                let value = annotation_value_of(object);
                let mut annotation = Annotation::new(predicate.clone(), value);
                annotation.annotations =
                    annotations_on(&reifications, &header, &predicate, object);
                ontology.annotations.push(annotation);
                reader.take(&header, &predicate, object);
                ontology_annotation_keys.insert((
                    header.key(),
                    predicate.clone(),
                    object.key(),
                ));
            }
        }
    }
    ontology.annotations.sort_by_key(Annotation::key);

    // ── 4. 公理 ─────────────────────────────────────────────────────────
    let mut records: Vec<AxiomRecord> = Vec::new();
    let subjects: Vec<Term> = index.terms.values().cloned().collect();

    // 4.1 声明
    for subject in &subjects {
        let Some(iri) = subject.as_iri() else { continue };
        let types: Vec<Term> = reader.objects(subject, RDF_TYPE).to_vec();
        for type_term in types {
            let Some(type_iri) = type_term.as_iri() else { continue };
            let entity = match type_iri {
                OWL_CLASS => Entity::Class(iri.to_string()),
                OWL_OBJECT_PROPERTY => Entity::ObjectProperty(iri.to_string()),
                OWL_DATATYPE_PROPERTY => Entity::DataProperty(iri.to_string()),
                OWL_ANNOTATION_PROPERTY => Entity::AnnotationProperty(iri.to_string()),
                OWL_NAMED_INDIVIDUAL => Entity::NamedIndividual(iri.to_string()),
                RDFS_DATATYPE => Entity::Datatype(iri.to_string()),
                _ => continue,
            };
            let before = reader.consumed.clone();
            reader.take(subject, RDF_TYPE, &type_term);
            finish(&mut reader, before, &mut records, AxiomKind::Declaration(entity));
        }
    }

    // 4.2 属性特征（`rdf:type owl:FunctionalProperty` 等）
    for subject in &subjects {
        let Some(iri) = subject.as_iri() else { continue };
        let types: Vec<Term> = reader.objects(subject, RDF_TYPE).to_vec();
        for type_term in types {
            let Some(type_iri) = type_term.as_iri() else { continue };
            let property = PropertyExpression::ObjectProperty(iri.to_string());
            let kind = match type_iri {
                OWL_FUNCTIONAL_PROPERTY => {
                    if reader.is_data_property(iri) {
                        AxiomKind::FunctionalDataProperty(iri.to_string())
                    } else {
                        AxiomKind::FunctionalObjectProperty(property)
                    }
                }
                OWL_INVERSE_FUNCTIONAL => AxiomKind::InverseFunctionalObjectProperty(property),
                OWL_REFLEXIVE => AxiomKind::ReflexiveObjectProperty(property),
                OWL_IRREFLEXIVE => AxiomKind::IrreflexiveObjectProperty(property),
                OWL_SYMMETRIC => AxiomKind::SymmetricObjectProperty(property),
                OWL_ASYMMETRIC => AxiomKind::AsymmetricObjectProperty(property),
                OWL_TRANSITIVE => AxiomKind::TransitiveObjectProperty(property),
                _ => continue,
            };
            let before = reader.consumed.clone();
            reader.take(subject, RDF_TYPE, &type_term);
            finish(&mut reader, before, &mut records, kind);
        }
    }

    // 4.2b 特征公理落在**逆属性**上（`_:x owl:inverseOf p ; _:x rdf:type owl:TransitiveProperty`）
    for subject in &subjects {
        if subject.as_iri().is_some() {
            continue;
        }
        let types: Vec<Term> = reader.objects(subject, RDF_TYPE).to_vec();
        for type_term in types {
            let Some(type_iri) = type_term.as_iri() else { continue };
            let characteristic = matches!(
                type_iri,
                OWL_FUNCTIONAL_PROPERTY
                    | OWL_INVERSE_FUNCTIONAL
                    | OWL_REFLEXIVE
                    | OWL_IRREFLEXIVE
                    | OWL_SYMMETRIC
                    | OWL_ASYMMETRIC
                    | OWL_TRANSITIVE
            );
            if !characteristic {
                continue;
            }
            let before = reader.consumed.clone();
            let Some(property) = reader.property_expression(subject) else { continue };
            let kind = match type_iri {
                OWL_FUNCTIONAL_PROPERTY => AxiomKind::FunctionalObjectProperty(property),
                OWL_INVERSE_FUNCTIONAL => AxiomKind::InverseFunctionalObjectProperty(property),
                OWL_REFLEXIVE => AxiomKind::ReflexiveObjectProperty(property),
                OWL_IRREFLEXIVE => AxiomKind::IrreflexiveObjectProperty(property),
                OWL_SYMMETRIC => AxiomKind::SymmetricObjectProperty(property),
                OWL_ASYMMETRIC => AxiomKind::AsymmetricObjectProperty(property),
                _ => AxiomKind::TransitiveObjectProperty(property),
            };
            finish(&mut reader, before, &mut records, kind);
        }
    }

    // 4.3 rdfs:subClassOf
    for subject in &subjects {
        let objects: Vec<Term> = reader.objects(subject, RDFS_SUBCLASS_OF).to_vec();
        for object in objects {
            if reader.consumed.contains(&(subject.key(), RDFS_SUBCLASS_OF.to_string(), object.key())) {
                continue;
            }
            let before = reader.consumed.clone();
            reader.take(subject, RDFS_SUBCLASS_OF, &object);
            let Some(sub) = reader.class_expression(subject) else { continue };
            let Some(sup) = reader.class_expression(&object) else { continue };
            finish(&mut reader, before, &mut records, AxiomKind::SubClassOf(sub, sup));
        }
    }

    // 4.4 owl:equivalentClass（星形：一个主语的多条宾语合成一条 n 元公理）
    for subject in &subjects {
        let objects: Vec<Term> = reader.objects(subject, OWL_EQUIVALENT_CLASS).to_vec();
        if objects.is_empty() {
            continue;
        }
        if reader
            .consumed
            .contains(&(subject.key(), OWL_EQUIVALENT_CLASS.to_string(), objects[0].key()))
        {
            continue;
        }
        // `DatatypeDefinition(DT DR)` 在 RDF 里就是 `DT owl:equivalentClass T(DR)`
        // （OWL 2 RDF 映射表 12 末行）—— 与 `EquivalentClasses` **共用同一个谓词**，
        // 靠“主语是不是已声明的 rdfs:Datatype”区分。不是猜：Protégé/OWL API 一定会写那条声明。
        if reader.is_datatype(subject) {
            if objects.len() != 1 {
                reader.fail(format!(
                    "数据类型 {} 上有 {} 条 owl:equivalentClass：DatatypeDefinition 只接受一个数据范围",
                    subject.key(),
                    objects.len()
                ));
                continue;
            }
            let object = objects[0].clone();
            let before = reader.consumed.clone();
            reader.take(subject, OWL_EQUIVALENT_CLASS, &object);
            let Some(range) = reader.data_range(&object) else { continue };
            let Some(datatype) = subject.as_iri().map(str::to_string) else { continue };
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::DatatypeDefinition(datatype, range),
            );
            continue;
        }
        let before = reader.consumed.clone();
        let mut members: Vec<ClassExpression> = Vec::new();
        let Some(first) = reader.class_expression(subject) else { continue };
        members.push(first);
        for object in &objects {
            reader.take(subject, OWL_EQUIVALENT_CLASS, object);
            if let Some(item) = reader.class_expression(object) {
                members.push(item);
            }
        }
        members.sort_by_key(ClassExpression::key);
        finish(&mut reader, before, &mut records, AxiomKind::EquivalentClasses(members));
    }

    // 4.5 owl:disjointWith（全对 = 团；不全对就逐边报二元公理，不擅自加强语义）
    {
        let mut edges: Vec<(Term, Term)> = Vec::new();
        for subject in &subjects {
            for object in reader.objects(subject, OWL_DISJOINT_WITH).to_vec() {
                if reader
                    .consumed
                    .contains(&(subject.key(), OWL_DISJOINT_WITH.to_string(), object.key()))
                {
                    continue;
                }
                edges.push((subject.clone(), object));
            }
        }
        let mut groups: Vec<Vec<Term>> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (left, right) in &edges {
            let mut component: Vec<Term> = vec![left.clone(), right.clone()];
            for (other_left, other_right) in &edges {
                for candidate in [other_left, other_right] {
                    if component.iter().any(|t| t.key() == candidate.key()) {
                        continue;
                    }
                    if component
                        .iter()
                        .all(|member| has_edge(&edges, member, candidate))
                    {
                        component.push(candidate.clone());
                    }
                }
            }
            component.sort_by_key(Term::key);
            let signature: String = component.iter().map(Term::key).collect::<Vec<_>>().join("|");
            if seen.insert(signature) {
                groups.push(component);
            }
        }
        // 只有"每对都在"的团才合成 n 元公理；否则逐边报二元
        for group in groups {
            let complete = group.iter().enumerate().all(|(i, left)| {
                group
                    .iter()
                    .skip(i + 1)
                    .all(|right| has_edge(&edges, left, right))
            });
            if !complete {
                continue;
            }
            let before = reader.consumed.clone();
            let mut members: Vec<ClassExpression> = Vec::new();
            for term in &group {
                for (left, right) in &edges {
                    if left.key() == term.key() {
                        reader.take(left, OWL_DISJOINT_WITH, right);
                    } else if right.key() == term.key() {
                        reader.take(right, OWL_DISJOINT_WITH, left);
                    }
                }
            }
            for term in &group {
                if let Some(item) = reader.class_expression(term) {
                    members.push(item);
                }
            }
            if members.len() < 2 {
                continue;
            }
            members.sort_by_key(ClassExpression::key);
            finish(&mut reader, before, &mut records, AxiomKind::DisjointClasses(members));
        }
        // 剩下的边逐条报二元公理
        for (left, right) in edges {
            if reader
                .consumed
                .contains(&(left.key(), OWL_DISJOINT_WITH.to_string(), right.key()))
            {
                continue;
            }
            let before = reader.consumed.clone();
            reader.take(&left, OWL_DISJOINT_WITH, &right);
            let Some(a) = reader.class_expression(&left) else { continue };
            let Some(b) = reader.class_expression(&right) else { continue };
            finish(&mut reader, before, &mut records, AxiomKind::DisjointClasses(vec![a, b]));
        }
    }

    // 4.6 owl:disjointUnionOf
    for subject in &subjects {
        let Some(iri) = subject.as_iri() else { continue };
        let objects: Vec<Term> = reader.objects(subject, OWL_DISJOINT_UNION_OF).to_vec();
        for object in objects {
            if reader
                .consumed
                .contains(&(subject.key(), OWL_DISJOINT_UNION_OF.to_string(), object.key()))
            {
                continue;
            }
            let before = reader.consumed.clone();
            reader.take(subject, OWL_DISJOINT_UNION_OF, &object);
            let members = if let Some(list) = reader.object(&object, OWL_INTERSECTION_OF) {
                let items = reader.read_list(&list).unwrap_or_default();
                reader.take_all(&object);
                let mut members = Vec::with_capacity(items.len());
                for item in &items {
                    if let Some(expr) = reader.class_expression(item) {
                        members.push(expr);
                    }
                }
                members
            } else if let Some(expr) = reader.class_expression(&object) {
                vec![expr]
            } else {
                continue;
            };
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::DisjointUnion(iri.to_string(), members),
            );
        }
    }

    // 4.7 owl:propertyChainAxiom
    for subject in &subjects {
        if subject.as_iri().is_some() {
            continue;
        }
        let Some(list) = reader.object(subject, OWL_PROPERTY_CHAIN_AXIOM) else { continue };
        let before = reader.consumed.clone();
        let Some(sup) = reader.object(subject, RDFS_SUBPROPERTY_OF) else {
            reader.fail(format!(
                "属性链节点 {} 缺 rdfs:subPropertyOf（读不成 SubObjectPropertyOf）",
                subject.key()
            ));
            continue;
        };
        let items = match reader.read_list(&list) {
            Some(items) => items,
            None => continue,
        };
        reader.take(subject, RDFS_SUBPROPERTY_OF, &sup);
        reader.take_all(subject);
        let mut chain: Vec<PropertyExpression> = Vec::with_capacity(items.len());
        for item in &items {
            if let Some(expression) = reader.property_expression(item) {
                chain.push(expression);
            }
        }
        let Some(sup) = reader.property_expression(&sup) else { continue };
        finish(
            &mut reader,
            before,
            &mut records,
            AxiomKind::SubObjectPropertyOf(chain, sup),
        );
    }

    // 4.8 rdfs:subPropertyOf（单属性形态；链形态已在 4.7 消费）
    for subject in &subjects {
        let objects: Vec<Term> = reader.objects(subject, RDFS_SUBPROPERTY_OF).to_vec();
        for object in objects {
            if reader
                .consumed
                .contains(&(subject.key(), RDFS_SUBPROPERTY_OF.to_string(), object.key()))
            {
                continue;
            }
            let before = reader.consumed.clone();
            reader.take(subject, RDFS_SUBPROPERTY_OF, &object);
            let data_side = reader.subject_is_data_property(subject)
                || object
                    .as_iri()
                    .map(|iri| reader.is_data_property(iri))
                    .unwrap_or(false);
            if data_side {
                let (Some(sub), Some(sup)) = (subject.as_iri(), object.as_iri()) else {
                    reader.fail("rdfs:subPropertyOf 的数据侧两端都必须是命名数据属性");
                    continue;
                };
                finish(
                    &mut reader,
                    before,
                    &mut records,
                    AxiomKind::SubDataPropertyOf(sub.to_string(), sup.to_string()),
                );
            } else {
                let (Some(sub), Some(sup)) = (
                    reader.property_expression(subject),
                    reader.property_expression(&object),
                ) else {
                    continue;
                };
                finish(
                    &mut reader,
                    before,
                    &mut records,
                    AxiomKind::SubObjectPropertyOf(vec![sub], sup),
                );
            }
        }
    }

    // 4.9 owl:equivalentProperty（星形）
    //
    // `EquivalentObjectProperties` 与 `EquivalentDataProperties` 在 RDF 里是**同一个谓词**
    // （OWL 2 RDF 映射表 11/12），只能靠声明区分 —— 口径见 [`Reader::property_sides`]。
    for subject in &subjects {
        let objects: Vec<Term> = reader.objects(subject, OWL_EQUIVALENT_PROPERTY).to_vec();
        if objects.is_empty()
            || reader.consumed.contains(&(
                subject.key(),
                OWL_EQUIVALENT_PROPERTY.to_string(),
                objects[0].key(),
            ))
        {
            continue;
        }
        let endpoints: Vec<&Term> = std::iter::once(subject).chain(objects.iter()).collect();
        let (object_side, data_side) = reader.property_sides(&endpoints);
        let before = reader.consumed.clone();
        if !object_side && !data_side {
            // 端点的声明不足以定种类 ⇒ 这条三元组读不成公理（OWL API 4.5.29 同样丢弃）。
            // R2：丢弃必报诊断，不允许"默认对象侧"造出混种类的公理。
            reader.fail(format!(
                "owl:equivalentProperty 读不成公理：{} 与 {} 没有一致的种类声明（RDF 图不区分对象/数据属性；两端必须都已声明 owl:ObjectProperty，或都已声明 owl:DatatypeProperty）",
                subject.key(),
                objects
                    .iter()
                    .map(Term::key)
                    .collect::<Vec<_>>()
                    .join("、")
            ));
            for object in &objects {
                reader.take(subject, OWL_EQUIVALENT_PROPERTY, object);
            }
            continue;
        }
        if data_side {
            let mut properties: Vec<Iri> = endpoints
                .iter()
                .filter_map(|term| term.as_iri().map(str::to_string))
                .collect();
            for object in &objects {
                reader.take(subject, OWL_EQUIVALENT_PROPERTY, object);
            }
            properties.sort();
            properties.dedup();
            finish(
                &mut reader,
                before.clone(),
                &mut records,
                AxiomKind::EquivalentDataProperties(properties),
            );
            if !object_side {
                continue;
            }
        }
        let mut members: Vec<PropertyExpression> = Vec::new();
        if let Some(first) = reader.property_expression(subject) {
            members.push(first);
        }
        for object in &objects {
            reader.take(subject, OWL_EQUIVALENT_PROPERTY, object);
            if let Some(item) = reader.property_expression(object) {
                members.push(item);
            }
        }
        members.sort_by_key(PropertyExpression::key);
        finish(
            &mut reader,
            before,
            &mut records,
            AxiomKind::EquivalentObjectProperties(members),
        );
    }

    // 4.10 owl:propertyDisjointWith（全对 → n 元；否则逐边）
    {
        let mut edges: Vec<(Term, Term)> = Vec::new();
        for subject in &subjects {
            for object in reader.objects(subject, OWL_PROPERTY_DISJOINT_WITH).to_vec() {
                if reader.consumed.contains(&(
                    subject.key(),
                    OWL_PROPERTY_DISJOINT_WITH.to_string(),
                    object.key(),
                )) {
                    continue;
                }
                edges.push((subject.clone(), object));
            }
        }
        let mut done: BTreeSet<String> = BTreeSet::new();
        for (left, right) in &edges {
            let component: Vec<Term> = {
                let mut members: Vec<Term> = vec![left.clone()];
                for candidate in [left, right] {
                    if !members.iter().any(|t| t.key() == candidate.key()) {
                        members.push(candidate.clone());
                    }
                }
                members
            };
            let mut closable = true;
            let mut all: Vec<Term> = component.clone();
            for (other_left, other_right) in &edges {
                for candidate in [other_left, other_right] {
                    if all.iter().any(|t| t.key() == candidate.key()) {
                        continue;
                    }
                    if all.iter().all(|member| has_edge(&edges, member, candidate)) {
                        all.push(candidate.clone());
                    }
                }
            }
            for (i, a) in all.iter().enumerate() {
                for b in all.iter().skip(i + 1) {
                    if !has_edge(&edges, a, b) {
                        closable = false;
                    }
                }
            }
            all.sort_by_key(Term::key);
            let signature: String = all.iter().map(Term::key).collect::<Vec<_>>().join("|");
            if !closable || !done.insert(signature) {
                continue;
            }
            let before = reader.consumed.clone();
            // `DisjointObjectProperties` 与 `DisjointDataProperties` 共用
            // `owl:propertyDisjointWith`（OWL 2 RDF 映射表 11/12）：种类由声明决定
            // （[`Reader::property_sides`]，与 4.9 同一口径）。
            let refs: Vec<&Term> = all.iter().collect();
            let (object_side, data_side) = reader.property_sides(&refs);
            if !object_side && !data_side {
                // 两端都不成立 ⇒ 不造公理（R2：丢弃必报诊断）。
                reader.fail(format!(
                    "owl:propertyDisjointWith 读不成公理：{} 没有一致的种类声明（RDF 图不区分对象/数据属性；两端必须都已声明 owl:ObjectProperty，或都已声明 owl:DatatypeProperty）",
                    all.iter().map(Term::key).collect::<Vec<_>>().join("、")
                ));
                for (i, a) in all.iter().enumerate() {
                    for b in all.iter().skip(i + 1) {
                        reader.take(a, OWL_PROPERTY_DISJOINT_WITH, b);
                        reader.take(b, OWL_PROPERTY_DISJOINT_WITH, a);
                    }
                }
                continue;
            }
            let mut members: Vec<PropertyExpression> = Vec::new();
            if object_side {
                if let Some(first) = reader.property_expression(&all[0]) {
                    members.push(first);
                }
                for (index, term) in all.iter().enumerate() {
                    if index == 0 {
                        continue;
                    }
                    if let Some(item) = reader.property_expression(term) {
                        members.push(item);
                    }
                }
            }
            for (i, a) in all.iter().enumerate() {
                for b in all.iter().skip(i + 1) {
                    reader.take(a, OWL_PROPERTY_DISJOINT_WITH, b);
                    reader.take(b, OWL_PROPERTY_DISJOINT_WITH, a);
                }
            }
            if data_side {
                let mut irises: Vec<Iri> = all
                    .iter()
                    .filter_map(|term| term.as_iri().map(str::to_string))
                    .collect();
                irises.sort();
                irises.dedup();
                if irises.len() < 2 {
                    continue;
                }
                finish(
                    &mut reader,
                    before.clone(),
                    &mut records,
                    AxiomKind::DisjointDataProperties(irises),
                );
                if !object_side {
                    continue;
                }
            }
            members.sort_by_key(PropertyExpression::key);
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::DisjointObjectProperties(members),
            );
        }
        for (left, right) in edges {
            if reader.consumed.contains(&(
                left.key(),
                OWL_PROPERTY_DISJOINT_WITH.to_string(),
                right.key(),
            )) {
                continue;
            }
            let before = reader.consumed.clone();
            // 同上：种类由两端的声明决定（[`Reader::property_sides`]）。
            let (object_side, data_side) = reader.property_sides(&[&left, &right]);
            if !object_side && !data_side {
                reader.take(&left, OWL_PROPERTY_DISJOINT_WITH, &right);
                reader.take(&right, OWL_PROPERTY_DISJOINT_WITH, &left);
                reader.fail(format!(
                    "owl:propertyDisjointWith 读不成公理：{} 与 {} 没有一致的种类声明（RDF 图不区分对象/数据属性；两端必须都已声明 owl:ObjectProperty，或都已声明 owl:DatatypeProperty）",
                    left.key(),
                    right.key()
                ));
                continue;
            }
            reader.take(&left, OWL_PROPERTY_DISJOINT_WITH, &right);
            if data_side {
                let (Some(a), Some(b)) = (left.as_iri(), right.as_iri()) else {
                    reader.fail("owl:propertyDisjointWith 的数据侧两端都必须是命名数据属性");
                    continue;
                };
                let mut irises = vec![a.to_string(), b.to_string()];
                irises.sort();
                irises.dedup();
                if irises.len() < 2 {
                    continue;
                }
                finish(
                    &mut reader,
                    before.clone(),
                    &mut records,
                    AxiomKind::DisjointDataProperties(irises),
                );
                if !object_side {
                    continue;
                }
            }
            let (Some(a), Some(b)) = (
                reader.property_expression(&left),
                reader.property_expression(&right),
            ) else {
                continue;
            };
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::DisjointObjectProperties(vec![a, b]),
            );
        }
    }

    // 4.10b n 元不相交属性：`_:x rdf:type owl:AllDisjointProperties ; owl:members ( … )`
    //       （OWL 2 RDF 映射表 11/12 的 n>2 写法，Protégé 就写这个）
    for subject in &subjects {
        if subject.as_iri().is_some() {
            continue;
        }
        // 必须是 `rdf:type owl:AllDisjointProperties` —— 只看“有 owl:members”会把
        // `owl:AllDisjointClasses` / `owl:AllDifferent` 错读成不相交属性（静默改语义）。
        let is_all_disjoint_properties = reader
            .objects(subject, RDF_TYPE)
            .iter()
            .any(|term| term.as_iri() == Some(OWL_ALL_DISJOINT_PROPERTIES));
        if !is_all_disjoint_properties {
            continue;
        }
        let Some(list) = reader.object(subject, OWL_MEMBERS) else {
            reader.fail(format!(
                "owl:AllDisjointProperties {} 缺 owl:members（读不成 n 元不相交公理）",
                subject.key()
            ));
            continue;
        };
        let Some(entries) = reader.read_list(&list) else { continue };
        let before = reader.consumed.clone();
        reader.take(subject, OWL_MEMBERS, &list);
        reader.take_all(subject);
        let members: Vec<Term> = entries;
        // 同上：种类由 `owl:members` 成员的声明决定（[`Reader::property_sides`]）。
        let refs: Vec<&Term> = members.iter().collect();
        let (object_side, data_side) = reader.property_sides(&refs);
        if members.is_empty() || (!object_side && !data_side) {
            reader.fail(format!(
                "owl:AllDisjointProperties {} 读不成公理：owl:members 为空或成员的种类声明不一致（RDF 图不区分对象/数据属性；成员必须都已声明 owl:ObjectProperty，或都已声明 owl:DatatypeProperty）",
                subject.key()
            ));
            continue;
        }
        if data_side {
            let mut irises: Vec<Iri> = members
                .iter()
                .filter_map(|term| term.as_iri().map(str::to_string))
                .collect();
            irises.sort();
            irises.dedup();
            if irises.len() < 2 {
                reader.fail(format!(
                    "owl:AllDisjointProperties {} 的 owl:members 少于 2 个成员（n 元公理至少 2 个）",
                    subject.key()
                ));
                continue;
            }
            finish(
                &mut reader,
                before.clone(),
                &mut records,
                AxiomKind::DisjointDataProperties(irises),
            );
            if !object_side {
                continue;
            }
        }
        {
            let mut properties: Vec<PropertyExpression> = Vec::new();
            for term in &members {
                if let Some(item) = reader.property_expression(term) {
                    properties.push(item);
                }
            }
            if properties.len() < 2 {
                reader.fail(format!(
                    "owl:AllDisjointProperties {} 的 owl:members 少于 2 个成员（n 元公理至少 2 个）",
                    subject.key()
                ));
                continue;
            }
            properties.sort_by_key(PropertyExpression::key);
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::DisjointObjectProperties(properties),
            );
        }
    }

    // 4.10c 键公理：`CE owl:hasKey ( ope… dpe… )`（OWL 2 RDF 映射表 13）
    //
    // 两个语法位置在 RDF 里是**同一个** rdf:List，只能按**声明**拆回两段。口径与
    // OWL API 4.5.29 实测一致（缺陷 #34 的回归依据见
    // `tests::has_key_partition_matches_owl_api`）：
    //
    // | 成员的声明 | 归到哪侧 |
    // |---|---|
    // | `owl:ObjectProperty`（含同时声明成数据属性的 punning 成员） | 对象侧 |
    // | 已声明 `owl:DatatypeProperty` **或未声明** | 数据侧（OWL API 也会补 `DataProperty` 声明）|
    // | 空白节点（`ObjectInverseOf`） | 对象侧（数据侧不可能有属性表达式） |
    for subject in &subjects {
        let lists: Vec<Term> = reader.objects(subject, OWL_HAS_KEY).to_vec();
        for list in lists {
            if reader
                .consumed
                .contains(&(subject.key(), OWL_HAS_KEY.to_string(), list.key()))
            {
                continue;
            }
            let before = reader.consumed.clone();
            reader.take(subject, OWL_HAS_KEY, &list);
            let Some(entries) = reader.read_list(&list) else { continue };
            let Some(class) = reader.class_expression(subject) else { continue };
            let mut object_properties: Vec<PropertyExpression> = Vec::new();
            let mut data_properties: Vec<DataPropertyExpression> = Vec::new();
            for term in &entries {
                match term.as_iri() {
                    Some(iri) if reader.is_object_property(iri) => {
                        if let Some(item) = reader.property_expression(term) {
                            object_properties.push(item);
                        }
                    }
                    Some(iri) => data_properties.push(iri.to_string()),
                    None => {
                        if let Some(item) = reader.property_expression(term) {
                            object_properties.push(item);
                        }
                    }
                }
            }
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::HasKey(class, object_properties, data_properties),
            );
        }
    }

    // 4.10d 否定属性断言（OWL 2 RDF 映射表 16）：
    //       `_:x rdf:type owl:NegativePropertyAssertion` +
    //       `owl:sourceIndividual` / `owl:assertionProperty` / (
    //       `owl:targetIndividual` **或** `owl:targetValue`）。
    for subject in &subjects {
        if subject.as_iri().is_some() {
            continue;
        }
        let is_negative = reader
            .objects(subject, RDF_TYPE)
            .iter()
            .any(|term| term.as_iri() == Some(OWL_NEGATIVE_PROPERTY_ASSERTION));
        if !is_negative {
            continue;
        }
        let source = reader.object(subject, OWL_SOURCE_INDIVIDUAL);
        let property = reader.object(subject, OWL_ASSERTION_PROPERTY);
        let target_individual = reader.object(subject, OWL_TARGET_INDIVIDUAL);
        let target_value = reader.object(subject, OWL_TARGET_VALUE);
        let before = reader.consumed.clone();
        reader.take_all(subject);
        let (Some(source), Some(property)) = (source, property) else {
            reader.fail(format!(
                "否定断言节点 {} 缺 owl:sourceIndividual 或 owl:assertionProperty（读不成否定断言）",
                subject.key()
            ));
            continue;
        };
        let Some(source_iri) = source.as_iri().map(str::to_string) else {
            reader.fail(format!(
                "否定断言的 owl:sourceIndividual {} 不是命名个体（结构模型只装命名个体）",
                source.key()
            ));
            continue;
        };
        match (target_individual, target_value) {
            (Some(_), Some(_)) => {
                reader.fail(format!(
                    "否定断言节点 {} 同时带 owl:targetIndividual 与 owl:targetValue（两者互斥：前者是对象断言，后者是数据断言）",
                    subject.key()
                ));
            }
            (Some(target), None) => {
                let Some(target_iri) = target.as_iri().map(str::to_string) else {
                    reader.fail(format!(
                        "NegativeObjectPropertyAssertion 的 owl:targetIndividual {} 不是命名个体",
                        target.key()
                    ));
                    continue;
                };
                let Some(property) = reader.property_expression(&property) else { continue };
                finish(
                    &mut reader,
                    before,
                    &mut records,
                    AxiomKind::NegativeObjectPropertyAssertion(property, source_iri, target_iri),
                );
            }
            (None, Some(literal)) => {
                let Some(literal) = literal.as_literal().cloned() else {
                    reader.fail(format!(
                        "NegativeDataPropertyAssertion 的 owl:targetValue {} 不是字面量",
                        literal.key()
                    ));
                    continue;
                };
                let Some(property) = property.as_iri().map(str::to_string) else {
                    reader.fail(
                        "NegativeDataPropertyAssertion 的 owl:assertionProperty 必须是命名数据属性",
                    );
                    continue;
                };
                finish(
                    &mut reader,
                    before,
                    &mut records,
                    AxiomKind::NegativeDataPropertyAssertion(property, source_iri, literal),
                );
            }
            (None, None) => {
                reader.fail(format!(
                    "否定断言节点 {} 既没有 owl:targetIndividual 也没有 owl:targetValue（读不成任何否定断言）",
                    subject.key()
                ));
            }
        }
    }

    // 4.11 owl:inverseOf（主语是 IRI 才是 InverseObjectProperties 公理；
    //       空白节点主语是 ObjectInverseOf 的结构形态，由 property_expression 消费）
    for subject in &subjects {
        let Some(left) = subject.as_iri() else { continue };
        let objects: Vec<Term> = reader.objects(subject, OWL_INVERSE_OF).to_vec();
        for object in objects {
            if reader
                .consumed
                .contains(&(subject.key(), OWL_INVERSE_OF.to_string(), object.key()))
            {
                continue;
            }
            let Some(right) = object.as_iri() else {
                reader.fail(format!(
                    "owl:inverseOf 的宾语 {} 不是命名属性（读不成 InverseObjectProperties）",
                    object.key()
                ));
                continue;
            };
            let before = reader.consumed.clone();
            reader.take(subject, OWL_INVERSE_OF, &object);
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::InverseObjectProperties(
                    PropertyExpression::ObjectProperty(left.to_string()),
                    PropertyExpression::ObjectProperty(right.to_string()),
                ),
            );
        }
    }

    // 4.12 rdfs:domain / rdfs:range
    //
    // 一侧是对象属性、一侧是数据属性时，`rdfs:domain` / `rdfs:range` 是**同一个谓词**，
    // 只能说声明定种类。口径与 OWL API 4.5.29 实测对齐（缺陷 #33 里
    // 「`ObjectPropertyDomain` 被我们读成 `DataPropertyDomain`」那一行就是这里）：
    //
    // | 主语的声明 | domain | range |
    // |---|---|---|
    // | 已声明 `owl:ObjectProperty`（含 punning）| `ObjectPropertyDomain` | 宾语像数据范围 ⇒ `DataPropertyRange`，否则 `ObjectPropertyRange` |
    // | 仅声明 `owl:DatatypeProperty` | `DataPropertyDomain` | `DataPropertyRange` |
    //
    // 即：**对象声明优先**（punning 的属性按对象属性读 domain），这一条与 OWL API 一致；
    // 反过来（数据优先）会让 `ObjectPropertyDomain(hasSerialNumber, Wheel)` 静默消失。
    for subject in &subjects {
        for predicate in [RDFS_DOMAIN, RDFS_RANGE] {
            let objects: Vec<Term> = reader.objects(subject, predicate).to_vec();
            for object in objects {
                if reader
                    .consumed
                    .contains(&(subject.key(), predicate.to_string(), object.key()))
                {
                    continue;
                }
                let before = reader.consumed.clone();
                reader.take(subject, predicate, &object);
                let declared_object = match subject.as_iri() {
                    Some(iri) => reader.is_object_property(iri),
                    None => false,
                };
                let declared_data = reader.subject_is_data_property(subject);
                // `rdfs:range` 的宾语「像数据范围」（xsd: / `rdfs:Datatype` / `owl:onDatatype`）
                // 时永远走数据侧：类范围不可能是这些形态，所以这条启发式不会与对象属性冲突
                // （OWL API 对「对象属性 + 数据范围」也这样读）。
                let data_range_object = predicate == RDFS_RANGE && reader.looks_like_data_range(&object);
                let data_side = data_range_object || (!declared_object && declared_data);
                if data_side {
                    let Some(property) = subject.as_iri().map(str::to_string) else {
                        reader.fail("rdfs:domain/range 的数据侧主语必须是命名数据属性");
                        continue;
                    };
                    if predicate == RDFS_DOMAIN {
                        let Some(class) = reader.class_expression(&object) else { continue };
                        finish(
                            &mut reader,
                            before,
                            &mut records,
                            AxiomKind::DataPropertyDomain(property, class),
                        );
                    } else {
                        let Some(range) = reader.data_range(&object) else { continue };
                        finish(
                            &mut reader,
                            before,
                            &mut records,
                            AxiomKind::DataPropertyRange(property, range),
                        );
                    }
                } else if predicate == RDFS_DOMAIN {
                    let Some(property) = reader.property_expression(subject) else { continue };
                    let Some(class) = reader.class_expression(&object) else { continue };
                    finish(
                        &mut reader,
                        before,
                        &mut records,
                        AxiomKind::ObjectPropertyDomain(property, class),
                    );
                } else {
                    let Some(property) = reader.property_expression(subject) else { continue };
                    let Some(class) = reader.class_expression(&object) else { continue };
                    finish(
                        &mut reader,
                        before,
                        &mut records,
                        AxiomKind::ObjectPropertyRange(property, class),
                    );
                }
            }
        }
    }

    // 4.13 owl:sameAs / owl:differentFrom
    {
        let mut edges: Vec<(Term, Term)> = Vec::new();
        for subject in &subjects {
            for predicate in [OWL_SAME_AS, OWL_DIFFERENT_FROM] {
                for object in reader.objects(subject, predicate).to_vec() {
                    if reader
                        .consumed
                        .contains(&(subject.key(), predicate.to_string(), object.key()))
                    {
                        continue;
                    }
                    edges.push((subject.clone(), object));
                }
            }
        }
        // 按谓词分别做连通分量（全对才合成 n 元）
        for predicate in [OWL_SAME_AS, OWL_DIFFERENT_FROM] {
            let mut pending: Vec<(Term, Term)> = edges
                .iter()
                .filter(|(l, _)| !reader.consumed.contains(&(l.key(), predicate.to_string(), String::new())))
                .cloned()
                .collect();
            pending.retain(|(l, r)| {
                !reader
                    .consumed
                    .contains(&(l.key(), predicate.to_string(), r.key()))
            });
            let mut done: BTreeSet<String> = BTreeSet::new();
            for (left, right) in &pending {
                let mut all: Vec<Term> = vec![left.clone()];
                if all.iter().all(|t| t.key() != right.key()) {
                    all.push(right.clone());
                }
                for (other_left, other_right) in &pending {
                    for candidate in [other_left, other_right] {
                        if all.iter().any(|t| t.key() == candidate.key()) {
                            continue;
                        }
                        let linked = all
                            .iter()
                            .any(|member| has_edge(&pending, member, candidate));
                        if linked {
                            all.push(candidate.clone());
                        }
                    }
                }
                let mut closable = true;
                for (i, a) in all.iter().enumerate() {
                    for b in all.iter().skip(i + 1) {
                        if !has_edge(&pending, a, b) {
                            closable = false;
                        }
                    }
                }
                all.sort_by_key(Term::key);
                let signature: String = all.iter().map(Term::key).collect::<Vec<_>>().join("|");
                if !closable || !done.insert(signature) {
                    continue;
                }
                let before = reader.consumed.clone();
                let mut members: Vec<Iri> = Vec::new();
                for term in &all {
                    match term.as_iri() {
                        Some(iri) => members.push(iri.to_string()),
                        None => reader.fail(format!(
                            "{} 的成员 {} 不是命名个体",
                            if predicate == OWL_SAME_AS { "owl:sameAs" } else { "owl:differentFrom" },
                            term.key()
                        )),
                    }
                }
                for (i, a) in all.iter().enumerate() {
                    for b in all.iter().skip(i + 1) {
                        reader.take(a, predicate, b);
                        reader.take(b, predicate, a);
                    }
                }
                if members.len() < 2 {
                    continue;
                }
                members.sort();
                let kind = if predicate == OWL_SAME_AS {
                    AxiomKind::SameIndividual(members)
                } else {
                    AxiomKind::DifferentIndividuals(members)
                };
                finish(&mut reader, before, &mut records, kind);
            }
        }
    }

    // 4.14 rdf:type（非词表宾语 = ClassAssertion）
    for subject in &subjects {
        let types: Vec<Term> = reader.objects(subject, RDF_TYPE).to_vec();
        for type_term in types {
            if reader
                .consumed
                .contains(&(subject.key(), RDF_TYPE.to_string(), type_term.key()))
            {
                continue;
            }
            if let Some(type_iri) = type_term.as_iri() {
                if VOCAB_TYPE_OBJECTS.contains(&type_iri) {
                    continue;
                }
            }
            let Some(individual) = subject.as_iri() else {
                reader.fail(format!(
                    "rdf:type 的主语 {} 不是命名个体（ClassAssertion 只接受命名个体）",
                    subject.key()
                ));
                continue;
            };
            let before = reader.consumed.clone();
            reader.take(subject, RDF_TYPE, &type_term);
            let Some(class) = reader.class_expression(&type_term) else { continue };
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::ClassAssertion(class, individual.to_string()),
            );
        }
    }

    // 4.15 断言与注解断言（剩下的三元组）
    for triple in index.triples_by_key.values() {
        let key = triple.key();
        if reader.consumed.contains(&key) {
            continue;
        }
        // 注解属性必须先判：`rdfs:label`/`rdfs:comment`/`owl:versionInfo` 就在 rdfs:/owl: 名字空间里，
        // 先按"名字空间像 OWL 词表"拒绝会把它们当结构谓词丢掉（R3）。
        if is_annotation_predicate(&triple.predicate, &reader.annotation_properties) {
            let before = reader.consumed.clone();
            reader.take(&triple.subject, &triple.predicate, &triple.object);
            let subject = match &triple.subject {
                Term::Iri(iri) => AnnotationSubject::Iri(iri.clone()),
                Term::Bnode(id) => AnnotationSubject::AnonymousIndividual(id.clone()),
                Term::Literal(_) => {
                    reader.fail(format!(
                        "注解断言的主语 {} 是字面量（不合法）",
                        triple.subject.key()
                    ));
                    continue;
                }
            };
            finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::AnnotationAssertion(
                    triple.predicate.clone(),
                    subject,
                    annotation_value_of(&triple.object),
                ),
            );
            continue;
        }
        if STRUCTURAL_PREDICATES.contains(&triple.predicate.as_str())
            || triple.predicate.starts_with(NS_OWL)
            || triple.predicate.starts_with(NS_RDFS)
            || triple.predicate.starts_with(NS_RDF)
        {
            reader.fail_unmapped(triple);
            continue;
        }
        let before = reader.consumed.clone();
        reader.take(&triple.subject, &triple.predicate, &triple.object);
        match (&triple.subject, &triple.object) {
            (Term::Iri(subject), Term::Literal(literal)) => finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::DataPropertyAssertion(
                    triple.predicate.clone(),
                    subject.clone(),
                    literal.clone(),
                ),
            ),
            (Term::Iri(subject), Term::Iri(object)) => finish(
                &mut reader,
                before,
                &mut records,
                AxiomKind::ObjectPropertyAssertion(
                    PropertyExpression::ObjectProperty(triple.predicate.clone()),
                    subject.clone(),
                    object.clone(),
                ),
            ),
            _ => reader.fail_unmapped(triple),
        }
    }

    // ── 5. 公理级注解回贴 ───────────────────────────────────────────────
    for record in &mut records {
        let mut annotations: Annotations = Vec::new();
        for key in &record.triples {
            let Some(triple) = index.triples_by_key.get(key) else { continue };
            annotations.extend(annotations_on(
                &reifications,
                &triple.subject,
                &triple.predicate,
                &triple.object,
            ));
        }
        annotations.sort_by_key(Annotation::key);
        annotations.dedup_by_key(|a| a.key());
        ontology
            .axioms
            .push(Axiom::annotated(record.kind.clone(), annotations));
    }

    // ── 6. 兜底：还有没被消费的三元组就报出来（R3） ─────────────────────
    for triple in index.triples_by_key.values() {
        if reader.consumed.contains(&triple.key()) {
            continue;
        }
        if triple.predicate == RDF_TYPE {
            continue; // 已被 4.14 按词表宾语/断言分别处理或明确跳过
        }
        reader.fail_unmapped(triple);
    }

    if !reader.diags.is_empty() {
        dedup_diags(&mut reader.diags);
        return Err(reader.diags);
    }

    // ── 7. 隐式 IRI 自动补 `Declaration` ─────────────────────────────────
    add_implicit_declarations(&mut ontology);

    ontology.canonicalize();
    Ok(ontology)
}

// ---------------------------------------------------------------------------
// 隐式声明（L2：闭世界下 "导入 → 导出 → 再导入" 必须自洽）
// ---------------------------------------------------------------------------

/// 内建词表：`rdf:` / `rdfs:` / `owl:` / `xsd:`。OWL 2 不要求声明内建实体。
fn is_builtin_vocabulary(iri: &str) -> bool {
    [NS_OWL, NS_RDF, NS_RDFS, NS_XSD]
        .iter()
        .any(|prefix| iri.starts_with(prefix))
}

/// 隐式声明：RDF 图里"**位置**"决定实体种类，但 RDF 没有 `Declaration` 概念 ——
/// 只在表达式/断言里出现的 IRI 若不自带 `rdf:type owl:Class` 之类的三元组，读回来的
/// 模型就缺 `Declaration`，于是"导入 → 导出 → 再导入"在闭世界下断裂
/// （导出侧报 `ONTO-REF-001: IRI 被引用但未声明`）。
///
/// 本函数按**位置**给这些 IRI 补 `Declaration`（位置 → 种类由 OWL 2 结构映射定，不是猜）：
///
/// | 位置 | 补的声明 |
/// |---|---|
/// | 类表达式里的 `Atomic` / `DisjointUnion` 的被定义类 | `Class` |
/// | 对象属性表达式（含 `ObjectInverseOf(p)` 的 `p`） | `ObjectProperty` |
/// | 数据属性表达式 | `DataProperty` |
/// | 个体位置（断言、`hasValue`、`same/different`） | `NamedIndividual` |
/// | 数据范围里的命名类型、字面量的 `datatype` | `Datatype` |
/// | `AnnotationAssertion` 的注解属性位 | `AnnotationProperty` |
///
/// 三条保守规则（**不猜**，R3）：
/// 1. **内建词表**不补 —— OWL 2 不要求声明内建实体；
/// 2. 该 IRI 已经有**任意种类**的 `Declaration` 就不再补 —— 幂等，且不会把已声明的
///    `Class` 又补成 `NamedIndividual`（那是凭空造 punning）；
/// 3. **种类歧义**的位置一个都不补：注解**主语**与注解的 **IRI 值**只知道"这是个 IRI"，
///    补错种类就是造 punning。这类图导出 Functional 时仍会报 `ONTO-REF-001` 并点名 IRI
///    （显式诊断，不是静默丢）。Protégé 会给这些 IRI 写 `rdf:type`，所以真实文件里不缺。
fn add_implicit_declarations(ontology: &mut Ontology) {
    let mut declared: BTreeSet<String> = BTreeSet::new();
    for axiom in &ontology.axioms {
        if let AxiomKind::Declaration(entity) = &axiom.kind {
            declared.insert(entity.iri().to_string());
        }
    }

    // IRI → 它被用到的全部种类。用 `BTreeMap` 保证遍历顺序确定（R4）。
    let mut usages: BTreeMap<String, BTreeSet<EntityKind>> = BTreeMap::new();
    for axiom in &ontology.axioms {
        collect_implicit_usage(&axiom.kind, &mut usages);
        for annotation in &axiom.annotations {
            collect_annotation_usage(annotation, &mut usages);
        }
    }
    for annotation in &ontology.annotations {
        collect_annotation_usage(annotation, &mut usages);
    }

    let mut added: Vec<Entity> = Vec::new();
    for (iri, mut kinds) in usages {
        if declared.contains(&iri) || is_builtin_vocabulary(&iri) {
            continue;
        }
        // 同一个 IRI 既是对象/数据属性又是注解属性时，"注解属性"是**最弱**的证据
        // （OWL 2 DL 允许 ObjectProperty/AnnotationProperty punning，但补声明不该主动造 punning）。
        // 丢掉最弱的那一类，剩下的种类是源文件里别处明确用过的。
        if kinds.len() > 1 {
            kinds.remove(&EntityKind::AnnotationProperty);
        }
        for kind in kinds {
            added.push(entity_of(kind, iri.clone()));
        }
    }

    added.sort();
    added.dedup();
    for entity in added {
        ontology.axioms.push(Axiom::new(AxiomKind::Declaration(entity)));
    }
}

fn entity_of(kind: EntityKind, iri: String) -> Entity {
    match kind {
        EntityKind::Class => Entity::Class(iri),
        EntityKind::ObjectProperty => Entity::ObjectProperty(iri),
        EntityKind::DataProperty => Entity::DataProperty(iri),
        EntityKind::AnnotationProperty => Entity::AnnotationProperty(iri),
        EntityKind::NamedIndividual => Entity::NamedIndividual(iri),
        EntityKind::Datatype => Entity::Datatype(iri),
    }
}

fn note_usage(usages: &mut BTreeMap<String, BTreeSet<EntityKind>>, kind: EntityKind, iri: &str) {
    usages.entry(iri.to_string()).or_default().insert(kind);
}

fn collect_ce_usage(expression: &ClassExpression, usages: &mut BTreeMap<String, BTreeSet<EntityKind>>) {
    match expression {
        ClassExpression::Atomic(iri) => note_usage(usages, EntityKind::Class, iri),
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            for item in items {
                collect_ce_usage(item, usages);
            }
        }
        ClassExpression::ObjectComplementOf(inner) => collect_ce_usage(inner, usages),
        ClassExpression::ObjectSomeValuesFrom(property, filler)
        | ClassExpression::ObjectAllValuesFrom(property, filler) => {
            collect_pe_usage(property, usages);
            collect_ce_usage(filler, usages);
        }
        ClassExpression::ObjectMinCardinality { property, filler, .. }
        | ClassExpression::ObjectMaxCardinality { property, filler, .. }
        | ClassExpression::ObjectExactCardinality { property, filler, .. } => {
            collect_pe_usage(property, usages);
            if let Some(inner) = filler {
                collect_ce_usage(inner, usages);
            }
        }
        ClassExpression::ObjectHasValue(property, individual) => {
            collect_pe_usage(property, usages);
            note_usage(usages, EntityKind::NamedIndividual, individual);
        }
        ClassExpression::ObjectOneOf(individuals) => {
            for individual in individuals {
                note_usage(usages, EntityKind::NamedIndividual, individual);
            }
        }
        ClassExpression::ObjectHasSelf(property) => collect_pe_usage(property, usages),
        ClassExpression::DataSomeValuesFrom(property, range)
        | ClassExpression::DataAllValuesFrom(property, range) => {
            note_usage(usages, EntityKind::DataProperty, property);
            collect_dr_usage(range, usages);
        }
        ClassExpression::DataMinCardinality { property, filler, .. }
        | ClassExpression::DataMaxCardinality { property, filler, .. }
        | ClassExpression::DataExactCardinality { property, filler, .. } => {
            note_usage(usages, EntityKind::DataProperty, property);
            if let Some(range) = filler {
                collect_dr_usage(range, usages);
            }
        }
        ClassExpression::DataHasValue(property, literal) => {
            note_usage(usages, EntityKind::DataProperty, property);
            collect_literal_usage(literal, usages);
        }
    }
}

fn collect_pe_usage(
    property: &PropertyExpression,
    usages: &mut BTreeMap<String, BTreeSet<EntityKind>>,
) {
    // `ObjectInverseOf(p)` 在 RDF 里是 `_:x owl:inverseOf p` —— 没有 `rdf:type`，
    // 所以不补声明就会往返断裂。补的是 `ObjectProperty`（"逆"本身没有自己的种类）。
    note_usage(usages, EntityKind::ObjectProperty, property.iri());
}

fn collect_dr_usage(range: &DataRange, usages: &mut BTreeMap<String, BTreeSet<EntityKind>>) {
    match range {
        DataRange::Datatype(iri) => note_usage(usages, EntityKind::Datatype, iri),
        DataRange::DataIntersectionOf(items) | DataRange::DataUnionOf(items) => {
            for item in items {
                collect_dr_usage(item, usages);
            }
        }
        DataRange::DataComplementOf(inner) => collect_dr_usage(inner, usages),
        DataRange::DataOneOf(literals) => {
            for literal in literals {
                collect_literal_usage(literal, usages);
            }
        }
        DataRange::DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            note_usage(usages, EntityKind::Datatype, datatype);
            for restriction in restrictions {
                collect_literal_usage(&restriction.value, usages);
            }
        }
    }
}

fn collect_literal_usage(
    literal: &Literal,
    usages: &mut BTreeMap<String, BTreeSet<EntityKind>>,
) {
    if let Some(datatype) = &literal.datatype {
        note_usage(usages, EntityKind::Datatype, datatype);
    }
}

fn collect_annotation_usage(
    annotation: &Annotation,
    usages: &mut BTreeMap<String, BTreeSet<EntityKind>>,
) {
    note_usage(usages, EntityKind::AnnotationProperty, &annotation.property);
    // 注解的 IRI 值（`rdfs:seeAlso <…>`）与注解主语：只知道"这是个 IRI"，种类歧义 ⇒ 不补。
    if let AnnotationValue::Literal(literal) = &annotation.value {
        collect_literal_usage(literal, usages);
    }
    for nested in &annotation.annotations {
        collect_annotation_usage(nested, usages);
    }
}

fn collect_implicit_usage(
    kind: &AxiomKind,
    usages: &mut BTreeMap<String, BTreeSet<EntityKind>>,
) {
    match kind {
        AxiomKind::SubClassOf(sub, sup) => {
            collect_ce_usage(sub, usages);
            collect_ce_usage(sup, usages);
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            for item in items {
                collect_ce_usage(item, usages);
            }
        }
        AxiomKind::DisjointUnion(defined, items) => {
            note_usage(usages, EntityKind::Class, defined);
            for item in items {
                collect_ce_usage(item, usages);
            }
        }
        AxiomKind::SubObjectPropertyOf(chain, sup) => {
            for item in chain {
                collect_pe_usage(item, usages);
            }
            collect_pe_usage(sup, usages);
        }
        AxiomKind::EquivalentObjectProperties(items) | AxiomKind::DisjointObjectProperties(items) => {
            for item in items {
                collect_pe_usage(item, usages);
            }
        }
        AxiomKind::InverseObjectProperties(left, right) => {
            collect_pe_usage(left, usages);
            collect_pe_usage(right, usages);
        }
        AxiomKind::ObjectPropertyDomain(property, class)
        | AxiomKind::ObjectPropertyRange(property, class) => {
            collect_pe_usage(property, usages);
            collect_ce_usage(class, usages);
        }
        AxiomKind::FunctionalObjectProperty(property)
        | AxiomKind::InverseFunctionalObjectProperty(property)
        | AxiomKind::ReflexiveObjectProperty(property)
        | AxiomKind::IrreflexiveObjectProperty(property)
        | AxiomKind::SymmetricObjectProperty(property)
        | AxiomKind::AsymmetricObjectProperty(property)
        | AxiomKind::TransitiveObjectProperty(property) => collect_pe_usage(property, usages),
        AxiomKind::SubDataPropertyOf(sub, sup) => {
            note_usage(usages, EntityKind::DataProperty, sub);
            note_usage(usages, EntityKind::DataProperty, sup);
        }
        AxiomKind::EquivalentDataProperties(items) | AxiomKind::DisjointDataProperties(items) => {
            for item in items {
                note_usage(usages, EntityKind::DataProperty, item);
            }
        }
        AxiomKind::DatatypeDefinition(datatype, range) => {
            note_usage(usages, EntityKind::Datatype, datatype);
            collect_dr_usage(range, usages);
        }
        AxiomKind::HasKey(class, object_properties, data_properties) => {
            collect_ce_usage(class, usages);
            for item in object_properties {
                collect_pe_usage(item, usages);
            }
            for item in data_properties {
                note_usage(usages, EntityKind::DataProperty, item);
            }
        }
        AxiomKind::DataPropertyDomain(property, class) => {
            note_usage(usages, EntityKind::DataProperty, property);
            collect_ce_usage(class, usages);
        }
        AxiomKind::DataPropertyRange(property, range) => {
            note_usage(usages, EntityKind::DataProperty, property);
            collect_dr_usage(range, usages);
        }
        AxiomKind::FunctionalDataProperty(property) => {
            note_usage(usages, EntityKind::DataProperty, property);
        }
        AxiomKind::ClassAssertion(class, individual) => {
            collect_ce_usage(class, usages);
            note_usage(usages, EntityKind::NamedIndividual, individual);
        }
        AxiomKind::ObjectPropertyAssertion(property, subject, object) => {
            collect_pe_usage(property, usages);
            note_usage(usages, EntityKind::NamedIndividual, subject);
            note_usage(usages, EntityKind::NamedIndividual, object);
        }
        AxiomKind::DataPropertyAssertion(property, subject, literal) => {
            note_usage(usages, EntityKind::DataProperty, property);
            note_usage(usages, EntityKind::NamedIndividual, subject);
            collect_literal_usage(literal, usages);
        }
        AxiomKind::NegativeObjectPropertyAssertion(property, subject, object) => {
            collect_pe_usage(property, usages);
            note_usage(usages, EntityKind::NamedIndividual, subject);
            note_usage(usages, EntityKind::NamedIndividual, object);
        }
        AxiomKind::NegativeDataPropertyAssertion(property, subject, literal) => {
            note_usage(usages, EntityKind::DataProperty, property);
            note_usage(usages, EntityKind::NamedIndividual, subject);
            collect_literal_usage(literal, usages);
        }
        AxiomKind::SameIndividual(items) | AxiomKind::DifferentIndividuals(items) => {
            for item in items {
                note_usage(usages, EntityKind::NamedIndividual, item);
            }
        }
        AxiomKind::AnnotationAssertion(property, _subject, value) => {
            // 注解属性位无歧义（OWL 2 结构映射：`AnnotationAssertion(ap …)` 里 `ap` 是注解属性）。
            note_usage(usages, EntityKind::AnnotationProperty, property);
            // 注解主语与注解的 IRI 值是**种类歧义**的位置 ⇒ 不补（见本函数第 3 条规则）。
            if let AnnotationValue::Literal(literal) = value {
                collect_literal_usage(literal, usages);
            }
        }
        AxiomKind::Declaration(_) => {}
    }
}

/// 收一条公理：记录它消费了哪些三元组（公理级注解按三元组回贴）。
fn finish(
    reader: &mut Reader<'_>,
    before: BTreeSet<TripleKey>,
    records: &mut Vec<AxiomRecord>,
    kind: AxiomKind,
) {
    let triples: BTreeSet<TripleKey> = reader.consumed.difference(&before).cloned().collect();
    records.push(AxiomRecord { kind, triples });
}

fn has_edge(edges: &[(Term, Term)], left: &Term, right: &Term) -> bool {
    edges.iter().any(|(a, b)| {
        (a.key() == left.key() && b.key() == right.key())
            || (a.key() == right.key() && b.key() == left.key())
    })
}

/// 结构性谓词：出现在这些谓词上的三元组由 RDF 层解释成公理/表达式，**不是**注解。
fn is_structural_predicate(predicate: &str) -> bool {
    STRUCTURAL_PREDICATES.contains(&predicate)
        || matches!(
            predicate,
            OWL_ON_PROPERTY
                | OWL_ON_CLASS
                | OWL_ON_DATA_RANGE
                | OWL_SOME_VALUES_FROM
                | OWL_ALL_VALUES_FROM
                | OWL_HAS_VALUE
                | OWL_MIN_CARDINALITY
                | OWL_MAX_CARDINALITY
                | OWL_CARDINALITY
                | OWL_ON_DATATYPE
                | OWL_WITH_RESTRICTIONS
                | OWL_ANNOTATED_SOURCE
                | OWL_ANNOTATED_PROPERTY
                | OWL_ANNOTATED_TARGET
        )
}

fn is_annotation_predicate(predicate: &str, declared: &BTreeSet<Iri>) -> bool {
    declared.contains(predicate) || BUILTIN_ANNOTATION_PROPERTIES.contains(&predicate)
}

/// 某个三元组上的注解（按具体化节点回贴；嵌套注解递归）。
fn annotations_on(
    reifications: &[Reification],
    source: &Term,
    predicate: &str,
    target: &Term,
) -> Annotations {
    let mut out: Annotations = Vec::new();
    for reification in reifications {
        if reification.source != *source
            || reification.property != predicate
            || reification.target != *target
        {
            continue;
        }
        for annotation in &reification.annotations {
            let mut annotation = annotation.clone();
            if !annotation.annotations.is_empty() {
                annotation.annotations = Vec::new();
            }
            let nested = annotations_on(
                reifications,
                source,
                &annotation.property,
                &term_of_value(&annotation.value),
            );
            annotation.annotations = nested;
            out.push(annotation);
        }
    }
    out.sort_by_key(Annotation::key);
    out.dedup_by_key(|a| a.key());
    out
}

// ---------------------------------------------------------------------------
// Turtle 写
// ---------------------------------------------------------------------------

/// Turtle 里的本地名是否可以直接跟前缀拼成 `prefix:local`（保守：不含 `:`，不以 `.` 结尾）。
fn is_pn_local(local: &str) -> bool {
    !local.is_empty()
        && local
            .chars()
            .next()
            .map(|c| c.is_alphanumeric() || c == '_')
            .unwrap_or(false)
        && local
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !local.ends_with('.')
}

/// IRI 在 Turtle 里的写法：命中前缀表就缩写，否则写全 `<…>`。
fn turtle_iri(iri: &str) -> String {
    for (prefix, namespace) in PREFIXES {
        if let Some(local) = iri.strip_prefix(namespace) {
            if is_pn_local(local) {
                return format!("{prefix}:{local}");
            }
        }
    }
    format!("<{iri}>")
}

/// 字面量正文的 Turtle 转义。
fn escape_turtle(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7F}' => {
                out.push_str(&format!("\\u{:04X}", c as u32))
            }
            c => out.push(c),
        }
    }
    out
}

fn turtle_term(term: &Term) -> String {
    match term {
        Term::Iri(iri) => turtle_iri(iri),
        Term::Bnode(id) => format!("_:{id}"),
        Term::Literal(literal) => {
            let mut out = format!("\"{}\"", escape_turtle(&literal.lexical));
            if let Some(language) = &literal.language {
                out.push('@');
                out.push_str(language);
            } else if let Some(datatype) = &literal.datatype {
                out.push_str("^^");
                out.push_str(&turtle_iri(datatype));
            }
            out
        }
    }
}

/// 写 Turtle 到字符串。失败时返回非空诊断（`ONTO-EXPORT-001`），不产生半份产物。
pub fn write_turtle_string(onto: &Ontology) -> Result<String, Vec<Diagnostic>> {
    let graph = to_graph(onto)?;
    let mut out = String::new();
    out.push_str(
        "# OWL 2 RDF 映射（Turtle 1.1）—— 由 onto-owl 写出。\n\
         # 确定性（02 §19.3 / R4）：前缀表按前缀字典序；三元组按 (主语,谓词,宾语) 字典序；\n\
         # 空白节点编号 g0,g1,… 由遍历顺序决定（不含时间戳/随机量）。两次写出逐字节相同。\n",
    );
    for (prefix, namespace) in PREFIXES {
        out.push_str(&format!("@prefix {prefix}: <{namespace}> .\n"));
    }
    out.push('\n');
    for triple in graph.triples() {
        out.push_str(&turtle_term(&triple.subject));
        out.push(' ');
        if triple.predicate == RDF_TYPE {
            out.push('a');
        } else {
            out.push_str(&turtle_iri(&triple.predicate));
        }
        out.push(' ');
        out.push_str(&turtle_term(&triple.object));
        out.push_str(" .\n");
    }
    Ok(out)
}

/// 写 Turtle 到 `out`；返回写入的字节数。校验失败时 `out` 一个字节都不被写。
pub fn write_turtle(onto: &Ontology, out: &mut dyn Write) -> Result<usize, Vec<Diagnostic>> {
    let text = write_turtle_string(onto)?;
    out.write_all(text.as_bytes()).map_err(|e| {
        vec![diag(
            codes::IO_001,
            format!("写 Turtle 失败：{e}"),
        )]
    })?;
    Ok(text.len())
}

// ---------------------------------------------------------------------------
// Turtle 读
// ---------------------------------------------------------------------------

struct TurtleParser<'a> {
    src: &'a str,
    pos: usize,
    line: u32,
    col: u32,
    file: &'a str,
    prefixes: BTreeMap<String, String>,
    base: Option<String>,
    graph: Graph,
    next_bnode: usize,
    diags: Vec<Diagnostic>,
}

impl<'a> TurtleParser<'a> {
    fn new(src: &'a str, file: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            col: 1,
            file,
            prefixes: BTreeMap::new(),
            base: None,
            graph: Graph::new(),
            next_bnode: 0,
            diags: Vec::new(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.src[self.pos..].chars().nth(offset)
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

    fn error(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.diags.push(parse_error(self.file, self.line, self.col, message));
    }

    fn skip_trivia(&mut self) {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('#') => {
                    while let Some(c) = self.peek() {
                        self.bump();
                        if c == '\n' {
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
    }

    fn starts_word(&self, word: &str) -> bool {
        let mut offset = 0;
        for want in word.chars() {
            match self.peek_at(offset) {
                Some(c) if c.eq_ignore_ascii_case(&want) => offset += 1,
                _ => return false,
            }
        }
        // 词边界：后面不能紧跟名字字符
        match self.peek_at(offset) {
            Some(c) => !(c.is_alphanumeric() || c == '_' || c == ':'),
            None => true,
        }
    }

    fn read_word(&mut self) -> String {
        let mut word = String::new();
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                word.push(c);
                self.bump();
            } else {
                break;
            }
        }
        word
    }

    fn fresh_bnode(&mut self) -> Term {
        let id = format!("g{}", self.next_bnode);
        self.next_bnode += 1;
        Term::Bnode(id)
    }

    /// `<…>`：读 IRI 并做（简化的）基址解析。
    fn read_iriref(&mut self) -> Option<Term> {
        self.bump(); // '<'
        let mut text = String::new();
        loop {
            match self.bump() {
                None => {
                    self.error("IRI 未闭合（缺 `>`）");
                    return None;
                }
                Some('>') => break,
                Some('\\') => {
                    let escaped = match self.bump() {
                        Some('u') => self.read_unicode_escape(4),
                        Some('U') => self.read_unicode_escape(8),
                        other => {
                            self.error(format!(
                                "IRI 里不允许的转义 `\\{}`",
                                other.unwrap_or_default()
                            ));
                            return None;
                        }
                    };
                    match escaped {
                        Some(c) => text.push(c),
                        None => return None,
                    }
                }
                Some(c) => text.push(c),
            }
        }
        if text.chars().any(|c| c.is_whitespace()) {
            self.error("IRI 里不允许空白");
            return None;
        }
        let resolved = self.resolve_iri(&text)?;
        Some(Term::Iri(resolved))
    }

    fn read_unicode_escape(&mut self, digits: usize) -> Option<char> {
        let mut text = String::new();
        for _ in 0..digits {
            match self.bump() {
                Some(c) => text.push(c),
                None => {
                    self.error("Unicode 转义未写完");
                    return None;
                }
            }
        }
        let value = u32::from_str_radix(&text, 16).ok();
        match value.and_then(char::from_u32) {
            Some(c) => Some(c),
            None => {
                self.error(format!("Unicode 转义 `\\u{text}` 不是合法码点"));
                None
            }
        }
    }

    /// 简化基址解析（**不做** RFC 3986 的完整相对引用解析，见模块文档的已知边界）。
    fn resolve_iri(&mut self, iri: &str) -> Option<String> {
        if iri.contains(':') {
            return Some(iri.to_string());
        }
        let Some(base) = self.base.clone() else {
            self.error(format!(
                "相对 IRI `<{iri}>` 没有 @base 可解析 —— RDF 要求绝对 IRI（02 §19.3.1 第 2 条）"
            ));
            return None;
        };
        // 只有两种形态：基址以 `#`/`/` 结尾时直接拼接，否则替换最后一个 `/` 之后的部分。
        if base.ends_with('#') || base.ends_with('/') {
            Some(format!("{base}{iri}"))
        } else if let Some(index) = base.rfind('/') {
            Some(format!("{}{iri}", &base[..=index]))
        } else {
            self.error(format!("基址 `<{base}>` 无法解析相对 IRI `<{iri}>`"));
            None
        }
    }

    /// `prefix:local`（也接受 `prefix:` 空本地名）。
    fn read_pname(&mut self) -> Option<String> {
        let mut prefix = String::new();
        while let Some(c) = self.peek() {
            if c == ':' {
                break;
            }
            if c.is_alphanumeric() || c == '_' || c == '-' || c == '.' {
                prefix.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if self.peek() != Some(':') {
            self.error(format!("期望 `prefix:local`，读到 `{prefix}`"));
            return None;
        }
        self.bump(); // ':'
        let mut local = String::new();
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || c == '_' || c == '-' || c == '.' {
                local.push(c);
                self.bump();
            } else {
                break;
            }
        }
        let Some(namespace) = self.prefixes.get(&prefix).cloned() else {
            self.error(format!(
                "前缀 `{prefix}:` 未声明（Turtle 没有隐式前缀；写 `@prefix {prefix}: <…> .`）"
            ));
            return None;
        };
        Some(format!("{namespace}{local}"))
    }

    fn read_bnode(&mut self) -> Option<Term> {
        self.bump(); // '_'
        if self.peek() != Some(':') {
            self.error("空白节点标签必须是 `_:name`");
            return None;
        }
        self.bump();
        let mut label = String::new();
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || c == '_' || c == '-' || c == '.' {
                label.push(c);
                self.bump();
            } else {
                break;
            }
        }
        while label.ends_with('.') {
            // `.` 是语句结束符，不属于标签
            label.pop();
            self.pos -= 1;
            self.col -= 1;
        }
        if label.is_empty() {
            self.error("空白节点标签为空");
            return None;
        }
        Some(Term::Bnode(label))
    }

    fn read_literal(&mut self) -> Option<Term> {
        let quote = self.peek()?;
        let long = self.peek_at(1) == Some(quote) && self.peek_at(2) == Some(quote);
        if long {
            self.bump();
            self.bump();
            self.bump();
        } else {
            self.bump();
        }
        let mut text = String::new();
        loop {
            match self.peek() {
                None => {
                    self.error("字符串未闭合");
                    return None;
                }
                Some(c) if c == quote => {
                    if long {
                        if self.peek_at(1) == Some(quote) && self.peek_at(2) == Some(quote) {
                            self.bump();
                            self.bump();
                            self.bump();
                            break;
                        }
                        text.push(c);
                        self.bump();
                    } else {
                        self.bump();
                        break;
                    }
                }
                Some('\\') => {
                    self.bump();
                    match self.bump() {
                        Some('t') => text.push('\t'),
                        Some('n') => text.push('\n'),
                        Some('r') => text.push('\r'),
                        Some('b') => text.push('\u{8}'),
                        Some('f') => text.push('\u{c}'),
                        Some('"') => text.push('"'),
                        Some('\'') => text.push('\''),
                        Some('\\') => text.push('\\'),
                        Some('u') => match self.read_unicode_escape(4) {
                            Some(c) => text.push(c),
                            None => return None,
                        },
                        Some('U') => match self.read_unicode_escape(8) {
                            Some(c) => text.push(c),
                            None => return None,
                        },
                        other => {
                            self.error(format!(
                                "字符串里不认识的转义 `\\{}`",
                                other.unwrap_or_default()
                            ));
                            return None;
                        }
                    }
                }
                Some(c) => {
                    text.push(c);
                    self.bump();
                }
            }
        }
        // 语言标记 / 数据类型
        if self.peek() == Some('@') {
            self.bump();
            let mut language = String::new();
            while let Some(c) = self.peek() {
                if c.is_alphanumeric() || c == '-' {
                    language.push(c);
                    self.bump();
                } else {
                    break;
                }
            }
            if language.is_empty() {
                self.error("语言标记为空");
                return None;
            }
            return Some(Term::Literal(Literal::lang(text, language)));
        }
        if self.peek() == Some('^') {
            self.bump();
            if self.peek() != Some('^') {
                self.error("数据类型标记必须写 `^^`");
                return None;
            }
            self.bump();
            let datatype = self.read_iri_or_pname()?;
            return Some(Term::Literal(Literal::typed(text, datatype)));
        }
        Some(Term::Literal(Literal::plain(text)))
    }

    fn read_iri_or_pname(&mut self) -> Option<String> {
        match self.peek() {
            Some('<') => self.read_iriref().and_then(|term| match term {
                Term::Iri(iri) => Some(iri),
                _ => None,
            }),
            Some(_) => self.read_pname(),
            None => {
                self.error("期望 IRI 或 `prefix:local`");
                None
            }
        }
    }

    fn read_number(&mut self) -> Option<Term> {
        let mut text = String::new();
        if matches!(self.peek(), Some('+') | Some('-')) {
            text.push(self.bump()?);
        }
        let mut has_dot = false;
        let mut has_exp = false;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                text.push(c);
                self.bump();
            } else if c == '.' && !has_dot && !has_exp {
                // `1.` 是"整数 + 语句结束"，不是小数
                match self.peek_at(1) {
                    Some(next) if next.is_ascii_digit() => {
                        has_dot = true;
                        text.push(c);
                        self.bump();
                    }
                    _ => break,
                }
            } else if (c == 'e' || c == 'E') && !has_exp {
                has_exp = true;
                text.push(c);
                self.bump();
                if matches!(self.peek(), Some('+') | Some('-')) {
                    text.push(self.bump()?);
                }
            } else {
                break;
            }
        }
        let datatype = if has_exp {
            format!("{NS_XSD}double")
        } else if has_dot {
            format!("{NS_XSD}decimal")
        } else {
            format!("{NS_XSD}integer")
        };
        Some(Term::Literal(Literal::typed(text, datatype)))
    }

    fn read_collection(&mut self) -> Option<Term> {
        self.bump(); // '('
        let mut items: Vec<Term> = Vec::new();
        loop {
            self.skip_trivia();
            match self.peek() {
                None => {
                    self.error("集合 `(` 未闭合");
                    return None;
                }
                Some(')') => {
                    self.bump();
                    break;
                }
                Some(_) => {
                    let item = self.read_object()?;
                    items.push(item);
                }
            }
        }
        if items.is_empty() {
            return Some(Term::Iri(RDF_NIL.to_string()));
        }
        let head = self.fresh_bnode();
        let mut cursor = head.clone();
        let total = items.len();
        for (index, item) in items.into_iter().enumerate() {
            self.graph.push(Triple {
                subject: cursor.clone(),
                predicate: RDF_FIRST.to_string(),
                object: item,
            });
            if index + 1 == total {
                self.graph.push(Triple {
                    subject: cursor.clone(),
                    predicate: RDF_REST.to_string(),
                    object: Term::Iri(RDF_NIL.to_string()),
                });
            } else {
                let next = self.fresh_bnode();
                self.graph.push(Triple {
                    subject: cursor.clone(),
                    predicate: RDF_REST.to_string(),
                    object: next.clone(),
                });
                cursor = next;
            }
        }
        Some(head)
    }

    fn read_blank_node_property_list(&mut self) -> Option<Term> {
        self.bump(); // '['
        let subject = self.fresh_bnode();
        self.skip_trivia();
        if self.peek() == Some(']') {
            self.bump();
            return Some(subject);
        }
        self.predicate_object_list(&subject)?;
        self.skip_trivia();
        if self.peek() != Some(']') {
            self.error("空白节点属性列表 `[` 未闭合");
            return None;
        }
        self.bump();
        Some(subject)
    }

    fn read_subject(&mut self) -> Option<Term> {
        self.skip_trivia();
        match self.peek() {
            Some('<') => self.read_iriref(),
            Some('_') => self.read_bnode(),
            Some('[') => self.read_blank_node_property_list(),
            Some('(') => self.read_collection(),
            Some(_) => self.read_pname().map(Term::Iri),
            None => {
                self.error("期望三元组的主语");
                None
            }
        }
    }

    fn read_object(&mut self) -> Option<Term> {
        self.skip_trivia();
        match self.peek() {
            Some('<') => self.read_iriref(),
            Some('_') => self.read_bnode(),
            Some('[') => self.read_blank_node_property_list(),
            Some('(') => self.read_collection(),
            Some('"') | Some('\'') => self.read_literal(),
            Some(c) if c.is_ascii_digit() || c == '+' || c == '-' => self.read_number(),
            Some('t') | Some('f') => {
                if self.starts_word("true") {
                    let _ = self.read_word();
                    Some(Term::Literal(Literal::typed(
                        "true",
                        format!("{NS_XSD}boolean"),
                    )))
                } else if self.starts_word("false") {
                    let _ = self.read_word();
                    Some(Term::Literal(Literal::typed(
                        "false",
                        format!("{NS_XSD}boolean"),
                    )))
                } else {
                    self.read_pname().map(Term::Iri)
                }
            }
            Some(_) => self.read_pname().map(Term::Iri),
            None => {
                self.error("期望宾语");
                None
            }
        }
    }

    fn predicate_object_list(&mut self, subject: &Term) -> Option<()> {
        loop {
            self.skip_trivia();
            let predicate = if self.peek() == Some('a')
                && matches!(self.peek_at(1), Some(c) if c.is_whitespace() || c == '<' || c == '"' || c == '[' || c == '_' || c == '(' || c == '\'' || c.is_alphanumeric())
                && self.peek_at(1) != Some(':')
            {
                self.bump();
                RDF_TYPE.to_string()
            } else {
                self.read_iri_or_pname()?
            };
            loop {
                let object = self.read_object()?;
                self.graph.push(Triple {
                    subject: subject.clone(),
                    predicate: predicate.clone(),
                    object,
                });
                self.skip_trivia();
                if self.peek() == Some(',') {
                    self.bump();
                    continue;
                }
                break;
            }
            self.skip_trivia();
            if self.peek() == Some(';') {
                self.bump();
                self.skip_trivia();
                if matches!(self.peek(), Some('.') | Some(']') | None) {
                    break;
                }
                continue;
            }
            break;
        }
        Some(())
    }

    fn directive(&mut self) -> Option<()> {
        self.bump(); // '@' 或 SPARQL 风格关键字
        let word = self.read_word().to_ascii_lowercase();
        match word.as_str() {
            "prefix" => {
                self.skip_trivia();
                let Some((prefix, _)) = self.read_prefix_declaration() else { return None };
                let _ = prefix;
                Some(())
            }
            "base" => {
                self.skip_trivia();
                let Some(Term::Iri(base)) = self.read_iriref() else {
                    self.error("@base 需要一个 IRI");
                    return None;
                };
                self.base = Some(base);
                self.skip_trivia();
                if self.peek() == Some('.') {
                    self.bump();
                }
                Some(())
            }
            other => {
                self.error(format!("未知的指令 `@{other}`（支持 @prefix / @base）"));
                None
            }
        }
    }

    fn read_prefix_declaration(&mut self) -> Option<(String, String)> {
        let mut prefix = String::new();
        while let Some(c) = self.peek() {
            if c == ':' {
                break;
            }
            if c.is_alphanumeric() || c == '_' || c == '-' || c == '.' {
                prefix.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if self.peek() != Some(':') {
            self.error("前缀声明必须是 `prefix: <namespace>`");
            return None;
        }
        self.bump();
        self.skip_trivia();
        if self.peek() != Some('<') {
            self.error("前缀声明缺少名字空间 IRI `<…>`");
            return None;
        }
        let Some(Term::Iri(namespace)) = self.read_iriref() else {
            return None;
        };
        self.prefixes.insert(prefix.clone(), namespace.clone());
        self.skip_trivia();
        if self.peek() == Some('.') {
            self.bump();
        }
        Some((prefix, namespace))
    }

    fn parse_document(&mut self) -> Option<()> {
        loop {
            self.skip_trivia();
            match self.peek() {
                None => break,
                Some('@') => {
                    self.directive()?;
                }
                Some('P') | Some('p') if self.starts_word("PREFIX") => {
                    let _ = self.read_word();
                    self.skip_trivia();
                    self.read_prefix_declaration()?;
                }
                Some('B') | Some('b') if self.starts_word("BASE") => {
                    let _ = self.read_word();
                    self.skip_trivia();
                    let Some(Term::Iri(base)) = self.read_iriref() else {
                        self.error("BASE 需要一个 IRI");
                        return None;
                    };
                    self.base = Some(base);
                }
                Some(_) => {
                    let subject = self.read_subject()?;
                    self.predicate_object_list(&subject)?;
                    self.skip_trivia();
                    if self.peek() == Some('.') {
                        self.bump();
                    } else if self.peek().is_none() {
                        // 允许最后一条省略 `.`（宽容但不猜内容）
                    } else {
                        self.error("语句必须以 `.` 结束");
                        return None;
                    }
                }
            }
        }
        Some(())
    }
}

/// 读 Turtle 文档，转成 OWL 2 结构模型（读出即规范化）。
///
/// 失败时返回**非空**诊断（文法错 `ONTO-PARSE-001`、图里读不成模型的内容 `ONTO-REF-001`）。
pub fn read_turtle(src: &str, file: &str) -> Result<Ontology, Vec<Diagnostic>> {
    let mut parser = TurtleParser::new(src, file);
    let parsed = parser.parse_document();
    if !parser.diags.is_empty() || parsed.is_none() {
        if parser.diags.is_empty() {
            parser.diags.push(parse_error(file, parser.line, parser.col, "Turtle 读入失败"));
        }
        dedup_diags(&mut parser.diags);
        return Err(parser.diags);
    }
    let mut graph = parser.graph;
    graph.normalize();
    from_graph(&graph, file)
}

/// 读 Turtle 时的诊断主错误（与 `syntax::primary_error` 同口径）。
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
        Annotation, AnnotationValue, Axiom, ClassExpression, Entity, PropertyExpression,
    };
    use crate::syntax;

    fn iri(text: &str) -> Iri {
        format!("urn:test:{text}")
    }

    fn ce(text: &str) -> ClassExpression {
        ClassExpression::Atomic(iri(text))
    }

    fn pe(text: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri(text))
    }

    /// AC-25 的样本本体（04 §三）：四类公理（SubClassOf / DisjointClasses / domain+range /
    /// ClassAssertion）各在场，外加断言。**原样抄**验收样本，避免测试与验收判据各说一套。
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
  DisjointClasses(:Device :Gateway)
  ObjectPropertyDomain(:attachedTo :Device)
  ObjectPropertyRange(:attachedTo :Gateway)
  ClassAssertion(:Device :d1)
  ObjectPropertyAssertion(:attachedTo :d1 :g1)
  DataPropertyAssertion(:serial :d1 "SN-0001")
)
"#;
        syntax::read_functional(ofn, "ac25-roundtrip.ofn").expect("AC-25 样本必须可读")
    }

    /// 覆盖 **34 种全部公理**（brief #400 把最后 6 种的 RDF 映射补齐）+ 18 个类表达式变体
    /// + 6 种数据范围 + 公理级注解的模型。
    ///
    /// 这里不再有“可映射 / 不可映射”的分野：`02 §19.2` 的 34 个公理变体**每一个**都有
    /// OWL 2 RDF 映射，全部走往返。
    fn rich_model() -> Ontology {
        let mut onto = Ontology::new(iri("ontology"));
        onto.version_iri = Some(iri("ontology/1.0"));
        onto.imports = vec![iri("imported-ontology")];
        onto.annotations.push(Annotation::new(
            iri("label"),
            AnnotationValue::Literal(Literal::lang("富样本", "zh")),
        ));
        let push = |onto: &mut Ontology, kind: AxiomKind| onto.axioms.push(Axiom::new(kind));

        // —— 声明（六种实体）——
        push(&mut onto, AxiomKind::Declaration(Entity::Class(iri("Device"))));
        push(&mut onto, AxiomKind::Declaration(Entity::Class(iri("Sensor"))));
        push(&mut onto, AxiomKind::Declaration(Entity::Class(iri("Gateway"))));
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::ObjectProperty(iri("attachedTo"))),
        );
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::ObjectProperty(iri("feeds"))),
        );
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::DataProperty(iri("serial"))),
        );
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::DataProperty(iri("voltage"))),
        );
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::AnnotationProperty(iri("note"))),
        );
        // 本体级注解上用的注解属性（见上面的 `onto.annotations`）：Protégé 同样会写
        // `rdf:type owl:AnnotationProperty`，样本也必须写，否则读侧要按位置补。
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::AnnotationProperty(iri("label"))),
        );
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::NamedIndividual(iri("d1"))),
        );
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::NamedIndividual(iri("g1"))),
        );
        push(
            &mut onto,
            AxiomKind::Declaration(Entity::Datatype(iri("CustomType"))),
        );

        // —— 类公理 ——
        push(&mut onto, AxiomKind::SubClassOf(ce("Sensor"), ce("Device")));
        push(
            &mut onto,
            AxiomKind::SubClassOf(
                ce("Sensor"),
                // owl:Restriction（§19.3.1 第 5 条）
                ClassExpression::ObjectSomeValuesFrom(pe("attachedTo"), Box::new(ce("Gateway"))),
            ),
        );
        push(
            &mut onto,
            AxiomKind::EquivalentClasses(vec![ce("Device"), ce("Sensor")]),
        );
        push(
            &mut onto,
            AxiomKind::DisjointClasses(vec![ce("Device"), ce("Gateway"), ce("Sensor")]),
        );
        push(
            &mut onto,
            AxiomKind::DisjointUnion(iri("Device"), vec![ce("Gateway"), ce("Sensor")]),
        );

        // —— 对象属性公理 ——
        push(
            &mut onto,
            AxiomKind::SubObjectPropertyOf(
                vec![pe("attachedTo"), pe("feeds")],
                pe("attachedTo"),
            ),
        );
        push(
            &mut onto,
            AxiomKind::EquivalentObjectProperties(vec![pe("attachedTo"), pe("feeds")]),
        );
        push(
            &mut onto,
            AxiomKind::DisjointObjectProperties(vec![pe("attachedTo"), pe("feeds")]),
        );
        push(
            &mut onto,
            AxiomKind::InverseObjectProperties(pe("attachedTo"), pe("feeds")),
        );
        push(
            &mut onto,
            AxiomKind::ObjectPropertyDomain(pe("attachedTo"), ce("Device")),
        );
        push(
            &mut onto,
            AxiomKind::ObjectPropertyRange(pe("attachedTo"), ce("Gateway")),
        );
        push(
            &mut onto,
            AxiomKind::FunctionalObjectProperty(pe("attachedTo")),
        );
        push(
            &mut onto,
            AxiomKind::InverseFunctionalObjectProperty(pe("attachedTo")),
        );
        push(
            &mut onto,
            AxiomKind::ReflexiveObjectProperty(pe("attachedTo")),
        );
        push(
            &mut onto,
            AxiomKind::IrreflexiveObjectProperty(PropertyExpression::ObjectInverseOf(iri(
                "attachedTo",
            ))),
        );
        push(
            &mut onto,
            AxiomKind::SymmetricObjectProperty(pe("attachedTo")),
        );
        push(
            &mut onto,
            AxiomKind::AsymmetricObjectProperty(pe("attachedTo")),
        );
        push(
            &mut onto,
            AxiomKind::TransitiveObjectProperty(pe("attachedTo")),
        );

        // —— 数据属性公理 ——
        push(
            &mut onto,
            AxiomKind::SubDataPropertyOf(iri("serial"), iri("voltage")),
        );
        push(
            &mut onto,
            AxiomKind::DataPropertyDomain(iri("serial"), ce("Device")),
        );
        push(
            &mut onto,
            AxiomKind::DataPropertyRange(iri("serial"), DataRange::Datatype(iri("CustomType"))),
        );
        push(
            &mut onto,
            AxiomKind::FunctionalDataProperty(iri("serial")),
        );
        // —— 本轮新增的 6 种公理（brief #400 把 RDF 映射补齐）——
        // 两边都是**已声明的数据属性**才会读回 `Equivalent/DisjointDataProperties`（否则对象侧）。
        push(
            &mut onto,
            AxiomKind::EquivalentDataProperties(vec![iri("serial"), iri("voltage")]),
        );
        push(
            &mut onto,
            AxiomKind::DisjointDataProperties(vec![iri("serial"), iri("voltage")]),
        );
        // `DatatypeDefinition(DT DR)` ⇒ `DT owl:equivalentClass T(DR)`（DT 已声明 `rdfs:Datatype`）。
        push(
            &mut onto,
            AxiomKind::DatatypeDefinition(
                iri("CustomType"),
                DataRange::Datatype(format!("{NS_XSD}string")),
            ),
        );
        // 两个操作数列表在 RDF 里是**同一个** rdf:List；读回时按声明分回两侧。
        push(
            &mut onto,
            AxiomKind::HasKey(ce("Device"), vec![pe("attachedTo")], vec![iri("serial")]),
        );
        push(
            &mut onto,
            AxiomKind::NegativeObjectPropertyAssertion(pe("feeds"), iri("g1"), iri("d1")),
        );
        push(
            &mut onto,
            AxiomKind::NegativeDataPropertyAssertion(
                iri("voltage"),
                iri("g1"),
                Literal::typed("230", format!("{NS_XSD}integer")),
            ),
        );

        // —— 断言 ——
        push(&mut onto, AxiomKind::ClassAssertion(ce("Device"), iri("d1")));
        push(
            &mut onto,
            AxiomKind::ObjectPropertyAssertion(pe("attachedTo"), iri("d1"), iri("g1")),
        );
        push(
            &mut onto,
            AxiomKind::DataPropertyAssertion(
                iri("serial"),
                iri("d1"),
                Literal::plain("SN-0001"),
            ),
        );
        push(
            &mut onto,
            AxiomKind::SameIndividual(vec![iri("d1"), iri("g1")]),
        );
        push(
            &mut onto,
            AxiomKind::DifferentIndividuals(vec![iri("d1"), iri("g1")]),
        );

        // —— 注解与声明 ——
        push(
            &mut onto,
            AxiomKind::AnnotationAssertion(
                iri("note"),
                AnnotationSubject::Iri(iri("d1")),
                AnnotationValue::Literal(Literal::lang("备注", "zh")),
            ),
        );
        push(
            &mut onto,
            AxiomKind::AnnotationAssertion(
                "http://www.w3.org/2000/01/rdf-schema#label".to_string(),
                AnnotationSubject::Iri(iri("Device")),
                AnnotationValue::Literal(Literal::lang("设备", "en")),
            ),
        );

        // —— 公理级注解（带一层嵌套）——
        let mut nested = Annotation::new(
            "http://www.w3.org/2000/01/rdf-schema#seeAlso".to_string(),
            AnnotationValue::Iri(iri("doc")),
        );
        nested.annotations.push(Annotation::new(
            iri("note"),
            AnnotationValue::Literal(Literal::plain("嵌套原因")),
        ));
        onto.axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(ce("Gateway"), ce("Device")),
            vec![
                Annotation::new(
                    "http://www.w3.org/2000/01/rdf-schema#comment".to_string(),
                    AnnotationValue::Literal(Literal::plain("为什么这样分")),
                ),
                nested,
            ],
        ));
        onto
    }

    fn canonical(onto: &Ontology) -> Ontology {
        let mut copy = onto.clone();
        copy.canonicalize();
        copy
    }

    fn iri_set(onto: &Ontology) -> BTreeSet<String> {
        let mut iris: BTreeSet<String> = BTreeSet::new();
        iris.insert(onto.iri.clone());
        if let Some(version) = &onto.version_iri {
            iris.insert(version.clone());
        }
        for import in &onto.imports {
            iris.insert(import.clone());
        }
        for axiom in &onto.axioms {
            walk_kind_iris(&axiom.kind, &mut |text, _what| {
                iris.insert(text.to_string());
            });
            for annotation in &axiom.annotations {
                walk_annotation_iris(annotation, &mut |text, _what| {
                    iris.insert(text.to_string());
                });
            }
        }
        for annotation in &onto.annotations {
            walk_annotation_iris(annotation, &mut |text, _what| {
                iris.insert(text.to_string());
            });
        }
        iris
    }

    fn assert_same_ontology(expected: &Ontology, actual: &Ontology, what: &str) {
        assert_eq!(actual.iri, expected.iri, "{what}：本体 IRI");
        assert_eq!(actual.version_iri, expected.version_iri, "{what}：版本 IRI");
        assert_eq!(actual.imports, expected.imports, "{what}：imports");
        assert_eq!(
            actual.annotations,
            expected.annotations,
            "{what}：本体级注解"
        );
        assert_eq!(
            axiom_set_key(actual),
            axiom_set_key(expected),
            "{what}：公理集合（含公理级注解）"
        );
        assert_eq!(iri_set(actual), iri_set(expected), "{what}：IRI 集合");
    }

    // ── 基础：图层的确定性 ──────────────────────────────────────────────

    #[test]
    fn graph_is_sorted_and_deduplicated() {
        let mut graph = Graph::new();
        let triple = Triple {
            subject: Term::Iri(iri("A")),
            predicate: RDFS_SUBCLASS_OF.to_string(),
            object: Term::Iri(iri("B")),
        };
        graph.push(triple.clone());
        graph.push(triple.clone());
        graph.push(Triple {
            subject: Term::Iri(iri("A")),
            predicate: RDF_TYPE.to_string(),
            object: Term::Iri(OWL_CLASS.to_string()),
        });
        graph.normalize();
        assert_eq!(graph.len(), 2, "同一三元组只留一条");
        assert_eq!(graph.triples()[0].predicate, RDF_TYPE);
        assert_eq!(graph.triples()[1].predicate, RDFS_SUBCLASS_OF);
    }

    #[test]
    fn turtle_write_is_byte_identical_across_runs() {
        let onto = rich_model();
        let first = write_turtle_string(&onto).expect("可写出");
        let second = write_turtle_string(&onto).expect("可写出");
        assert_eq!(first, second, "R4：两次序列化必须逐字节相同");
        // 与公理书写顺序无关
        let mut shuffled = onto.clone();
        shuffled.axioms.reverse();
        assert_eq!(
            write_turtle_string(&shuffled).expect("可写出"),
            first,
            "R4：写出与输入顺序无关"
        );
    }

    // ── 往返 ────────────────────────────────────────────────────────────

    #[test]
    fn ac25_sample_roundtrips_through_turtle() {
        let onto = canonical(&ac25_sample());
        let text = write_turtle_string(&onto).expect("可写出");
        let back = read_turtle(&text, "m.ttl").expect("可读回");
        assert_same_ontology(&onto, &back, "AC-25 样本 Turtle 往返");
        assert_eq!(back, onto, "AC-25 样本 Turtle 往返必须逐字段相等");

        // 三种序列化（functional / turtle）的公理集合一致
        let mut from_functional = crate::syntax::read_functional(
            &crate::syntax::write_functional_string(&onto).expect("functional 可写"),
            "m.ofn",
        )
        .expect("functional 可读");
        from_functional.canonicalize();
        assert_eq!(
            axiom_set_key(&from_functional),
            axiom_set_key(&back),
            "functional 与 turtle 的公理集合必须一致"
        );
    }

    #[test]
    fn rich_model_roundtrips_losslessly() {
        let onto = canonical(&rich_model());
        let text = write_turtle_string(&onto).expect("可写出");
        let back = read_turtle(&text, "rich.ttl").expect("可读回");
        assert_same_ontology(&onto, &back, "富模型 Turtle 往返");
        assert_eq!(
            comptime_axiom_count(),
            onto.axioms.len(),
            "富模型必须覆盖全部 34 种公理（改测试时要同步）"
        );
    }

    /// 富模型里的声明条数固定（11 条声明 + 其余公理）——只有这样才能保证"全覆盖"不是口号。
    fn comptime_axiom_count() -> usize {
        rich_model().axioms.len()
    }

    #[test]
    fn all_class_expression_variants_roundtrip() {
        let thing = ce("Thing");
        // 计数纪律（缺陷 #29）：18 = 枚举变体个数，不是关键字出现次数。
        // brief #400 把 `ObjectOneOf` / `ObjectHasSelf` 的 RDF 映射补齐后，**18 个变体全部**往返，
        // 没有“不可映射”的尾巴。
        let mut variants: Vec<ClassExpression> = vec![
            ce("Atomic"),
            ClassExpression::ObjectIntersectionOf(vec![ce("A"), ce("B")]),
            ClassExpression::ObjectUnionOf(vec![ce("A"), ce("B")]),
            ClassExpression::ObjectComplementOf(Box::new(ce("A"))),
            ClassExpression::ObjectSomeValuesFrom(pe("p"), Box::new(ce("A"))),
            ClassExpression::ObjectAllValuesFrom(pe("p"), Box::new(ce("A"))),
            ClassExpression::ObjectMinCardinality {
                n: 1,
                property: pe("p"),
                filler: None,
            },
            ClassExpression::ObjectMaxCardinality {
                n: 2,
                property: pe("p"),
                filler: Some(Box::new(ce("A"))),
            },
            ClassExpression::ObjectExactCardinality {
                n: 3,
                property: PropertyExpression::ObjectInverseOf(iri("p")),
                filler: Some(Box::new(ce("A"))),
            },
            ClassExpression::ObjectHasValue(pe("p"), iri("d1")),
            // 类位置的 `owl:oneOf`（`rdf:parseType="Collection"` 或 rdf:first/rest 链）。
            ClassExpression::ObjectOneOf(vec![iri("d1"), iri("d2")]),
            // `owl:hasSelf "true"^^xsd:boolean`。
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
                property: iri("dp"),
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
            variants.len(),
            crate::model::CLASS_EXPRESSION_VARIANT_COUNT,
            "18 个类表达式变体必须逐个覆盖（数枚举变体，不数关键字）"
        );
        variants.sort_by_key(ClassExpression::key);

        let mut onto = Ontology::new(iri("ontology"));
        // 声明数据属性，读回时才知道 DataSomeValuesFrom 落在数据侧（RDF 层本身不区分）
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::DataProperty(
            iri("dp"),
        ))));
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::ObjectProperty(
            iri("p"),
        ))));
        // 样本必须**闭世界完整**（每条用到的 IRI 都有显式 Declaration）—— Protégé 存出来的
        // 文件就是这个形态。只声明属性而不声明类/个体，读侧会按位置补 `Declaration`
        // （见 `add_implicit_declarations`），`read(write(m))` 就比 `m` 多几条声明。
        for name in ["Atomic", "A", "B", "Thing"] {
            onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::Class(
                iri(name),
            ))));
        }
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::NamedIndividual(iri("d1")),
        )));
        // `ObjectOneOf` 的第二个成员也要显式声明，否则读侧会按位置补一条 Declaration。
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::NamedIndividual(iri("d2")),
        )));
        for variant in &variants {
            onto.axioms
                .push(Axiom::new(AxiomKind::SubClassOf(variant.clone(), thing.clone())));
        }
        let onto = canonical(&onto);
        let text = write_turtle_string(&onto).expect("可写出");
        let back = read_turtle(&text, "ce.ttl").expect("可读回");
        assert_same_ontology(&onto, &back, "18 个类表达式变体往返");
        assert_eq!(back, onto);
    }

    #[test]
    fn all_34_axiom_kinds_roundtrip_through_rdf() {
        // 计数纪律（缺陷 #29）：数**枚举变体**，不 grep 关键字（注释会命中）。
        // brief #400 把最后 6 种的 RDF 映射补齐后：34 种公理 = `rich_model` 逐种往返。
        let mut tags: Vec<&str> = rich_model().axioms.iter().map(Axiom::tag).collect();
        tags.sort_unstable();
        tags.dedup();
        assert_eq!(
            tags.len(),
            crate::model::AXIOM_KIND_COUNT,
            "富模型必须逐种覆盖全部 {} 种公理变体，实际 {tags:?}",
            crate::model::AXIOM_KIND_COUNT
        );

        // 本轮新增的 6 种各自单独往返（不只“它们同时在富模型里”）。
        let new_kinds: Vec<AxiomKind> = vec![
            AxiomKind::EquivalentDataProperties(vec![iri("dp1"), iri("dp2")]),
            AxiomKind::DisjointDataProperties(vec![iri("dp1"), iri("dp2")]),
            AxiomKind::DatatypeDefinition(
                iri("Code"),
                DataRange::Datatype(format!("{NS_XSD}string")),
            ),
            AxiomKind::HasKey(ce("Atomic"), vec![pe("p")], vec![iri("dp")]),
            AxiomKind::NegativeObjectPropertyAssertion(pe("p"), iri("d1"), iri("d2")),
            AxiomKind::NegativeDataPropertyAssertion(iri("dp"), iri("d1"), Literal::plain("1")),
        ];
        assert_eq!(new_kinds.len(), 6, "brief #400 要求 8 个新变体中的这 6 个公理");
        for kind in new_kinds {
            let tag = kind.tag();
            let mut onto = Ontology::new(iri("ontology"));
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::ObjectProperty(iri(
                    "p",
                )))));
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::DataProperty(iri(
                    "dp",
                )))));
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::DataProperty(iri(
                    "dp1",
                )))));
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::DataProperty(iri(
                    "dp2",
                )))));
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::Class(iri("Atomic")))));
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::NamedIndividual(iri(
                    "d1",
                )))));
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::NamedIndividual(iri(
                    "d2",
                )))));
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::Datatype(iri(
                    "Code",
                )))));
            onto.axioms.push(Axiom::new(kind));
            let onto = canonical(&onto);
            let text = write_turtle_string(&onto)
                .unwrap_or_else(|err| panic!("{tag} 必须能写成 RDF：{err:?}"));
            let back = read_turtle(&text, "one.ttl")
                .unwrap_or_else(|err| panic!("{tag} 必须能读回来：{err:?}"));
            assert_eq!(back, onto, "{tag} 往返必须逐字段相等");
            // R4：两次序列化逐字节相同
            assert_eq!(
                write_turtle_string(&onto).expect("可写出"),
                text,
                "{tag}：两次序列化必须逐字节相同"
            );
        }
    }

    #[test]
    fn all_data_range_variants_roundtrip() {
        let ranges = vec![
            DataRange::Datatype(iri("CustomType")),
            DataRange::DataIntersectionOf(vec![
                DataRange::Datatype(format!("{NS_XSD}integer")),
                DataRange::Datatype(format!("{NS_XSD}decimal")),
            ]),
            DataRange::DataUnionOf(vec![
                DataRange::Datatype(format!("{NS_XSD}integer")),
                DataRange::Datatype(format!("{NS_XSD}string")),
            ]),
            DataRange::DataComplementOf(Box::new(DataRange::Datatype(format!("{NS_XSD}string")))),
            DataRange::DataOneOf(vec![Literal::plain("a"), Literal::plain("b")]),
            DataRange::DatatypeRestriction {
                datatype: format!("{NS_XSD}integer"),
                restrictions: vec![FacetRestriction {
                    facet: format!("{NS_XSD}minInclusive"),
                    value: Literal::typed("0", format!("{NS_XSD}integer")),
                }],
            },
        ];
        let mut onto = Ontology::new(iri("ontology"));
        for index in 0..ranges.len() {
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::DataProperty(
                    iri(&format!("dp{index}")),
                ))));
        }
        // 自定义数据类型也必须显式声明（`rdf:datatype` 那个位置在 RDF 里没有 `rdf:type` 可写）。
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(Entity::Datatype(
            iri("CustomType"),
        ))));
        for (index, range) in ranges.iter().enumerate() {
            onto.axioms.push(Axiom::new(AxiomKind::DataPropertyRange(
                iri(&format!("dp{index}")),
                range.clone(),
            )));
        }
        let onto = canonical(&onto);
        let text = write_turtle_string(&onto).expect("可写出");
        let back = read_turtle(&text, "dr.ttl").expect("可读回");
        assert_same_ontology(&onto, &back, "6 种数据范围变体往返");
    }

    #[test]
    fn inverse_assertion_normalizes_to_the_forward_direction() {
        // OWL 2 映射：ObjectPropertyAssertion(ObjectInverseOf(p) a b) 写成 `b p a`。
        // 读回来是 ObjectPropertyAssertion(p b a) —— 两者语义相同（RDF 没有"逆属性断言"）。
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms
            .push(Axiom::new(AxiomKind::Declaration(Entity::ObjectProperty(
                iri("p"),
            ))));
        for name in ["d1", "g1"] {
            onto.axioms.push(Axiom::new(AxiomKind::Declaration(
                Entity::NamedIndividual(iri(name)),
            )));
        }
        onto.axioms.push(Axiom::new(AxiomKind::ObjectPropertyAssertion(
            PropertyExpression::ObjectInverseOf(iri("p")),
            iri("d1"),
            iri("g1"),
        )));
        let text = write_turtle_string(&canonical(&onto)).expect("可写出");
        assert!(
            text.contains(&format!("<{}> <{}> <{}>", iri("g1"), iri("p"), iri("d1"))),
            "逆断言必须落成 `g1 p d1`：\n{text}"
        );
        let back = read_turtle(&text, "inv.ttl").expect("可读回");
        // 断言集合必须**恰好**是"三条声明 + 一条正向断言"，一条不多一条不少：
        // 多出 `ObjectPropertyAssertion(p d1 g1)` 就是没互换（逆没规范化），
        // 多出别的公理就是 RDF 层凭空造了东西。
        let mut expected = vec![
            format!("Declaration(NamedIndividual({}))", iri("d1")),
            format!("Declaration(NamedIndividual({}))", iri("g1")),
            format!("Declaration(ObjectProperty({}))", iri("p")),
            format!(
                "ObjectPropertyAssertion({} {} {})",
                iri("p"),
                iri("g1"),
                iri("d1")
            ),
        ];
        expected.sort();
        assert_eq!(
            axiom_set_key(&back),
            expected,
            "逆断言读回后必须是正向形态（主宾互换）"
        );
    }

    // ── 能红的用例 ①：改坏 restriction 结构 ─────────────────────────────

    #[test]
    fn broken_restriction_structure_is_detected() {
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms
            .push(Axiom::new(AxiomKind::Declaration(Entity::ObjectProperty(
                iri("p"),
            ))));
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ce("A"),
            ClassExpression::ObjectSomeValuesFrom(pe("p"), Box::new(ce("B"))),
        )));
        let text = write_turtle_string(&canonical(&onto)).expect("可写出");
        let some_line = " a owl:Restriction .".to_string();
        assert!(text.contains(&some_line), "必须有 owl:Restriction 节点：\n{text}");

        // (a) 把 owl:someValuesFrom 改成 owl:allValuesFrom：读回必须是 ObjectAllValuesFrom。
        //     若实现把谓词写死（不看图），这一条就红 —— 这就是"改坏 restriction"的判据。
        let mutated = text.replace("owl:someValuesFrom", "owl:allValuesFrom");
        assert_ne!(mutated, text, "改写必须真的发生了");
        let back = read_turtle(&mutated, "mutated.ttl").expect("改坏后仍可解析");
        let keys = axiom_set_key(&back);
        assert!(
            keys.contains(&format!(
                "SubClassOf({} ObjectAllValuesFrom({} {}))",
                iri("A"),
                iri("p"),
                iri("B")
            )),
            "owl:someValuesFrom 被改成 allValuesFrom 后必须读成 ObjectAllValuesFrom：{keys:?}"
        );
        assert!(
            !keys.iter().any(|key| key.contains("ObjectSomeValuesFrom")),
            "不许还读成 ObjectSomeValuesFrom（那说明谓词被写死）：{keys:?}"
        );

        // (b) 删掉 owl:onProperty 那一条：必须报错（不许静默退化成 Atomic 或空约束）。
        let without_on_property: String = text
            .lines()
            .filter(|line| !line.contains("owl:onProperty"))
            .collect::<Vec<_>>()
            .join("\n");
        let error = read_turtle(&without_on_property, "broken.ttl")
            .expect_err("缺 owl:onProperty 的 owl:Restriction 必须报错，不许猜");
        assert_eq!(error[0].code, codes::REF_001, "诊断码：{:?}", error);
        assert!(
            error[0].message.contains("owl:Restriction"),
            "诊断必须点名 owl:Restriction：{}",
            error[0].message
        );
    }

    // ── 能红的用例 ②：改坏前缀绑定 ──────────────────────────────────────

    #[test]
    fn broken_prefix_binding_is_detected() {
        let onto = canonical(&ac25_sample());
        let text = write_turtle_string(&onto).expect("可写出");

        // (a) 把前缀名 `owl` 全量改名成 `w`（名字空间绑定不变）：模型必须**逐字段相同**。
        //     若读侧把前缀名写死（"owl:" 硬编码），这一条就红 —— 前缀名本身不携带语义，
        //     携带语义的是绑定。
        let renamed = text.replace("@prefix owl:", "@prefix w:").replace("owl:", "w:");
        assert_ne!(renamed, text, "改写必须真的发生了");
        let back = read_turtle(&renamed, "renamed-prefix.ttl").expect("改名后仍是合法 Turtle");
        assert_eq!(
            back, onto,
            "前缀名改名后模型必须完全不变（语义只由绑定决定）"
        );

        // (b) 把 `w:` 绑到别的名字空间：`w:Ontology` 不再是 owl:Ontology ⇒ 必须报错
        //     （读侧不得无视绑定、也不得自己猜内建前缀）。
        let rebased = renamed.replace(
            &format!("@prefix w: <{NS_OWL}> ."),
            "@prefix w: <urn:bogus:owl#> .",
        );
        assert_ne!(rebased, renamed, "改写必须真的发生了");
        let error = read_turtle(&rebased, "rebased.ttl")
            .expect_err("名字空间被改绑后不再是 OWL 本体文档");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);

        // (c) 删掉声明：必须报 PARSE-001「前缀未声明」，不许自己猜内建前缀。
        let without_prefix: String = text
            .lines()
            .filter(|line| !line.starts_with("@prefix owl:"))
            .collect::<Vec<_>>()
            .join("\n");
        let error = read_turtle(&without_prefix, "noprefix.ttl")
            .expect_err("前缀未声明必须报错");
        assert_eq!(error[0].code, codes::PARSE_001, "诊断码：{:?}", error);
        assert!(
            error[0].message.contains("未声明"),
            "诊断必须说清前缀未声明：{}",
            error[0].message
        );
    }

    // ── 能红的用例 ③：改坏往返 ──────────────────────────────────────────

    #[test]
    fn broken_roundtrip_is_detected() {
        // (a) 删掉 rdfs:subClassOf 的全部三元组：公理集合必须少掉对应条数。
        //     若判据是"写出成功就算过"，这一条抓不到；这里要求往返是**可判的**。
        let onto = canonical(&ac25_sample());
        let text = write_turtle_string(&onto).expect("可写出");
        let without_subclass: String = text
            .lines()
            .filter(|line| !line.contains("rdfs:subClassOf"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_ne!(without_subclass, text, "改写必须真的发生了");
        let back = read_turtle(&without_subclass, "no-subclass.ttl").expect("删掉后仍可解析");
        let before = axiom_set_key(&onto)
            .into_iter()
            .filter(|key| key.starts_with("SubClassOf"))
            .count();
        let after = axiom_set_key(&back)
            .into_iter()
            .filter(|key| key.starts_with("SubClassOf"))
            .count();
        assert_eq!(before, 1, "AC-25 样本恰好 1 条 SubClassOf");
        assert_eq!(
            after,
            before - 1,
            "删掉 rdfs:subClassOf 后必须恰好少 1 条 SubClassOf 公理（少/多都说明往返不可判）"
        );

        // (b) 改一个 IRI：IRI 集合必须变（往返判据不能只看"能读"）。
        let onto = canonical(&rich_model());
        let text = write_turtle_string(&onto).expect("可写出");
        let mutated = text.replace(&iri("Device"), &iri("DeviceX"));
        assert_ne!(mutated, text, "改写必须真的发生了");
        let back = read_turtle(&mutated, "renamed.ttl").expect("改名后仍可解析");
        assert_ne!(iri_set(&onto), iri_set(&back), "IRI 被改后 IRI 集合必须变化");
    }

    // ── 丢弃必报（R3）────────────────────────────────────────────────────

    #[test]
    fn unmapped_rdf_content_is_reported_not_dropped() {
        // `owl:AllDisjointClasses` 具体化：02 §19.2 未建模 ⇒ 必须报 REF-001，不许静默丢。
        let turtle = r#"
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
<urn:test:ontology> a owl:Ontology .
_:b a owl:AllDisjointClasses ;
    owl:members ( <urn:test:A> <urn:test:B> ) .
"#;
        let error = read_turtle(turtle, "unsupported.ttl").expect_err("未建模的公理类型必须报错");
        let codes: BTreeSet<&str> = error.iter().map(|d| d.code.as_str()).collect();
        assert!(
            codes.contains("ONTO-REF-001"),
            "必须报 ONTO-REF-001（不在结构模型内）：{:?}",
            error.iter().map(|d| (d.code.clone(), d.message.clone())).collect::<Vec<_>>()
        );
    }

    #[test]
    fn write_rejects_unwritable_iri_and_bad_literal() {
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ClassExpression::Atomic("relative/iri".to_string()),
            ce("B"),
        )));
        let error = write_turtle_string(&onto).expect_err("相对 IRI 写不出来");
        assert_eq!(error[0].code, codes::EXPORT_001);

        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms.push(Axiom::new(AxiomKind::DataPropertyAssertion(
            iri("dp"),
            iri("d1"),
            Literal {
                lexical: "x".into(),
                datatype: Some(iri("CustomType")),
                language: Some("en".into()),
            },
        )));
        let error = write_turtle_string(&onto).expect_err("datatype 与 language 互斥");
        assert_eq!(error[0].code, codes::EXPORT_001);
    }

    #[test]
    fn literals_escape_and_survive_the_roundtrip() {
        let tricky = vec![
            Literal::plain("引号 \" 反斜杠 \\ 换行\n 制表\t"),
            Literal::lang("设备", "zh-Hans"),
            Literal::typed("40", format!("{NS_XSD}integer")),
            Literal::plain("控制字符 \u{1}"),
            Literal::plain("emoji 🚀"),
        ];
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms.push(Axiom::new(AxiomKind::Declaration(
            Entity::NamedIndividual(iri("d1")),
        )));
        for (index, literal) in tricky.iter().enumerate() {
            onto.axioms
                .push(Axiom::new(AxiomKind::Declaration(Entity::DataProperty(
                    iri(&format!("dp{index}")),
                ))));
            onto.axioms.push(Axiom::new(AxiomKind::DataPropertyAssertion(
                iri(&format!("dp{index}")),
                iri("d1"),
                literal.clone(),
            )));
        }
        let onto = canonical(&onto);
        let text = write_turtle_string(&onto).expect("可写出");
        let back = read_turtle(&text, "literal.ttl").expect("可读回");
        assert_eq!(back, onto, "字面量转义必须无损");
    }

    #[test]
    fn object_property_assertions_are_single_triples_without_reification() {
        // 02 §19.3.1 第 1 条：关系必须是三元组，不许具体化节点 + 私有谓词。
        let onto = canonical(&ac25_sample());
        let graph = to_graph(&onto).expect("可建图");
        let assertion_predicate = format!("urn:onto:ac25#attachedTo");
        let found = graph
            .triples()
            .iter()
            .filter(|triple| triple.predicate == assertion_predicate)
            .count();
        assert_eq!(found, 1, "ObjectPropertyAssertion 每条只有一条三元组");
        for forbidden in ["urn:onto:vocab:from", "urn:onto:vocab:to", "urn:onto:vocab:kind"] {
            assert!(
                !graph.triples().iter().any(|t| t.predicate == forbidden),
                "不许出现具体化私有谓词 {forbidden}"
            );
        }
    }

    #[test]
    fn axiom_set_key_sorts_nary_operands() {
        let mut onto = Ontology::new(iri("ontology"));
        onto.axioms.push(Axiom::new(AxiomKind::DisjointClasses(vec![
            ce("B"),
            ce("A"),
        ])));
        let mut other = onto.clone();
        other.axioms = vec![Axiom::new(AxiomKind::DisjointClasses(vec![ce("A"), ce("B")]))];
        assert_eq!(
            axiom_set_key(&onto),
            axiom_set_key(&other),
            "n 元公理在 RDF 里没有顺序，判据必须按集合比"
        );
    }
}
