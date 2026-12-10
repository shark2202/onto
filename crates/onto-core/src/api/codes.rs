//! 诊断码常量（03-接口与命令.md §4）。
//!
//! 错误码只增不改；新增语义使用新码，不复用旧码。

/// 词法或语法错误。
pub const PARSE_001: &str = "ONTO-PARSE-001";
/// 数据类型、枚举、范围、单位不合法。
pub const TYPE_001: &str = "ONTO-TYPE-001";
/// 关系实例数量超出两端基数。
pub const CARD_001: &str = "ONTO-CARD-001";
/// 引用不存在的实体或类型。
pub const REF_001: &str = "ONTO-REF-001";
/// 声明为无环的关系出现环。
pub const CYCLE_001: &str = "ONTO-CYCLE-001";
/// 同一类型下键重复。
pub const KEY_001: &str = "ONTO-KEY-001";
/// 有效区间重叠或起止倒置。
pub const TIME_001: &str = "ONTO-TIME-001";
/// 已验证断言缺少证据，或证据引用无效。
pub const EVID_001: &str = "ONTO-EVID-001";
/// 孤立实体：没有任何关系，也未被引用。
pub const LINT_001: &str = "ONTO-LINT-001";
/// 缺失标签或描述。
pub const LINT_002: &str = "ONTO-LINT-002";
/// 过期主张：业务有效期已过或复核到期。
pub const LINT_003: &str = "ONTO-LINT-003";
/// 冲突主张：同一主体/谓词在同一有效期内有不同值。
pub const LINT_004: &str = "ONTO-LINT-004";
/// schema 漂移：实例使用未声明的类型或属性。
pub const LINT_005: &str = "ONTO-LINT-005";
/// 未使用类型：声明后从未实例化或引用。
pub const LINT_006: &str = "ONTO-LINT-006";
/// 命名不一致：同一命名空间内大小写、单复数不一致。
pub const LINT_007: &str = "ONTO-LINT-007";
/// 导出不兼容：目标格式无法表达该结构。
pub const LINT_008: &str = "ONTO-LINT-008";
/// DSL→内核降级有损（Q-12 各条）：info 级，不阻塞 `--strict`。
///
/// 与 008 分开是因为「一码一级别」：008 是 warning（02 §9），而 Q-14 记录降级损失
/// 应当只是 info。同码无法承载两个级别，故按 Q-14 的升级触发条件单开此码。
pub const LINT_009: &str = "ONTO-LINT-009";
/// 合并或语义冲突未解决。
pub const CONFLICT_001: &str = "ONTO-CONFLICT-001";
/// 查询语法错误或执行失败。
pub const QUERY_001: &str = "ONTO-QUERY-001";
/// 目标格式无法表达模型，或有损超出声明。
pub const EXPORT_001: &str = "ONTO-EXPORT-001";
/// 锁占用、快照损坏、写入失败。
pub const STORE_001: &str = "ONTO-STORE-001";
/// 路径越界、符号链接逃逸、输入超限。
pub const SEC_001: &str = "ONTO-SEC-001";
/// 文件不存在、权限不足。
pub const IO_001: &str = "ONTO-IO-001";
/// 节点、边、查询结果或渲染规模超限。
pub const LIMIT_001: &str = "ONTO-LIMIT-001";
/// 工具参数不合法或协议错误。
pub const MCP_001: &str = "ONTO-MCP-001";
/// 未预期错误。
pub const INTERNAL_001: &str = "ONTO-INTERNAL-001";
