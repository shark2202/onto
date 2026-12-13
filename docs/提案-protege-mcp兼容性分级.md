# 提案：与 protege-mcp 的兼容性分级（C0–C5）

> 状态：提案。触发来源：产品要求「onto 要能完全兼容 protege-mcp，**并且不依赖 Protégé**」。
> 本文的作用是把这个要求**变成可判定的**——否则"完全"无法验收，做完也没人能说对错。
>
> **第二条约束改变了验收对象**：`protege-mcp` 有两种存在形式——
> (a) Protégé Desktop 插件（117 工具，改活动本体）；
> (b) **`protege-mcp-cli` 无头模式**（stdio，README 自报 45 工具 parity，不需要 Protégé、不需要 GUI）。
> "不依赖 Protégé" 直接把 (a) 排除，所以**验收对象是 (b)**，不是整个 protege-mcp。

## 一、为什么先分级

`protege-mcp` 不是一个工具，是**六层叠起来的东西**：传输（HTTP/stdio）· 工具面（117 个）·
模型往返（OWL 2 四种序列化）· 语义（推理机）· 宿主（Protégé GUI 生命周期）· 治理（OAuth/审计/三态网关）。

"完全兼容"如果指全部六层，那等于把 `onto` 重写成它；如果指某一层，那可以逐层判定。
所以下面按层给判据，每层只有三种结论：**可做 / 部分可做 / 不可做**，且都写清"不可做"的物理原因。

## 二、分级与判据

