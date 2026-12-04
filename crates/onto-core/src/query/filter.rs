//! 结构化过滤器（02 §8.1 `filter`）。
//!
//! 语法（02 §8.1 原文）：
//!
//! ```text
//! filter = ident "." ident op value ;
//! op     = "=" | "!=" | "<" | "<=" | ">" | ">=" | "in" | "contains" ;
//! ```
//!
//! 示例：`Device.kind=INVERTER`、`Device.capacity>=100`、`Alarm.level in (2,3)`、
//! `Alarm.message contains 过压`。
//!
//! 闭世界语义（02 §5.3）：实体上**没有**该属性 ⇒ 一律判「不匹配」，不推断、
//! 也不把「未知」算进 `!=` 的结果。这是唯一自洽的口径——否则 `!=` 会把所有
//! 缺属性的实体都算成命中。
//!
//! 比较口径（本条为落地约定，写进用例断言）：
//! - `=`：字符串按原文相等，或按**限定名后缀**相等（`INVERTER` 命中
//!   `pv:DeviceKind/INVERTER`——02 §8.1 的示例就是短写法）；数值按数值相等
//!   （`100` 命中 `100.0`）；数组只要有任一元素命中即算命中。
//! - `<` `<=` `>` `>=`：只接受数值，任一侧不是数值 ⇒ `ONTO-QUERY-001`（报错，
//!   不静默判假）。
//! - `in`：操作数是括号列表，任一元素按 `=` 口径命中即算命中。
//! - `contains`：字符串子串命中；数组按元素 `=` 口径命中。

use crate::api::{codes, Diagnostic};
use crate::graph::Entity;
use crate::constraints::value_as_number;

/// 比较运算符（02 §8.1 的 8 个取值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Contains,
}

impl Op {
    /// 文档中的写法。
    pub fn as_str(self) -> &'static str {
        match self {
            Op::Eq => "=",
            Op::Ne => "!=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::In => "in",
            Op::Contains => "contains",
        }
    }

    /// 是否需要数值操作数。
    fn numeric(self) -> bool {
        matches!(self, Op::Lt | Op::Le | Op::Gt | Op::Ge)
    }
}

/// 一条过滤器。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    /// 主体标签：路径段的类型短名或段别名（如 `Device`）。
    pub subject: String,
    /// 属性名（如 `kind`）。
    pub property: String,
    pub op: Op,
    /// 操作数原文；`in` 时为列表元素（已去掉括号与空白）。
    pub operand: String,
    /// `in` 的列表元素；非 `in` 时为空。
    pub list: Vec<String>,
}

impl Filter {
    /// 解析一条过滤器。
    ///
    /// 语法错一律 `ONTO-QUERY-001`（带原文与修复方向），不猜、不吞。
    pub fn parse(text: &str) -> Result<Filter, Diagnostic> {
        let raw = text.trim();
        let bad = |message: String| {
            Diagnostic::error(codes::QUERY_001, message).with_hint(
                "过滤器形如 `Device.kind=INVERTER`、`Device.capacity>=100`、\
                 `Alarm.level in (2,3)`、`Alarm.message contains 过压`（02 §8.1）",
            )
        };

        if raw.is_empty() {
            return Err(bad("过滤器为空".to_owned()));
        }
        let (subject, rest) = raw
            .split_once('.')
            .ok_or_else(|| bad(format!("过滤器 `{raw}` 缺少 `主体.属性` 形式")))?;
        let subject = subject.trim();
        if subject.is_empty() || !is_ident(subject) {
            return Err(bad(format!("过滤器 `{raw}` 的主体名不合法")));
        }

        // 属性名到第一个非标识符字符为止；其后必须是运算符。
        let split = rest
            .find(|c: char| !is_ident_char(c))
            .ok_or_else(|| bad(format!("过滤器 `{raw}` 缺少比较运算符")))?;
        let property = rest[..split].trim();
        let tail = rest[split..].trim_start();
        if property.is_empty() || !is_ident(property) {
            return Err(bad(format!("过滤器 `{raw}` 的属性名不合法")));
        }

        let (op, operand) = parse_op(tail).ok_or_else(|| {
            bad(format!(
                "过滤器 `{raw}` 的运算符不合法（只认 = != < <= > >= in contains）"
            ))
        })?;
        let operand = operand.trim();
        if operand.is_empty() {
            return Err(bad(format!("过滤器 `{raw}` 缺少操作数")));
        }
        // 运算符后紧跟运算符字符（`==`、`>=<`）是写法错，不把多出来的字符当操作数。
        if operand.starts_with(['=', '<', '>', '!']) {
            return Err(bad(format!(
                "过滤器 `{raw}` 的运算符不合法（只认 = != < <= > >= in contains）"
            )));
        }

        if op == Op::In {
            let inner = operand
                .strip_prefix('(')
                .and_then(|s| s.strip_suffix(')'))
                .ok_or_else(|| {
                    bad(format!("过滤器 `{raw}` 的 `in` 操作数必须写成 `(a,b,c)`"))
                })?;
            let list: Vec<String> = inner
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect();
            if list.is_empty() {
                return Err(bad(format!("过滤器 `{raw}` 的 `in` 列表为空")));
            }
            return Ok(Filter {
                subject: subject.to_owned(),
                property: property.to_owned(),
                op,
                operand: inner.trim().to_owned(),
                list,
            });
        }

        if op.numeric() && operand.parse::<f64>().is_err() {
            return Err(bad(format!(
                "过滤器 `{raw}` 的 `{}` 只能比较数值，操作数 `{operand}` 不是数值",
                op.as_str()
            )));
        }

        Ok(Filter {
            subject: subject.to_owned(),
            property: property.to_owned(),
            op,
            operand: operand.to_owned(),
            list: Vec::new(),
        })
    }

