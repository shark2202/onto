# 10 · Agent Surface：MCP / CLI / Skill

> 定义 `kn` 与 `onto` 面向 agent 的三个出口：**MCP、CLI、Skill**。核心契约：工具只读地「给」skill，agent 自主决定「放」；CLI 与 MCP 是同一份 registry 的两个窗口。
>
> 本文只定义接口与契约，不展开实现。
>
> 状态：`onto` 已有 MCP 12 工具；`kn` 侧已实现 MCP（8 工具）与 skill registry（5 个内嵌 skill，`kn skill list/get/read`）。两边 skill registry 均为只读分发。

---

## 一、问题与判断

### 1.1 现状

| 工具 | MCP | Skill | 面向 agent 的方式 |
| :--- | :--- | :--- | :--- |
| `onto` | ✅ 12 工具（5 核心 + 7 OWL） | ❌ | CLI + MCP + JSON 信封 + `onto spec --json` |
| `kn` | ✅ 8 工具 | ✅ 5 skill | CLI + `--json` + 退出码 + C1–C6 文档契约 |

问题：

1. `kn` 只能走 shell，agent 编排时缺少结构化工具面。
2. 两边都没有「随工具分发的说明书」；agent 每轮都要重新理解命令与契约。
3. 若让 agent 自行「安装」skill，会绑定某个宿主，违背两边「不假设 agent 宿主」的设计。

### 1.2 判断

三条：

1. **MCP 与 CLI 同源**：同一份 registry、同一份内容、同一个哈希；不允许两个出口各有一套判据。
2. **Skill 只读分发**：工具只返回内容与元数据，不写盘、不安装、不执行。
3. **存储由 agent 决定**：放上下文、写自己的目录、存记忆、按 hash 缓存，都是 agent 的选择；工具不假设。

### 1.3 非目标

| 非目标 | 理由 |
| :--- | :--- |
| 自动安装到宿主 | 会绑定宿主；不同 agent 的存储路径不同 |
| 执行 skill 内的代码 | skill 是说明书，不是插件 |
| 远程 skill registry / 网络拉取 | 继承离线约束（`kn` NFR-01、`onto` N-03） |
| 让 agent 自主「批准」skill | 版本与哈希由工具给，是否采用由 agent/用户决定 |
| 统一 agent 记忆格式 | 记忆是宿主的事，不是工具的事 |
| 内置 skill 的语义审查 | skill 与代码同审；工具不判断内容对错 |

### 1.4 与其它文档的关系

| 文档 | 关系 |
| :--- | :--- |
| `03-接口与命令.md` | 本文新增 CLI 子命令与 MCP 工具；字段名冻结时以 `03` 为准 |
| `09-静态与过程本体建模.md` | 过程轴落地后，新增 `onto-process-model` 等 skill |
| `kn/spec/04-interfaces.md` | `kn` 的 C1–C6 编译契约是 `kn-compile-wiki` skill 的来源 |
| `../逆向知识工程-v2.0.md` | ERKE 的多 Agent 角色由外部 orchestrator 编排；本文只提供工具面 |

---

## 二、总体架构

```text
skills/                       ← 随二进制分发的 skill 源
  kn-lint/SKILL.md
  kn-ingest/SKILL.md
  onto-static-model/SKILL.md
  onto-process-model/SKILL.md
        │ build 时生成 manifest + sha256，嵌入二进制
        ▼
┌──────────────────────┐
│   Skill Registry      │  只读、无副作用、无网络
│  list / get / read    │
└─────────┬────────────┘
          │ 同一份实现
   ┌──────┴──────┐
   ▼             ▼
 CLI           MCP (stdio)
kn/onto skill  skill_list / skill_get / skill_read
   │             │
   └──────┬──────┘
          ▼
        Agent
   （自己决定：放上下文 / 写文件 / 存记忆 / 按 hash 缓存）
```

**同源契约**：CLI 与 MCP 必须调用同一个 registry 函数，返回同一字节、同一哈希、同一诊断集合。任一出口不得有另一出口没有的 skill。

---

## 三、Skill 格式

### 3.1 目录与文件

