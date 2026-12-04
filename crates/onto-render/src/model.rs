//! 渲染中间模型：视图投影（[`Projection`]）、规模上限（[`Limits`]）与产物（[`Render`]）。
//!
//! 确定性契约（02-设计.md §11.1、04 AC-09/AC-17）在类型层面就成立：
//!
//! 1. **投影只由 `Graph` 与 `View` 决定**：不读时钟、不取随机数、不读环境变量、
//!    不读输入文件的绝对路径（节点 `id` 用的是模型里的稳定标识）。
//! 2. **只有整数几何**：[`crate::layout`] 产出 `i32` 坐标，产物里不存在浮点数，
//!    因此"浮点格式固定"由类型保证，而不是靠格式化约定。
//! 3. **顺序全由稳定标识决定**：`Projection` 在 `finish()` 里按 `(kind, id)` /
//!    `(from, to, label)` 排序并去重，`layout` 内部再排一次（幂等）。
//! 4. **丢弃必报**：视图装不下的内容（明细行超上限、边端点未声明、约束目标定位不了）
//!    一律落进 [`Projection::notes`]，由入口转成诊断（`ONTO-EXPORT-001`）。
//!    硬上限（2000 节点 / 5000 边）不是截断而是拒绝：返回 `ONTO-LIMIT-001`。

use onto_core::api::{codes, Diagnostic, Severity};

/// 视图枚举由内核定义（02 §11.2 的五个取值）；本 crate 只消费，不复制。
pub use onto_core::api::View;

/// 单图默认节点上限（02 §11.3）。
pub const MAX_NODES: usize = 2000;
/// 单图默认边上限（02 §11.3）。
pub const MAX_EDGES: usize = 5000;
/// 单个节点默认明细行上限；超出部分截断并报 `ONTO-EXPORT-001`（R4：不静默丢）。
pub const MAX_DETAIL_LINES: usize = 8;

/// 产物格式：`onto render --out *.svg` 与内嵌文档用的 Mermaid 二选一（02 §10.5）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Format {
    /// 独立评审用 SVG。
    Svg,
    /// 文档内嵌用的 Mermaid flowchart。
    Mermaid,
}

impl Format {
    /// 取值文本（与构建期一致，用于产物头部标记）。
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Svg => "svg",
            Format::Mermaid => "mermaid",
        }
    }

    /// 解析格式名；未知（含 `export --format mermaid` 之外的值）返回 `None`，
    /// 由入口层报用法错误。
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "svg" => Some(Format::Svg),
            "mermaid" => Some(Format::Mermaid),
            _ => None,
        }
    }
}

/// 规模上限。可整体替换，用于性能场景与"超限必须拒绝"的用例。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_nodes: usize,
    pub max_edges: usize,
    pub max_detail_lines: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_nodes: MAX_NODES,
            max_edges: MAX_EDGES,
            max_detail_lines: MAX_DETAIL_LINES,
        }
    }
}

impl Limits {
    /// 显式给三个上限。
    pub fn new(max_nodes: usize, max_edges: usize, max_detail_lines: usize) -> Self {
        Self {
            max_nodes,
            max_edges,
            max_detail_lines,
        }
    }
}

/// 投影出的一个图节点。
///
/// `id` 是**稳定标识**：来自模型的实体/类型标识，或由模型字段派生
/// （`evidence:<ref>`、`source:<uri>`、`status:<type>/<status>`），不使用自增序号。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderNode {
    pub id: String,
    /// 节点类别；用于排序、CSS 类与 Mermaid `class` 行。
    pub kind: &'static str,
    pub label: String,
    /// 明细行，按写入顺序（写入前已排好序）。
    pub detail: Vec<String>,
}

impl RenderNode {
    pub fn new(id: impl Into<String>, kind: &'static str, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind,
            label: label.into(),
            detail: Vec::new(),
        }
    }

    pub fn with_detail<I, S>(mut self, lines: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.detail = lines.into_iter().map(Into::into).collect();
        self
    }
}

/// 投影出的一条边。两端都是 [`RenderNode::id`]。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RenderEdge {
    pub from: String,
    pub to: String,
    pub label: String,
}

impl RenderEdge {
    pub fn new(from: impl Into<String>, to: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            label: label.into(),
        }
    }
}

