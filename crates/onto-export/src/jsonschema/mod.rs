//! JSON Schema（draft 2020-12）导出（02-设计.md §10.3；判据 04 AC-23；承诺 01 R-07）。
//!
//! # 为什么是自由函数
//!
//! 与 [`jsonld`](crate::jsonld) / [`sql`](crate::sql) / [`shacl`](crate::shacl) 同口径：
//! 本模块只出 [`export_jsonschema`]，`--format jsonschema` 的 CLI 接线归 @cli。
//! 入参是 `&Schema` 而不是 `&Graph`：JSON Schema 描述的是**单个载荷的形状**，
//! 类型层（types/properties）就是它的全部输入；实例、断言、双时态都不在这个格式的
//! 语义范围内（02 §10.3「不作为本体语义的完整表达」）。
//!
//! # 映射表
//!
//! | 模型对象 | JSON Schema（draft 2020-12）表示 |
//! |---|---|
//! | 类型（`TypeDef`） | `$defs["<限定名>"]` 一个 `object` schema |
//! | 自身属性（`PropertyDef`） | `properties["<属性短名>"]` |
//! | `required: true`（或 `require` 约束解析到该属性） | 写进 `required`，且类型**不含** `null` |
//! | `required: false` | 类型写成 `["<t>", "null"]`（**nullable 有对应**） |
//! | `enum_values` | `enum`（可空时并入 `null`） |
//! | `range` | `minimum` / `maximum`（仅数值类型）+ `x-onto-range` 保留原始文本 |
//! | `unique` | 无单载荷等价物 ⇒ 清单项 `unique-key` |
//! | `unit` / `label` / `description` | `x-onto-unit` / `title` / `description` 注解 |
//! | 继承（`TypeDef.parent`） | `allOf: [{"$ref": 父类型}]` + `unevaluatedProperties: false` |
//! | `is_abstract` | 仍生成 `$defs`，但从根 `anyOf` 排除（不可实例化无法表达 ⇒ 清单项） |
//! | 关系（`RelationDef`） | 无承载位置 ⇒ 清单项 `relation-semantics` |
//! | 根文档 | `anyOf` 指向全部**具体**类型的 `$ref`（不是 `oneOf`：继承会让子类型同时命中父子两条） |
//!
//! ## 数据类型映射
//!
//! | `DataType` | JSON Schema |
//! |---|---|
//! | `String` / `Enum` / `Ref` | `string` |
//! | `Int` | `integer` |
//! | `Decimal` | `number` |
//! | `Bool` | `boolean` |
//! | `Date` / `DateTime` / `Duration` | `string` + `format` (`date` / `date-time` / `duration`) ⇒ 清单项 `format-annotation-only` |
//! | `Json` | 空 schema（任意 JSON）⇒ 清单项 `json-datatype` |
//! | `List(T)` | `{"type": "array", "items": <T>}`（可空时 `["array","null"]`） |
//! | `Ref(T)` | `string` + `x-onto-ref`（目标存在性/类型不校验 ⇒ 清单项 `reference-unresolved`） |
//!
//! # 合法性与可加载性（AC-23）
//!
//! 产物是**一个 JSON 对象**，不是拼出来的文本：`serde_json::Value` → `to_string_pretty`。
//! 因此「能被 JSON 解析器加载」由构造保证；「是 draft 2020-12 的合法 schema」由
//! `"$schema": "https://json-schema.org/draft/2020-12/schema"` 声明，并用**真正的
//! 校验器**验证（本机 `python3 -c "import jsonschema"` = 4.25.1，取证命令见
//! 看板 handoff #282：`Draft202012Validator.check_schema` + `validate` 双跑）。
//! 判据**不得**用正则解析产物（04 §一 第 6 条）。
//!
//! # 确定性（02 §11.1、R4）
//!
//! - `$defs` 与 `properties` 的键来自 `BTreeMap` 迭代（限定名字典序），`required`
//!   数组同序；`anyOf` 顺序 = 类型限定名字典序。
//! - `serde_json` 的 `Map` 是 `BTreeMap`（工作区**故意不启用** `preserve_order`，见
//!   根 `Cargo.toml`），因此键序 = 字典序，与插入顺序无关。
//! - 不写时间戳、不写绝对路径、不生成随机标识；行尾统一 `\n`，缩进 `2` 空格。
//! - 同一 `Schema` 两次导出**逐字节相同**（有用例钉住）。
//!
//! # 诊断码（只码在 02 §14.1 的 18 族 + 03 §4 已列码内，R3）
//!
//! - `ONTO-LINT-008`（warning）：清单内的有损项发生（[`LOSS_ITEMS`] 逐条对应）。
//! - `ONTO-EXPORT-001`（error）：空标识符（类型名 / 属性名 / 关系名）——JSON 属性名
//!   承载空标识等于导出一张对不上号的 schema，**不做静默净化**。
//! - `ONTO-INTERNAL-001`：序列化类未预期失败（`serde_json` 失败、写端失败）。
//!
//! # 已知边界（如实写在模块里，而不是只写在汇报里）
//!
//! 清单项 `time-semantics` 是**构造性声明**：本模块只收 `&Schema`，看不到 `Graph`
//! 层的 `Bitemporal`，因此它**无法**在导出时被观测到、也就不会在导出时逐实例报
//! `ONTO-LINT-008`。逐实例的那一份由 `onto-core` 的 lint（`check_export_compat`
//! 的 `ExportTarget::JsonSchema` 分支）负责。这条边界不靠「我以为」推断：
//! 该 lint 分支的原文就在 `crates/onto-core/src/lint/mod.rs`（对本模块是 LOCK，
//! 不归我改）。

