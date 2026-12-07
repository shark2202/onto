# CHANGELOG

本项目的版本语义：`model_format <x.y>` 是**规范字节格式**的版本（变更即需迁移），
`0.1.x` 是产品版本。判据编号（`AC-xx`）与需求编号（`R-xx`）见 `04`/`01`。

## v0.1.2 — 2026-12-07

设计文档与 agent 接口规格；**无功能行为变更**（仅版本号与文档）。

### 新增文档

- `09-静态与过程本体建模.md`：静态本体 + 过程本体；M-01～M-18 / MAC-01～MAC-18
- `10-agent-surface.md`：MCP / CLI / Skill 三出口；A-01～A-12 / SK-01～SK-12
- `11-外部不变量.html`：外部不变量 / 第三方裁判；含「不变量 = 判决」

### 其它

- README 目录表与阅读顺序补充 09/10。
- 版本号 0.1.0 → 0.1.2；`model_format` 不变（0.1）。

## v0.1.1 — 2026-12-05

- 修正验收器获取 ROBOT 的路径；`AC-29c` 从 NOT-RUN 变为可判（33/0/1 → 34/0/0）。

## v0.1.0 — 2026-12-05

首个可发布版本。**headless** 的 OWL 2 本体工具链：无 GUI、不做推理。

### 核心

- **模型 DSL**：类型 / 关系 / 属性 / 约束 / 证据，lexer→parser→resolver→typecheck→lowering
- **校验**：9 类约束谓词（`require` / `unique` / `range` / `enum` / `regex` / `no_overlap` / `disjoint` / `cardinality` / `custom`）
- **查询**：路径查询 `A -> B -> C`，带 `--where` 过滤
- **差异与合并**：按稳定 ID 的 `diff`；三方 `merge`，冲突带 `path/base/ours/theirs`
- **事务**：`tx begin|write|commit|rollback`，回滚后规范字节与事务前**逐字节一致**
- **渲染**：5 视图（schema / instance / evidence / state / impact），两次渲染 SHA-256 相同
- **导出**：JSON-LD 1.1 · SHACL · JSON Schema · SQL DDL · Turtle · N-Triples · Mermaid · SVG

### OWL 2

- **结构完整性**：类表达式 **18/18**、DataRange **6/6**、公理 **33/33**（数枚举变体，读写两侧穷尽 `match`）
- **序列化四通路**：Functional Syntax · RDF/XML · Turtle · **OWL/XML**
- **DL 结构校验 5 类**：non-simple property / punning / `DisjointClasses` 冲突 / 基数合法性 / 未声明 IRI
- **profile 判定**：EL / QL / RL / DL / Full，输出强制声明「只判语法，不判蕴含」
- **headless 编辑**：5 个幂等公理原语（add / remove / rename / set_annotation / remove_annotation）+ 语义 diff

### 双入口（同源）

- **CLI**：`eval` / `validate` / `lint` / `query` / `diff` / `merge` / `spec` / `tx` / `export` / `render` / `owl` / `mcp`
- **MCP**：**12 个工具**（5 原有 + 7 OWL），schema ≤ 1500 tokens
- **同源判据**：同一本体经两端必须得到**同一诊断集合**，且**能力面（格式集合）相等**

### Protégé 互操作

- 五级基准（`02 §19.3.0`）：**L0 可读 / L1 往返 / L2 结构等价 是承诺**；L3 推理 / L4 GUI **明确不承诺**
- **两层判定**：`AC-29b` 用 `rdflib` 判**图**同构；`AC-29c` 用 **ROBOT**（OWL API **4.5.29**，与 Protégé 5.5 同版本）判**公理**层
- 实测：`basic` / `collections` / `advanced` 三个样本 `robot diff` 均 `Ontologies are identical`

### 工程

- **判据**：**34 条 AC**（P0 8 + P1 9 + 新增 3 + P2 14），覆盖率**规格与用例双向全等**
- **门禁自证**：验收器自带 **55 组负例**，证明"该红的会红"（含假绿、陈旧产物、判据漂移、自造严格度）
- **产物**：`onto`（2.44 MiB）+ `onto-mcp`（4.11 MiB），**必须同目录**（`onto mcp` 是代理）
- **确定性**：两次装配逐字节相同；同输入同输出；无时间戳 / 无绝对路径
- **安全**：沙箱 `--root`，路径越界 / 符号链接逃逸报 `ONTO-SEC-001`
- **许可**：MIT；依赖 11 个，**0 copyleft**（`LICENSE-AUDIT.md`）

### 已知边界（不是待办，是设计边界）

| 不做 | 原因 |
|---|---|
| **推理**（分类 / 一致性 / 实现） | `NG-01`；错误的一致性判断比"不做"危险得多 |
| **GUI** | `NG-04`；headless 是产品形态决定 |
| **SPARQL / DL Query** | 未实现；只有自有路径查询 |
| **Manchester Syntax / OBO** | `05 Q-21`；`OWL/XML` 覆盖了同等场景 |
| **SHACL 校验** | 只导出 SHACL，不校验 |
| **`owl:imports` 递归加载** | 只保留声明；跨文档视图不完整（`02 §19.3.0` 已写明） |

### 判据快照

```
cargo test --workspace                    565 passed / 0 failed
bash tools/acceptance/run.sh              34 / 0 / 0   （覆盖率 34/34/0）
bash tools/acceptance/selftest/run_selftest.sh   55 组全绿
```
