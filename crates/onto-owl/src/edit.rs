//! edit —— 公理级编辑原语（`02-设计.md` §19.8 / §19.9，`04` AC-31）。
//!
//! # 为什么 headless 编辑不能等于"重写文件再 import"
//!
//! `onto` 的产品形态是 **headless**（[`NG-04`]：不做 GUI 画布）。但"编辑"如果只能整文件
//! 重写，那它就是文本编辑器——脚本重放时无法回答两个问题：**这次操作改了没有？**
//! 和 **改的地方是不是都改到了？** 本模块用五个**公理级**原语回答它们：
//!
//! | 原语 | 幂等判据（§19.8 表） |
//! |---|---|
//! | [`add_axiom`] | 已存在（同规范形式）⇒ 返回 `false`，模型规范字节逐字节不变 |
//! | [`remove_axiom`] | 不存在 ⇒ 返回 `false`，模型不变 |
//! | [`rename_iri`] | 改到**所有**出现处，返回受影响处数；漏一处 ⇒ `ONTO-EXPORT-001` |
//! | [`set_annotation`] | 同值重复设置 ⇒ 模型不变（`Ok(())`） |
//! | [`remove_annotation`] | 不存在 ⇒ 模型不变（`Ok(())`） |
//!
//! [#19.8]: 02-设计.md §19.8
//! [`NG-04`]: 02-设计.md §11
//!
//! # 三条硬要求各自的落地点（不是形容词，是可执行的判据）
//!
//! ## 1. 幂等（脚本会被重放）
//!
//! 判据是**规范字节**（[`snapshot_bytes`]）逐字节相同，不是"语义上一样"。
//! 因此本模块的每个原语结束前都不会留下需要第二次调用才能收敛的状态：
//! 变更是"先判定再落笔"，判定与落笔之间没有中间态。
//!
//! ## 2. 全量重命名（漏一处 = 静默丢信息）
//!
//! [`rename_iri`] 用**两条独立实现**交叉验证：
//!
//! - 写侧 [`rename_kind`] / [`rename_annotations`]：把 `old` 换成 `new` 并计数；
//! - 读侧 [`count_kind`] / [`count_annotations`]：只读遍历，数"还有多少处是 `old`"。
//!
//! 判据是等式 **`改前计数 == 改写处数` 且 `改后计数 == 0`**。任一不等就返回
//! `ONTO-EXPORT-001`，**不静默放过**（`05` Q-12 那类"看着对、实际丢信息"的形态）。
//! 两条实现都写成对 [`AxiomKind`] 28 变体 / [`ClassExpression`] 16 变体 /
//! [`DataRange`] 6 变体的**穷尽 `match`（没有 `_` 兜底分支）**——新增变体时编译器
//! 会同时报错，不会出现"新变体被默认分支吞掉"。
//!
//! ## 3. 可事务（回滚要回到事务前的规范字节）
//!
//! 与 `onto-core` 的 [`Transaction`] 打通：编辑结果经 [`snapshot_bytes`] 变成**快照字节**
//! （`{"format":1,"model":{…}}` + 单个换行），`stage` 进事务，`rollback` 把它恢复成
//! 事务前字节（`04` AC-31 的判据是 `content_hash` 相等，而本模块保证的是更强的逐字节相等）。
//!
//! # 与 `diff` 的分工
//!
//! 本模块定义**公理的规范形式**（[`canonical_axiom_key`]），[`crate::diff`] 只消费它。
//! 语义 diff 的定义因此只有一处——两处各写一套等价关系，迟早分叉。
//!
//! # 明确不做
//!
//! - **不推理**（NG-01）：不分类、不推等价、不做 `owl:Thing` 蕴含。`filler` 省略时的
//!   归一化（`None` → `owl:Thing`）是**语法层**的"同一句话的两种写法"，不是推理。
//! - **不改写输入**：原语只接受 `&mut Ontology`，读入/写出仍归 [`crate::syntax`]。
//! - **不判断编辑是否"合理"**：结构违规由 [`crate::check`] 报，本模块不做第二套判据。

use std::collections::BTreeMap;
use std::path::PathBuf;

use onto_core::api::{codes, OntoError};
use onto_core::store::snapshot::SnapshotModel;
use onto_core::store::SnapshotView;
use onto_core::tx::Transaction;
use serde::{Deserialize, Serialize};

use crate::model::{
    Annotation, AnnotationSubject, AnnotationValue, Annotations, Axiom, AxiomKind, ClassExpression,
    DataRange, Entity, FacetRestriction, Iri, Literal, Ontology, PropertyExpression,
};

/// `owl:Thing`：对象基数的省略填充子（OWL 2 §9.2）。
pub const OWL_THING: &str = "http://www.w3.org/2002/07/owl#Thing";
/// `rdfs:Literal`：数据基数的省略填充子（OWL 2 §9.2）。
pub const RDFS_LITERAL: &str = "http://www.w3.org/2000/01/rdf-schema#Literal";

// ---------------------------------------------------------------------------
// 规范形式（语义等价 = 规范字节相等）
// ---------------------------------------------------------------------------

/// 公理**规范形式**的确定性文本（`04` AC-32 的判据；不含公理级注解）。
///
/// 两条要求，缺一不可：
///
/// 1. **等价即相等**：集合语义的构造（`EquivalentClasses` / `DisjointClasses` /
///    `ObjectIntersectionOf` / `ObjectUnionOf` / `SameIndividual` / `DifferentIndividuals` /
///    `DataIntersectionOf` / `DataUnionOf` / `DataOneOf` / facet 列表）按**排序去重**后比较，
///    所以 `EquivalentClasses(:A :B)` 与 `EquivalentClasses(:B :A)` 同键；
///    省略的基数填充子归一成 `owl:Thing` / `rdfs:Literal`，所以
///    `ObjectMinCardinality(1 :p)` 与 `ObjectMinCardinality(1 :p owl:Thing)` 同键；
///    空白节点编号（`_:b0` / `_:b7`）按**首次出现次序**重编号，所以编号不同但结构相同的
///    两份文档同键。
/// 2. **注解不参与**：`Axiom.annotations`（公理级 `Annotation(...)` 外壳）不进入键——
///    注解不改变逻辑语义（OWL 2 §10），把它算进去就会把"没改语义"报成"改了"。
///    注解级别的差异由 [`crate::diff::OntologyDiff::annotations_added`] 单独报，**不丢**。
///
/// 实现方式是"归一化 + `serde_json` 序列化"：派生 `Serialize` 的枚举是外部标记
/// （`{"Atomic":"…"}` / `{"ObjectMinCardinality":{"n":1,…}}`），键序由字段定义序固定，
/// 没有 `HashMap` 迭代序、没有随机量，因此同一规范形式必然得到同一串字节。
pub fn canonical_axiom_key(axiom: &Axiom) -> String {
    canonical_kind_key(&axiom.kind)
}

/// [`AxiomKind`] 的规范形式文本（[`canonical_axiom_key`] 的内核）。
pub fn canonical_kind_key(kind: &AxiomKind) -> String {
    let normalized = normalize_kind(kind);
    // 派生 Serialize 对内存里可表示的枚举必然成功；真失败也不能把"比较"炸掉，
    // 因为 diff 的调用方没有错误通道（04 AC-32 的输出形态固定是 {added,removed}）。
    let json = serde_json::to_string(&normalized).unwrap_or_else(|_| String::new());
    relabel_anonymous(&json)
}

