//! `Schema` → JSON Schema draft 2020-12（02-设计.md §10.3；判据 04 AC-23）。
//!
//! 映射表、有损清单、确定性与诊断码归属见 [`super`]（`jsonschema` 模块文档）。
//! 本文件只守两条线：
//!
//! 1. **产物是构造出来的 JSON 值，不是拼出来的文本**——因此引号、反斜杠、控制字符、
//!    中文、`~`/`/`（JSON Pointer 转义）都不会改变文档结构；「可被 JSON 解析器加载」
//!    是构造的必然结果，不是用例碰巧通过。
//! 2. **有损不静默**——清单里每一项真的发生时都产一条 `ONTO-LINT-008`；空标识符
//!    无法承载（JSON 属性名空串等于对不上号）时走 `ONTO-EXPORT-001`，不做净化。

use std::io::Write;

use onto_core::api::{codes, Diagnostic, OntoError};
use onto_core::schema::{ConstraintKind, DataType, PropertyDef, Schema, TypeDef, TypeKind};
use serde_json::{json, Map, Value};

use crate::sql::loss::LossSink;

use super::{loss_header, LOSS_ITEMS};

/// `$defs` 的 JSON Pointer 前导（`$ref` 用它拼）。
pub const DEFS_POINTER: &str = "#/$defs/";
/// draft 2020-12 的 `$schema` 取值（固定字符串，不是从网络取的）。
pub const DRAFT_2020_12: &str = "https://json-schema.org/draft/2020-12/schema";

/// 一次导出的结果：写出的字节数 + 有损诊断。
///
/// 文档本身写进了调用方给的 `Write`（CLI 要把它落到 `--out` 指向的文件），因此这里
/// 只回字节数与诊断。与 [`crate::sql::SqlDdl`] / [`crate::shacl::Shacl`] 同一条纪律：
/// 诊断必须跟结果一起交出去，**不提供**只取字节数、丢掉诊断的入口。
#[derive(Clone, Debug)]
pub struct JsonSchemaDoc {
    bytes: usize,
    diagnostics: Vec<Diagnostic>,
}

impl JsonSchemaDoc {
    /// 写出的字节数（UTF-8；`--json` 的 `bytes` 字段直接用它）。
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// 有损诊断（`ONTO-LINT-008` warning，按首次发生顺序）。
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// 显式交出诊断（拆开后调用方仍然拿着它，不会被静默丢弃）。
    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }
}

/// 把 `Schema` 导出为 JSON Schema（draft 2020-12）并写进 `out`。
///
/// 根文档形状（键序由 `serde_json` 的字典序给出，确定性见模块文档）：
///
/// ```text
/// {
///   "$comment":  <有损清单文本>,          // JSON 没有注释，文件头落在这里
///   "$defs":     { "<类型限定名>": <object schema>, ... },
///   "$schema":   "https://json-schema.org/draft/2020-12/schema",
///   "anyOf":     [ {"$ref": "#/$defs/<类型限定名>"}, ... ]   // 只有具体类型
///   "title":     "onto 模型载荷",
///   "x-onto-default-namespace": "<默认命名空间>",
///   "x-onto-format": "jsonschema",
///   "x-onto-loss": [ {"id": .., "summary": ..}, ... ]        // 机器可读的清单副本
/// }
/// ```
///
/// 没有声明任何具体类型时根是 `{"not": {}}`（拒绝一切载荷）——不写 `"anyOf": []`，
/// 那是**非法** schema（`anyOf` 要求至少一项），也绝不假装「什么都能通过」。
pub fn export_jsonschema(schema: &Schema, out: &mut dyn Write) -> Result<JsonSchemaDoc, OntoError> {
    let (document, diagnostics) = build_document(schema)?;
    let mut text = serde_json::to_string_pretty(&document)
        .map_err(|e| internal(format!("JSON Schema 序列化失败：{e}")))?;
    text.push('\n');
    out.write_all(text.as_bytes())
        .map_err(|e| internal(format!("JSON Schema 写入失败：{e}")))?;
    Ok(JsonSchemaDoc {
        bytes: text.len(),
        diagnostics,
    })
}

