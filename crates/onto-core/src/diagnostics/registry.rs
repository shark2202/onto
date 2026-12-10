//! 诊断码静态注册表（`02-设计.md` §14.1、`03-接口与命令.md` §4）。
//!
//! 码字符串本身来自 [`crate::api::codes`]，本文件只负责把「码 → 族 / 默认级别 /
//! 含义 / 触发条件 / 关联 AC」这一层登记下来，避免两处字面量漂移。
//!
//! 确定性：表按码字典序常量排列，查询与过滤都按表序返回，不使用哈希容器。

use std::fmt;

use crate::api::{codes, Severity};

/// 错误码族（`02-设计.md` §14.1 的固定 18 个值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    Parse,
    Type,
    Card,
    Ref,
    Cycle,
    Key,
    Time,
    Evid,
    Lint,
    Conflict,
    Query,
    Export,
    Store,
    Sec,
    Io,
    Limit,
    Mcp,
    Internal,
}

impl Family {
    /// 全部族，按 `02 §14.1` 的书写顺序。
    pub const ALL: &'static [Family] = &[
        Family::Parse,
        Family::Type,
        Family::Card,
        Family::Ref,
        Family::Cycle,
        Family::Key,
        Family::Time,
        Family::Evid,
        Family::Lint,
        Family::Conflict,
        Family::Query,
        Family::Export,
        Family::Store,
        Family::Sec,
        Family::Io,
        Family::Limit,
        Family::Mcp,
        Family::Internal,
    ];

    /// 码中的族段（全大写）。
    pub fn as_str(self) -> &'static str {
        match self {
            Family::Parse => "PARSE",
            Family::Type => "TYPE",
            Family::Card => "CARD",
            Family::Ref => "REF",
            Family::Cycle => "CYCLE",
            Family::Key => "KEY",
            Family::Time => "TIME",
            Family::Evid => "EVID",
            Family::Lint => "LINT",
            Family::Conflict => "CONFLICT",
            Family::Query => "QUERY",
            Family::Export => "EXPORT",
            Family::Store => "STORE",
            Family::Sec => "SEC",
            Family::Io => "IO",
            Family::Limit => "LIMIT",
            Family::Mcp => "MCP",
            Family::Internal => "INTERNAL",
        }
    }

    /// 按码中的族段解析；未知族返回 `None`。
    pub fn parse(s: &str) -> Option<Family> {
        Family::ALL.iter().copied().find(|f| f.as_str() == s)
    }
}

impl fmt::Display for Family {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 一条码表登记项。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagnosticCode {
    /// 稳定错误码，形如 `ONTO-PARSE-001`。
    pub code: &'static str,
    /// 码所属族，必须与 `code` 的族段一致。
    pub family: Family,
    /// 默认级别（`--strict` 下 warning 升级为 error，见 [`crate::api::Diagnostic::escalated`]）。
    pub default_severity: Severity,
    /// 码的含义（一句话）。
    pub meaning: &'static str,
    /// 触发条件。
    pub trigger: &'static str,
    /// 关联的验收用例编号（`04-验收与测试.md` §三），含覆盖全表的 `AC-15`。
    pub acs: &'static [&'static str],
}

const AC01: &str = "AC-01";
const AC02: &str = "AC-02";
const AC03: &str = "AC-03";
const AC04: &str = "AC-04";
const AC05: &str = "AC-05";
const AC06: &str = "AC-06";
const AC07: &str = "AC-07";
const AC08: &str = "AC-08";
const AC10: &str = "AC-10";
const AC11: &str = "AC-11";
const AC12: &str = "AC-12";
const AC13: &str = "AC-13";
const AC14: &str = "AC-14";
/// 码表与实现一致、同一类错误在不同命令中码一致、未知错误不伪装成已知码。
const AC15: &str = "AC-15";
const AC16: &str = "AC-16";

