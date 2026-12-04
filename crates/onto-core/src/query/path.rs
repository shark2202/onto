//! 路径查询（02 §8.1 `path`、§8.2 执行；04 AC-06）。
//!
//! 语法（02 §8.1 原文）：
//!
//! ```text
//! path    = segment { "->" segment } ;
//! segment = ident [ "[" ident "]" ] ;
//! ```
//!
//! 语义（本模块的落地约定，逐条写进用例）：
//! 1. **段 = 类型**（可带 `[别名]` 作列名）。相邻两段由一条关系实例相连，
//!    **方向不计**：从当前实体出发，出边与入边都算一跳。AC-06 就是这种情形——
//!    `Station -> Device -> Alarm` 的第一跳要逆着 `located_at`（`Device -> Station`
//!    声明方向）走，第二跳顺着 `raises` 走；若只顺着声明方向，AC-06 永远不可能命中。
//! 2. **每行三类标识**：列 = 段名（别名优先），值 = 该段的稳定实体标识；
//!    另带 `relations` 列 = 逐跳用的关系实例标识（"关系可回溯"），顺序与段序一致。
//! 3. **排序**：行按（各段实体标识、各段关系标识）的全序排序，与遍历顺序无关。
//! 4. **上限**：结果行数 > `limit` ⇒ `ONTO-LIMIT-001`，**不返回部分结果**
//!    （02 §8.2「超过上限返回 ONTO-LIMIT-001，不静默截断」）。
//! 5. **保留列名**：行是 03 §5.4 的 JSON 对象（段名 → 标识），`relations` 是保留键；
//!    路径里出现同名段或重复段名会**覆盖**别的列，因此两者都直接报
//!    `ONTO-QUERY-001`（静默覆盖比报错危险得多）。
//!
//! 不做的事（如实）：时间回溯（`--as-of-valid` / `--as-of-tx`）未实现——
//! 那需要先定「时间点上的可见集」口径（双时态过滤），属于另一条判据；
//! 调用方不要指望本函数静默忽略这两个参数（入口层应当显式拒绝）。

use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::api::{codes, Diagnostic, OntoError};
use crate::constraints::type_matches;
use crate::graph::{Entity, Graph};

use super::filter::Filter;

/// 默认结果上限（03 §5.4 的 `limit` 示例值 100）。
pub const DEFAULT_LIMIT: usize = 100;

/// 行内保留键：逐跳关系标识（"关系可回溯"）。
pub const RELATIONS_KEY: &str = "relations";

/// 路径的一段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// 段标签（类型名，或 `[别名]`）。
    pub label: String,
    /// 类型名（段标签为别名时是别名后的类型……见 [`Segment::parse`]）。
    pub type_name: String,
    /// 列名：别名优先，否则类型名。
    pub column: String,
}

impl Segment {
    /// 解析 `ident` 或 `ident[别名]`。
    fn parse(raw: &str, index: usize) -> Result<Segment, Diagnostic> {
        let bad = |message: String| -> Diagnostic {
            Diagnostic::error(codes::QUERY_001, message).with_hint(
                "路径形如 `Station -> Device -> Alarm`，段可写别名：`Station[S] -> Device[D]`（02 §8.1）",
            )
        };
        let text = raw.trim();
        if text.is_empty() {
            return Err(bad(format!("路径第 {} 段为空", index + 1)));
        }
        let (name, alias) = match text.split_once('[') {
            None => (text, None),
            Some((name, rest)) => {
                let alias = rest.strip_suffix(']').ok_or_else(|| {
                    bad(format!("路径第 {} 段 `{text}` 的别名缺少 `]`", index + 1))
                })?;
                if name.contains(']') || alias.contains('[') || alias.contains(']') {
                    return Err(bad(format!("路径第 {} 段 `{text}` 的别名不合法", index + 1)));
                }
                (name.trim(), Some(alias.trim()))
            }
        };
        if !is_ident(name) {
            return Err(bad(format!("路径第 {} 段的类型名 `{name}` 不合法", index + 1)));
        }
        if let Some(alias) = alias {
            if !is_ident(alias) {
                return Err(bad(format!("路径第 {} 段的别名 `{alias}` 不合法", index + 1)));
            }
        }
        let column = alias.unwrap_or(name).to_owned();
        Ok(Segment {
            label: column.clone(),
            type_name: name.to_owned(),
            column,
        })
    }
}

/// 路径查询（02 §8.1 `path`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryPath {
    pub segments: Vec<Segment>,
}

