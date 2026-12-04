//! 最小类型检查（02 §4.4、§5.1）：字段存在性、属性值类型、枚举成员、引用目标类型。
//!
//! 错误码分工：
//! - 字段/断言主体不存在、引用指向未声明实体 → `ONTO-NAME-001`
//! - 值类型不符、枚举成员非法、必填字段缺失、引用目标类型不符 → `ONTO-TYPE-001`
//!
//! v1 只做**结构**检查：不校验日期/时长字面量格式、不做数值范围校验（那是
//! `constraints` crate 的职责，02 §5）。

use onto_core::api::{codes, Diagnostic, SourceSpan};

use crate::parser::{Ast, Prim, Predicate, TypeExpr, Value};
use crate::resolver::Symbols;
use crate::NAME_001;

/// 类型检查入口。
pub fn check(ast: &Ast, symbols: &Symbols) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    // 实体：类型存在、字段存在、值类型、必填字段
    for entity in &ast.entities {
        let type_name = symbols.unqualify(&entity.type_name).to_string();
        let declared = symbols.find_type(&entity.type_name);
        for assignment in &entity.assignments {
            let subject = format!("{}.{}", entity.name, assignment.name);
            let prop = symbols.find_property(&entity.type_name, &assignment.name);
            match prop {
                None => {
                    if declared.is_some() {
                        diagnostics.push(
                            Diagnostic::error(
                                NAME_001,
                                format!(
                                    "类型 `{type_name}` 没有属性 `{}`（实体 `{}`）",
                                    assignment.name, entity.name
                                ),
                            )
                            .with_subject(subject)
                            .with_span(assignment.span.clone())
                            .with_hint("在 `type` 体里先声明该字段，或检查拼写"),
                        );
                    }
                }
                Some(prop) => {
                    let expected = prop.ty.clone();
                    if let Some(d) =
                        check_value(symbols, &expected, &assignment.value, &assignment.span, &subject)
                    {
                        diagnostics.push(d);
                    }
                }
            }
        }

        // 必填字段缺失（02 §5.1 存在性 → ONTO-TYPE-001）
        if declared.is_some() {
            for prop in symbols.properties_of(&entity.type_name) {
                if !prop.required {
                    continue;
                }
                if !entity.assignments.iter().any(|a| a.name == prop.name) {
                    diagnostics.push(
                        Diagnostic::error(
                            codes::TYPE_001,
                            format!(
                                "实体 `{}` 缺少必填字段 `{}`（类型 `{type_name}`）",
                                entity.name, prop.name
                            ),
                        )
                        .with_subject(format!("{}.{}", entity.name, prop.name))
                        .with_span(entity.span.clone())
                        .with_hint("补上赋值，或把字段声明改为可选 `?`"),
                    );
                }
            }
        }
    }

    // 断言：类型.字段存在、值类型
    for assertion in &ast.assertions {
        let subject = format!("{}.{}", assertion.name, assertion.property);
        let prop = symbols.find_property(&assertion.type_name, &assertion.property);
        match prop {
            None => {
                if symbols.find_type(&assertion.type_name).is_some() {
                    let ty = symbols.unqualify(&assertion.type_name).to_string();
                    diagnostics.push(
                        Diagnostic::error(
                            NAME_001,
                            format!("类型 `{ty}` 没有属性 `{}`（断言 `{}`）", assertion.property, assertion.name),
                        )
                        .with_subject(subject)
                        .with_span(assertion.span.clone())
                        .with_hint("断言的谓词必须是目标类型上已声明的字段"),
                    );
                }
            }
            Some(prop) => {
                let expected = prop.ty.clone();
                if let Some(d) = check_value(
                    symbols,
                    &expected,
                    &assertion.value,
                    &assertion.span,
                    &subject,
                ) {
                    diagnostics.push(d);
                }
            }
        }
    }

    // 约束谓词里的字段名必须存在于目标类型上
    for constraint in &ast.constraints {
        let fields: Vec<(String, &SourceSpan)> = match &constraint.predicate {
            Predicate::Require(f) | Predicate::Unique(f) | Predicate::NoOverlap(f) => {
                vec![(f.clone(), &constraint.span)]
            }
            Predicate::Range { field, .. }
            | Predicate::Enum { field, .. }
            | Predicate::Regex { field, .. } => vec![(field.clone(), &constraint.span)],
            Predicate::Acyclic(_) | Predicate::Disjoint(_, _) | Predicate::Cardinality { .. } => {
                Vec::new()
            }
        };
        for (field, span) in fields {
            if symbols.find_type(&constraint.target).is_none() {
                continue;
            }
            if symbols.find_property(&constraint.target, &field).is_none() {
                let ty = symbols.unqualify(&constraint.target).to_string();
                diagnostics.push(
                    Diagnostic::error(
                        NAME_001,
                        format!(
                            "约束 `{}` 引用了类型 `{ty}` 上不存在的字段 `{field}`",
                            constraint.name
                        ),
                    )
                    .with_subject(format!("{ty}.{field}"))
                    .with_span(span.clone())
                    .with_hint("在 `type {ty}` 体里先声明该字段"),
                );
            }
        }
    }

    diagnostics
}

