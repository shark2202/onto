//! diff —— OWL 层的**语义** diff（`02-设计.md` §19.8 末条、§19.9 第 5 步，`04` AC-32）。
//!
//! # 为什么不给字节 diff
//!
//! `onto export` / `owl export` 的公理顺序是确定的，但**注解、前缀选择、空白节点编号、
//! 集合型构造的操作数顺序**都会让"同一段语义"的两份文件字节不同。字节 diff 会把
//! **没改**报成**改了**，把**改了一处**报成**到处都改**——对 agent 来说这是最坏的一种
//! 输出：它看起来像证据，实际是噪声。
//!
//! # 判据（AC-32）
//!
//! 1. 两份**语义相同**但注解/前缀/空白节点编号不同的本体 ⇒ [`OntologyDiff::added`] 与
//!    [`OntologyDiff::removed`] **都为空**；
//! 2. 真改了一份 ⇒ 只报**真正增删的那条公理**；
//! 3. 两次运行输出**逐字节相同**（[`OntologyDiff::to_json`] 是确定的）。
//!
//! "语义相同"的口径由 [`crate::edit::canonical_axiom_key`] 定义，**只有一处**：
//! 集合型构造排序去重、省略的基数填充子归一成 `owl:Thing` / `rdfs:Literal`、空白节点
//! 按首次出现次序重编号、**公理级注解不参与**。两处各写一套等价关系，迟早分叉。
//!
//! # 不让"注解差异"静默消失
//!
//! 忽略公理级注解是为了 AC-32 的第 1 条，但"注解改了"本身是**真实发生的事**，不能咽掉：
//!
//! | 差异 | 报在哪 | 理由 |
//! |---|---|---|
//! | 公理级 `Annotation(...)` 外壳不同 | **不报**（规范形式不含它） | OWL 2 §10：注解不改变逻辑语义 |
//! | `AnnotationAssertion(...)` 公理增删 | [`OntologyDiff::annotations_added`] / `removed` | 那是**公理**（有独立主体/取值），改它就是改文档 |
//! | 本体 IRI / 版本 IRI / `Import` / 本体级注解 | [`DiffMeta`] | 不属于任何公理，但改了要看得见 |
//!
//! 于是 `added`/`removed` 严格是"逻辑公理级增删"（AC-32 的判据面），其余差异各有去处，
//! 没有任何一类差异被静默丢弃。
//!
//! # 明确不做
//!
//! - **不推理**（NG-01）：不判蕴含、不判等价、不做分类。`SubClassOf(:A :B)` 与
//!   `SubClassOf(:A :C)+SubClassOf(:C :B)` 是**两条**不同的公理集合，报增删两条，不合并。
//! - **不做重命名检测**：`rename_iri` 的表现是"删一批 + 加一批"，不试图猜"这是重命名"。
//!   猜错比不猜更糟（它会给出一个无法机检的结论）。
//! - **不读文件**：入口层的路径与格式选择归 `onto-cli` / `onto-mcp`；本模块只处理
//!   [`Ontology`]，与 [`crate::edit`] 同一层次。

use std::collections::BTreeMap;

use onto_core::api::Diagnostic;
use serde::{Deserialize, Serialize};

use crate::edit::canonical_axiom_key;
use crate::model::{Annotation, Axiom, AxiomKind, Iri, Ontology};
use crate::syntax;

/// 公理之外的差异（本体 IRI / 版本 IRI / `Import` / 本体级注解）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffMeta {
    /// 本体 IRI 变了。
    pub ontology_iri_changed: bool,
    /// 版本 IRI 变了（含"加了"与"删了"）。
    pub version_iri_changed: bool,
    /// 新增的 `Import`（排序去重）。
    pub imports_added: Vec<Iri>,
    /// 删掉的 `Import`（排序去重）。
    pub imports_removed: Vec<Iri>,
    /// 新增的本体级注解（按 `Annotation::key` 排序）。
    pub annotations_added: Vec<Annotation>,
    /// 删掉的本体级注解（按 `Annotation::key` 排序）。
    pub annotations_removed: Vec<Annotation>,
}

