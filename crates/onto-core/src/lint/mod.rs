//! lint —— 维护性规则（02-设计.md §9）。
//!
//! 校验（`constraints` / `evidence`）回答「模型是否合法」，lint 回答「模型是否值得
//! 维护」。因此本模块的诊断**默认不影响退出码**：实开的规则级别全是 `warning` 或
//! `info`，一条 `error` 都不产生（02 §9 表 + §14.3：只有 error 影响退出码，
//! `--strict` 时 warning 升级为 error，升级由调用方用 [`Diagnostic::escalated`] 做）。
//!
//! # 覆盖口径（brief #185 / #232 / AC-16）
//!
//! 02 §9 整表 13 行 = **6 行 v1 实开** + **2 行 v1 退役** + **5 行跨族**：
//!
//! - 实开的 6 个码见 [`LINT_CODES`]；
//! - 跨族的 5 行（`ONTO-REF-001` / `ONTO-CARD-001` / `ONTO-CYCLE-001` /
//!   `ONTO-KEY-001` / `ONTO-EVID-001`）归 [`crate::constraints`] 与 [`crate::evidence`]，
//!   本模块**不重报**（同一现象两条诊断只会稀释信号，见 03 §4「错误码只增不改」与
//!   R3「丢弃必报」的反面：不重复报）；
//! - 退役的 2 个码见 [`RETIRED_CODES`] 与下面「退役规则」一节。
//!
//! [`LINT_CODES`] / [`RETIRED_CODES`] / [`CROSS_FAMILY_CODES`] 把这三条边界写成
//! 可机检的常量（三者两两不交、并集等于 02 §9 表里的 13 个码，有用例断言）。
//!
//! | 规则 | 码 | 级别 | v1 | 本模块的判定口径 |
//! |---|---|---|---|---|
//! | 孤立实体 | `ONTO-LINT-001` | warning | 实开 | 既无出边也无入边，且不被任何断言引用 |
//! | 缺失标签/描述 | `ONTO-LINT-002` | info | 实开 | 类型链上没有人类可读标签属性；或关键实体没给标签值 |
//! | 过期主张 | `ONTO-LINT-003` | warning | **退役** | 不可表达（见下节理由 1） |
//! | 冲突主张 | `ONTO-LINT-004` | warning | 实开 | 同一 `(subject, predicate)` 有 ≥2 个不同值 |
//! | schema 漂移 | `ONTO-LINT-005` | warning | **退役** | 与 `ONTO-REF-001` 重叠（见下节理由 2） |
//! | 未使用类型 | `ONTO-LINT-006` | info | 实开 | 声明后既无实例，也不被父类/关系/引用/约束指向 |
//! | 命名不一致 | `ONTO-LINT-007` | info | 实开 | 同一命名空间内两个名字仅大小写或单复数不同 |
//! | 导出不兼容 | `ONTO-LINT-008` | warning | 实开 | 模型含目标格式**按 02 §10 明确无法表达**的结构 |
//!
//! # 退役规则（`ONTO-LINT-003` / `ONTO-LINT-005`，v1 不开）
//!
//! 依据：**02 §9 表对这两行的「v1 不开」新注**（第 380、382 行）、看板裁决 19
//! （seq #224，一现象一码取更严）+ 裁决 20（seq #225，不可表达）、05 Q-16。
//! 04 §三 AC-16 的口径因此是「实开 + 2 行明确不开」，且明确不开的两行必须报
//! 「不出现」而不是「未观测」。**行数算术**：02 §9 表 13 行 = 跨族 5 + 本模块 8；
//! 退役 2 行 ⇒ **11 行实开 + 2 行明确不开**。（04 §三 现文写「12 行实开」，按 02 §9
//! 表算应为 11；已由 @fixtures 上板（seq #242）请 @lead 裁，本模块按 02 §9 记账。）
//!
//! 1. `ONTO-LINT-003`（过期主张）**不可表达**：DSL 没有业务时间/有效期语法（03 §6.3
//!    只有 `@key` / `@id` / `@unit` / `@deprecated` / `@evidence` / `@status`），
//!    `fixtures/lint/08-expired-claim.onto` 从源文件根本写不出「已过期」，所以该码
//!    在 CLI 级无法触发。要开先给 DSL 加 `validity`/`expiry` 注解（05 Q-16）。
//! 2. `ONTO-LINT-005`（schema 漂移）**与 `ONTO-REF-001` 重叠**：§5.3 是闭世界语义，
//!    「实例用了未声明的类型/属性」已经是 `ONTO-REF-001`（error，有 span）；同一现象
//!    再报一条 `LINT-005`（warning）只会在同一份输出里稀释信号，且把退出码从 1 说成
//!    0。一现象一码，取更严的那个 ⇒ 该现象 **`ONTO-REF-001` 独占**。
//!
//! **不可达**（brief #232 DONE(1)）：两条规则的实现仍留在本文件各自的小节里
//! （`check_expired_claims` / `check_schema_drift`，均**非 `pub`**、标了
//! `#[allow(dead_code)]` 并就地写明退役理由），但
//! [`check_lint_with`] 与 [`check_lint`] **都不调用**它们，`LintOptions::as_of` 传什么
//! 值都不会让 `LINT-003` 出现——这条「传了参数也不产出」的不可达性由用例
//! `lint_retired_codes_are_unreachable_from_every_entry` 断言。留着实现而不是删掉，
//! 是因为两条都只是**等条件**（补时间语法 / 改 REF-001 口径）就能重新接回入口，
//! 删掉等于把判定式一起丢掉。重新启用的唯一合法方式：改 02 §9 表 → 把码从
//! [`RETIRED_CODES`] 移回 [`LINT_CODES`] → 在 [`check_lint_with`] 里接回调用 →
//! 用例同步翻转。**不经这三步就接线 = 绕过规格**。
//!
//! # 三条硬约定
//!
//! 1. **不 impl 任何 `api` trait**（W4 硬规则 R2）：全部对外能力是自由函数，签名与
//!    别人的实现互不牵连。
//! 2. **不造诊断码**（R3）：只产出 [`LINT_CODES`] 里的码。无法判定的情形**不猜**，
//!    见下面「未触发 ≠ 通过」。
//! 3. **确定性**（R5）：容器一律 `BTreeMap` / `BTreeSet` / `Vec` + 显式排序；
//!    诊断顺序 = 规则顺序（001→008 里仍实开的 6 条）+ 规则内按稳定 ID 字典序；不读系统时钟、
//!    不写时间戳、不写绝对路径、不用随机 ID。同一输入两次调用字节相同（有用例断言）。
//!
//! # 未触发 ≠ 通过（04 §5 三态）
//!
//! 有规则需要**模型之外的输入**，缺输入时规则根本不跑，而不是「跑完没发现」：
//!
//! - `ONTO-LINT-008`（导出不兼容）需要目标格式。[`check_lint`] 无目标格式时该规则
//!   **未触发**；要判某个格式请调 [`check_export_compat`]（`onto lint` 没有格式参数，
//!   03 §2.2 只有 `--json/--strict/--level`，因此 CLI 级该行也是「未触发」而不是
//!   「通过」）。
//!
//! 退役的两行**不属于**这一节：它们不是「缺输入所以没跑」，而是**根本不在 v1 口径里**
//! （见上节）。AC-16 对它们判的是「不出现」（`code_absent`），不是「未触发」。
//!
//! # 与上游不同层、同码的两处（如实声明，未在本模块抹平）
//!
//! - `ONTO-LINT-008` 在本模块的口径是「**按 02 §10 逐条列出的、目标格式无法表达的
//!   结构**」（有目标格式输入）。`onto-lang::lower` 另有一条同码用法：把 DSL→内核的
//!   **降级有损**（Q-12 各条）报成 LINT-008 info。两者是不同层的两件事，码相同是
//!   上游现状；本模块不改别人的产出，也不把两者混成一个判据（已上板登记）。
//!   02 §9 给该行的默认级别是 **warning**（`onto-lang::lower` 那条是 info，属它的口径，
//!   不在本模块改）。

use std::collections::{BTreeMap, BTreeSet};

use crate::api::{codes, Diagnostic, Severity, SourceSpan};
use crate::graph::Graph;
use crate::schema::{DataType, PropertyDef, Schema};

// ---------------------------------------------------------------------------
// 覆盖边界（可机检）
// ---------------------------------------------------------------------------

/// v1 **实开**的 6 个码（02 §9 整表 13 行 − 退役 2 行 − 跨族 5 行）。
///
/// 这是 [`check_lint_with`] 唯一被允许产出的码集合。
pub const LINT_CODES: [&str; 6] = [
    codes::LINT_001,
    codes::LINT_002,
    codes::LINT_004,
    codes::LINT_006,
    codes::LINT_007,
    codes::LINT_008,
];

