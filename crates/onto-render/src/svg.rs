//! SVG 序列化（02-设计.md §10.5、§11.1）。
//!
//! 产物的三条硬约束：
//!
//! 1. **没有浮点数**：坐标全部来自 `layout`（`i32`），这里只做 `format!` 整数插值，
//!    因此不存在"浮点格式是否固定"的余量。
//! 2. **没有时间戳/绝对路径/随机 ID**：元素 ID 由稳定标识派生（`escape::stable_element_id`）。
//! 3. **行分隔固定**：只用 `\n`，不回显 `\r`，结尾恰好一个换行。

use crate::escape::{stable_element_id, xml_escape};
use crate::layout::Layout;
use crate::model::View;

/// 节点类别 → CSS 类名。类别是 `&'static str`，这里直接拼进 class 属性。
fn node_class(kind: &str) -> String {
    format!("node node-{kind} kind-{kind}")
}

/// 渲染一个布局成完整 SVG 文档。
pub fn write(layout: &Layout, view: View) -> String {
    let mut out = String::with_capacity(512 + layout.nodes.len() * 256);
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" \
viewBox=\"0 0 {w} {h}\" font-family=\"Menlo,Consolas,monospace\" font-size=\"11\">\n",
        w = layout.width,
        h = layout.height
    ));
    out.push_str(&format!(
        "<title>onto render | view={} | format=svg | nodes={} | edges={} | layers={}</title>\n",
        view.as_str(),
        layout.nodes.len(),
        layout.edges.len(),
        layout.layers
    ));
    out.push_str(
        "<desc>deterministic layered layout; element ids are derived from stable identifiers; \
no timestamps, no absolute paths, no random ids.</desc>\n",
    );
    out.push_str(STYLE);
    // 箭头 marker：固定 id（与模型无关，所以不需要派生）。
    out.push_str(
        "<defs>\n<marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" \
markerWidth=\"6\" markerHeight=\"6\" orient=\"auto\">\n\
<path d=\"M 0 0 L 10 5 L 0 10 z\" fill=\"#718096\" />\n</marker>\n</defs>\n",
    );

    out.push_str("<g id=\"edges\">\n");
    for edge in &layout.edges {
        let id = stable_element_id(
            "e",
            &format!("{}>{}|{}", edge.from, edge.to, edge.label),
        );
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
            "<g id=\"{id}\" class=\"{class}\">\n",
            class = node_class(placed.node.kind)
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
.kind-type rect { fill: #e6f0ff; }\n\
.kind-property rect { fill: #eefaf0; }\n\
.kind-constraint rect { fill: #fff5e6; }\n\
.kind-entity rect { fill: #f0f0ff; }\n\
.kind-relation rect { fill: #f0fff8; }\n\
.kind-assertion rect { fill: #fff0f5; }\n\
.kind-subject rect { fill: #f7f7f7; }\n\
.kind-evidence rect { fill: #fffbe6; }\n\
.kind-source rect { fill: #f0f7ff; }\n\
.kind-status rect { fill: #f5f0ff; }\n\
</style>\n";
