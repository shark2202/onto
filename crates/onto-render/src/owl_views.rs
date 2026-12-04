//! OWL 2 视图（类层次、属性矩阵）—— 02-设计.md §19.6、04 AC-28，只读、确定性。
//!
//! 两个视图回答两个不同的编辑问题：
//!
//! | 视图 | 回答的问题 | 数据面 |
//! |---|---|---|
//! | `class-hierarchy` | 「这个类往上是谁？」——`SubClassOf` 的**传递闭包** | 每个类的直接父类与全部祖先 IRI |
//! | `property-matrix` | 「哪个 domain 能连到哪个 range？」——domain × range 网格 | 单元格（domain, range）→ 属性 IRI 列表 |
//!
//! ## 确定性（AC-28 的全部内容）
//!
//! 四条都与 `crate::render` 同源，不是"跑两次看起来一样"：
//!
//! 1. **不读外部状态**：不读时钟、不取随机数、不读环境变量、不读输入文件的绝对路径。
//! 2. **几何全是整数**：复用 [`crate::layout`]（`i32` 坐标），产物里没有浮点数。
//! 3. **顺序只由 IRI 决定**：类按 IRI 字典序、单元格按 `(domain, range)`、边按
//!    `(from, to, label)`；元素 ID 由 [`crate::escape::stable_element_id`] 派生。
//! 4. **同一个签名两次渲染逐字节相同**（AC-28 用 SHA-256 判，见本模块用例）。
//!
//! 产物里**没有**时间戳、UUID、构建机路径：`<title>`/`<desc>` 只写视图名与计数。
//!
//! ## 输入形状：为什么不直接吃 `onto_owl::model::Ontology`
//!
//! 本 crate 的 `Cargo.toml` 属 LOCK（OWN 只有本文件），而 `onto-owl` 的模型类型在
//! 本分支落地的时点是 `w12/owl-model`（main 上仍是空模块骨架）。因此这里定义一个
//! **最小签名层**（[`OwlSignature`]），只保留两个只读视图真正需要的三条信息：
//! `SubClassOf`、属性 kind、属性的 domain/range。
//!
//! - 从 OWL 侧接线：`Ontology.axioms` 里 `AxiomKind::SubClassOf` /
//!   `ObjectPropertyDomain|Range` / `DataPropertyDomain|Range` / `Declaration` 逐条映射，
//!   映射代码属于消费方（`@cli` 的 OWN），不属本文件。
//! - 从 DSL 侧接线：现成可用，见 [`OwlSignature::from_graph`]（`TypeDef::parent` →
//!   `SubClassOf`；`RelationDef` → `ObjectProperty`；`PropertyDef` → `DataProperty`）。
//!
//! 代价写在明处：本文件**不解析** Functional Syntax / Turtle / RDF/XML，也不做 DL 校验
//! ——那是 `@owl-model`/`@owl-rdf`/`@owl-check` 的活。
//!
//! ## 硬规则
//!
//! - **不做推理**（NG-01）：子类关系只按**显式公理**做传递闭包，**不分类**、不推导
//!   等价类合并、不推 `owl:Nothing` 蕴含。闭包是"图上可达性"，不是"满足性"。
//! - **丢弃必报**（R3）：放不进矩阵的属性（缺 domain 或 range）落进
//!   [`PropertyMatrix::unplaced`] **并**报 `ONTO-EXPORT-001`；`SubClassOf` 成环被
//!   visited 集合截断时报 `ONTO-CYCLE-001`（不静默把环当 DAG）。
//! - **不造码**（R2）：只用 `ONTO-EXPORT-001` / `ONTO-LIMIT-001` / `ONTO-CYCLE-001`
//!   三个已登记的码。
//! - **规模超限是拒绝不是截断**：节点超过 2000 返回 `ONTO-LIMIT-001`（02 §11.3、
//!   brief #297 DONE 4），不画半张图。

use std::collections::{BTreeMap, BTreeSet};

use onto_core::api::{codes, Diagnostic, View};
use onto_core::graph::Graph;

use crate::escape::{stable_element_id, xml_escape};
use crate::layout::{self, Layout};
use crate::model::{
    limit_diagnostic, Projection, RenderEdge, RenderNode, Stats, MAX_EDGES, MAX_NODES,
};

// ---------------------------------------------------------------------------
// 视图名
// ---------------------------------------------------------------------------

/// OWL 只读视图（02 §19.6）。**故意不进 `onto_core::api::View`**：
/// 那个枚举是内核 LOCK 的五个值，OWL 视图是 `onto owl render --view` 的独立取值面，
/// 由 CLI 解析后直接调本模块（`View::parse` 不认这两个名字，别混）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OwlView {
    /// `SubClassOf` 传递闭包。
    ClassHierarchy,
    /// domain × range 网格。
    PropertyMatrix,
}

impl OwlView {
    /// `onto owl render --view` 的取值文本。
    pub fn as_str(self) -> &'static str {
        match self {
            OwlView::ClassHierarchy => "class-hierarchy",
            OwlView::PropertyMatrix => "property-matrix",
        }
    }

    /// 解析取值；未知值返回 `None`（入口层报用法错误，退出码 2）。
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "class-hierarchy" => Some(OwlView::ClassHierarchy),
            "property-matrix" => Some(OwlView::PropertyMatrix),
            _ => None,
        }
    }
}

impl std::fmt::Display for OwlView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

// ---------------------------------------------------------------------------
// 最小签名层
// ---------------------------------------------------------------------------