/// 一个视图的投影结果：节点 + 边 + **有损记录**。
#[derive(Clone, Debug)]
pub struct Projection {
    pub view: View,
    pub nodes: Vec<RenderNode>,
    pub edges: Vec<RenderEdge>,
    /// 已投影节点的 id 集合：加边时判"端点存在吗"必须 O(log n)，
    /// 否则 2000 节点 × 5000 边 退化成线性扫，渲染时间就不再只由模型规模决定。
    ids: std::collections::BTreeSet<String>,
    /// 视图装不下的内容（丢弃必报，R4）。入口会把它并进 [`Render::diagnostics`]。
    pub notes: Vec<Diagnostic>,
}

impl Projection {
    pub fn new(view: View) -> Self {
        Self {
            view,
            nodes: Vec::new(),
            edges: Vec::new(),
            ids: std::collections::BTreeSet::new(),
            notes: Vec::new(),
        }
    }

    /// 加节点；同 `id` 重复时合并明细（并集、字典序），保留先到的 `kind`/`label`。
    ///
    /// 合并而不是覆盖：`evidence` 视图里同一条证据被多条断言引用是常见形态，
    /// 丢掉后到的引用就等于丢数据。
    pub fn node(&mut self, node: RenderNode) {
        if let Some(existing) = self.nodes.iter_mut().find(|probe| probe.id == node.id) {
            existing.detail.extend(node.detail);
            existing.detail.sort();
            existing.detail.dedup();
            return;
        }
        self.ids.insert(node.id.clone());
        self.nodes.push(node);
    }

    /// 该 id 是否已在投影里。
    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    /// 加边；同 `(from, to, label)` 重复时只留一条（视图内本来就有多对一的合并情形）。
    pub fn edge(&mut self, edge: RenderEdge) {
        self.edges.push(edge);
    }

    /// 记一条"这个视图装不下"的诊断。
    pub fn note(&mut self, diagnostic: Diagnostic) {
        self.notes.push(diagnostic);
    }

    /// 记一条 `ONTO-EXPORT-001`：视图无法表达的构造。级别默认 `warning`。
    pub fn note_loss(&mut self, subject: impl Into<String>, message: impl Into<String>, hint: impl Into<String>) {
        self.note(
            Diagnostic::warning(codes::EXPORT_001, message)
                .with_subject(subject)
                .with_hint(hint),
        );
    }

    /// 排序 + 去重，让产物只由节点/边集合决定，与投影时的遍历顺序无关。
    pub fn finish(mut self) -> Self {
        self.nodes.sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
        self.nodes.dedup_by(|a, b| a.id == b.id);
        self.edges.sort();
        self.edges.dedup();
        self.notes.sort_by(|a, b| {
            (a.code.as_str(), a.subject.as_deref().unwrap_or(""))
                .cmp(&(b.code.as_str(), b.subject.as_deref().unwrap_or("")))
        });
        self
    }
}

/// 产物的规模统计（用于验收"节点/边数量符合预期"，也是 AC-17 的证据面）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub nodes: usize,
    pub edges: usize,
    pub layers: usize,
}

/// 一次渲染的产物。
#[derive(Clone, Debug)]
pub struct Render {
    pub view: View,
    pub format: Format,
    /// 产物正文（SVG 或 Mermaid）；结尾恰好一个 `\n`，行分隔只用 `\n`。
    pub body: String,
    pub stats: Stats,
    /// 有损与截断诊断（`ONTO-EXPORT-001`）。为空 ⇒ 该视图在该格式下无损。
    pub diagnostics: Vec<Diagnostic>,
}

impl Render {
    /// 是否无损：`diagnostics` 为空且没有 warning。
    pub fn is_lossless(&self) -> bool {
        !self.diagnostics.iter().any(|d| d.severity != Severity::Info)
    }

    /// 涉及的错误码集合（用于"未预期码"断言）。
    pub fn codes(&self) -> Vec<&str> {
        self.diagnostics.iter().map(|d| d.code.as_str()).collect()
    }
}

/// `ONTO-LIMIT-001`：**拒绝**渲染而不是截断（02 §11.3「超过时返回 ONTO-LIMIT-001」）。
pub fn limit_diagnostic(subject: &str, actual: usize, limit: usize, unit: &str) -> Diagnostic {
    Diagnostic::error(
        codes::LIMIT_001,
        format!("{unit}数量 {actual} 超过渲染上限 {limit}，拒绝渲染"),
    )
    .with_subject(subject.to_owned())
    .with_hint("先用 --view instance 或查询/diff 筛选出子图再渲染（02 §11.3：v1 不做增量渲染）")
}