/// v1 **退役**的 2 个码（02 §9 第 380、382 行的「v1 不开」新注；理由见模块文档
/// 「退役规则」一节）。
///
/// 它们仍在 03 §4 码表里（码只增不改，[`default_severity`] 照表给级别），但
/// [`check_lint_with`] **不产出**——传什么选项都不产出，由用例
/// `lint_retired_codes_are_unreachable_from_every_entry` 断言。
pub const RETIRED_CODES: [&str; 2] = [codes::LINT_003, codes::LINT_005];

/// 02 §9 整表里**不属于** lint 的 5 行，归 `constraints` / `evidence`，本模块不重报。
pub const CROSS_FAMILY_CODES: [&str; 5] = [
    codes::REF_001,
    codes::CARD_001,
    codes::CYCLE_001,
    codes::KEY_001,
    codes::EVID_001,
];

/// 「人类可读标签」的属性名候选（02 §9「类型或关键实体没有人类可读标签」）。
///
/// 为什么是属性名而不是 `TypeDef.label`：v1 的 DSL 没有标签注解（03 §6.3 只有
/// `@key` / `@id` / `@unit` / `@deprecated` / `@evidence` / `@status`），文件里
/// **写不出** `TypeDef.label`。若按 `label.is_none()` 判，任何 `.onto` 文件都命中，
/// 规则退化成噪声。AC-16 的正例样本 `tests/fixtures/lint/clean.onto` 自述的判据是
/// 「类型都带人类可读的 `name` 字段」，因此这里以**属性名**为准。
/// 中英文并列：本体的字段名是资产的一部分，中文项目用「名称」不是缺陷。
/// 只认英文会让每个中文类型各报一条 002（实测 28/28），把 info 变成噪声。
pub const LABEL_PROPERTY_NAMES: [&str; 7] =
    ["name", "label", "title", "名称", "标题", "名字", "简称"];

/// 02 §9 表里的默认级别（规则与级别一一对应，`--strict` 由调用方升级）。
///
/// 返回 `None` 表示该码不归 lint 管（含跨族 5 行与任何未列入 03 §4 的码）。
/// 退役的 2 个码仍返回它们的表内级别——**码表口径**（03 §4）与「v1 产不产出」
/// 是两件事；诊断不出现由 [`RETIRED_CODES`] 与入口用例负责，不靠这里返回 `None`
/// 抹平（否则「码表里有、实现里没有」就无法区分「退役」与「漏实现」）。
pub fn default_severity(code: &str) -> Option<Severity> {
    match code {
        codes::LINT_001 => Some(Severity::Warning),
        codes::LINT_002 => Some(Severity::Info),
        codes::LINT_003 => Some(Severity::Warning),
        codes::LINT_004 => Some(Severity::Warning),
        codes::LINT_005 => Some(Severity::Warning),
        codes::LINT_006 => Some(Severity::Info),
        codes::LINT_007 => Some(Severity::Info),
        codes::LINT_008 => Some(Severity::Warning),
        codes::LINT_009 => Some(Severity::Info),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// 导出目标（LINT-008 的输入）
// ---------------------------------------------------------------------------

/// `ONTO-LINT-008` 的判定对象：02 §10 里有「有损声明」的那四个导出格式。
///
/// 只收 §10.1–§10.4：这四节各自明写了「什么无法表达」。§10.5（Mermaid / SVG）没有
/// 有损声明，它是渲染视图（§11），不是导出格式，因此不在此列——**没有声明的有损
/// 不在这里发明**（R3 的反面：不造判据）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExportTarget {
    /// 02 §10.1：主格式，要求同构回读 ⇒ 本期无有损。
    JsonLd,
    /// 02 §10.2：SHACL Core 子集，不支持 SHACL-SPARQL。
    Shacl,
    /// 02 §10.3：继承、关系语义、时间语义有损。
    JsonSchema,
    /// 02 §10.4：继承、多值、开放属性有损。
    SqlDdl,
}

impl ExportTarget {
    /// 命令行 / JSON 里的取值。
    pub fn as_str(self) -> &'static str {
        match self {
            ExportTarget::JsonLd => "jsonld",
            ExportTarget::Shacl => "shacl",
            ExportTarget::JsonSchema => "json_schema",
            ExportTarget::SqlDdl => "sql_ddl",
        }
    }

    /// 解析取值；未知取值返回 `None`（由入口层报用法错误，不在这里猜一个默认格式）。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "jsonld" => Some(ExportTarget::JsonLd),
            "shacl" => Some(ExportTarget::Shacl),
            "json_schema" => Some(ExportTarget::JsonSchema),
            "sql_ddl" => Some(ExportTarget::SqlDdl),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

/// lint 的可选输入。缺项即「该规则未触发」，不是「该规则通过」（见模块文档）。
#[derive(Clone, Copy, Debug, Default)]
pub struct LintOptions<'a> {
    /// 判定「业务有效期已过」的参考时刻，归一化 UTC 文本（`version` 模块口径：
    /// ISO-8601 定长文本的字典序即时间序）。`None` ⇒ `ONTO-LINT-003` 不跑。
    pub as_of: Option<&'a str>,
    /// 判定「导出不兼容」的目标格式。`None` ⇒ `ONTO-LINT-008` 不跑。
    pub export_target: Option<ExportTarget>,
}

impl<'a> LintOptions<'a> {
    /// 空选项：只有 001/002/004/005/006/007 六条规则会跑。
    pub fn new() -> Self {
        Self {
            as_of: None,
            export_target: None,
        }
    }

    /// 指定参考时刻（启用 `ONTO-LINT-003`）。
    pub fn with_as_of(mut self, as_of: &'a str) -> Self {
        self.as_of = Some(as_of);
        self
    }

    /// 指定目标格式（启用 `ONTO-LINT-008`）。
    pub fn with_export_target(mut self, target: ExportTarget) -> Self {
        self.export_target = Some(target);
        self
    }
}

/// 全部可判定的 lint 规则（不传参考时刻与目标格式）。
///
/// 等价于 `check_lint_with(graph, &LintOptions::new())`。诊断顺序固定：
/// `ONTO-LINT-001` → `...-002` → `...-004` → `...-005` → `...-006` → `...-007`，
/// 规则内按稳定 ID 字典序。
pub fn check_lint(graph: &Graph) -> Vec<Diagnostic> {
    check_lint_with(graph, &LintOptions::new())
}

/// 按选项跑 lint；顺序固定为 001→002→004→006→007→008（**退役的 003/005 不在内**）。
///
/// 注意：`options.as_of` 在 v1 **不消费**（`ONTO-LINT-003` 已退役，见模块文档）。
/// 字段与 builder 保留是为了不打破调用方签名；传了也不会多出诊断——这正是
/// 「不可达」的可验证形式。
pub fn check_lint_with(graph: &Graph, options: &LintOptions<'_>) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    out.extend(check_isolated_entities(graph));
    out.extend(check_missing_labels(graph));
    out.extend(check_conflicting_claims(graph));
    out.extend(check_unused_types(graph));
    out.extend(check_naming_consistency(graph));
    if let Some(target) = options.export_target {
        out.extend(check_export_compat(graph, target));
    }
    out
}

// ---------------------------------------------------------------------------
// ONTO-LINT-001 孤立实体
// ---------------------------------------------------------------------------

/// 孤立实体（`ONTO-LINT-001`，warning）：没有任何关系，也未被引用。
///
/// 口径：
/// - 「有任何关系」= 有出边或入边（`Graph::outgoing` / `incoming`，含悬空端点）；
/// - 「被引用」= 有断言的 `subject` 指向它（证据/断言是另一条引用通路，
///   只按邻接表判会把「只在断言里被讨论」的实体误报成孤立）。
///
/// 不判「是不是某类型的唯一实例」：那是取舍，不是文档给的口径。
pub fn check_isolated_entities(graph: &Graph) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        if graph.outgoing(entity_id).next().is_some() || graph.incoming(entity_id).next().is_some()
        {
            continue;
        }
        if graph.assertions().iter().any(|a| a.subject == entity_id) {
            continue;
        }
        out.push(
            diagnostic(
                codes::LINT_001,
                entity_id,
                entity.span.clone(),
                format!(
                    "实体 {entity_id} 是孤立的：它不在任何关系里，也没有被任何断言引用",
                ),
                "补一条关系把它接进图里；若它是废弃数据，删掉实体或把它标进 @deprecated，\
                 别让孤儿节点长期挂在图上",
            ),
        );
    }
    out
}

// ---------------------------------------------------------------------------
// ONTO-LINT-002 缺失标签/描述
// ---------------------------------------------------------------------------

