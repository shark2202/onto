//! check —— OWL 2 的 **DL 结构校验**（`02-设计.md` §19.4，`04 AC-26`）。
//!
//! # 边界（先读这段）
//!
//! 本模块只做**语法/结构**判定。**不做推理**（NG-01）：不判蕴含、不做 tableau 分类、
//! 不求解一致性、不自动实例化；**不做** GUI 编辑器（NG-04）。需要推理请把模型写成
//! Functional Syntax（[`crate::syntax::write_functional_string`]）交给 ELK / HermiT。
//!
//! 具体地说，"不推理"是可检的：`SubClassOf(:A :B)` + `SubClassOf(:B :C)` +
//! `ClassAssertion(:A :i)` **不会**推出 `:i` 属于 `:C`，因此也不会因此报任何冲突；
//! 互斥类的冲突只按**直接** `ClassAssertion` 判定（见 [`check_disjoint_classes_conflicts`]）。
//!
//! # 五类检查与确定码（R2：不造新码）
//!
//! | 检查 | 码 | 触发条件 |
//! |---|---|---|
//! | non-simple property 限制 | `ONTO-TYPE-001` | 非简单属性（`Transitive`、属性链上、或它们的超属性/逆属性）被用于 `ObjectAllValuesFrom` 或基数限制 |
//! | punning | `ONTO-TYPE-001` | 同一 IRI 既作类又作个体（§19.4 在 DL 下禁止；Full 允许） |
//! | `DisjointClasses` 冲突 | `ONTO-CONFLICT-001` | 个体同时属于两个互斥类（含 `DisjointUnion` 展开的互斥对） |
//! | 基数合法性 | `ONTO-CARD-001` | 同一属性上 `min > max`、`exact` 落在 `[min, max]` 之外、或两个不同的 `exact` |
//! | 未声明 IRI | `ONTO-REF-001` | 被引用但无 `Declaration(...)`（内建 `owl:`/`rdf:`/`rdfs:`/`xsd:` 四族豁免） |
//!
//! 每条诊断都带 `subject`（被点名的 IRI）与 `hint`（怎么改），**没有**"报个总数"的分支。
//!
//! # 两条已知的"不可表示"（不是漏检，是模型层就挡住了）
//!
//! §19.4 的基数判据里还有"负基数、非整数字面量"。`model::ClassExpression` 的 `n` 是
//! `u32`，负基数**在结构上不可表示**：语法层读到 `ObjectMinCardinality( -1 <p> )` 会报
//! `ONTO-PARSE-001`（用例 [`tests::negative_and_non_integer_cardinality_are_rejected_at_the_syntax_layer`]）。
//! 也就是说这一类错误在**更早的一层**就红了，不会静默变成合法模型。
//!
//! # 确定性（R4）
//!
//! 输出按 `(检查类别顺序, subject, 码, 说明)` 排序并去重；遍历只用 `BTreeMap`/`BTreeSet`，
//! 不出现 `HashMap` 迭代序。同一模型两次调用的诊断序列**逐字段相同**。
//!
//! # 与 [`crate::syntax`] 的闭世界检查是**两份独立实现**（故意的）
//!
//! `syntax::read_functional` 在**读入时**就按闭世界报 `ONTO-REF-001`；本模块对**任意来源**
//! 的模型（包括 `@owl-rdf` 从 Turtle/RDF-XML 转换出来的、或调用方手工构造的）再判一次。
//! 两份实现对"豁免谁"的口径必须一致（内建四族词表），否则同一条本体在 `import` 与
//! `check` 两条路径上会给出不同结论——用例 [`tests::builtin_vocabulary_is_exempt_from_ref_001`]
//! 钉住这个口径。

use std::collections::{BTreeMap, BTreeSet};

use onto_core::api::{codes, Diagnostic};
use serde::{Deserialize, Serialize};

use crate::model::{
    Annotation, AnnotationSubject, AnnotationValue, Axiom, AxiomKind, ClassExpression, DataRange,
    Literal, Ontology,
};

// ---------------------------------------------------------------------------
// 检查类别
// ---------------------------------------------------------------------------

/// 五类 DL 结构检查（§19.4 的表格逐行）。
///
/// 类别是**给机器读的**：`ONTO-TYPE-001` 同时被 non-simple 与 punning 使用，
/// 只靠码分不开这两类，所以报告里必须带类别（AC-26 要按类各给一份证据）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckKind {
    /// non-simple property 被用于 `AllValuesFrom`/基数限制。
    NonSimpleProperty,
    /// 同一 IRI 既作类又作个体。
    Punning,
    /// 个体同时属于两个互斥类。
    DisjointClassesConflict,
    /// 基数自相矛盾（`min > max` 等）。
    Cardinality,
    /// 被引用但未声明。
    UndeclaredIri,
}

impl CheckKind {
    /// §19.4 表格顺序（报告与遍历的稳定顺序）。
    pub const ALL: [CheckKind; 5] = [
        CheckKind::NonSimpleProperty,
        CheckKind::Punning,
        CheckKind::DisjointClassesConflict,
        CheckKind::Cardinality,
        CheckKind::UndeclaredIri,
    ];

    /// 该类别使用的诊断码（R2：只用 02 §14.1 已注册的族与 03 §4 已列码）。
    pub fn code(self) -> &'static str {
        match self {
            // 两类都落在"类型/结构不合法"。
            CheckKind::NonSimpleProperty | CheckKind::Punning => codes::TYPE_001,
            CheckKind::DisjointClassesConflict => codes::CONFLICT_001,
            CheckKind::Cardinality => codes::CARD_001,
            CheckKind::UndeclaredIri => codes::REF_001,
        }
    }

    /// 稳定的机器可读名（`--json` 的键；不是诊断码）。
    pub fn as_str(self) -> &'static str {
        match self {
            CheckKind::NonSimpleProperty => "non-simple-property",
            CheckKind::Punning => "punning",
            CheckKind::DisjointClassesConflict => "disjoint-classes-conflict",
            CheckKind::Cardinality => "cardinality",
            CheckKind::UndeclaredIri => "undeclared-iri",
        }
    }

    /// 是否属于"OWL 2 DL 结构性违规"。
    ///
    /// 未声明 IRI 是**闭世界策略**（§19.3）而不是 DL 表达力问题，所以它**不**把本体
    /// 推出 DL——`profile` 判定用这个口径区分 `DL` 与 `Full`（见 [`crate::profile`]）。
    pub fn is_dl_structural(self) -> bool {
        !matches!(self, CheckKind::UndeclaredIri)
    }
}