/// 生成文档值 + 有损诊断（不写端，便于用例直接断言结构）。
fn build_document(schema: &Schema) -> Result<(Value, Vec<Diagnostic>), OntoError> {
    let mut sink = LossSink::new(LOSS_ITEMS);
    let required_from_constraints = required_from_constraints(schema, &mut sink);

    let mut defs: Map<String, Value> = Map::new();
    let mut any_of: Vec<Value> = Vec::new();
    for type_def in schema.types() {
        ensure_identifier(&type_def.id, "类型名")?;
        let definition = type_definition(type_def, schema, &required_from_constraints, &mut sink)?;
        let pointer = format!("{DEFS_POINTER}{}", pointer_token(&type_def.id));
        defs.insert(pointer_token(&type_def.id), definition);
        if !type_def.is_abstract {
            any_of.push(json!({ "$ref": pointer }));
        }
    }

    // 属性所属类型不在 schema 里 ⇒ 它不会出现在任何 $defs 的 properties 下。
    for property in schema.properties() {
        if schema.resolve_type(&property.owner_type).is_none() {
            sink.note("reference-unresolved", Some(&property.id));
        }
    }
    // 关系没有单载荷承载位置：每条各报一条（逐条点名，不做「一共 N 处」的聚合）。
    for relation in schema.relations() {
        ensure_identifier(&relation.id, "关系名")?;
        sink.note("relation-semantics", Some(&relation.id));
    }
    // 命名空间 IRI 只作标识、不落产物；模型级损失，报一次即可。
    if schema.namespaces().any(|namespace| !namespace.iri_base.is_empty()) {
        sink.note("namespace-iri-base", None);
    }

    let mut root: Map<String, Value> = Map::new();
    root.insert("$comment".to_owned(), Value::String(loss_header()));
    root.insert("$schema".to_owned(), Value::String(DRAFT_2020_12.to_owned()));
    root.insert("$defs".to_owned(), Value::Object(defs));
    if any_of.is_empty() {
        // 无具体类型 ⇒ 没有任何合法载荷。`not: {}` 是合法写法；`anyOf: []` 不是。
        root.insert("not".to_owned(), json!({}));
    } else {
        root.insert("anyOf".to_owned(), Value::Array(any_of));
    }
    root.insert(
        "title".to_owned(),
        Value::String("onto 模型载荷（单个对象的形状）".to_owned()),
    );
    root.insert(
        "x-onto-default-namespace".to_owned(),
        Value::String(schema.default_namespace().to_owned()),
    );
    root.insert(
        "x-onto-format".to_owned(),
        Value::String("jsonschema".to_owned()),
    );
    root.insert("x-onto-loss".to_owned(), loss_annotation());

    Ok((Value::Object(root), sink.into_diagnostics()))
}

/// 清单项的机器可读副本（`[{"id":..,"summary":..}]`，顺序 = [`LOSS_ITEMS`] 顺序）。
fn loss_annotation() -> Value {
    Value::Array(
        LOSS_ITEMS
            .iter()
            .map(|item| json!({ "id": item.id, "summary": item.summary }))
            .collect(),
    )
}

/// `require` 约束 → 必填集合。`(所属类型限定名, 属性短名) → 约束 id`。
///
/// 只映射 `require`：它的语义就是「必填」，JSON Schema 有直接对应。其余谓词
/// （unique/range/enum/cardinality/regex/acyclic/disjoint/no_overlap）是跨对象或
/// 跨图的断言，单载荷 schema 无等价物 ⇒ 逐条报 `constraint-unsupported`（不静默）。
///
/// 字段解析不到已声明属性时**不猜**：报 `reference-unresolved`（前端 `ONTO-REF-001`
/// 已就该约束报过；这里只是「它没有落到 schema 里」的逐格式回声）。
fn required_from_constraints(
    schema: &Schema,
    sink: &mut LossSink,
) -> std::collections::BTreeMap<(String, String), String> {
    let mut required = std::collections::BTreeMap::new();
    for constraint in schema.constraints() {
        match constraint.kind {
            ConstraintKind::Require => {
                let field = constraint.params.first().cloned().unwrap_or_default();
                let owner = schema.qualify(&constraint.target);
                let declared = schema
                    .properties_of(&owner)
                    .any(|property| property.name == field);
                if declared {
                    required.insert((owner, field), constraint.id.clone());
                } else {
                    sink.note("reference-unresolved", Some(&constraint.id));
                }
            }
            _ => sink.note("constraint-unsupported", Some(&constraint.id)),
        }
    }
    required
}