/// 全部诊断码，按码字典序排列（`03-接口与命令.md` §4 全表）。
const TABLE: &[DiagnosticCode] = &[
    DiagnosticCode {
        code: codes::CARD_001,
        family: Family::Card,
        default_severity: Severity::Error,
        meaning: "关系实例数量超出两端基数",
        trigger: "关系实例数量超出两端基数",
        acs: &[AC15, AC03],
    },
    DiagnosticCode {
        code: codes::CONFLICT_001,
        family: Family::Conflict,
        default_severity: Severity::Error,
        meaning: "合并或语义冲突未解决",
        trigger: "合并或语义冲突未解决（三方值无法自动裁决）",
        acs: &[AC15, AC10],
    },
    DiagnosticCode {
        code: codes::CYCLE_001,
        family: Family::Cycle,
        default_severity: Severity::Error,
        meaning: "声明为无环的关系出现环",
        trigger: "声明为无环的关系出现环",
        acs: &[AC15, AC04],
    },
    DiagnosticCode {
        code: codes::EVID_001,
        family: Family::Evid,
        default_severity: Severity::Error,
        meaning: "已验证断言缺少证据，或证据引用无效",
        trigger: "断言状态为 verified 但无证据，或证据引用指向不存在的证据",
        acs: &[AC15, AC05],
    },
    DiagnosticCode {
        code: codes::EXPORT_001,
        family: Family::Export,
        default_severity: Severity::Error,
        meaning: "目标格式无法表达模型，或有损超出声明",
        trigger: "目标格式无法表达模型，或有损超出声明",
        acs: &[AC15, AC07, AC08],
    },
    DiagnosticCode {
        code: codes::INTERNAL_001,
        family: Family::Internal,
        default_severity: Severity::Error,
        meaning: "未预期错误",
        trigger: "未捕获异常、断言失败",
        acs: &[AC15],
    },
    DiagnosticCode {
        code: codes::IO_001,
        family: Family::Io,
        default_severity: Severity::Error,
        meaning: "文件不存在、权限不足",
        trigger: "文件不存在、权限不足",
        acs: &[AC15, AC13],
    },
    DiagnosticCode {
        code: codes::KEY_001,
        family: Family::Key,
        default_severity: Severity::Error,
        meaning: "同一类型下键重复",
        trigger: "同一类型下键重复",
        acs: &[AC15],
    },
    DiagnosticCode {
        code: codes::LIMIT_001,
        family: Family::Limit,
        default_severity: Severity::Error,
        meaning: "节点、边、查询结果或渲染规模超限",
        trigger: "节点、边、查询结果或渲染规模超限（不得静默截断）",
        acs: &[AC15, AC14],
    },
    DiagnosticCode {
        code: codes::LINT_001,
        family: Family::Lint,
        default_severity: Severity::Warning,
        meaning: "孤立实体：没有任何关系，也未被引用",
        trigger: "实体既无出边入边，也未被任何关系引用",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::LINT_002,
        family: Family::Lint,
        default_severity: Severity::Info,
        meaning: "缺失标签或描述",
        trigger: "类型或关键实体没有人类可读标签/描述",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::LINT_003,
        family: Family::Lint,
        default_severity: Severity::Warning,
        meaning: "过期主张：业务有效期已过或复核到期",
        trigger: "业务有效期已过，或复核时间到期",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::LINT_004,
        family: Family::Lint,
        default_severity: Severity::Warning,
        meaning: "冲突主张：同一主体/谓词在同一有效期内有不同值",
        trigger: "同一主体/谓词在同一有效期内出现不同值",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::LINT_005,
        family: Family::Lint,
        default_severity: Severity::Warning,
        meaning: "schema 漂移：实例使用未声明的类型或属性",
        trigger: "实例使用 schema 未声明的类型或属性",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::LINT_006,
        family: Family::Lint,
        default_severity: Severity::Info,
        meaning: "未使用类型：声明后从未实例化或引用",
        trigger: "类型声明后从未实例化、也未被引用",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::LINT_007,
        family: Family::Lint,
        default_severity: Severity::Info,
        meaning: "命名不一致：同一命名空间内大小写、单复数不一致",
        trigger: "同一命名空间内名称的大小写或单复数不一致",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::LINT_008,
        family: Family::Lint,
        default_severity: Severity::Warning,
        meaning: "导出不兼容：目标格式无法表达该结构",
        trigger: "目标格式无法表达该结构（有损但未超声明）",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::LINT_009,
        family: Family::Lint,
        default_severity: Severity::Info,
        meaning: "DSL→内核降级有损（Q-12 各条）",
        trigger: "v1 内核表达不了的构造被降级（如 @key → unique、enum 压扁）；每文件若干条",
        acs: &[AC15, AC16],
    },
    DiagnosticCode {
        code: codes::MCP_001,
        family: Family::Mcp,
        default_severity: Severity::Error,
        meaning: "工具参数不合法或协议错误",
        trigger: "MCP 工具参数不合法或协议错误",
        acs: &[AC15, AC12],
    },
    DiagnosticCode {
        code: codes::PARSE_001,
        family: Family::Parse,
        default_severity: Severity::Error,
        meaning: "词法或语法错误",
        trigger: "词法或语法错误（缺右括号、非法记号等）",
        acs: &[AC15, AC01],
    },
    DiagnosticCode {
        code: codes::QUERY_001,
        family: Family::Query,
        default_severity: Severity::Error,
        meaning: "查询语法错误或执行失败",
        trigger: "查询语法错误或执行失败",
        acs: &[AC15, AC06],
    },
    DiagnosticCode {
        code: codes::REF_001,
        family: Family::Ref,
        default_severity: Severity::Error,
        meaning: "引用不存在的实体或类型",
        trigger: "引用的目标实体或类型不存在（悬空引用）",
        acs: &[AC15, AC02],
    },
    DiagnosticCode {
        code: codes::SEC_001,
        family: Family::Sec,
        default_severity: Severity::Error,
        meaning: "路径越界、符号链接逃逸、输入超限",
        trigger: "路径越界、符号链接逃逸、输入超限",
        acs: &[AC15, AC13],
    },
    DiagnosticCode {
        code: codes::STORE_001,
        family: Family::Store,
        default_severity: Severity::Error,
        meaning: "锁占用、快照损坏、写入失败",
        trigger: "锁被占用、快照损坏、写入失败",
        acs: &[AC15, AC11],
    },
    DiagnosticCode {
        code: codes::TIME_001,
        family: Family::Time,
        default_severity: Severity::Error,
        meaning: "有效区间重叠或起止倒置",
        trigger: "有效区间重叠，或起止时间倒置",
        acs: &[AC15],
    },
    DiagnosticCode {
        code: codes::TYPE_001,
        family: Family::Type,
        default_severity: Severity::Error,
        meaning: "数据类型、枚举、范围、单位不合法",
        trigger: "数据类型、枚举、范围、单位不合法（含类型不符）",
        acs: &[AC15],
    },
];

