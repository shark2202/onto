//! 路径查询（02-设计.md §8.1、§8.2；03-接口与命令.md §5.4 的 `query` 工具）。
//!
//! ```text
//! path      = segment { "->" segment } ;
//! segment   = ident [ "[" ident "]" ] ;
//! ```
//!
//! 语义（v1 只做路径查询，不做 Cypher/SPARQL）：
//! - 每段是一个**类型**（可写短名 `Station` 或限定名 `pv:Station`），方括号里是可选键；
//! - 相邻两段之间必须存在一条**关系实例**把它们连起来；方向不限（`Device -> Station`
//!   的 `located_at` 也满足 `Station -> Device`），因为 02 §8.1 的示例
//!   `Station -> Device -> Alarm` 在 `pv.onto` 上恰恰是「逆着 `located_at`、顺着 `raises`」；
//! - 结果按稳定标识的字典序排序（R5），**不去重、不截断**：超过 `limit` 报
//!   `ONTO-LIMIT-001`（02 §8.2「不静默截断」）。
//!
//! 为什么本 crate 自带一份：`onto_core::query` 目前是占位模块（W4 由 @query 实现，
//! brief #184）。等它落地后本文件应改为直接调用（已在看板 note 里登记这一处技术债），
//! 现在自己实现是为了不依赖别人分支上的签名（R2 的同一精神）且不阻塞 AC-12。

use onto_core::api::{codes, OntoError};
use onto_core::graph::Graph;

/// 一段路径。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// 类型名（短名或限定名）。
    pub type_name: String,
    /// 方括号里的键（可选）。
    pub key: Option<String>,
}

/// 解析路径表达式。语法错误报 `ONTO-QUERY-001`（03 §4）。
pub fn parse_path(expr: &str) -> Result<Vec<Segment>, OntoError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(syntax(expr, "查询不能为空", "写 `Station -> Device -> Alarm`"));
    }
    let mut segments = Vec::new();
    for raw in trimmed.split("->") {
        segments.push(parse_segment(expr, raw.trim())?);
    }
    if segments.len() < 2 {
        return Err(syntax(
            expr,
            "路径至少要有两段：`A -> B`",
            "单类型查询不是路径查询；用 `A -> B` 的形式",
        ));
    }
    Ok(segments)
}

fn parse_segment(whole: &str, raw: &str) -> Result<Segment, OntoError> {
    if raw.is_empty() {
        return Err(syntax(whole, "路径里出现空段（`->` 两侧必须是类型名）", "`Station -> Device`"));
    }
    let (type_name, key) = match raw.find('[') {
        None => {
            if raw.contains(']') {
                return Err(syntax(whole, "键括号不配对", "`Station[ST1]`"));
            }
            (raw, None)
        }
        Some(open) => {
            if !raw.ends_with(']') {
                return Err(syntax(whole, "键括号不配对：`[` 没有对应的 `]`", "`Station[ST1]`"));
            }
            let key = &raw[open + 1..raw.len() - 1];
            // 文法（02 §8.1）里方括号内容是 `ident`，所以键与类型名同一套字符判据：
            // `sn=1`、`a b`、`A[B]` 都不是 ident，直接报语法错误而不是"当键用"。
            if key.is_empty() || !key.chars().all(is_ident_char) {
                return Err(syntax(
                    whole,
                    format!("键 `{key}` 不是合法标识符"),
                    "键只允许字母、数字、下划线、连字符、点与 `:`，例如 `Station[ST1]`",
                ));
            }
            (&raw[..open], Some(key.to_string()))
        }
    };
    if type_name.is_empty() || !type_name.chars().all(is_ident_char) {
        return Err(syntax(
            whole,
            format!("类型名 `{type_name}` 不是合法标识符"),
            "类型名只允许字母、数字、下划线、连字符与命名空间分隔符 `:`",
        ));
    }
    Ok(Segment {
        type_name: type_name.to_string(),
        key,
    })
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || c == ':' || c == '.'
}

fn syntax(whole: &str, message: impl std::fmt::Display, hint: &str) -> OntoError {
    OntoError::new(codes::QUERY_001, format!("路径查询 `{whole}` 语法错误：{message}"))
        .with_hint(hint.to_string())
}