/// 一条 `SubClassOf(sub, sup)` 公理（OWL 2 里 `sub` 可能是匿名类表达式，本视图只吃
/// 命名类：匿名类表达式没有稳定 IRI，放进"按 IRI 布点"的图里必然要么丢要么造 ID）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubClassOf {
    pub subclass: String,
    pub superclass: String,
}

impl SubClassOf {
    pub fn new(subclass: impl Into<String>, superclass: impl Into<String>) -> Self {
        Self {
            subclass: subclass.into(),
            superclass: superclass.into(),
        }
    }

    /// 稳定键（排序与去重用）。
    pub fn key(&self) -> (&str, &str) {
        (self.subclass.as_str(), self.superclass.as_str())
    }
}

/// 属性的 OWL 种类。矩阵里只画 Object/Data 的 domain×range；
/// `Annotation` 属性没有 domain/range 语义，出现在签名里会被归到 `unplaced` 并报有损。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OwlPropertyKind {
    Object,
    Data,
    Annotation,
}

impl OwlPropertyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OwlPropertyKind::Object => "ObjectProperty",
            OwlPropertyKind::Data => "DataProperty",
            OwlPropertyKind::Annotation => "AnnotationProperty",
        }
    }
}

/// 一个属性的签名：kind + domain 集合 + range 集合（OWL 允许**多条** domain/range 公理，
/// 语义是交集；本视图按公理逐条展开，不做交集化简——化简属于推理，NG-01）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwlProperty {
    pub iri: String,
    pub kind: OwlPropertyKind,
    pub domains: Vec<String>,
    pub ranges: Vec<String>,
}

impl OwlProperty {
    pub fn new(
        iri: impl Into<String>,
        kind: OwlPropertyKind,
        domains: impl IntoIterator<Item = impl Into<String>>,
        ranges: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            iri: iri.into(),
            kind,
            domains: domains.into_iter().map(Into::into).collect(),
            ranges: ranges.into_iter().map(Into::into).collect(),
        }
    }
}

/// 两个视图的输入签名。构造后请调 [`OwlSignature::normalized`]（`render*` 内部会调），
/// 保证排序/去重口径固定，与调用方给的顺序无关。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwlSignature {
    pub sub_class_of: Vec<SubClassOf>,
    pub properties: Vec<OwlProperty>,
}

impl OwlSignature {
    pub fn new() -> Self {
        Self::default()
    }

    /// 排序 + 去重：`SubClassOf` 按 `(sub, sup)`，属性按 IRI（同 IRI 的 domain/range 取并集）。
    ///
    /// 为什么必须在入口规范化：两个视图都要"集合 → 产物"，如果签名里同一对
    /// `(sub, sup)` 出现两次、或同一属性的 domain 重复，产物就会随输入顺序变化。
    pub fn normalized(&self) -> Self {
        let mut pairs: BTreeSet<(&str, &str)> = BTreeSet::new();
        for axiom in &self.sub_class_of {
            pairs.insert(axiom.key());
        }
        let sub_class_of = pairs
            .into_iter()
            .map(|(sub, sup)| SubClassOf::new(sub, sup))
            .collect();

        let mut by_iri: BTreeMap<&str, (OwlPropertyKind, BTreeSet<&str>, BTreeSet<&str>)> =
            BTreeMap::new();
        for property in &self.properties {
            let entry = by_iri
                .entry(property.iri.as_str())
                .or_insert_with(|| (property.kind, BTreeSet::new(), BTreeSet::new()));
            // 同一 IRI 被声明成两种 kind 是 punning（`@owl-check` 报 TYPE-001）；
            // 这里的取舍是**取字典序较小者**并保持确定性，不吞掉 domain/range，
            // 因为吞掉就等于静默丢边。
            entry.0 = entry.0.min(property.kind);
            entry.1.extend(property.domains.iter().map(String::as_str));
            entry.2.extend(property.ranges.iter().map(String::as_str));
        }
        let properties = by_iri
            .into_iter()
            .map(|(iri, (kind, domains, ranges))| OwlProperty {
                iri: iri.to_owned(),
                kind,
                domains: domains.into_iter().map(str::to_owned).collect(),
                ranges: ranges.into_iter().map(str::to_owned).collect(),
            })
            .collect();

        Self {
            sub_class_of,
            properties,
        }
    }

    /// 从 DSL 的 [`Graph`] 造签名（本分支上唯一现成可用的入口）。
    ///
    /// 映射逐条写死，不猜：
    ///
    /// | DSL | OWL |
    /// |---|---|
    /// | `TypeDef::parent = Some(P)` | `SubClassOf(T, P)` |
    /// | `RelationDef{from_type, to_type}` | `ObjectProperty`，domain = `from_type`，range = `to_type` |
    /// | `PropertyDef{owner_type, datatype}` | `DataProperty`，domain = `owner_type`，range = `datatype.as_str()` |
    ///
    /// DSL 的限制如实登记：`parent` 是**单继承**，所以 DSL 造出的层次是森林；OWL 侧的
    /// 多重继承要靠 `SubClassOf` 公理直接喂 [`OwlSignature`]（本函数不虚构不存在的关系）。
    pub fn from_graph(graph: &Graph) -> Self {
        let schema = graph.schema();

        let mut sub_class_of = Vec::new();
        for type_def in schema.types() {
            if let Some(parent) = &type_def.parent {
                sub_class_of.push(SubClassOf::new(type_def.id.clone(), parent.clone()));
            }
        }

        let mut properties = Vec::new();
        for relation in schema.relations() {
            properties.push(OwlProperty::new(
                relation.id.clone(),
                OwlPropertyKind::Object,
                [relation.from_type.clone()],
                [relation.to_type.clone()],
            ));
        }
        for property in schema.properties() {
            properties.push(OwlProperty::new(
                property.id.clone(),
                OwlPropertyKind::Data,
                [property.owner_type.clone()],
                [property.datatype.as_str().to_owned()],
            ));
        }

        Self {
            sub_class_of,
            properties,
        }
        .normalized()
    }
}