```text
skills/<name>/
  SKILL.md              ← 主文件：frontmatter + 使用说明
  references/           ← 按需读取的细节（可选）
    signals.md
    examples.md
  manifest.json         ← 构建生成；不手写
```

### 3.2 Frontmatter

| 字段 | 必填 | 含义 |
| :--- | :--- | :--- |
| `name` | ✅ | 唯一名，`kebab-case`，与目录名一致 |
| `description` | ✅ | 一句话说明，用于 `skill list` |
| `version` | ✅ | 语义化版本；skill 变更即升版本 |
| `tool` | ✅ | `kn` / `onto` / `erke` |
| `applies_to` | ✅ | 适用的工具或场景 |
| `triggers` | ✅ | 触发词，供 agent 选择 |
| `requires` | 可选 | 最低工具版本，如 `kn: ">=0.1.0"` |
| `references` | 可选 | 参考文件列表 |

示例：

```markdown
---
name: kn-lint
description: 用 kn lint 做知识库健康门禁：断链、孤儿、过期、验证失效。
version: 1.0.0
tool: kn
applies_to: [kn]
triggers: [lint, health, broken links, stale, orphan]
requires:
  kn: ">=0.1.0"
---
# kn lint

## 何时用
...

## 怎么做
1. `kn lint --vault <V> --json`
2. 读 `is_healthy` / `strict_passed`
3. 按 `broken_links` / `stale_notes` / ... 分类处理

## 参考
- references/signals.md
```

### 3.3 Manifest 与哈希

构建时为每个 skill 生成：

```json
{
  "name": "kn-lint",
  "version": "1.0.0",
  "tool": "kn",
  "sha256": "…",
  "files": [
    { "path": "SKILL.md", "bytes": 1234, "sha256": "…" },
    { "path": "references/signals.md", "bytes": 2345, "sha256": "…" }
  ]
}
```

- `sha256` 对**规范字节**计算：UTF-8、LF、无时间戳、无绝对路径。
- 同一 skill 两次构建哈希相同；内容变更必须升 `version`。
- manifest 与二进制一起分发；不运行时扫描磁盘。

### 3.4 边界

- skill 正文是**说明书**，不是可执行代码；工具不解析、不执行。
- `references/` 只在 `skill_read` 时返回；`skill_get` 只返回 `SKILL.md` 与文件索引。
- 不允许在 skill 中放二进制；只允许文本（Markdown / JSON / YAML / 纯文本）。

---

## 四、CLI 面

### 4.1 命令

`kn` 与 `onto` 各加一个 `skill` 子命令：

```bash
kn   skill list [--json] [--tool kn] [--tag <t>]
kn   skill get  <name> [@version] [--json]
kn   skill read <name> <path> [--json]

onto skill list [--json] [--tool onto] [--tag <t>]
onto skill get  <name> [@version] [--json]
onto skill read <name> <path> [--json]
```

| 命令 | 返回 | 是否写盘 |
| :--- | :--- | :--- |
| `skill list` | 元数据数组：name、description、version、triggers、sha256 | 否 |
| `skill get` | `SKILL.md` 正文 + 文件索引 + sha256 | 否 |
| `skill read` | 单个参考文件正文 + sha256 | 否 |

### 4.2 退出码

| 码 | 含义 |
| :--- | :--- |
| `0` | 成功 |
| `1` | 有发现（如 `--strict` 下有告警；skill 命令暂无此语义） |
| `2` | 用法或 IO 错误 |
| `3` | 未知 skill / 未知文件 / 版本不满足（`onto` 用 `ONTO-SKILL-*`，`kn` 用 `KN-SKILL-*`） |

`kn` 保持 0/1/2 契约；`onto` 保持 0–5 契约，skill 错误落在 `3` 或 `5`（按现有分类）。

### 4.3 输出规则

- 默认人类可读；`--json` 只输出一个 JSON 信封。
- 不混入时间戳、随机 ID、绝对路径。
- 诊断进入 `diagnostics`，不写进自由文本。

---

## 五、MCP 面

### 5.1 工具