impl DiffMeta {
    /// 没有任何非公理差异。
    pub fn is_empty(&self) -> bool {
        !self.ontology_iri_changed
            && !self.version_iri_changed
            && self.imports_added.is_empty()
            && self.imports_removed.is_empty()
            && self.annotations_added.is_empty()
            && self.annotations_removed.is_empty()
    }
}

/// 两份本体的语义差异（`03` §5 的 `owl_diff` 载荷：`{added, removed}` + 附加分桶）。
///
/// 字段顺序即 JSON 键序（`serde` 按定义序写出），因此 [`to_json`](Self::to_json) 的
/// 字节只取决于内容。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OntologyDiff {
    /// 只在 `ours` 侧的逻辑公理（顺序确定，**不含** `AnnotationAssertion`）。
    pub added: Vec<Axiom>,
    /// 只在 `base` 侧的逻辑公理（顺序确定，**不含** `AnnotationAssertion`）。
    pub removed: Vec<Axiom>,
    /// 只在 `ours` 侧的注解断言公理（AC-32 的 `added` 之外，单独报，不丢）。
    pub annotations_added: Vec<Axiom>,
    /// 只在 `base` 侧的注解断言公理。
    pub annotations_removed: Vec<Axiom>,
    /// 本体级差异。
    pub meta: DiffMeta,
}

impl OntologyDiff {
    /// AC-32 的判据面：`added` 与 `removed` 都为空。
    ///
    /// **注意**：这只回答"逻辑公理有没有变"。注解断言与本体级差异请分别看
    /// [`annotations_added`](Self::annotations_added) / [`meta`](Self::meta)——
    /// 把"注解改了"也算进这里，就会与 AC-32 的第 1 条冲突。
    pub fn is_logically_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    /// 完全没有任何差异（含注解断言与本体级）。
    pub fn is_empty(&self) -> bool {
        self.is_logically_empty()
            && self.annotations_added.is_empty()
            && self.annotations_removed.is_empty()
            && self.meta.is_empty()
    }

    /// 差异条目总数（`--summary` 用）。
    pub fn total_changes(&self) -> usize {
        self.added.len()
            + self.removed.len()
            + self.annotations_added.len()
            + self.annotations_removed.len()
            + self.meta.imports_added.len()
            + self.meta.imports_removed.len()
            + self.meta.annotations_added.len()
            + self.meta.annotations_removed.len()
            + usize::from(self.meta.ontology_iri_changed)
            + usize::from(self.meta.version_iri_changed)
    }

    /// 确定性 JSON 文本（`--json` 的产物：同一差异必然同一串字节）。
    ///
    /// `serde_json` 的 `Map` 按 BTreeMap 排序键，本工作区**故意不开启** `preserve_order`
    /// （见根 `Cargo.toml` 的 §17 注释），所以键序由字段定义序固定、与插入顺序无关。
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }
}

/// 语义 diff：`ours` 相对 `base` 的增删。
///
/// 公理按**集合**语义比较：同一公理在某一侧写两遍不产生"两处新增"（OWL 2 的公理集合
/// 没有重数）。两侧规范形式相同的公理一律不报——这就是 AC-32 第 1 条。
pub fn diff(base: &Ontology, ours: &Ontology) -> OntologyDiff {
    let base_logical = index_logical(base);
    let ours_logical = index_logical(ours);

    let mut added: Vec<Axiom> = ours_logical
        .iter()
        .filter(|(key, _)| !base_logical.contains_key(*key))
        .map(|(_, axiom)| axiom.clone())
        .collect();
    let mut removed: Vec<Axiom> = base_logical
        .iter()
        .filter(|(key, _)| !ours_logical.contains_key(*key))
        .map(|(_, axiom)| axiom.clone())
        .collect();

    let base_annotations = index_annotation_assertions(base);
    let ours_annotations = index_annotation_assertions(ours);

    let mut annotations_added: Vec<Axiom> = ours_annotations
        .iter()
        .filter(|(key, _)| !base_annotations.contains_key(*key))
        .map(|(_, axiom)| axiom.clone())
        .collect();
    let mut annotations_removed: Vec<Axiom> = base_annotations
        .iter()
        .filter(|(key, _)| !ours_annotations.contains_key(*key))
        .map(|(_, axiom)| axiom.clone())
        .collect();

    sort_axioms(&mut added);
    sort_axioms(&mut removed);
    sort_axioms(&mut annotations_added);
    sort_axioms(&mut annotations_removed);

    OntologyDiff {
        added,
        removed,
        annotations_added,
        annotations_removed,
        meta: diff_meta(base, ours),
    }
}

