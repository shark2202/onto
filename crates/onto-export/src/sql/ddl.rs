//! `Graph` → SQL DDL（02-设计.md §10.4；判据 04 AC-08）。
//!
//! 映射表、有损清单、确定性约定与诊断码归属见 [`super`]（`sql` 模块文档）。
//! 本文件只守一条线：**任何一个来自模型的字符串，落到 DDL 里只能是定界标识符、
//! 定界字面量或注释文本**——不可能是语法成分。AC-08 要的「无注入」就是这条线，
//! 不是一串 `replace`。

use std::collections::BTreeMap;
use std::fmt::Write as _;

use onto_core::api::{codes, Diagnostic, OntoError};
use onto_core::graph::Graph;
use onto_core::schema::{
    ConstraintDef, ConstraintKind, DataType, PropertyDef, RelationDef, Schema, TypeDef, TypeKind,
};
use onto_core::version::Bitemporal;

use super::loss::LossSink;
use super::loss_header;

/// 保留主键列名（承载实体标识）。
pub const ID_COLUMN: &str = "id";
/// 连接表的源端列名。
pub const FROM_COLUMN: &str = "from_id";
/// 连接表的目标端列名。
pub const TO_COLUMN: &str = "to_id";

/// 一个导出结果：DDL 文本 + 有损诊断。
///
/// 两个部件必须一起交出去：只给文本就等于把「有损」这件事吞掉（R4）。因此这里
/// **不提供**丢弃诊断的便捷方法，只能 [`into_parts`](Self::into_parts) 显式拆开。
#[derive(Clone, Debug)]
pub struct SqlDdl {
    ddl: String,
    diagnostics: Vec<Diagnostic>,
}

impl SqlDdl {
    /// DDL 文本。
    pub fn ddl(&self) -> &str {
        &self.ddl
    }

    /// DDL 字节（UTF-8；确定性判据断言用）。
    pub fn bytes(&self) -> &[u8] {
        self.ddl.as_bytes()
    }

    /// 有损诊断（`ONTO-LINT-008` warning，按首次发生顺序）。
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// 显式拆成 `(DDL, 诊断)`；没有 `into_ddl_only` 这类一步丢诊断的入口。
    pub fn into_parts(self) -> (String, Vec<Diagnostic>) {
        (self.ddl, self.diagnostics)
    }
}

// ---------------------------------------------------------------------------
// 引用与转义（AC-08）
// ---------------------------------------------------------------------------

/// 把任意字符串变成**标准 SQL 定界标识符**（双引号包裹，内部 `"` 双写）。
///
/// 空标识符与控制字符（`U+0000` 及任何 C0/C1）无法在定界标识符里安全承载，
/// 返回 `ONTO-EXPORT-001`（不静默净化：改掉标识符等于导出一张对不上号的表）。
pub fn quote_ident(raw: &str) -> Result<String, OntoError> {
    if raw.is_empty() {
        return Err(unsupported(
            "标识符为空：DDL 不允许空标识符",
            "给类型/属性/关系补一个非空名字后重新导出",
        ));
    }
    if let Some(ch) = raw.chars().find(|ch| ch.is_control()) {
        return Err(unsupported(
            format!(
                "标识符 `{}` 含控制字符 U+{:04X}",
                escape_controls(raw),
                ch as u32
            ),
            "DDL 定界标识符里不能承载控制字符；请改名后重新导出（本导出器不做静默净化）",
        ));
    }
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        if ch == '"' {
            out.push('"');
        }
        out.push(ch);
    }
    out.push('"');
    Ok(out)
}

/// 把任意字符串变成**标准 SQL 字符字面量**（单引号包裹，内部 `'` 双写）。
///
/// 控制字符（含换行）同样拒绝：它们会让 AC-08 的评审不可读，且不同目标库的
/// 接受度不一致。
pub fn quote_text_literal(raw: &str) -> Result<String, OntoError> {
    if let Some(ch) = raw.chars().find(|ch| ch.is_control()) {
        return Err(unsupported(
            format!(
                "字面量 `{}` 含控制字符 U+{:04X}",
                escape_controls(raw),
                ch as u32
            ),
            "DDL 字面量里不能承载控制字符；请修正该值后重新导出（本导出器不做静默净化）",
        ));
    }
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('\'');
    for ch in raw.chars() {
        if ch == '\'' {
            out.push('\'');
        }
        out.push(ch);
    }
    out.push('\'');
    Ok(out)
}