| 工具 | 参数 | 返回 |
| :--- | :--- | :--- |
| `skill_list` | `tool?`、`tag?` | 元数据数组 |
| `skill_get` | `name`、`version?` | `SKILL.md` + 文件索引 + sha256 |
| `skill_read` | `name`、`path` | 单个参考文件 + sha256 |

**同源要求**：同一 skill 经 CLI 与 MCP 必须返回**同一字节、同一 sha256、同一诊断集合**。

**命名空间**：工具名在各自 server 内为 `skill_*`；客户端按 server 隔离。若 orchestrator 需要扁平化，使用 `kn.skill_get` / `onto.skill_get` 作为客户端约定。

### 5.2 `kn` 的 MCP

`kn` 目前没有 MCP。最小加法：

| 新增 | 内容 |
| :--- | :--- |
| `kn-mcp` 二进制 | stdio 服务端；与 `kn` 同目录 |
| `kn mcp` 代理 | 按 `KN_MCP_BIN` → 同目录 → `PATH` 顺序找 `kn-mcp` |
| 命令工具 | `kn_lint`、`kn_query`、`kn_graph`（只读）；`kn_ingest`、`kn_init`（写，默认不 `--force`） |
| skill 工具 | `skill_list`、`skill_get`、`skill_read` |

**离线约束不变**：MCP 走 stdio，不监听网络，不违反 `kn` 的 NFR-01。

### 5.3 `onto` 的 MCP

现有 12 工具（5 核心 + 7 OWL）不变，新增 3 个 skill 工具，总数 **15**。

- 文档与测试必须从规格反解工具数量，**不硬编码 12**。
- skill 工具不增加推理能力；`OWL` 的 `NG-01` 仍然有效。
- schema 预算：新增 3 个工具的描述要短；总预算沿用 `AC-12` 的口径（≤ 1500 tokens），超了先压缩描述，不删能力。

### 5.4 返回信封

```json
{
  "ok": true,
  "data": {
    "name": "kn-lint",
    "version": "1.0.0",
    "tool": "kn",
    "description": "知识库健康门禁",
    "triggers": ["lint", "health", "stale"],
    "requires": { "kn": ">=0.1.0" },
    "sha256": "…",
    "content": "---\nname: kn-lint\n---\n…",
    "files": [
      { "path": "references/signals.md", "bytes": 1234, "sha256": "…" }
    ]
  },
  "diagnostics": [],
  "meta": { "tool": "kn", "version": "0.1.0", "skill_format": "1" }
}
```

---

## 六、Agent 侧存储契约

### 6.1 工具不写

skill 工具是**只读**的：

- 不写 `~/.claude`、不写 `.claude/skills`、不写 agent memory；
- 不创建目录、不修改文件、不设置环境变量；
- 不假设宿主是 Claude Code、Cursor 或其它。

**判据**：调用前后，项目目录与 agent 目录的 mtime / 哈希不变。

### 6.2 Agent 自主决定

| 策略 | 做法 | 工具提供什么 |
| :--- | :--- | :--- |
| 只用一次 | 读进上下文，不落盘 | `skill_get` 正文 |
| 写到自己的 skill 目录 | 例如 `~/.claude/skills/kn-lint/SKILL.md` | 完整文件 + `files[]` |
| 存进记忆 | 摘要 + `name` + `sha256` | 元数据 |
| 缓存 | 按 `sha256` 去重；`version` 变再取 | `sha256` + `version` |
| 不存 | 每次按需取 | 无副作用 |

### 6.3 缓存与刷新

- agent 可用 `sha256` 判断本地副本是否仍是最新。
- `skill_list` 返回的 `version` / `sha256` 是刷新依据；工具不主动推送。
- 版本钉选：`skill get kn-lint@1.0.0`；不传取最新。

### 6.4 显式导出（可选）

如果用户明确要求落盘，可提供：

```bash
kn   skill export <name> --out <dir>
onto skill export <name> --out <dir>
```

- 这是**用户动作**，不是自动安装。
- 导出前校验目标在 `--root` 内；越界报 `ONTO-SEC-001` / `KN` 对应码。
- 导出不改变 skill 的只读语义；工具本身仍不写 agent 目录。

---