// ---------------------------------------------------------------------------
// 报告
// ---------------------------------------------------------------------------

/// 一条违规：类别 + 诊断（码/`subject`/`hint` 都在诊断里）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Violation {
    pub kind: CheckKind,
    pub diagnostic: Diagnostic,
}

impl Violation {
    /// 诊断码。
    pub fn code(&self) -> &str {
        &self.diagnostic.code
    }

    /// 被点名的 IRI。
    pub fn subject(&self) -> Option<&str> {
        self.diagnostic.subject.as_deref()
    }
}

/// 结构校验报告（`04 AC-26` 的三态判定与 `--json` 输出的数据源）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    /// 按 `(类别顺序, subject, 码, 说明)` 排序去重后的全部违规。
    pub violations: Vec<Violation>,
}

impl CheckReport {
    /// 无违规（AC-26 的"通过"；`false` 时退出码 = 1）。
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// 某一类的违规条数（AC-26 按类取证据：5 类各应 >= 1）。
    pub fn count(&self, kind: CheckKind) -> usize {
        self.violations.iter().filter(|v| v.kind == kind).count()
    }

    /// 出现违规的类别（按 §19.4 表格顺序）。
    pub fn kinds(&self) -> Vec<CheckKind> {
        CheckKind::ALL
            .into_iter()
            .filter(|kind| self.count(*kind) > 0)
            .collect()
    }

    /// 某一类的全部 `subject`（按序；验收断言"点名到 IRI"用）。
    pub fn subjects(&self, kind: CheckKind) -> Vec<&str> {
        self.violations
            .iter()
            .filter(|v| v.kind == kind)
            .filter_map(|v| v.subject())
            .collect()
    }

    /// 全部诊断（借用）。
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.violations
            .iter()
            .map(|v| v.diagnostic.clone())
            .collect()
    }

    /// 全部诊断（消耗）。
    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.violations.into_iter().map(|v| v.diagnostic).collect()
    }
}

// ---------------------------------------------------------------------------
// 主入口
// ---------------------------------------------------------------------------

/// 跑全部五类检查，返回诊断（空 `Vec` = 通过）。
///
/// 这是给 CLI 的**唯一**入口：失败时诊断非空（R3），不返回"只给个布尔"的形态。
pub fn check(onto: &Ontology) -> Vec<Diagnostic> {
    check_report(onto).into_diagnostics()
}

/// 跑全部五类检查，返回带类别归类的报告（`--json` 的 `counts`/`kinds` 用它）。
pub fn check_report(onto: &Ontology) -> CheckReport {
    let mut violations = Vec::new();
    for kind in CheckKind::ALL {
        let found = match kind {
            CheckKind::NonSimpleProperty => check_non_simple_property_restrictions(onto),
            CheckKind::Punning => check_punning(onto),
            CheckKind::DisjointClassesConflict => check_disjoint_classes_conflicts(onto),
            CheckKind::Cardinality => check_cardinality_legality(onto),
            CheckKind::UndeclaredIri => check_undeclared_iris(onto),
        };
        violations.extend(found.into_iter().map(|diagnostic| Violation {
            kind,
            diagnostic,
        }));
    }
    CheckReport { violations }
}

// ---------------------------------------------------------------------------
// 1. non-simple property 限制（ONTO-TYPE-001）
// ---------------------------------------------------------------------------

/// 非简单属性的限制（§19.4 第 1 行）。
///
/// 判定分两步：**先求非简单属性集合**（不动点），**再**看它是否出现在
/// `ObjectAllValuesFrom` 或基数限制里。两步顺序不能反——直接扫一遍会让
/// "属性链上的属性"与"超属性"漏判。
pub fn check_non_simple_property_restrictions(onto: &Ontology) -> Vec<Diagnostic> {
    let non_simple = non_simple_properties(onto);
    if non_simple.is_empty() {
        return Vec::new();
    }

    let mut out: Vec<Diagnostic> = Vec::new();
    for axiom in &onto.axioms {
        walk_axiom_class_expressions(axiom, &mut |expr| {
            let (feature, property) = match expr {
                ClassExpression::ObjectAllValuesFrom(property, _) => {
                    ("ObjectAllValuesFrom", property)
                }
                ClassExpression::ObjectMinCardinality { property, .. } => {
                    ("ObjectMinCardinality", property)
                }
                ClassExpression::ObjectMaxCardinality { property, .. } => {
                    ("ObjectMaxCardinality", property)
                }
                ClassExpression::ObjectExactCardinality { property, .. } => {
                    ("ObjectExactCardinality", property)
                }
                // OWL 2 DL §11.2：非简单属性也不得出现在 `ObjectHasSelf`（自反限制需要
                // 简单性才能保持可判定）。
                ClassExpression::ObjectHasSelf(property) => ("ObjectHasSelf", property),
                _ => return,
            };
            let iri = property.iri();
            if !non_simple.contains(iri) {
                return;
            }
            out.push(
                Diagnostic::error(
                    codes::TYPE_001,
                    format!("非简单属性 <{iri}> 不得用于 {feature}（OWL 2 DL 只允许简单属性出现在基数、全称限制与自反限制里）"),
                )
                .with_subject(iri)
                .with_hint(
                    "把该属性从 TransitiveObjectProperty / SubObjectPropertyOf 链上移除，\
                     或把限制换成 ObjectSomeValuesFrom（02 §19.4 第 1 行）",
                ),
            );
        });
    }
    sorted_unique(out)
}

/// 非简单属性集合（§19.4：传递属性、属性链上的属性、它们的超属性与逆属性）。
///
/// 不动点迭代直到稳定；用 `BTreeSet` 保证顺序确定。
fn non_simple_properties(onto: &Ontology) -> BTreeSet<String> {
    let mut non_simple: BTreeSet<String> = BTreeSet::new();

    // 种子：Transitive 与长度 >= 2 的属性链（链本身及其超属性都非简单）。
    for axiom in &onto.axioms {
        match &axiom.kind {
            AxiomKind::TransitiveObjectProperty(property) => {
                non_simple.insert(property.iri().to_string());
            }
            AxiomKind::SubObjectPropertyOf(chain, sup) if chain.len() >= 2 => {
                for member in chain {
                    non_simple.insert(member.iri().to_string());
                }
                non_simple.insert(sup.iri().to_string());
            }
            _ => {}
        }
    }

    // 闭包：超属性、等价属性、逆属性同样非简单（子属性**不**继承——方向只有向上）。
    loop {
        let mut grew = false;
        for axiom in &onto.axioms {
            match &axiom.kind {
                AxiomKind::SubObjectPropertyOf(chain, sup) if chain.len() == 1 => {
                    let sub = chain[0].iri();
                    if non_simple.contains(sub) && non_simple.insert(sup.iri().to_string()) {
                        grew = true;
                    }
                }
                AxiomKind::EquivalentObjectProperties(items) => {
                    if items.iter().any(|item| non_simple.contains(item.iri())) {
                        for item in items {
                            if non_simple.insert(item.iri().to_string()) {
                                grew = true;
                            }
                        }
                    }
                }
                AxiomKind::InverseObjectProperties(a, b) => {
                    if non_simple.contains(a.iri()) && non_simple.insert(b.iri().to_string()) {
                        grew = true;
                    }
                    if non_simple.contains(b.iri()) && non_simple.insert(a.iri().to_string()) {
                        grew = true;
                    }
                }
                _ => {}
            }
        }
        if !grew {
            return non_simple;
        }
    }
}

