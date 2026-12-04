//! 字段级 diff：把两条记录的差异摊平成「点分路径 → 旧值/新值」。
//!
//! 递归规则（两条，都很小，因此可判）：
//! - 对象 ↔ 对象：按键求并集（键序 = 字典序），逐键递归，路径用 `.` 连接；
//! - 其它组合（含数组 ↔ 数组）：整字段比较，一条变化，路径停在该字段
//!   （理由见 [`super`] 模块文档第 2 条取舍：数组拆分只会丢掉「顺序变了」的信息）。
//!
//! 一侧缺键时该侧记为 `null`（[`FieldChange`] 的口径）。

use serde_json::Value;

use super::FieldChange;

/// 收集 `base` → `target` 的字段变化。
pub(crate) fn collect_changes(
    prefix: &str,
    base: &Value,
    target: &Value,
    out: &mut Vec<FieldChange>,
) {
    if base == target {
        return;
    }
    match (base, target) {
        (Value::Object(base_map), Value::Object(target_map)) => {
            let mut keys: Vec<&str> = base_map.keys().map(String::as_str).collect();
            keys.extend(target_map.keys().map(String::as_str));
            keys.sort_unstable();
            keys.dedup();
            for key in keys {
                let path = if prefix.is_empty() {
                    key.to_owned()
                } else {
                    format!("{prefix}.{key}")
                };
                let base_value = base_map.get(key).cloned().unwrap_or(Value::Null);
                let target_value = target_map.get(key).cloned().unwrap_or(Value::Null);
                collect_changes(&path, &base_value, &target_value, out);
            }
        }
        _ => out.push(FieldChange {
            field: if prefix.is_empty() {
                "(record)".to_owned()
            } else {
                prefix.to_owned()
            },
            base: base.clone(),
            target: target.clone(),
        }),
    }
}