## 七、`kn` 与 `onto` 的实现差异

| 项 | `kn` | `onto` |
| :--- | :--- | :--- |
| 现有 MCP | 无 | 12 工具 |
| 新增 MCP | `kn-mcp` + 5 命令 + 3 skill | 3 skill |
| 新增 CLI | `kn skill *` | `onto skill *` |
| 二进制 | `kn` + `kn-mcp` 同目录 | `onto` + `onto-mcp` 同目录 |
| 代理 | `kn mcp` → `KN_MCP_BIN` → 同目录 → `PATH` | `onto mcp` 已有同款代理 |
| 现有契约 | 0/1/2 退出码；`--json` | 0–5 退出码；JSON 信封 |

**共享还是各自内嵌**：

| 方案 | 优点 | 缺点 |
| :--- | :--- | :--- |
| 各自内嵌 | 单二进制、离线、版本自洽 | 跨工具 skill 要复制 |
| 共享 `skills/` + 各自嵌入 | 一份源、两个工具都能取 | 构建耦合 |
| 独立 `erke-skills` 包 | 跨工具 workflow skill 有归属 | 多一个产物 |

建议：**共享 `skills/` 目录 + 构建时各自嵌入**；跨工具 skill（如 `erke-evidence-audit`）放独立前缀，两个工具都能列出。

---

## 八、安全、版本与治理

| 项 | 规则 |
| :--- | :--- |
| 只读 | skill 服务不写盘、不执行代码、不联网 |
| 文本 only | `SKILL.md` 与 references 都是文本；不含可执行位 |
| 版本 | `name@version` 可钉；不传取最新 |
| 哈希 | 每次返回 `sha256`；agent 可据此缓存 |
| 兼容 | `requires` 声明最低工具版本；不满足报诊断，不静默降级 |
| 外部 skill | 默认只读内嵌；外部目录需 `--skills <dir> --allow-external`，并按 sha256 白名单 |
| 变更 | skill 与代码同审；`skill diff` 比较两版 |
| 诊断 | 稳定错误码：未知 skill / 未知文件 / 版本不满足 / 外部未授权 |

**外部 skill 的信任模型**（v1）：

- 默认关闭；开启必须显式 `--allow-external`。
- 外部 skill 必须提供 `sha256`；与白名单不匹配则拒绝。
- 外部 skill 不得覆盖内嵌同名 skill；重名报错，不静默替换。

---

## 九、需求

编号 `A-xx` 为本文新增；优先级沿用 P0/P1/P2；验收列指向第十节。

| ID | 需求 | 说明 | 优先级 | 验收 |
| :--- | :--- | :--- | :--- | :--- |
| A-01 | 三面一源 | CLI / MCP / registry 同一内容、同一哈希、同一诊断 | P0 | SK-01、SK-02 |
| A-02 | 只读分发 | skill 工具不写盘、不安装、不执行 | P0 | SK-04、SK-09 |
| A-03 | 渐进披露 | `list` 元数据、`get` 主文件、`read` 参考文件 | P0 | SK-06 |
| A-04 | Skill 格式 | frontmatter + references + manifest + sha256 | P0 | SK-08 |
| A-05 | CLI skill 命令 | `list` / `get` / `read`；`--json` 同信封 | P0 | SK-01、SK-02 |
| A-06 | MCP skill 工具 | `skill_list` / `skill_get` / `skill_read` | P0 | SK-01、SK-02 |
| A-07 | `kn` MCP | `kn-mcp`、`kn mcp` 代理、5 命令工具 + 3 skill 工具 | P0 | SK-11 |
| A-08 | `onto` MCP 扩展 | 12 → 15；工具数量从规格反解 | P0 | SK-10 |
| A-09 | 存储自主 | 工具不假设宿主；提供 hash / version 供缓存 | P0 | SK-04 |
| A-10 | 版本与兼容 | `name@version`、`requires`、不满足报码 | P1 | SK-07 |
| A-11 | 安全 | 离线、文本 only、不执行、外部白名单 | P0 | SK-05、SK-09、SK-12 |
| A-12 | 诊断 | 未知 skill / 文件 / 版本 / 外部未授权，稳定错误码，不崩溃 | P0 | SK-03 |

