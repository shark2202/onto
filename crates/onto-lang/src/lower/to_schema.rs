//! `Ast` → `Schema`：结构层降级（类型 / 属性 / 关系 / 约束 / 命名空间）。
//!
//! 字段落点对照 02-设计.md §3.1「结构对象」，谓词词汇见 §4.2，映射细节见看板 #33。
//!
//! 有损项逐条对照 05 Q-12：本文件负责 (a)(b)(d)(e)(f)(g)(i)，(h)(j)(k) 在
//! [`crate::lower::to_graph`]。(c) 与 (l) 已由 W2c 的真实字段消化（见下）。
//!
//! # 属性注册表（W2d 接线，裁决 4）
//!
//! W2c 之前 `Schema` 没有属性索引，(l) 那条 `PropertyIndex` 有损项就是为它立的。
//! 现在 `Schema` 有 `add_property`/`property(s)`/`properties_of`，[`to_schema`] 把
//! [`to_properties`] 造出的 `PropertyDef` **全量**注册进 `schema`，因此
//! required/unique/enum_values/unit/datatype 与声明级 span 都能从 `Schema` 上查到，
//! 不再报有损。
//!
//! # 声明级 span（W2d 接线，05 W2c 裁决 / R-15）
//!
//! `TypeDef.span` 与 `PropertyDef.span` 填真值（源行列）；`RelationDef` 与
//! `ConstraintDef` 至今**没有** `span` 字段（`onto-core::schema` 是 LOCK），
//! 因此 (a) 收窄为「关系/约束的位置丢失」——仍然报，且报的条数就是这两个容器的
//! 声明数之和，不静默。

use std::collections::BTreeSet;

use onto_core::api::{codes, Diagnostic, Severity};
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, DataType, Namespace, PropertyDef, RelationDef,
    Schema, TypeDef, TypeKind,
};

use crate::parser::{
    Annotation, Ast, ConstraintDecl, EnumDecl, MemberDecl, Predicate, Prim, RelationDecl, TypeDecl,
    TypeExpr,
};
use crate::resolver::Symbols;

use super::{
    annotation_string, card_text, default_namespace, loss, qualify, short_name, synth_iri_base,
    value_text, Loss,
};