/// 缺失标签/描述（`ONTO-LINT-002`，info）。
///
/// 两级判定（「标签」= [`LABEL_PROPERTY_NAMES`] 里的属性名，理由见该常量文档）：
/// 1. **类型**：类型链（自身 + 祖先）上没有任何标签属性 ⇒ 报一条，subject = 类型 id。
/// 2. **关键实体**：类型链上有标签属性，但该实例没给其中任何一个非空值 ⇒ 报一条。
///    「关键实体」= 参与至少一条关系、或被断言引用、或带 `@key`（有业务键，
///    是稳定标识的载体）。非关键实体不报，避免同一现象在类型与实例两级重复刷屏。
pub fn check_missing_labels(graph: &Graph) -> Vec<Diagnostic> {
    let schema = graph.schema();
    let mut out = Vec::new();

    // 1) 类型层。
    let mut types_without_label: BTreeSet<String> = BTreeSet::new();
    for def in schema.types() {
        if label_properties(schema, &def.id).is_empty() {
            types_without_label.insert(def.id.clone());
            out.push(
                diagnostic(
                    codes::LINT_002,
                    &def.id,
                    def.span.clone(),
                    format!(
                        "类型 {} 没有任何人类可读标签属性（{} 之一）",
                        def.id,
                        LABEL_PROPERTY_NAMES.join(" / ")
                    ),
                    format!(
                        "给 {} 加一个 `name` 之类的字符串字段，评审和报表才有可读的标识",
                        def.id
                    ),
                ),
            );
        }
    }

    // 2) 关键实体层：只对「类型本身有标签属性、但这个实例没给值」的报，不与类型层重复。
    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        let is_key_entity = entity.key.is_some()
            || graph.outgoing(entity_id).next().is_some()
            || graph.incoming(entity_id).next().is_some()
            || graph.assertions().iter().any(|a| a.subject == entity_id);
        if !is_key_entity {
            continue;
        }
        if !entity.labels.is_empty() {
            continue;
        }
        let label_props = label_properties(schema, &entity.type_name);
        if label_props.is_empty() {
            // 类型层已经报过；同一根因不报两次。
            continue;
        }
        let has_value = label_props.iter().any(|name| {
            entity
                .properties
                .get(name)
                .map(|value| !is_blank(value))
                .unwrap_or(false)
        });
        if has_value {
            continue;
        }
        let declared = label_props
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" / ");
        out.push(
            diagnostic(
                codes::LINT_002,
                entity_id,
                entity.span.clone(),
                format!(
                    "关键实体 {entity_id} 没有人类可读标签：类型 {} 声明了 {declared}，\
                     但该实例没给值",
                    entity.type_name
                ),
                "补上标签字段的值；只给键值（如 code/sn）时，评审要反查类型才能读懂这条数据",
            ),
        );
    }

    // 保证两级之间也按类型 → 实体分组（类型在前），且各自字典序（BTreeMap/Set 迭代序）。
    let _ = &types_without_label;
    out
}

/// 类型链上声明的标签属性名，按名字字典序去重。
fn label_properties(schema: &Schema, type_id: &str) -> Vec<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    for def in chain_properties(schema, type_id) {
        if LABEL_PROPERTY_NAMES.contains(&def.name.as_str()) {
            names.insert(def.name.clone());
        }
    }
    names.into_iter().collect()
}

fn is_blank(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// ONTO-LINT-003 过期主张
// ---------------------------------------------------------------------------

/// 过期主张（`ONTO-LINT-003`，warning）：**v1 退役，不在任何入口调用**。
///
/// 为什么退役（02 §9 第 380 行新注 / 裁决 20 = 看板 #225）：DSL 没有时间/有效期语法，
/// `fixtures/lint/08-expired-claim.onto` 从源文件写不出「已过期」，CLI 级不可触发。
/// 要开先给 DSL 加 `validity`/`expiry` 注解（05 Q-16）。
///
/// 判定式（留着是为了「等条件具备就能接回」，不是死代码的道歉）：
/// `valid_to` 是**不含**端点的半开区间上界（02 §3.4），`valid_to <= as_of` 即「已过期」；
/// 比较用归一化 UTC 定长文本的字典序（`version` 模块口径）。
///
/// 重新接线的三步见模块文档「退役规则」；本函数是私有函数，外部无法调用它绕过入口。
#[allow(dead_code)]
fn check_expired_claims(graph: &Graph, as_of: &str) -> Vec<Diagnostic> {
    let as_of = as_of.trim();
    let mut out = Vec::new();
    if as_of.is_empty() {
        return out;
    }

    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        if let Some(valid_to) = expired_at(&entity.temporal.valid_to, as_of) {
            out.push(expired_diagnostic(
                entity_id,
                &valid_to,
                as_of,
                "实体",
                entity.span.clone(),
            ));
        }
    }
    for relation_id in graph.relation_ids() {
        let relation = graph
            .relation(relation_id)
            .expect("relation_ids 与 relations 来自同一张表");
        if let Some(valid_to) = expired_at(&relation.temporal.valid_to, as_of) {
            out.push(expired_diagnostic(
                &relation.id,
                &valid_to,
                as_of,
                "关系实例",
                relation.span.clone(),
            ));
        }
    }
    out
}

#[allow(dead_code)]
fn expired_at(valid_to: &Option<String>, as_of: &str) -> Option<String> {
    let valid_to = valid_to.as_deref()?.trim();
    if valid_to.is_empty() {
        return None;
    }
    if valid_to <= as_of {
        Some(valid_to.to_owned())
    } else {
        None
    }
}

#[allow(dead_code)]
fn expired_diagnostic(
    subject: &str,
    valid_to: &str,
    as_of: &str,
    what: &str,
    span: Option<SourceSpan>,
) -> Diagnostic {
    diagnostic(
        codes::LINT_003,
        subject,
        span,
        format!("{what} {subject} 的业务有效期已过：valid_to={valid_to} ≤ 参考时刻 {as_of}"),
        "要么把 valid_to 改到仍在生效的区间，要么关掉 tx_to 让这条记录退出当前版本；\
         过期记录长期留在当前图里会让读者把历史事实当现状",
    )
}

// ---------------------------------------------------------------------------
// ONTO-LINT-004 冲突主张
// ---------------------------------------------------------------------------

/// 冲突主张（`ONTO-LINT-004`，warning）：同一主体/谓词在同一有效期内有不同值。
///
/// 口径：把 **断言**（`Graph::assertions`）与**实体属性**（`Entity.properties`）放进
/// 同一张 `(subject, predicate) → 值集合` 的表；值集合 ≥2 ⇒ 报**一条**（同一
/// `(subject, predicate)` 只报一次，不按两两组合爆炸）。
///
/// 有效期口径：`Assertion` 没有双时态字段（v1 结构如此），它的有效期视为无界，
/// 因此「同一有效期内」在任何实体有效区间上都成立；实体侧的时间只影响本规则是否
/// 该多报，不影响判定。这条限制写在这里而不是藏起来：等 `Assertion` 带时间后，
/// 这里改成按区间相交分组即可，判定式不变。
pub fn check_conflicting_claims(graph: &Graph) -> Vec<Diagnostic> {
    let mut groups: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();

    for assertion in graph.assertions() {
        groups
            .entry((assertion.subject.clone(), assertion.predicate.clone()))
            .or_default()
            .insert(canonical_value(&assertion.value));
    }
    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        for (name, value) in &entity.properties {
            groups
                .entry((entity_id.to_owned(), name.clone()))
                .or_default()
                .insert(canonical_value(value));
        }
    }

    let mut out = Vec::new();
    for ((subject, predicate), values) in groups {
        if values.len() < 2 {
            continue;
        }
        let span = conflict_span(graph, &subject, &predicate);
        let mut listing: Vec<String> = values.into_iter().collect();
        listing.sort();
        out.push(
            diagnostic(
                codes::LINT_004,
                &subject,
                span,
                format!(
                    "{subject} 的 `{predicate}` 有 {} 个互不相同的值（{}），\
                     而这段有效期内只应有一个",
                    listing.len(),
                    listing.join(" / ")
                ),
                "保留一个值并把其余写进历史（关 tx_to）或补上区分它们的业务时间；\
                 同一期限内的多值会让下游按任意顺序取到不同的结论",
            ),
        );
    }
    out
}

/// 值的规范文本（对象键由 `serde_json` 排序，与插入顺序无关）。
fn canonical_value(value: &serde_json::Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "<不可序列化>".to_owned())
}

/// 冲突诊断的源位置：优先取同一 `(subject, predicate)` 的第一条断言（断言已按
/// `sort_key` 升序，取第一条即确定），否则退回实体的声明位置。
fn conflict_span(graph: &Graph, subject: &str, predicate: &str) -> Option<SourceSpan> {
    if let Some(assertion) = graph
        .assertions()
        .iter()
        .find(|a| a.subject == subject && a.predicate == predicate)
    {
        return assertion.span.clone();
    }
    graph.entity(subject).and_then(|entity| entity.span.clone())
}

// ---------------------------------------------------------------------------
// ONTO-LINT-005 schema 漂移
// ---------------------------------------------------------------------------