| 级 | 内容 | 判据（可机检） | 现状 | 结论 |
| :--- | :--- | :--- | :--- | :--- |
| **C0** | 模型往返 | `X.owx` → `onto owl import` → `onto owl export` → 与 `X.owx` 的**公理集合**逐条相等（用 rdf4j/ROBOT 判，不用自己的判定） | `owl import/export` 支持 functional/rdfxml/turtle/**owlxml**；有 20 项损失清单（Q-12），但**尚未做"往返后公理集合不变"的判据** | **可做，且是第一步** |
| **C1** | 传输 | 同一 MCP 客户端连两种 server，`initialize`/`tools/list`/`tools/call` 的报文结构一致 | onto 只有 stdio；protege-mcp GUI 面为 HTTP+OAuth，headless 可 stdio | **部分**：stdio 已通；HTTP 需放弃"不开端口"（NFR-01 例外，须显式批准） |
| **C2** | 工具名与 schema | protege-mcp 的工具名在 onto 侧可调用，且 `inputSchema` 逐字段一致 | onto 12 个工具，命名与参数均不同 | **可做（适配层）**，但必须带降级信号，见三·铁律 1 |
| **C3** | 工具语义 | 同一模型、同一调用，两边**结论等价** | 推理类（一致性/蕴含/DL query/CQ）onto 无对应物（NG-01） | **部分**：非推理类可对拍；推理类必须返回 `unsupported`，不得近似 |
| **C4** | ~~宿主生命周期~~ | ~~改活动本体、进 Undo 栈、跨窗口 broker~~ | — | **不在范围**：与"不依赖 Protégé"直接矛盾，故删除该级，不再作为兼容目标 |
| **C5** | 治理 | OAuth/token、能力模型、审计流、三态网关（pass / fail / error） | onto 无认证无审计；网关仅二态 | **可做**：审计流与三态网关与"无端口"不冲突，优先 |

## 三、三条铁律（比分级更重要）

1. **不许假等价。** onto 不具备的语义，工具必须返回 `unsupported`（或三态网关里的 error / not-applicable），
   **不得返回近似结论**。同名不同义是这套兼容方案唯一的致命风险：调用方会以为拿到了 protege-mcp 的结论。
2. **不当别名骗调用方。** C2 的适配层必须让调用方**能看出自己在跟谁说话**（例如 `tools/list` 里保留
   `_onto_native: true` 或等价标记），否则"兼容"就变成了"冒充"。
3. **不为兼容牺牲自身契约。** 闭世界校验（02 §5.3）、字节确定性快照、20 项损失清单**不得**因兼容而弱化；
   一旦弱化，`onto` 反过来不再满足自己的 AC。

## 四、分阶段

| 阶段 | 内容 | 退出条件 | 成本 |
| :--- | :--- | :--- | :--- |
| **P1** | C0 往返判据 + C5.3 三态网关 | 用 protege-mcp 仓库的 `cli/src/smoke/ontology.ttl` 做输入，往返后公理集合逐条相等；`--strict` 引入第三态后 B1 类问题从根上消失 | 中 |
| **P2** | C2 适配层（只做非推理类工具）+ C1 stdio 互通 | 同一客户端脚本分别打两个 server，`tools/list` 与至少 3 个工具调用成功且标注清晰 | 中 |
| **P3** | C3 非推理类语义对拍 | 同一模型 5 个操作两边结论逐字段一致；推理类一律 `unsupported` | 大 |

## 五、明确不做

| 项 | 原因 |
| :--- | :--- |
| **C4 宿主生命周期** | 无头二进制没有"活动本体"，这不是取舍是物理约束。要它就得另做一个 Protégé 插件，那就是另一个产品 |
| 推理类工具的等价实现 | 违反 NG-01；除非批准引入推理机，而那会把单二进制变成 JVM 依赖 |
| 为了兼容引入 HTTP 而无 NFR-01 例外批准 | 安全与离线约束是硬契约，例外必须留痕 |

## 六、待决策（阻塞项）

1. **C1 的 HTTP 传输是否批准为 NFR-01 的显式例外？** 不批准则"完全兼容"上限就是 stdio + C0/C2/C3/C5。
2. **"完全兼容"的验收门槛定在哪一级？** 建议声明为 **C0 + C2 + C3（非推理）+ C5**，并书面写明 C4 不做。
3. C2 的降级信号用什么字段（`_onto_native` / `degraded` / 三态网关的 error）——需与调用方约定。

## 七、在"不依赖 Protégé"下的真实目标

```
验收对象 = protege-mcp-cli（无头、stdio、~45 工具）
输入     = OWL 2 文件（functional / rdfxml / turtle / owlxml）
约束     = 不装 Protégé、不装 JVM、单二进制
```

这比"兼容整个 protege-mcp"窄得多，也**可判定得多**。剩下的难点只有一个：
**45 个工具里，有多少依赖 onto 不打算具备的引擎。**

### 7.1 工具按依赖分三类（这是分类框架，不是清单）

| 类 | 依赖 | onto 的处置 | 例（按工具语义归，非逐个点名） |
| :--- | :--- | :--- | :--- |
| **A 纯结构** | 本体解析 + 图/公理结构 | **可等价实现** | 结构校验、导入图分析、语义 diff、摘要/统计、RO-Crate 元数据、导出 |
| **B 需查询引擎** | SPARQL / SHACL 引擎 | **需嵌入引擎**，否则 `unsupported` | SPARQL 查询、SHACL 校验、模板编译 |
| **C 需推理机** | OWL 2 DL 推理（HermiT 类） | **必须 `unsupported`**（违反 NG-01） | 一致性检查、蕴含、DL query、CQ 验证、推理后 diff |

**"完全兼容"的可判定形式因此是**：A 类等价率 100%，B 类"引擎已嵌入或显式 unsupported"，C 类**全部**显式 unsupported，
且**调用方能在调用前就看见哪一类**——这靠下面的兼容报告，不靠口头承诺。

### 7.2 验收工具：`onto compat check`（本提案的核心交付）

没有这个命令，"完全兼容"永远是一句形容词。它应当输出：

```
tool                          class   onto_status      note
validate_ontology_structure   A       equivalent       —
semantic_diff                 A       equivalent       —
query_sparql                  B       engine|unsupported  (SPARQL 引擎未嵌入)
check_consistency             C       unsupported      OWL 2 DL 推理不在内核（NG-01）
...
coverage: A 12/12 · B 0/4 · C 0/9 · 显式 unsupported 13 · 未覆盖 0
```

判据（可机检）：
1. 每个 protege-mcp-cli 工具都在表里，**没有"未覆盖"**（否则就是悄悄少给）；
2. `unsupported` 的工具调用返回 `isError: true` + `KN-UNSUPPORTED` 类码，**不返回近似值**；
3. 覆盖率数字随版本只增不减（写进 AC）。

### 7.3 下一步（P1）具体动作

1. **提取 protege-mcp-cli 的工具清单**（45 个，含名字与 inputSchema）——这是所有分类与判据的输入。
   *本次研究未能完成：`fetch_content` 的临时克隆已被清理，且 117 工具页面过大。*
2. 按 7.1 三类打标，产出 `compat-matrix.tsv`。
3. 用 `protege-mcp-cli` 的 smoke 用例（其仓库 `cli/src/smoke/ontology.ttl` 等）做 A 类的逐工具对拍。

## 八、"存储完全兼容并且一致"的可判定定义

要求原文：**存储完全兼容并且一致**。这句话必须落成三个可机检的判据，否则无法验收。

### 8.1 三个判据

| 判据 | 定义 | 判定手段 |
| :--- | :--- | :--- |
| **S1 序列化覆盖** | `functional` / `rdfxml` / `turtle` / `owlxml` 四种，任意一种读入都能无损回写任意一种 | 4×4 往返，公理集合逐条相等 |
| **S2 规范字节一致** | 同一模型两次产出**逐字节相同**；Protégé 侧另存同义模型后，`to_canonical_bytes()` 结果仍稳定 | 连续两次 `hash` 相等 + RDFC-1.0 规范化 |
| **S3 外部裁判** | 等价性由第三方判（rdf4j / ROBOT / rdflib），**不用 onto 自己的 diff** | 裁判输出 + 判据脚本入库 |

### 8.2 接缝已经存在（这是可行性关键）

`onto-core` 已经把存储与语义分开了：

```
ModelView::to_canonical_bytes()   // 规范字节由模型侧产出，存储侧不解释
Storage                           // 只做字节级原子存取
--adapter <file|stub>             // 只改字节存取路径，不改模型语义（R-16 / AC-18）
```

因此"存储换成 OWL 2"的正确做法是：**新增一个 `owl` adapter + 让 `to_canonical_bytes()` 产出规范化 OWL**，
而不是改内核。这条接缝是这次要求能落地的唯一原因。

### 8.3 10 项损失的三分类（决定"一致"能不能归零）

现状 10 个 `Loss::*` 变体。它们不是同一种东西：

| 类 | 损失项 | OWL 2 能否承载 | 处置 |
| :--- | :--- | :--- | :--- |
| **① 我们没做全** | `EntityId`（OWL 2 有 `HasKey`）、`EnumIdentity`（`owl:oneOf`/datatype）、`Imports`（`owl:imports` 原生）、`ValuePrecision`（`xsd:decimal`）、`DeclSpan` / `Annotations` / `DefaultNamespace`（annotation） | **能** | **补实现 → 归零** |
| **② OWL 真没有，但能合法存放** | `ConstraintIdentity`（`acyclic`/inverse 身份）、`PredicateParams`（约束谓词参数） | **不能表达，但可作为 annotation 存进 OWL 文件** | 存进 annotation + 由 SHACL/内核解释；**"存储兼容"仍成立**（文件是合法 OWL） |
| **③ 语义必须外置** | `RelationInference`（推导规则）、闭世界 `require`/`range` 等 | **不能** | 移入 SHACL；内核 `validate` 语义必须重新定义 |

**结论**：`存储兼容` 可以做到 100%（②类靠 annotation）；`存储一致` 的 ①类可归零；
**②③类不可能"用 OWL 公理一致"**，只能"文件一致 + 语义由 onto 定义"。

### 8.4 一个不可约的冲突（必须显式决定）

`require` 的语义是「**缺失即错误**」（闭世界，02 §5.3）。OWL 2 里 `min 1` 的语义是「缺失则不一致」（开世界）。
**这不是实现问题，是语义问题。** 存储换成 OWL 后，`validate` 只有两条路：

| 选项 | 后果 |
| :--- | :--- |
| **a. `validate` 以 SHACL 为准** | 与 OWL 存储自洽；但 require/range 的报错码与文案要重写，AC 判据大面积变更 |
| **b. `validate` 仍由内核解释 annotation 里的约束** | 存储兼容、语义私有；AC 不变，但"OWL 文件里的约束"对外部工具不可见（Protégé 看不见这些约束） |

**建议 b**：先满足"存储兼容且一致"，把语义迁移作为独立议题；否则这次要求会连带推翻 33 条 AC。

### 8.5 工作量与顺序

| 步 | 内容 | 判据 |
| :--- | :--- | :--- |
| 1 | `owl` adapter + `to_canonical_bytes()` 产 Turtle（含 RDFC-1.0 规范化） | S2 |
| 2 | ①类 7 项补齐（HasKey / oneOf / imports / decimal / span / annotation / prefix） | S1 4×4 往返公理集合相等 |
| 3 | ②类改存 annotation（保留现有解析路径） | S1 + 现有 AC 不回退 |
| 4 | 外部裁判接入（rdf4j/rdflib） | S3 |
| 5 | ③类（SHACL 承接 / `validate` 语义）——**最后做，且单独决策** | 8.4 选定方案后 |

**顺序不能倒**：1 与 2 是"存储兼容"的全部；3 是"一致"的关键；5 会改契约，必须单独批准。

## 九、headless 面的真实构成（已取到源码，改变了成本判断）

来源：`core/.../core/headless/HeadlessToolCatalog.java`（实测读取，非 README 推测）。

`HeadlessToolCatalog` 的自我描述是「**deliberately small, project-confined headless subset**」，
**且它不是"编辑 OWL 的无头版"**——编辑留在 GUI 插件。它实际是**一条受治理的项目流水线**：

| 组 | 工具 | 数量 | onto 现状 |
| :--- | :--- | :--- | :--- |
| 入口/自述 | `get_headless_capabilities` | 1 | 无（等价于 `spec --json`，可做） |
| 政策 | `validate_project_policy` | 1 | 无（onto 有 policy 吗？无） |
| **推理机** | `get_reasoner_capabilities`、`validate_rules`、`materialize_inferences`、`commit_materialization` | 4 | **不可能**（NG-01） |
| **SSSOM 映射治理** | `list_mappings`、`add_mapping`、`update_mapping`、`remove_mapping`、`update_mapping_set_metadata`、`extract_mappings_from_ontology`、`import_sssom`、`export_sssom`、`validate_mappings`、`stage_mapping_candidates`、`preview_mapping_triage`、`commit_mapping_triage` | **12** | **完全没有**（onto 无映射存储、无 revision CAS、无 triage） |
| 模板编译 | `inspect_ontology_template`、`compile_ontology_template`（ROBOT / OTTR） | 2 | 无 |
| 项目 QC | `run_project_qc`（**bundled headless reasoner** + graph_mode + obfuscate） | 1 | 部分（结构类可做，推理类不可） |
| 导入锁 | `verify_import_lock`、`write_import_lock`（checksum + dry-run + 原子替换） | 2 | 无 |
| 发布门禁 | `run_release_gate`、`prepare_release`（failure-atomic 目录发布） | 2 | 无 |
| 审计导出 | `export_audit_log`（合并脱敏审计流） | 1 | 无 |
| 接地信号 | `export_grounding_signals` 类 | 1 | 无 |
| 其余 parity | `HeadlessParityToolSchemas.toolNames()`（源码里未内联，需再取一次） | ~18（凑到 README 的 45） | — |

### 9.1 这改写了"完全兼容"的含义

用户要求的是「完全兼容 headless 模式 + 存储完全兼容一致」。按源码，**"存储"不止 OWL 一种**：

```
OWL 2（四种序列化）
SSSOM 1.0 TSV（含 revision CAS、prefix_map、triage sidecar）
import lock（确定性锁 + checksum）
release manifest / bundle（failure-atomic 目录）
audit JSONL（脱敏、owner-only、可合并）
project policy（v1/v2/v3）
```

也就是说：**"存储完全兼容并且一致"是 7 种产物的一致，不是 1 种。** §八 的 S1–S3 只覆盖了第一种。

### 9.2 结论（成本必须重估）

| 项 | 判断 |
| :--- | :--- |
| A 类（纯结构）可等价实现 | **只有约 3–5 个工具**（自述、政策校验、导入锁校验，可能加 grounding） |
| B 类（需引擎） | SSSOM 治理 12 + 模板 2 + QC 1 + 发布 2 + 审计 1 ≈ **18 个**，都是"新造子系统"，不是"接一个库" |
| C 类（需推理机） | **4 个**，NG-01 下永久 unsupported |
| 真正的工作量 | **不是"加 adapter + 补 7 项损失"，而是重写一条治理流水线**（映射存储/发布门禁/审计/策略） |

**因此需要一次明确的取舍**：
1. **窄目标（建议）**：兼容 = `get_headless_capabilities` + `validate_project_policy` + `verify_import_lock` + A 类 parity 工具；
   其余**全部显式 `unsupported`** 并由 `onto compat check` 列出。这样"完全兼容"有可判定的形态，且不假装具备治理能力。
2. **宽目标**：真去实现 SSSOM/发布/审计/模板/推理——那是把 `onto` 变成第二个 `protege-mcp-cli`，成本与 26 万行 Java 同级，且与"单二进制、不推理"的定位冲突。

## 十、宽目标路线（用户已选定：完整实现 headless 面）

**目标陈述**：`onto` 在**不依赖 Protégé**的前提下，等价实现 `protege-mcp-cli` 的 headless 面（~45 工具），
且存储（OWL 2 / SSSOM / import lock / release manifest / audit / policy）与之完全兼容且一致。

**性质**：这不是兼容改造，是**用 Rust 重写一条受治理的发布流水线**。工作量与 26 万行 Java 的核心子集同级。

### 10.1 唯一的物理阻塞（必须现在拍）

4 个工具（`get_reasoner_capabilities` / `validate_rules` / `materialize_inferences` / `commit_materialization`）
与 `run_project_qc` 的推理档，都要求 **OWL 2 DL 推理**。Rust 生态**没有**成熟的 SROIQ 推理机。可选项只有三个：

| 选项 | 后果 | 是否满足"不依赖 Protégé" |
| :--- | :--- | :--- |
| **A. 嵌入独立推理机**（Konclude C++ / HermiT 独立进程 / ROBOT） | 破坏"单二进制"；需分发第二个产物、处理跨平台 | ✅ 满足（Protégé ≠ 推理机） |
| **B. 用 Rust 实现 EL/RL 子集推理** | 只能覆盖 EL++/RL，**SROIQ 不可达**；正确性风险高 | ✅ 但工具语义不完整 |
| **C. 显式 `unsupported`** | 与"宽目标=完全兼容"矛盾 | — |

**必须选 A 或 B**；选 A 需接受"双产物"，选 B 需接受"推理面不完备"。**不选 = 这 5 个工具永远 unsupported。**

### 10.2 六条工作流（顺序即依赖）

| # | 工作流 | 范围 | 判据（可机检） | 依赖 |
| :--- | :--- | :--- | :--- | :--- |
| **W1** | 存储地基 | `owl` adapter + `to_canonical_bytes()` 产规范化 Turtle（RDFC-1.0）；§八 ①类 7 项损失补齐 | 4×4 序列化往返公理集合相等；两次产出字节相同 | 无（**可立即开始**） |
| **W2** | 治理地基 | 三态网关（pass/fail/error）+ 审计流（owner-only、脱敏、可合并）+ 项目根 confinement 强化 + capability 模型 | `--strict` 不再必然失败；每次调用产生一条审计记录；越界返回 `ONTO-SEC-001` | 无（**可立即开始**） |
| **W3** | SSSOM 子系统 | 映射存储（TSV + revision CAS + prefix_map）+ sidecar triage + 12 个工具处理器 | 12 工具与 protege-mcp 输入/输出 schema 逐字段一致；CAS 冲突可复现 | W1（需 OWL 侧 IRI/前缀解析） |
| **W4** | 发布链路 | import lock（确定性 + checksum）、release gate、prepare_release（failure-atomic 目录）、policy v1–v3 校验 | 同一项目两次 lock 字节相同；失败发布不留半成品 | W1 + W2 |
| **W5** | 模板 | `inspect_ontology_template` / `compile_ontology_template`（OTTR 1.0 子集 + ROBOT 1.9 TSV/CSV） | 与 ROBOT/OTTR 官方样例输出一致（外部裁判） | W1 |
| **W6** | 推理面 | 上文 §10.1 选定方案 + QC 的 `graph_mode=asserted/entailed/both` | 与 HermiT 在同一批公理上的分类结果一致（外部裁判） | W1 + 阻塞解除 |

### 10.3 里程碑

| 里程碑 | 内容 | 判据 |
| :--- | :--- | :--- |
| M1 | W1 + W2 | §八 S1/S2 通过；三态网关落地；审计流可导出 |
| M2 | W3 + W4 | 12 个 SSSOM 工具 + 4 个发布工具 schema 一致、行为可复现 |
| M3 | W5 | 模板编译与外部裁判一致 |
| M4 | W6 | 5 个推理相关工具上线（或按 §10.1-B 标注子集） |
| 全程 | `onto compat check` | 覆盖率只增不减；未覆盖数为 0；unsupported 显式列出 |

### 10.4 立即可以开工的三步（不依赖任何决定）

1. **W1**：`owl` adapter + RDFC-1.0 规范化（§八 S1/S2）
2. **W2**：三态网关（同时修掉 B1 的根因）+ 审计流
3. **补齐清单**：取 `HeadlessParityToolSchemas.java` 的 ~18 个工具名，产出 `compat-matrix.tsv`（`onto compat check` 的输入）

### 10.5 必须同时接受的三条代价（写进契约，不是提醒）

1. **不再是单二进制**（若选 §10.1-A）；分发与 CI 要做两产物验证。
2. **依赖面变大**：SSSOM/OTTR/ROBOT/RDFC-1.0 各自有规范版本与兼容矩阵，需与 `code table` 同级治理。
3. **`validate` 语义二选一**（§8.4）：选 a 则 33 条 AC 重写；选 b 则 OWL 文件里的约束对外部工具不可见。

## 十一、决策记录：推理面选 B（Rust 实现 EL/RL 子集）

**决定**：W6 不嵌入外部推理机（不选 A），改为**用 Rust 实现 EL++ / RL 子集推理**。
**已知代价（接受）**：SROIQ 不可达 → 5 个推理相关工具的语义**不完备**。

### 11.1 支持面与拒绝面（必须机检，不能靠文档）

| 项 | 支持 | 必须**拒绝**（不是猜） |
| :--- | :--- | :--- |
| 档位 | `EL++`（⊥、⊓、∃、⊤、命名类、传递性、域/值限制的子集）、`RL`（datalog 可表达片段）、`RDFS` | 不在所选档位的公理 |
| 查询 | 类包含（subsumption）、实例分类（instance checking）、不一致检测（档位内） | `cardinality >= n`、`disjoint union`、`inverse` 参与的分类、`negation` 参与的分类 |
| 判定 | 档位内给出 **complete** 结论 | 档位外必须返回 `unsupported_axioms` 列表 + `completeness: "subset"`，**不得给近似结论** |

### 11.2 契约变更（必须同步进 03 与 AC）

每个推理类工具的输出必须新增两个字段（缺一即视为违约）：

```
reasoner_profile: "EL++" | "RL" | "RDFS"      // 这次判定实际用的档位
completeness:     "complete" | "subset"       // subset ⇒ 必须同时给 unsupported_axioms[]
unsupported_axioms: [<axiom 摘要>]            // completeness=subset 时非空
```

**三态网关因此需要第四种信号**：`status = pass | fail | error`，外加 `completeness` 维度。
不要把它塞进 status —— 会把"不完备但没发现问题"伪装成 `pass`（这正是 B1 同一族的假绿）。

### 11.3 W6 的实施与判据

| 步 | 内容 | 判据 |
| :--- | :--- | :--- |
| 1 | 档位检测器：解析出的公理集合能否归入 EL++/RL/RDFS | 对 HermiT 测试集给出与 OWL API profile checker 一致的档位判定 |
| 2 | EL++ 分类（completion/子类闭包）+ 一致性 | 在**限定 EL++ 语料**上与 HermiT 分类结果逐类相等 |
| 3 | RL 的 datalog 化（规则集可枚举） | 同一语料上与 HermiT 的实例检查结果一致 |
| 4 | 档位外拒绝路径 | 给定含 `minimumCardinality` 的本体，工具必须返回 subset + 非空 unsupported_axioms |
| 5 | `run_project_qc` 的 `graph_mode=entailed` | 仅当档位内可用；档位外降级到 `asserted` 并标注 |

**风险与缓解**：手写 EL++ completion 的正确性风险高。缓解三条：
(a) **差分测试**：语料限定在 EL++，判据是与 HermiT/OWL API 的**分类结果逐类相等**（不是"跑通"）；
(b) **拒绝优先**：档位检测排在分类之前，任何越界公理立即进入 `unsupported_axioms`，不进入推理；
(c) **不承诺一致性检查的完备性**：`check_consistency` 在档位外的结论必须标 `subset`。

### 11.4 因此"完全兼容"的最终定义（写死）

> 对 headless 面的每个工具：**要么给出等价结论（`completeness=complete`），要么显式标注不完备（`subset` + `unsupported_axioms`），要么 `unsupported`。不允许第四种：看起来成功。**

这条同时是 `onto compat check` 的最高判据，也是把 B1、B5 那类"假绿"从根上关掉的做法。

## 十二、决策记录：`validate` 语义选 a（以 SHACL 为准）

**决定**：存储换成 OWL 后，`validate` 的闭世界语义由 **SHACL** 承载，不再由内核解释 annotation。
**接受代价**：`require / range / unique / enum / regex / cardinality / disjoint / acyclic / no_overlap`
的全部报错码、文案、判据重写；**33 条 AC 需重新基线**。

### 12.1 谓词 → SHACL 映射（这是 a 的真实成本，不是 AC 重写本身）

| onto 谓词 | SHACL 表达 | 结论 |
| :--- | :--- | :--- |
| `require X` | `sh:minCount 1`（+ `sh:path`） | ✅ Core |
| `range a b` | `sh:minInclusive` / `sh:maxInclusive` | ✅ Core |
| `enum {...}` | `sh:in` | ✅ Core |
| `regex p` | `sh:pattern` | ✅ Core |
| `unique F` | `sh:maxCount 1`（组合 `sh:path` 聚合） | ✅ 近似（需唯一性键表达） |
| `cardinality R a..b c..d` | `sh:minCount`/`sh:maxCount` on `sh:path` | ✅ Core |
| `disjoint A B` | `owl:disjointWith` 或 `sh:not` | ✅ 可表达（但落在 OWL 公理侧） |
| **`acyclic R`** | 需要**递归/路径可达性** | ❌ **Core 不可表达**（要 SHACL-SPARQL 或专门图检查） |
| **`no_overlap F`** | 需要**区间互不重叠 + 跨实例比较** | ❌ **Core 不可表达**（要 SHACL-SPARQL） |

**所以 a 的隐藏工作项**：`acyclic` 与 `no_overlap` 两条必须引入 **SHACL-SPARQL 子集**（或降级为内核图检查并标注 `completeness=subset`）。
而 `02` 文档明写「v1 只支持 SHACL Core 子集，不支持 SHACL-SPARQL」——**选 a 就等于推翻这句话**，需同步改 02 与码表。

### 12.2 新增/变更的工作量

| 项 | 内容 | 归属 |
| :--- | :--- | :--- |
| SHACL 引擎 | SHACL Core + **SHACL-SPARQL 子集**（仅 acyclic/no_overlap 所需） | W2 扩展 |
| AC 重新基线 | 33 条 AC 中，凡断言 error 码/文案者全部重写；判决需重新生成（binary_sha256 绑定） | **新增 W7**，依赖 W1+W2 |
| 码表 | `ONTO-LINT-*` 中依赖闭世界内核语义的条目，改为「由 SHACL 产出」，码值保留（只增不改） | W1 后立即 |
| 文档 | `02 §5.3`（闭世界）、`02` SHACL 段（不支持 SPARQL）需修订 | 与实现同批 |

### 12.3 一个必须承认的后果

选 a 之后，**OWL 文件本身不再携带 onto 的约束语义**（约束在伴随的 SHACL shapes 里）。
所以"存储完全兼容并且一致"必须补一条：

> **S4 伴随产物一致性**：对外交换时，`model.owl` 必须与 `model.shacl`（或内嵌 shapes）成对出现；
> 只有 OWL 文件时，`onto` 必须**拒绝**声称做过闭世界校验（否则就是"看起来成功"）。

这条与 §11.4 的最终定义同源：**不允许第四种结果。**
