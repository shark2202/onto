//! 确定性分层布局（02-设计.md §11.1）。
//!
//! 五条规矩逐条落到实现：
//!
//! 1. **按关系方向分层**：对边做"最长路径"松弛（`layer[to] >= layer[from] + 1`），
//!    松弛轮数以节点数为上限，因此**有环图也必然终止**（环不会让层号无限增长，
//!    代价是环上的层号可能偏深，这是确定性对最优性的取舍，见下方 `layering`）。
//! 2. **无连接节点按类型分组**：没有任何边的节点不参与松弛，按 `kind` 分组
//!    依次放到连通部分的最后一层之后（组内按 `id` 排序）。
//! 3. **同层按 `(kind, id)` 排序**、**边按 `(from, to, label)` 排序**。
//! 4. **固定字体度量与边距**：字符宽度、行高、间距全是常量，坐标全是 `i32`。
//! 5. **元素 ID 由稳定标识派生**：见 `escape::stable_element_id`，本模块只搬运 `id`。
//!
//! 没有随机初始位置、没有力的迭代、没有问题规模的浮点。因此同一投影的布局结果
//! 逐字节可复现，且与运行机器无关。

use crate::escape::text_units;
use crate::model::{Projection, RenderEdge, RenderNode};

/// 节点内水平内边距。
const PAD_X: i32 = 10;
/// 单格字符宽（固定字体度量）。
const CHAR_W: i32 = 7;
/// 节点最小宽度。
const MIN_W: i32 = 64;
/// 节点最大宽度：超过就换行不划算（v1 只画一行标题 + 若干明细行）。
const MAX_W: i32 = 520;
/// 上下内边距（单侧）。
const PAD_Y: i32 = 8;
/// 行高。
const LINE_H: i32 = 14;
/// 同层节点间距。
const GAP_X: i32 = 28;
/// 层间距。
const GAP_Y: i32 = 56;
/// 画布外边距。
const MARGIN: i32 = 24;

/// 布局后的节点（几何 + 原始投影）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub node: RenderNode,
    pub layer: usize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 布局后的边：两端是 [`Layout::nodes`] 的下标，几何已算好（无浮点）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedEdge {
    /// 源节点下标。
    pub from: usize,
    /// 目标节点下标。
    pub to: usize,
    pub label: String,
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
    /// 边标签锚点（线段中点，整数除法向下取整）。
    pub label_x: i32,
    pub label_y: i32,
}

/// 一次布局的完整结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub nodes: Vec<Placed>,
    pub edges: Vec<PlacedEdge>,
    pub width: i32,
    pub height: i32,
    pub layers: usize,
}

/// 节点尺寸：标题一行 + 明细若干行，宽度由最长一行按固定字符宽度算。
pub fn node_size(node: &RenderNode) -> (i32, i32) {
    let widest = std::iter::once(&node.label)
        .chain(node.detail.iter())
        .map(|line| text_units(line))
        .max()
        .unwrap_or(0);
    let raw = (widest as i32) * CHAR_W + PAD_X * 2;
    let w = raw.clamp(MIN_W, MAX_W);
    let h = PAD_Y * 2 + LINE_H * (1 + node.detail.len() as i32);
    (w, h)
}

/// 对一个投影做分层布局。
///
/// 输入不必预先排序：本函数内部按 `(kind, id)` / `(from, to, label)` 重排，
/// 因此 `layout` 是"集合 → 布局"的纯函数。
pub fn layout(projection: &Projection) -> Layout {
    let mut nodes = projection.nodes.clone();
    nodes.sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));

    let index: std::collections::BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();

    // 端点不存在于投影的边不能静默丢：投影层已经报过 EXPORT-001（见 project.rs），
    // 这里只做"画不出来就不画"的收尾，不产生新的丢弃语义。
    let mut edges: Vec<(usize, usize, &RenderEdge)> = projection
        .edges
        .iter()
        .filter_map(|edge| {
            let from = *index.get(edge.from.as_str())?;
            let to = *index.get(edge.to.as_str())?;
            Some((from, to, edge))
        })
        .collect();
    edges.sort_by(|a, b| {
        (a.2.from.as_str(), a.2.to.as_str(), a.2.label.as_str()).cmp(&(
            b.2.from.as_str(),
            b.2.to.as_str(),
            b.2.label.as_str(),
        ))
    });

    let layer_of = layering(&nodes, &edges);

    // 同层内按 (kind, id) 排序（nodes 已按此序，稳定排序保持之）。
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by_key(|&i| (layer_of[i], nodes[i].kind.to_owned(), nodes[i].id.clone()));

    let layer_count = layer_of.iter().copied().max().map(|m| m + 1).unwrap_or(0);

    // 层高 = 该层最高节点；层 y 依次累加，保证不重叠且只依赖节点尺寸。
    let sizes: Vec<(i32, i32)> = nodes.iter().map(node_size).collect();
    let mut layer_h = vec![0_i32; layer_count];
    for &i in &order {
        let l = layer_of[i];
        layer_h[l] = layer_h[l].max(sizes[i].1);
    }
    let mut layer_y = vec![MARGIN; layer_count];
    let mut y = MARGIN;
    for l in 0..layer_count {
        layer_y[l] = y;
        y += layer_h[l] + GAP_Y;
    }

    let mut placed: Vec<Option<Placed>> = vec![None; nodes.len()];
    let mut cursor_x = vec![MARGIN; layer_count];
    let mut width = MARGIN;
    for &i in &order {
        let l = layer_of[i];
        let (w, h) = sizes[i];
        let x = cursor_x[l];
        cursor_x[l] = x + w + GAP_X;
        width = width.max(x + w);
        placed[i] = Some(Placed {
            node: nodes[i].clone(),
            layer: l,
            x,
            y: layer_y[l],
            w,
            h,
        });
    }
    let nodes_placed: Vec<Placed> = placed.into_iter().flatten().collect();
    let height = if layer_count == 0 {
        MARGIN * 2
    } else {
        layer_y[layer_count - 1] + layer_h[layer_count - 1] + MARGIN
    };

    let placed_edges: Vec<PlacedEdge> = edges
        .iter()
        .map(|&(from, to, edge)| {
            let source = &nodes_placed[from];
            let target = &nodes_placed[to];
            let x1 = source.x + source.w / 2;
            let y1 = source.y + source.h;
            let x2 = target.x + target.w / 2;
            let y2 = target.y;
            PlacedEdge {
                from,
                to,
                label: edge.label.clone(),
                x1,
                y1,
                x2,
                y2,
                label_x: (x1 + x2) / 2,
                label_y: (y1 + y2) / 2,
            }
        })
        .collect();

    let mut width_out = width + MARGIN;
    for edge in &placed_edges {
        width_out = width_out.max(edge.label_x + 4 * CHAR_W);
    }

    Layout {
        nodes: nodes_placed,
        edges: placed_edges,
        width: width_out,
        height,
        layers: layer_count,
    }
}