/// 一个类型的 `object` schema。
fn type_definition(
    type_def: &TypeDef,
    schema: &Schema,
    required_from_constraints: &std::collections::BTreeMap<(String, String), String>,
    sink: &mut LossSink,
) -> Result<Value, OntoError> {
    let mut object: Map<String, Value> = Map::new();
    object.insert("type".to_owned(), Value::String("object".to_owned()));

    let mut properties: Map<String, Value> = Map::new();
    let mut required: Vec<Value> = Vec::new();
    for property in schema.properties_of(&type_def.id) {
        ensure_identifier(&property.name, "属性名")?;
        // 同一类型下两个属性短名相同：JSON 对象的键唯一，保留第一个（字典序在前），
        // 另一个必须报出来——静默合并取值域等于把校验放宽。
        if properties.contains_key(&property.name) {
            sink.note("property-name-collision", Some(&property.id));
            continue;
        }
        let is_required = property.required
            || required_from_constraints.contains_key(&(type_def.id.clone(), property.name.clone()));
        properties.insert(
            property.name.clone(),
            property_schema(property, is_required, sink),
        );
        if is_required {
            required.push(Value::String(property.name.clone()));
        }
    }
    object.insert("properties".to_owned(), Value::Object(properties));
    if !required.is_empty() {
        object.insert("required".to_owned(), Value::Array(required));
    }
    // `unevaluatedProperties: false` 而不是 `additionalProperties: false`：后者看不见
    // `allOf` 里父类型声明的属性，会把合法载荷判红（draft 2020-12 的语义差别）。
    object.insert("unevaluatedProperties".to_owned(), json!(false));

    if let Some(parent) = &type_def.parent {
        sink.note("inheritance", Some(&type_def.id));
        match schema.resolve_type(parent) {
            Some(resolved) => {
                let pointer = format!("{DEFS_POINTER}{}", pointer_token(&resolved.id));
                object.insert("allOf".to_owned(), json!([{ "$ref": pointer }]));
            }
            None => sink.note("reference-unresolved", Some(&type_def.id)),
        }
    }

    if type_def.is_abstract {
        sink.note("abstract-type", Some(&type_def.id));
        object.insert("x-onto-abstract".to_owned(), json!(true));
    }
    if type_def.kind != TypeKind::Entity {
        sink.note("type-metadata", Some(&type_def.id));
    }
    object.insert(
        "x-onto-kind".to_owned(),
        Value::String(type_def.kind.as_str().to_owned()),
    );
    let title = type_def.label.clone().unwrap_or_else(|| type_def.id.clone());
    object.insert("title".to_owned(), Value::String(title));
    if let Some(description) = &type_def.description {
        sink.note("type-metadata", Some(&type_def.id));
        object.insert(
            "description".to_owned(),
            Value::String(description.clone()),
        );
    }
    Ok(Value::Object(object))
}

/// 一个属性的 schema（含 nullable、enum、range、unit、有损诊断）。
fn property_schema(property: &PropertyDef, required: bool, sink: &mut LossSink) -> Value {
    let nullable = !required;
    let mut object = match datatype_schema(&property.datatype, property, nullable, sink) {
        Value::Object(map) => map,
        other => {
            let mut map = Map::new();
            map.insert("allOf".to_owned(), json!([other]));
            map
        }
    };
    apply_range(&mut object, property, sink);
    if property.unique {
        sink.note("unique-key", Some(&property.id));
    }
    if let Some(unit) = &property.unit {
        sink.note("type-metadata", Some(&property.id));
        object.insert("x-onto-unit".to_owned(), Value::String(unit.clone()));
    }
    Value::Object(object)
}

/// 数据类型 → schema 片段。`nullable` 只作用于**本层**（`list<T>` 的元素不接受 `null`：
/// 模型没有「可空元素」这个概念，凭空加一条就是把校验放宽）。
fn datatype_schema(
    datatype: &DataType,
    property: &PropertyDef,
    nullable: bool,
    sink: &mut LossSink,
) -> Value {
    let mut object = Map::new();
    match datatype {
        DataType::String => insert_type(&mut object, "string", nullable),
        DataType::Int => insert_type(&mut object, "integer", nullable),
        DataType::Decimal => insert_type(&mut object, "number", nullable),
        DataType::Bool => insert_type(&mut object, "boolean", nullable),
        DataType::Date => {
            insert_type(&mut object, "string", nullable);
            object.insert("format".to_owned(), Value::String("date".to_owned()));
            sink.note("format-annotation-only", Some(&property.id));
        }
        DataType::DateTime => {
            insert_type(&mut object, "string", nullable);
            object.insert("format".to_owned(), Value::String("date-time".to_owned()));
            sink.note("format-annotation-only", Some(&property.id));
        }
        DataType::Duration => {
            insert_type(&mut object, "string", nullable);
            object.insert("format".to_owned(), Value::String("duration".to_owned()));
            sink.note("format-annotation-only", Some(&property.id));
        }
        DataType::Json => {
            // 空 schema：任意 JSON 都通过（含 null，因此 nullable 无需再表达）。
            sink.note("json-datatype", Some(&property.id));
        }
        DataType::Enum(name) => {
            insert_type(&mut object, "string", nullable);
            if property.enum_values.is_empty() {
                sink.note("enum-unbound", Some(&property.id));
                object.insert("x-onto-enum-type".to_owned(), Value::String(name.clone()));
            } else {
                let mut values: Vec<Value> = property
                    .enum_values
                    .iter()
                    .map(|value| Value::String(value.clone()))
                    .collect();
                if nullable {
                    values.push(Value::Null);
                }
                object.insert("enum".to_owned(), Value::Array(values));
            }
        }
        DataType::Ref(target) => {
            insert_type(&mut object, "string", nullable);
            object.insert("x-onto-ref".to_owned(), Value::String(target.clone()));
            sink.note("reference-unresolved", Some(&property.id));
        }
        DataType::List(inner) => {
            match nullable {
                true => object.insert("type".to_owned(), json!(["array", "null"])),
                false => object.insert("type".to_owned(), json!("array")),
            };
            object.insert(
                "items".to_owned(),
                datatype_schema(inner, property, false, sink),
            );
        }
    }
    Value::Object(object)
}