/// 检查一个值是否满足期望类型。
fn check_value(
    symbols: &Symbols,
    expected: &TypeExpr,
    value: &Value,
    span: &SourceSpan,
    subject: &str,
) -> Option<Diagnostic> {
    match expected {
        TypeExpr::Prim(prim) => check_prim(symbols, *prim, value, span, subject),
        TypeExpr::List(inner) => match value {
            Value::List(items) => items.iter().find_map(|item| {
                check_value(symbols, inner, item, span, subject)
            }),
            other => Some(mismatch(
                subject,
                &format!("list<{}>", describe_expr(inner)),
                other,
                span,
                "列表值写作 `[a, b, c]`",
            )),
        },
        TypeExpr::Named(name) => {
            if let Some(enum_symbol) = symbols.find_enum(name) {
                return match value {
                    Value::Ref(member) => {
                        if enum_symbol.members.iter().any(|m| m == member) {
                            None
                        } else {
                            Some(
                                Diagnostic::error(
                                    codes::TYPE_001,
                                    format!(
                                        "`{subject}` 的枚举成员 `{member}` 不在 `{}` 中",
                                        enum_symbol.name
                                    ),
                                )
                                .with_subject(subject)
                                .with_span(span.clone())
                                .with_hint(format!(
                                    "`{}` 的合法成员：{}",
                                    enum_symbol.name,
                                    enum_symbol.members.join("、")
                                )),
                            )
                        }
                    }
                    other => Some(mismatch(
                        subject,
                        &enum_symbol.name,
                        other,
                        span,
                        "枚举值写作成员名，如 `INVERTER`",
                    )),
                };
            }
            let Some(type_symbol) = symbols.find_type(name) else {
                // 目标类型未声明：由 resolver 报 ONTO-NAME-001，这里不重复。
                return None;
            };
            match value {
                Value::Ref(target) => match symbols.lookup(target) {
                    crate::resolver::Resolution::Local(_) => {
                        let target_entity = symbols.find_entity(target);
                        match target_entity {
                            None => Some(
                                Diagnostic::error(
                                    NAME_001,
                                    format!("`{subject}` 引用的实体 `{target}` 未声明"),
                                )
                                .with_subject(subject)
                                .with_span(span.clone())
                                .with_hint("实体引用必须指向本文件或已导入模型里的 `entity`"),
                            ),
                            Some(entity) => {
                                if symbols.unqualify(&entity.type_name) == type_symbol.name {
                                    None
                                } else {
                                    Some(
                                        Diagnostic::error(
                                            codes::TYPE_001,
                                            format!(
                                                "`{subject}` 期待 `{}`，实际引用的是 `{}`（类型 `{}`）",
                                                type_symbol.name,
                                                entity.name,
                                                symbols.unqualify(&entity.type_name)
                                            ),
                                        )
                                        .with_subject(subject)
                                        .with_span(span.clone())
                                        .with_hint("检查实体类型，或改字段类型"),
                                    )
                                }
                            }
                        }
                    }
                    // 导入模型里的实体：本 crate 不读文件，视为可达。
                    crate::resolver::Resolution::External => None,
                    _ => Some(
                        Diagnostic::error(
                            NAME_001,
                            format!("`{subject}` 引用的实体 `{target}` 未声明"),
                        )
                        .with_subject(subject)
                        .with_span(span.clone())
                        .with_hint("实体引用必须指向本文件或已导入模型里的 `entity`"),
                    ),
                },
                other => Some(mismatch(
                    subject,
                    &type_symbol.name,
                    other,
                    span,
                    "引用值写作实体 ID，如 `ST1`",
                )),
            }
        }
    }
}

fn check_prim(
    _symbols: &Symbols,
    prim: Prim,
    value: &Value,
    span: &SourceSpan,
    subject: &str,
) -> Option<Diagnostic> {
    let ok = match prim {
        Prim::String => matches!(value, Value::Str(_)),
        Prim::Int => matches!(value, Value::Int(_)),
        // 十进制定点：整数字面量可直接当小数（02 §3.3）。
        Prim::Decimal => matches!(value, Value::Int(_) | Value::Decimal(_)),
        Prim::Bool => matches!(value, Value::Bool(_)),
        Prim::Date | Prim::Datetime | Prim::Duration => matches!(value, Value::Str(_)),
        Prim::Enum | Prim::Ref => matches!(value, Value::Ref(_)),
        Prim::Json => true,
    };
    if ok {
        None
    } else {
        let hint = match prim {
            Prim::String => "字符串写作 \"...\"",
            Prim::Int => "整数字面量不加小数点",
            Prim::Decimal => "小数字面量写作 100.0 或 100",
            Prim::Bool => "布尔值写作 true / false",
            Prim::Date | Prim::Datetime | Prim::Duration => "时间类值写作 \"...\" 字符串",
            Prim::Enum => "枚举值写作成员名",
            Prim::Ref => "引用值写作实体 ID",
            Prim::Json => "",
        };
        Some(mismatch(subject, prim.name(), value, span, hint))
    }
}

fn mismatch(
    subject: &str,
    expected: &str,
    actual: &Value,
    span: &SourceSpan,
    hint: &str,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::error(
        codes::TYPE_001,
        format!(
            "`{subject}` 期待类型 `{expected}`，实际是 `{}`",
            actual.kind_str()
        ),
    )
    .with_subject(subject)
    .with_span(span.clone());
    if !hint.is_empty() {
        diagnostic = diagnostic.with_hint(hint);
    }
    diagnostic
}

fn describe_expr(expr: &TypeExpr) -> String {
    match expr {
        TypeExpr::Prim(p) => p.name().to_string(),
        TypeExpr::Named(n) => n.clone(),
        TypeExpr::List(inner) => format!("list<{}>", describe_expr(inner)),
    }
}
