//! lowering：把 AST 降级成 onto-core 的 [`Schema`](onto_core::schema::Schema) 与
//! [`Graph`](onto_core::graph::Graph)。
//!
//! 依据：看板 #33（接缝提案）+ #37（裁决）+ 05-追踪矩阵与路线图.md §四 Q-12
//! （已接受的 10 条已知有损 + 本模块新增第 11 条 (k)，见看板 W2-lang note）。
//!
//! 两段式：`to_schema` 先出结构层，`to_graph` 再出实例层——实体的稳定标识依赖 schema
//! 的命名空间解析（02-设计.md §3.2 规则 1），所以不能一次出 Graph。
//!
//! # 硬规则：丢弃必报诊断（brief #45 / R3）
//!
//! 任何被**丢弃**或**压扁**的信息都产出一条 [`Diagnostic`]，不静默。每条有损诊断的
//! message 带 `[Q-12(<项>)]` 标记，按 Q-12 的 (a)-(k) 逐条对照，测试与审计可用
//! [`loss_tag`] 抽取。
//!
//! 粒度：结构性损失（对全部声明成立）每次调用报**一条**，并在 message 里带上受影响
//! 的条数——聚合不等于压缩，计数让丢失量可见；数据级损失（某个 enum / 注解 /
//! import / decimal 值 / 实体标识 / 关系推断）**逐条**报，一条不吞。
//!
//! # W2d：三处接缝缺口已落地，损失项随之收窄
//!
//! W2c 之后 `onto_core` 有了 `Schema.properties`（裁决 4）、`Graph.assertions`
//! （裁决 5）与 `TypeDef`/`PropertyDef` 的 `span: Option<SourceSpan>`，因此：
//!
//! - 原 (c) `Assertions`（断言不落 Graph）**不再是损失**：`to_graph` 逐条降级成
//!   [`onto_core::graph::Assertion`]，`Graph::assertions()` 里真能查到。
//! - 原 (l) `PropertyIndex`（属性定义无处安放）**不再是损失**：`to_schema` 用
//!   `Schema::add_property` 全量注册，`Schema::property(s)` 里真能查到。
//! - (a) `DeclSpan` 收窄：类型与属性的声明位置现在随 `Schema` 传递，只有
//!   `RelationDef`/`ConstraintDef` 仍没有 `span` 字段。
//!
//! 这三处若哪天又退回去，[`loss_tag`] 的测试会立刻红（不许静默退回有损）。
//!
//! # 诊断码（R2：不许自造码）
//!
//! 有损项复用 03-接口与命令.md §4 已列的 [`codes::LINT_008`]（「目标格式无法表达该
//! 结构」），级别取 [`Severity::Warning`]。
//!
//! 为什么是 warning 而不是 info（裁决 8 / 05 Q-14）：03 §4 与 02 §14.1 的码表把
//! `ONTO-LINT-008` 定成 **warning**，且「一码一级别」——级别由码表决定，任何实现都
//! 不许自定 info。噪音（任何真实模型都会命中若干条已知有损）用**显示层**解决
//! （05 Q-14）：`onto eval/validate/lint` 默认只输出 error，warning 要 `--level` 才看得见
//! —— 那是 CLI 侧的口径（W2f-cli），本模块只负责「级别跟随码表」，不自定。
//! `--strict` 把 warning 升级成 error 是 02 §14.3 规定的语义，不是 LINT-008 该回避的东西。
//!
//! 真要换码/换级别，只改 [`LOSS_CODE`] 与 [`LOSS_SEVERITY`] 两个常量；用例
//! `loss_severity_matches_the_code_registry` 把它们钉在 `onto_core` 的码表上
//! （一码一级别，不是本模块自己的口味）。
//!
//! # 确定性（brief #45 / R4）
//!
//! 本模块只用 `Vec`（AST 声明顺序）与 `BTreeMap`/`BTreeSet`；不写时间戳、不写绝对
//! 路径、不生成随机 ID、不用 `HashMap` 迭代序。同输入两次降级的
//! `Schema`/`Graph`/诊断序列完全相同。

use onto_core::api::{codes, Diagnostic, Severity, SourceSpan};

use crate::parser::{Card, Value};
use crate::resolver::Symbols;
use crate::parser::Ast;

pub mod to_graph;
pub mod to_schema;

pub use to_graph::to_graph;
pub use to_schema::{params_of, to_properties, to_schema};

/// 未声明 `namespace` 时的确定性兜底前缀。
///
/// DSL 允许整份文件不写 `namespace`（02 §4.2 语法里 namespace 是可选的）；此时裸名
/// 需要一个前缀，取这个常量而不是空串或文件名，保证同输入同输出、且不把绝对路径
/// 带进模型。
pub const DEFAULT_NAMESPACE: &str = "onto";

