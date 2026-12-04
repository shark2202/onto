//! 转义与稳定 ID 派生。
//!
//! 两个格式的转义规则不同，都不许"顺手不转义"：
//!
//! - **SVG/XML**：`& < > " '` 必须变成实体，否则模型里的引号（`pv.onto` 的
//!   `海翼 "光伏" 电站` 就是这种样本）会把属性/文本撕开。
//! - **Mermaid**：引号标签里的 `"` 必须写成 `#quot;`，`|` 写成 `#124;`，
//!   否则边标签会提前结束；`<`/`>` 写成 `#lt;`/`#gt;`，以免模型文本被当成
//!   HTML 标签（我们只允许自己插入的 `<br/>` 换行标记）。

/// XML 文本/属性转义。
pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // 控制字符会让 XML 解析器拒绝整个文档；用可见替换符代替并保留可诊断性
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

/// Mermaid 引号标签转义（`A["..."]` 内部）。
///
/// 换行交给调用方用 `<br/>` 连接，本函数不产出换行。
pub fn mermaid_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("#quot;"),
            '#' => out.push_str("#35;"),
            '|' => out.push_str("#124;"),
            '<' => out.push_str("#lt;"),
            '>' => out.push_str("#gt;"),
            '`' => out.push_str("#96;"),
            '\n' | '\r' => out.push_str("<br/>"),
            c => out.push(c),
        }
    }
    out
}

/// 128 位 FNV-1a 十六进制（32 字符）。
///
/// 为什么不用自增序号（02 §11.1 规则 5 明令禁止）：自增序号依赖"插入顺序"，
/// 而顺序一旦变化（新增一个节点）就会让**所有**后续元素的 ID 漂移，黄金文件 diff
/// 就退化成整文件重写。这里用两个不同种子的 64 位 FNV 拼成 128 位，
/// 纯函数、无状态、跨进程稳定。
pub fn stable_element_id(prefix: &str, stable: &str) -> String {
    const BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    // 第二个种子取黄金比例常数，与 BASIS 无公因子，避免两半同时碰撞。
    let seed_hi = BASIS ^ 0x9e37_79b9_7f4a_7c15;
    let lo = fnv1a64(stable.as_bytes(), BASIS);
    let hi = fnv1a64(stable.as_bytes(), seed_hi);
    format!("{prefix}-{hi:016x}{lo:016x}")
}

fn fnv1a64(bytes: &[u8], basis: u64) -> u64 {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = basis;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// 文本宽度估算（单位：等宽字符宽）。
///
/// 固定字体度量（02 §11.1 规则 4）：ASCII 记 1 格，非 ASCII（CJK/全角/emoji）记 2 格。
/// 这是**故意粗糙**的度量——它只需要确定，不需要精确：同样是"固定字体度量"，
/// 一旦引入字体文件或测量库，跨机器就不再可复现。
pub fn text_units(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}