/// 分层：连通部分做最长路径松弛，孤立节点按 `kind` 分组垫后。
fn layering(nodes: &[RenderNode], edges: &[(usize, usize, &RenderEdge)]) -> Vec<usize> {
    let n = nodes.len();
    let mut layer = vec![0_usize; n];
    if n == 0 {
        return layer;
    }

    let mut connected = vec![false; n];
    for &(from, to, _) in edges {
        connected[from] = true;
        connected[to] = true;
    }

    // 环会让"最长路径"无解（层号无限增长），所以先把 DFS 回边剔掉：
    // 去掉全部回边后的图必然是 DAG（无回边 ⇔ 无环），再在上面做松弛。
    // DFS 的起点与邻接都按节点下标（即 `(kind, id)`）有序，剔除集合因此确定。
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(from, to, _) in edges {
        adjacency[from].push(to);
    }
    for targets in &mut adjacency {
        targets.sort_unstable();
        targets.dedup();
    }
    let back_edges = back_edges(&adjacency);
    let forward: Vec<(usize, usize)> = edges
        .iter()
        .map(|&(from, to, _)| (from, to))
        .filter(|pair| !back_edges.contains(pair))
        .collect();

    // 松弛上限 = 节点数：DAG 上最多 n-1 层，跑满 n 轮必然收敛。
    for _ in 0..n {
        let mut changed = false;
        for &(from, to) in &forward {
            if layer[to] < layer[from] + 1 {
                layer[to] = layer[from] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let deepest_connected = (0..n)
        .filter(|&i| connected[i])
        .map(|i| layer[i])
        .max()
        .map(|m| m as i64)
        .unwrap_or(-1);

    // 孤立节点按 kind 分组：组号 = 该 kind 在（孤立节点中出现过的）kind 字典序里的位置。
    let mut kinds: Vec<&'static str> = nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| !connected[*i])
        .map(|(_, node)| node.kind)
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    for (i, node) in nodes.iter().enumerate() {
        if connected[i] {
            continue;
        }
        let group = kinds.iter().position(|kind| *kind == node.kind).unwrap_or(0);
        layer[i] = (deepest_connected + 1 + group as i64) as usize;
    }
    layer
}

/// DFS 回边集合（迭代实现，避免深图递归爆栈；2000 节点的链是合法输入）。
///
/// 遍历顺序完全由下标决定：起点 `0..n` 升序、邻接内部升序。因此"哪条边被当成回边"
/// 只由图的形状决定，与哈希迭代序无关——这是 `layer` 可复现的前提。
fn back_edges(adjacency: &[Vec<usize>]) -> std::collections::BTreeSet<(usize, usize)> {
    const WHITE: u8 = 0;
    const GREY: u8 = 1;
    const BLACK: u8 = 2;

    let mut color = vec![WHITE; adjacency.len()];
    let mut back = std::collections::BTreeSet::new();
    for start in 0..adjacency.len() {
        if color[start] != WHITE {
            continue;
        }
        color[start] = GREY;
        // 栈里存 (节点, 已处理到邻接表的哪个位置)。
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        while let Some(&mut (node, ref mut next)) = stack.last_mut() {
            let targets = &adjacency[node];
            if *next >= targets.len() {
                color[node] = BLACK;
                stack.pop();
                continue;
            }
            let target = targets[*next];
            *next += 1;
            match color[target] {
                GREY => {
                    back.insert((node, target));
                }
                WHITE => {
                    color[target] = GREY;
                    stack.push((target, 0));
                }
                _ => {}
            }
        }
    }
    back
}