/// 从两份 Functional Syntax 文本做语义 diff（`owl diff` 的入口，`02` §19.9 第 5 步）。
///
/// 读入失败返回**非空**诊断列表（两侧合并，`base` 在前）：不猜、不跳过。
pub fn diff_documents(
    base_src: &str,
    ours_src: &str,
    file: &str,
) -> Result<OntologyDiff, Vec<Diagnostic>> {
    diff_documents_with_options(base_src, ours_src, file, &syntax::ReadOptions::default())
}

/// 同 [`diff_documents`]，但可配读入选项（例如允许未声明 IRI）。
///
/// 空白节点主体在 `require_declared = true` 下会被读侧当成"未声明的 IRI"（这是
/// `syntax` 的闭世界判定，与本模块无关）；要比对含空白节点的文档就把它关掉。
pub fn diff_documents_with_options(
    base_src: &str,
    ours_src: &str,
    file: &str,
    options: &syntax::ReadOptions,
) -> Result<OntologyDiff, Vec<Diagnostic>> {
    let base = syntax::read_functional_with_options(base_src, file, options)?;
    let ours = syntax::read_functional_with_options(ours_src, file, options)?;
    Ok(diff(&base, &ours))
}

// ---------------------------------------------------------------------------
// 内部
// ---------------------------------------------------------------------------

/// 规范形式 → 代表公理。
///
/// 同一规范形式可能出现多份（注解不同）：代表取**序列化文本最小**的那一份，
/// 这样代表与输入书写顺序无关（R4：输出只取决于内容）。
type Index = BTreeMap<String, Axiom>;

fn index_logical(onto: &Ontology) -> Index {
    index_by(onto, |kind| !matches!(kind, AxiomKind::AnnotationAssertion(..)))
}

fn index_annotation_assertions(onto: &Ontology) -> Index {
    index_by(onto, |kind| matches!(kind, AxiomKind::AnnotationAssertion(..)))
}

fn index_by(onto: &Ontology, keep: impl Fn(&AxiomKind) -> bool) -> Index {
    let mut index: Index = BTreeMap::new();
    for axiom in &onto.axioms {
        if !keep(&axiom.kind) {
            continue;
        }
        let key = canonical_axiom_key(axiom);
        match index.get(&key) {
            Some(existing) if representative_rank(existing) <= representative_rank(axiom) => {}
            _ => {
                index.insert(key, axiom.clone());
            }
        }
    }
    index
}

fn representative_rank(axiom: &Axiom) -> String {
    serde_json::to_string(axiom).unwrap_or_default()
}

/// 输出顺序：先按 R4 的 `(类型, 主语, 谓词, 对象)`，再用规范形式破平（后者在集合内唯一）。
fn sort_axioms(axioms: &mut [Axiom]) {
    axioms.sort_by(|a, b| {
        a.sort_key()
            .cmp(&b.sort_key())
            .then_with(|| canonical_axiom_key(a).cmp(&canonical_axiom_key(b)))
    });
}

