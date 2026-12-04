//! `Ast` → `Graph`：实例层降级（实体、属性值、关系实例）。
//!
//! 依据 02-设计.md §3.1（实例对象）、§3.2（标识）、§3.4（双时态）、§5.3（闭世界）。
//!
//! 三件必须说清的事：
//!
//! 1. **稳定标识**：`@id` 注解优先；否则取类型上 `@key` 字段的值，用
//!    [`stable_id`] 拼成 `{ns}:{Type}/{key}`；两者都没有时退回声明名并报
//!    `Q-12(j)` 有损诊断——绝不生成随机 ID（§3.2 规则 2）。
//! 2. **关系实例是推断出来的**（`Q-12(k)`，DSL 没有关系实例语法）：属性类型是已声明的
//!    类型且值是实体引用时，按 `(from_type, to_type)` 在 schema 里匹配 relation。
//!    恰好 1 个才落一条 `{relation_id}@{from_id}->{to_id}`；0 个（含目标是外部模型）
//!    与多于 1 个（歧义）都**不猜**、产生 0 条，并各报一条有损诊断。
//! 3. **值转换有损必报**（`Q-12(h)`）：`decimal` 保留原始文本存成 JSON 字符串（serde_json
//!    的数字是 i64/f64，会破坏 02 §3.3 的十进制定点约定）；`int` 超出 i64 也退回字符串。
//!
//! 断言（W2d，裁决 5 推翻 Q-13）：`Ast.assertions` **不再丢弃**，逐条降级成
//! [`onto_core::graph::Assertion`] 进 `Graph.assertions`——否则「声明了要验证但缺证据」
//! 在文件路径上根本不可观测，AC-05 永远只能停在 crate 级。断言主体按「类型 + 属性值」
//! 唯一解析到实体稳定标识；解析不出唯一主体时**报诊断而不猜**（R3）。
//! 确定性（R4）：只遍历 AST 的 `Vec`（声明顺序）与 `BTreeMap`；不写时间戳、不写绝对
//! 路径、不生成随机 ID。同输入两次降级，实体顺序、属性 map、关系 id 完全相同。

use std::collections::BTreeMap;

use serde_json::{json, Value as JsonValue};

use onto_core::api::{codes, Diagnostic, SourceSpan};
use onto_core::evidence::VerificationStatus;
use onto_core::graph::{stable_id, Assertion, Entity, Graph, RelationInstance};
use onto_core::schema::Schema;

use crate::parser::{Annotation, AssertDecl, Ast, EntityDecl, TypeExpr, Value};
use crate::resolver::{Resolution, Symbols};

use super::to_schema::report_unmapped_annotations;
use super::{
    annotation_string, annotation_strings, default_namespace, loss, namespace_of, qualify,
    short_name, value_text, Loss,
};