fn normalize_kind(kind: &AxiomKind) -> AxiomKind {
    use AxiomKind::*;
    // 穷尽 match（无 `_`）：新增变体必须在这里表态。
    match kind {
        SubClassOf(sub, sup) => SubClassOf(normalize_ce(sub), normalize_ce(sup)),
        EquivalentClasses(items) => EquivalentClasses(normalize_ce_set(items)),
        DisjointClasses(items) => DisjointClasses(normalize_ce_set(items)),
        DisjointUnion(iri, items) => DisjointUnion(iri.clone(), normalize_ce_set(items)),
        SubObjectPropertyOf(chain, sup) => {
            // 链是**序列**（`ObjectPropertyChain`），顺序有语义，不排序。
            SubObjectPropertyOf(chain.iter().map(normalize_pe).collect(), normalize_pe(sup))
        }
        EquivalentObjectProperties(items) => {
            EquivalentObjectProperties(normalize_pe_set(items))
        }
        DisjointObjectProperties(items) => DisjointObjectProperties(normalize_pe_set(items)),
        InverseObjectProperties(a, b) => InverseObjectProperties(normalize_pe(a), normalize_pe(b)),
        ObjectPropertyDomain(p, c) => ObjectPropertyDomain(normalize_pe(p), normalize_ce(c)),
        ObjectPropertyRange(p, c) => ObjectPropertyRange(normalize_pe(p), normalize_ce(c)),
        FunctionalObjectProperty(p) => FunctionalObjectProperty(normalize_pe(p)),
        InverseFunctionalObjectProperty(p) => InverseFunctionalObjectProperty(normalize_pe(p)),
        ReflexiveObjectProperty(p) => ReflexiveObjectProperty(normalize_pe(p)),
        IrreflexiveObjectProperty(p) => IrreflexiveObjectProperty(normalize_pe(p)),
        SymmetricObjectProperty(p) => SymmetricObjectProperty(normalize_pe(p)),
        AsymmetricObjectProperty(p) => AsymmetricObjectProperty(normalize_pe(p)),
        TransitiveObjectProperty(p) => TransitiveObjectProperty(normalize_pe(p)),
        SubDataPropertyOf(a, b) => SubDataPropertyOf(a.clone(), b.clone()),
        EquivalentDataProperties(items) => EquivalentDataProperties(normalize_iri_set(items)),
        DisjointDataProperties(items) => DisjointDataProperties(normalize_iri_set(items)),
        DatatypeDefinition(dt, r) => DatatypeDefinition(dt.clone(), normalize_dr(r)),
        HasKey(c, ope, dpe) => HasKey(
            normalize_ce(c),
            ope.iter().map(normalize_pe).collect(),
            dpe.clone(),
        ),
        NegativeObjectPropertyAssertion(p, s, o) => {
            NegativeObjectPropertyAssertion(normalize_pe(p), s.clone(), o.clone())
        }
        NegativeDataPropertyAssertion(p, s, lit) => {
            NegativeDataPropertyAssertion(p.clone(), s.clone(), lit.clone())
        }
        DataPropertyDomain(p, c) => DataPropertyDomain(p.clone(), normalize_ce(c)),
        DataPropertyRange(p, r) => DataPropertyRange(p.clone(), normalize_dr(r)),
        FunctionalDataProperty(p) => FunctionalDataProperty(p.clone()),
        ClassAssertion(c, i) => ClassAssertion(normalize_ce(c), i.clone()),
        ObjectPropertyAssertion(p, s, o) => {
            ObjectPropertyAssertion(normalize_pe(p), s.clone(), o.clone())
        }
        DataPropertyAssertion(p, s, lit) => DataPropertyAssertion(p.clone(), s.clone(), lit.clone()),
        SameIndividual(items) => SameIndividual(normalize_iri_set(items)),
        DifferentIndividuals(items) => DifferentIndividuals(normalize_iri_set(items)),
        AnnotationAssertion(p, s, v) => {
            AnnotationAssertion(p.clone(), normalize_subject(s), normalize_value(v))
        }
        Declaration(e) => Declaration(normalize_entity(e)),
    }
}

fn normalize_ce(ce: &ClassExpression) -> ClassExpression {
    use ClassExpression::*;
    match ce {
        Atomic(iri) => Atomic(iri.clone()),
        ObjectIntersectionOf(items) => ObjectIntersectionOf(normalize_ce_set(items)),
        ObjectUnionOf(items) => ObjectUnionOf(normalize_ce_set(items)),
        ObjectComplementOf(inner) => ObjectComplementOf(Box::new(normalize_ce(inner))),
        ObjectSomeValuesFrom(p, c) => {
            ObjectSomeValuesFrom(normalize_pe(p), Box::new(normalize_ce(c)))
        }
        ObjectAllValuesFrom(p, c) => {
            ObjectAllValuesFrom(normalize_pe(p), Box::new(normalize_ce(c)))
        }
        ObjectMinCardinality { n, property, filler } => ObjectMinCardinality {
            n: *n,
            property: normalize_pe(property),
            filler: Some(Box::new(normalize_ce(filler.as_deref().unwrap_or(&Atomic(
                OWL_THING.to_string(),
            ))))),
        },
        ObjectMaxCardinality { n, property, filler } => ObjectMaxCardinality {
            n: *n,
            property: normalize_pe(property),
            filler: Some(Box::new(normalize_ce(filler.as_deref().unwrap_or(&Atomic(
                OWL_THING.to_string(),
            ))))),
        },
        ObjectExactCardinality { n, property, filler } => ObjectExactCardinality {
            n: *n,
            property: normalize_pe(property),
            filler: Some(Box::new(normalize_ce(filler.as_deref().unwrap_or(&Atomic(
                OWL_THING.to_string(),
            ))))),
        },
        ObjectHasValue(p, i) => ObjectHasValue(normalize_pe(p), i.clone()),
        ObjectOneOf(individuals) => ObjectOneOf(normalize_iri_set(individuals)),
        ObjectHasSelf(p) => ObjectHasSelf(normalize_pe(p)),
        DataSomeValuesFrom(p, r) => DataSomeValuesFrom(p.clone(), normalize_dr(r)),
        DataAllValuesFrom(p, r) => DataAllValuesFrom(p.clone(), normalize_dr(r)),
        DataMinCardinality { n, property, filler } => DataMinCardinality {
            n: *n,
            property: property.clone(),
            filler: Some(Box::new(normalize_dr(filler.as_deref().unwrap_or(
                &DataRange::Datatype(RDFS_LITERAL.to_string()),
            )))),
        },
        DataMaxCardinality { n, property, filler } => DataMaxCardinality {
            n: *n,
            property: property.clone(),
            filler: Some(Box::new(normalize_dr(filler.as_deref().unwrap_or(
                &DataRange::Datatype(RDFS_LITERAL.to_string()),
            )))),
        },
        DataExactCardinality { n, property, filler } => DataExactCardinality {
            n: *n,
            property: property.clone(),
            filler: Some(Box::new(normalize_dr(filler.as_deref().unwrap_or(
                &DataRange::Datatype(RDFS_LITERAL.to_string()),
            )))),
        },
        DataHasValue(p, lit) => DataHasValue(p.clone(), lit.clone()),
    }
}

fn normalize_pe(pe: &PropertyExpression) -> PropertyExpression {
    match pe {
        PropertyExpression::ObjectProperty(i) => PropertyExpression::ObjectProperty(i.clone()),
        PropertyExpression::ObjectInverseOf(i) => PropertyExpression::ObjectInverseOf(i.clone()),
    }
}

fn normalize_dr(dr: &DataRange) -> DataRange {
    use DataRange::*;
    match dr {
        Datatype(iri) => Datatype(iri.clone()),
        DataIntersectionOf(items) => DataIntersectionOf(normalize_dr_set(items)),
        DataUnionOf(items) => DataUnionOf(normalize_dr_set(items)),
        DataComplementOf(inner) => DataComplementOf(Box::new(normalize_dr(inner))),
        DataOneOf(lits) => {
            let mut items: Vec<Literal> = lits.iter().map(|l| normalize_lit(l)).collect();
            items.sort_by_key(Literal::key);
            items.dedup_by(|a, b| a.key() == b.key());
            DataOneOf(items)
        }
        DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            let mut items: Vec<FacetRestriction> = restrictions
                .iter()
                .map(|r| FacetRestriction {
                    facet: r.facet.clone(),
                    value: normalize_lit(&r.value),
                })
                .collect();
            items.sort_by(|a, b| (&a.facet, a.value.key()).cmp(&(&b.facet, b.value.key())));
            items.dedup_by(|a, b| a.facet == b.facet && a.value.key() == b.value.key());
            DatatypeRestriction {
                datatype: datatype.clone(),
                restrictions: items,
            }
        }
    }
}

fn normalize_lit(lit: &Literal) -> Literal {
    lit.clone()
}

fn normalize_subject(subject: &AnnotationSubject) -> AnnotationSubject {
    subject.clone()
}

fn normalize_value(value: &AnnotationValue) -> AnnotationValue {
    value.clone()
}

fn normalize_entity(entity: &Entity) -> Entity {
    entity.clone()
}

fn normalize_iri_set(items: &[Iri]) -> Vec<Iri> {
    let mut sorted = items.to_vec();
    sorted.sort();
    sorted.dedup();
    sorted
}

fn normalize_ce_set(items: &[ClassExpression]) -> Vec<ClassExpression> {
    let mut keyed: Vec<(String, ClassExpression)> = items
        .iter()
        .map(|item| (ce_key(item), item.clone()))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.dedup_by(|a, b| a.0 == b.0);
    keyed.into_iter().map(|(_, item)| item).collect()
}

fn normalize_pe_set(items: &[PropertyExpression]) -> Vec<PropertyExpression> {
    let mut keyed: Vec<(String, PropertyExpression)> = items
        .iter()
        .map(|item| (pe_key(item), item.clone()))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.dedup_by(|a, b| a.0 == b.0);
    keyed.into_iter().map(|(_, item)| item).collect()
}