/// 注释文本：控制字符写成字面转义，避免 `--` 单行注释被换行截断（那才是注入面）。
///
/// 这是**已声明**的有损（清单项 `type-metadata`）：注释不是机器可读信息。
fn comment_text(raw: &str) -> String {
    escape_controls(raw)
}

fn escape_controls(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() {
            let _ = write!(out, "\\u{:04x}", ch as u32);
        } else {
            out.push(ch);
        }
    }
    out
}

/// 严格十进制字面量文法：`[+-]? digits ('.' digits)? ([eE][+-]? digits)?`。
///
/// 只有通过这里的文本才允许**作为数值字面量**原样落进 CHECK；其余一律走字符串
/// 字面量。这样区间边界既保留数值比较语义，又不可能变成语法成分。
pub(crate) fn is_decimal_literal(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let start_digits = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start_digits {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let start_frac = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start_frac {
            return false;
        }
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let start_exp = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start_exp {
            return false;
        }
    }
    i == bytes.len()
}

/// 区间边界 → SQL 字面量：像十进制数就作数值字面量，否则作字符串字面量。
fn bound_literal(raw: &str) -> Result<String, OntoError> {
    let trimmed = raw.trim();
    if is_decimal_literal(trimmed) {
        Ok(trimmed.to_owned())
    } else {
        quote_text_literal(raw)
    }
}

fn is_unbounded(value: &str) -> bool {
    matches!(value.trim(), "" | "*")
}

fn unsupported(message: impl Into<String>, hint: impl Into<String>) -> OntoError {
    OntoError::new(codes::EXPORT_001, message).with_hint(hint)
}

// ---------------------------------------------------------------------------
// 内部结构
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Column {
    /// 原始短名（未引用）；错误消息与注释用它。
    name: String,
    /// SQL 类型（已定稿的文本，如 `TEXT`）。
    sql_type: String,
    not_null: bool,
    unique: bool,
    /// 列级 CHECK 表达式（不含 `CHECK` 关键字），列已定界。
    checks: Vec<String>,
    /// 被引用表的**原始**限定名（渲染时定界）。
    references: Option<String>,
    /// 是否为主键列。
    primary_key: bool,
}

#[derive(Clone, Debug, Default)]
struct Table {
    /// 表名 = 类型/关系的限定名（未引用）。
    id: String,
    /// `CREATE TABLE` 之前的注释行（已净化）。
    header: Vec<String>,
    columns: Vec<Column>,
    /// 表级约束：`(约束短名, 约束体)`，两段都已成文。
    constraints: Vec<(String, String)>,
}

impl Table {
    fn column_names(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().map(|column| column.name.as_str())
    }

    fn render(&self) -> Result<String, OntoError> {
        let mut out = String::new();
        for line in &self.header {
            let _ = writeln!(out, "-- {line}");
        }
        let _ = writeln!(out, "CREATE TABLE {} (", quote_ident(&self.id)?);
        let mut parts: Vec<String> = Vec::with_capacity(self.columns.len() + self.constraints.len());
        for column in &self.columns {
            parts.push(render_column(column)?);
        }
        for (name, body) in &self.constraints {
            parts.push(format!("CONSTRAINT {} {body}", quote_ident(name)?));
        }
        out.push_str(&parts.join(",\n"));
        out.push_str("\n);\n");
        Ok(out)
    }
}

fn render_column(column: &Column) -> Result<String, OntoError> {
    let mut out = format!("{} {}", quote_ident(&column.name)?, column.sql_type);
    if column.primary_key {
        out.push_str(" PRIMARY KEY");
    }
    if column.not_null {
        out.push_str(" NOT NULL");
    }
    if column.unique {
        out.push_str(" UNIQUE");
    }
    for check in &column.checks {
        let _ = write!(out, " CHECK ({check})");
    }
    if let Some(target) = &column.references {
        let _ = write!(
            out,
            " REFERENCES {} ({})",
            quote_ident(target)?,
            quote_ident(ID_COLUMN)?
        );
    }
    Ok(out)
}

