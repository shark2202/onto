//! onto 渲染适配器 crate（`onto-render`）：确定性分层布局、SVG、Mermaid。
//!
//! 依据 02-设计.md §11（渲染）、§10.5（Mermaid/SVG）、03-接口与命令.md §2.2
//! （`render --view`）、04 AC-09/AC-17（两次渲染字节一致）。
//!
//! ## 对外形状
//!
//! 全是**自由函数**，不 `impl onto_core::api::Renderer`（硬规则 R2：trait 签名正被
//! 别人改动时，自由函数不会被连带编译失败）。入口层要接 trait 时自己写一行封装。
//!
//! ```ignore
//! let render = onto_render::render(&graph, View::Schema, Format::Svg)?;
//! std::fs::write("schema.svg", &render.body)?;         // body 已含结尾换行
//! for diagnostic in &render.diagnostics { /* 有损/截断，ONTO-EXPORT-001 */ }
//! ```
//!
//! ## 确定性（AC-09 / AC-17）
//!
//! 四条都做成"结构上不可能不成立"，而不是"跑两次看起来一样"：
//!
//! 1. **不读外部状态**：不读时钟、不取随机数、不读环境变量、不读输入文件的绝对路径。
//! 2. **只有整数几何**：布局坐标是 `i32`，产物里没有浮点数 ⇒ "浮点格式固定"由类型保证。
//! 3. **顺序只由稳定标识决定**：节点 `(kind, id)`、边 `(from, to, label)`、
//!    元素 ID 由 128 位 FNV-1a 派生（不使用自增序号、不使用随机数）。
//! 4. **集合语义**：`Projection::finish()` 排序去重，同一图换一种遍历顺序也产出同样字节。
//!
//! ## 视图边界与有损（R4：丢弃必报诊断）
//!
//! | 视图 | 节点 | 边 | 不表达（且有诊断） | 不表达（无诊断，属视图作用域） |
//! |---|---|---|---|---|
//! | `schema` | 类型、属性、约束 | 关系签名、属性归属、`extends`、约束目标 | 关系端点未声明 ⇒ 关系降级成节点；约束目标定位不了 | 命名空间前缀 |
//! | `instance` | 实体 | 关系实例 | 关系端点不在图里 | 属性值以外的元数据（span 等） |
//! | `evidence` | 断言、断言主体、带证据的实体/关系、证据、来源 | `asserts`/`evidenced_by`/`from`（仅当引用带 `#`）/`resolves_to`（仅当引用等于实体标识） | — | 证据**正文**（模型只有引用，没有正文） |
//! | `state` | 有 `@status` 的实体所属类型、状态值 | `type --status--> 状态` | — | **迁移声明**：v1 语言没有 transition 构造，迁移边恒为 0 |
//! | `impact` | 类型、属性、关系签名、约束 | 依赖边（依赖者 → 被依赖者） | 约束目标定位不了 | 具体变更集（由 `diff` 提供，v1 给全模型影响面） |
//!
//! 另有两条与视图无关的有损：**明细行超上限被截断**（`ONTO-EXPORT-001` warning，带节点
//! 标识与截断计数）、**节点/边总数超硬上限被拒绝**（`ONTO-LIMIT-001` error，不截断）。
//!
//! ## 已知未做（如实）
//!
//! - `instance` 视图没有"指定类型/路径"筛选参数：v1 渲染整个实例子图（子图筛选靠
//!   `query`，见 02 §7）。
//! - `state` 视图没有迁移边：v1 语言只有 `@status` 注解，没有 transition 声明。
//! - 不做交互式布局、不做增量渲染（02 §11.3）。

pub mod escape;
pub mod layout;
pub mod mermaid;
pub mod model;
pub mod project;
pub mod svg;

pub use layout::{layout, Layout, Placed, PlacedEdge};
pub use model::{
    limit_diagnostic, Format, Limits, Projection, Render, RenderEdge, RenderNode, Stats,
    MAX_DETAIL_LINES, MAX_EDGES, MAX_NODES,
};
pub use project::project;

use onto_core::api::{codes, Diagnostic, View};
use onto_core::graph::Graph;

/// 默认上限下渲染一个视图（`onto render --view X --out Y.svg` 的直接实现）。
///
/// `Err` 只有一种情况：`ONTO-LIMIT-001`（规模超限，**拒绝**而不是截断）。
/// 有损与截断走 [`Render::diagnostics`]，不挡渲染。
pub fn render(graph: &Graph, view: View, format: Format) -> Result<Render, Diagnostic> {
    render_with_limits(graph, view, format, Limits::default())
}

/// 带显式上限的渲染（性能场景 / "超限必须拒绝"的用例走这里）。
pub fn render_with_limits(
    graph: &Graph,
    view: View,
    format: Format,
    limits: Limits,
) -> Result<Render, Diagnostic> {
    let mut projection = project(graph, view);

    // 硬上限：先判规模再布局，避免"先画出 50 万节点再发现超限"。
    if projection.nodes.len() > limits.max_nodes {
        return Err(limit_diagnostic(
            &format!("view={}", view.as_str()),
            projection.nodes.len(),
            limits.max_nodes,
            "渲染节点",
        ));
    }
    if projection.edges.len() > limits.max_edges {
        return Err(limit_diagnostic(
            &format!("view={}", view.as_str()),
            projection.edges.len(),
            limits.max_edges,
            "渲染边",
        ));
    }

    let mut diagnostics = projection.notes.clone();
    diagnostics.extend(truncate_details(&mut projection, &limits));
    diagnostics.sort_by(|a, b| {
        (a.code.as_str(), a.subject.as_deref().unwrap_or(""))
            .cmp(&(b.code.as_str(), b.subject.as_deref().unwrap_or("")))
    });
    diagnostics.dedup_by(|a, b| a.code == b.code && a.subject == b.subject);

    let laid_out = layout::layout(&projection);
    let stats = Stats {
        nodes: laid_out.nodes.len(),
        edges: laid_out.edges.len(),
        layers: laid_out.layers,
    };
    let body = match format {
        Format::Svg => svg::write(&laid_out, view),
        Format::Mermaid => mermaid::write(&laid_out, view),
    };

    Ok(Render {
        view,
        format,
        body,
        stats,
        diagnostics,
    })
}

/// 把超过 `max_detail_lines` 的明细行截断，并把每一处截断报成 `ONTO-EXPORT-001`。
///
/// 为什么必须报：明细行里有属性值、状态、证据引用。静默截断会让"这个实体有 20 个属性"
/// 在产物里看起来像"只有 8 个"，而评审者无从发现（R4：丢弃必报诊断）。
pub fn truncate_details(projection: &mut Projection, limits: &Limits) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for node in &mut projection.nodes {
        if node.detail.len() <= limits.max_detail_lines {
            continue;
        }
        let total = node.detail.len();
        node.detail.truncate(limits.max_detail_lines);
        diagnostics.push(
            Diagnostic::warning(
                codes::EXPORT_001,
                format!(
                    "视图 {} 的节点 {} 明细行 {total} 条超过上限 {}，已保留前 {} 条（有损，显式上报）",
                    projection.view.as_str(),
                    node.id,
                    limits.max_detail_lines,
                    limits.max_detail_lines
                ),
            )
            .with_subject(node.id.clone())
            .with_hint(
                "用 Limits::max_detail_lines 提高上限，或先用 query/diff 筛选出子图再渲染",
            ),
        );
    }
    diagnostics
}

pub mod owl_views;