/// schema 漂移（`ONTO-LINT-005`，warning）：**v1 退役，不在任何入口调用**。
///
/// 为什么退役（02 §9 第 382 行新注 / 裁决 19 = 看板 #224）：`§5.3` 是闭世界语义，
/// 「实例用了未声明的类型/属性」已经是 `ONTO-REF-001`（error，带 span）；再报一条
/// `LINT-005`（warning）是在同一份输出里对同一现象报两次，并把「这是 error」稀释成
/// 「这是提示」。一现象一码取更严 ⇒ 该现象由 `ONTO-REF-001` 独占。
///
/// 判定式（同上，等条件具备再接回）：只判**属性名**是否在类型链（自身 + 祖先）里声明；
/// 类型未声明、属性值不合法分别归 `ONTO-REF-001` / `ONTO-TYPE-001`，本函数不抢。
///
/// 重新接线的三步见模块文档「退役规则」；本函数是私有函数，外部无法调用它绕过入口。
#[allow(dead_code)]
fn check_schema_drift(graph: &Graph) -> Vec<Diagnostic> {
    let schema = graph.schema();
    let mut out = Vec::new();

    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        // 类型未声明：属 ONTO-REF-001（error）的地盘，不抢。
        if schema.resolve_type(&entity.type_name).is_none() {
            continue;
        }
        let declared: BTreeSet<String> = chain_properties(schema, &entity.type_name)
            .into_iter()
            .map(|def| def.name.clone())
            .collect();
        for name in entity.properties.keys() {
            if declared.contains(name) {
                continue;
            }
            out.push(
                diagnostic(
                    codes::LINT_005,
                    entity_id,
                    entity.span.clone(),
                    format!(
                        "实体 {entity_id} 使用了类型 {} 未声明的属性 `{name}`",
                        entity.type_name
                    ),
                    format!(
                        "在 {} 里声明 `{name}`，或从实例里删掉它；\
                         未声明字段既不受类型/枚举/范围检查保护，也不进导出契约",
                        entity.type_name
                    ),
                ),
            );
        }
    }
    out
}

// ---------------------------------------------------------------------------
// ONTO-LINT-006 未使用类型
// ---------------------------------------------------------------------------

/// 未使用类型（`ONTO-LINT-006`，info）：声明后从未实例化或引用。
///
/// 「被引用」的完整口径（任一即算）：
/// - 有实例（实体或关系实例的 `type_name`）；
/// - 作为某类型的 `parent`；
/// - 作为某关系的 `from_type` / `to_type`；
/// - 作为某属性 `DataType::Ref` / `DataType::Enum` 的目标（含 `list<T>` 内层）；
/// - 作为某约束的 `target`。
///
/// 只对 `TypeDef` 判；`RelationDef` 不是类型，不在本行（02 §9 说的是「未使用类型」）。
pub fn check_unused_types(graph: &Graph) -> Vec<Diagnostic> {
    let schema = graph.schema();
    let used = used_type_ids(graph, schema);

    let mut out = Vec::new();
    for def in schema.types() {
        if used.contains(&def.id) {
            continue;
        }
        out.push(
            diagnostic(
                codes::LINT_006,
                &def.id,
                def.span.clone(),
                format!("类型 {} 声明后从未被实例化，也没有被任何父类、关系、属性或约束引用", def.id),
                "删掉它，或在关系/属性里用起来；未使用的声明会让读者以为模型里真有这类对象",
            ),
        );
    }
    out
}

/// 被引用过的类型 id 集合（口径见 [`check_unused_types`]）。
fn used_type_ids(graph: &Graph, schema: &Schema) -> BTreeSet<String> {
    let mut used: BTreeSet<String> = BTreeSet::new();

    for entity_id in graph.entity_ids() {
        let entity = graph
            .entity(entity_id)
            .expect("entity_ids 与 entities 来自同一张表");
        used.insert(schema.qualify(&entity.type_name));
    }
    for relation_id in graph.relation_ids() {
        let relation = graph
            .relation(relation_id)
            .expect("relation_ids 与 relations 来自同一张表");
        used.insert(schema.qualify(&relation.type_name));
    }
    for def in schema.types() {
        if let Some(parent) = &def.parent {
            used.insert(schema.qualify(parent));
        }
    }
    for def in schema.relations() {
        used.insert(schema.qualify(&def.from_type));
        used.insert(schema.qualify(&def.to_type));
    }
    for def in schema.properties() {
        collect_datatype_refs(&def.datatype, &mut used);
    }
    for constraint in schema.constraints() {
        used.insert(schema.qualify(&constraint.target));
    }
    used
}