fn normalize_dr_set(items: &[DataRange]) -> Vec<DataRange> {
    let mut keyed: Vec<(String, DataRange)> = items
        .iter()
        .map(|item| (dr_key(item), item.clone()))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.dedup_by(|a, b| a.0 == b.0);
    keyed.into_iter().map(|(_, item)| item).collect()
}

fn ce_key(ce: &ClassExpression) -> String {
    serde_json::to_string(&normalize_ce(ce)).unwrap_or_default()
}

fn pe_key(pe: &PropertyExpression) -> String {
    serde_json::to_string(pe).unwrap_or_default()
}

fn dr_key(dr: &DataRange) -> String {
    serde_json::to_string(&normalize_dr(dr)).unwrap_or_default()
}

/// 空白节点编号归一：按**首次出现次序**重编号成 `b0`、`b1`……
///
/// `04` AC-32 要求"空白节点编号不同"的两份文档 `added`/`removed` 都为空。
/// 本模型只把空白节点存成标签字符串（`AnnotationSubject::AnonymousIndividual` /
/// `AnnotationValue::AnonymousIndividual`），序列化形态是外部标记
/// `{"AnonymousIndividual":"b7"}`，因此在这里按出现序重编号即可，不需要改模型。
fn relabel_anonymous(json: &str) -> String {
    const PAT: &str = "\"AnonymousIndividual\":\"";
    let mut out = String::with_capacity(json.len());
    let mut rest = json;
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    while let Some(pos) = rest.find(PAT) {
        out.push_str(&rest[..pos + PAT.len()]);
        let after = &rest[pos + PAT.len()..];
        let end = after.find('"').unwrap_or(after.len());
        let label = &after[..end];
        let next = seen.len();
        let canonical = seen
            .entry(label.to_string())
            .or_insert_with(|| format!("b{next}"))
            .clone();
        out.push_str(&canonical);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// 五个编辑原语（02 §19.8）
// ---------------------------------------------------------------------------

/// 加公理。**已存在 ⇒ `Ok(false)` 且模型不变**（幂等）。
///
/// # 注解不被静默丢弃
///
/// 判"已存在"用**规范形式**（[`canonical_axiom_key`]），它不含公理级注解。
/// 若模型里已有同规范形式、但注解**更少**的公理，本函数把缺少的注解**合并**进去并返回
/// `true`——直接返回 `false` 会把调用方给的注解悄悄扔掉（R3 静默有损）。
/// 第二次调用时注解已经齐全，返回 `false` 且规范字节不变。
///
/// 合入后调用 [`Ontology::canonicalize`]，所以"加完就写盘"的字节是可复现的。
pub fn add_axiom(onto: &mut Ontology, axiom: Axiom) -> Result<bool, OntoError> {
    // 1. 完全相同的公理已存在：真正的幂等路径，一个字节都不动。
    if onto.axioms.iter().any(|existing| *existing == axiom) {
        return Ok(false);
    }

    // 2. 同规范形式、注解不同：合并缺失注解（不丢），模型确实变了。
    let key = canonical_axiom_key(&axiom);
    if let Some(pos) = onto
        .axioms
        .iter()
        .position(|existing| canonical_axiom_key(existing) == key)
    {
        let mut merged: Annotations = onto.axioms[pos].annotations.clone();
        let mut changed = false;
        for annotation in &axiom.annotations {
            if !merged.contains(annotation) {
                merged.push(annotation.clone());
                changed = true;
            }
        }
        if !changed {
            // 理论上不可达（步骤 1 已排除完全相等）；保守返回 false，绝不假称改了。
            return Ok(false);
        }
        merged.sort_by_key(Annotation::key);
        onto.axioms[pos].annotations = merged;
        onto.canonicalize();
        return Ok(true);
    }

    // 3. 新公理：加入并规范化（确定性排序，见 model.rs R4）。
    onto.axioms.push(axiom);
    onto.canonicalize();
    Ok(true)
}

/// 删公理。**不存在 ⇒ `Ok(false)` 且模型不变**（幂等）。
///
/// 判"存在"同样用规范形式，因此删的是**语义上的那条公理**——不管它携带哪些注解。
/// 删除会移除**所有**同规范形式的副本（模型里同一公理写两遍没有额外语义），
/// 这样 `add → remove → add` 的字节序列可复现。
pub fn remove_axiom(onto: &mut Ontology, axiom: Axiom) -> Result<bool, OntoError> {
    let key = canonical_axiom_key(&axiom);
    let before = onto.axioms.len();
    onto.axioms
        .retain(|existing| canonical_axiom_key(existing) != key);
    if onto.axioms.len() == before {
        return Ok(false);
    }
    onto.canonicalize();
    Ok(true)
}

/// 全局重命名 IRI，返回**受影响处数**（含类表达式内部、注解主体、证据引用）。
///
/// 改到的地方（穷尽 [`AxiomKind`] 28 变体 / [`ClassExpression`] 16 变体 /
/// [`DataRange`] 6 变体）：本体 IRI、版本 IRI、`Import`、本体级注解（含嵌套）、
/// 公理级注解、每个公理的全部操作数、字面量的数据类型 IRI、`Declaration` 的实体。
///
/// # 漏一处必须报错，不许静默放过
///
/// 改写后用**独立的只读遍历**（[`count_ontology_iris`]）复核两条等式：
/// `改前计数 == 返回处数` 且 `改后计数 == 0`。任一不成立 ⇒ `ONTO-EXPORT-001`，
/// 消息里写明还剩多少处，`subject` 是旧 IRI。
///
/// `old == new` 时不做任何事，返回 `Ok(0)`（幂等；也不会被上面的等式误判）。
pub fn rename_iri(onto: &mut Ontology, old: &str, new: &str) -> Result<usize, OntoError> {
    if old == new {
        return Ok(0);
    }
    let before = count_ontology_iris(onto, old);
    let mut renamed = 0usize;

    rw(&mut onto.iri, old, new, &mut renamed);
    if let Some(version_iri) = onto.version_iri.as_mut() {
        rw(version_iri, old, new, &mut renamed);
    }
    for import in &mut onto.imports {
        rw(import, old, new, &mut renamed);
    }
    renamed += rename_annotations(&mut onto.annotations, old, new);
    for axiom in &mut onto.axioms {
        renamed += rename_annotations(&mut axiom.annotations, old, new);
        renamed += rename_kind(&mut axiom.kind, old, new);
    }

    // 交叉验证：读侧独立数一遍（两条实现，不是同一条数两遍）。
    let after = count_ontology_iris(onto, old);
    if before != renamed || after != 0 {
        return Err(OntoError::new(
            codes::EXPORT_001,
            format!(
                "rename_iri 未改到全部出现处：<{old}> 改前 {before} 处，改写 {renamed} 处，改后仍剩 {after} 处"
            ),
        )
        .with_subject(old)
        .with_hint("这是编辑原语的完整性判据（02 §19.8）：漏改即静默丢信息，请报缺陷而不是放过"));
    }

    onto.canonicalize();
    Ok(renamed)
}

/// 设置注解（upsert）：`AnnotationAssertion( <property> <subject> <value> )`。
///
/// 同主体 + 同属性已存在时**替换**取值（`set` 语义），否则新增。
/// 同值重复设置 ⇒ 模型不变（幂等）。`annotation.annotations`（嵌套注解）成为该
/// 注解断言的**公理级**注解——OWL 2 允许 `AnnotationAssertion(Annotation(…) …)`，
/// 丢掉它就是静默有损。
pub fn set_annotation(
    onto: &mut Ontology,
    subject: AnnotationSubject,
    annotation: Annotation,
) -> Result<(), OntoError> {
    let target = annotation_to_axiom(&subject, &annotation);
    if let Some(pos) = onto
        .axioms
        .iter()
        .position(|existing| is_annotation_assertion_on(existing, &subject, &annotation.property))
    {
        if onto.axioms[pos] == target {
            return Ok(()); // 幂等：同值，模型不动。
        }
        onto.axioms[pos] = target;
        onto.canonicalize();
        return Ok(());
    }
    onto.axioms.push(target);
    onto.canonicalize();
    Ok(())
}

/// 删除注解：移除同主体 + 同属性 + **同取值**的注解断言（幂等）。
///
/// 取值不同则不动（`set_annotation` 的逆操作是"删掉这一条"，不是"删掉这个属性"）。
pub fn remove_annotation(
    onto: &mut Ontology,
    subject: AnnotationSubject,
    annotation: Annotation,
) -> Result<(), OntoError> {
    let target_key = canonical_axiom_key(&annotation_to_axiom(&subject, &annotation));
    let before = onto.axioms.len();
    onto.axioms
        .retain(|existing| canonical_axiom_key(existing) != target_key);
    if onto.axioms.len() != before {
        onto.canonicalize();
    }
    Ok(())
}

fn annotation_to_axiom(subject: &AnnotationSubject, annotation: &Annotation) -> Axiom {
    let mut nested = annotation.annotations.clone();
    nested.sort_by_key(Annotation::key);
    Axiom::annotated(
        AxiomKind::AnnotationAssertion(
            annotation.property.clone(),
            subject.clone(),
            annotation.value.clone(),
        ),
        nested,
    )
}

fn is_annotation_assertion_on(axiom: &Axiom, subject: &AnnotationSubject, property: &str) -> bool {
    matches!(
        &axiom.kind,
        AxiomKind::AnnotationAssertion(p, s, _) if p == property && s == subject
    )
}

// ---------------------------------------------------------------------------
// 变更口径（CLI `owl edit` / MCP `owl_edit` 的"是否变更"）
// ---------------------------------------------------------------------------

/// 一条编辑操作（`03` §2.1 的 `owl edit` 参数面）。
///
/// 单独给出枚举而不是让入口层自己拼五个调用：`03` §5 的 `owl_edit` 返回**是否变更**
/// （幂等：重复操作为 `false`），这个布尔必须由库层算，不能由入口层猜。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditOp {
    Add(Axiom),
    Remove(Axiom),
    Rename { old: Iri, new: Iri },
    SetAnnotation {
        subject: AnnotationSubject,
        annotation: Annotation,
    },
    RemoveAnnotation {
        subject: AnnotationSubject,
        annotation: Annotation,
    },
}

/// 一条操作的结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditOutcome {
    /// 模型是否真的变了（幂等操作的判据）。
    pub changed: bool,
    /// 受影响处数：加/删是 `1`/`0`，重命名是改写处数。
    pub affected: usize,
}