pub mod export;
// 有损账本与 SQL / SHACL 共用同一份实现（`crate::sql::loss`）：三处各写一套必然漂移，
// 而「有损怎么声明、怎么报」只能有一个口径。
pub use crate::sql::LossItem;
pub use export::{export_jsonschema, JsonSchemaDoc, DEFS_POINTER, DRAFT_2020_12};

// `crate::sql::loss` 的别名：本模块只借它的函数，不接管它的路径。
use crate::sql::loss as sql_loss;

/// JSON Schema 的有损清单（05 Q-08 的权威副本；顺序即文件头顺序）。
///
/// 「真的发生时」→ 一条 `ONTO-LINT-008`；`time-semantics` 是唯一例外，理由见模块文档。
pub const LOSS_ITEMS: &[LossItem] = &[
    LossItem {
        id: "inheritance",
        summary: "继承（TypeDef.parent）折叠成 allOf + $ref：父类型属性会带进来，但「父类型载荷接受子类型实例」的多态、抽象与字段覆盖语义丢失",
    },
    LossItem {
        id: "relation-semantics",
        summary: "关系（RelationDef）没有承载位置：JSON Schema 只约束单个载荷的形状，边的存在性、方向与两端基数都不在产物里",
    },
    LossItem {
        id: "time-semantics",
        summary: "双时态（valid_from/to、tx_from/to）没有承载位置；本导出器只收 &Schema、看不到 Graph 层时态，逐实例的 ONTO-LINT-008 由 onto-core lint 的 check_export_compat(JsonSchema) 报",
    },
    LossItem {
        id: "unique-key",
        summary: "唯一性（ONTO-KEY-001）没有单载荷等价物：JSON Schema 校验一个对象，不校验一组对象之间的键唯一",
    },
    LossItem {
        id: "enum-unbound",
        summary: "声明为枚举但未给出取值域（enum_values 为空）：只能校验 string，取值域不受约束",
    },
    LossItem {
        id: "reference-unresolved",
        summary: "引用解析不到：引用型属性（Ref）只落成字符串（带 x-onto-ref 注解，不校验目标存在或所属类型）；继承的父类型、require 约束点名的字段若不在 schema 里，对应结构（allOf / required）不写（ONTO-REF-001 的这一面未覆盖）",
    },
    LossItem {
        id: "range-bound-non-numeric",
        summary: "区间边界不可写成 JSON 数值（非数值字面量，或属性不是数值类型）：不写 minimum/maximum，原始文本只留在 x-onto-range 注解里",
    },
    LossItem {
        id: "json-datatype",
        summary: "JSON 属性（DataType::Json）落成空 schema：只要求是合法 JSON，内部结构不受约束",
    },
    LossItem {
        id: "format-annotation-only",
        summary: "date/datetime/duration 以 string + format 承载：draft 2020-12 默认的 format 词汇只是注解、不强制校验（要强制需实现开启 format-assertion 词汇）",
    },
    LossItem {
        id: "abstract-type",
        summary: "抽象类型（is_abstract）仍生成 $defs，但从根 anyOf 排除：JSON Schema 没有「不可实例化」的表达力，引用它的载荷不会被拒",
    },
    LossItem {
        id: "type-metadata",
        summary: "类型/属性的元数据（kind、label、description、unit）只落为 title/description/x-onto-* 注解：校验器不据此约束",
    },
    LossItem {
        id: "constraint-unsupported",
        summary: "约束定义（ConstraintDef）除 require 外不落 JSON Schema：unique/range/enum/cardinality/regex/acyclic/disjoint/no_overlap 是跨对象或跨图的断言，单载荷 schema 无等价物",
    },
    LossItem {
        id: "namespace-iri-base",
        summary: "命名空间 iri_base 不落 JSON Schema：本导出器不写 $id（也不造占位域名），命名空间的 IRI 标识没有承载位置",
    },
    LossItem {
        id: "property-name-collision",
        summary: "同一类型下两个属性用了同一个短名：JSON 对象的键唯一，只能保留一个（不静默合并取值域）",
    },
];

/// 按 `id` 取清单项；`id` 不在清单里即本模块的缺陷（用例钉住全部 id）。
pub fn loss_item(id: &str) -> Option<&'static LossItem> {
    sql_loss::find(LOSS_ITEMS, id)
}

/// 有损清单的文件头文本。JSON 没有注释，写进根对象的 `$comment`（键序即文件头：
/// `$comment` 在 `serde_json` 的字典序里排第一）。
pub(crate) fn loss_header() -> String {
    sql_loss::header(LOSS_ITEMS, "")
}

#[cfg(test)]
mod tests;