/// 实例层降级入口：返回 `(Graph, 诊断)`。
pub fn to_graph(ast: &Ast, symbols: &Symbols, schema: &Schema) -> (Graph, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();
    let default_ns = default_namespace(ast, symbols);

    // 第一遍：先算全部实体的稳定标识——引用可以指向后面才声明的实体。
    let mut identity: Vec<Identity> = Vec::new();
    let mut name_to_id: BTreeMap<String, String> = BTreeMap::new();
    for decl in &ast.entities {
        let type_id = type_id_of(schema, &default_ns, &decl.type_name);
        let (key, id, identity_diagnostic) = identity_of(ast, symbols, &type_id, decl);
        if let Some(diagnostic) = identity_diagnostic {
            diagnostics.push(diagnostic);
        }
        if let Some(previous) = name_to_id.insert(decl.name.clone(), id.clone()) {
            if previous != id {
                diagnostics.push(
                    Diagnostic::error(
                        codes::KEY_001,
                        format!(
                            "实体名 `{}` 重复声明，且两次的稳定标识不同（{previous} vs {id}）：\
                             同一名字只能指一个实体",
                            decl.name
                        ),
                    )
                    .with_subject(decl.name.clone())
                    .with_span(decl.span.clone())
                    .with_hint("改名或删掉重复声明；不静默合并（02 §3.2 规则 3）"),
                );
            }
        }
        identity.push(Identity { type_id, key, id });
    }

    // 第二遍：造实体（属性值需要第一遍的 name → id 映射）。
    let mut graph = Graph::new(schema.clone());
    for (decl, identity) in ast.entities.iter().zip(identity.iter()) {
        let mut entity = Entity::new(identity.id.clone(), identity.type_id.clone());
        entity.key = identity.key.clone();
        entity.span = Some(decl.span.clone());
        entity.status = annotation_string(&decl.annotations, "status");
        entity.evidence_refs = annotation_strings(&decl.annotations, "evidence");
        // labels：03 §6.3 没有 @labels 注解，DSL 无法声明（不是丢弃已声明信息）。
        // temporal：03 §6 没有业务时间语法，一律 Bitemporal::new()。

        for assignment in &decl.assignments {
            let subject = format!("{}.{}", identity.id, assignment.name);
            let value = json_value(
                &assignment.value,
                &name_to_id,
                &assignment.span,
                &subject,
                &mut diagnostics,
            );
            if let Some(previous) = entity.properties.insert(assignment.name.clone(), value) {
                diagnostics.push(
                    Diagnostic::error(
                        codes::CONFLICT_001,
                        format!(
                            "实体 {} 对字段 `{}` 重复赋值：后一次覆盖前一次（前值 {}），\
                             冲突不自动消解",
                            identity.id,
                            assignment.name,
                            short_json(&previous)
                        ),
                    )
                    .with_subject(subject.clone())
                    .with_span(assignment.span.clone())
                    .with_hint("删除多余赋值，或把它拆成另一个实体/另一份时间版本"),
                );
            }
        }

        report_unmapped_annotations(&decl.annotations, "实体实例", &identity.id, &mut diagnostics);

        if let Err(diagnostic) = graph.add_entity(entity) {
            diagnostics.push(diagnostic);
        }
    }

    // 第三遍：从引用型属性推断关系实例（Q-12(k)）。
    for (decl, identity) in ast.entities.iter().zip(identity.iter()) {
        if graph.entity(&identity.id).is_none() {
            // 实体没进图（标识重复）就不再为它造关系实例。
            continue;
        }
        for assignment in &decl.assignments {
            let Some(reference) = reference_of(symbols, &decl.type_name, &assignment.name, &assignment.value)
            else {
                continue;
            };
            for target_name in &reference.targets {
                let target_type = reference
                    .target_type
                    .as_deref()
                    .and_then(|name| schema.resolve_type(name))
                    .map(|def| def.id.clone());

                let Some(target_type) = target_type else {
                    diagnostics.push(loss(
                        Loss::RelationInference,
                        Some(assignment.span.clone()),
                        Some(identity.id.clone()),
                        format!(
                            "属性 `{}` 的值 `{target_name}` 无法定位目标类型（目标在导入模型里或\
                             类型未声明），关系实例不落图；属性值仍保留在 Entity.properties",
                            assignment.name
                        ),
                    ));
                    continue;
                };

                let Some(to_id) = name_to_id.get(target_name) else {
                    diagnostics.push(loss(
                        Loss::RelationInference,
                        Some(assignment.span.clone()),
                        Some(identity.id.clone()),
                        format!(
                            "属性 `{}` 引用的实体 `{target_name}` 不在本文件（外部模型或未声明），\
                             关系实例不落图；悬空引用本身由 ONTO-REF-001 报，这里登记被丢弃的那条边",
                            assignment.name
                        ),
                    ));
                    continue;
                };

                let candidates: Vec<_> = schema
                    .relations()
                    .filter(|r| r.from_type == identity.type_id && r.to_type == target_type)
                    .collect();

                match candidates.len() {
                    1 => {
                        let relation = candidates[0];
                        let id = format!("{}@{}->{}", relation.id, identity.id, to_id);
                        let mut instance = RelationInstance::new(
                            id,
                            relation.name.clone(),
                            identity.id.clone(),
                            to_id.clone(),
                        );
                        instance.span = Some(assignment.span.clone());
                        if let Err(diagnostic) = graph.add_relation(instance) {
                            diagnostics.push(diagnostic);
                        }
                    }
                    0 => diagnostics.push(loss(
                        Loss::RelationInference,
                        Some(assignment.span.clone()),
                        Some(identity.id.clone()),
                        format!(
                            "属性 `{}` 把 {} 指向 {to_id}，但 schema 里没有 \
                             `{from} -> {target_type}` 的 relation 声明，关系实例不落图\
                             （属性值仍保留在 Entity.properties）",
                            assignment.name,
                            identity.id,
                            from = identity.type_id
                        ),
                    )),
                    count => {
                        let names: Vec<&str> = candidates.iter().map(|r| r.id.as_str()).collect();
                        diagnostics.push(loss(
                            Loss::RelationInference,
                            Some(assignment.span.clone()),
                            Some(identity.id.clone()),
                            format!(
                                "属性 `{}` 匹配到 {count} 个 relation（{}），歧义：不猜、产生 0 条\
                                 关系实例；请把关系名写清或收窄两端类型",
                                assignment.name,
                                names.join("、")
                            ),
                        ));
                    }
                }
            }
        }
    }

    // 第四遍：断言落图（裁决 5 推翻 Q-13）。不落图的话 AC-05「已验证但缺证据」
    // 在文件路径上不可观测——但断言自己也不能被静默丢弃（R3），主体定位不到就报诊断。
    for decl in &ast.assertions {
        lower_assertion(
            decl,
            &default_ns,
            schema,
            symbols,
            &identity,
            &name_to_id,
            &mut graph,
            &mut diagnostics,
        );
    }

    (graph, diagnostics)
}

