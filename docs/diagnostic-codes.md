# 诊断码表（R-15）

> 依据：`03-接口与命令.md` §4（码与语义）、§3.2（诊断对象）、`02-设计.md` §14（错误模型）。
> 机器可读副本：`crates/onto-core/src/diagnostics/`（`table()` / `lookup()` / `by_severity()`）。
> 两侧一一对应，由测试 `code_table_covers_doc_section_4` 与
> `every_onto_literal_in_sources_is_in_registry` 守住。

## 一、码格式

`ONTO-<族>-<3位序号>`：全大写，族取固定 18 个值之一（`02-设计.md` §14.1）：

`PARSE`、`TYPE`、`CARD`、`REF`、`CYCLE`、`KEY`、`TIME`、`EVID`、`LINT`、`CONFLICT`、
`QUERY`、`EXPORT`、`STORE`、`SEC`、`IO`、`LIMIT`、`MCP`、`INTERNAL`。

- 序号为 3 位十进制数字，从 `001` 起。
- **错误码只增不改**：一旦发布不改变含义；新增语义使用新码，不复用旧码。
- 校验入口：`diagnostics::validate_code_format(code) -> Result<Family, CodeFormatError>`。
  它会拒绝缺前缀、未知族、非 3 位序号、多段后缀。

## 二、级别与退出码

| 级别 | 信封 `ok` | 退出码 | `--strict` |
|---|---|---|---|
| `error` | `false` | 1 | 不变 |
| `warning` | `true` | 0 | 升级为 `error`，退出码变 1 |
| `info` | `true` | 0 | 不变 |

退出码全表（`03` §2.3）：0 成功、1 校验/lint 失败、2 用法错误、3 内部错误、
4 版本或合并冲突、5 安全/IO/权限错误。码到退出码的映射属 CLI 层，本码表只登记默认级别。

## 三、码表

| 码 | 含义 | 默认级别 | 触发条件 | 关联 AC |
|---|---|---|---|---|
| `ONTO-CARD-001` | 关系实例数量超出两端基数 | error | 关系实例数量超出两端基数 | AC-15、AC-03 |
| `ONTO-CONFLICT-001` | 合并或语义冲突未解决 | error | 合并或语义冲突未解决（三方值无法自动裁决） | AC-15、AC-10 |
| `ONTO-CYCLE-001` | 声明为无环的关系出现环 | error | 声明为无环的关系出现环 | AC-15、AC-04 |
| `ONTO-EVID-001` | 已验证断言缺少证据，或证据引用无效 | error | 断言状态为 verified 但无证据，或证据引用指向不存在的证据 | AC-15、AC-05 |
| `ONTO-EXPORT-001` | 目标格式无法表达模型，或有损超出声明 | error | 目标格式无法表达模型，或有损超出声明 | AC-15、AC-07、AC-08 |
| `ONTO-INTERNAL-001` | 未预期错误 | error | 未捕获异常、断言失败 | AC-15 |
| `ONTO-IO-001` | 文件不存在、权限不足 | error | 文件不存在、权限不足 | AC-15、AC-13 |
| `ONTO-KEY-001` | 同一类型下键重复 | error | 同一类型下键重复 | AC-15 |
| `ONTO-LIMIT-001` | 节点、边、查询结果或渲染规模超限 | error | 节点、边、查询结果或渲染规模超限（不得静默截断） | AC-15、AC-14 |
| `ONTO-LINT-001` | 孤立实体：没有任何关系，也未被引用 | warning | 实体既无出边入边，也未被任何关系引用 | AC-15、AC-16 |
| `ONTO-LINT-002` | 缺失标签或描述 | info | 类型或关键实体没有人类可读标签/描述 | AC-15、AC-16 |
| `ONTO-LINT-003` | 过期主张：业务有效期已过或复核到期 | warning | 业务有效期已过，或复核时间到期 | AC-15、AC-16 |
| `ONTO-LINT-004` | 冲突主张：同一主体/谓词在同一有效期内有不同值 | warning | 同一主体/谓词在同一有效期内出现不同值 | AC-15、AC-16 |
| `ONTO-LINT-005` | schema 漂移：实例使用未声明的类型或属性 | warning | 实例使用 schema 未声明的类型或属性 | AC-15、AC-16 |
| `ONTO-LINT-006` | 未使用类型：声明后从未实例化或引用 | info | 类型声明后从未实例化、也未被引用 | AC-15、AC-16 |
| `ONTO-LINT-007` | 命名不一致：同一命名空间内大小写、单复数不一致 | info | 同一命名空间内名称的大小写或单复数不一致 | AC-15、AC-16 |
| `ONTO-LINT-008` | 导出不兼容：目标格式无法表达该结构 | warning | 目标格式无法表达该结构（有损但未超声明） | AC-15、AC-16 |
| `ONTO-LINT-009` | DSL→内核降级有损（Q-12 各条） | info | 每文件若干条；`--strict` 不升级，故 CI 严格门禁可用 | 05 Q-14 |
| `ONTO-MCP-001` | 工具参数不合法或协议错误 | error | MCP 工具参数不合法或协议错误 | AC-15、AC-12 |
| `ONTO-PARSE-001` | 词法或语法错误 | error | 词法或语法错误（缺右括号、非法记号等） | AC-15、AC-01 |
| `ONTO-QUERY-001` | 查询语法错误或执行失败 | error | 查询语法错误或执行失败 | AC-15、AC-06 |
| `ONTO-REF-001` | 引用不存在的实体或类型 | error | 引用的目标实体或类型不存在（悬空引用） | AC-15、AC-02 |
| `ONTO-SEC-001` | 路径越界、符号链接逃逸、输入超限 | error | 路径越界、符号链接逃逸、输入超限 | AC-15、AC-13 |
| `ONTO-STORE-001` | 锁占用、快照损坏、写入失败 | error | 锁被占用、快照损坏、写入失败 | AC-15、AC-11 |
| `ONTO-TIME-001` | 有效区间重叠或起止倒置 | error | 有效区间重叠，或起止时间倒置 | AC-15 |
| `ONTO-TYPE-001` | 数据类型、枚举、范围、单位不合法 | error | 数据类型、枚举、范围、单位不合法（含类型不符） | AC-15 |

共 25 个码：error 17 个、warning 5 个、info 3 个。

说明：

- **AC-15**（同一类错误在不同命令中码一致、码表与实现一致、未知错误不伪装成已知码）
  覆盖本表全部条目，因此每行都列它；其余 AC 为该码的专属验收用例。
- 表按码字典序排列，与 `diagnostics::table()` 顺序一致；注册表用测试同时守住
  “已排序”“无重复”“族与码前缀一致”。

## 四、新增码的流程

1. 在 `02-设计.md` §14.1 的族列表内选族（不新增族需先改设计）。
2. 在 `crates/onto-core/src/api/codes.rs` 加常量（`@kernel-api` 的目录，需先上板）。
3. 在本表与 `diagnostics/registry.rs` 的 `TABLE` 各加一行；两者必须一致。
4. 补验收用例编号到“关联 AC”列。