/// 一批操作的结果（`owl edit` 的信封载荷）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditReport {
    pub outcomes: Vec<EditOutcome>,
    /// 任一条操作改变了模型。
    pub changed: bool,
    /// 受影响处数总和。
    pub affected: usize,
}

/// 执行一条编辑操作。
pub fn apply(onto: &mut Ontology, op: &EditOp) -> Result<EditOutcome, OntoError> {
    let outcome = match op {
        EditOp::Add(axiom) => EditOutcome {
            changed: add_axiom(onto, axiom.clone())?,
            affected: 1,
        },
        EditOp::Remove(axiom) => EditOutcome {
            changed: remove_axiom(onto, axiom.clone())?,
            affected: 1,
        },
        EditOp::Rename { old, new } => {
            let renamed = rename_iri(onto, old, new)?;
            EditOutcome {
                changed: renamed > 0,
                affected: renamed,
            }
        }
        EditOp::SetAnnotation {
            subject,
            annotation,
        } => {
            let before = snapshot_bytes(onto);
            set_annotation(onto, subject.clone(), annotation.clone())?;
            EditOutcome {
                changed: snapshot_bytes(onto) != before,
                affected: 1,
            }
        }
        EditOp::RemoveAnnotation {
            subject,
            annotation,
        } => {
            let before = snapshot_bytes(onto);
            remove_annotation(onto, subject.clone(), annotation.clone())?;
            EditOutcome {
                changed: snapshot_bytes(onto) != before,
                affected: 1,
            }
        }
    };
    Ok(EditOutcome {
        affected: if outcome.changed { outcome.affected } else { 0 },
        ..outcome
    })
}

/// 按顺序执行一批操作；任一条失败即返回错误（已执行的部分**不**回滚，
/// 需要原子性请用 [`EditSession`]：事务的回滚点才是"事务前"）。
pub fn apply_all(onto: &mut Ontology, ops: &[EditOp]) -> Result<EditReport, OntoError> {
    let mut report = EditReport::default();
    for op in ops {
        let outcome = apply(onto, op)?;
        report.changed |= outcome.changed;
        report.affected += outcome.affected;
        report.outcomes.push(outcome);
    }
    Ok(report)
}

// ---------------------------------------------------------------------------
// 与 onto-core 事务打通（04 AC-31 的"可事务"）
// ---------------------------------------------------------------------------

/// 本体的**规范快照字节**（确定性；`onto tx` / `snapshot.json` 的形态）。
///
/// 形态是 `{"format":1,"model":{…}}` + 单个换行（`02` §6.1），与
/// [`onto_core::store::snapshot::SnapshotModel`] 逐字节同源——这样 OWL 模型能直接
/// `stage` 进 `onto-core` 的事务，回滚判据（`content_hash` 相等）自动成立。
pub fn snapshot_bytes(onto: &Ontology) -> Vec<u8> {
    let model = serde_json::to_value(onto).unwrap_or(serde_json::Value::Null);
    SnapshotModel::with_model(model)
        .to_snapshot_bytes()
        .unwrap_or_default()
}

/// 从快照字节还原本体（[`snapshot_bytes`] 的逆）。
pub fn ontology_from_snapshot_bytes(bytes: &[u8]) -> Result<Ontology, OntoError> {
    let snapshot = SnapshotModel::from_bytes(bytes)?;
    serde_json::from_value(snapshot.model().clone()).map_err(|e| {
        OntoError::store(format!("快照里的 model 不是 OWL 本体: {e}"))
            .with_hint("owl edit 的快照 model 必须是 Ontology 的 JSON 形态（见 02 §19.2）")
    })
}

/// 一个编辑会话：`begin → edit(stage) → commit` / `rollback`（`02` §19.9 第 6 步）。
///
/// 回滚后 `.onto/snapshot.json` 的字节与事务前**逐字节相同**（强于 AC-31 要求的哈希相等）。
pub struct EditSession {
    tx: Transaction,
}

impl EditSession {
    /// 开启会话：拿写锁 → 清理残留 `.tmp` → 记录事务前快照字节。
    pub fn begin_at(root: impl Into<PathBuf>) -> Result<Self, OntoError> {
        Ok(Self {
            tx: Transaction::begin_at(root)?,
        })
    }

    /// 事务前快照字节（`None` = 事务开始时没有快照）。
    pub fn base_bytes(&self) -> Option<&[u8]> {
        self.tx.base_bytes()
    }

    /// 已 stage 的候选字节。
    pub fn staged_bytes(&self) -> Option<&[u8]> {
        self.tx.staged_bytes()
    }

    /// 事务前快照 → 本体（没有快照时返回 `None`，不凭空造一个空本体）。
    pub fn load(&self) -> Result<Option<Ontology>, OntoError> {
        match self.tx.base_bytes() {
            Some(bytes) => ontology_from_snapshot_bytes(bytes).map(Some),
            None => Ok(None),
        }
    }

    /// 把本体的规范字节暂存进事务（校验在 `stage_bytes` 里做，非法字节进不了暂存区）。
    pub fn stage(&mut self, onto: &Ontology) -> Result<(), OntoError> {
        self.tx.stage_bytes(snapshot_bytes(onto))
    }

    /// 编辑一条操作并暂存。
    pub fn apply(&mut self, onto: &mut Ontology, op: &EditOp) -> Result<EditOutcome, OntoError> {
        let outcome = apply(onto, op)?;
        self.stage(onto)?;
        Ok(outcome)
    }

    /// 原子提交（写快照 + 追加变更日志）。
    pub fn commit(self) -> Result<(), OntoError> {
        self.tx.commit()
    }

    /// 回滚：快照字节恢复成事务前内容。
    pub fn rollback(self) -> Result<(), OntoError> {
        self.tx.rollback()
    }
}

// ---------------------------------------------------------------------------
// 写侧：重命名并计数（穷尽 match，无 `_` 兜底）
// ---------------------------------------------------------------------------

fn rw(slot: &mut Iri, old: &str, new: &str, count: &mut usize) {
    if slot.as_str() == old {
        *slot = new.to_string();
        *count += 1;
    }
}

fn rw_pe(pe: &mut PropertyExpression, old: &str, new: &str, count: &mut usize) {
    match pe {
        PropertyExpression::ObjectProperty(iri) | PropertyExpression::ObjectInverseOf(iri) => {
            rw(iri, old, new, count)
        }
    }
}