fn insert_type(object: &mut Map<String, Value>, name: &str, nullable: bool) {
    let value = if nullable {
        json!([name, "null"])
    } else {
        json!(name)
    };
    object.insert("type".to_owned(), value);
}

/// 区间 → `minimum` / `maximum`（只对数值类型），原始文本永远留在 `x-onto-range`。
///
/// JSON Schema 的 `minimum`/`maximum` 只作用于数值实例；把字符串边界写成数值会
/// 静默改变语义，把非数值边界丢掉又不留痕——两种都不做：非数值/非数值类型 ⇒
/// 报 `range-bound-non-numeric`，只留注解。
fn apply_range(object: &mut Map<String, Value>, property: &PropertyDef, sink: &mut LossSink) {
    let Some(range) = &property.range else {
        return;
    };
    let mut raw: Map<String, Value> = Map::new();
    if let Some(min) = &range.min {
        raw.insert("min".to_owned(), Value::String(min.clone()));
    }
    if let Some(max) = &range.max {
        raw.insert("max".to_owned(), Value::String(max.clone()));
    }
    object.insert("x-onto-range".to_owned(), Value::Object(raw));

    let numeric = matches!(property.datatype, DataType::Int | DataType::Decimal);
    if !numeric {
        sink.note("range-bound-non-numeric", Some(&property.id));
        return;
    }
    let integer_only = matches!(property.datatype, DataType::Int);
    for (keyword, bound) in [
        ("minimum", range.min.as_ref()),
        ("maximum", range.max.as_ref()),
    ] {
        let Some(bound) = bound else { continue };
        match numeric_bound(bound, integer_only) {
            Some(number) => {
                object.insert(keyword.to_owned(), Value::Number(number));
            }
            None => sink.note("range-bound-non-numeric", Some(&property.id)),
        }
    }
}

/// 边界文本 → JSON 数值。严格十进制文法 + 有限值 + （整数类型时）整数值。
fn numeric_bound(raw: &str, integer_only: bool) -> Option<serde_json::Number> {
    if !crate::sql::ddl::is_decimal_literal(raw) {
        return None;
    }
    // JSON 数值不允许前导 `+`（`is_decimal_literal` 允许），否则会白报有损。
    let normalized = raw.strip_prefix('+').unwrap_or(raw);
    let value: Value = serde_json::from_str(normalized).ok()?;
    let number = value.as_f64()?;
    if !number.is_finite() {
        return None;
    }
    if integer_only && number.fract() != 0.0 {
        return None;
    }
    serde_json::Number::from_f64(number)
}

/// JSON Pointer 的分段转义（RFC 6901：先 `~`→`~0`，再 `/`→`~1`）。
///
/// 类型限定名里的 `/` 很常见（IRI 形式的 id），不转义会把 `$ref` 指到错误的分段。
fn pointer_token(id: &str) -> String {
    id.replace('~', "~0").replace('/', "~1")
}

/// 空标识符 ⇒ `ONTO-EXPORT-001`（不静默净化）。
fn ensure_identifier(raw: &str, what: &str) -> Result<(), OntoError> {
    if !raw.is_empty() {
        return Ok(());
    }
    Err(OntoError::new(
        codes::EXPORT_001,
        format!("JSON Schema 导出遇到空{what}：JSON 属性名承载空标识等于导出一张对不上号的 schema"),
    )
    .with_hint("给该结构补一个非空名字后重新导出（本导出器不做静默净化）"))
}

fn internal(message: String) -> OntoError {
    OntoError::new(codes::INTERNAL_001, message)
}