impl QueryPath {
    /// 解析路径原文。
    pub fn parse(text: &str) -> Result<QueryPath, Diagnostic> {
        let bad = |message: String| -> Diagnostic {
            Diagnostic::error(codes::QUERY_001, message).with_hint(
                "路径形如 `Station -> Device -> Alarm`（相邻段用 `->` 连接，02 §8.1）",
            )
        };
        let raw = text.trim();
        if raw.is_empty() {
            return Err(bad("路径为空".to_owned()));
        }
        let mut segments = Vec::new();
        for (index, part) in raw.split("->").enumerate() {
            segments.push(Segment::parse(part, index)?);
        }
        // 列名唯一：重复列名会在 JSON 对象里互相覆盖（静默丢），必须报错。
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for segment in &segments {
            if segment.column == RELATIONS_KEY {
                return Err(bad(format!(
                    "路径段列名 `{RELATIONS_KEY}` 与保留列冲突（该列留给逐跳关系标识）"
                )));
            }
            if !seen.insert(segment.column.as_str()) {
                return Err(bad(format!(
                    "路径段列名 `{}` 重复，请用 `[{}=别名]` 区分不同的段",
                    segment.column, segment.column
                )));
            }
        }
        Ok(QueryPath { segments })
    }

    /// 列名（与段一一对应）。
    pub fn columns(&self) -> Vec<String> {
        self.segments.iter().map(|s| s.column.clone()).collect()
    }

    /// 规范化文本（同一路径解析两次必然相同）。
    pub fn as_text(&self) -> String {
        self.segments
            .iter()
            .map(|s| {
                if s.column == s.type_name {
                    s.type_name.clone()
                } else {
                    format!("{}[{}]", s.type_name, s.column)
                }
            })
            .collect::<Vec<_>>()
            .join(" -> ")
    }
}

/// 解析路径原文（入口层直接可用）。
pub fn parse_path(text: &str) -> Result<QueryPath, Diagnostic> {
    QueryPath::parse(text)
}

/// 结果里的一行：与路径段一一对应的实体标识 + 逐跳关系标识。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryRow {
    /// 实体标识，顺序与路径段一致。
    pub cells: Vec<String>,
    /// 逐跳关系实例标识，长度 = 段数 - 1。
    pub relations: Vec<String>,
}

impl QueryRow {
    /// 行的排序键（决定结果顺序，也保证两次运行字节相同）。
    pub fn sort_key(&self) -> String {
        const SEP: char = '\u{1}';
        format!("{}{SEP}{}", self.cells.join("\u{1}"), self.relations.join("\u{1}"))
    }

    /// 03 §5.4 的行形态：`{段名: 实体标识, ..., "relations": [关系标识]}`。
    pub fn to_json(&self, columns: &[String]) -> Value {
        let mut map = serde_json::Map::new();
        for (index, column) in columns.iter().enumerate() {
            map.insert(
                column.clone(),
                json!(self.cells.get(index).cloned().unwrap_or_default()),
            );
        }
        map.insert(RELATIONS_KEY.to_owned(), json!(self.relations));
        Value::Object(map)
    }
}

/// 查询结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryResult {
    /// 列名（段标签）。
    pub columns: Vec<String>,
    /// 行，已按 [`QueryRow::sort_key`] 升序。
    pub rows: Vec<QueryRow>,
}

impl QueryResult {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// `data` 段（03 §3.1 信封里的 `data`；信封由入口层包）。
    pub fn to_json(&self) -> Value {
        let rows: Vec<Value> = self.rows.iter().map(|row| row.to_json(&self.columns)).collect();
        json!({
            "columns": self.columns,
            "rows": rows,
            "total": self.rows.len(),
        })
    }

    /// 确定性字节：同一输入两次调用必然相同（用例断言到字节级）。
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, OntoError> {
        serde_json::to_vec(&self.to_json())
            .map_err(|e| OntoError::internal(format!("查询结果序列化失败: {e}")))
    }
}

/// 解析并执行一条路径查询（默认上限 [`DEFAULT_LIMIT`]，无过滤器）。
pub fn query_path(graph: &Graph, path_text: &str) -> Result<QueryResult, Diagnostic> {
    let path = QueryPath::parse(path_text)?;
    query_path_with(graph, &path, &[], DEFAULT_LIMIT)
}