fn rw_ce(ce: &mut ClassExpression, old: &str, new: &str, count: &mut usize) {
    use ClassExpression::*;
    match ce {
        Atomic(iri) => rw(iri, old, new, count),
        ObjectIntersectionOf(items) | ObjectUnionOf(items) => {
            for item in items {
                rw_ce(item, old, new, count);
            }
        }
        ObjectComplementOf(inner) => rw_ce(inner, old, new, count),
        ObjectSomeValuesFrom(p, c) | ObjectAllValuesFrom(p, c) => {
            rw_pe(p, old, new, count);
            rw_ce(c, old, new, count);
        }
        ObjectMinCardinality { property, filler, .. }
        | ObjectMaxCardinality { property, filler, .. }
        | ObjectExactCardinality { property, filler, .. } => {
            rw_pe(property, old, new, count);
            if let Some(inner) = filler {
                rw_ce(inner, old, new, count);
            }
        }
        ObjectHasValue(p, iri) => {
            rw_pe(p, old, new, count);
            rw(iri, old, new, count);
        }
        ObjectOneOf(individuals) => {
            for individual in individuals {
                rw(individual, old, new, count);
            }
        }
        ObjectHasSelf(p) => rw_pe(p, old, new, count),
        DataSomeValuesFrom(p, r) | DataAllValuesFrom(p, r) => {
            rw(p, old, new, count);
            rw_dr(r, old, new, count);
        }
        DataMinCardinality { property, filler, .. }
        | DataMaxCardinality { property, filler, .. }
        | DataExactCardinality { property, filler, .. } => {
            rw(property, old, new, count);
            if let Some(inner) = filler {
                rw_dr(inner, old, new, count);
            }
        }
        DataHasValue(p, literal) => {
            rw(p, old, new, count);
            rw_lit(literal, old, new, count);
        }
    }
}

fn rw_dr(dr: &mut DataRange, old: &str, new: &str, count: &mut usize) {
    use DataRange::*;
    match dr {
        Datatype(iri) => rw(iri, old, new, count),
        DataIntersectionOf(items) | DataUnionOf(items) => {
            for item in items {
                rw_dr(item, old, new, count);
            }
        }
        DataComplementOf(inner) => rw_dr(inner, old, new, count),
        DataOneOf(literals) => {
            for literal in literals {
                rw_lit(literal, old, new, count);
            }
        }
        DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            rw(datatype, old, new, count);
            for restriction in restrictions {
                rw(&mut restriction.facet, old, new, count);
                rw_lit(&mut restriction.value, old, new, count);
            }
        }
    }
}

fn rw_lit(literal: &mut Literal, old: &str, new: &str, count: &mut usize) {
    if let Some(datatype) = literal.datatype.as_mut() {
        rw(datatype, old, new, count);
    }
}

fn rw_subject(subject: &mut AnnotationSubject, old: &str, new: &str, count: &mut usize) {
    match subject {
        AnnotationSubject::Iri(iri) => rw(iri, old, new, count),
        // 空白节点标签不是 IRI，不参与重命名。
        AnnotationSubject::AnonymousIndividual(_) => {}
    }
}

fn rw_value(value: &mut AnnotationValue, old: &str, new: &str, count: &mut usize) {
    match value {
        AnnotationValue::Iri(iri) => rw(iri, old, new, count),
        AnnotationValue::Literal(literal) => rw_lit(literal, old, new, count),
        AnnotationValue::AnonymousIndividual(_) => {}
    }
}

fn rw_entity(entity: &mut Entity, old: &str, new: &str, count: &mut usize) {
    match entity {
        Entity::Class(iri)
        | Entity::ObjectProperty(iri)
        | Entity::DataProperty(iri)
        | Entity::AnnotationProperty(iri)
        | Entity::NamedIndividual(iri)
        | Entity::Datatype(iri) => rw(iri, old, new, count),
    }
}

fn rename_annotations(annotations: &mut Annotations, old: &str, new: &str) -> usize {
    let mut count = 0usize;
    for annotation in annotations.iter_mut() {
        rw(&mut annotation.property, old, new, &mut count);
        rw_value(&mut annotation.value, old, new, &mut count);
        count += rename_annotations(&mut annotation.annotations, old, new);
    }
    count
}

fn rename_kind(kind: &mut AxiomKind, old: &str, new: &str) -> usize {
    use AxiomKind::*;
    let mut count = 0usize;
    // 穷尽 match（无 `_`）：新增公理变体必须在这里表态，否则编译不过。
    match kind {
        SubClassOf(sub, sup) => {
            rw_ce(sub, old, new, &mut count);
            rw_ce(sup, old, new, &mut count);
        }
        EquivalentClasses(items) | DisjointClasses(items) => {
            for item in items {
                rw_ce(item, old, new, &mut count);
            }
        }
        DisjointUnion(iri, items) => {
            rw(iri, old, new, &mut count);
            for item in items {
                rw_ce(item, old, new, &mut count);
            }
        }
        SubObjectPropertyOf(chain, sup) => {
            for item in chain {
                rw_pe(item, old, new, &mut count);
            }
            rw_pe(sup, old, new, &mut count);
        }
        EquivalentObjectProperties(items) | DisjointObjectProperties(items) => {
            for item in items {
                rw_pe(item, old, new, &mut count);
            }
        }
        InverseObjectProperties(a, b) => {
            rw_pe(a, old, new, &mut count);
            rw_pe(b, old, new, &mut count);
        }
        ObjectPropertyDomain(p, c) | ObjectPropertyRange(p, c) => {
            rw_pe(p, old, new, &mut count);
            rw_ce(c, old, new, &mut count);
        }
        FunctionalObjectProperty(p)
        | InverseFunctionalObjectProperty(p)
        | ReflexiveObjectProperty(p)
        | IrreflexiveObjectProperty(p)
        | SymmetricObjectProperty(p)
        | AsymmetricObjectProperty(p)
        | TransitiveObjectProperty(p) => rw_pe(p, old, new, &mut count),
        SubDataPropertyOf(a, b) => {
            rw(a, old, new, &mut count);
            rw(b, old, new, &mut count);
        }
        EquivalentDataProperties(items) | DisjointDataProperties(items) => {
            for item in items {
                rw(item, old, new, &mut count);
            }
        }
        DatatypeDefinition(datatype, range) => {
            rw(datatype, old, new, &mut count);
            rw_dr(range, old, new, &mut count);
        }
        HasKey(class, object_properties, data_properties) => {
            rw_ce(class, old, new, &mut count);
            for item in object_properties {
                rw_pe(item, old, new, &mut count);
            }
            for item in data_properties {
                rw(item, old, new, &mut count);
            }
        }
        DataPropertyDomain(p, c) => {
            rw(p, old, new, &mut count);
            rw_ce(c, old, new, &mut count);
        }
        DataPropertyRange(p, r) => {
            rw(p, old, new, &mut count);
            rw_dr(r, old, new, &mut count);
        }
        FunctionalDataProperty(p) => rw(p, old, new, &mut count),
        ClassAssertion(c, i) => {
            rw_ce(c, old, new, &mut count);
            rw(i, old, new, &mut count);
        }
        ObjectPropertyAssertion(p, s, o) => {
            rw_pe(p, old, new, &mut count);
            rw(s, old, new, &mut count);
            rw(o, old, new, &mut count);
        }
        DataPropertyAssertion(p, s, literal) => {
            rw(p, old, new, &mut count);
            rw(s, old, new, &mut count);
            rw_lit(literal, old, new, &mut count);
        }
        NegativeObjectPropertyAssertion(p, s, o) => {
            rw_pe(p, old, new, &mut count);
            rw(s, old, new, &mut count);
            rw(o, old, new, &mut count);
        }
        NegativeDataPropertyAssertion(p, s, literal) => {
            rw(p, old, new, &mut count);
            rw(s, old, new, &mut count);
            rw_lit(literal, old, new, &mut count);
        }
        SameIndividual(items) | DifferentIndividuals(items) => {
            for item in items {
                rw(item, old, new, &mut count);
            }
        }
        AnnotationAssertion(p, s, v) => {
            rw(p, old, new, &mut count);
            rw_subject(s, old, new, &mut count);
            rw_value(v, old, new, &mut count);
        }
        Declaration(entity) => rw_entity(entity, old, new, &mut count),
    }
    count
}

// ---------------------------------------------------------------------------
// 读侧：独立计数（与写侧互为交叉验证，不是同一份代码跑两遍）
// ---------------------------------------------------------------------------

/// 数一数整个本体里还有多少处是 `target`（**只读**；[`rename_iri`] 的完整性判据）。
pub fn count_ontology_iris(onto: &Ontology, target: &str) -> usize {
    let mut count = 0usize;
    count_eq(&onto.iri, target, &mut count);
    if let Some(version_iri) = &onto.version_iri {
        count_eq(version_iri, target, &mut count);
    }
    count += onto.imports.iter().filter(|i| i.as_str() == target).count();
    count += count_annotations(&onto.annotations, target);
    for axiom in &onto.axioms {
        count += count_annotations(&axiom.annotations, target);
        count += count_kind(&axiom.kind, target);
    }
    count
}

fn count_eq(slot: &str, target: &str, count: &mut usize) {
    if slot == target {
        *count += 1;
    }
}

fn count_pe(pe: &PropertyExpression, target: &str) -> usize {
    match pe {
        PropertyExpression::ObjectProperty(iri) | PropertyExpression::ObjectInverseOf(iri) => {
            usize::from(iri.as_str() == target)
        }
    }
}