/// 结构层降级入口：返回 `(Schema, 诊断)`。
///
/// 语义错误（可修复的、指向源文件的）只走 `Diagnostic`，不 panic、不返回 `Err`
/// （看板 #33「调用方契约」）。已经语法失败（`ONTO-PARSE-001`）的 AST 不该送进来——
/// 与 `parse()` 的防级联一致。
pub fn to_schema(ast: &Ast, symbols: &Symbols) -> (Schema, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();
    let default_ns = default_namespace(ast, symbols);
    let mut schema = Schema::new(default_ns.clone());
    let (properties, property_diagnostics) = to_properties(ast, symbols);
    diagnostics.extend(property_diagnostics);

    report_decl_span_loss(ast, &mut diagnostics);
    report_multi_namespace_loss(ast, &mut diagnostics);
    report_constraint_identity_loss(ast, &mut diagnostics);

    // 属性注册表（裁决 4）：全量入 Schema，属性定义不再是损失。
    // 按 `BTreeMap` 的限定名索引，因此与声明顺序无关、两次运行字节相同（R4）。
    for property in properties {
        schema.add_property(property);
    }

    // 命名空间：DSL 只给前缀，没有 iri_base 与 id 的区分 → 三者同值。
    for ns in &ast.namespaces {
        schema.add_namespace(Namespace::new(
            ns.name.clone(),
            ns.name.clone(),
            synth_iri_base(&ns.name),
        ));
    }

    // import：只能折叠成命名空间（Q-12(e)）。
    for import in &ast.imports {
        match &import.alias {
            Some(alias) => {
                schema.add_namespace(Namespace::new(
                    alias.clone(),
                    alias.clone(),
                    synth_iri_base(alias),
                ));
                diagnostics.push(loss(
                    Loss::Imports,
                    Some(import.span.clone()),
                    Some(alias.clone()),
                    format!(
                        "import \"{}\" as {alias}：路径不参与 Schema，只登记成 \
                         Namespace{{prefix: {alias}, iri_base: {}}}（合成值）；\
                         「这是导入还是 namespace 声明」在 Schema 里不可辨",
                        import.path,
                        synth_iri_base(alias)
                    ),
                ));
            }
            None => diagnostics.push(loss(
                Loss::Imports,
                Some(import.span.clone()),
                None,
                format!(
                    "import \"{}\" 没有 `as` 别名，无法生成命名空间前缀，Schema 里不登记；\
                     引用它的名字会降级到默认命名空间",
                    import.path
                ),
            )),
        }
    }

    // enum：无独立类型身份，成员表压扁进属性（Q-12(b)）。
    for decl in &ast.enums {
        report_enum(decl, &default_ns, &mut diagnostics);
        report_unmapped_annotations(&decl.annotations, "enum 声明", &decl.name, &mut diagnostics);
    }

    for decl in &ast.types {
        add_type(decl, &default_ns, &mut schema, &mut diagnostics);
    }

    // acyclic 谓词要同时写进 RelationDef.acyclic，先扫一遍（Schema 没有可变关系访问器）。
    let acyclic: BTreeSet<String> = ast
        .constraints
        .iter()
        .filter_map(|c| match &c.predicate {
            Predicate::Acyclic(relation) => Some(qualify(&default_ns, relation)),
            _ => None,
        })
        .collect();

    for decl in &ast.relations {
        add_relation(decl, &default_ns, &acyclic, &mut schema, &mut diagnostics);
    }

    if !ast.constraints.is_empty() {
        diagnostics.push(loss(
            Loss::PredicateParams,
            None,
            None,
            format!(
                "本次共 {} 条 constraint：结构化谓词被压扁成 ConstraintDef.params 的扁平字符串\
                 （编码见 lower::to_schema::params_of，首项是裸属性名/关系名/另一侧类型名，\
                 形如 `[\"station\"]`、`[\"kind\", \"A\", \"B\"]`）；反解析必须与 @constraints\
                 的消费侧对齐同一份约定，否则参数语义不可复原",
                ast.constraints.len()
            ),
        ));
    }

    for decl in &ast.constraints {
        add_constraint(decl, &default_ns, &mut schema, &mut diagnostics);
    }

    (schema, diagnostics)
}

/// 属性层降级：`(PropertyDef 列表, 诊断)`。
///
/// 按 AST 声明顺序（类型顺序 × 字段顺序）产出，`id` 形如 `pv:Device.sn`（02 §3.1）。
/// `enum_values` 从 enum 声明压扁而来（Q-12(b)），`unique` 来自 `@key`（语义近似，
/// 报有损），`unit` 来自 `@unit`。
pub fn to_properties(ast: &Ast, symbols: &Symbols) -> (Vec<PropertyDef>, Vec<Diagnostic>) {
    let default_ns = default_namespace(ast, symbols);
    let mut properties = Vec::new();
    let mut diagnostics = Vec::new();
    for decl in &ast.types {
        let owner = qualify(&default_ns, &decl.name);
        for member in &decl.members {
            properties.push(property_of(
                &owner,
                member,
                &default_ns,
                symbols,
                &mut diagnostics,
            ));
        }
    }
    (properties, diagnostics)
}

fn property_of(
    owner_type: &str,
    member: &MemberDecl,
    default_ns: &str,
    symbols: &Symbols,
    diagnostics: &mut Vec<Diagnostic>,
) -> PropertyDef {
    let id = format!("{owner_type}.{}", member.name);
    let datatype = datatype_of(&member.ty, default_ns, symbols, &id, member, diagnostics);
    let mut def = PropertyDef::new(id.clone(), owner_type, &member.name, datatype);
    def.required = member.required;
    // 声明级 span：诊断能指回字段所在的行列（W2d，R-15）。
    def.span = Some(member.span.clone());

    if let TypeExpr::Named(name) = &member.ty {
        if let Some(enum_symbol) = symbols.find_enum(name) {
            def.enum_values = enum_symbol.members.clone();
        }
    }

    for annotation in &member.annotations {
        match annotation.name.as_str() {
            // 语义近似：@key 说「这个字段参与稳定标识」，PropertyDef.unique 说「值唯一」。
            // v1 里前者推出后者，反向不成立，故记一条有损说明。
            "key" => {
                def.unique = true;
                diagnostics.push(loss(
                    Loss::Annotations,
                    Some(annotation.span.clone()),
                    Some(id.clone()),
                    "`@key` 映射成 PropertyDef.unique=true：语义近似而非同义——\
                     @key 讲的是「参与稳定标识」，unique 讲的是「值唯一」；反向不成立",
                ));
            }
            "unit" => def.unit = annotation_string(&member.annotations, "unit"),
            _ => {}
        }
    }

    report_unmapped_annotations(&member.annotations, "字段", &id, diagnostics);
    def
}