---

## 十、验收判据

口径沿用 `04` 第一节：只认命令输出、文件内容和哈希；默认不通过。

| ID | 前置 | 操作 | 期望证据 |
| :--- | :--- | :--- | :--- |
| SK-01 | 同一份内嵌 skill registry | 分别跑 `kn/onto skill list --json` 与 MCP `skill_list` | 返回集合、顺序、字段完全一致；sha256 一致 |
| SK-02 | 指定 skill | CLI `skill get` 与 MCP `skill_get` | 正文逐字节一致；sha256 一致；信封结构一致 |
| SK-03 | 不存在的 skill、不存在的文件、不满足的 `requires` | 依次调用 `get` / `read` | 返回稳定诊断码（`ONTO-SKILL-*` / `KN-SKILL-*`）；进程不崩溃；无自由文本错误 |
| SK-04 | 任意 skill 调用 | 调用前后快照项目目录与 agent 目录 | mtime / 哈希不变；工具零写入 |
| SK-05 | 断网环境 | 跑 `skill list/get/read` | 全部成功；无网络请求 |
| SK-06 | 一个含 5 个 references 的 skill | `list`、`get`、`read` 各一次 | `list` 只含元数据；`get` 不含 references 正文；`read` 才返回目标文件；payload 符合上限 |
| SK-07 | 同一 skill 两个版本 | `get name@1.0.0` 与 `get name@2.0.0`；再测不满足的 `requires` | 返回对应版本与不同 sha256；不满足时报码；不静默降级 |
| SK-08 | 同一 skill | 连续构建/获取两次 | manifest 与正文 sha256 相同；无时间戳/绝对路径 |
| SK-09 | 含脚本示例的 skill | 调用 `skill_get` | 工具不执行任何内容；返回文本；无子进程、无副作用 |
| SK-10 | 规格中的工具表 | 解析规格并与实际 MCP 工具集合比对 | 数量与名称一致；不硬编码 12/15；新增工具自动被测试发现 |
| SK-11 | `kn` 与 `kn-mcp` 同目录 | 经 CLI 与 MCP 跑 `lint` / `query` / `graph` | 诊断集合与 JSON 输出一致；`kn mcp` 能找同目录二进制；缺 `kn-mcp` 时报明确错误 |
| SK-12 | 外部 skill 目录 | 默认调用；再 `--allow-external`；再篡改哈希 | 默认不可见/被拒；授权后可见；哈希不匹配被拒；不覆盖内嵌同名 skill |

---

## 十一、实施顺序（MVP）

| 步 | 内容 | 退出条件 |
| :--- | :--- | :--- |
| 1 | `skills/` 目录 + manifest 生成 + sha256 | SK-08 |
| 2 | CLI `skill list/get/read`（kn/onto 各一套） | SK-01、SK-02、SK-03、SK-06 |
| 3 | `onto` MCP 加 3 个 skill 工具；工具数从规格反解 | SK-01、SK-02、SK-10 |
| 4 | `kn-mcp` + `kn mcp` 代理 + 5 个命令工具 | SK-11 |
| 5 | 首批 skill：`kn-ingest` / `kn-lint` / `kn-query` / `kn-compile-wiki`；`onto-static-model` / `onto-evidence` / `onto-export` / `onto-owl` | 内容评审通过 |
| 6 | `onto-process-model`（待 `09` 过程轴落地） | `09` 的 P0 通过 |
| 7 | 安全与外部 skill 白名单 | SK-05、SK-09、SK-12 |

---

## 十二、开放问题与风险

### 12.1 开放问题