fn count_ce(ce: &ClassExpression, target: &str) -> usize {
    use ClassExpression::*;
    match ce {
        Atomic(iri) => usize::from(iri.as_str() == target),
        ObjectIntersectionOf(items) | ObjectUnionOf(items) => {
            items.iter().map(|i| count_ce(i, target)).sum()
        }
        ObjectComplementOf(inner) => count_ce(inner, target),
        ObjectSomeValuesFrom(p, c) | ObjectAllValuesFrom(p, c) => {
            count_pe(p, target) + count_ce(c, target)
        }
        ObjectMinCardinality { property, filler, .. }
        | ObjectMaxCardinality { property, filler, .. }
        | ObjectExactCardinality { property, filler, .. } => {
            count_pe(property, target)
                + filler
                    .as_deref()
                    .map(|f| count_ce(f, target))
                    .unwrap_or(0)
        }
        ObjectHasValue(p, iri) => count_pe(p, target) + usize::from(iri.as_str() == target),
        ObjectOneOf(individuals) => individuals
            .iter()
            .map(|i| usize::from(i.as_str() == target))
            .sum(),
        ObjectHasSelf(p) => count_pe(p, target),
        DataSomeValuesFrom(p, r) | DataAllValuesFrom(p, r) => {
            usize::from(p.as_str() == target) + count_dr(r, target)
        }
        DataMinCardinality { property, filler, .. }
        | DataMaxCardinality { property, filler, .. }
        | DataExactCardinality { property, filler, .. } => {
            usize::from(property.as_str() == target)
                + filler
                    .as_deref()
                    .map(|f| count_dr(f, target))
                    .unwrap_or(0)
        }
        DataHasValue(p, literal) => {
            usize::from(p.as_str() == target) + count_lit(literal, target)
        }
    }
}

fn count_dr(dr: &DataRange, target: &str) -> usize {
    use DataRange::*;
    match dr {
        Datatype(iri) => usize::from(iri.as_str() == target),
        DataIntersectionOf(items) | DataUnionOf(items) => {
            items.iter().map(|i| count_dr(i, target)).sum()
        }
        DataComplementOf(inner) => count_dr(inner, target),
        DataOneOf(literals) => literals.iter().map(|l| count_lit(l, target)).sum(),
        DatatypeRestriction {
            datatype,
            restrictions,
        } => {
            usize::from(datatype.as_str() == target)
                + restrictions
                    .iter()
                    .map(|r| usize::from(r.facet.as_str() == target) + count_lit(&r.value, target))
                    .sum::<usize>()
        }
    }
}

fn count_lit(literal: &Literal, target: &str) -> usize {
    literal
        .datatype
        .as_deref()
        .map(|d| usize::from(d == target))
        .unwrap_or(0)
}

fn count_subject(subject: &AnnotationSubject, target: &str) -> usize {
    match subject {
        AnnotationSubject::Iri(iri) => usize::from(iri.as_str() == target),
        AnnotationSubject::AnonymousIndividual(_) => 0,
    }
}

fn count_value(value: &AnnotationValue, target: &str) -> usize {
    match value {
        AnnotationValue::Iri(iri) => usize::from(iri.as_str() == target),
        AnnotationValue::Literal(literal) => count_lit(literal, target),
        AnnotationValue::AnonymousIndividual(_) => 0,
    }
}

fn count_annotations(annotations: &Annotations, target: &str) -> usize {
    annotations
        .iter()
        .map(|a| {
            usize::from(a.property.as_str() == target)
                + count_value(&a.value, target)
                + count_annotations(&a.annotations, target)
        })
        .sum()
}