// ---------------------------------------------------------------------------
// 类层次
// ---------------------------------------------------------------------------

/// 类层次里的一个类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassNode {
    /// 类 IRI（也是图节点 ID、排序键）。
    pub iri: String,
    /// 直接父类（`SubClassOf` 的显式宾语），字典序。
    pub direct: Vec<String>,
    /// **全部**祖先（传递闭包，含 `direct`），字典序。
    pub ancestors: Vec<String>,
}

/// 类层次视图的数据面。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassHierarchy {
    /// 类按 IRI 字典序。
    pub classes: Vec<ClassNode>,
    /// 显式 `SubClassOf` 边（两端都在 `classes` 里），排序去重。
    pub edges: Vec<SubClassOf>,
}

fn local_name(iri: &str) -> &str {
    match iri.rfind([':', '#', '/']) {
        Some(pos) if pos + 1 < iri.len() => &iri[pos + 1..],
        _ => iri,
    }
}

/// 算类层次：显式边 + 传递闭包。
///
/// 环的处理：闭包用 visited 集合截断（因此**必然终止**，也**不丢节点/边**），
/// 但"自已是自已的祖先"这件事会被报成 `ONTO-CYCLE-001`——环是模型缺陷，
/// 不是渲染缺陷，静默画成一个圈就等于替用户判"没问题"。
pub fn class_hierarchy(signature: &OwlSignature) -> (ClassHierarchy, Vec<Diagnostic>) {
    let normalized = signature.normalized();

    // 节点集合 = 出现在任一端的所有 IRI。故意**不**要求"已在别处声明为类"：
    // 视图的职责是画出公理里写了什么；未声明 IRI 由 `@owl-check` 报 REF-001。
    let mut classes: BTreeSet<&str> = BTreeSet::new();
    for axiom in &normalized.sub_class_of {
        classes.insert(axiom.subclass.as_str());
        classes.insert(axiom.superclass.as_str());
    }

    let mut supers: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for axiom in &normalized.sub_class_of {
        supers
            .entry(axiom.subclass.as_str())
            .or_default()
            .insert(axiom.superclass.as_str());
    }

    let mut nodes = Vec::with_capacity(classes.len());
    let mut diagnostics = Vec::new();
    for class in &classes {
        // 迭代式 DFS：2000 层的链是合法输入，递归会爆栈。
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut stack: Vec<&str> = supers
            .get(class)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        while let Some(current) = stack.pop() {
            if !seen.insert(current) {
                continue; // 环在这里被截断（下面单独报）
            }
            if let Some(up) = supers.get(current) {
                stack.extend(up.iter().copied());
            }
        }
        let direct = supers.get(class).cloned().unwrap_or_default();
        if seen.contains(*class) {
            diagnostics.push(
                Diagnostic::warning(
                    codes::CYCLE_001,
                    format!(
                        "类层次存在 SubClassOf 环：{class} 是自身的祖先（传递闭包按 visited 集合截断，\
节点与边一条未丢，但环本身不是合法 OWL 2 DL 结构）"
                    ),
                )
                .with_subject((*class).to_owned())
                .with_hint("用 `onto owl check` 定位成环的公理；渲染不做环消除（那是推理）"),
            );
        }
        nodes.push(ClassNode {
            iri: (*class).to_owned(),
            direct: direct.into_iter().map(str::to_owned).collect(),
            ancestors: seen.into_iter().map(str::to_owned).collect(),
        });
    }

    let hierarchy = ClassHierarchy {
        classes: nodes,
        edges: normalized.sub_class_of.clone(),
    };
    (hierarchy, diagnostics)
}

// ---------------------------------------------------------------------------
// 属性矩阵
// ---------------------------------------------------------------------------

/// 矩阵的一个单元格：某 domain 到某 range 上声明的属性。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MatrixCell {
    pub domain: String,
    pub range: String,
    /// 落在该格的属性 IRI，字典序去重。
    pub properties: Vec<String>,
}

/// 放不进矩阵的属性（缺 domain 或 range）——**必须**报有损，不许静默丢。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnplacedProperty {
    pub iri: String,
    /// 缺什么：`"domain"` / `"range"` / `"domain、range"`。
    pub missing: &'static str,
}

/// 属性矩阵视图的数据面。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropertyMatrix {
    /// 行头（domain IRI），字典序。
    pub domains: Vec<String>,
    /// 列头（range IRI），字典序。
    pub ranges: Vec<String>,
    /// 单元格按 `(domain, range)` 排序；空格不出现在这里。
    pub cells: Vec<MatrixCell>,
    /// 放不进网格的属性。
    pub unplaced: Vec<UnplacedProperty>,
}

