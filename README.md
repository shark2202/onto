# onto：面向 agent 的本体建模内核

> 一个 headless、确定性、可脚本化的本体建模命令行工具。本仓库同时包含需求/设计文档（`01`–`11`）与实现（`crates/`，7 个 crate，`onto` 与 `onto-mcp` 两个二进制）。

## 一、定位

`onto` 把本体建模拆成四件事：声明式描述、约束校验、证据追溯、标准导出。它提供一个很小的命令行工具和 MCP 服务，让 agent 或工程师在同一个内核上完成建模、检查、查询和导出。

它不是 OWL 推理机，不是通用图数据库，也不是可视化编辑器。它更像一个“本体编译器”：读入声明式模型，检查结构与约束，产出可复核的图、报告和标准格式。

## 二、为什么不是 Markdown/HTML

Markdown 和 HTML 适合人读、评审和归档，不适合作为系统记录。它们没有类型、约束、引用完整性、事务、对象级权限和跨文档查询。规模一大，结构靠约定维持，迟早漂移。

`onto` 把“源”和“视图”分开：结构化模型是源，Markdown、HTML、SVG、JSON-LD 是导出视图。视图可以重新生成，源必须可校验、可追溯、可版本化。

## 三、范围

**做：**

- 声明式本体语言：命名空间、类型、关系、属性、约束、规则、证据引用。
- 类型图内核：稳定标识、双时态、事务快照。
- 约束校验：必填、唯一、类型、枚举、范围、基数、引用完整性、无环、互斥、时间区间。
- 证据与来源：每个断言可挂来源、定位、摘录哈希、置信度和验证状态。
- 查询、lint、差异与合并。
- 标准导出：JSON-LD 为主，辅以 Turtle、JSON Schema、SQL DDL、Mermaid、SVG。
- CLI 与 MCP 两个入口，共用同一内核。

**v1 不做：**

- 完整 OWL/DL 推理与自动分类。
- 多用户并发编辑与在线协作。
- 通用 RDF 三元组数据库。
- 图形化本体编辑器。
- 大规模图布局服务与交互式前端。

## 四、设计原则

1. **证据先于断言。** 没有来源的陈述只能是候选，不能自动变成已验证知识。
2. **声明式，无任意代码执行。** 模型语言只描述结构和约束，不执行脚本，保证安全与可判定。
3. **确定性。** 同一输入产生同一输出；序列化、标识生成、渲染布局都不依赖时间或随机数。
4. **小内核，多适配器。** 核心只依赖类型图、约束和事务；存储、导出、渲染通过适配器扩展。
5. **标准出口优先。** 自定义语法必须能导出 JSON-LD、SHACL、SQL 等标准格式，避免形成新的孤岛。
6. **独立验收。** 需求先写判据，实现后由独立检查器按命令输出判定，不由实现者自评。

## 五、目录

| 文件 | 内容 |
|---|---|
| [01-需求.md](01-需求.md) | 问题、目标、用户场景、功能与非功能需求、验收判据 |
| [02-设计.md](02-设计.md) | 架构、数据模型、语言、约束、存储、事务、查询、导出、渲染、CLI、MCP、安全 |
| [03-接口与命令.md](03-接口与命令.md) | CLI 命令、退出码、JSON 输出、诊断码、MCP 工具、DSL 速览 |
| [04-验收与测试.md](04-验收与测试.md) | 验收用例、黄金文件、属性测试、对抗测试、性能与安全测试 |
| [05-追踪矩阵与路线图.md](05-追踪矩阵与路线图.md) | 需求到设计到测试的追踪矩阵、阶段路线图、开放问题与风险 |
| [09-静态与过程本体建模.md](09-静态与过程本体建模.md) | 静态结构（本体论）与动态行为（过程本体论）的建模对象、校验、存储与视图；M/MAC 需求与判据 |
| [10-agent-surface.md](10-agent-surface.md) | MCP / CLI / Skill 三个 agent 出口：同源 registry、只读分发、agent 自主存储；A/SK 需求与判据 |

## 六、阅读顺序

先读 `01-需求.md` 确认“做什么”和“不做什么”，再读 `02-设计.md` 看结构如何支撑需求，然后用 `03` 核对接口，最后用 `04` 和 `05` 检查每条需求是否有可执行的验收证据。需要建模业务行为（状态机、流程、轨迹）时读 `09`；它是 L3 语义层的建模规格，不是实现。要让 agent 通过 MCP/CLI 取用工具与 skill 时读 `10`。

## 七、与 ERKE 的关系

ERKE 是方法，`onto` 是工具。ERKE 里的本体、规则、证据、冲突、候选主张，需要有地方落成可校验的模型；`onto` 就是这个落点。上游方法文档见 `../逆向知识工程-v2.0.md`。