/// 有损降级诊断复用的码（03 §4 `ONTO-LINT-008`：目标格式无法表达该结构）。
pub const LOSS_CODE: &str = codes::LINT_008;

/// 有损降级诊断的级别。
///
/// 必须等于 `onto_core::diagnostics::registry` 里 `ONTO-LINT-008` 的
/// `default_severity`（裁决 8：一码一级别，不许自定 info）；用例
/// `loss_severity_matches_the_code_registry` 用码表反向钉住本常量。
pub const LOSS_SEVERITY: Severity = Severity::Warning;

/// 05 Q-12 登记的已知有损项，逐项一条。
///
/// 标记字母与 05 §四 Q-12 的行文对应；(k) 为本波新增（见看板 W2-lang note）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Loss {
    /// (a) 声明级 span：`RelationDef`/`ConstraintDef` 没有 `span` 字段（类型/属性已有）。
    DeclSpan,
    /// (b) enum 无独立类型身份，成员表压扁进 `PropertyDef.enum_values`。
    EnumIdentity,
    /// (d) 注解只做白名单映射，其余丢弃。
    Annotations,
    /// (e) `import` 折叠成 `Namespace`，iri_base 只能合成。
    Imports,
    /// (f) `Predicate` 压扁成 `ConstraintDef.params` 的扁平字符串。
    PredicateParams,
    /// (g) `RelationDef.inverse` 恒 `None`；`acyclic` 双写。
    ConstraintIdentity,
    /// (h) 值转入 `serde_json::Value` 的有损（decimal 保原始文本、int 超界退字符串）。
    ValuePrecision,
    /// (i) 默认命名空间是单值，多 namespace 时裸名只能落第一个。
    DefaultNamespace,
    /// (j) 实体既无 `@id` 也无 `@key`，标识只能退回声明名。
    EntityId,
    /// (k) 关系实例只能从引用型属性推断（0 匹配 / 歧义都不落图）。
    RelationInference,
}

impl Loss {
    /// Q-12 的项标记。
    ///
    /// W2d 起 (c) 与 (l) 已被真实字段消化（`Graph.assertions`、`Schema.properties`），
    /// 故标记集合是 `a b d e f g h i j k` —— 字母不重编，留出 (c)/(l) 的考古位置，
    /// 免得历史看板与文档里的 `Q-12(c)` 指到别的项上。
    pub fn tag(self) -> &'static str {
        match self {
            Loss::DeclSpan => "a",
            Loss::EnumIdentity => "b",
            Loss::Annotations => "d",
            Loss::Imports => "e",
            Loss::PredicateParams => "f",
            Loss::ConstraintIdentity => "g",
            Loss::ValuePrecision => "h",
            Loss::DefaultNamespace => "i",
            Loss::EntityId => "j",
            Loss::RelationInference => "k",
        }
    }

    /// 一句话说明丢了什么。
    pub fn title(self) -> &'static str {
        match self {
            Loss::DeclSpan => "关系/约束的声明位置无法随 Schema 传递",
            Loss::EnumIdentity => "enum 没有独立类型身份",
            Loss::Annotations => "注解只做白名单映射",
            Loss::Imports => "import 折叠成命名空间",
            Loss::PredicateParams => "约束谓词压扁成扁平字符串参数",
            Loss::ConstraintIdentity => "逆关系/无环关系身份降级",
            Loss::ValuePrecision => "值的有损转换",
            Loss::DefaultNamespace => "默认命名空间只有一个",
            Loss::EntityId => "实体标识只能退回声明名",
            Loss::RelationInference => "关系实例只能从引用型属性推断",
        }
    }

    /// W2d 起已被真实字段消化、不再产出的历史项标记（供审计核对「真的没再报」）。
    ///
    /// (c) = 断言不落 Graph（`Graph.assertions` 落地）、(l) = 属性定义无处安放
    /// （`Schema.properties` 落地）。
    pub const RETIRED_TAGS: [&'static str; 2] = ["c", "l"];

    /// 本项使用的诊断码（当前统一是 [`LOSS_CODE`]）。
    pub fn code(self) -> &'static str {
        LOSS_CODE
    }
}

/// 造一条有损诊断：`message` 带 `[Q-12(<项>)]` 标记，`hint` 放细节与修复方向。
pub fn loss(
    item: Loss,
    span: Option<SourceSpan>,
    subject: Option<String>,
    detail: impl Into<String>,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        LOSS_CODE,
        LOSS_SEVERITY,
        format!("有损降级 [Q-12({})]: {}", item.tag(), item.title()),
    )
    .with_hint(detail);
    if let Some(subject) = subject {
        diagnostic = diagnostic.with_subject(subject);
    }
    if let Some(span) = span {
        diagnostic = diagnostic.with_span(span);
    }
    diagnostic
}