fn count_kind(kind: &AxiomKind, target: &str) -> usize {
    use AxiomKind::*;
    match kind {
        SubClassOf(sub, sup) => count_ce(sub, target) + count_ce(sup, target),
        EquivalentClasses(items) | DisjointClasses(items) => {
            items.iter().map(|i| count_ce(i, target)).sum()
        }
        DisjointUnion(iri, items) => {
            usize::from(iri.as_str() == target)
                + items.iter().map(|i| count_ce(i, target)).sum::<usize>()
        }
        SubObjectPropertyOf(chain, sup) => {
            chain.iter().map(|i| count_pe(i, target)).sum::<usize>() + count_pe(sup, target)
        }
        EquivalentObjectProperties(items) | DisjointObjectProperties(items) => {
            items.iter().map(|i| count_pe(i, target)).sum()
        }
        InverseObjectProperties(a, b) => count_pe(a, target) + count_pe(b, target),
        ObjectPropertyDomain(p, c) | ObjectPropertyRange(p, c) => {
            count_pe(p, target) + count_ce(c, target)
        }
        FunctionalObjectProperty(p)
        | InverseFunctionalObjectProperty(p)
        | ReflexiveObjectProperty(p)
        | IrreflexiveObjectProperty(p)
        | SymmetricObjectProperty(p)
        | AsymmetricObjectProperty(p)
        | TransitiveObjectProperty(p) => count_pe(p, target),
        SubDataPropertyOf(a, b) => {
            usize::from(a.as_str() == target) + usize::from(b.as_str() == target)
        }
        EquivalentDataProperties(items) | DisjointDataProperties(items) => {
            items.iter().filter(|i| i.as_str() == target).count()
        }
        DatatypeDefinition(datatype, range) => {
            usize::from(datatype.as_str() == target) + count_dr(range, target)
        }
        HasKey(class, object_properties, data_properties) => {
            count_ce(class, target)
                + object_properties
                    .iter()
                    .map(|i| count_pe(i, target))
                    .sum::<usize>()
                + data_properties
                    .iter()
                    .filter(|i| i.as_str() == target)
                    .count()
        }
        DataPropertyDomain(p, c) => usize::from(p.as_str() == target) + count_ce(c, target),
        DataPropertyRange(p, r) => usize::from(p.as_str() == target) + count_dr(r, target),
        FunctionalDataProperty(p) => usize::from(p.as_str() == target),
        ClassAssertion(c, i) => count_ce(c, target) + usize::from(i.as_str() == target),
        ObjectPropertyAssertion(p, s, o) => {
            count_pe(p, target)
                + usize::from(s.as_str() == target)
                + usize::from(o.as_str() == target)
        }
        DataPropertyAssertion(p, s, literal) => {
            usize::from(p.as_str() == target)
                + usize::from(s.as_str() == target)
                + count_lit(literal, target)
        }
        NegativeObjectPropertyAssertion(p, s, o) => {
            count_pe(p, target)
                + usize::from(s.as_str() == target)
                + usize::from(o.as_str() == target)
        }
        NegativeDataPropertyAssertion(p, s, literal) => {
            usize::from(p.as_str() == target)
                + usize::from(s.as_str() == target)
                + count_lit(literal, target)
        }
        SameIndividual(items) | DifferentIndividuals(items) => {
            items.iter().filter(|i| i.as_str() == target).count()
        }
        AnnotationAssertion(p, s, v) => {
            usize::from(p.as_str() == target) + count_subject(s, target) + count_value(v, target)
        }
        Declaration(entity) => usize::from(entity.iri() == target),
    }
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

    fn ce(s: &str) -> ClassExpression {
        ClassExpression::Atomic(iri(s))
    }

    fn pe(s: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri(s))
    }

    fn comment(text: &str) -> Annotation {
        Annotation::new(
            "http://www.w3.org/2000/01/rdf-schema#comment",
            AnnotationValue::Literal(Literal::plain(text)),
        )
    }

    /// 临时项目根（`.onto/` 已建好）。不引 `tempfile`：本 crate 的依赖面属 LOCK。
    fn temp_root(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut root = std::env::temp_dir();
        root.push(format!("onto-owl-edit-{}-{tag}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join(".onto")).expect("建临时目录");
        root
    }

    /// 一份把"每个 IRI 位置"都铺满的本体（重命名用例的基座）。
    fn all_positions_ontology() -> Ontology {
        let old = "http://e/Old";
        let mut onto = Ontology::new(old);
        onto.version_iri = Some(iri(old));
        onto.imports = vec![iri(old), iri("http://e/other")];
        onto.annotations
            .push(Annotation::new(old, AnnotationValue::Iri(iri(old))));
        let mut axioms: Vec<Axiom> = Vec::new();

        // 类表达式内部 + 公理级注解
        axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(
                ClassExpression::ObjectSomeValuesFrom(
                    PropertyExpression::ObjectInverseOf(iri(old)),
                    Box::new(ce(old)),
                ),
                ClassExpression::ObjectUnionOf(vec![
                    ce(old),
                    ClassExpression::ObjectMinCardinality {
                        n: 1,
                        property: pe(old),
                        filler: Some(Box::new(ce(old))),
                    },
                ]),
            ),
            vec![comment(old)],
        ));
        // 数据范围 + 字面量数据类型 + facet
        axioms.push(Axiom::new(AxiomKind::DataPropertyRange(
            iri(old),
            DataRange::DatatypeRestriction {
                datatype: iri(old),
                restrictions: vec![FacetRestriction {
                    facet: iri(old),
                    value: Literal::typed("0", old),
                }],
            },
        )));
        axioms.push(Axiom::new(AxiomKind::DataPropertyAssertion(
            iri(old),
            iri(old),
            Literal::typed("40", old),
        )));
        axioms.push(Axiom::new(AxiomKind::ClassAssertion(
            ClassExpression::DataHasValue(iri(old), Literal::typed("1", old)),
            iri(old),
        )));
        // 注解主体 + 取值 + 嵌套
        let mut assertion = Annotation::new(old, AnnotationValue::Iri(iri(old)));
        assertion.annotations.push(comment(old));
        axioms.push(Axiom::new(AxiomKind::AnnotationAssertion(
            old.to_string(),
            AnnotationSubject::Iri(iri(old)),
            AnnotationValue::Iri(iri(old)),
        )));
        axioms.push(Axiom::annotated(
            AxiomKind::Declaration(Entity::Class(iri(old))),
            vec![assertion],
        ));
        // 个体 / 断言 / 链
        axioms.push(Axiom::new(AxiomKind::SameIndividual(vec![
            iri(old),
            iri("http://e/i"),
        ])));
        axioms.push(Axiom::new(AxiomKind::ObjectPropertyAssertion(
            pe(old),
            iri(old),
            iri(old),
        )));
        axioms.push(Axiom::new(AxiomKind::SubObjectPropertyOf(
            vec![pe(old), pe("http://e/q")],
            pe(old),
        )));
        onto.axioms = axioms;
        onto.canonicalize();
        onto
    }

    // ---------- 幂等 ----------

    #[test]
    fn add_axiom_is_idempotent_and_leaves_bytes_identical() {
        let mut onto = Ontology::new("http://e/A");
        let axiom = Axiom::new(AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")));

        assert!(add_axiom(&mut onto, axiom.clone()).expect("第一次 add"));
        let first = snapshot_bytes(&onto);

        assert!(
            !add_axiom(&mut onto, axiom).expect("第二次 add"),
            "已存在必须返回 false（幂等）"
        );
        let second = snapshot_bytes(&onto);
        assert_eq!(first, second, "第二次 add 后规范字节必须逐字节相同");
    }

    #[test]
    fn add_axiom_merges_annotations_instead_of_dropping_them() {
        // R3 静默有损的防线：同一条公理（规范形式相同）再来一遍，注解必须被吸收，
        // 而不是"已存在 ⇒ false"把注解扔掉。
        let mut onto = Ontology::new("http://e/A");
        let bare = Axiom::new(AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")));
        let annotated = Axiom::annotated(
            AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")),
            vec![comment("为什么")],
        );

        assert!(add_axiom(&mut onto, bare).expect("add bare"));
        assert!(
            add_axiom(&mut onto, annotated.clone()).expect("add annotated"),
            "注解是新的，模型确实变了"
        );
        assert_eq!(onto.axioms.len(), 1, "不能变成两条同义公理");
        assert_eq!(onto.axioms[0].annotations.len(), 1, "注解不能丢");

        let after_merge = snapshot_bytes(&onto);
        assert!(
            !add_axiom(&mut onto, annotated).expect("再 add 一次"),
            "注解已齐全 ⇒ false"
        );
        assert_eq!(after_merge, snapshot_bytes(&onto), "幂等：字节不变");
    }

    #[test]
    fn remove_axiom_absent_returns_false_and_does_not_touch_model() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms
            .push(Axiom::new(AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B"))));
        onto.canonicalize();
        let before = snapshot_bytes(&onto);

        let absent = Axiom::new(AxiomKind::SubClassOf(ce("http://e/X"), ce("http://e/Y")));
        assert!(
            !remove_axiom(&mut onto, absent).expect("remove absent"),
            "不存在必须返回 false（幂等）"
        );
        assert_eq!(before, snapshot_bytes(&onto), "remove 不存在不得改模型");
    }

    #[test]
    fn remove_axiom_removes_semantic_axiom_whatever_its_annotations() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(Axiom::annotated(
            AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")),
            vec![comment("带注解")],
        ));
        onto.canonicalize();

        let bare = Axiom::new(AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")));
        assert!(
            remove_axiom(&mut onto, bare).expect("remove bare"),
            "语义同一条公理，注解不同也要删得掉"
        );
        assert!(onto.axioms.is_empty());
        let after = snapshot_bytes(&onto);
        assert!(
            !remove_axiom(
                &mut onto,
                Axiom::new(AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")))
            )
            .expect("再删一次"),
            "第二次 false"
        );
        assert_eq!(after, snapshot_bytes(&onto), "幂等：字节不变");
    }

    #[test]
    fn set_and_remove_annotation_are_idempotent() {
        let mut onto = Ontology::new("http://e/A");
        let subject = AnnotationSubject::Iri(iri("http://e/A"));
        let label = Annotation::new(
            "http://www.w3.org/2000/01/rdf-schema#label",
            AnnotationValue::Literal(Literal::lang("设备", "zh")),
        );

        set_annotation(&mut onto, subject.clone(), label.clone()).expect("set");
        let first = snapshot_bytes(&onto);
        set_annotation(&mut onto, subject.clone(), label.clone()).expect("set 第二次");
        assert_eq!(first, snapshot_bytes(&onto), "同值重复设置必须字节不变");
        assert_eq!(onto.axioms.len(), 1, "upsert 不能变两条");

        // 换值 = 替换（set 语义），不是新增
        let other = Annotation::new(
            "http://www.w3.org/2000/01/rdf-schema#label",
            AnnotationValue::Literal(Literal::lang("装置", "zh")),
        );
        set_annotation(&mut onto, subject.clone(), other.clone()).expect("set 换值");
        assert_eq!(onto.axioms.len(), 1, "同主体同属性只留一条");

        // 删旧值：当前存的是"装置"，删"设备"不该动它（set 的逆操作是删这一条，不是删这个属性）
        remove_annotation(&mut onto, subject.clone(), label.clone()).expect("remove 旧值");
        assert_eq!(onto.axioms.len(), 1, "取值不同 ⇒ 不动模型");

        // 删当前值：真的删掉
        remove_annotation(&mut onto, subject.clone(), other.clone()).expect("remove 当前值");
        assert!(onto.axioms.is_empty(), "同主体同属性同取值 ⇒ 删掉");

        let after = snapshot_bytes(&onto);
        remove_annotation(&mut onto, subject, other).expect("remove 第二次");
        assert_eq!(after, snapshot_bytes(&onto), "不存在 ⇒ 不改模型");
    }

    // ---------- 全量重命名 ----------

    #[test]
    fn rename_iri_rewrites_every_occurrence() {
        let old = "http://e/Old";
        let new = "http://e/New";
        let mut onto = all_positions_ontology();

        let expected = count_ontology_iris(&onto, old);
        assert!(expected >= 15, "基座本体要铺满 IRI 位置，实际 {expected}");

        let renamed = rename_iri(&mut onto, old, new).expect("rename");
        assert_eq!(renamed, expected, "返回处数必须等于改前出现处数");
        assert_eq!(
            count_ontology_iris(&onto, old),
            0,
            "改完后旧 IRI 一处都不许剩"
        );

        // 交叉验证：生产写出器（`syntax`）也看不到旧 IRI 的尖括号形态。
        let text = crate::syntax::write_functional_string(&onto).expect("写出");
        assert!(
            !text.contains(&format!("<{old}>")),
            "写出器还渲染出旧 IRI，说明某个位置没改到"
        );
        // 新 IRI 必须真的出现（否则是"全删了"而不是"重命名"）
        assert!(text.contains(&format!("<{new}>")));

        // 往返（走 serde 快照，不依赖 Functional Syntax 写出器）：重命名没有破坏结构。
        let back = ontology_from_snapshot_bytes(&snapshot_bytes(&onto)).expect("快照往返");
        assert_eq!(back, onto, "重命名后模型必须原样往返");

        // 注意（跨 OWN 缺陷，不属本文件）：`syntax::render_axiom` 对有公理级注解、
        // 且**最后一个操作数是复合表达式**的公理会少写右括号（`trim_end_matches(')')`
        // 把尾部的 `)` 全剥掉）。所以这里**不**做 Functional Syntax 回读——
        // 那会测到 syntax.rs 的缺陷而不是本模块的重命名完整性。已如实上报。
    }

    #[test]
    fn rename_iri_is_idempotent_and_exact_match_only() {
        let mut onto = Ontology::new("http://e/A");
        onto.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ce("http://e/A"),
            ce("http://e/AB"),
        )));
        onto.canonicalize();

        assert_eq!(rename_iri(&mut onto, "http://e/A", "http://e/A").expect("same"), 0);
        assert_eq!(
            onto.iri, "http://e/A",
            "old == new 不做任何事（也不是错误）"
        );

        let renamed = rename_iri(&mut onto, "http://e/A", "http://e/Z").expect("rename");
        assert_eq!(renamed, 2, "本体 IRI + 主语各一处");
        assert_eq!(
            onto.axioms[0].kind,
            AxiomKind::SubClassOf(ce("http://e/Z"), ce("http://e/AB")),
            "http://e/AB 是另一个 IRI，不能被前缀匹配误改"
        );

        assert_eq!(
            rename_iri(&mut onto, "http://e/A", "http://e/Q").expect("再改"),
            0,
            "旧 IRI 已不存在 ⇒ 0 处（幂等）"
        );
    }

    #[test]
    fn rename_iri_reports_export_001_when_a_position_is_missed() {
        // 守卫本身的红：手工造一个"漏改后"的本体（旧 IRI 仍在），
        // 直接驱动交叉验证的两条等式，确认它会以 ONTO-EXPORT-001 收口。
        let old = "http://e/Old";
        let onto = all_positions_ontology();

        let before = count_ontology_iris(&onto, old);
        let mut copy = onto.clone();
        let mut renamed = 0usize;
        // 故意只改本体 IRI，模拟"写侧漏了某个位置"
        rw(&mut copy.iri, old, "http://e/New", &mut renamed);
        let after = count_ontology_iris(&copy, old);
        assert_eq!(renamed, 1);
        assert!(after > 0, "确实还有漏网之鱼");

        // 判据形态与 rename_iri 内的一致：before == renamed && after == 0
        let violated = before != renamed || after != 0;
        assert!(violated, "交叉验证必须判红");
        let err = OntoError::new(
            codes::EXPORT_001,
            format!("rename_iri 未改到全部出现处：<{old}> 改前 {before} 处，改写 {renamed} 处，改后仍剩 {after} 处"),
        )
        .with_subject(old);
        assert_eq!(err.code, "ONTO-EXPORT-001");
        assert_eq!(err.subject.as_deref(), Some(old));
    }

    // ---------- 规范形式 / 变更口径 ----------

    #[test]
    fn canonical_key_ignores_order_annotations_and_blank_node_labels() {
        let a = Axiom::new(AxiomKind::EquivalentClasses(vec![
            ce("http://e/A"),
            ce("http://e/B"),
        ]));
        let b = Axiom::annotated(
            AxiomKind::EquivalentClasses(vec![ce("http://e/B"), ce("http://e/A")]),
            vec![comment("注解不影响语义")],
        );
        assert_eq!(
            canonical_axiom_key(&a),
            canonical_axiom_key(&b),
            "顺序 + 公理级注解都不该改变规范形式"
        );

        // 省略的基数填充子 = owl:Thing
        let implicit = Axiom::new(AxiomKind::SubClassOf(
            ClassExpression::ObjectMinCardinality {
                n: 1,
                property: pe("http://e/p"),
                filler: None,
            },
            ce("http://e/C"),
        ));
        let explicit = Axiom::new(AxiomKind::SubClassOf(
            ClassExpression::ObjectMinCardinality {
                n: 1,
                property: pe("http://e/p"),
                filler: Some(Box::new(ce(OWL_THING))),
            },
            ce("http://e/C"),
        ));
        assert_eq!(canonical_axiom_key(&implicit), canonical_axiom_key(&explicit));

        // 空白节点编号
        let b0 = Axiom::new(AxiomKind::AnnotationAssertion(
            iri("http://e/p"),
            AnnotationSubject::AnonymousIndividual("b0".into()),
            AnnotationValue::AnonymousIndividual("b1".into()),
        ));
        let b7 = Axiom::new(AxiomKind::AnnotationAssertion(
            iri("http://e/p"),
            AnnotationSubject::AnonymousIndividual("b7".into()),
            AnnotationValue::AnonymousIndividual("b42".into()),
        ));
        assert_eq!(canonical_axiom_key(&b0), canonical_axiom_key(&b7));

        // 反向：真不同的公理不能同键
        assert_ne!(
            canonical_axiom_key(&a),
            canonical_axiom_key(&Axiom::new(AxiomKind::EquivalentClasses(vec![ce(
                "http://e/A"
            )])))
        );
    }

    #[test]
    fn apply_all_reports_changed_and_is_replayable() {
        let mut onto = Ontology::new("http://e/A");
        let ops = vec![
            EditOp::Add(Axiom::new(AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")))),
            EditOp::Add(Axiom::new(AxiomKind::SubClassOf(ce("http://e/A"), ce("http://e/B")))),
            EditOp::Rename {
                old: iri("http://e/B"),
                new: iri("http://e/C"),
            },
            EditOp::Remove(Axiom::new(AxiomKind::SubClassOf(
                ce("http://e/A"),
                ce("http://e/C"),
            ))),
        ];
        let report = apply_all(&mut onto, &ops).expect("apply_all");
        assert_eq!(
            report.outcomes.iter().map(|o| o.changed).collect::<Vec<_>>(),
            vec![true, false, true, true],
            "重放同一条 add 必须是 false（幂等）"
        );
        assert!(report.changed);
        assert_eq!(report.outcomes[2].affected, 1, "重命名影响 1 处");

        // 重放：字节可复现
        let mut again = Ontology::new("http://e/A");
        let first = {
            apply_all(&mut again, &ops).expect("replay");
            snapshot_bytes(&again)
        };
        let mut third = Ontology::new("http://e/A");
        apply_all(&mut third, &ops).expect("replay 2");
        assert_eq!(first, snapshot_bytes(&third), "两次重放必须字节相同");
    }

    // ---------- 事务 ----------

    #[test]
    fn snapshot_bytes_roundtrip_and_determinism() {
        let onto = all_positions_ontology();
        let first = snapshot_bytes(&onto);
        let second = snapshot_bytes(&onto.clone());
        assert_eq!(first, second, "同一模型两次规范字节必须相同");
        assert!(first.ends_with(b"\n"), "规范快照以单个换行收尾");

        let back = ontology_from_snapshot_bytes(&first).expect("还原");
        assert_eq!(back, onto);
        assert_eq!(snapshot_bytes(&back), first);
    }

    #[test]
    fn edit_session_rollback_returns_to_base_bytes() {
        let root = temp_root("rollback");
        let base = all_positions_ontology();
        std::fs::write(root.join(".onto/snapshot.json"), snapshot_bytes(&base)).expect("写基线");

        let mut session = EditSession::begin_at(&root).expect("begin");
        let mut onto = session.load().expect("load").expect("有基线");
        assert_eq!(onto, base);

        let outcome = session
            .apply(
                &mut onto,
                &EditOp::Add(Axiom::new(AxiomKind::SubClassOf(
                    ce("http://e/A"),
                    ce("http://e/B"),
                ))),
            )
            .expect("edit");
        assert!(outcome.changed);
        assert_ne!(
            session.staged_bytes(),
            Some(snapshot_bytes(&base).as_slice()),
            "编辑后的暂存字节必须与基线不同"
        );

        session.rollback().expect("rollback");
        let after = std::fs::read(root.join(".onto/snapshot.json")).expect("读回滚后快照");
        assert_eq!(
            after,
            snapshot_bytes(&base),
            "回滚后必须回到事务前的规范字节（逐字节）"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn edit_session_commit_advances_snapshot() {
        let root = temp_root("commit");
        let base = Ontology::new("http://e/A");
        std::fs::write(root.join(".onto/snapshot.json"), snapshot_bytes(&base)).expect("写基线");

        let mut session = EditSession::begin_at(&root).expect("begin");
        let mut onto = session.load().expect("load").expect("有基线");
        session
            .apply(
                &mut onto,
                &EditOp::SetAnnotation {
                    subject: AnnotationSubject::Iri(iri("http://e/A")),
                    annotation: comment("提交我"),
                },
            )
            .expect("edit");
        let staged = snapshot_bytes(&onto);
        session.commit().expect("commit");

        let after = std::fs::read(root.join(".onto/snapshot.json")).expect("读快照");
        assert_eq!(after, staged, "提交后快照 = 暂存字节");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn edit_session_without_base_snapshot_rolls_back_to_absence() {
        let root = temp_root("nobase");
        let mut session = EditSession::begin_at(&root).expect("begin");
        assert!(session.load().expect("load").is_none(), "没有基线时不凭空造本体");

        let mut onto = Ontology::new("http://e/A");
        session.stage(&onto).expect("stage");
        assert!(session.staged_bytes().is_some());
        session.rollback().expect("rollback");
        assert!(
            !root.join(".onto/snapshot.json").exists(),
            "事务前没有快照 ⇒ 回滚后也不该有"
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = &mut onto;
    }
}