// ------------------------------------------------------------------ 有损项

fn report_decl_span_loss(ast: &Ast, diagnostics: &mut Vec<Diagnostic>) {
    // 类型与属性的 span 已在 W2d 落地（TypeDef.span / PropertyDef.span）；
    // RelationDef 与 ConstraintDef 仍无 span 字段，只剩这两类位置丢失。
    let count = ast.relations.len() + ast.constraints.len();
    if count == 0 {
        return;
    }
    diagnostics.push(loss(
        Loss::DeclSpan,
        None,
        None,
        format!(
            "本次降级共 {count} 条关系/约束声明的位置信息无法随 Schema 传递（{} 关系 / {} 约束）：\
             RelationDef/ConstraintDef 没有 span 字段（TypeDef/PropertyDef 的 span 已在 W2d 落地）；\
             之后 @constraints 与 lint 在关系/约束上产生的诊断只能指到主体 id，指不回源行列\
             （对应 02 §14.2 的 span 与 R-15）",
            ast.relations.len(),
            ast.constraints.len()
        ),
    ));
}

fn report_multi_namespace_loss(ast: &Ast, diagnostics: &mut Vec<Diagnostic>) {
    if ast.namespaces.len() <= 1 {
        return;
    }
    let names: Vec<&str> = ast.namespaces.iter().map(|n| n.name.as_str()).collect();
    diagnostics.push(loss(
        Loss::DefaultNamespace,
        Some(ast.namespaces[1].span.clone()),
        None,
        format!(
            "声明了 {} 个命名空间（{}），但 Schema 只有一个默认命名空间：裸名一律落 `{}`，\
             其余前缀只能用显式限定名访问；裸名若本意属于 `{}`，降级后会解析到 `{}`",
            names.len(),
            names.join("、"),
            names[0],
            names[1],
            names[0]
        ),
    ));
}

fn report_constraint_identity_loss(ast: &Ast, diagnostics: &mut Vec<Diagnostic>) {
    let acyclic = ast
        .constraints
        .iter()
        .filter(|c| matches!(c.predicate, Predicate::Acyclic(_)))
        .count();
    let other = ast.constraints.len() - acyclic;
    diagnostics.push(loss(
        Loss::ConstraintIdentity,
        None,
        None,
        format!(
            "RelationDef.inverse 恒为 None（03 §6 没有逆关系语法）；acyclic 谓词会同时写进 \
             RelationDef.acyclic 与 ConstraintDef(kind=acyclic)，同一事实两处（本次 {acyclic} 条 \
             acyclic、{other} 条其它约束）；只读 RelationDef 的下游看不到约束名与级别"
        ),
    ));
}

fn report_enum(decl: &EnumDecl, default_ns: &str, diagnostics: &mut Vec<Diagnostic>) {
    diagnostics.push(loss(
        Loss::EnumIdentity,
        Some(decl.span.clone()),
        Some(qualify(default_ns, &decl.name)),
        format!(
            "enum `{}` 没有独立类型身份（TypeKind 只有 entity/relation/event/state，裁决见 #37(2)）：\
             成员表 {} 被压扁进每个引用它的 PropertyDef.enum_values，多处引用会重复存储，\
             且无法反查「这个 enum 在哪定义、被谁引用」",
            decl.name,
            decl.members.join("、")
        ),
    ));
}

/// 没有落点的注解逐条报（Q-12(d)）。有落点的注解不报。
pub(crate) fn report_unmapped_annotations(
    annotations: &[Annotation],
    scope: &str,
    subject: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for annotation in annotations {
        if mapped_annotation(scope, &annotation.name) {
            continue;
        }
        diagnostics.push(loss(
            Loss::Annotations,
            Some(annotation.span.clone()),
            Some(subject.to_string()),
            format!(
                "{scope} 上的 `@{}` 在目标结构里没有落点，被丢弃（03 §6.3 允许它出现，但 02 §3.1 \
                 的 Schema 对象没有对应字段）",
                annotation.name
            ),
        ));
    }
}