/// 从一条诊断里抽 Q-12 项标记（不是有损诊断则返回 `None`）。
///
/// 判据是 message 里的 `[Q-12(<项>)]` 标记，而不是自由文本匹配——标记由 [`loss`]
/// 唯一产生，是给测试与审计用的机器可读锚点。
pub fn loss_tag(diagnostic: &Diagnostic) -> Option<&str> {
    if diagnostic.code != LOSS_CODE {
        return None;
    }
    let rest = diagnostic.message.split("[Q-12(").nth(1)?;
    let (tag, tail) = rest.split_once(')')?;
    if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    if !tail.starts_with("]:") {
        return None;
    }
    Some(tag)
}

/// 全部有损项标记，按出现顺序（去重后升序由调用方决定）。
pub fn loss_tags(diagnostics: &[Diagnostic]) -> Vec<&str> {
    diagnostics.iter().filter_map(loss_tag).collect()
}

/// 缺省命名空间：取 `namespace` 声明的第一个，没有则用 [`DEFAULT_NAMESPACE`]。
pub(crate) fn default_namespace(ast: &Ast, symbols: &Symbols) -> String {
    symbols
        .namespace
        .clone()
        .or_else(|| ast.namespaces.first().map(|n| n.name.clone()))
        .unwrap_or_else(|| DEFAULT_NAMESPACE.to_string())
}

/// 把 DSL 的限定名 `pv.Device` 转成模型里的限定名 `pv:Device`；裸名套默认命名空间。
///
/// 与 [`Schema::qualify`] 互补：那个只认 `:`，这个负责 `.` → `:` 的一步。
pub fn qualify(default_ns: &str, name: &str) -> String {
    if let Some((prefix, rest)) = name.split_once('.') {
        format!("{prefix}:{rest}")
    } else if name.contains(':') {
        name.to_string()
    } else {
        format!("{default_ns}:{name}")
    }
}

/// 限定名的短名部分（`pv:Device` → `Device`，`ops.device` → `device`）。
pub fn short_name(name: &str) -> &str {
    let after_dot = name.rsplit('.').next().unwrap_or(name);
    after_dot.rsplit(':').next().unwrap_or(after_dot)
}

/// 限定名的命名空间部分（`pv:Device` → `pv`）；无前缀则返回空串。
pub fn namespace_of(qualified: &str) -> &str {
    match qualified.split_once(':') {
        Some((prefix, _)) => prefix,
        None => "",
    }
}

/// DSL 没有 iri_base 语法（02 §3.1 `Namespace.iri_base` 无处落），用确定性合成值。
///
/// 合成而不是留空：留空会让 `{iri_base}/{type}/{key}` 变成 `/Device/D1`（02 §3.2 规则 4），
/// 下游导出会出无效 IRI。合成值不含时间戳、不含路径，可复现。
pub(crate) fn synth_iri_base(prefix: &str) -> String {
    format!("urn:onto:{prefix}:")
}

/// 值的原始文本（约束参数里放字面量时用，不引入 JSON 数字）。
pub fn value_text(value: &Value) -> String {
    match value {
        Value::Str(s) => s.clone(),
        Value::Int(raw) | Value::Decimal(raw) => raw.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Ref(name) => name.clone(),
        Value::List(items) => {
            let parts: Vec<String> = items.iter().map(value_text).collect();
            format!("[{}]", parts.join(", "))
        }
    }
}

/// 基数文本（`1..1` / `0..*`），与 02 §4.2 的 `card` 写法一致。
pub fn card_text(card: &Card) -> String {
    match card.max {
        Some(max) => format!("{}..{}", card.min, max),
        None => format!("{}..*", card.min),
    }
}

/// 注解的第一个字符串参数（`@unit("kW")` → `kW`）；无参或无字符串参数返回 `None`。
pub(crate) fn annotation_string(
    annotations: &[crate::parser::Annotation],
    name: &str,
) -> Option<String> {
    annotations
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| a.args.first())
        .map(value_text)
}

/// 注解的全部参数文本（`@evidence(E-001, E-002)` → ["E-001", "E-002"]）。
pub(crate) fn annotation_strings(
    annotations: &[crate::parser::Annotation],
    name: &str,
) -> Vec<String> {
    annotations
        .iter()
        .filter(|a| a.name == name)
        .flat_map(|a| a.args.iter().map(value_text))
        .collect()
}
