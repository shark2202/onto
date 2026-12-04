//! SQL DDL 导出（02-设计.md §10.4；判据 04-验收与测试.md AC-08；有损声明 05 Q-08）。
//!
//! # 为什么是自由函数
//!
//! 与 [`jsonld`](crate::jsonld) 同口径（R2）：`onto_core::api::Exporter` 的签名在
//! W2 由 @kernel-api 改定（05 Q-11 裁决 3：改收 `&Graph` 具体类型），跨分支
//! `impl trait` 必然编译失败。本模块只出 [`export_sql_ddl`] 自由函数，接线由 @cli 负责。
//!
//! # 映射表（02 §10.4 的落地细则）
//!
//! | 模型对象 | SQL DDL 表示 |
//! |---|---|
//! | 类型（`TypeDef`） | 一张表；表名 = 类型的**限定名**原样（如 `"pv:Device"`） |
//! | 实体标识 | 保留主键列 `"id"`（`TEXT PRIMARY KEY`） |
//! | 属性（`PropertyDef`） | 一列，列名 = 属性短名原样；数据类型见下表 |
//! | `required` | `NOT NULL` |
//! | `unique` | `UNIQUE` |
//! | `enum_values` | 列级 `CHECK ("col" IN (...))` |
//! | `range` | 列级 `CHECK ("col" >= min AND "col" <= max)`（单端开区间只写一侧） |
//! | 引用型属性（`DataType::Ref`） | 列类型 `TEXT` + `REFERENCES "被引用类型" ("id")` |
//! | 关系（`RelationDef`，`src_card.max == 1`） | 源表上的外键列 `"<关系名>_id"` |
//! | 关系（其余，即源端多值） | 连接表 `"<关系限定名>"`：`"from_id"` / `"to_id"` + 复合主键 |
//! | `dst_card.max == 1` | 外键列/`"to_id"` 上加 `UNIQUE`（每个目标至多一条来源） |
//! | 约束（`ConstraintDef`，可映射的谓词） | 表级 `CONSTRAINT "<约束短名>" CHECK (...)` |
//! | `label` / `description` / 类型种类 / `is_abstract` | 表头 `--` 注释（人可读，机器不可读） |
//!
//! ## 数据类型映射
//!
//! | `DataType` | SQL |
//! |---|---|
//! | `String` / `Enum` / `Ref` | `TEXT` |
//! | `Int` | `INTEGER` |
//! | `Decimal` | `DECIMAL` |
//! | `Bool` | `BOOLEAN` |
//! | `Date` | `DATE` |
//! | `DateTime` | `TIMESTAMP` |
//! | `Duration` | `INTERVAL` |
//! | `Json` | `TEXT`（JSON 文本；结构不校验 ⇒ 有损，见下） |
//! | `List(_)` | `TEXT`（JSON 文本；**多值不可表达** ⇒ 有损，见下） |
//!
//! 全部取**标准 SQL** 关键字，不使用任何数据库的扩展语法（02 §10.4）。
//!
//! # 标识符引用与转义（AC-08 的核心）
//!
//! - 标识符一律用**双引号定界**（[`quote_ident`]），内部 `"` 双写为 `""`。
//!   因此类型名里的引号、分号、反斜杠、SQL 关键字（`order`、`select`……）都不改变
//!   语句结构，也无法越出标识符位置——这是 AC-08「无注入」的机制，不是字符串替换。
//! - 字符串字面量一律用**单引号定界**（[`quote_text_literal`]），内部 `'` 双写为 `''`。
//! - 定界标识符里**不能**安全承载的字符（空名、`U+0000` 及任何 C0/C1 控制字符）
//!   一律返回 `ONTO-EXPORT-001`（带主体与修复提示），**不**做「悄悄删掉」式的净化：
//!   静默改标识符等于导出到一张对不上号的表（R4）。
//! - 区间边界若形如十进制数则原样作数值字面量（严格文法，见 `is_decimal_literal`），
//!   否则退化为字符串字面量——两条路径都只产出字面量，不产出语法成分。
//!
//! # 有损清单（05 Q-08：每个格式一份，写入文件头）
//!
//! 清单的**权威副本**是 [`LOSS_ITEMS`]（代码即文档，两处不会漂移）；导出时它会
//! 原样写进输出文件的头部注释块。清单里每一条**真的发生**时，导出器都会产出一条
//! `ONTO-LINT-008`（warning，02 §9「导出不兼容」）诊断——`ONTO-LINT-008` 此前
//! 只有降级层在报、导出层不报（`tests/fixtures/lint/13-inexpressible.onto` 头注释
//! 第 (3) 条记的就是这个缺口），本模块把它补上：**有损即报，不静默丢**。
//!
//! 未出现在清单里的损失 = 缺陷（不许发生）；清单里声明了但会「无法解析」的
//! 结构（空标识符、控制字符）不走警告而走 `ONTO-EXPORT-001` 错误。
//!
//! # 范围说明（这不是「丢弃」，是 DDL 的用途边界）
//!
//! DDL 只描述**类型层**。实例数据（`Graph.entities` / `relations`）、断言
//! （`Graph.assertions`）、证据（`evidence_refs`）、双时态（`Bitemporal`）、
//! 源位置（`SourceSpan`）、命名空间 `iri_base` 都不在 DDL 的语义范围内；模型里
//! 一旦存在这些内容，导出器**当场报一条** `ONTO-LINT-008` 说明「导出的 DDL 不含
//! 它们」，读者不会误以为导出的东西是全量。
//!
//! # 确定性（02 §11.1、R5）
//!
//! - 表按类型限定名字典序，列按「`"id"` → 属性名 → 外键列名」固定顺序，连接表按
//!   关系限定名字典序；容器全是 `BTreeMap` / `Vec`，与插入顺序无关。
//! - 不写时间戳、不写绝对路径、不生成随机标识、不写自增序号。
//! - 行尾统一 `\n`；同一 `Graph` 两次导出**逐字节相同**（有用例钉住）。
//!
//! # 诊断码（只码在 02 §14.1 的 18 族 + 03 §4 已列码内，R3）
//!
//! - `ONTO-LINT-008`（warning）：清单内的有损项发生（[`LOSS_ITEMS`] 逐条对应）。
//! - `ONTO-EXPORT-001`（error）：模型无法表达为 DDL（空/控制字符标识符、
//!   属性名撞保留列名）。
//! - `ONTO-INTERNAL-001`：序列化类未预期失败。