/// 注解是否有落点：`(作用域, 注解名)` 白名单。
fn mapped_annotation(scope: &str, name: &str) -> bool {
    match scope {
        // @key → PropertyDef.unique（语义近似，见 property_of）；@unit → PropertyDef.unit。
        "字段" => matches!(name, "key" | "unit"),
        // TypeDef 有 label/description/is_abstract，但 DSL 没有对应注解；@deprecated 无落点。
        "类型声明" => false,
        // RelationDef 无 evidence/status/deprecated 字段。
        "关系声明" => false,
        // ConstraintDef 有 severity/message，但 DSL 没有 @severity/@message。
        "约束声明" => false,
        // 断言主体一旦进图，@status 与 @evidence 都有落点（W2d：Assertion.status /
        // Assertion.evidence_refs）；其余注解仍无落点。
        "断言声明" => matches!(name, "status" | "evidence"),
        // enum 无字段可落。
        "enum 声明" => false,
        // 实体：@id / @evidence / @status 有落点；@deprecated 无。
        "实体实例" => matches!(name, "id" | "evidence" | "status"),
        _ => false,
    }
}

// ------------------------------------------------------------------ 类型

fn add_type(
    decl: &TypeDecl,
    default_ns: &str,
    schema: &mut Schema,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let id = qualify(default_ns, &decl.name);
    let mut def = TypeDef::new(id.clone(), short_name(&id), TypeKind::Entity);
    // 声明级 span：诊断能指回 `type X {` 所在的行列（W2d，R-15）。
    def.span = Some(decl.span.clone());
    // DSL 的 `type` 只有实体语义（03 §6.1「实体或概念类型」）：event/state 无语法可达，
    // is_abstract 无关键字，label/description 无注解 → 取默认值。这不是「丢弃已声明
    // 信息」，而是 DSL 无法声明。
    def.parent = decl.parent.as_ref().map(|p| qualify(default_ns, p));
    schema.add_type(def);
    report_unmapped_annotations(&decl.annotations, "类型声明", &id, diagnostics);
}

fn datatype_of(
    ty: &TypeExpr,
    default_ns: &str,
    symbols: &Symbols,
    subject: &str,
    member: &MemberDecl,
    diagnostics: &mut Vec<Diagnostic>,
) -> DataType {
    match ty {
        TypeExpr::Prim(Prim::String) => DataType::String,
        TypeExpr::Prim(Prim::Int) => DataType::Int,
        TypeExpr::Prim(Prim::Decimal) => DataType::Decimal,
        TypeExpr::Prim(Prim::Bool) => DataType::Bool,
        TypeExpr::Prim(Prim::Date) => DataType::Date,
        TypeExpr::Prim(Prim::Datetime) => DataType::DateTime,
        TypeExpr::Prim(Prim::Duration) => DataType::Duration,
        TypeExpr::Prim(Prim::Json) => DataType::Json,
        // 裸 `enum` / `ref` 没有绑定类型名：DataType 要求带名字，无名字就是类型错误
        // （02 §5.1「类型」类 → ONTO-TYPE-001），不新造码。注：词法上 `enum` 是关键字，
        // 所以裸 `enum` 会在语法阶段就红（ONTO-PARSE-001），此分支是防御性保留；
        // 裸 `ref` 是标识符，能到这里。
        TypeExpr::Prim(Prim::Enum) => {
            diagnostics.push(
                Diagnostic::error(
                    codes::TYPE_001,
                    format!("`{subject}` 的类型是裸 `enum`，缺少枚举类型名"),
                )
                .with_subject(subject.to_string())
                .with_span(member.span.clone())
                .with_hint("写成具体枚举名，如 `kind: DeviceKind!`（03 §6.2）"),
            );
            DataType::Enum(String::new())
        }
        TypeExpr::Prim(Prim::Ref) => {
            diagnostics.push(
                Diagnostic::error(
                    codes::TYPE_001,
                    format!("`{subject}` 的类型是裸 `ref`，缺少被引用类型名"),
                )
                .with_subject(subject.to_string())
                .with_span(member.span.clone())
                .with_hint("写成具体类型名，如 `station: Station!`（03 §6.2）"),
            );
            DataType::Ref(String::new())
        }
        TypeExpr::List(inner) => DataType::List(Box::new(datatype_of(
            inner,
            default_ns,
            symbols,
            subject,
            member,
            diagnostics,
        ))),
        TypeExpr::Named(name) => {
            if let Some(enum_symbol) = symbols.find_enum(name) {
                return DataType::Enum(qualify(default_ns, &enum_symbol.name));
            }
            match symbols.lookup(name) {
                // 导入模型里的名字：本 crate 不读文件，无法判定它是 enum 还是类型，
                // 一律降级成 Ref 并报有损（enum 身份在外部模型里，不可恢复）。
                crate::resolver::Resolution::External => {
                    diagnostics.push(loss(
                        Loss::EnumIdentity,
                        Some(member.span.clone()),
                        Some(subject.to_string()),
                        format!(
                            "`{subject}` 的类型 `{name}` 指向导入模型，无法判定它是 enum 还是类型，\
                             一律降级成 DataType::Ref；若它其实是 enum，enum_values 会缺失"
                        ),
                    ));
                    DataType::Ref(qualify(default_ns, name))
                }
                _ => DataType::Ref(qualify(default_ns, name)),
            }
        }
    }
}