fn collect_datatype_refs(datatype: &DataType, out: &mut BTreeSet<String>) {
    match datatype {
        DataType::Ref(name) | DataType::Enum(name) => {
            out.insert(name.clone());
        }
        DataType::List(inner) => collect_datatype_refs(inner, out),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// ONTO-LINT-007 命名不一致
// ---------------------------------------------------------------------------

/// 命名不一致（`ONTO-LINT-007`，info）：同一命名空间内大小写、单复数不一致。
///
/// 口径：同一命名空间（类型 id 里 `:` 之前的部分）内两两比较短名，命中任一即报
/// **一条**（一对名字只报一次）：
/// - **大小写**：`a.to_lowercase() == b.to_lowercase()` 且 `a != b`；
/// - **单复数**：去掉复数后缀后小写形式相同（`devices` ↔ `Device`）。
///
/// subject 取字典序较大的一侧（确定性），message 里两个名字都给。
pub fn check_naming_consistency(graph: &Graph) -> Vec<Diagnostic> {
    let schema = graph.schema();

    // 命名空间 → [(短名, 类型 id)]，都按字典序。
    let mut by_namespace: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for def in schema.types() {
        let namespace = def
            .id
            .split_once(':')
            .map(|(ns, _)| ns.to_owned())
            .unwrap_or_default();
        by_namespace
            .entry(namespace)
            .or_default()
            .insert(def.name.clone(), def.id.clone());
    }

    let mut out = Vec::new();
    for (namespace, names) in by_namespace {
        let names: Vec<(&String, &String)> = names.iter().collect();
        for i in 0..names.len() {
            for j in (i + 1)..names.len() {
                let (left, left_id) = names[i];
                let (right, right_id) = names[j];
                let reason = match naming_reason(left, right) {
                    Some(reason) => reason,
                    None => continue,
                };
                let (subject, other) = if left > right {
                    (left_id, right)
                } else {
                    (right_id, left)
                };
                let span = schema
                    .resolve_type(subject)
                    .and_then(|def| def.span.clone());
                out.push(
                    diagnostic(
                        codes::LINT_007,
                        subject,
                        span,
                        format!(
                            "命名空间 `{namespace}` 里 `{other}` 与 `{subject}` {reason}，\
                             两个名字指的不是同一件事却几乎同形"
                        ),
                        "统一成一种写法（大小写与单复数各只留一种）；\
                         并存会让人按直觉选错类型，也会让导出后的外部标识难以区分",
                    ),
                );
            }
        }
    }
    out
}

/// 两个短名的差异类型；`None` 表示不构成命名不一致。
fn naming_reason(left: &str, right: &str) -> Option<&'static str> {
    if left == right {
        return None;
    }
    if left.to_lowercase() == right.to_lowercase() {
        return Some("只差大小写");
    }
    if same_singular(&left.to_lowercase(), &right.to_lowercase()) {
        return Some("只差单复数");
    }
    None
}

/// 一组复数候选：原名、去 `-s`、去 `-es`（都保留，避免 `devices` 只能去成 `devic`）。
fn singular_candidates(name: &str) -> BTreeSet<String> {
    let mut candidates = BTreeSet::new();
    candidates.insert(name.to_owned());
    for suffix in ["s", "es"] {
        if let Some(stem) = name.strip_suffix(suffix) {
            if stem.len() >= 2 && !stem.is_empty() {
                candidates.insert(stem.to_owned());
            }
        }
    }
    candidates
}

/// 两个名字是否只差单复数（任一复数候选相交即算）。
fn same_singular(left: &str, right: &str) -> bool {
    !singular_candidates(left).is_disjoint(&singular_candidates(right))
}

// ---------------------------------------------------------------------------
// ONTO-LINT-008 导出不兼容
// ---------------------------------------------------------------------------

/// 导出不兼容（`ONTO-LINT-008`，warning）：目标格式按 02 §10 **明写**无法表达的结构。
///
/// 每个格式的判据都直接取自该节原文，不发明新有损：
/// - **jsonld**（§10.1）：要求同构回读 ⇒ 本期**无**有损，恒返回空。
/// - **shacl**（§10.2）：v1 只支持 SHACL Core 子集、不支持 SHACL-SPARQL ⇒
///   双时态与断言没有承载位置。
/// - **json_schema**（§10.3）：「继承、关系语义和时间语义会有损」⇒ 逐条对应。
/// - **sql_ddl**（§10.4）：「继承、多值和开放属性会有损」⇒ 逐条对应。
///
/// 每条诊断 subject 是被点名的那一个结构（类型 / 关系 / 实体 / 断言主体），
/// 便于直接定位，不做「一共 N 处」的聚合（聚合过就没法点回去）。
pub fn check_export_compat(graph: &Graph, target: ExportTarget) -> Vec<Diagnostic> {
    let schema = graph.schema();
    let mut out = Vec::new();

    match target {
        ExportTarget::JsonLd => {
            // 02 §10.1 要求同构回读，没有声明任何有损项。
        }
        ExportTarget::Shacl => {
            for entity_id in graph.entity_ids() {
                let entity = graph
                    .entity(entity_id)
                    .expect("entity_ids 与 entities 来自同一张表");
                if has_temporal(&entity.temporal) {
                    out.push(export_diagnostic(
                        target,
                        entity_id,
                        entity.span.clone(),
                        "实体的双时态".to_owned(),
                        "SHACL Core 没有业务时间/系统时间词汇（02 §10.2 只支持 Core 子集）",
                    ));
                }
            }
            for relation_id in graph.relation_ids() {
                let relation = graph
                    .relation(relation_id)
                    .expect("relation_ids 与 relations 来自同一张表");
                if has_temporal(&relation.temporal) {
                    out.push(export_diagnostic(
                        target,
                        &relation.id,
                        relation.span.clone(),
                        "关系实例的双时态".to_owned(),
                        "SHACL Core 没有业务时间/系统时间词汇（02 §10.2 只支持 Core 子集）",
                    ));
                }
            }
            for assertion in graph.assertions() {
                out.push(export_diagnostic(
                    target,
                    &assertion.subject,
                    assertion.span.clone(),
                    format!("断言 `{}`", assertion.predicate),
                    "SHACL shapes 只描述约束，断言不是约束，没有对应的 shape（02 §10.2）",
                ));
            }
        }
        ExportTarget::JsonSchema => {
            for def in schema.types() {
                if let Some(parent) = &def.parent {
                    out.push(export_diagnostic(
                        target,
                        &def.id,
                        def.span.clone(),
                        format!("继承自 {parent}"),
                        "JSON Schema 没有类型继承（02 §10.3：继承有损）",
                    ));
                }
            }
            for def in schema.relations() {
                out.push(export_diagnostic(
                    target,
                    &def.id,
                    None,
                    format!("关系 {} -> {}", def.from_type, def.to_type),
                    "JSON Schema 只约束单个载荷的形状，关系语义没有承载位置（02 §10.3）",
                ));
            }
            for entity_id in graph.entity_ids() {
                let entity = graph
                    .entity(entity_id)
                    .expect("entity_ids 与 entities 来自同一张表");
                if has_temporal(&entity.temporal) {
                    out.push(export_diagnostic(
                        target,
                        entity_id,
                        entity.span.clone(),
                        "实体的双时态".to_owned(),
                        "JSON Schema 没有时间语义（02 §10.3）",
                    ));
                }
            }
            for relation_id in graph.relation_ids() {
                let relation = graph
                    .relation(relation_id)
                    .expect("relation_ids 与 relations 来自同一张表");
                if has_temporal(&relation.temporal) {
                    out.push(export_diagnostic(
                        target,
                        &relation.id,
                        relation.span.clone(),
                        "关系实例的双时态".to_owned(),
                        "JSON Schema 没有时间语义（02 §10.3）",
                    ));
                }
            }
        }
        ExportTarget::SqlDdl => {
            for def in schema.types() {
                if let Some(parent) = &def.parent {
                    out.push(export_diagnostic(
                        target,
                        &def.id,
                        def.span.clone(),
                        format!("继承自 {parent}"),
                        "一张表一类对象的 DDL 没有继承（02 §10.4：继承有损）",
                    ));
                }
            }
            for def in schema.properties() {
                if matches!(def.datatype, DataType::List(_)) {
                    out.push(export_diagnostic(
                        target,
                        &def.id,
                        def.span.clone(),
                        format!("多值属性 {}（{}）", def.name, def.datatype),
                        "列是一格一值，多值要拆连接表才不丢（02 §10.4：多值有损）",
                    ));
                }
                if matches!(def.datatype, DataType::Json) {
                    out.push(export_diagnostic(
                        target,
                        &def.id,
                        def.span.clone(),
                        format!("开放属性 {}（json）", def.name),
                        "开放式 json 结构无法做成受约束的列（02 §10.4：开放属性有损）",
                    ));
                }
            }
            for def in schema.relations() {
                if def.dst_card.max != Some(1) {
                    out.push(export_diagnostic(
                        target,
                        &def.id,
                        None,
                        format!("多值关系 {}（目标端 {}）", def.name, def.dst_card),
                        "目标端允许多值时，一张外键列放不下，需要连接表（02 §10.4：多值有损）",
                    ));
                }
            }
        }
    }
    out
}

fn export_diagnostic(
    target: ExportTarget,
    subject: &str,
    span: Option<SourceSpan>,
    what: String,
    why: &str,
) -> Diagnostic {
    diagnostic(
        codes::LINT_008,
        subject,
        span,
        format!(
            "导出到 {} 时无法表达：{subject} 的 {what}",
            target.as_str()
        ),
        format!("{why}；导出前先把该结构降级或在有损清单里显式声明，不要静默丢"),
    )
}

fn has_temporal(temporal: &crate::version::Bitemporal) -> bool {
    temporal.valid_from.is_some()
        || temporal.valid_to.is_some()
        || temporal.tx_from.is_some()
        || temporal.tx_to.is_some()
}

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

/// 类型链（自身 + 祖先）上声明的全部属性，按「自身、父、祖父」顺序（链内由
/// [`Schema::properties`] 的字典序决定，不依赖 `HashMap`）。
fn chain_properties<'a>(schema: &'a Schema, type_id: &str) -> Vec<&'a PropertyDef> {
    let chain = crate::constraints::type_chain(schema, type_id);
    schema
        .properties()
        .filter(|def| chain.iter().any(|id| id == &def.owner_type))
        .collect()
}