pub mod ddl;
// 有损账本（清单项 + 收集器 + 文件头块）与 SHACL 导出共用一份实现：两处各写一套
// 必然漂移，而「有损怎么声明、怎么报」只能有一个口径。
pub mod loss;

pub use ddl::{export_sql_ddl, quote_ident, quote_text_literal, SqlDdl};
pub use loss::LossItem;

/// SQL DDL 的有损清单（05 Q-08 的权威副本；顺序即文件头顺序）。
pub const LOSS_ITEMS: &[LossItem] = &[
    LossItem {
        id: "inheritance",
        summary: "继承（TypeDef.parent）不落 DDL：子类型独立成表，没有父子表/单表继承的语义",
    },
    LossItem {
        id: "multi-valued",
        summary: "多值属性（DataType::List）不可表达：列退化为 TEXT 承载 JSON 文本，元素个数与元素类型都不受约束",
    },
    LossItem {
        id: "json-datatype",
        summary: "JSON 属性（DataType::Json）退化为 TEXT：DDL 不校验其内部结构",
    },
    LossItem {
        id: "type-metadata",
        summary: "类型元数据（种类 kind、label、description、is_abstract）只落为 `--` 注释：人可读，机器不可读",
    },
    LossItem {
        id: "abstract-type",
        summary: "抽象类型（is_abstract）没有 DDL 等价物：仍生成表，数据库不阻止它被实例化",
    },
    LossItem {
        id: "relation-cardinality",
        summary: "关系基数的最小值（如 dst 1..*）没有 DDL 等价物：只能表达「至多一个」（NOT NULL / UNIQUE），不能表达「至少一个」",
    },
    LossItem {
        id: "relation-metadata",
        summary: "关系元数据（acyclic、inverse）没有 DDL 等价物：只落为 `--` 注释",
    },
    LossItem {
        id: "constraint-unsupported",
        summary: "该约束谓词没有标准 SQL 等价物（regex / acyclic / disjoint / no_overlap 等）：只落为 `--` 注释",
    },
    LossItem {
        id: "constraint-unresolved",
        summary: "约束无法解析到表/列（目标类型或字段不在 schema 里）：无法生成 CHECK，只落为 `--` 注释",
    },
    LossItem {
        id: "namespace-iri-base",
        summary: "命名空间 iri_base 不落 DDL：表名用类型限定名，IRI 前缀信息没有承载位置",
    },
    LossItem {
        id: "instance-data",
        summary: "实例数据（实体与关系实例）不在 DDL 范围内：导出的 DDL 建的是空表",
    },
    LossItem {
        id: "assertions",
        summary: "断言（Graph.assertions）不在 DDL 范围内",
    },
    LossItem {
        id: "evidence",
        summary: "证据引用（evidence_refs）不在 DDL 范围内",
    },
    LossItem {
        id: "temporal",
        summary: "双时态（valid_from/to、tx_from/to）不在 DDL 范围内：没有系统时间/业务时间列",
    },
    LossItem {
        id: "source-span",
        summary: "源位置（SourceSpan）不在 DDL 范围内",
    },
];

/// 按 `id` 取清单项；`id` 不在清单里即本模块的缺陷（用例钉住全部 id）。
pub fn loss_item(id: &str) -> Option<&'static LossItem> {
    loss::find(LOSS_ITEMS, id)
}

/// 有损清单的文件头注释块（SQL 用 `--` 作注释前导）。
pub(crate) fn loss_header(comment_prefix: &str) -> String {
    loss::header(LOSS_ITEMS, comment_prefix)
}

#[cfg(test)]
mod tests;