// ------------------------------------------------------------------ 关系

fn add_relation(
    decl: &RelationDecl,
    default_ns: &str,
    acyclic: &BTreeSet<String>,
    schema: &mut Schema,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let id = qualify(default_ns, &decl.name);
    let mut def = RelationDef::new(
        id.clone(),
        short_name(&id),
        qualify(default_ns, &decl.from),
        qualify(default_ns, &decl.to),
    );
    def.src_card = Cardinality::new(decl.src.min, decl.src.max);
    def.dst_card = Cardinality::new(decl.dst.min, decl.dst.max);
    def.acyclic = acyclic.contains(&id);
    def.inverse = None; // Q-12(g)：DSL 无逆关系语法
    schema.add_relation(def);
    report_unmapped_annotations(&decl.annotations, "关系声明", &id, diagnostics);
}

// ------------------------------------------------------------------ 约束

fn add_constraint(
    decl: &ConstraintDecl,
    default_ns: &str,
    schema: &mut Schema,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let id = qualify(default_ns, &decl.name);
    let target = qualify(default_ns, &decl.target);
    let mut def = ConstraintDef::new(id.clone(), kind_of(&decl.predicate), target.clone());
    def.params = params_of(&decl.predicate);
    def.severity = Severity::Error; // 02 §5.1：约束默认 error
    def.message = message_of(&decl.predicate, &target);
    schema.add_constraint(def);
    // `disjoint` 的第二侧进 params，第一侧只能由 `on` 给出（消费侧读 target 当左项，
    // 见 onto_core::constraints::structure）。两者不一致时左侧类型名无处可落：
    // 不静默、报 Q-12(f)。
    if let Predicate::Disjoint(left, right) = &decl.predicate {
        let left = qualify(default_ns, left);
        if left != target {
            diagnostics.push(loss(
                Loss::PredicateParams,
                Some(decl.span.clone()),
                Some(id.clone()),
                format!(
                    "约束 {id} 的 disjoint 左项是 {left}，但 `on` 声明的是 {target}：\
                     消费侧把 `on` 类型当左项、params[0]=\"{right}\" 当右项，左项 {left} 因此不可复原"
                ),
            ));
        }
    }
    report_unmapped_annotations(&decl.annotations, "约束声明", &id, diagnostics);
}

fn kind_of(predicate: &Predicate) -> ConstraintKind {
    match predicate {
        Predicate::Require(_) => ConstraintKind::Require,
        Predicate::Unique(_) => ConstraintKind::Unique,
        Predicate::Range { .. } => ConstraintKind::Range,
        Predicate::Enum { .. } => ConstraintKind::Enum,
        Predicate::Regex { .. } => ConstraintKind::Regex,
        Predicate::Acyclic(_) => ConstraintKind::Acyclic,
        Predicate::Disjoint(_, _) => ConstraintKind::Disjoint,
        Predicate::Cardinality { .. } => ConstraintKind::Cardinality,
        Predicate::NoOverlap(_) => ConstraintKind::NoOverlap,
    }
}