fn diff_meta(base: &Ontology, ours: &Ontology) -> DiffMeta {
    let base_imports: Vec<Iri> = normalized_imports(base);
    let ours_imports: Vec<Iri> = normalized_imports(ours);

    let base_set: std::collections::BTreeSet<&Iri> = base_imports.iter().collect();
    let ours_set: std::collections::BTreeSet<&Iri> = ours_imports.iter().collect();

    let mut base_annotations: Vec<Annotation> = base.annotations.clone();
    base_annotations.sort_by_key(Annotation::key);
    base_annotations.dedup_by(|a, b| a.key() == b.key());
    let mut ours_annotations: Vec<Annotation> = ours.annotations.clone();
    ours_annotations.sort_by_key(Annotation::key);
    ours_annotations.dedup_by(|a, b| a.key() == b.key());

    let base_ann_keys: std::collections::BTreeSet<String> =
        base_annotations.iter().map(Annotation::key).collect();
    let ours_ann_keys: std::collections::BTreeSet<String> =
        ours_annotations.iter().map(Annotation::key).collect();

    DiffMeta {
        ontology_iri_changed: base.iri != ours.iri,
        version_iri_changed: base.version_iri != ours.version_iri,
        imports_added: ours_imports
            .iter()
            .filter(|i| !base_set.contains(*i))
            .cloned()
            .collect(),
        imports_removed: base_imports
            .iter()
            .filter(|i| !ours_set.contains(*i))
            .cloned()
            .collect(),
        annotations_added: ours_annotations
            .iter()
            .filter(|a| !base_ann_keys.contains(&a.key()))
            .cloned()
            .collect(),
        annotations_removed: base_annotations
            .iter()
            .filter(|a| !ours_ann_keys.contains(&a.key()))
            .cloned()
            .collect(),
    }
}

