//! schema 校验（02-设计.md §5.2 阶段 2：类型、关系签名、约束定义自身合法）。
//!
//! 只判**声明之间**的相容性，不看实例。四条检查：
//!
//! 1. 父类型必须已声明（`ONTO-REF-001`）。
//! 2. 关系签名两端类型、逆关系必须已声明（`ONTO-REF-001`）。
//! 3. 约束定义：目标必须已声明（`ONTO-REF-001`）、谓词参数个数够（`ONTO-TYPE-001`）、
//!    `cardinality` 的基数写法可解析（`ONTO-CARD-001`）。
//! 4. `regex` 谓词在 v1 无正则引擎，求值不了 ⇒ 按 R3「丢弃必报诊断」出一条
//!    warning 级已知有损诊断（不静默失效，见板上 #58）。

use crate::api::{codes, Diagnostic};
use crate::schema::{Cardinality, ConstraintKind, Schema};

use super::{diag, diag_known_loss};

/// 各谓词的最小参数个数（`ConstraintDef.params`，不含 `target`）。
fn min_arity(kind: ConstraintKind) -> usize {
    match kind {
        ConstraintKind::Require => 1,
        ConstraintKind::Unique => 1,
        ConstraintKind::Range => 3,
        ConstraintKind::Enum => 2,
        ConstraintKind::Regex => 2,
        ConstraintKind::Acyclic => 1,
        ConstraintKind::Disjoint => 1,
        ConstraintKind::Cardinality => 2,
        ConstraintKind::NoOverlap => 2,
    }
}

pub fn check(schema: &Schema) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    // 1. 父类型必须已声明。
    for def in schema.types() {
        let Some(parent) = &def.parent else { continue };
        if schema.resolve_type(parent).is_none() {
            out.push(diag(
                codes::REF_001,
                &def.id,
                format!("类型 {} 的父类型 {} 未声明", def.id, parent),
                format!("先声明 type {parent}，或修正 {} 的 parent", def.id),
            ));
        }
    }

    // 2. 关系签名：两端类型 + 逆关系必须已声明。
    for def in schema.relations() {
        for (side, name) in [("from", &def.from_type), ("to", &def.to_type)] {
            if schema.resolve_type(name).is_none() {
                out.push(diag(
                    codes::REF_001,
                    &def.id,
                    format!("关系 {} 的 {side} 类型 {name} 未声明", def.id),
                    format!("先声明 type {name}，或修正 {} 的 {side}", def.id),
                ));
            }
        }
        if let Some(inverse) = &def.inverse {
            if schema.resolve_relation(inverse).is_none() {
                out.push(diag(
                    codes::REF_001,
                    &def.id,
                    format!("关系 {} 的逆关系 {inverse} 未声明", def.id),
                    format!("先声明 relation {inverse}，或删除 {} 的 inverse", def.id),
                ));
            }
        }
    }

    // 3. 约束定义自身合法。
    for def in schema.constraints() {
        let target_is_type = schema.resolve_type(&def.target).is_some();
        let target_is_relation = schema.resolve_relation(&def.target).is_some();
        if !target_is_type && !target_is_relation {
            out.push(diag(
                codes::REF_001,
                &def.id,
                format!("约束 {} 的目标 {} 未声明", def.id, def.target),
                format!(
                    "先声明 type {} 或 relation {}，或修正 {} 的 on",
                    def.target, def.target, def.id
                ),
            ));
            continue;
        }

        let need = min_arity(def.kind);
        if def.params.len() < need {
            out.push(diag(
                codes::TYPE_001,
                &def.id,
                format!(
                    "约束 {} 的谓词 {} 至少需要 {need} 个参数，实际 {} 个",
                    def.id,
                    def.kind,
                    def.params.len()
                ),
                format!("按 02 §4.2 补齐 {} 的参数", def.kind),
            ));
        }

        if def.kind == ConstraintKind::Cardinality {
            for param in def.params.iter().take(2) {
                if Cardinality::parse(param).is_none() {
                    out.push(diag(
                        codes::CARD_001,
                        &def.id,
                        format!("约束 {} 的基数写法 {param} 不合法", def.id),
                        "基数写成 min..max 或 min..*，且 min ≤ max",
                    ));
                }
            }
        }

        // 4. regex 谓词在 v1 未实现求值（无正则引擎，加依赖越界）——已知有损必报。
        if def.kind == ConstraintKind::Regex {
            out.push(diag_known_loss(
                codes::TYPE_001,
                &def.id,
                format!(
                    "约束 {} 的谓词 regex 在 v1 未实现求值，该约束不生效（已知有损，见 05 Q-12）",
                    def.id
                ),
                "改用 enum / range 表达可判定的取值域；或等 v2 的正则求值",
            ));
        }
    }

    out
}