两者的边界要分清：ERKE 决定“如何取证、如何判断可信”，`onto` 只保证“模型内部一致、证据可追溯、导出可复核”。`onto` 不能替领域专家判断业务真值。

## 八、当前状态

需求与设计 v0.1 已落地为可运行实现，**P0 内核已通过独立验收**。验收判据已经写成可通过或不通过的条目，由独立检查器 `tools/acceptance/` 判定；**在检查器给出 PASS 之前，不把任何实现声明为完成**。

| 项 | 现状 |
|---|---|
| crate | `onto-core`（schema/graph/version/store/tx/constraints/evidence/query/diff/lint/diagnostics）、`onto-lang`（lexer/parser/resolver/typecheck/lower）、`onto-export`（jsonld/shacl/jsonschema/sql/turtle/ntriples）、`onto-render`（五视图 + OWL 类层次/属性矩阵）、**`onto-owl`**（OWL 2 读写、结构校验、profile 判定）、`onto-cli`、`onto-mcp` |
| 规模 | `cargo test --workspace` = **479 passed / 0 failed** |
| 独立验收 | `bash tools/acceptance/run.sh` → **PASS=20 / FAIL=1**（P0 8/0/0、P1 8/1/0、新增 3/0/0、P2 1/0/0）。唯一红是 **AC-12**：它硬编码"恰为五个 MCP 工具"，而 `03 §5` 已定义 12 个（缺陷 #23，正在改为从规格反解）。**口径：必须用 release 二进制**（`cargo build --release`），旧的 release 会假红（缺陷 #20）。`04` 定义 **32 条** AC，当前只有 **20 个**用例文件——**缺的 13 条（AC-18、AC-22～AC-32）尚未出现在报告里**，已作为缺陷 #19 派工（覆盖率自检必须让缺用例的 AC 以 NOT-RUN 现身） |
| **AC-29c 的裁判** | `bash tools/acceptance/judge/fetch-robot.sh` 取 [ROBOT](https://github.com/ontodev/robot/releases/tag/v1.9.11)（82 MB，不入库）。它内置 **OWL API 4.5.29 = Protégé 5.5 同版本**，是「Protégé 视角」的忠实代理。**没有它 AC-29c 记 NOT-RUN，不折算 PASS** ——所以克隆后默认是 `33/0/1`，装上 ROBOT 才是 `34/0/0` |
| 独立产品三（定义稿） | [`../lineage/`](../lineage/README.md)：SQL/ORM/API → 列级血缘 + PII 分类，三态人工确认 + 可拒绝。**不抽**类继承/调用图（业务不看）。P0 = SQL + Java + Python。**独立工程目录与独立判据 `L-`，不并入本目录 AC 编号** |
| P0 / P1 | 判据**全部通过**（P0 八条 + P1 九条，逐条证据见 `04 §12.1`/`§12.2`）；唯一红是 AC-08/S3-S4 的**观测差异**（手工复跑 rc=0，已交 owner 排查，见看板 #319） |
| OWL 2 | **可编辑、可校验、可交换**：`onto-owl` 提供结构模型（12 种类表达式 / 28 种公理）、RDF/XML + Turtle + Functional 三通路、DL 结构校验 5 类、profile 语法判定。**不做推理**（NG-01） |
| Protégé 兼容 | **按五级基准判定（`02 §19.3.0`），"完全兼容" = L0+L1+L2 全绿**：<br>**L0 可读**（Protégé 写的 RDF/XML、Turtle、Functional 都能读；读不动的结构必须报码并写明缺哪种）<br>**L1 往返保真**（读→写→再读，公理与 IRI 集合一致；产物被第三方 `rdflib` 零警告解析且与原文件**图同构**）<br>**L2 结构等价**（`owl:Ontology` 头 + 四类声明齐全 + `owl:Restriction` 逐条对上 OWL 2 RDF 映射 + **隐式 IRI 自动补 `Declaration`**）<br>**L3 语义一致 ❌ 不承诺**（`NG-01` 不做推理，Protégé 挂 HermiT 会分类，结论可能不同）<br>**L4 交互 ❌ 不承诺**（`NG-04` headless，无 GUI 画布 / DL Query / SPARQL tab）<br>**取证纪律**：样本必须是 Protégé 亲手写的文件，**禁止只测"我们导出→我们导入"**（那证明自洽，不证明兼容） |
| 双入口 | CLI（`onto owl *`）与 MCP（`owl_*` **七**工具，MCP 共 **12** 个）**同源**：同一个库函数、同一个信封、同一诊断集合（AC-30 判）。**不提供** `owl_reason`/`classify`/`consistency` |
| 已知有损 | 见 `05` Q-11～Q-20。`ONTO-LINT-008` 每个源文件必命中一次（只承诺"零 error"不承诺"零诊断"）；`ONTO-LINT-003`/`005` 已退役（不可表达 / 与 `REF-001` 重叠）；N-01 路径查询 **1.39×** 未达成（Q-17，已归因） |
| 与 Protégé 的关系 | **不是「headless 替代」**：能替代「打开—校验—编辑—导出—比对」这层，**不能**替代「推理 + 交互 + 插件 + SPARQL」那层。逐项对比见 [07-与Protégé对比.html](07-与Protégé对比.html)（每行带 AC 证据） |

复跑：

```bash
cargo build --workspace
bash tools/acceptance/run.sh               # 八条 AC 的三态
bash tools/acceptance/run.sh --case AC-01  # 单条
```

组织与协作记录：[06-组织建设方案.html](06-组织建设方案.html)、看板 `org/board.jsonl`、进度叙述 `org/narrative.md`。

## 九、许可与依赖

本项目采用 **MIT** 许可证（见 [LICENSE](LICENSE)）。选择理由：依赖 11/11 全是宽松许可、0 copyleft（[LICENSE-AUDIT.md](LICENSE-AUDIT.md)），MIT 与它们全部兼容；且**公开仓库必须先有许可证**——没有 LICENSE 的公开仓库在法律上等同"保留所有权利"，别人连 fork 都不合法。设计上借鉴了 headless 建模工具“小内核 + 声明式语言 + CLI/MCP 同源”的思路，但不复制其代码；依赖选型时需单独核查许可证兼容性，避免把 GPL 代码带入需要宽松许可的分发场景。

依赖现状：11 个传递依赖全部为宽松许可（MIT / Apache-2.0 / Unlicense / Unicode-3.0），**0 个 copyleft**；该结论由打包脚本的许可证门禁执行，不是靠人工阅读：[LICENSE-AUDIT.md](LICENSE-AUDIT.md)。

> **第一次用？看 [docs/quickstart.html](docs/quickstart.html)**（5 分钟：安装 → init → 校验 → 故意报错 → 出图 → 零 JS 实时 → MCP），所有输出为真机实测。

## 十、安装、构建与打包

三种装法并列。**要不要 Rust 工具链**是它们的分界线：

| 装法 | 命令 | 需要 | 落在哪 |
|---|---|---|---|
| **预编译（推荐）** | `curl -fsSL https://raw.githubusercontent.com/shark2202/onto/main/scripts/install.sh \| sh` | 只要 `curl` + `tar` | `~/.local/bin/{onto,onto-mcp}` |
| `cargo install` | 见 10.2 | Rust 工具链 | `~/.cargo/bin/{onto,onto-mcp}` |
| 源码构建 | 见 10.3 | Rust 工具链 | `target/release/{onto,onto-mcp}` |

> **两个二进制必须装在同一个目录**——三种装法都自动满足，手工拷贝时不要只拷一个。
> `onto mcp` 是**代理**：按 `ONTO_MCP_BIN` → **与 `onto` 同目录** → `PATH` 的顺序找 `onto-mcp`。
> 只装 `onto` 会让 MCP 模式直接报 `ONTO-IO-001`（缺陷 #32），而 CLI 模式看起来一切正常。

### 10.1 预编译（一行，推荐；不需要 Rust）

```bash
curl -fsSL https://raw.githubusercontent.com/shark2202/onto/main/scripts/install.sh | sh

# 换安装目录 / 钉版本：
curl -fsSL https://raw.githubusercontent.com/shark2202/onto/main/scripts/install.sh \
  | sh -s -- --prefix "$HOME/bin" --version v0.1.2
```

发布矩阵：`aarch64-apple-darwin`、`x86_64-apple-darwin`、`x86_64-unknown-linux-gnu`。其它平台脚本会**明说「该平台暂无预编译产物」**（不去猜一个不存在的资源名）；请走 10.2 / 10.3。

脚本做四件事，任何一件不过就**非 0 退出**，且安装目录里**不留下半截文件**（先写同目录 `.tmp`，两个都落地才 `rename`）：

1. 按 `uname -s` / `uname -m` 选 target；
2. 下载 `onto-<ver>-<target>.tar.gz` 并**校验 sha256**——取不到 `.sha256` 就**拒绝安装**，不静默跳过校验；
3. 两个二进制再分别与包内 `manifest.json` 记录的 sha256 **逐字节比对**；
4. 装完**真跑一次** `onto mcp`（stdin 关闭）确认它确实找到了同目录的 `onto-mcp` —— 不是只检查文件在不在。

离线自检（不联网，走**同一条**校验路径）：

```bash
bash scripts/package.sh --no-build --verify-twice          # 出 target/dist/onto-<ver>-<target>/
bash scripts/install.sh --from-dist target/dist/onto-0.1.2-$(rustc -vV | awk '/^host:/{print $2}') \
     --prefix /tmp/onto-try
```

发布流水线在 [.github/workflows/release.yml](.github/workflows/release.yml)：tag `v*` 触发，三个 target 各出 `onto-<ver>-<target>.tar.gz` + `.sha256`，挂到 Release；每次发布前 CI 会用 `install.sh --from-dist` **把自己刚打出来的包装一遍**当门禁。

### 10.2 `cargo install`（有 Rust 工具链，但不改仓库）

```bash
cargo install --path crates/onto-cli --locked    # onto
cargo install --path crates/onto-mcp --locked    # onto-mcp（两者都落 ~/.cargo/bin，同一目录）
onto --version                                   # onto 0.1.2 (model_format 0.1)
```

### 10.3 从源码构建（无网络）

```bash
cargo build --release --locked --offline -p onto-cli --bin onto
cargo build --release --locked --offline -p onto-mcp --bin onto-mcp
./target/release/onto --version        # onto 0.1.2 (model_format 0.1)
```

- `--offline` 是默认要求：依赖只用 `Cargo.lock` 已锁定的版本，构建期不访问网络（AC-13 的断网构建面）。首次在没有本地 registry 缓存的机器上构建才需要去掉 `--offline`。
- macOS 上 `otool -L` 只列出 `libSystem`，除系统库外无运行时依赖（N-02）。
- release profile 由根 `Cargo.toml` 固定：`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、`strip = "symbols"`、`incremental = false`（`codegen-units = 1` 不只是优化，也是**两次构建字节可比**的前提）。

### 10.4 用打包脚本出发布物

```bash
bash scripts/package.sh --verify-twice              # 本机 target
bash scripts/package.sh --no-build --target x86_64-apple-darwin --verify-twice   # 交叉
```

产物落在 `target/dist/onto-<version>-<target>/`（`target/` 已被忽略，打包不会弄脏工作区）：

| 文件 | 内容 |
|---|---|
| `onto` | CLI release 二进制（本机实测 2,553,952 字节 / 2.44 MiB） |
| `onto-mcp` | MCP stdio 服务端（本机实测 2,155,392 字节 / 2.06 MiB）；**与 `onto` 同目录才能被 `onto mcp` 找到** |
| `LICENSES.md` | 依赖许可证清单，从 `cargo metadata` 生成，不手抄（N-10） |
| `manifest.json` | 版本、平台、`rustc`、**两个二进制各自的 bytes/sha256**、体积（合计）、`Cargo.lock` 哈希、依赖清单；键排序、无时间戳、无绝对路径 |

脚本自带四个判据，任何一条不过就**拒绝产出**（而不是打印警告了事）：

1. **离线构建**：`cargo build --release --locked --offline`，不一致即失败；
2. **许可证门禁**：依赖出现 copyleft 或**未知**许可证 → 退出码 1（判据见 [LICENSE-AUDIT.md](LICENSE-AUDIT.md) §2）；
3. **确定性**：`--verify-twice` 要求两次装配逐字节相同，否则退出 1；
4. **体积**：超过 02 §17 的 ~10 MB 目标时不静默放过 —— `manifest.json` 标 `size_within_target: false` 并在产物内写 `SIZE-EXCEEDED.md`，要求发布说明写原因。

常用开关：`--out <dir>` 指定输出目录、`--no-build` 复用已有产物、`--target <triple>` 交叉构建（产物改指 `target/<triple>/release`，目录名随之变）、`--online` 显式允许联网、`--license-check <metadata.json>` 只跑许可证门禁（供自检注入坏数据）。

### 10.5 卸载

```bash
rm -f ~/.local/bin/onto ~/.local/bin/onto-mcp      # 预编译装法
cargo uninstall onto-cli onto-mcp                  # cargo install 装法
```

`onto` 不为自身创建配置文件；读写范围默认限制在当前项目根（`--root`），越界路径报 `ONTO-SEC-001`（AC-13）。

### 10.6 性能与体积现状

基准六组的实测与**未触发项**见 [BENCH.md](BENCH.md)。`query`（p50 0.697 s / 目标 0.5 s，**1.39× 未达成**，已归因）与 `render`（p50 0.059 s，PASS 51×）两组已结案；未达成项按 04 §9.2 记录原因与后续，**不静默改目标**。