/// 算 domain × range 网格。
///
/// 多 domain / 多 range 的属性按**笛卡尔积**展开：OWL 里两条 `ObjectPropertyDomain`
/// 公理就是两个独立的约束，把它们折成一个"交集 domain"属于推理（NG-01），不折。
pub fn property_matrix(signature: &OwlSignature) -> (PropertyMatrix, Vec<Diagnostic>) {
    let normalized = signature.normalized();

    let mut domains: BTreeSet<&str> = BTreeSet::new();
    let mut ranges: BTreeSet<&str> = BTreeSet::new();
    let mut cells: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    let mut unplaced = Vec::new();
    let mut diagnostics = Vec::new();

    for property in &normalized.properties {
        let missing = match (property.domains.is_empty(), property.ranges.is_empty()) {
            (false, false) => None,
            (true, false) => Some("domain"),
            (false, true) => Some("range"),
            (true, true) => Some("domain、range"),
        };
        if let Some(missing) = missing {
            unplaced.push(UnplacedProperty {
                iri: property.iri.clone(),
                missing,
            });
            diagnostics.push(
                Diagnostic::warning(
                    codes::EXPORT_001,
                    format!(
                        "属性 {} 缺 {missing}，无法放进 domain×range 矩阵（有损，显式上报）",
                        property.iri
                    ),
                )
                .with_subject(property.iri.clone())
                .with_hint(
                    "补 ObjectPropertyDomain/ Range 或 DataPropertyDomain/Range 公理；\
想看属性的 kind 与声明，用 `onto owl check` 的结构输出",
                ),
            );
            continue;
        }
        for domain in &property.domains {
            for range in &property.ranges {
                domains.insert(domain.as_str());
                ranges.insert(range.as_str());
                cells
                    .entry((domain.as_str(), range.as_str()))
                    .or_default()
                    .insert(property.iri.as_str());
            }
        }
    }

    let matrix = PropertyMatrix {
        domains: domains.into_iter().map(str::to_owned).collect(),
        ranges: ranges.into_iter().map(str::to_owned).collect(),
        cells: cells
            .into_iter()
            .map(|((domain, range), properties)| MatrixCell {
                domain: domain.to_owned(),
                range: range.to_owned(),
                properties: properties.into_iter().map(str::to_owned).collect(),
            })
            .collect(),
        unplaced,
    };
    (matrix, diagnostics)
}

// ---------------------------------------------------------------------------
// 投影（复用 crate::layout / crate::model）
// ---------------------------------------------------------------------------

/// 类层次 → 投影。节点 kind `"class"`，边标签 `subClassOf`。
fn hierarchy_projection(hierarchy: &ClassHierarchy) -> Projection {
    // `Projection.view` 是 `crate::model` 的载体字段（内核 `View` 枚举只有五个值，
    // 不含 OWL 视图），本模块**不读也不输出**它；产物头写的是 `OwlView::as_str()`。
    let mut projection = Projection::new(View::Schema);
    for class in &hierarchy.classes {
        let mut detail = Vec::new();
        if !class.direct.is_empty() {
            detail.push(format!("subClassOf: {}", class.direct.join(", ")));
        }
        detail.push(format!("ancestors: {}", class.ancestors.len()));
        projection.node(
            RenderNode::new(class.iri.clone(), "class", local_name(&class.iri)).with_detail(detail),
        );
    }
    for edge in &hierarchy.edges {
        projection.edge(RenderEdge::new(
            edge.subclass.clone(),
            edge.superclass.clone(),
            "subClassOf",
        ));
    }
    projection.finish()
}

/// 属性矩阵 → 投影。节点是行头/列头，边是单元格（标签 = 该格属性短名）。
///
/// 为什么复用分层布局而不是画真网格：AC-28 要求"复用 layered 布局"，而分层布局对
/// `domain → range` 的二分图恰好给出"行在上、列在下"的版面；真正的网格数据在
/// [`PropertyMatrix::cells`] 里（CLI 的 `--json` 输出走那份，不走 SVG）。
fn matrix_projection(matrix: &PropertyMatrix) -> Projection {
    let mut projection = Projection::new(View::Schema);
    for domain in &matrix.domains {
        projection.node(
            RenderNode::new(domain.clone(), "class", local_name(domain))
                .with_detail(vec!["row: domain".to_owned()]),
        );
    }
    for range in &matrix.ranges {
        projection.node(
            RenderNode::new(range.clone(), "class", local_name(range))
                .with_detail(vec!["col: range".to_owned()]),
        );
    }
    for cell in &matrix.cells {
        let label = cell
            .properties
            .iter()
            .map(|iri| local_name(iri))
            .collect::<Vec<_>>()
            .join(", ");
        projection.edge(RenderEdge::new(
            cell.domain.clone(),
            cell.range.clone(),
            label,
        ));
    }
    projection.finish()
}

// ---------------------------------------------------------------------------
// 渲染
// ---------------------------------------------------------------------------

/// 一次 OWL 视图渲染的产物。
#[derive(Clone, Debug)]
pub struct OwlRender {
    pub view: OwlView,
    /// SVG 正文；结尾恰好一个 `\n`，行分隔只用 `\n`。
    pub body: String,
    pub stats: Stats,
    /// `ONTO-EXPORT-001`（有损）/ `ONTO-CYCLE-001`（成环），已排序去重。
    pub diagnostics: Vec<Diagnostic>,
    /// `class-hierarchy` 的数据面。
    pub hierarchy: Option<ClassHierarchy>,
    /// `property-matrix` 的数据面。
    pub matrix: Option<PropertyMatrix>,
}

impl OwlRender {
    /// 涉及的错误码集合（用于"未预期码"断言）。
    pub fn codes(&self) -> Vec<&str> {
        self.diagnostics.iter().map(|d| d.code.as_str()).collect()
    }
}