/// 一段路径命中的一行：与 [`Segment`] 同序的实体标识。
pub type Row = Vec<String>;

/// 执行路径查询。
///
/// - 返回的行按标识字典序排序（同一输入两次运行完全相同）；
/// - 行数超过 `limit` 报 `ONTO-LIMIT-001`，**不**返回被截断的前缀。
pub fn run_path(graph: &Graph, segments: &[Segment], limit: usize) -> Result<Vec<Row>, OntoError> {
    // 第 1 段：所有类型匹配的实体，按标识排序（图本身是 BTreeMap，迭代序即字典序）。
    let mut rows: Vec<Row> = graph
        .entity_ids()
        .filter(|id| matches_segment(graph, id, &segments[0]))
        .map(|id| vec![id.to_string()])
        .collect();

    for segment in &segments[1..] {
        let mut next: Vec<Row> = Vec::new();
        for row in &rows {
            let Some(tail) = row.last() else { continue };
            // 沿邻接表扩展：出边与入边都算（02 §8.1 的示例需要双向）。
            let mut neighbors: Vec<&str> = Vec::new();
            for relation in graph.outgoing(tail) {
                neighbors.push(&relation.to);
            }
            for relation in graph.incoming(tail) {
                neighbors.push(&relation.from);
            }
            // 排序 + 去重，保证同一输入的行序确定（R5）。
            neighbors.sort_unstable();
            neighbors.dedup();
            for target in neighbors {
                if matches_segment(graph, target, segment) {
                    let mut extended = row.clone();
                    extended.push(target.to_string());
                    next.push(extended);
                }
            }
        }
        next.sort();
        next.dedup();
        rows = next;
        if rows.len() > limit {
            return Err(OntoError::new(
                codes::LIMIT_001,
                format!(
                    "查询结果 {} 行，超过上限 {limit} 行（不静默截断）",
                    rows.len()
                ),
            )
            .with_hint("调大 `limit`，或在查询里加键限定（`Station[ST1] -> Device`）"));
        }
    }

    rows.sort();
    rows.dedup();
    if rows.len() > limit {
        return Err(OntoError::new(
            codes::LIMIT_001,
            format!("查询结果 {} 行，超过上限 {limit} 行（不静默截断）", rows.len()),
        )
        .with_hint("调大 `limit`"));
    }
    Ok(rows)
}

/// 实体 `id` 是否满足一段（类型 + 可选键）。
fn matches_segment(graph: &Graph, id: &str, segment: &Segment) -> bool {
    let Some(entity) = graph.entity(id) else {
        return false;
    };
    if !type_matches(&entity.type_name, &segment.type_name) {
        return false;
    }
    match &segment.key {
        None => true,
        Some(wanted) => {
            entity.key.as_deref() == Some(wanted.as_str())
                || id == wanted.as_str()
                || id.rsplit('/').next() == Some(wanted.as_str())
        }
    }
}

/// 短名与限定名互认（`Station` ↔ `pv:Station`）。
fn type_matches(actual: &str, wanted: &str) -> bool {
    actual == wanted || short_name(actual) == short_name(wanted)
}

fn short_name(name: &str) -> &str {
    match name.rsplit_once(':') {
        Some((_, tail)) => tail,
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_segments_and_keys() {
        let segments = parse_path("Station -> Device[sn=1] -> Alarm").unwrap_err();
        assert_eq!(segments.code, codes::QUERY_001);

        let segments = parse_path("Station[ST1] -> Device").unwrap();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].type_name, "Station");
        assert_eq!(segments[0].key.as_deref(), Some("ST1"));
        assert_eq!(segments[1].key, None);
    }

    #[test]
    fn rejects_empty_and_unbalanced() {
        for expr in [
            "", "   ", "Station", "Station -> ", "-> Device", "A[B -> C", "A[] -> B",
            "A[b=1] -> B", "A[a b] -> B",
        ] {
            let error = parse_path(expr).unwrap_err();
            assert_eq!(error.code, codes::QUERY_001, "表达式 `{expr}` 应当报语法错误");
        }
    }

    #[test]
    fn short_and_qualified_names_interoperate() {
        assert!(type_matches("pv:Station", "Station"));
        assert!(type_matches("Station", "pv:Station"));
        assert!(!type_matches("pv:Station", "Device"));
    }
}