// ---------------------------------------------------------------------------
// 2. punning（ONTO-TYPE-001）
// ---------------------------------------------------------------------------

/// punning：同一 IRI 既作类又作个体（§19.4 第 2 行）。
///
/// 口径：**声明与出现都算**（`Declaration(Class(:X))` + `Declaration(NamedIndividual(:X))`
/// 必须红；只在 `SubClassOf` 左侧出现、又在 `ClassAssertion` 里当个体，同样红）。
/// `owl:Thing`/`owl:Nothing` 之类内建类**不**参与 punning（它们不是可改名的实体）。
pub fn check_punning(onto: &Ontology) -> Vec<Diagnostic> {
    let classes = class_iris(onto);
    let individuals = individual_iris(onto);

    let mut out = Vec::new();
    for iri in classes.intersection(&individuals) {
        out.push(
            Diagnostic::error(
                codes::TYPE_001,
                format!("IRI <{iri}> 同时用作类与个体（punning；02 §19.4 在 OWL 2 DL 下禁止）"),
            )
            .with_subject(iri.clone())
            .with_hint(format!(
                "改名区分两者，如 <{iri}_Individual> 与 <{iri}_Class>；需要 punning 请改用 OWL 2 Full"
            )),
        );
    }
    sorted_unique(out)
}

/// 作类使用的 IRI（声明 + 类表达式里出现的原子类 + `DisjointUnion` 的主类）。
fn class_iris(onto: &Ontology) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for axiom in &onto.axioms {
        if let AxiomKind::Declaration(entity) = &axiom.kind {
            if entity.kind() == crate::model::EntityKind::Class {
                set.insert(entity.iri().to_string());
            }
        }
        if let AxiomKind::DisjointUnion(iri, _) = &axiom.kind {
            set.insert(iri.clone());
        }
        walk_axiom_class_expressions(axiom, &mut |expr| {
            if let ClassExpression::Atomic(iri) = expr {
                set.insert(iri.clone());
            }
        });
    }
    set
}

/// 作个体使用的 IRI（声明 + 断言里的主语/宾语 + `ObjectHasValue` 的个体）。
fn individual_iris(onto: &Ontology) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for axiom in &onto.axioms {
        match &axiom.kind {
            AxiomKind::Declaration(entity) => {
                if entity.kind() == crate::model::EntityKind::NamedIndividual {
                    set.insert(entity.iri().to_string());
                }
            }
            AxiomKind::ClassAssertion(_, individual) => {
                set.insert(individual.clone());
            }
            AxiomKind::ObjectPropertyAssertion(_, subject, object) => {
                set.insert(subject.clone());
                set.insert(object.clone());
            }
            AxiomKind::DataPropertyAssertion(_, subject, _) => {
                set.insert(subject.clone());
            }
            AxiomKind::SameIndividual(items) | AxiomKind::DifferentIndividuals(items) => {
                set.extend(items.iter().cloned());
            }
            _ => {}
        }
        walk_axiom_class_expressions(axiom, &mut |expr| {
            if let ClassExpression::ObjectHasValue(_, individual) = expr {
                set.insert(individual.clone());
            }
        });
    }
    set
}

// ---------------------------------------------------------------------------
// 3. DisjointClasses 冲突（ONTO-CONFLICT-001）
// ---------------------------------------------------------------------------

/// 个体同时属于两个互斥类（§19.4 第 3 行）。
///
/// **只按直接 `ClassAssertion` 判定**：`SubClassOf` 的传递/继承属于推理，本模块不做
/// （NG-01）。`DisjointUnion(:C :A :B)` 展开成 `(:C :A)`/`(:C :B)`/`(:A :B)` 三对。
pub fn check_disjoint_classes_conflicts(onto: &Ontology) -> Vec<Diagnostic> {
    let mut individual_classes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for axiom in &onto.axioms {
        if let AxiomKind::ClassAssertion(expr, individual) = &axiom.kind {
            if let Some(class) = expr.as_atomic() {
                individual_classes
                    .entry(individual.clone())
                    .or_default()
                    .insert(class.clone());
            }
        }
    }
    if individual_classes.is_empty() {
        return Vec::new();
    }

    let mut disjoint_pairs: BTreeSet<(String, String)> = BTreeSet::new();
    for axiom in &onto.axioms {
        match &axiom.kind {
            AxiomKind::DisjointClasses(items) => {
                let classes = atomic_classes(items);
                for (a, b) in pairwise(&classes) {
                    disjoint_pairs.insert((a, b));
                }
            }
            AxiomKind::DisjointUnion(iri, items) => {
                let mut classes = vec![iri.clone()];
                classes.extend(atomic_classes(items));
                for (a, b) in pairwise(&classes) {
                    disjoint_pairs.insert((a, b));
                }
            }
            _ => {}
        }
    }
    if disjoint_pairs.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for (individual, classes) in &individual_classes {
        for (a, b) in &disjoint_pairs {
            if !(classes.contains(a) && classes.contains(b)) {
                continue;
            }
            out.push(
                Diagnostic::error(
                    codes::CONFLICT_001,
                    format!("个体 <{individual}> 同时属于互斥类 <{a}> 与 <{b}>"),
                )
                .with_subject(individual.clone())
                .with_hint(format!(
                    "删掉 ClassAssertion(<{a}> <{individual}>) 或 ClassAssertion(<{b}> <{individual}>)，\
                     或把其中一个类从 DisjointClasses/DisjointUnion 的成员里移出"
                )),
            );
        }
    }
    sorted_unique(out)
}

fn atomic_classes(items: &[ClassExpression]) -> Vec<String> {
    items
        .iter()
        .filter_map(|expr| expr.as_atomic().cloned())
        .collect()
}