/// 构造一条 lint 诊断：级别取 [`default_severity`]，带 subject 与 hint。
///
/// 级别**只**从表里取，不在规则里各写一份——否则 02 §9 表和实现对不上时没人发现。
fn diagnostic(
    code: &str,
    subject: &str,
    span: Option<SourceSpan>,
    message: impl Into<String>,
    hint: impl Into<String>,
) -> Diagnostic {
    let severity = default_severity(code).unwrap_or_else(|| {
        // 走到这里说明有人加了一条不在表里的规则（R3：不造码）。编译期常量表
        // 与规则调用点都在本文件里，正常路径不可能命中；真命中就明着报 error，
        // 不静默降级成 info 让门禁变绿。
        Severity::Error
    });
    let mut diagnostic = Diagnostic::new(code, severity, message);
    if !subject.is_empty() {
        diagnostic = diagnostic.with_subject(subject);
    }
    if let Some(span) = span {
        diagnostic = diagnostic.with_span(span);
    }
    diagnostic.with_hint(hint)
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------
// 用例
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Assertion, Entity, RelationInstance};
    use crate::schema::{Cardinality, Namespace, RelationDef, TypeDef, TypeKind};
    use crate::version::Bitemporal;
    use serde_json::{json, Value};

    // ---------------------------------------------------------------- 夹具

    fn string_prop(id: &str, owner: &str, name: &str, required: bool) -> PropertyDef {
        let mut def = PropertyDef::new(id, owner, name, DataType::String);
        def.required = required;
        def.span = Some(SourceSpan::new("model.onto", 4, 3));
        def
    }

    /// 基础 schema：Station(code,name) + Device(sn,name) + located_at。
    fn base_schema() -> Schema {
        let mut schema = Schema::new("pv");
        schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));

        let mut station = TypeDef::new("pv:Station", "Station", TypeKind::Entity);
        station.span = Some(SourceSpan::new("model.onto", 3, 1));
        schema.add_type(station);
        let mut device = TypeDef::new("pv:Device", "Device", TypeKind::Entity);
        device.span = Some(SourceSpan::new("model.onto", 7, 1));
        schema.add_type(device);

        schema.add_property(string_prop("pv:Station.code", "pv:Station", "code", true));
        schema.add_property(string_prop("pv:Station.name", "pv:Station", "name", true));
        schema.add_property(string_prop("pv:Device.sn", "pv:Device", "sn", true));
        schema.add_property(string_prop("pv:Device.name", "pv:Device", "name", true));

        let mut relation =
            RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
        relation.src_card = Cardinality::parse("1..1").unwrap();
        relation.dst_card = Cardinality::parse("0..*").unwrap();
        schema.add_relation(relation);
        schema
    }

    fn entity(
        id: &str,
        type_name: &str,
        key: Option<&str>,
        props: &[(&str, Value)],
    ) -> Entity {
        let mut e = Entity::new(id, type_name);
        e.key = key.map(str::to_owned);
        for (name, value) in props {
            e.properties.insert((*name).to_owned(), value.clone());
        }
        e.span = Some(SourceSpan::new("model.onto", 10, 1));
        e
    }

    fn clean_station() -> Entity {
        entity(
            "pv:Station/ST-001",
            "pv:Station",
            Some("ST-001"),
            &[("code", json!("ST-001")), ("name", json!("海翼光伏"))],
        )
    }

    fn clean_device() -> Entity {
        entity(
            "pv:Device/INV-001",
            "pv:Device",
            Some("INV-001"),
            &[("sn", json!("INV-001")), ("name", json!("一号逆变器"))],
        )
    }

    fn graph_with(schema: Schema, entities: Vec<Entity>) -> Graph {
        let mut graph = Graph::new(schema);
        for e in entities {
            graph.add_entity(e).unwrap();
        }
        graph
    }

    /// 一个「干净」模型：每个类型都有标签属性且实例都给了值、每个实体都在关系里、
    /// 无未声明属性、名字大小写与单复数一致、类型都被实例化。
    fn clean_graph() -> Graph {
        let mut graph = graph_with(base_schema(), vec![clean_station(), clean_device()]);
        graph
            .add_relation(RelationInstance::new(
                "pv:Device/INV-001|located_at|pv:Station/ST-001",
                "pv:located_at",
                "pv:Device/INV-001",
                "pv:Station/ST-001",
            ))
            .unwrap();
        graph
    }

    fn codes_of(diagnostics: &[Diagnostic]) -> Vec<&str> {
        diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    fn only(diagnostics: &[Diagnostic], code: &str) -> Vec<Diagnostic> {
        diagnostics
            .iter()
            .filter(|d| d.code == code)
            .cloned()
            .collect()
    }

    fn subjects_of(diagnostics: &[Diagnostic]) -> Vec<String> {
        diagnostics
            .iter()
            .map(|d| d.subject.clone().unwrap_or_default())
            .collect()
    }

    fn json_bytes(diagnostics: &[Diagnostic]) -> Vec<u8> {
        let values: Vec<Value> = diagnostics.iter().map(Diagnostic::to_json).collect();
        serde_json::to_vec(&values).unwrap()
    }

    // 用例 1：干净模型 → 0 条（AC-16「干净样本无 error」的 crate 级对应物，
    // 而且更严：干净模型连 warning / info 都不该有）。
    #[test]
    fn clean_model_produces_no_diagnostics() {
        let graph = clean_graph();
        let diagnostics = check_lint(&graph);
        assert!(
            diagnostics.is_empty(),
            "干净模型不应有任何 lint: {:?}",
            diagnostics
                .iter()
                .map(|d| (d.code.clone(), d.message.clone()))
                .collect::<Vec<_>>()
        );
    }

    // 用例 2：LINT-001 孤立实体 —— 无关系且无断言引用才报；被断言引用的不报。
    #[test]
    fn lint_001_isolated_entity_only_when_unreferenced() {
        let mut graph = graph_with(
            base_schema(),
            vec![
                clean_station(),
                clean_device(),
                entity(
                    "pv:Station/ST-002",
                    "pv:Station",
                    Some("ST-002"),
                    &[("code", json!("ST-002")), ("name", json!("孤岛站"))],
                ),
            ],
        );
        graph
            .add_relation(RelationInstance::new(
                "pv:Device/INV-001|located_at|pv:Station/ST-001",
                "pv:located_at",
                "pv:Device/INV-001",
                "pv:Station/ST-001",
            ))
            .unwrap();

        let diagnostics = only(&check_lint(&graph), codes::LINT_001);
        assert_eq!(only(&diagnostics, codes::LINT_001).len(), 1);
        assert_eq!(
            subjects_of(&diagnostics),
            vec!["pv:Station/ST-002".to_owned()]
        );
        assert_eq!(diagnostics[0].severity, Severity::Warning);
        assert_eq!(diagnostics[0].span, Some(SourceSpan::new("model.onto", 10, 1)));
        assert!(diagnostics[0].hint.is_some());

        // 同一实体被断言引用后不再算孤立（「也未被引用」的引用通路）。
        graph.add_assertion(Assertion::new(
            "pv:Station/ST-002",
            "name",
            json!("孤岛站"),
        ));
        assert!(only(&check_lint(&graph), codes::LINT_001).is_empty());
    }

    // 用例 3：LINT-002 缺失标签 —— 类型没有标签属性报类型；有标签属性但实例没给值
    // 报实例；都给了就不报（不重复报同一根因）。
    #[test]
    fn lint_002_missing_label_at_type_and_instance() {
        let mut schema = Schema::new("pv");
        schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
        schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
        schema.add_property(string_prop("pv:Station.code", "pv:Station", "code", true));
        schema.add_property(string_prop("pv:Device.sn", "pv:Device", "sn", true));
        schema.add_property(string_prop("pv:Device.name", "pv:Device", "name", false));

        let mut graph = graph_with(
            schema,
            vec![
                entity(
                    "pv:Station/ST-001",
                    "pv:Station",
                    Some("ST-001"),
                    &[("code", json!("ST-001"))],
                ),
                entity(
                    "pv:Device/INV-001",
                    "pv:Device",
                    Some("INV-001"),
                    &[("sn", json!("INV-001"))],
                ),
            ],
        );
        // 关系把两个实体都变成「关键实体」，让实例层判定可达。
        graph
            .add_relation(RelationInstance::new(
                "pv:rel/1",
                "pv:structured_by",
                "pv:Device/INV-001",
                "pv:Station/ST-001",
            ))
            .unwrap();

        let diagnostics = only(&check_lint(&graph), codes::LINT_002);
        // Station 类型无标签属性 → 类型层 1 条；Station 实例因类型层已报而不重复；
        // Device 类型有 name，但 INV-001 没给值 → 实例层 1 条。
        assert_eq!(
            subjects_of(&diagnostics),
            vec!["pv:Station".to_owned(), "pv:Device/INV-001".to_owned()],
            "{diagnostics:?}"
        );
        assert!(diagnostics.iter().all(|d| d.severity == Severity::Info));
    }

    // 用例 4（brief #232 / 裁决 20）：LINT-003 已退役 —— 不可表达。
    // 「不可达」的可验证形式：**传了 as_of 也不产出**，且码表口径（03 §4 级别）不变。
    #[test]
    fn lint_003_retired_is_unreachable() {
        let mut station = clean_station();
        station.temporal = Bitemporal::new().with_valid(
            Some("2024-01-01T00:00:00Z".into()),
            Some("2024-12-31T00:00:00Z".into()),
        );
        let mut graph = graph_with(base_schema(), vec![station, clean_device()]);
        graph
            .add_relation(RelationInstance::new(
                "pv:Device/INV-001|located_at|pv:Station/ST-001",
                "pv:located_at",
                "pv:Device/INV-001",
                "pv:Station/ST-001",
            ))
            .unwrap();

        // 常量边界：在退役集合、不在实开集合。
        assert!(RETIRED_CODES.contains(&codes::LINT_003));
        assert!(!LINT_CODES.contains(&codes::LINT_003));
        // 码表口径（03 §4）不变：退役 ≠ 从码表删掉，级别照给。
        assert_eq!(default_severity(codes::LINT_003), Some(Severity::Warning));

        // 入口 1：check_lint（无选项）。
        assert!(only(&check_lint(&graph), codes::LINT_003).is_empty());
        // 入口 2：check_lint_with —— 旧口径下这三档 as_of 里前两档都会命中。
        for as_of in ["2025-06-01T00:00:00Z", "2024-12-31T00:00:00Z", "   "] {
            let options = LintOptions::new().with_as_of(as_of);
            let hit = only(&check_lint_with(&graph, &options), codes::LINT_003);
            assert!(hit.is_empty(), "as_of={as_of} 仍产出了 LINT-003: {hit:?}");
        }
        // 入口 3：默认选项（check_lint 与 check_lint_with(空) 一致）。
        assert!(only(&check_lint_with(&graph, &LintOptions::new()), codes::LINT_003).is_empty());
    }

    // 用例 5：LINT-004 冲突主张 —— 同一 (subject, predicate) 有两个不同值报**一条**；
    // 值相同时不报；断言与实体属性之间也算冲突。
    #[test]
    fn lint_004_conflicting_claims_one_diagnostic_per_subject_predicate() {
        let mut graph = clean_graph();
        graph.add_assertion(Assertion::new(
            "pv:Station/ST-001",
            "name",
            json!("海翼光伏"),
        ));
        graph.add_assertion(Assertion::new(
            "pv:Station/ST-001",
            "name",
            json!("鹭岛储能"),
        ));
        let diagnostics = only(&check_lint(&graph), codes::LINT_004);
        assert_eq!(diagnostics.len(), 1, "同一 (subject, predicate) 只报一条");
        assert_eq!(
            subjects_of(&diagnostics),
            vec!["pv:Station/ST-001".to_owned()]
        );
        assert_eq!(diagnostics[0].severity, Severity::Warning);
        assert!(diagnostics[0].message.contains("2 个互不相同的值"));

        // 值一致时（断言 + 实体属性同值）不报。
        let mut same = clean_graph();
        same.add_assertion(Assertion::new(
            "pv:Station/ST-001",
            "name",
            json!("海翼光伏"),
        ));
        assert!(only(&check_lint(&same), codes::LINT_004).is_empty());

        // 断言值与实体属性值不同 ⇒ 冲突（跨来源也算同一主体的同一谓词）。
        let mut cross = clean_graph();
        cross.add_assertion(Assertion::new(
            "pv:Station/ST-001",
            "name",
            json!("鹭岛储能"),
        ));
        assert_eq!(only(&check_lint(&cross), codes::LINT_004).len(), 1);
    }

    // 用例 6（brief #232 / 裁决 19）：LINT-005 已退役 —— 与 ONTO-REF-001 重叠。
    // 用旧口径真正命中的样本（类型已声明、属性 colour 未声明）证明它**不再报**。
    #[test]
    fn lint_005_retired_is_unreachable() {
        let drifted = entity(
            "pv:Station/ST-001",
            "pv:Station",
            Some("ST-001"),
            &[
                ("code", json!("ST-001")),
                ("name", json!("海翼光伏")),
                ("colour", json!("blue")),
            ],
        );
        let mut graph = graph_with(base_schema(), vec![drifted, clean_device()]);
        graph
            .add_relation(RelationInstance::new(
                "pv:Device/INV-001|located_at|pv:Station/ST-001",
                "pv:located_at",
                "pv:Device/INV-001",
                "pv:Station/ST-001",
            ))
            .unwrap();

        assert!(RETIRED_CODES.contains(&codes::LINT_005));
        assert!(!LINT_CODES.contains(&codes::LINT_005));
        assert_eq!(default_severity(codes::LINT_005), Some(Severity::Warning));

        // 同一现象：lint 侧一条 005 都不产（该现象归 ONTO-REF-001，error，带 span）。
        assert!(only(&check_lint(&graph), codes::LINT_005).is_empty());
        assert!(
            !codes_of(&check_lint(&graph)).contains(&codes::LINT_005),
            "退役码不该出现在输出里"
        );
        // 传满选项也不产（退役不是「缺输入未触发」）。
        for target in [ExportTarget::SqlDdl, ExportTarget::JsonLd] {
            let options = LintOptions::new()
                .with_as_of("2030-01-01T00:00:00Z")
                .with_export_target(target);
            assert!(only(&check_lint_with(&graph, &options), codes::LINT_005).is_empty());
        }
    }

    // 用例 6b（brief #232）：退役不可达的**全域**自证 + 三集合边界自洽。
    // 模块文档「退役规则」一节点名的用例就是这一个。
    #[test]
    fn lint_retired_codes_are_unreachable_from_every_entry() {
        // 三集合互不相交、并集 = 02 §9 表的 13 行。
        let own: BTreeSet<&str> = LINT_CODES.iter().copied().collect();
        let retired: BTreeSet<&str> = RETIRED_CODES.iter().copied().collect();
        let cross: BTreeSet<&str> = CROSS_FAMILY_CODES.iter().copied().collect();
        assert_eq!(own.len(), 6, "实开 6 个码");
        assert_eq!(retired.len(), 2, "退役 2 个码");
        assert!(own.is_disjoint(&retired), "实开/退役 重叠: {own:?} ∩ {retired:?}");
        assert!(own.is_disjoint(&cross), "实开/跨族 重叠");
        assert!(retired.is_disjoint(&cross), "退役/跨族 重叠");
        let union: BTreeSet<&str> = own.union(&retired).copied().collect::<BTreeSet<_>>()
            .union(&cross)
            .copied()
            .collect();
        assert_eq!(union.len(), 13, "02 §9 整表 13 行: {union:?}");

        // 一张把所有实开规则都点着的图：过期实体（003 旧口径）+ 漂移属性（005 旧口径）
        // + 冲突断言（004）+ 孤立实体（001）+ 断言（008 的 shacl 口径）。
        let mut expired = entity(
            "pv:Station/ST-OLD",
            "pv:Station",
            Some("ST-OLD"),
            &[("code", json!("ST-OLD"))],
        );
        expired.temporal = Bitemporal::new().with_valid(
            Some("2020-01-01T00:00:00Z".into()),
            Some("2020-12-31T00:00:00Z".into()),
        );
        let drifted = entity(
            "pv:Station/ST-001",
            "pv:Station",
            Some("ST-001"),
            &[
                ("code", json!("ST-001")),
                ("name", json!("海翼光伏")),
                ("colour", json!("blue")),
            ],
        );
        let mut graph = graph_with(base_schema(), vec![expired, drifted, clean_device()]);
        for (from, to) in [
            ("pv:Device/INV-001", "pv:Station/ST-001"),
            ("pv:Device/INV-001", "pv:Station/ST-OLD"),
        ] {
            graph
                .add_relation(RelationInstance::new(
                    format!("{from}|located_at|{to}"),
                    "pv:located_at",
                    from,
                    to,
                ))
                .unwrap();
        }
        graph.add_assertion(Assertion::new("pv:Device/INV-001", "name", json!("甲")));
        graph.add_assertion(Assertion::new("pv:Device/INV-001", "name", json!("乙")));

        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut check = |diagnostics: Vec<Diagnostic>| {
            for diagnostic in diagnostics {
                assert!(
                    !retired.contains(diagnostic.code.as_str()),
                    "退役码被产出: {} —— {}",
                    diagnostic.code,
                    diagnostic.message
                );
                assert!(
                    own.contains(diagnostic.code.as_str()),
                    "越界码: {}",
                    diagnostic.code
                );
                seen.insert(diagnostic.code.clone());
            }
        };
        check(check_lint(&graph));
        for as_of in ["2030-01-01T00:00:00Z", "2020-12-31T00:00:00Z"] {
            for target in [
                ExportTarget::JsonLd,
                ExportTarget::Shacl,
                ExportTarget::JsonSchema,
                ExportTarget::SqlDdl,
            ] {
                check(check_lint_with(
                    &graph,
                    &LintOptions::new().with_as_of(as_of).with_export_target(target),
                ));
            }
        }
        // 至少真跑出了东西（否则「一个退役码都没产出」是空判据）。
        assert!(!seen.is_empty(), "控制组：这张图必须触发至少一个实开码");
    }

    // 用例 7：LINT-006 未使用类型 —— 无实例且无引用的报；被引用（Ref / 关系端点 /
    // 父类 / 约束 target）的不报。
    #[test]
    fn lint_006_unused_type_skips_referenced_types() {
        let mut schema = base_schema();
        schema.add_type(TypeDef::new("pv:Meter", "Meter", TypeKind::Entity));
        schema.add_property(string_prop("pv:Meter.id", "pv:Meter", "id", true));
        schema.add_type(TypeDef::new("pv:Gateway", "Gateway", TypeKind::Entity));

        let diagnostics = only(&check_lint(&graph_with(schema.clone(), Vec::new())), codes::LINT_006);
        let subjects = subjects_of(&diagnostics);
        assert!(subjects.contains(&"pv:Meter".to_owned()), "{subjects:?}");
        assert!(subjects.contains(&"pv:Gateway".to_owned()), "{subjects:?}");
        assert!(diagnostics.iter().all(|d| d.severity == Severity::Info));

        // Meter 被一个引用型属性指向 ⇒ 不再报；Gateway 仍报。
        let mut referenced = schema.clone();
        let mut link = PropertyDef::new(
            "pv:Station.meter",
            "pv:Station",
            "meter",
            DataType::Ref("pv:Meter".into()),
        );
        link.required = false;
        referenced.add_property(link);
        let after = subjects_of(&only(
            &check_lint(&graph_with(referenced, Vec::new())),
            codes::LINT_006,
        ));
        assert!(!after.contains(&"pv:Meter".to_owned()), "{after:?}");
        assert!(after.contains(&"pv:Gateway".to_owned()), "{after:?}");
    }

    // 用例 8：LINT-007 命名不一致 —— 大小写与单复数各报一条，一对名字只报一次。
    #[test]
    fn lint_007_naming_consistency_reports_case_and_plural() {
        let mut schema = Schema::new("pv");
        for (id, name) in [
            ("pv:Device", "Device"),
            ("pv:devices", "devices"),
            ("pv:Alarm", "Alarm"),
            ("pv:alarm", "alarm"),
        ] {
            schema.add_type(TypeDef::new(id, name, TypeKind::Entity));
        }
        let diagnostics = only(&check_lint(&graph_with(schema, Vec::new())), codes::LINT_007);
        assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
        assert!(diagnostics.iter().all(|d| d.severity == Severity::Info));
        let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert!(
            messages.iter().any(|m| m.contains("只差单复数")),
            "{messages:?}"
        );
        assert!(
            messages.iter().any(|m| m.contains("只差大小写")),
            "{messages:?}"
        );
        // 一对名字只报一次。
        let subjects = subjects_of(&diagnostics);
        let unique: BTreeSet<&String> = subjects.iter().collect();
        assert_eq!(unique.len(), subjects.len(), "{subjects:?}");
    }

    // 用例 9：LINT-008 导出不兼容 —— jsonld 恒空（§10.1 无有损），json_schema 命中
    // 关系语义，sql_ddl 命中多值关系，shacl 命中断言。
    #[test]
    fn lint_008_export_compat_follows_section_10() {
        // jsonld：02 §10.1 要求同构回读 ⇒ 无有损。
        assert!(check_export_compat(&clean_graph(), ExportTarget::JsonLd).is_empty());

        // json_schema：关系语义有损。
        let json_schema = check_export_compat(&clean_graph(), ExportTarget::JsonSchema);
        assert!(
            json_schema
                .iter()
                .all(|d| d.code == codes::LINT_008 && d.severity == Severity::Warning),
            "{json_schema:?}"
        );
        assert!(
            subjects_of(&json_schema).contains(&"pv:located_at".to_owned()),
            "{json_schema:?}"
        );

        // sql_ddl：多值关系有损（dst_card 0..*）。
        let sql = check_export_compat(&clean_graph(), ExportTarget::SqlDdl);
        assert!(sql.iter().any(|d| d.message.contains("多值关系")), "{sql:?}");

        // shacl：断言有损。
        let mut with_assertion = clean_graph();
        with_assertion.add_assertion(Assertion::new(
            "pv:Station/ST-001",
            "name",
            json!("海翼光伏"),
        ));
        let shacl = check_export_compat(&with_assertion, ExportTarget::Shacl);
        assert!(shacl.iter().any(|d| d.message.contains("断言")), "{shacl:?}");

        // 目标格式解析：未知取值返回 None，不猜默认。
        assert_eq!(ExportTarget::parse("jsonld"), Some(ExportTarget::JsonLd));
        assert_eq!(ExportTarget::parse("sql_ddl"), Some(ExportTarget::SqlDdl));
        assert_eq!(ExportTarget::parse("mermaid"), None);
        for target in [
            ExportTarget::JsonLd,
            ExportTarget::Shacl,
            ExportTarget::JsonSchema,
            ExportTarget::SqlDdl,
        ] {
            assert_eq!(ExportTarget::parse(target.as_str()), Some(target));
        }
    }

    // 用例 10：级别表与 02 §9 逐条一致（AC-16 的「默认级别符合 lint 表」），
    // 且 lint 永不产出 error（默认不阻断导出/提交）。退役的 2 行级别照给（码表口径）。
    #[test]
    fn lint_severities_match_section_9_table() {
        use Severity::{Info, Warning};
        let expected: [(&str, Severity); 8] = [
            (codes::LINT_001, Warning),
            (codes::LINT_002, Info),
            (codes::LINT_003, Warning),
            (codes::LINT_004, Warning),
            (codes::LINT_005, Warning),
            (codes::LINT_006, Info),
            (codes::LINT_007, Info),
            (codes::LINT_008, Warning),
        ];
        for (code, severity) in expected {
            assert_eq!(default_severity(code), Some(severity), "{code}");
        }
        // 跨族 5 行不归本模块（不重报）。
        for code in CROSS_FAMILY_CODES {
            assert_eq!(default_severity(code), None, "{code} 不属 lint");
        }
        // 8 条里一条 error 都没有。
        assert!(expected.iter().all(|(_, s)| *s != Severity::Error));
        // 表与常量集合一致（双向）：8 行 = 实开 6 + 退役 2（brief #232）。
        let table: BTreeSet<&str> = expected.iter().map(|(c, _)| *c).collect();
        let listed: BTreeSet<&str> = LINT_CODES
            .iter()
            .chain(RETIRED_CODES.iter())
            .copied()
            .collect();
        assert_eq!(table, listed);
        // 实开集合里一条 error 都没有（退役的也不影响这条）。
        assert_eq!(LINT_CODES.len(), 6);
        assert_eq!(RETIRED_CODES.len(), 2);
    }

    // 用例 11：确定性 —— 同一图两次调用逐字节相同（R5），顺序固定（规则 001→008
    // + 规则内字典序）。
    #[test]
    fn lint_is_deterministic_and_order_is_stable() {
        let mut entities = vec![clean_station(), clean_device()];
        for i in 0..3 {
            entities.push(entity(
                &format!("pv:Station/S-{i}"),
                "pv:Station",
                None,
                &[("code", json!(format!("S-{i}"))), ("colour", json!("blue"))],
            ));
        }
        let mut graph = graph_with(base_schema(), entities);
        graph
            .add_relation(RelationInstance::new(
                "pv:Device/INV-001|located_at|pv:Station/ST-001",
                "pv:located_at",
                "pv:Device/INV-001",
                "pv:Station/ST-001",
            ))
            .unwrap();
        let options = LintOptions::new()
            .with_as_of("2030-01-01T00:00:00Z")
            .with_export_target(ExportTarget::SqlDdl);

        let first = check_lint_with(&graph, &options);
        let second = check_lint_with(&graph, &options);
        assert_eq!(json_bytes(&first), json_bytes(&second), "两次运行必须逐字节相同（R5）");

        // 规则顺序单调不减：001 → 008。
        let codes_in_order = codes_of(&first);
        let mut last_rule = 0u32;
        for code in &codes_in_order {
            let rule: u32 = code
                .trim_start_matches("ONTO-LINT-")
                .parse()
                .expect("码形如 ONTO-LINT-NNN");
            assert!(rule >= last_rule, "规则顺序被打乱: {codes_in_order:?}");
            last_rule = rule;
        }
        // 同一规则内 subject 字典序（用实开码 001：005 已退役，见 brief #232）。
        // 这三台站不在任何关系里 ⇒ 001 命中三条，正好检验规则内排序。
        let drift: Vec<String> = subjects_of(&only(&first, codes::LINT_001));
        assert!(drift.len() >= 2, "控制组：需要 ≥2 条同规则诊断才验得出排序: {drift:?}");
        let mut sorted = drift.clone();
        sorted.sort();
        assert_eq!(drift, sorted, "{drift:?}");
    }

    // 用例 12：只产出 8 个 lint 码，一个跨族码都不产（覆盖边界），
    // 且每条诊断都带 subject 与 hint（可定位、可修）。
    #[test]
    fn lint_only_emits_its_own_codes_with_subject_and_hint() {
        let mut entities = vec![clean_station(), clean_device()];
        entities.push(entity("pv:Station/LONE", "pv:Station", None, &[]));
        entities.push(entity(
            "pv:Device/INV-002",
            "pv:Device",
            Some("INV-002"),
            &[
                ("sn", json!("INV-002")),
                ("name", json!("二号逆变器")),
                ("colour", json!("blue")),
            ],
        ));
        let mut graph = graph_with(base_schema(), entities);
        graph
            .add_relation(RelationInstance::new(
                "pv:Device/INV-001|located_at|pv:Station/ST-001",
                "pv:located_at",
                "pv:Device/INV-001",
                "pv:Station/ST-001",
            ))
            .unwrap();
        graph.add_assertion(Assertion::new("pv:Device/INV-001", "name", json!("甲")));
        graph.add_assertion(Assertion::new("pv:Device/INV-001", "name", json!("乙")));

        let options = LintOptions::new()
            .with_as_of("2030-01-01T00:00:00Z")
            .with_export_target(ExportTarget::SqlDdl);
        let diagnostics = check_lint_with(&graph, &options);
        assert!(!diagnostics.is_empty());
        for diagnostic in &diagnostics {
            assert!(
                LINT_CODES.contains(&diagnostic.code.as_str()),
                "越界码: {}",
                diagnostic.code
            );
            assert!(
                !CROSS_FAMILY_CODES.contains(&diagnostic.code.as_str()),
                "重报了跨族码: {}",
                diagnostic.code
            );
            assert_eq!(
                Some(diagnostic.severity),
                default_severity(&diagnostic.code),
                "级别与 02 §9 表不一致: {}",
                diagnostic.code
            );
            assert!(
                diagnostic.subject.is_some(),
                "{} 缺 subject",
                diagnostic.code
            );
            assert!(diagnostic.hint.is_some(), "{} 缺 hint", diagnostic.code);
            assert!(!diagnostic.message.is_empty());
        }
    }

    // 用例 13：LintOptions 的默认值 —— check_lint == check_lint_with(空选项)（入口一致性），
    // 且退役的 003/005 在任何选项下都不出现（brief #232：退役 ≠ 缺输入）。
    #[test]
    fn lint_options_default_matches_check_lint() {
        let drifted = entity(
            "pv:Station/ST-001",
            "pv:Station",
            Some("ST-001"),
            &[
                ("code", json!("ST-001")),
                ("name", json!("海翼光伏")),
                ("colour", json!("blue")),
            ],
        );
        let mut graph = graph_with(base_schema(), vec![drifted, clean_device()]);
        graph
            .add_relation(RelationInstance::new(
                "pv:Device/INV-001|located_at|pv:Station/ST-001",
                "pv:located_at",
                "pv:Device/INV-001",
                "pv:Station/ST-001",
            ))
            .unwrap();

        let plain = check_lint(&graph);
        let explicit = check_lint_with(&graph, &LintOptions::new());
        assert_eq!(json_bytes(&plain), json_bytes(&explicit));
        assert!(only(&plain, codes::LINT_003).is_empty());
        assert!(only(&plain, codes::LINT_008).is_empty()); // 无目标格式 ⇒ 008 未触发
        assert!(only(&plain, codes::LINT_005).is_empty()); // 退役：不是未触发，是 v1 不开
    }
}