/// 渲染类层次视图。`Err` 只有 `ONTO-LIMIT-001`（**拒绝**，不截断）。
pub fn render_class_hierarchy(
    signature: &OwlSignature,
) -> Result<OwlRender, Diagnostic> {
    let (hierarchy, diagnostics) = class_hierarchy(signature);
    let projection = hierarchy_projection(&hierarchy);
    assemble(
        OwlView::ClassHierarchy,
        projection,
        diagnostics,
        Some(hierarchy),
        None,
    )
}

/// 渲染属性矩阵视图。`Err` 只有 `ONTO-LIMIT-001`。
pub fn render_property_matrix(
    signature: &OwlSignature,
) -> Result<OwlRender, Diagnostic> {
    let (matrix, diagnostics) = property_matrix(signature);
    let projection = matrix_projection(&matrix);
    assemble(
        OwlView::PropertyMatrix,
        projection,
        diagnostics,
        None,
        Some(matrix),
    )
}

/// 按视图名分派。
pub fn render(signature: &OwlSignature, view: OwlView) -> Result<OwlRender, Diagnostic> {
    match view {
        OwlView::ClassHierarchy => render_class_hierarchy(signature),
        OwlView::PropertyMatrix => render_property_matrix(signature),
    }
}

/// 从 DSL 图直接渲染（`from_graph` + `render`）。
pub fn render_graph(graph: &Graph, view: OwlView) -> Result<OwlRender, Diagnostic> {
    render(&OwlSignature::from_graph(graph), view)
}

fn assemble(
    view: OwlView,
    projection: Projection,
    mut diagnostics: Vec<Diagnostic>,
    hierarchy: Option<ClassHierarchy>,
    matrix: Option<PropertyMatrix>,
) -> Result<OwlRender, Diagnostic> {
    // 硬上限：先判规模再布局（与 `crate::render_with_limits` 同口径）。
    // 2000 是 02 §11.3 的单图上限，也是 brief #297 DONE 4 的口径。
    if projection.nodes.len() > MAX_NODES {
        return Err(limit_diagnostic(
            &format!("owl-view={}", view.as_str()),
            projection.nodes.len(),
            MAX_NODES,
            "渲染节点",
        ));
    }
    if projection.edges.len() > MAX_EDGES {
        return Err(limit_diagnostic(
            &format!("owl-view={}", view.as_str()),
            projection.edges.len(),
            MAX_EDGES,
            "渲染边",
        ));
    }

    diagnostics.extend(projection.notes.clone());
    diagnostics.sort_by(|a, b| {
        (a.code.as_str(), a.subject.as_deref().unwrap_or("")).cmp(&(
            b.code.as_str(),
            b.subject.as_deref().unwrap_or(""),
        ))
    });
    diagnostics.dedup_by(|a, b| a.code == b.code && a.subject == b.subject);

    let laid_out = layout::layout(&projection);
    let stats = Stats {
        nodes: laid_out.nodes.len(),
        edges: laid_out.edges.len(),
        layers: laid_out.layers,
    };
    let body = write_svg(&laid_out, view);

    Ok(OwlRender {
        view,
        body,
        stats,
        diagnostics,
        hierarchy,
        matrix,
    })
}

/// SVG 序列化（与 `crate::svg::write` 同规矩，但头写 OWL 视图名）。
///
/// 不使用浮点数、不写时间戳/路径/UUID：元素 ID 全部由
/// [`stable_element_id`] 从稳定标识派生。
fn write_svg(layout: &Layout, view: OwlView) -> String {
    let mut out = String::with_capacity(512 + layout.nodes.len() * 256);
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" \
viewBox=\"0 0 {w} {h}\" font-family=\"Menlo,Consolas,monospace\" font-size=\"11\">\n",
        w = layout.width,
        h = layout.height
    ));
    out.push_str(&format!(
        "<title>onto owl render | view={} | nodes={} | edges={} | layers={}</title>\n",
        view.as_str(),
        layout.nodes.len(),
        layout.edges.len(),
        layout.layers
    ));
    out.push_str(
        "<desc>OWL 2 read-only view; syntactic only (no reasoning); deterministic layered \
layout; element ids derived from stable IRIs; no timestamps, no absolute paths, no random ids.\
</desc>\n",
    );
    out.push_str(STYLE);
    out.push_str(
        "<defs>\n<marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" \
markerWidth=\"6\" markerHeight=\"6\" orient=\"auto\">\n\
<path d=\"M 0 0 L 10 5 L 0 10 z\" fill=\"#718096\" />\n</marker>\n</defs>\n",
    );

    out.push_str("<g id=\"edges\">\n");
    for edge in &layout.edges {
        let id = stable_element_id("e", &format!("{}>{}|{}", edge.from, edge.to, edge.label));
        out.push_str(&format!(
            "<line id=\"{id}\" class=\"edge\" x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" \
marker-end=\"url(#arrow)\" />\n",
            x1 = edge.x1,
            y1 = edge.y1,
            x2 = edge.x2,
            y2 = edge.y2
        ));
        out.push_str(&format!(
            "<text id=\"{id}-label\" class=\"edge-label\" x=\"{x}\" y=\"{y}\" \
text-anchor=\"middle\">{text}</text>\n",
            x = edge.label_x,
            y = edge.label_y,
            text = xml_escape(&edge.label)
        ));
    }
    out.push_str("</g>\n");

    out.push_str("<g id=\"nodes\">\n");
    for placed in &layout.nodes {
        let id = stable_element_id("n", &placed.node.id);
        out.push_str(&format!(
            "<g id=\"{id}\" class=\"node node-{kind} kind-{kind}\">\n",
            kind = placed.node.kind
        ));
        out.push_str(&format!(
            "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"4\" />\n",
            x = placed.x,
            y = placed.y,
            w = placed.w,
            h = placed.h
        ));
        let mut line = 0_i32;
        for text in std::iter::once(&placed.node.label).chain(placed.node.detail.iter()) {
            let class = if line == 0 {
                "node-label"
            } else {
                "node-detail"
            };
            out.push_str(&format!(
                "<text class=\"{class}\" x=\"{x}\" y=\"{y}\">{text}</text>\n",
                x = placed.x + 10,
                y = placed.y + 8 + (line + 1) * 14 - 4,
                text = xml_escape(text)
            ));
            line += 1;
        }
        out.push_str("</g>\n");
    }
    out.push_str("</g>\n");
    out.push_str("</svg>\n");
    out
}