/// 两两配对（字典序规范化，保证 `(a,b)` 与 `(b,a)` 只出现一次）。
fn pairwise(items: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for i in 0..items.len() {
        for j in (i + 1)..items.len() {
            let (a, b) = (&items[i], &items[j]);
            if a == b {
                continue;
            }
            if a <= b {
                out.push((a.clone(), b.clone()));
            } else {
                out.push((b.clone(), a.clone()));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 4. 基数合法性（ONTO-CARD-001）
// ---------------------------------------------------------------------------

/// 基数自相矛盾（§19.4 第 4 行）。
///
/// 判定点：同一个 `ObjectIntersectionOf`/`DataIntersectionOf` 里，同一属性（同一填空）上
/// 的 `min`/`max`/`exact` 必须可同时满足：`min <= max`、`exact ∈ [min, max]`、
/// 两个 `exact` 相等。
///
/// 负基数与非整数基数**不可表示**（`n: u32`），在读入层就报 `ONTO-PARSE-001`
/// （见模块文档与对应用例）——不是这里漏检。
pub fn check_cardinality_legality(onto: &Ontology) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for axiom in &onto.axioms {
        walk_axiom_class_expressions(axiom, &mut |expr| {
            let ClassExpression::ObjectIntersectionOf(items) = expr else {
                return;
            };
            // (属性 key, 填空 key) -> 该属性上的基数约束
            let mut buckets: BTreeMap<(String, String), Vec<(&'static str, u32)>> = BTreeMap::new();
            for item in items {
                if let Some((feature, property, filler, n)) = object_cardinality(item) {
                    buckets
                        .entry((property, filler))
                        .or_default()
                        .push((feature, n));
                }
            }
            for ((property, filler), entries) in buckets {
                let mut min: Option<u32> = None;
                let mut max: Option<u32> = None;
                let mut exacts: BTreeSet<u32> = BTreeSet::new();
                for (feature, n) in &entries {
                    match *feature {
                        "ObjectMinCardinality" => {
                            min = Some(min.map_or(*n, |m| m.max(*n)));
                        }
                        "ObjectMaxCardinality" => {
                            max = Some(max.map_or(*n, |m| m.min(*n)));
                        }
                        _ => {
                            exacts.insert(*n);
                        }
                    }
                }

                let filler_note = if filler.is_empty() {
                    String::new()
                } else {
                    format!("（填空 {filler}）")
                };
                let mut report = |detail: String| {
                    out.push(
                        Diagnostic::error(
                            codes::CARD_001,
                            format!("属性 {property}{filler_note} 的基数非法：{detail}"),
                        )
                        .with_subject(property.clone())
                        .with_hint(
                            "调成 min <= max 且 exact 落在区间内，或删掉多余的基数限制（02 §19.4 第 4 行）",
                        ),
                    );
                };

                if let (Some(min), Some(max)) = (min, max) {
                    if min > max {
                        report(format!("minCardinality {min} > maxCardinality {max}"));
                    }
                }
                if exacts.len() > 1 {
                    let values: Vec<String> = exacts.iter().map(u32::to_string).collect();
                    report(format!("同时声明了多个不同的 exactCardinality：{}", values.join(" / ")));
                }
                for exact in &exacts {
                    if let Some(min) = min {
                        if *exact < min {
                            report(format!("exactCardinality {exact} < minCardinality {min}"));
                        }
                    }
                    if let Some(max) = max {
                        if *exact > max {
                            report(format!("exactCardinality {exact} > maxCardinality {max}"));
                        }
                    }
                }
            }
        });
    }
    sorted_unique(out)
}

/// 对象属性基数限制 → `(关键字, 属性 key, 填空 key, n)`。
fn object_cardinality(
    expr: &ClassExpression,
) -> Option<(&'static str, String, String, u32)> {
    let (feature, n, property, filler) = match expr {
        ClassExpression::ObjectMinCardinality { n, property, filler } => {
            ("ObjectMinCardinality", *n, property, filler)
        }
        ClassExpression::ObjectMaxCardinality { n, property, filler } => {
            ("ObjectMaxCardinality", *n, property, filler)
        }
        ClassExpression::ObjectExactCardinality { n, property, filler } => {
            ("ObjectExactCardinality", *n, property, filler)
        }
        _ => return None,
    };
    let filler_key = filler
        .as_deref()
        .map(ClassExpression::key)
        .unwrap_or_default();
    Some((feature, property.key(), filler_key, n))
}

// ---------------------------------------------------------------------------
// 5. 未声明 IRI（ONTO-REF-001）
// ---------------------------------------------------------------------------

/// 被引用但未 `Declaration(...)` 的 IRI（§19.4 第 5 行，闭世界 §19.3）。
///
/// 豁免（与 [`crate::syntax`] **同一口径**，否则同一本体在 `import` 与 `check` 两条路径上
/// 会给出不同结论）：
///
/// - 内建四族词表：`owl:`/`rdf:`/`rdfs:`/`xsd:`；
/// - 公理级/本体级注解的**属性**（`Annotation(<p> ...)` 的 `<p>`）按 syntax 的口径视为已声明；
///   但 `AnnotationAssertion(<p> :s "v")` 的 `<p>` 是**引用**，没声明就报。
pub fn check_undeclared_iris(onto: &Ontology) -> Vec<Diagnostic> {
    let mut declared: BTreeSet<String> = BTreeSet::new();
    for axiom in &onto.axioms {
        if let AxiomKind::Declaration(entity) = &axiom.kind {
            declared.insert(entity.iri().to_string());
        }
        for annotation in &axiom.annotations {
            declared.insert(annotation.property.clone());
        }
    }
    for annotation in &onto.annotations {
        declared.insert(annotation.property.clone());
    }

    let mut used: BTreeSet<String> = BTreeSet::new();
    for axiom in &onto.axioms {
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
    for annotation in &onto.annotations {
        walk_annotation_iris(annotation, &mut |iri| {
            used.insert(iri.to_string());
        });
    }

    let mut out = Vec::new();
    for iri in used {
        if declared.contains(&iri) || is_builtin_vocabulary(&iri) {
            continue;
        }
        out.push(
            Diagnostic::error(codes::REF_001, format!("IRI <{iri}> 被引用但未声明"))
                .with_subject(iri)
                .with_hint("补一条 Declaration(...)，或改掉该引用（02 §19.3 闭世界）"),
        );
    }
    sorted_unique(out)
}

/// 内建词表前缀（不需要 `Declaration` 的 IRI 族；与 `syntax` 同一张表）。
fn is_builtin_vocabulary(iri: &str) -> bool {
    const BUILTIN: [&str; 4] = [
        "http://www.w3.org/2002/07/owl#",
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
        "http://www.w3.org/2000/01/rdf-schema#",
        "http://www.w3.org/2001/XMLSchema#",
    ];
    BUILTIN.iter().any(|prefix| iri.starts_with(prefix))
}

// ---------------------------------------------------------------------------
// 遍历（与 syntax 的读侧同构；本模块独立实现，避免跨 OWN 依赖）
// ---------------------------------------------------------------------------

/// 深度优先遍历一条公理里的全部类表达式（含嵌套）。
pub(crate) fn walk_axiom_class_expressions<'a>(
    axiom: &'a Axiom,
    f: &mut dyn FnMut(&'a ClassExpression),
) {
    match &axiom.kind {
        AxiomKind::SubClassOf(sub, sup) => {
            walk_class_expression(sub, f);
            walk_class_expression(sup, f);
        }
        AxiomKind::EquivalentClasses(items) | AxiomKind::DisjointClasses(items) => {
            for item in items {
                walk_class_expression(item, f);
            }
        }
        AxiomKind::DisjointUnion(_, items) => {
            for item in items {
                walk_class_expression(item, f);
            }
        }
        AxiomKind::ObjectPropertyDomain(_, expr)
        | AxiomKind::ObjectPropertyRange(_, expr)
        | AxiomKind::DataPropertyDomain(_, expr) => walk_class_expression(expr, f),
        AxiomKind::HasKey(expr, _, _) => walk_class_expression(expr, f),
        AxiomKind::ClassAssertion(expr, _) => walk_class_expression(expr, f),
        _ => {}
    }
}

/// 深度优先遍历一个类表达式（自身 + 全部子表达式）。
fn walk_class_expression<'a>(expr: &'a ClassExpression, f: &mut dyn FnMut(&'a ClassExpression)) {
    f(expr);
    match expr {
        ClassExpression::Atomic(_)
        | ClassExpression::ObjectHasValue(..)
        | ClassExpression::ObjectOneOf(..)
        | ClassExpression::ObjectHasSelf(..)
        | ClassExpression::DataSomeValuesFrom(..)
        | ClassExpression::DataAllValuesFrom(..)
        | ClassExpression::DataHasValue(..) => {}
        ClassExpression::ObjectIntersectionOf(items) | ClassExpression::ObjectUnionOf(items) => {
            for item in items {
                walk_class_expression(item, f);
            }
        }
        ClassExpression::ObjectComplementOf(inner) => walk_class_expression(inner, f),
        ClassExpression::ObjectSomeValuesFrom(_, inner)
        | ClassExpression::ObjectAllValuesFrom(_, inner) => walk_class_expression(inner, f),
        ClassExpression::ObjectMinCardinality { filler, .. }
        | ClassExpression::ObjectMaxCardinality { filler, .. }
        | ClassExpression::ObjectExactCardinality { filler, .. } => {
            if let Some(inner) = filler {
                walk_class_expression(inner, f);
            }
        }
        // 数据 cardinality 的填空是 `DataRange`，不是类表达式（数据范围里的 IRI
        // 由 `walk_data_range_iris` 单独管）。
        ClassExpression::DataMinCardinality { .. }
        | ClassExpression::DataMaxCardinality { .. }
        | ClassExpression::DataExactCardinality { .. } => {}
    }
}

/// 遍历一条公理里的全部 IRI；`is_declaration_target` = `true` 表示它是
/// `Declaration(...)` 的**被声明者**（不算"引用"）。
fn walk_axiom_iris(axiom: &Axiom, f: &mut dyn FnMut(&str, bool)) {
    let mut used = |iri: &str| f(iri, false);
    match &axiom.kind {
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
        AxiomKind::ObjectPropertyAssertion(p, subject, object) => {
            used(p.iri());
            used(subject);
            used(object);
        }
        AxiomKind::NegativeObjectPropertyAssertion(p, subject, object) => {
            used(p.iri());
            used(subject);
            used(object);
        }
        AxiomKind::NegativeDataPropertyAssertion(p, subject, literal) => {
            used(p);
            used(subject);
            walk_literal_iris(literal, &mut used);
        }
        AxiomKind::DataPropertyAssertion(p, subject, literal) => {
            used(p);
            used(subject);
            walk_literal_iris(literal, &mut used);
        }
        AxiomKind::SameIndividual(items) | AxiomKind::DifferentIndividuals(items) => {
            for item in items {
                used(item);
            }
        }
        AxiomKind::AnnotationAssertion(property, subject, value) => {
            used(property);
            match subject {
                AnnotationSubject::Iri(iri) | AnnotationSubject::AnonymousIndividual(iri) => {
                    used(iri)
                }
            }
            match value {
                AnnotationValue::Iri(iri) | AnnotationValue::AnonymousIndividual(iri) => used(iri),
                AnnotationValue::Literal(literal) => walk_literal_iris(literal, &mut used),
            }
        }
        AxiomKind::Declaration(entity) => f(entity.iri(), true),
    }
}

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

// ---------------------------------------------------------------------------
// 排序去重（R4）
// ---------------------------------------------------------------------------

/// 按 `(码, subject, 说明)` 排序并去重（诊断的 `span`/`hint` 不参与排序键，
/// 同一处冲突从两条公理各报一次时只留一条）。
fn sorted_unique(mut diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    diagnostics.sort_by(|a, b| {
        (&a.code, &a.subject, &a.message).cmp(&(&b.code, &b.subject, &b.message))
    });
    diagnostics.dedup_by(|a, b| {
        a.code == b.code && a.subject == b.subject && a.message == b.message
    });
    diagnostics
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Entity, EntityKind, PropertyExpression};
    use crate::syntax::read_functional;

    const A: &str = "http://e/Animal";
    const B: &str = "http://e/Bird";
    const C: &str = "http://e/Cat";
    const P: &str = "http://e/partOf";
    const Q: &str = "http://e/q";
    const R: &str = "http://e/r";
    const I: &str = "http://e/bob";

    fn class(iri: &str) -> ClassExpression {
        ClassExpression::atomic(iri)
    }

    fn prop(iri: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri.to_string())
    }

    fn onto(axioms: Vec<AxiomKind>) -> Ontology {
        let mut ontology = Ontology::new("http://e/onto");
        ontology.axioms = axioms.into_iter().map(Axiom::new).collect();
        ontology
    }

    fn declare(iri: &str, kind: EntityKind) -> AxiomKind {
        AxiomKind::Declaration(match kind {
            EntityKind::Class => Entity::Class(iri.to_string()),
            EntityKind::ObjectProperty => Entity::ObjectProperty(iri.to_string()),
            EntityKind::DataProperty => Entity::DataProperty(iri.to_string()),
            EntityKind::AnnotationProperty => Entity::AnnotationProperty(iri.to_string()),
            EntityKind::NamedIndividual => Entity::NamedIndividual(iri.to_string()),
            EntityKind::Datatype => Entity::Datatype(iri.to_string()),
        })
    }

    // —— 1. non-simple property ——

    #[test]
    fn transitive_property_in_cardinality_reports_type_001() {
        let model = onto(vec![
            declare(P, EntityKind::ObjectProperty),
            AxiomKind::TransitiveObjectProperty(prop(P)),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectMinCardinality {
                    n: 1,
                    property: prop(P),
                    filler: None,
                },
            ),
        ]);

        let report = check_report(&model);
        assert_eq!(report.count(CheckKind::NonSimpleProperty), 1, "{report:?}");
        let violation = &report.violations[0];
        assert_eq!(violation.code(), "ONTO-TYPE-001");
        assert_eq!(violation.subject(), Some(P));
        assert!(violation
            .diagnostic
            .message
            .contains("ObjectMinCardinality"));
        assert!(violation.diagnostic.hint.is_some(), "必须给改名/改结构的提示");
    }

    #[test]
    fn transitive_property_in_object_has_self_reports_type_001() {
        // 本轮新增的 `ObjectHasSelf`（`owl:hasSelf`）同样只允许简单属性（OWL 2 DL §11.2）：
        // 传递属性 + 自反限制会破坏可判定性，必须红。
        let model = onto(vec![
            declare(P, EntityKind::ObjectProperty),
            declare(A, EntityKind::Class),
            AxiomKind::TransitiveObjectProperty(prop(P)),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectHasSelf(prop(P)),
            ),
        ]);

        let report = check_report(&model);
        assert_eq!(report.count(CheckKind::NonSimpleProperty), 1, "{report:?}");
        let violation = &report.violations[0];
        assert_eq!(violation.code(), "ONTO-TYPE-001");
        assert_eq!(violation.subject(), Some(P));
        assert!(
            violation.diagnostic.message.contains("ObjectHasSelf"),
            "必须点名是自反限制：{}",
            violation.diagnostic.message
        );
    }

    #[test]
    fn simple_property_in_object_has_self_is_clean() {
        let model = onto(vec![
            declare(P, EntityKind::ObjectProperty),
            declare(A, EntityKind::Class),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectHasSelf(prop(P)),
            ),
        ]);
        assert!(
            check_report(&model).is_clean(),
            "简单属性 + hasSelf 是合法 OWL 2 DL"
        );
    }

    #[test]
    fn has_key_operands_are_all_walked_for_undeclared_iris() {
        // `HasKey` 的三份操作数（类表达式 / 对象属性 / 数据属性）都必须进遍历：
        // 漏掉任何一份，"未声明 IRI" 就会静默通过（R3）。
        let dp = "http://e/dp";
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(P, EntityKind::ObjectProperty),
            declare(dp, EntityKind::DataProperty),
            AxiomKind::HasKey(
                ClassExpression::ObjectIntersectionOf(vec![class(A), class(B)]),
                vec![prop(P), prop(Q)],
                vec![dp.to_string(), R.to_string()],
            ),
        ]);
        let report = check_report(&model);
        let subjects = report.subjects(CheckKind::UndeclaredIri);
        assert!(subjects.contains(&B), "类表达式里的未声明 IRI 必须报：{subjects:?}");
        assert!(subjects.contains(&Q), "对象属性列表里的未声明 IRI 必须报：{subjects:?}");
        assert!(
            subjects.contains(&R),
            "数据属性列表里的未声明 IRI 必须报：{subjects:?}"
        );
    }

    #[test]
    fn property_chain_makes_chain_members_and_superproperty_non_simple_but_subproperty_stays_simple(
    ) {
        // p、q 在链上、r 是链的超属性 → 三者都非简单；s 只是 r 的子属性 → 仍是简单属性。
        let s = "http://e/s";
        let model = onto(vec![
            declare(P, EntityKind::ObjectProperty),
            declare(Q, EntityKind::ObjectProperty),
            declare(R, EntityKind::ObjectProperty),
            declare(s, EntityKind::ObjectProperty),
            declare(A, EntityKind::Class),
            declare(B, EntityKind::Class),
            declare(C, EntityKind::Class),
            AxiomKind::SubObjectPropertyOf(vec![prop(P), prop(Q)], prop(R)),
            AxiomKind::SubObjectPropertyOf(vec![prop(s)], prop(R)),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectAllValuesFrom(prop(P), Box::new(class(B))),
            ),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectAllValuesFrom(prop(R), Box::new(class(B))),
            ),
            AxiomKind::SubClassOf(
                class(C),
                ClassExpression::ObjectAllValuesFrom(prop(s), Box::new(class(B))),
            ),
        ]);

        let report = check_report(&model);
        assert_eq!(
            report.subjects(CheckKind::NonSimpleProperty),
            vec![P, R],
            "链上的 p 与超属性 r 必须红；子属性 s 不许红"
        );
        // 非简单集合的闭包（P/Q/R 全在，s 不在）另用内部函数钉一次。
        let non_simple = non_simple_properties(&model);
        assert!(non_simple.contains(P) && non_simple.contains(Q) && non_simple.contains(R));
        assert!(!non_simple.contains(s), "子属性不继承非简单性");
    }

    #[test]
    fn simple_property_in_all_values_from_is_clean() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(B, EntityKind::Class),
            declare(P, EntityKind::ObjectProperty),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectAllValuesFrom(prop(P), Box::new(class(B))),
            ),
        ]);
        assert!(check_report(&model).is_clean(), "简单属性不得误报");
    }

    // —— 2. punning ——

    #[test]
    fn punning_between_class_and_individual_reports_type_001_with_rename_hint() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(A, EntityKind::NamedIndividual),
        ]);
        let report = check_report(&model);
        assert_eq!(report.count(CheckKind::Punning), 1, "{report:?}");
        let violation = &report.violations[0];
        assert_eq!(violation.code(), "ONTO-TYPE-001");
        assert_eq!(violation.subject(), Some(A));
        assert!(
            violation.diagnostic.hint.as_deref().unwrap_or("").contains("改名"),
            "必须给'改名'提示（§19.4 第 2 行）"
        );
    }

    #[test]
    fn punning_detects_use_sites_not_only_declarations() {
        // :A 只在类位置出现（SubClassOf 左侧），又在 ClassAssertion 的个体位置出现 → 也是 punning。
        let model = onto(vec![
            declare(B, EntityKind::Class),
            AxiomKind::SubClassOf(class(A), class(B)),
            AxiomKind::ClassAssertion(class(B), A.to_string()),
        ]);
        assert_eq!(
            check_report(&model).subjects(CheckKind::Punning),
            vec![A.to_string()],
            "没有 Declaration 的 punning 也要红（声明与出现都算）"
        );
    }

    // —— 3. DisjointClasses 冲突 ——

    #[test]
    fn individual_in_two_disjoint_classes_reports_conflict_001() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(B, EntityKind::Class),
            declare(I, EntityKind::NamedIndividual),
            AxiomKind::DisjointClasses(vec![class(A), class(B)]),
            AxiomKind::ClassAssertion(class(A), I.to_string()),
            AxiomKind::ClassAssertion(class(B), I.to_string()),
        ]);
        let report = check_report(&model);
        assert_eq!(report.count(CheckKind::DisjointClassesConflict), 1, "{report:?}");
        assert_eq!(report.violations[0].code(), "ONTO-CONFLICT-001");
        assert_eq!(report.violations[0].subject(), Some(I));
    }

    #[test]
    fn single_class_assertion_against_disjoint_classes_is_clean() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(B, EntityKind::Class),
            declare(I, EntityKind::NamedIndividual),
            AxiomKind::DisjointClasses(vec![class(A), class(B)]),
            AxiomKind::ClassAssertion(class(A), I.to_string()),
        ]);
        assert!(check_report(&model).is_clean());
    }

    #[test]
    fn disjoint_union_expands_to_pairwise_conflicts() {
        let model = onto(vec![
            declare(C, EntityKind::Class),
            declare(A, EntityKind::Class),
            declare(B, EntityKind::Class),
            declare(I, EntityKind::NamedIndividual),
            AxiomKind::DisjointUnion(
                C.to_string(),
                vec![class(A), class(B)],
            ),
            AxiomKind::ClassAssertion(class(C), I.to_string()),
            AxiomKind::ClassAssertion(class(B), I.to_string()),
        ]);
        let report = check_report(&model);
        assert_eq!(report.count(CheckKind::DisjointClassesConflict), 1, "{report:?}");
        assert!(report.violations[0].diagnostic.message.contains(C));
    }

    #[test]
    fn subclass_inference_does_not_create_conflicts() {
        // 不推理：:i 只在 :A 里断言；:A ⊑ :B 不推出 :i ∈ :B，因此不报冲突。
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(B, EntityKind::Class),
            declare(I, EntityKind::NamedIndividual),
            AxiomKind::SubClassOf(class(A), class(B)),
            AxiomKind::DisjointClasses(vec![class(A), class(B)]),
            AxiomKind::ClassAssertion(class(A), I.to_string()),
        ]);
        assert_eq!(
            check_report(&model).count(CheckKind::DisjointClassesConflict),
            0,
            "SubClassOf 的传递闭包属于推理（NG-01），本模块不许做"
        );
    }

    // —— 4. 基数 ——

    #[test]
    fn min_greater_than_max_reports_card_001() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(P, EntityKind::ObjectProperty),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectIntersectionOf(vec![
                    ClassExpression::ObjectMinCardinality {
                        n: 3,
                        property: prop(P),
                        filler: None,
                    },
                    ClassExpression::ObjectMaxCardinality {
                        n: 1,
                        property: prop(P),
                        filler: None,
                    },
                ]),
            ),
        ]);
        let report = check_report(&model);
        assert_eq!(report.count(CheckKind::Cardinality), 1, "{report:?}");
        assert_eq!(report.violations[0].code(), "ONTO-CARD-001");
        assert_eq!(report.violations[0].subject(), Some(P));
        assert!(report.violations[0].diagnostic.message.contains("minCardinality 3"));
    }

    #[test]
    fn exact_cardinality_outside_min_max_and_conflicting_exacts_report_card_001() {
        // exact 2 与 max 1 冲突；两个不同 exact 也冲突；min 1 <= max 3 本身合法。
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(P, EntityKind::ObjectProperty),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectIntersectionOf(vec![
                    ClassExpression::ObjectMaxCardinality {
                        n: 1,
                        property: prop(P),
                        filler: None,
                    },
                    ClassExpression::ObjectExactCardinality {
                        n: 2,
                        property: prop(P),
                        filler: None,
                    },
                    ClassExpression::ObjectExactCardinality {
                        n: 0,
                        property: prop(P),
                        filler: None,
                    },
                ]),
            ),
        ]);
        let messages: Vec<String> = check_report(&model)
            .violations
            .iter()
            .map(|v| v.diagnostic.message.clone())
            .collect();
        assert!(
            messages.iter().any(|m| m.contains("多个不同的 exactCardinality")),
            "{messages:?}"
        );
        assert!(
            messages.iter().any(|m| m.contains("exactCardinality 2 > maxCardinality 1")),
            "{messages:?}"
        );
    }

    #[test]
    fn consistent_cardinalities_are_clean() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(P, EntityKind::ObjectProperty),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectIntersectionOf(vec![
                    ClassExpression::ObjectMinCardinality {
                        n: 1,
                        property: prop(P),
                        filler: None,
                    },
                    ClassExpression::ObjectMaxCardinality {
                        n: 3,
                        property: prop(P),
                        filler: None,
                    },
                    ClassExpression::ObjectExactCardinality {
                        n: 2,
                        property: prop(P),
                        filler: None,
                    },
                ]),
            ),
        ]);
        assert!(check_report(&model).is_clean(), "1 <= 2 <= 3，不许误报");
    }

    #[test]
    fn negative_and_non_integer_cardinality_are_rejected_at_the_syntax_layer() {
        // 负基数/非整数在模型层不可表示（n: u32）——更早的一层必须红，不能静默变合法。
        let src = "Ontology(<http://e/onto>\n\
                   Declaration(ObjectProperty(<http://e/p>))\n\
                   Declaration(Class(<http://e/A>))\n\
                   SubClassOf(<http://e/A> ObjectMinCardinality(-1 <http://e/p>))\n\
                   )\n";
        let err = read_functional(src, "negative.ofn").expect_err("负基数必须报错");
        assert_eq!(err[0].code, "ONTO-PARSE-001", "{err:?}");

        let src = "Ontology(<http://e/onto>\n\
                   Declaration(ObjectProperty(<http://e/p>))\n\
                   Declaration(Class(<http://e/A>))\n\
                   SubClassOf(<http://e/A> ObjectMaxCardinality(1.5 <http://e/p>))\n\
                   )\n";
        let err = read_functional(src, "fractional.ofn").expect_err("非整数基数必须报错");
        assert_eq!(err[0].code, "ONTO-PARSE-001", "{err:?}");
    }

    // —— 5. 未声明 IRI ——

    #[test]
    fn undeclared_iri_reports_ref_001_with_subject() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            AxiomKind::SubClassOf(class(A), class("http://e/Undeclared")),
        ]);
        let report = check_report(&model);
        assert_eq!(report.count(CheckKind::UndeclaredIri), 1, "{report:?}");
        assert_eq!(report.violations[0].code(), "ONTO-REF-001");
        assert_eq!(
            report.violations[0].subject(),
            Some("http://e/Undeclared")
        );
    }

    #[test]
    fn builtin_vocabulary_is_exempt_from_ref_001() {
        // owl:Thing / xsd 数据类型 / rdfs:label 不需要 Declaration（与 syntax 同口径）。
        let mut model = onto(vec![
            declare(A, EntityKind::Class),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectMinCardinality {
                    n: 1,
                    property: prop(P),
                    filler: Some(Box::new(class(
                        "http://www.w3.org/2002/07/owl#Thing",
                    ))),
                },
            ),
            AxiomKind::Declaration(Entity::ObjectProperty(P.to_string())),
            AxiomKind::DataPropertyRange(
                "http://e/age".to_string(),
                DataRange::Datatype("http://www.w3.org/2001/XMLSchema#integer".to_string()),
            ),
            AxiomKind::Declaration(Entity::DataProperty("http://e/age".to_string())),
        ]);
        model.axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(class(A), class(A)),
            vec![Annotation::new(
                "http://www.w3.org/2000/01/rdf-schema#label",
                AnnotationValue::Literal(Literal::plain("动物")),
            )],
        ));
        assert_eq!(
            check_report(&model).count(CheckKind::UndeclaredIri),
            0,
            "内建四族词表必须豁免"
        );
    }

    #[test]
    fn annotation_property_handling_matches_the_syntax_layer() {
        // 口径与 syntax::read_functional 一致：
        // (a) 公理级 `Annotation(<p> ...)` 的属性视为已声明（Annotation(...) 不需要 Declaration）；
        // (b) `AnnotationAssertion(<p> :s "v")` 的属性是**引用**，没声明就报 REF-001。
        let mut model = onto(vec![declare(A, EntityKind::Class)]);
        model.axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(class(A), class(A)),
            vec![Annotation::new(
                "http://e/label",
                AnnotationValue::Literal(Literal::plain("x")),
            )],
        ));
        assert_eq!(
            check_report(&model).count(CheckKind::UndeclaredIri),
            0,
            "公理级注解的属性与 syntax 同口径，不要求 Declaration"
        );

        let model = onto(vec![
            declare(A, EntityKind::Class),
            AxiomKind::AnnotationAssertion(
                "http://e/note".to_string(),
                AnnotationSubject::Iri(A.to_string()),
                AnnotationValue::Literal(Literal::plain("x")),
            ),
        ]);
        assert_eq!(
            check_report(&model).subjects(CheckKind::UndeclaredIri),
            vec!["http://e/note".to_string()],
            "AnnotationAssertion 的属性必须声明"
        );
    }

    // —— 报告与确定性 ——

    #[test]
    fn five_kinds_are_independently_counted() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(B, EntityKind::Class),
            declare(C, EntityKind::Class),
            declare(P, EntityKind::ObjectProperty),
            declare(I, EntityKind::NamedIndividual),
            // 1. non-simple
            AxiomKind::TransitiveObjectProperty(prop(P)),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectAllValuesFrom(prop(P), Box::new(class(B))),
            ),
            // 2. punning（B 既是类又是个体）
            AxiomKind::Declaration(Entity::NamedIndividual(B.to_string())),
            // 3. 互斥类冲突
            AxiomKind::DisjointClasses(vec![class(A), class(C)]),
            AxiomKind::ClassAssertion(class(A), I.to_string()),
            AxiomKind::ClassAssertion(class(C), I.to_string()),
            // 4. 基数冲突
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectIntersectionOf(vec![
                    ClassExpression::ObjectMinCardinality {
                        n: 2,
                        property: prop(P),
                        filler: None,
                    },
                    ClassExpression::ObjectMaxCardinality {
                        n: 1,
                        property: prop(P),
                        filler: None,
                    },
                ]),
            ),
            // 5. 未声明
            AxiomKind::SubClassOf(class(A), class("http://e/Ghost")),
        ]);

        let report = check_report(&model);
        assert_eq!(report.kinds(), CheckKind::ALL.to_vec(), "{report:?}");
        for kind in CheckKind::ALL {
            assert!(report.count(kind) >= 1, "缺少类别 {kind:?}");
            assert_eq!(report.count(kind), report.count(kind));
        }
        assert!(!report.is_clean());
        assert_eq!(report.diagnostics().len(), report.violations.len());
        // 码一律来自 03 §4 已注册码（R2）。
        for violation in &report.violations {
            assert!(
                onto_core::diagnostics::lookup(violation.code()).is_some(),
                "未注册的码：{}",
                violation.code()
            );
        }
    }

    #[test]
    fn check_is_deterministic() {
        let model = onto(vec![
            declare(A, EntityKind::Class),
            declare(B, EntityKind::Class),
            declare(P, EntityKind::ObjectProperty),
            declare(I, EntityKind::NamedIndividual),
            AxiomKind::TransitiveObjectProperty(prop(P)),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectAllValuesFrom(prop(P), Box::new(class(B))),
            ),
            AxiomKind::DisjointClasses(vec![class(A), class(B)]),
            AxiomKind::ClassAssertion(class(A), I.to_string()),
            AxiomKind::ClassAssertion(class(B), I.to_string()),
            AxiomKind::SubClassOf(class(A), class("http://e/Ghost")),
        ]);

        let first = check_report(&model);
        let second = check_report(&model);
        assert_eq!(first, second, "两次检查必须逐字段相同（R4）");

        // 按类别顺序 + subject 排序（不是 HashMap 迭代序）。
        let kinds: Vec<CheckKind> = first.violations.iter().map(|v| v.kind).collect();
        let mut sorted = kinds.clone();
        sorted.sort();
        assert_eq!(kinds, sorted, "{kinds:?}");
    }
}