fn normalized_imports(onto: &Ontology) -> Vec<Iri> {
    let mut imports = onto.imports.clone();
    imports.sort();
    imports.dedup();
    imports
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AnnotationSubject, AnnotationValue, ClassExpression, Literal};

    /// 读入时放宽"必须声明"：本模块测的是**语义比较**，不是闭世界判定
    /// （那是 `check` 的 `ONTO-REF-001`）。
    fn read(src: &str) -> Ontology {
        let options = syntax::ReadOptions {
            require_declared: false,
        };
        syntax::read_functional_with_options(src, "diff.ofn", &options).expect("读入")
    }

    /// AC-32 的"语义相同、写法不同"两份文档：
    ///
    /// 差异点（全部**不该**被报成改动）：
    /// - 前缀名不同（`ex:` vs `:`）+ 全 IRI 与缩写混用；
    /// - 公理级注解多一条（`Annotation(rdfs:comment …)`）；
    /// - 集合型构造的操作数顺序相反（`EquivalentClasses`、`ObjectUnionOf`）；
    /// - 空白节点编号不同（`_:b0` vs `_:b7`）；
    /// - 基数填充子省略 vs 显式写 `owl:Thing`；
    /// - 公理书写顺序不同。
    const BASE: &str = "Prefix(ex:=<http://e/>)\nOntology(<http://e/pv>\n\
        Declaration(Class(ex:A))\n\
        Declaration(Class(ex:B))\n\
        Declaration(ObjectProperty(ex:p))\n\
        EquivalentClasses(ex:A ex:B)\n\
        SubClassOf(ex:A ObjectUnionOf(ex:B ex:A))\n\
        ObjectPropertyDomain(ex:p ex:A)\n\
        SubClassOf(ex:A ObjectMinCardinality(1 ex:p))\n\
        AnnotationAssertion(<http://www.w3.org/2000/01/rdf-schema#comment> _:b0 \"x\")\n\
        )\n";

    const OURS: &str = "Ontology(<http://e/pv>\n\
        ObjectPropertyDomain(<http://e/p> <http://e/A>)\n\
        SubClassOf(<http://e/A> ObjectMinCardinality(1 <http://e/p> <http://www.w3.org/2002/07/owl#Thing>))\n\
        SubClassOf(Annotation(<http://www.w3.org/2000/01/rdf-schema#comment> \"新加的注解\"@zh) <http://e/A> ObjectUnionOf(<http://e/A> <http://e/B>))\n\
        EquivalentClasses(<http://e/B> <http://e/A>)\n\
        Declaration(Class(<http://e/B>))\n\
        Declaration(Class(<http://e/A>))\n\
        Declaration(ObjectProperty(<http://e/p>))\n\
        AnnotationAssertion(<http://www.w3.org/2000/01/rdf-schema#comment> _:b7 \"x\")\n\
        )\n";

    #[test]
    fn semantically_equal_documents_have_empty_diff() {
        let base = read(BASE);
        let ours = read(OURS);
        // 前提自检：两份文件**确实**字节不同、模型也不同（否则这条用例不证明任何事）
        assert_ne!(BASE, OURS);
        assert_ne!(base, ours, "模型结构上有差异（注解/写法），只是语义相同");

        let d = diff(&base, &ours);
        assert!(d.added.is_empty(), "不该报新增：{:?}", d.added);
        assert!(d.removed.is_empty(), "不该报删掉：{:?}", d.removed);
        assert!(d.annotations_added.is_empty());
        assert!(d.annotations_removed.is_empty());
        assert!(d.is_empty(), "AC-32：语义相同 ⇒ 四桶全空");
        assert_eq!(d.total_changes(), 0);
    }

    #[test]
    fn real_change_reports_exactly_the_changed_axiom() {
        let base = read(BASE);
        let ours = read(
            "Ontology(<http://e/pv>\n\
             Declaration(Class(<http://e/A>))\n\
             Declaration(Class(<http://e/B>))\n\
             Declaration(Class(<http://e/C>))\n\
             Declaration(ObjectProperty(<http://e/p>))\n\
             EquivalentClasses(<http://e/A> <http://e/B>)\n\
             SubClassOf(<http://e/A> ObjectUnionOf(<http://e/B> <http://e/A>))\n\
             ObjectPropertyDomain(<http://e/p> <http://e/A>)\n\
             SubClassOf(<http://e/A> ObjectMinCardinality(1 <http://e/p>))\n\
             AnnotationAssertion(<http://www.w3.org/2000/01/rdf-schema#comment> _:b0 \"x\")\n\
             SubClassOf(<http://e/A> <http://e/C>)\n\
             )\n",
        );

        let d = diff(&base, &ours);
        assert_eq!(d.added.len(), 2, "新增 Declaration(C) + SubClassOf(A C)");
        assert!(d.removed.is_empty(), "没有删掉任何公理");
        assert_eq!(
            d.added[0].kind,
            AxiomKind::Declaration(crate::model::Entity::Class("http://e/C".into()))
        );
        assert_eq!(
            d.added[1].kind,
            AxiomKind::SubClassOf(
                ClassExpression::Atomic("http://e/A".into()),
                ClassExpression::Atomic("http://e/C".into())
            )
        );
        assert!(d.annotations_added.is_empty());
    }

    #[test]
    fn annotation_assertion_change_goes_to_its_own_bucket() {
        let base = read(
            "Ontology(<http://e/pv>\n  Declaration(Class(<http://e/A>))\n\
             AnnotationAssertion(<http://www.w3.org/2000/01/rdf-schema#label> <http://e/A> \"设备\"@zh)\n)\n",
        );
        let ours = read(
            "Ontology(<http://e/pv>\n  Declaration(Class(<http://e/A>))\n\
             AnnotationAssertion(<http://www.w3.org/2000/01/rdf-schema#label> <http://e/A> \"装置\"@zh)\n)\n",
        );

        let d = diff(&base, &ours);
        assert!(d.is_logically_empty(), "AC-32 的判据面：逻辑公理没变");
        assert_eq!(d.annotations_added.len(), 1);
        assert_eq!(d.annotations_removed.len(), 1);
        assert!(!d.is_empty(), "注解断言改了也是差异，不能静默咽掉");
        assert_eq!(d.total_changes(), 2);
    }

    #[test]
    fn meta_changes_are_reported() {
        let base = read(
            "Ontology(<http://e/pv> <http://e/pv/1.0>\n  Import(<http://e/old>)\n\
             Annotation(<http://www.w3.org/2000/01/rdf-schema#label> \"旧\")\n)\n",
        );
        let ours = read(
            "Ontology(<http://e/pv2>\n  Import(<http://e/new>)\n\
             Annotation(<http://www.w3.org/2000/01/rdf-schema#label> \"新\")\n)\n",
        );

        let d = diff(&base, &ours);
        assert!(d.is_logically_empty());
        assert!(d.meta.ontology_iri_changed);
        assert!(d.meta.version_iri_changed);
        assert_eq!(d.meta.imports_added, vec!["http://e/new".to_string()]);
        assert_eq!(d.meta.imports_removed, vec!["http://e/old".to_string()]);
        assert_eq!(d.meta.annotations_added.len(), 1);
        assert_eq!(d.meta.annotations_removed.len(), 1);
        assert!(!d.is_empty());
    }

    #[test]
    fn identical_ontologies_produce_empty_diff() {
        let onto = read(BASE);
        let d = diff(&onto, &onto.clone());
        assert!(d.is_empty());
        assert_eq!(d.to_json().contains("\"added\":[]"), true);
    }

    #[test]
    fn diff_output_is_byte_identical_across_runs() {
        let base = read(BASE);
        let ours = read(OURS);
        let mut changed = ours.clone();
        changed.axioms.push(Axiom::new(AxiomKind::SubClassOf(
            ClassExpression::Atomic("http://e/New".into()),
            ClassExpression::Atomic("http://e/A".into()),
        )));

        let first = diff(&base, &changed).to_json();
        let second = diff(&base, &changed).to_json();
        assert_eq!(first, second, "两次 diff 输出必须逐字节相同");

        // 与输入书写顺序无关：把公理顺序反过来再 diff，输出仍相同。
        let mut reordered = changed.clone();
        reordered.axioms.reverse();
        assert_eq!(first, diff(&base, &reordered).to_json());
        assert!(first.contains("\"added\":["), "JSON 形态固定");
        assert!(first.starts_with("{\"added\":"), "键序按字段定义序");
    }

    #[test]
    fn duplicate_axioms_are_set_semantics_not_multiset() {
        let base = read("Ontology(<http://e/pv>\n)\n");
        let ours = read(
            "Ontology(<http://e/pv>\n\
             SubClassOf(<http://e/A> <http://e/B>)\n\
             SubClassOf(<http://e/A> <http://e/B>)\n)\n",
        );
        let d = diff(&base, &ours);
        assert_eq!(d.added.len(), 1, "同一公理写两遍只报一处（公理集合无语义重数）");
    }

    #[test]
    fn diff_documents_reads_both_sides_and_reports_parse_errors() {
        let options = syntax::ReadOptions {
            require_declared: false,
        };
        let d = diff_documents_with_options(BASE, OURS, "x.ofn", &options).expect("两侧都能读");
        assert!(d.is_empty());

        let err =
            diff_documents_with_options(BASE, "Ontology(<http://e/pv)", "x.ofn", &options)
                .expect_err("缺右括号");
        assert_eq!(err[0].code, onto_core::api::codes::PARSE_001);

        // 默认选项（闭世界）下，未声明的 IRI 在读入层就报 ONTO-REF-001，不猜
        let err = diff_documents(BASE, OURS, "x.ofn").expect_err("未声明 IRI");
        assert_eq!(err[0].code, onto_core::api::codes::REF_001);
    }

    #[test]
    fn annotation_value_types_are_compared_structurally() {
        let base = Ontology::new("http://e/pv");
        let mut ours = base.clone();
        let p = "http://e/p";
        ours.axioms.push(Axiom::new(AxiomKind::AnnotationAssertion(
            p.into(),
            AnnotationSubject::Iri("http://e/A".into()),
            AnnotationValue::Literal(Literal::plain("x")),
        )));
        let d = diff(&base, &ours);
        assert_eq!(d.annotations_added.len(), 1);
        assert_eq!(
            d.annotations_added[0].kind,
            AxiomKind::AnnotationAssertion(
                p.into(),
                AnnotationSubject::Iri("http://e/A".into()),
                AnnotationValue::Literal(Literal::plain("x"))
            )
        );
    }
}