/// 谓词 → `ConstraintDef.params` 的**可反转**扁平编码（Q-12(f)）。
///
/// 约定必须与**消费侧**同一份，否则参数语义不可复原：
/// `onto_core::constraints::instance::check_constraint_predicates`（require/unique/
/// range/enum）、`structure`（acyclic/disjoint/cardinality）、`time`（no_overlap）
/// 都直接拿 `params[0]` 当**裸属性名 / 裸关系名 / 另一侧类型名**用。
///
/// 因此 **首项不带 `key=` 前缀**；其余项按固定顺序、固定长度。`enum` 的成员各自
/// 占一项（不用 `|` 合并）——消费侧把 `params[1..]` 逐个当合法取值比。
///
/// ```text
/// require station         -> ["station"]
/// unique sn               -> ["sn"]
/// range level 1 4         -> ["level", "1", "4"]
/// enum kind {A, B}        -> ["kind", "A", "B"]
/// regex code "^[A-Z]+$"   -> ["code", "^[A-Z]+$"]
/// acyclic located_at      -> ["located_at"]
/// disjoint Station        -> ["Station"]（另一侧；左项由 constraint 的 `on` 给出）
/// cardinality r 1..1 0..* -> ["r", "1..1", "0..*"]
/// no_overlap valid_interval -> ["valid_interval"]
/// ```
///
/// 为什么不能带 `field=`（裁决 10 / `tests/fixtures/README.md` D-3）：消费侧把
/// `params[0]` 直接当属性名去 `Entity.properties` 里取，`"field=station"` 永远取不到
/// ⇒ `require` 对合法模型恒假报 `ONTO-TYPE-001`、`unique` 恒静默失效（`by_value`
/// 恒空）。同一个缺陷对 range/enum/disjoint/cardinality/no_overlap 也成立：它们同样
/// 只能拿到裸名，带前缀就静默不匹配。用例
/// `constraint_params_are_consumed_by_constraints` 用真实消费侧函数钉住两个方向
/// （合法模型不假报 / 真违规真报）。
pub fn params_of(predicate: &Predicate) -> Vec<String> {
    match predicate {
        Predicate::Require(field) | Predicate::Unique(field) | Predicate::NoOverlap(field) => {
            vec![field.clone()]
        }
        Predicate::Range { field, min, max } => {
            vec![field.clone(), value_text(min), value_text(max)]
        }
        Predicate::Enum { field, values } => {
            let mut params = Vec::with_capacity(values.len() + 1);
            params.push(field.clone());
            params.extend(values.iter().cloned());
            params
        }
        Predicate::Regex { field, pattern } => vec![field.clone(), pattern.clone()],
        Predicate::Acyclic(relation) => vec![relation.clone()],
        // 消费侧把 constraint 的 `on` 类型当左项、`params[0]` 当右项（02 §5）。
        Predicate::Disjoint(_, right) => vec![right.clone()],
        // 保留关系名（谓词里的 `<relation>`），否则关系名就在降级中静默消失。
        Predicate::Cardinality { relation, src, dst } => {
            vec![relation.clone(), card_text(src), card_text(dst)]
        }
    }
}

fn message_of(predicate: &Predicate, target: &str) -> String {
    match predicate {
        Predicate::Require(field) => format!("{target} 必须有字段 {field}"),
        Predicate::Unique(field) => format!("{target} 内字段 {field} 取值唯一"),
        Predicate::Range { field, min, max } => format!(
            "{target}.{field} 取值必须在 [{}, {}] 内",
            value_text(min),
            value_text(max)
        ),
        Predicate::Enum { field, values } => {
            format!("{target}.{field} 取值属于 {{{}}}", values.join(", "))
        }
        Predicate::Regex { field, pattern } => format!("{target}.{field} 必须匹配正则 {pattern}"),
        Predicate::Acyclic(relation) => format!("{relation} 不允许成环"),
        Predicate::Disjoint(left, right) => format!("{left} 与 {right} 互斥"),
        Predicate::Cardinality { relation, src, dst } => format!(
            "{relation} 两端基数必须为 src={} dst={}",
            card_text(src),
            card_text(dst)
        ),
        Predicate::NoOverlap(field) => format!("{target}.{field} 的时间区间不允许重叠"),
    }
}