/// 一条断言降级成 [`Assertion`] 并进图（W2d，裁决 5）。
///
/// 主体定位规则（确定性，无猜测）：
/// 1. 断言声明的是「类型.属性」，候选主体 = 该类型在本文件里的全部实体。
/// 2. 恰好 1 个候选 ⇒ 就是它。
/// 3. 多于 1 个 ⇒ 用断言的属性值做二次筛选（同一属性上取值相等的实体）。
/// 4. 筛出 0 个或多于 1 个 ⇒ **不猜**，报 `ONTO-REF-001`（R2：未解析的引用只有这个码）
///    且这条断言不落图——丢弃必报诊断。
fn lower_assertion(
    decl: &AssertDecl,
    default_ns: &str,
    schema: &Schema,
    symbols: &Symbols,
    identity: &[Identity],
    name_to_id: &BTreeMap<String, String>,
    graph: &mut Graph,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let anchor = format!("{}.{}", decl.name, decl.property);
    // 断言值真的会存进 Assertion.value，所以值转换的有损（Q-12(h)）在这里报一次就够，
    // 二次筛选复用同一个 JSON 值，不重复报。
    let value = json_value(&decl.value, name_to_id, &decl.span, &anchor, diagnostics);

    let type_id = type_id_of(schema, default_ns, &decl.type_name);
    let candidates: Vec<String> = identity
        .iter()
        .filter(|id| id.type_id == type_id)
        .map(|id| id.id.clone())
        .collect();

    let subject = match candidates.len() {
        0 => {
            // 类型本身未声明/前缀未解析时 resolver 已经在同一行报过 ONTO-REF-001，
            // 这里不级联（报告同一根因两次只会把信号稀释）。
            let already_reported = matches!(
                symbols.lookup(&decl.type_name),
                Resolution::Unknown | Resolution::UnknownPrefix(_)
            );
            if !already_reported {
                diagnostics.push(
                    Diagnostic::error(
                        codes::REF_001,
                        format!(
                            "断言 `{}` 的主体类型 `{type_id}` 在本文件里没有任何实体实例，\
                             主体无法确定，断言不落图",
                            decl.name
                        ),
                    )
                    .with_subject(anchor.clone())
                    .with_span(decl.span.clone())
                    .with_hint(
                        "断言的主体靠「类型 + 属性值」定位到实体；要么补上该类型的实体实例，\
                         要么把断言写成已存在实体的属性（03 §6.4）",
                    ),
                );
            }
            return;
        }
        1 => candidates[0].clone(),
        _ => {
            let matched: Vec<&String> = candidates
                .iter()
                .filter(|id| {
                    graph
                        .entity(id.as_str())
                        .and_then(|entity| entity.properties.get(&decl.property))
                        == Some(&value)
                })
                .collect();
            if matched.len() != 1 {
                let listing: Vec<&str> = candidates.iter().map(String::as_str).collect();
                diagnostics.push(
                    Diagnostic::error(
                        codes::REF_001,
                        format!(
                            "断言 `{}` 的主体不唯一：类型 `{type_id}` 有 {} 个实例（{}），\
                             按属性 `{}` 的值也无法筛出唯一一个（筛出 {} 个），断言不落图",
                            decl.name,
                            candidates.len(),
                            listing.join("、"),
                            decl.property,
                            matched.len()
                        ),
                    )
                    .with_subject(anchor.clone())
                    .with_span(decl.span.clone())
                    .with_hint(
                        "把断言目标写成属性值唯一的实体（例如用类型上的 @key 字段值），\
                         或拆成多条断言——歧义时不猜（Q-12 口径）",
                    ),
                );
                return;
            }
            matched[0].clone()
        }
    };

    let mut assertion = Assertion::new(subject.clone(), decl.property.clone(), value);
    if let Some(status) = annotation_string(&decl.annotations, "status") {
        // 未知验证状态不静默当 unverified（R2：复用 ONTO-TYPE-001）。
        // 实体侧的同一校验在 onto_core::evidence::check_evidence 里（不在这里重复报）。
        if VerificationStatus::parse(&status).is_none() {
            diagnostics.push(
                Diagnostic::error(
                    codes::TYPE_001,
                    format!(
                        "断言 `{}` 的验证状态 {status:?} 不是枚举取值 unverified/supported/verified",
                        decl.name
                    ),
                )
                .with_subject(anchor.clone())
                .with_span(decl.span.clone())
                .with_hint(
                    "把 @status(...) 改成 unverified、supported 或 verified 之一\
                     （裁决 6(1)：不新增码，用 ONTO-TYPE-001）",
                ),
            );
        }
        assertion.status = Some(status);
    }
    assertion.evidence_refs = annotation_strings(&decl.annotations, "evidence");
    assertion.span = Some(decl.span.clone());

    let before = graph.assertion_count();
    graph.add_assertion(assertion);
    if graph.assertion_count() == before {
        // Graph 对 sort_key 相同的断言只保留先插的那条；这是「合并」，不静默（R3）。
        diagnostics.push(
            Diagnostic::error(
                codes::KEY_001,
                format!(
                    "断言 `{}` 与已存在的断言完全相同（主体 {subject}、谓词 `{}`、同值、同状态），\
                     被折叠成一条",
                    decl.name, decl.property
                ),
            )
            .with_subject(anchor.clone())
            .with_span(decl.span.clone())
            .with_hint("删掉重复的 assert，或让其中一条的谓词/值不同"),
        );
    }

    report_unmapped_annotations(&decl.annotations, "断言声明", &subject, diagnostics);
}