| ID | 问题 | 默认决定 | 何时重审 |
| :--- | :--- | :--- | :--- |
| Q-01 | skill 工具名是否加工具前缀（`onto_skill_*`） | 各 server 内用 `skill_*`；客户端按 server 隔离 | 出现扁平化 orchestrator 时 |
| Q-02 | 共享 `skills/` 还是各自内嵌 | 共享目录 + 构建时各自嵌入 | 两工具版本节奏分叉时 |
| Q-03 | 外部 skill 的信任模型 | v1 白名单 + sha256；不做签名 | 出现第三方 skill 市场时 |
| Q-04 | skill 与工具版本如何绑定 | `requires` 最低版本；不做严格锁 | 出现兼容性事故时 |
| Q-05 | 是否提供 `skill search` | v1 不提供；`list` + `triggers` 足够 | skill 数量超过 50 |
| Q-06 | MCP schema 预算 | 沿用 `AC-12` 的 1500 tokens；超了压缩描述 | 加到 15 个工具后实测 |
| Q-07 | skill 中是否允许脚本示例 | 允许文本示例，工具不执行 | 出现「示例被误执行」事故时 |
| Q-08 | `onto-process-model` 的发布顺序 | 等 `09` P0 过程内核通过 | `09` 实现启动时 |

### 12.2 风险

| ID | 风险 | 影响 | 缓解 |
| :--- | :--- | :--- | :--- |
| RSK-01 | skill 漂移（工具升级，skill 未更新） | agent 按旧说明书操作 | `requires` + 版本号；发布检查 |
| RSK-02 | 上下文膨胀 | agent 一次取太多 | 渐进披露；payload 上限 |
| RSK-03 | 外部 skill 注入 | 恶意内容进入 agent | 默认关闭；白名单；哈希校验 |
| RSK-04 | MCP 工具面过大 | schema 预算超限 | 短描述；按需拆分 server |
| RSK-05 | CLI/MCP 分叉 | 两套判据 | 同一 registry 函数；SK-01/SK-02 |
| RSK-06 | agent 误以为已安装 | 后续调用失败 | 工具不安装；返回明确「未持久化」语义 |

---

## 附录 A：`kn-lint` skill 示例

```markdown
---
name: kn-lint
description: 用 kn lint 做知识库健康门禁：断链、孤儿、过期、验证失效。
version: 1.0.0
tool: kn
applies_to: [kn]
triggers: [lint, health, broken links, stale, orphan]
requires:
  kn: ">=0.1.0"
---
# kn lint

## 何时用
- 提交前做 CI 门禁；
- 怀疑知识库腐坏时做体检；
- agent 重生成 wiki 后确认验证是否失效。

## 怎么做
1. `kn lint --vault <V> --json`
2. 先看 `is_healthy`（硬错误）：破链、表格、缺 frontmatter、schema。
3. 再看 `strict_passed`：孤儿、未索引、悬空脚注、`stale_notes`、log 警告。
4. 按信号处理：
   - `broken_links` → 修链接或建 wanted page；
   - `orphan_notes` → 加入链或索引；
   - `stale_notes` → 复核或更新 `stale_after`；
   - `stale_verification_notes` → 重新验证；
   - `epistemic_edge_counts` → 检查冲突/取代是否显式。

## 边界
- 不自动修复；`correct` 未实现。
- 不判断内容语义；只判断结构与时间。
- `not_implemented` 里的信号不要当成「已检查」。

## 参考
- references/signals.md
```

---

## 附录 B：`skill_get` 返回信封

```json
{
  "ok": true,
  "data": {
    "name": "kn-lint",
    "version": "1.0.0",
    "tool": "kn",
    "description": "知识库健康门禁",
    "applies_to": ["kn"],
    "triggers": ["lint", "health", "broken links", "stale", "orphan"],
    "requires": { "kn": ">=0.1.0" },
    "sha256": "9f2c…",
    "content": "---\nname: kn-lint\nversion: 1.0.0\n---\n# kn lint\n…",
    "files": [
      { "path": "references/signals.md", "bytes": 1234, "sha256": "a1b2…" }
    ]
  },
  "diagnostics": [],
  "meta": {
    "tool": "kn",
    "version": "0.1.0",
    "skill_format": "1"
  }
}
```

**语义**：

- `content` 是 `SKILL.md` 的完整文本；agent 可直接使用。
- `files` 只是索引；要正文用 `skill_read`。
- `sha256` 是 `SKILL.md` 的哈希；agent 可用它判断缓存是否新鲜。
- 工具不返回「已安装」状态；是否持久化由 agent 决定。