/// 约束可否落地的三态裁决。
enum Placement {
    /// 已生成表级约束体。
    Placed(String),
    /// 该谓词没有标准 SQL 等价物（清单项 `constraint-unsupported`）。
    Unsupported,
    /// 谓词可映射，但目标表/列不在 schema 里（清单项 `constraint-unresolved`）。
    Unresolved,
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

/// 把图导出为 SQL DDL（只含类型层，见模块文档「范围说明」）。
///
/// 返回的 [`SqlDdl`] 同时带 DDL 文本与逐条 `ONTO-LINT-008` 有损诊断；
/// 无法表达的结构返回 `ONTO-EXPORT-001`（不静默净化、不静默丢）。
pub fn export_sql_ddl(g: &Graph) -> Result<SqlDdl, OntoError> {
    let schema = g.schema();
    let mut sink = LossSink::new(super::LOSS_ITEMS);
    let mut notes: Vec<String> = Vec::new();

    // 1) 关系先定承载形态：源端单值（src.max == 1）→ 源表外键列；其余 → 连接表。
    let mut fk_by_type: BTreeMap<String, Vec<(RelationDef, Column)>> = BTreeMap::new();
    let mut join_tables: Vec<Table> = Vec::new();
    for relation in schema.relations() {
        note_relation_losses(relation, &mut sink);
        if relation.src_card.max == Some(1) {
            let column = fk_column(relation)?;
            fk_by_type
                .entry(relation.from_type.clone())
                .or_default()
                .push((relation.clone(), column));
        } else {
            join_tables.push(join_table(relation, schema, &mut sink)?);
        }
    }

    // 2) 类型表（含各自的外键列）。
    let mut tables: BTreeMap<String, Table> = BTreeMap::new();
    for type_def in schema.types() {
        let extra = fk_by_type.remove(&type_def.id).unwrap_or_default();
        let table = type_table(type_def, schema, &extra, &mut sink)?;
        insert_table(&mut tables, table)?;
    }
    // 源类型没有表 = 悬空的关系源端：不能生成 REFERENCES（目标库会拒绝），
    // 也不能安静丢掉这条关系。
    for (from_type, columns) in &fk_by_type {
        for (relation, _column) in columns {
            sink.note("constraint-unresolved", Some(&relation.id));
            notes.push(format!(
                "关系 {} 的源类型 {} 在 schema 里没有声明：无法生成外键列",
                relation.id, from_type
            ));
        }
    }
    for table in join_tables {
        insert_table(&mut tables, table)?;
    }

    // 3) 约束按目标表落地。
    for constraint in schema.constraints() {
        let target_id = schema.qualify(&constraint.target);
        let placement = match tables.get(&target_id) {
            Some(table) => place_constraint(table, constraint)?,
            None => Placement::Unresolved,
        };
        match placement {
            Placement::Placed(body) => {
                let name = constraint
                    .id
                    .rsplit_once(':')
                    .map(|(_, tail)| tail.to_owned())
                    .unwrap_or_else(|| constraint.id.clone());
                let table = tables
                    .get_mut(&target_id)
                    .ok_or_else(|| OntoError::internal("目标表在落地过程中消失"))?;
                if table.constraints.iter().any(|(existing, _)| existing == &name) {
                    return Err(unsupported(
                        format!("约束 {} 的短名 `{name}` 在表 {} 内重名", constraint.id, target_id),
                        "约束短名在表内必须唯一（表级 CONSTRAINT 需要一个表内唯一的名字）；请改名后重新导出",
                    ));
                }
                table.constraints.push((name, body));
            }
            Placement::Unsupported => {
                sink.note("constraint-unsupported", Some(&constraint.id));
                notes.push(format!(
                    "约束 {}（{}）没有标准 SQL 等价物",
                    constraint.id, constraint.kind
                ));
            }
            Placement::Unresolved => {
                sink.note("constraint-unresolved", Some(&constraint.id));
                notes.push(format!(
                    "约束 {}（{}）的目标表/列不在 schema 里（target={}，参数 {} 个）",
                    constraint.id,
                    constraint.kind,
                    constraint.target,
                    constraint.params.len()
                ));
            }
        }
    }

    // 4) 模型级（无法归到单张表）的损失。
    note_graph_losses(g, schema, &mut sink);

    // 5) 渲染。
    let mut out = String::new();
    out.push_str("-- onto SQL DDL 导出（02-设计.md §10.4；判据 04 AC-08；有损声明 05 Q-08）\n");
    out.push_str(
        "-- 目标方言：标准 SQL；标识符 = 双引号定界（内部 \" 双写为 \"\"），字符串 = 单引号定界（内部 ' 双写为 ''）\n",
    );
    out.push_str("-- 确定性：不写时间戳 / 随机标识 / 绝对路径 / 自增序号；同一模型两次导出逐字节相同（R5）\n");
    out.push_str(
        "-- 范围：DDL 只描述类型层（02 §10.4）；实例数据、断言、证据、双时态、源位置不在范围内\n",
    );
    out.push_str(&loss_header("--"));
    let _ = writeln!(
        out,
        "--\n-- 规模：类型表 {} 张 / 关系连接表 {} 张 / 表级约束 {} 条",
        tables.values().filter(|t| !is_join_table(t)).count(),
        tables.values().filter(|t| is_join_table(t)).count(),
        tables.values().map(|t| t.constraints.len()).sum::<usize>(),
    );
    out.push('\n');
    if tables.is_empty() {
        out.push_str("-- 模型里没有任何类型：本 DDL 不含 CREATE TABLE 语句。\n");
    }
    for table in tables.values() {
        out.push_str(&table.render()?);
    }
    if !notes.is_empty() {
        out.push_str("\n-- 以下结构无法表达为标准 SQL（清单项 constraint-unsupported / constraint-unresolved）：\n");
        for line in &notes {
            let _ = writeln!(out, "--   {}", comment_text(line));
        }
    }

    Ok(SqlDdl {
        ddl: out,
        diagnostics: sink.into_diagnostics(),
    })
}

fn insert_table(tables: &mut BTreeMap<String, Table>, table: Table) -> Result<(), OntoError> {
    if let Some(existing) = tables.get(&table.id) {
        return Err(unsupported(
            format!(
                "表名 {} 被两个结构占用（{} 与 {}）",
                table.id,
                existing.header.first().cloned().unwrap_or_default(),
                table.header.first().cloned().unwrap_or_default()
            ),
            "类型与关系的限定名必须不同；请改名后重新导出",
        ));
    }
    tables.insert(table.id.clone(), table);
    Ok(())
}

fn is_join_table(table: &Table) -> bool {
    table
        .column_names()
        .any(|name| name == FROM_COLUMN || name == TO_COLUMN)
}

// ---------------------------------------------------------------------------
// 生成细节
// ---------------------------------------------------------------------------

fn sql_type(datatype: &DataType, sink: &mut LossSink, subject: &str) -> String {
    match datatype {
        DataType::String | DataType::Enum(_) | DataType::Ref(_) => "TEXT".to_owned(),
        DataType::Int => "INTEGER".to_owned(),
        DataType::Decimal => "DECIMAL".to_owned(),
        DataType::Bool => "BOOLEAN".to_owned(),
        DataType::Date => "DATE".to_owned(),
        DataType::DateTime => "TIMESTAMP".to_owned(),
        DataType::Duration => "INTERVAL".to_owned(),
        DataType::Json => {
            sink.note("json-datatype", Some(subject));
            "TEXT".to_owned()
        }
        DataType::List(_) => {
            sink.note("multi-valued", Some(subject));
            "TEXT".to_owned()
        }
    }
}

fn property_column(
    property: &PropertyDef,
    schema: &Schema,
    sink: &mut LossSink,
) -> Result<Column, OntoError> {
    let sql_type = sql_type(&property.datatype, sink, &property.id);
    if property.span.is_some() {
        sink.note("source-span", None);
    }
    let mut checks = Vec::new();
    if !property.enum_values.is_empty() {
        let mut literals = Vec::with_capacity(property.enum_values.len());
        for value in &property.enum_values {
            literals.push(quote_text_literal(value)?);
        }
        checks.push(format!(
            "{} IN ({})",
            quote_ident(&property.name)?,
            literals.join(", ")
        ));
    }
    if let Some(range) = &property.range {
        let mut comparison = Vec::new();
        if let Some(min) = &range.min {
            comparison.push(format!(
                "{} >= {}",
                quote_ident(&property.name)?,
                bound_literal(min)?
            ));
        }
        if let Some(max) = &range.max {
            comparison.push(format!(
                "{} <= {}",
                quote_ident(&property.name)?,
                bound_literal(max)?
            ));
        }
        if !comparison.is_empty() {
            checks.push(comparison.join(" AND "));
        }
    }
    let references = match &property.datatype {
        DataType::Ref(target) => {
            let target_id = schema.qualify(target);
            if schema.types().any(|declared| declared.id == target_id) {
                Some(target_id)
            } else {
                // 指向未声明的类型：照原样写 REFERENCES 会让目标库拒绝这份 DDL。
                sink.note("constraint-unresolved", Some(&property.id));
                None
            }
        }
        _ => None,
    };
    Ok(Column {
        name: property.name.clone(),
        sql_type,
        not_null: property.required,
        unique: property.unique,
        checks,
        references,
        primary_key: false,
    })
}

fn fk_column(relation: &RelationDef) -> Result<Column, OntoError> {
    Ok(Column {
        name: format!("{}_id", relation.name),
        sql_type: "TEXT".to_owned(),
        // src 1..1 → NOT NULL；src 0..1 → 可空。两者都是外键列能精确表达的。
        not_null: relation.src_card.min >= 1,
        // 每个目标至多一条来源 → 外键列唯一。
        unique: relation.dst_card.max == Some(1),
        checks: Vec::new(),
        references: Some(relation.to_type.clone()),
        primary_key: false,
    })
}

fn join_table(
    relation: &RelationDef,
    schema: &Schema,
    sink: &mut LossSink,
) -> Result<Table, OntoError> {
    let mut header = vec![format!(
        "{}（关系的连接表：源端多值，src {} / dst {}）",
        relation.id, relation.src_card, relation.dst_card
    )];
    if relation.acyclic {
        header.push(format!(
            "关系 {} 声明为无环（acyclic）：DDL 无法表达",
            relation.id
        ));
    }
    if let Some(inverse) = &relation.inverse {
        header.push(format!(
            "关系 {} 的逆关系 {}：DDL 无法表达",
            relation.id, inverse
        ));
    }
    // 两端的引用目标都必须在 schema 里声明，否则不写 REFERENCES（目标库会拒绝）。
    let from_ref = reference_target(&relation.from_type, schema, relation, sink);
    let to_ref = reference_target(&relation.to_type, schema, relation, sink);
    let constraints = vec![(
        format!("{}_pk", relation.id),
        format!(
            "PRIMARY KEY ({}, {})",
            quote_ident(FROM_COLUMN)?,
            quote_ident(TO_COLUMN)?
        ),
    )];
    Ok(Table {
        id: relation.id.clone(),
        header,
        columns: vec![
            Column {
                name: FROM_COLUMN.to_owned(),
                sql_type: "TEXT".to_owned(),
                not_null: true,
                unique: false,
                checks: Vec::new(),
                references: from_ref,
                primary_key: false,
            },
            Column {
                name: TO_COLUMN.to_owned(),
                sql_type: "TEXT".to_owned(),
                not_null: true,
                unique: relation.dst_card.max == Some(1),
                checks: Vec::new(),
                references: to_ref,
                primary_key: false,
            },
        ],
        constraints,
    })
}

fn reference_target(
    type_id: &str,
    schema: &Schema,
    relation: &RelationDef,
    sink: &mut LossSink,
) -> Option<String> {
    if schema.types().any(|declared| declared.id == type_id) {
        Some(type_id.to_owned())
    } else {
        sink.note("constraint-unresolved", Some(&relation.id));
        None
    }
}

fn type_table(
    type_def: &TypeDef,
    schema: &Schema,
    extra_fk: &[(RelationDef, Column)],
    sink: &mut LossSink,
) -> Result<Table, OntoError> {
    let mut header = vec![format!(
        "{}（{}）",
        type_def.id,
        match type_def.kind {
            TypeKind::Entity => "实体",
            TypeKind::Relation => "关系",
            TypeKind::Event => "事件",
            TypeKind::State => "状态",
        }
    )];
    if type_def.kind != TypeKind::Entity {
        sink.note("type-metadata", Some(&type_def.id));
    }
    if let Some(parent) = &type_def.parent {
        sink.note("inheritance", Some(&type_def.id));
        header.push(format!("继承 {}：不落 DDL（子类型独立成表）", parent));
    }
    if type_def.is_abstract {
        sink.note("abstract-type", Some(&type_def.id));
        header.push("抽象类型（is_abstract）：数据库不阻止本表被实例化".to_owned());
    }
    if let Some(label) = &type_def.label {
        sink.note("type-metadata", Some(&type_def.id));
        header.push(format!("label = {}", comment_text(label)));
    }
    if let Some(description) = &type_def.description {
        sink.note("type-metadata", Some(&type_def.id));
        header.push(format!("description = {}", comment_text(description)));
    }
    if type_def.span.is_some() {
        sink.note("source-span", None);
    }

    let mut columns = vec![Column {
        name: ID_COLUMN.to_owned(),
        sql_type: "TEXT".to_owned(),
        not_null: false,
        unique: false,
        checks: Vec::new(),
        references: None,
        primary_key: true,
    }];

    for property in schema.properties_of(&type_def.id) {
        // 属性名撞保留列名：不静默改名、也不静默丢列。
        if property.name == ID_COLUMN {
            return Err(unsupported(
                format!("属性 {} 与保留列名 `{ID_COLUMN}` 冲突", property.id),
                "把该属性改名后重新导出（主键列名由导出器保留，见 sql 模块文档）",
            ));
        }
        columns.push(property_column(property, schema, sink)?);
    }

    for (relation, column) in extra_fk {
        if columns
            .iter()
            .any(|existing| existing.name == column.name)
        {
            return Err(unsupported(
                format!(
                    "关系 {} 生成的外键列 `{}` 在表 {} 里与已有列重名",
                    relation.id, column.name, type_def.id
                ),
                "该表已有同名属性或同名关系的外键列；请改名后重新导出",
            ));
        }
        if !schema.types().any(|declared| declared.id == relation.to_type) {
            return Err(unsupported(
                format!(
                    "关系 {} 的目标类型 {} 在 schema 里没有声明",
                    relation.id, relation.to_type
                ),
                "先声明目标类型（或修掉悬空引用）后重新导出",
            ));
        }
        columns.push(column.clone());
    }

    Ok(Table {
        id: type_def.id.clone(),
        header,
        columns,
        constraints: Vec::new(),
    })
}

/// 关系级损失：基数、元数据。
fn note_relation_losses(relation: &RelationDef, sink: &mut LossSink) {
    let fk_form = relation.src_card.max == Some(1);
    let mut cardinality_lossy = false;
    if fk_form {
        // 外键列：src 恰为 0/1 可表达（NULL / NOT NULL）；dst 至多一条可用 UNIQUE 表达。
        match relation.dst_card.max {
            Some(1) | None => {}
            _ => cardinality_lossy = true,
        }
        if relation.dst_card.min >= 1 {
            cardinality_lossy = true;
        }
    } else {
        // 连接表：只能表达「有哪些边」，不能表达每端至少/至多几条。
        if relation.src_card.min >= 1 || relation.src_card.max.is_some() {
            cardinality_lossy = true;
        }
        match relation.dst_card.max {
            Some(1) | None => {}
            _ => cardinality_lossy = true,
        }
        if relation.dst_card.min >= 1 {
            cardinality_lossy = true;
        }
    }
    if cardinality_lossy {
        sink.note("relation-cardinality", Some(&relation.id));
    }
    if relation.acyclic || relation.inverse.is_some() {
        sink.note("relation-metadata", Some(&relation.id));
    }
}

fn note_graph_losses(g: &Graph, schema: &Schema, sink: &mut LossSink) {
    if g.entity_count() > 0 || g.relation_count() > 0 {
        sink.note("instance-data", None);
    }
    if g.assertion_count() > 0 {
        sink.note("assertions", None);
    }
    if schema
        .namespaces()
        .any(|namespace| !namespace.iri_base.is_empty())
    {
        sink.note("namespace-iri-base", None);
    }
    let mut evidence = false;
    let mut temporal = false;
    for id in g.entity_ids() {
        if let Some(entity) = g.entity(id) {
            evidence |= !entity.evidence_refs.is_empty();
            temporal |= entity.temporal != Bitemporal::new();
        }
    }
    for id in g.relation_ids() {
        if let Some(relation) = g.relation(id) {
            evidence |= !relation.evidence_refs.is_empty();
            temporal |= relation.temporal != Bitemporal::new();
        }
    }
    if evidence {
        sink.note("evidence", None);
    }
    if temporal {
        sink.note("temporal", None);
    }
}

/// 约束 → 表级约束体（三态：落地 / 无等价物 / 找不到表列）。
fn place_constraint(table: &Table, constraint: &ConstraintDef) -> Result<Placement, OntoError> {
    let field = constraint.params.first().map(String::as_str);
    let column_exists = |name: &str| table.column_names().any(|column| column == name);
    match constraint.kind {
        ConstraintKind::Require => match field {
            None => Ok(Placement::Unresolved),
            Some(name) if field_is_column(table, name) => Ok(Placement::Placed(format!(
                "CHECK ({} IS NOT NULL)",
                quote_ident(name)?
            ))),
            Some(_) => Ok(Placement::Unresolved),
        },
        ConstraintKind::Unique => match field {
            None => Ok(Placement::Unresolved),
            Some(name) if field_is_column(table, name) => {
                Ok(Placement::Placed(format!("UNIQUE ({})", quote_ident(name)?)))
            }
            Some(_) => Ok(Placement::Unresolved),
        },
        ConstraintKind::Range => {
            let Some(name) = constraint.params.first() else {
                return Ok(Placement::Unresolved);
            };
            if !column_exists(name) {
                return Ok(Placement::Unresolved);
            }
            let min = constraint.params.get(1);
            let max = constraint.params.get(2);
            let mut comparison = Vec::new();
            if let Some(min) = min.filter(|value| !is_unbounded(value)) {
                comparison.push(format!("{} >= {}", quote_ident(name)?, bound_literal(min)?));
            }
            if let Some(max) = max.filter(|value| !is_unbounded(value)) {
                comparison.push(format!("{} <= {}", quote_ident(name)?, bound_literal(max)?));
            }
            if comparison.is_empty() {
                return Ok(Placement::Unresolved);
            }
            Ok(Placement::Placed(format!(
                "CHECK ({})",
                comparison.join(" AND ")
            )))
        }
        ConstraintKind::Enum => {
            if constraint.params.len() < 2 {
                return Ok(Placement::Unresolved);
            }
            let name = &constraint.params[0];
            if !column_exists(name) {
                return Ok(Placement::Unresolved);
            }
            let mut literals = Vec::new();
            for value in &constraint.params[1..] {
                literals.push(quote_text_literal(value)?);
            }
            Ok(Placement::Placed(format!(
                "CHECK ({} IN ({}))",
                quote_ident(name)?,
                literals.join(", ")
            )))
        }
        ConstraintKind::Regex
        | ConstraintKind::Acyclic
        | ConstraintKind::Disjoint
        | ConstraintKind::Cardinality
        | ConstraintKind::NoOverlap => Ok(Placement::Unsupported),
    }
}

/// 谓词参数写的是**裸字段名**（`@lang` 的消费侧契约，`params[0]`），不是限定名；
/// 同时容忍限定名写法（`Type.field` / `ns:Type.field`）。
fn field_is_column(table: &Table, name: &str) -> bool {
    let bare = name
        .rsplit_once('.')
        .map(|(_, tail)| tail)
        .unwrap_or(name);
    table
        .column_names()
        .any(|column| column == bare || column == name)
}