/// 一个实体的三种标识信息（第一遍的产物）。
struct Identity {
    type_id: String,
    key: Option<String>,
    id: String,
}

/// 实体类型限定名：schema 认得就用它的 id，认不得（未声明）退回默认命名空间限定。
fn type_id_of(schema: &Schema, default_ns: &str, type_name: &str) -> String {
    match schema.resolve_type(type_name) {
        Some(def) => def.id.clone(),
        None => qualify(default_ns, type_name),
    }
}

/// 稳定标识：`@id` > `@key` 字段值 > 声明名（最后一条报 Q-12(j)）。
fn identity_of(
    ast: &Ast,
    symbols: &Symbols,
    type_id: &str,
    decl: &EntityDecl,
) -> (Option<String>, String, Option<Diagnostic>) {
    let namespace = namespace_of(type_id).to_string();
    let type_short = short_name(type_id).to_string();

    if let Some(explicit) = annotation_string(&decl.annotations, "id") {
        return (None, explicit, None);
    }

    if let Some(key_field) = key_property(ast, symbols, &decl.type_name) {
        if let Some(assignment) = decl.assignments.iter().find(|a| a.name == key_field) {
            let key = value_text(&assignment.value);
            let id = stable_id(&namespace, &type_short, &key);
            return (Some(key), id, None);
        }
        let id = stable_id(&namespace, &type_short, &decl.name);
        let diagnostic = loss(
            Loss::EntityId,
            Some(decl.span.clone()),
            Some(id.clone()),
            format!(
                "实体 `{}: {}` 的 `@key` 字段 `{key_field}` 没有赋值（必填缺失已由 typecheck 报 \
                 ONTO-TYPE-001），稳定标识退回声明名 `{}`；这不是 02 §3.2 的合格标识",
                decl.name, decl.type_name, decl.name
            ),
        );
        return (None, id, Some(diagnostic));
    }

    let id = stable_id(&namespace, &type_short, &decl.name);
    let diagnostic = loss(
        Loss::EntityId,
        Some(decl.span.clone()),
        Some(id.clone()),
        format!(
            "实体 `{}: {}` 既没有 `@id` 注解，类型也没有 `@key` 字段：稳定标识只能退回声明名 \
             `{}`（02 §3.2 规则 2 要求显式 @id）；这是确定性兜底，不是合格标识",
            decl.name, decl.type_name, decl.name
        ),
    );
    (None, id, Some(diagnostic))
}