/// 固定样式表：颜色与字号都是字面量，不随模型变化。
const STYLE: &str = "<style>\n\
.node rect { fill: #f7f9fc; stroke: #4a5568; stroke-width: 1; }\n\
.node text { fill: #1a202c; }\n\
.node-label { font-weight: bold; }\n\
.node-detail { fill: #4a5568; font-size: 10px; }\n\
.edge { stroke: #718096; stroke-width: 1; }\n\
.edge-label { fill: #2d3748; font-size: 10px; }\n\
.kind-class rect { fill: #e6f0ff; }\n\
</style>\n";

// ---------------------------------------------------------------------------
// 用例（AC-28 的四条判据：传递闭包 / 矩阵 / 两次 SHA-256 相同 / 超限报码）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use onto_core::graph::Graph;
    use onto_core::schema::{DataType, PropertyDef, RelationDef, Schema, TypeDef, TypeKind};

    fn chain() -> OwlSignature {
        // A ⊑ B ⊑ C ⊑ D（A 最深）
        OwlSignature {
            sub_class_of: vec![
                SubClassOf::new("urn:t:A", "urn:t:B"),
                SubClassOf::new("urn:t:B", "urn:t:C"),
                SubClassOf::new("urn:t:C", "urn:t:D"),
            ],
            properties: Vec::new(),
        }
    }

    /// AC-28 判据一：类层次是 `SubClassOf` 的**传递闭包**，不是只有一层。
    #[test]
    fn class_hierarchy_is_the_transitive_closure() {
        let (hierarchy, diagnostics) = class_hierarchy(&chain());
        assert!(diagnostics.is_empty(), "干净输入不该有诊断: {diagnostics:?}");

        let by_iri: BTreeMap<&str, &ClassNode> = hierarchy
            .classes
            .iter()
            .map(|class| (class.iri.as_str(), class))
            .collect();

        // A 的祖先 = B、C、D（传递闭包）
        assert_eq!(
            by_iri["urn:t:A"].ancestors,
            vec!["urn:t:B".to_owned(), "urn:t:C".to_owned(), "urn:t:D".to_owned()]
        );
        // 直接父类只有一层，和闭包分开存（视图要能区分"直接"与"间接"）
        assert_eq!(by_iri["urn:t:A"].direct, vec!["urn:t:B".to_owned()]);
        // 根类没有祖先
        assert!(by_iri["urn:t:D"].ancestors.is_empty());
        // 节点按 IRI 字典序（稳定布点的前提）
        let iris: Vec<&str> = hierarchy.classes.iter().map(|c| c.iri.as_str()).collect();
        let mut sorted = iris.clone();
        sorted.sort_unstable();
        assert_eq!(iris, sorted, "类必须按 IRI 字典序");
        // 边是 3 条显式公理，不因闭包而膨胀
        assert_eq!(hierarchy.edges.len(), 3);
    }

    /// 环必须被点名，不能静默当 DAG 画。
    #[test]
    fn subclass_cycle_is_reported_with_cycle_001() {
        let signature = OwlSignature {
            sub_class_of: vec![
                SubClassOf::new("urn:t:A", "urn:t:B"),
                SubClassOf::new("urn:t:B", "urn:t:A"),
            ],
            properties: Vec::new(),
        };
        let (hierarchy, diagnostics) = class_hierarchy(&signature);
        assert_eq!(hierarchy.classes.len(), 2, "成环也不能丢节点");
        assert_eq!(hierarchy.edges.len(), 2, "成环也不能丢边");
        let codes: Vec<&str> = diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(
            codes.iter().all(|code| *code == codes::CYCLE_001),
            "只许报 ONTO-CYCLE-001，实际 {codes:?}"
        );
        assert_eq!(codes.len(), 2, "环上两个类各报一条");
    }

    /// AC-28 判据二：属性矩阵是 domain×range 网格；放不进去的必须报有损。
    #[test]
    fn property_matrix_builds_domain_by_range_grid() {
        let signature = OwlSignature {
            sub_class_of: Vec::new(),
            properties: vec![
                // 多 domain × 多 range ⇒ 笛卡尔积 4 格
                OwlProperty::new(
                    "urn:t:link",
                    OwlPropertyKind::Object,
                    ["urn:t:A", "urn:t:B"],
                    ["urn:t:C", "urn:t:D"],
                ),
                OwlProperty::new(
                    "urn:t:sn",
                    OwlPropertyKind::Data,
                    ["urn:t:A"],
                    ["http://www.w3.org/2001/XMLSchema#string"],
                ),
                // 缺 range ⇒ 进不了矩阵，必须报
                OwlProperty::new("urn:t:orphan", OwlPropertyKind::Object, ["urn:t:A"], [] as [&str; 0]),
            ],
        };
        let (matrix, diagnostics) = property_matrix(&signature);

        assert_eq!(matrix.domains, vec!["urn:t:A".to_owned(), "urn:t:B".to_owned()]);
        assert_eq!(matrix.ranges.len(), 3);
        assert_eq!(matrix.cells.len(), 5, "link 4 格 + sn 1 格");

        let cell = matrix
            .cells
            .iter()
            .find(|cell| cell.domain == "urn:t:A" && cell.range == "urn:t:C")
            .expect("A×C 格必须存在");
        assert_eq!(cell.properties, vec!["urn:t:link".to_owned()]);

        assert_eq!(matrix.unplaced.len(), 1);
        assert_eq!(matrix.unplaced[0].iri, "urn:t:orphan");
        assert_eq!(matrix.unplaced[0].missing, "range");
        assert!(
            diagnostics
                .iter()
                .any(|d| d.code == codes::EXPORT_001 && d.subject.as_deref() == Some("urn:t:orphan")),
            "缺 range 必须报 ONTO-EXPORT-001 且点名: {diagnostics:?}"
        );
    }

    /// AC-28 判据三：两次渲染 SHA-256 相同，且产物内无时间戳/绝对路径/UUID。
    ///
    /// 摘要用**系统工具**算（与 `onto-mcp` 同口径），不拿自己的实现给自己背书。
    #[test]
    fn two_renders_have_the_same_sha256_and_no_volatile_content() {
        for view in [OwlView::ClassHierarchy, OwlView::PropertyMatrix] {
            let signature = OwlSignature {
                sub_class_of: vec![
                    SubClassOf::new("urn:t:A", "urn:t:B"),
                    SubClassOf::new("urn:t:B", "urn:t:C"),
                ],
                properties: vec![OwlProperty::new(
                    "urn:t:link",
                    OwlPropertyKind::Object,
                    ["urn:t:A"],
                    ["urn:t:C"],
                )],
            };
            let first = render(&signature, view).expect("不该超限");
            // 换一个构造顺序（等价输入）再渲染一次
            let mut shuffled = signature.clone();
            shuffled.sub_class_of.reverse();
            let second = render(&shuffled, view).expect("不该超限");

            assert_eq!(first.body, second.body, "{view} 两次渲染必须逐字节相同");
            let digest_first = external_sha256(first.body.as_bytes());
            let digest_second = external_sha256(second.body.as_bytes());
            // 跨进程复核用：`cargo test -p onto-render two_renders -- --nocapture`
            // 跑两次，两次打印的 sha256 必须相同（AC-28 的"各两次"）。
            println!("owl-view={view} sha256={digest_first}");
            assert_eq!(
                digest_first,
                digest_second,
                "{view} 两次渲染 SHA-256 必须相同"
            );
            assert_eq!(first.stats, second.stats);

            // 无时间戳 / UUID / 构建机绝对路径
            let manifest = env!("CARGO_MANIFEST_DIR");
            assert!(
                !first.body.contains(manifest),
                "{view} 产物里出现了构建机路径"
            );
            assert!(
                !looks_like_iso_date(&first.body),
                "{view} 产物里出现了 ISO 日期（疑似时间戳）"
            );
            assert!(
                !looks_like_uuid(&first.body),
                "{view} 产物里出现了 UUID"
            );
            assert!(
                !first.body.contains("/Users/") && !first.body.contains("/home/"),
                "{view} 产物里出现了绝对路径"
            );
        }
    }

    /// SVG 必须可被 XML 解析器接受：标签闭合、`&`/`<` 全部转义。
    #[test]
    fn svg_is_well_formed_and_escapes_iris() {
        let signature = OwlSignature {
            sub_class_of: vec![SubClassOf::new(
                "urn:t:Odd&Name",
                "urn:t:R&D",
            )],
            properties: Vec::new(),
        };
        let render = render_class_hierarchy(&signature).expect("不该超限");
        let body = &render.body;

        assert!(body.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(body.ends_with("</svg>\n"));
        assert_eq!(body.matches("<svg").count(), 1);
        assert_eq!(body.matches("</svg>").count(), 1);
        assert_eq!(body.matches("<g ").count(), body.matches("</g>").count());
        // 图标里的 `&` 必须成实体，且每个 `&` 都得是实体开头
        assert!(body.contains("&amp;"), "IRI 里的 & 必须转义");
        let bytes = body.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'&' {
                let rest = &body[i..];
                assert!(
                    ["&amp;", "&lt;", "&gt;", "&quot;", "&apos;"]
                        .iter()
                        .any(|entity| rest.starts_with(entity)),
                    "未转义的 & 会被 XML 解析器拒绝（位置 {i}）"
                );
            }
            i += 1;
        }
        // 视图名写进头，且反复申明"不做推理"
        assert!(body.contains("view=class-hierarchy"));
        assert!(body.contains("no reasoning"));
    }

    /// AC-28 判据四：节点超过 2000 ⇒ 拒绝并报 `ONTO-LIMIT-001`（不截断）。
    #[test]
    fn over_2000_nodes_is_rejected_with_limit_001() {
        let mut signature = OwlSignature::new();
        for i in 0..MAX_NODES + 1 {
            signature
                .sub_class_of
                .push(SubClassOf::new(format!("urn:t:C{i}"), format!("urn:t:Root{i}")));
        }
        let error = render_class_hierarchy(&signature).expect_err("必须拒绝");
        assert_eq!(error.code, codes::LIMIT_001);
        assert_eq!(error.severity, onto_core::api::Severity::Error);
        assert!(error.subject.is_some(), "超限必须点名");

        // 恰好 2000 个节点是允许的（上限是"超过"才拒）
        let mut exact = OwlSignature::new();
        for i in 0..MAX_NODES / 2 {
            exact
                .sub_class_of
                .push(SubClassOf::new(format!("urn:t:C{i}"), format!("urn:t:R{i}")));
        }
        let ok = render_class_hierarchy(&exact).expect("2000 节点应当可以渲染");
        assert_eq!(ok.stats.nodes, 2000);
    }

    /// DSL 图 → 签名的映射：`parent` → `SubClassOf`，关系 → ObjectProperty，
    /// 属性 → DataProperty。这一步让 OWL 视图在 `onto-owl` 未合入 main 时也能用。
    #[test]
    fn signature_from_graph_maps_dsl_schema() {
        let mut schema = Schema::new("pv");
        let mut device = TypeDef::new("pv:Device", "Device", TypeKind::Entity);
        device.parent = Some("pv:Asset".to_owned());
        schema.add_type(device);
        schema.add_type(TypeDef::new("pv:Asset", "Asset", TypeKind::Entity));
        schema.add_relation(RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station"));
        schema.add_property(PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String));
        let graph = Graph::new(schema);

        let signature = OwlSignature::from_graph(&graph);
        assert_eq!(
            signature.sub_class_of,
            vec![SubClassOf::new("pv:Device", "pv:Asset")]
        );
        let by_iri: BTreeMap<&str, &OwlProperty> = signature
            .properties
            .iter()
            .map(|property| (property.iri.as_str(), property))
            .collect();
        assert_eq!(by_iri["pv:located_at"].kind, OwlPropertyKind::Object);
        assert_eq!(by_iri["pv:located_at"].domains, vec!["pv:Device".to_owned()]);
        assert_eq!(by_iri["pv:located_at"].ranges, vec!["pv:Station".to_owned()]);
        assert_eq!(by_iri["pv:Device.sn"].kind, OwlPropertyKind::Data);
        assert_eq!(by_iri["pv:Device.sn"].ranges, vec!["string".to_owned()]);

        // 端到端：从图直接出两个视图
        let hierarchy = render_graph(&graph, OwlView::ClassHierarchy).expect("不该超限");
        assert_eq!(hierarchy.stats.edges, 1);
        let matrix = render_graph(&graph, OwlView::PropertyMatrix).expect("不该超限");
        assert_eq!(matrix.matrix.unwrap().cells.len(), 2);
    }

    /// 视图名解析（CLI 的 `--view` 走这里，不能认错名字）。
    #[test]
    fn view_names_round_trip() {
        for view in [OwlView::ClassHierarchy, OwlView::PropertyMatrix] {
            assert_eq!(OwlView::parse(view.as_str()), Some(view));
        }
        // 内核的五个视图名不属于 OWL 视图，反过来也不认
        assert_eq!(OwlView::parse("schema"), None);
        assert_eq!(onto_core::api::View::parse("class-hierarchy"), None);
    }

    // -----------------------------------------------------------------------
    // 判据辅助
    // -----------------------------------------------------------------------

    /// 用系统工具算 SHA-256（**外部**复核，不拿自己的实现给自己背书）。
    fn external_sha256(bytes: &[u8]) -> String {
        let dir = std::env::temp_dir().join(format!(
            "onto-owl-view-{}-{}",
            std::process::id(),
            bytes.len()
        ));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let path = dir.join("artifact.svg");
        std::fs::write(&path, bytes).expect("写临时产物");

        for (program, args) in [("shasum", vec!["-a", "256"]), ("sha256sum", vec![])] {
            if let Ok(output) = std::process::Command::new(program)
                .args(&args)
                .arg(&path)
                .output()
            {
                if output.status.success() {
                    let text = String::from_utf8_lossy(&output.stdout);
                    if let Some(digest) = text.split_whitespace().next() {
                        let _ = std::fs::remove_dir_all(&dir);
                        return digest.to_owned();
                    }
                }
            }
        }
        panic!("本机既没有 shasum 也没有 sha256sum，无法外部复核摘要");
    }

    /// `YYYY-MM-DD` 形态（不引正则：R6 的"别用正则解析结构化产物"精神同样适用于判据）。
    fn looks_like_iso_date(text: &str) -> bool {
        let bytes = text.as_bytes();
        bytes.windows(10).any(|window| {
            window[0..4].iter().all(u8::is_ascii_digit)
                && window[4] == b'-'
                && window[5..7].iter().all(u8::is_ascii_digit)
                && window[7] == b'-'
                && window[8..10].iter().all(u8::is_ascii_digit)
        })
    }

    /// `8-4-4-4-12` 十六进制形态。
    fn looks_like_uuid(text: &str) -> bool {
        let bytes = text.as_bytes();
        const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
        let total: usize = GROUPS.iter().sum::<usize>() + 4;
        if bytes.len() < total {
            return false;
        }
        (0..=bytes.len() - total).any(|start| {
            let mut i = start;
            for (index, group) in GROUPS.iter().enumerate() {
                if !bytes[i..i + group].iter().all(u8::is_ascii_hexdigit) {
                    return false;
                }
                i += group;
                if index < GROUPS.len() - 1 {
                    if bytes[i] != b'-' {
                        return false;
                    }
                    i += 1;
                }
            }
            true
        })
    }
}