/// 码表全量，按码字典序（稳定顺序，可复跑）。
pub fn table() -> &'static [DiagnosticCode] {
    TABLE
}

/// 按码查询；未登记的码返回 `None`。
pub fn lookup(code: &str) -> Option<&'static DiagnosticCode> {
    TABLE.iter().find(|entry| entry.code == code)
}

/// 按默认级别过滤，保持表序（稳定顺序，可复跑）。
pub fn by_severity(severity: Severity) -> impl Iterator<Item = &'static DiagnosticCode> {
    TABLE
        .iter()
        .filter(move |entry| entry.default_severity == severity)
}

/// 码格式校验失败的原因（`02-设计.md` §14.1 的 `ONTO-<族>-<3位序号>`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeFormatError {
    /// 缺少 `ONTO-` 前缀。
    MissingPrefix,
    /// 缺少族段。
    MissingFamily,
    /// 族不在固定 18 个值内（或不是全大写）。
    UnknownFamily,
    /// 序号不是 3 位十进制数字。
    BadSerial,
    /// 族段之后多出 `-` 分隔的段。
    TrailingSegment,
}

impl CodeFormatError {
    /// 面向人的说明。
    pub fn as_str(self) -> &'static str {
        match self {
            CodeFormatError::MissingPrefix => "诊断码必须以 ONTO- 开头",
            CodeFormatError::MissingFamily => "诊断码缺少族段（ONTO-<族>-<3位序号>）",
            CodeFormatError::UnknownFamily => "诊断码的族不在 02-设计.md §14.1 的固定列表内",
            CodeFormatError::BadSerial => "诊断码序号必须是 3 位十进制数字",
            CodeFormatError::TrailingSegment => "诊断码只能是 ONTO-<族>-<3位序号> 三段",
        }
    }
}

impl fmt::Display for CodeFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for CodeFormatError {}

/// 校验码格式，合法时返回族。
///
/// 只校验**形状**，不要求码已登记——「未登记」由 [`lookup`] 回答，两者分开，
/// 便于区分「格式非法」与「格式合法但未发布」。
pub fn validate_code_format(code: &str) -> Result<Family, CodeFormatError> {
    let rest = code
        .strip_prefix("ONTO-")
        .ok_or(CodeFormatError::MissingPrefix)?;
    let mut segments = rest.split('-');
    let family_segment = segments.next().ok_or(CodeFormatError::MissingFamily)?;
    if family_segment.is_empty() {
        return Err(CodeFormatError::MissingFamily);
    }
    let family = Family::parse(family_segment).ok_or(CodeFormatError::UnknownFamily)?;
    let serial = segments.next().ok_or(CodeFormatError::BadSerial)?;
    if segments.next().is_some() {
        return Err(CodeFormatError::TrailingSegment);
    }
    if serial.len() != 3 || !serial.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CodeFormatError::BadSerial);
    }
    Ok(family)
}