    /// 规范化文本（同一过滤器解析两次必然相同；用于排序与复现）。
    pub fn as_text(&self) -> String {
        format!(
            "{}.{}{}{}",
            self.subject,
            self.property,
            if self.op == Op::In { " " } else { "" },
            match self.op {
                Op::In => format!("in ({})", self.list.join(",")),
                other => format!("{}{}", other.as_str(), self.operand),
            }
        )
    }

    /// 实体是否命中本过滤器。
    ///
    /// 返回值可以是错误：`<` `<=` `>` `>=` 遇到非数值属性值时不得静默判假
    /// （那会把「无法比较」伪装成「不匹配」），必须报 `ONTO-QUERY-001`。
    pub fn matches(&self, entity: &Entity) -> Result<bool, Diagnostic> {
        let Some(value) = entity.properties.get(&self.property) else {
            // 闭世界（02 §5.3）：没有该属性 ⇒ 不匹配。
            return Ok(false);
        };
        match self.op {
            Op::Eq => Ok(eq_matches(value, &self.operand)),
            Op::Ne => Ok(!eq_matches(value, &self.operand)),
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let actual = value_as_number(value).ok_or_else(|| {
                    Diagnostic::error(
                        codes::QUERY_001,
                        format!(
                            "实体 {} 的属性 {} 的值 {value} 不是数值，无法用 `{}` 比较",
                            entity.id,
                            self.property,
                            self.op.as_str()
                        ),
                    )
                    .with_subject(entity.id.clone())
                    .with_hint("改用 `=` / `!=` / `contains`，或为属性提供数值")
                })?;
                // 语法校验已保证操作数是数值。
                let expected: f64 = self.operand.parse().unwrap_or(f64::NAN);
                Ok(match self.op {
                    Op::Lt => actual < expected,
                    Op::Le => actual <= expected,
                    Op::Gt => actual > expected,
                    _ => actual >= expected,
                })
            }
            Op::In => Ok(self.list.iter().any(|candidate| eq_matches(value, candidate))),
            Op::Contains => Ok(contains(value, &self.operand)),
        }
    }
}

/// `op` + 操作数（02 §8.1 的 8 个运算符，最长匹配优先）。
fn parse_op(tail: &str) -> Option<(Op, &str)> {
    const OPS: [(&str, Op); 8] = [
        ("!=", Op::Ne),
        ("<=", Op::Le),
        (">=", Op::Ge),
        ("=", Op::Eq),
        ("<", Op::Lt),
        (">", Op::Gt),
        ("contains", Op::Contains),
        ("in", Op::In),
    ];
    for (text, op) in OPS {
        if let Some(rest) = tail.strip_prefix(text) {
            // 词形运算符后必须紧跟分隔（避免 `index` 被当成 `in dex`）。
            if matches!(op, Op::Contains | Op::In)
                && !rest.is_empty()
                && !rest.starts_with(|c: char| c.is_whitespace())
            {
                continue;
            }
            return Some((op, rest));
        }
    }
    None
}

fn is_ident(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_ident_char)
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.')
}

/// `=` 口径：原文相等、限定名后缀相等、数值相等，数组任一元素命中。
fn eq_matches(value: &serde_json::Value, operand: &str) -> bool {
    match value {
        serde_json::Value::Array(items) => items.iter().any(|item| eq_matches(item, operand)),
        serde_json::Value::String(text) => {
            text == operand || text.ends_with(&format!("/{operand}"))
        }
        serde_json::Value::Bool(flag) => match operand {
            "true" => *flag,
            "false" => !*flag,
            _ => false,
        },
        other => match (value_as_number(other), operand.parse::<f64>()) {
            (Some(actual), Ok(expected)) => actual == expected,
            _ => false,
        },
    }
}

/// `contains` 口径：字符串子串；数组按元素 `=` 口径。
fn contains(value: &serde_json::Value, operand: &str) -> bool {
    match value {
        serde_json::Value::Array(items) => items.iter().any(|item| eq_matches(item, operand)),
        serde_json::Value::String(text) => text.contains(operand),
        _ => false,
    }
}