/// 沿 `extends` 链找带 `@key` 的字段名（最多 32 层，防环）。
fn key_property(ast: &Ast, symbols: &Symbols, type_name: &str) -> Option<String> {
    let mut current = symbols.unqualify(type_name).to_string();
    for _ in 0..32 {
        let decl = ast.types.iter().find(|t| t.name == current)?;
        if let Some(member) = decl
            .members
            .iter()
            .find(|m| Annotation::has(&m.annotations, "key"))
        {
            return Some(member.name.clone());
        }
        current = match &decl.parent {
            Some(parent) => symbols.unqualify(parent).to_string(),
            None => return None,
        };
    }
    None
}

/// 一次引用型赋值的引用面：目标类型名（可能认不出）+ 被引用的实体名列表。
struct Reference {
    target_type: Option<String>,
    targets: Vec<String>,
}

/// 判断一个赋值是不是"引用型"：属性类型是本地已声明的类型（不是 enum），
/// 且值是实体引用或实体引用列表。
fn reference_of(
    symbols: &Symbols,
    type_name: &str,
    property: &str,
    value: &Value,
) -> Option<Reference> {
    let declared = symbols.find_property(type_name, property)?;

    let target_name_of = |ty: &TypeExpr| -> Option<String> {
        match ty {
            TypeExpr::Named(name) => Some(name.clone()),
            _ => None,
        }
    };

    let (target_type, targets) = match (&declared.ty, value) {
        (TypeExpr::Named(_), Value::Ref(name)) => {
            (target_name_of(&declared.ty), vec![name.clone()])
        }
        (TypeExpr::List(inner), Value::List(items)) => {
            let target = target_name_of(inner)?;
            let mut names = Vec::new();
            for item in items {
                if let Value::Ref(name) = item {
                    names.push(name.clone());
                }
            }
            (Some(target), names)
        }
        _ => return None,
    };

    // 目标是本地枚举：那不是关系，是属性域（Values::Ref 表示枚举成员）。
    if let Some(name) = target_type.as_deref() {
        if symbols.find_enum(name).is_some() {
            return None;
        }
    }

    Some(Reference {
        target_type,
        targets,
    })
}

/// 值 → `serde_json::Value`，有损必报（Q-12(h)）。
fn json_value(
    value: &Value,
    name_to_id: &BTreeMap<String, String>,
    span: &SourceSpan,
    subject: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> JsonValue {
    match value {
        Value::Str(text) => json!(text),
        Value::Int(raw) => match raw.parse::<i64>() {
            Ok(number) => json!(number),
            Err(_) => {
                diagnostics.push(loss(
                    Loss::ValuePrecision,
                    Some(span.clone()),
                    Some(subject.to_string()),
                    format!("int 字面量 `{raw}` 超出 i64 范围，退回 JSON 字符串保存，数值比较需自行解析"),
                ));
                json!(raw)
            }
        },
        Value::Decimal(raw) => {
            diagnostics.push(loss(
                Loss::ValuePrecision,
                Some(span.clone()),
                Some(subject.to_string()),
                format!(
                    "decimal 值 `{raw}` 以原始文本（JSON 字符串）保存：serde_json 的数字是 \
                     i64/f64，二进制浮点会破坏 02 §3.3 的「十进制定点不参与浮点比较」"
                ),
            ));
            json!(raw)
        }
        Value::Bool(flag) => json!(flag),
        Value::Ref(name) => match name_to_id.get(name) {
            Some(id) => json!(id),
            // 引用未解析：resolver/typecheck 已报 ONTO-REF-001，这里保留原始名字，
            // 不重复报错、也不改写数据。
            None => json!(name),
        },
        Value::List(items) => JsonValue::Array(
            items
                .iter()
                .map(|item| json_value(item, name_to_id, span, subject, diagnostics))
                .collect(),
        ),
    }
}

/// JSON 值的短摘要（诊断信息里用，避免把整段值塞进 message）。
fn short_json(value: &JsonValue) -> String {
    let text = value.to_string();
    if text.chars().count() <= 32 {
        text
    } else {
        let head: String = text.chars().take(32).collect();
        format!("{head}…")
    }
}
