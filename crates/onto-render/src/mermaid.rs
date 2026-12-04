//! Mermaid 序列化（02-设计.md §10.5）。
//!
//! 用 `flowchart LR`：它与 SVG 共用同一份布局（同一个投影 + 同一套排序），
//! 因此"Mermaid 与 SVG 说的是同一张图"这件事可以被机检（节点/边计数逐项相等）。
//!
//! 转义规则见 `escape::mermaid_escape`：引号标签里的 `"`、`#`、`|`、`<`、`>`
//! 全部换成 Mermaid 实体码，只允许我们自己插入 `<br/>` 作为换行。

use crate::escape::{mermaid_escape, stable_element_id};
use crate::layout::Layout;
use crate::model::View;

/// Mermaid 节点 id：`n_` + 稳定派生（Mermaid 的 id 只接受字母数字下划线）。
fn node_id(stable: &str) -> String {
    stable_element_id("n", stable).replace('-', "_")
}

/// 渲染一个布局成 Mermaid 文本。
pub fn write(layout: &Layout, view: View) -> String {
    let mut out = String::with_capacity(256 + layout.nodes.len() * 96);
    out.push_str(&format!(
        "%% onto render | view={} | format=mermaid | nodes={} | edges={} | layers={}\n",
        view.as_str(),
        layout.nodes.len(),
        layout.edges.len(),
        layout.layers
    ));
    out.push_str("%% deterministic: nodes/edges sorted by stable id; ids derived from stable identifiers\n");
    out.push_str("flowchart LR\n");

    // classDef：只声明实际出现的类别，顺序按类名字典序（确定性）。
    let mut kinds: Vec<&str> = layout.nodes.iter().map(|placed| placed.node.kind).collect();
    kinds.sort_unstable();
    kinds.dedup();
    for kind in &kinds {
        out.push_str(&format!("  classDef {} {}\n", kind, class_style(kind)));
    }

    for placed in &layout.nodes {
        let id = node_id(&placed.node.id);
        let mut label = mermaid_escape(&placed.node.label);
        for line in &placed.node.detail {
            label.push_str("<br/>");
            label.push_str(&mermaid_escape(line));
        }
        out.push_str(&format!(
            "  {id}[\"{label}\"]:::{kind}\n",
            kind = placed.node.kind
        ));
    }

    for edge in &layout.edges {
        // 下标 → 稳定 id：布局的 from/to 是 `Layout::nodes` 下标。
        let from = node_id(&layout.nodes[edge.from].node.id);
        let to = node_id(&layout.nodes[edge.to].node.id);
        out.push_str(&format!(
            "  {from} -->|\"{label}\"| {to}\n",
            label = mermaid_escape(&edge.label)
        ));
    }

    out
}

/// 固定配色（与 SVG 的 `kind-*` 一一对应，颜色同为字面量）。
fn class_style(kind: &str) -> &'static str {
    match kind {
        "type" => "fill:#e6f0ff,stroke:#4a5568",
        "property" => "fill:#eefaf0,stroke:#4a5568",
        "constraint" => "fill:#fff5e6,stroke:#4a5568",
        "entity" => "fill:#f0f0ff,stroke:#4a5568",
        "relation" => "fill:#f0fff8,stroke:#4a5568",
        "assertion" => "fill:#fff0f5,stroke:#4a5568",
        "subject" => "fill:#f7f7f7,stroke:#4a5568",
        "evidence" => "fill:#fffbe6,stroke:#4a5568",
        "source" => "fill:#f0f7ff,stroke:#4a5568",
        "status" => "fill:#f5f0ff,stroke:#4a5568",
        _ => "fill:#f7f9fc,stroke:#4a5568",
    }
}