/// 解析后的路径 + 过滤器 + 上限 → 结果。
///
/// 错误一律是 [`Diagnostic`]（`ONTO-QUERY-001` / `ONTO-LIMIT-001`），不 panic。
pub fn query_path_with(
    graph: &Graph,
    path: &QueryPath,
    filters: &[Filter],
    limit: usize,
) -> Result<QueryResult, Diagnostic> {
    let schema = graph.schema();
    let columns = path.columns();

    // 1) 段类型必须已声明：拼错的类型名不许静默返回空结果。
    let mut type_ids: Vec<String> = Vec::with_capacity(path.segments.len());
    for (index, segment) in path.segments.iter().enumerate() {
        let def = schema.resolve_type(&segment.type_name).ok_or_else(|| {
            Diagnostic::error(
                codes::QUERY_001,
                format!(
                    "查询路径第 {} 段的类型 `{}` 未声明",
                    index + 1,
                    segment.type_name
                ),
            )
            .with_hint(format!("先声明 type {}，或修正路径里的类型名", segment.type_name))
        })?;
        type_ids.push(def.id.clone());
    }

    // 2) 过滤器绑定到段：别名优先，否则类型名；绑不上就是拼错，报错而不是无视（R4）。
    let mut bound: Vec<Vec<&Filter>> = vec![Vec::new(); path.segments.len()];
    for filter in filters {
        let mut hit = false;
        for (index, segment) in path.segments.iter().enumerate() {
            if filter.subject == segment.column || filter.subject == segment.type_name {
                bound[index].push(filter);
                hit = true;
            }
        }
        if !hit {
            return Err(Diagnostic::error(
                codes::QUERY_001,
                format!(
                    "过滤器主体 `{}` 不在路径 `{}` 里",
                    filter.subject,
                    path.as_text()
                ),
            )
            .with_hint("过滤器的 `主体` 必须是路径里的段名或段别名（`Device.kind=INVERTER`）"));
        }
    }

    // 3) 逐段扩展。
    let mut rows: Vec<QueryRow> = Vec::new();
    for entity_id in graph.entity_ids() {
        let entity = match graph.entity(entity_id) {
            Some(entity) => entity,
            None => continue,
        };
        if !type_matches(schema, &entity.type_name, &type_ids[0]) {
            continue;
        }
        if !passes(&bound[0], entity)? {
            continue;
        }
        rows.push(QueryRow {
            cells: vec![entity.id.clone()],
            relations: Vec::new(),
        });
    }

    for index in 1..path.segments.len() {
        let mut next: Vec<QueryRow> = Vec::new();
        for row in &rows {
            let Some(last) = row.cells.last() else {
                continue;
            };
            for (relation_id, other_id) in hops(graph, last) {
                let Some(entity) = graph.entity(&other_id) else {
                    // 悬空引用不产出结果行；由 ONTO-REF-001 在校验层报（02 §5.3）。
                    continue;
                };
                if !type_matches(schema, &entity.type_name, &type_ids[index]) {
                    continue;
                }
                if !passes(&bound[index], entity)? {
                    continue;
                }
                let mut cells = row.cells.clone();
                cells.push(entity.id.clone());
                let mut relations = row.relations.clone();
                relations.push(relation_id);
                next.push(QueryRow { cells, relations });
            }
        }
        rows = next;
    }

    // 4) 去重 + 排序（与遍历顺序无关）。
    let mut deduped: Vec<QueryRow> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for row in rows {
        if seen.insert(row.sort_key()) {
            deduped.push(row);
        }
    }
    deduped.sort_by_key(QueryRow::sort_key);

    // 5) 上限：超限报错，不静默截断。
    if deduped.len() > limit {
        return Err(Diagnostic::error(
            codes::LIMIT_001,
            format!(
                "查询结果 {} 行超过上限 {limit}（路径 `{}`）",
                deduped.len(),
                path.as_text()
            ),
        )
        .with_hint("用 --limit 调大上限，或加 --where 过滤器缩小结果（02 §8.2）"));
    }

    Ok(QueryResult {
        columns,
        rows: deduped,
    })
}

/// 一跳邻接：出边在前、入边在后，按（关系标识，另一端标识）全序去重排序。
///
/// 方向不计（模块文档第 1 条）。自环关系（`from == to`）只产出一次。
fn hops(graph: &Graph, entity_id: &str) -> Vec<(String, String)> {
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for relation in graph.outgoing(entity_id) {
        seen.insert((relation.id.clone(), relation.to.clone()));
    }
    for relation in graph.incoming(entity_id) {
        seen.insert((relation.id.clone(), relation.from.clone()));
    }
    seen.into_iter().collect()
}

fn passes(filters: &[&Filter], entity: &Entity) -> Result<bool, Diagnostic> {
    for filter in filters {
        if !filter.matches(entity)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_ident(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':'))
}

/// 便捷入口：只判断结果是否为空（AC-06 的「至少一行」判据常用）。
pub fn query_path_is_empty(graph: &Graph, path_text: &str) -> Result<bool, Diagnostic> {
    Ok(query_path(graph, path_text)?.is_empty())
}
