# tests/fixtures —— AC → 文件映射（验收取材表）

> 本文件是 **取材表**，不是判据本身。判据在 01/03/04。
> 每个 `.onto` 样本只声称「它真能触发的那条诊断」，跑不出来的一律标 **未验证**，
> 并写清「为什么跑不出来」与「谁能把它变 verified」。
> 本波（brief #214）新增：AC-06 / AC-08 / AC-09 / AC-10 / AC-12 / AC-16 正反例 / AC-17。
> 本波（brief #229）新增：`inject/sql-ld-hostile.jsonld`（AC-08 的 JSON-LD 注入面，裁决 21）；
> AC-16 口径按 02 §9 新注改为「11 行实开 + 2 行明确不开」（LINT-003 不可表达 / LINT-005 与
> `ONTO-REF-001` 重叠而退役，裁决 19/20）；补齐 §1 表里缺的 AC-13 / AC-14 两行。
> 本波（brief #265）新增：`invalid/require.onto`（AC-19）、`invalid/unique.onto`（AC-20）、
> `invalid/range.onto`（AC-21）——v1 的约束谓语 `require`/`unique`/`range` 首次有 AC 覆盖，见 §1.2。

## 0. 验证口径（先读这一节，否则会误读下表）

**verified** 的定义：本次在 `w4b/fixtures`（基点 `main` = `d76df8c`）上，把一个样本跑完整条
流水线，**真的看到它声称的那个诊断码冒出来**（含判据要求的定位字段），且两次运行字节相同。

> **AC-19/20/21 的 verified 口径（brief #265）不同**：它们在 **CLI 级**取证——
> `w9/fixtures`（基点 `main` = `a2ae8f7`）上直接跑 `onto validate --json`，不看 crate 探针。
> 理由：这三条 AC 判据原文（04 §三）的跑法就是 `onto validate --json`，而 `validate` 已接线；
> 样本只用 02 §4.2 的约束语法写成，未读任何 `crates/` 实现源码（硬规则 R7）。

流水线（只读探针，见 §11）：

```
onto_lang::parse → resolve → to_schema / to_properties → to_graph
onto_core::constraints::check_graph_with_properties
onto_core::evidence::check_evidence
onto_core::lint::check_lint_with(&graph, {as_of, export_target})      ← 本波已实装（原为占位）
onto_core::query::query_path | diff::diff | diff::merge3
onto_render::render / render_with_limits
onto_export::sql::export_sql_ddl | shacl::export_shacl
onto-mcp（stdio，JSON-RPC）
```

**`onto lint` 子命令在 CLI 上仍未接线**（`crates/onto-cli/**` 是 LOCK，实测 `onto lint --json`
只报降级层的 LINT-008，不报 LINT-001..007）。因此 **AC-16 的官方跑法（`onto lint --json`
逐样本核对）现在是 NOT-RUN**；本表里的 LINT 行证据全部来自 crate 级探针。
接线归 @cli（一行 `out.extend(onto_core::lint::check_lint_with(graph, &opts))`）。

**未验证**的四种形态，表中分开标注，不许互相顶替：

| 标注 | 含义 | 谁能把它变成 verified |
|---|---|---|
| `未验证(不可表达)` | DSL 里写不出该条件（业务时间 / 标识符带引号等） | 需要先改语法（03 §6），属 Q-12 范畴 |
| `未验证(未接线)` | 语义层已实装，但命令面还没有出口 | @cli（crates/onto-cli） |
| `未验证(未触发)` | 规则缺输入时根本不跑 ≠ 跑完没发现（04 §5 三态） | 由调用方补输入（as_of / export_target） |
| `未验证(被抢报)` | 现象出现了，但报的是别的码，与本行判据不一致 | @lang 或 @constraints（看板 note 已派） |

**`ONTO-LINT-008` 有两个同码不同层的来源**（下表一律区分）：

1. **降级层**（`onto_lang::lower`，Q-12）把 DSL→内核的有损降级报成 LINT-008，
   `Q-12(d)`（`@key` 注解）与 `Q-12(g)`（逆关系/无环关系身份）**与文件内容无关、必然出现**，
   所以任何样本都命中它 → 「0 诊断的干净基线」不可达。见 §4 D-1。
2. **lint 层**（`onto_core::lint::check_export_compat`，02 §10）按目标格式报
   「该格式无法表达的结构」，只在给了 `export_target` 时跑，级别 warning。

## 1. AC → 文件（逐条 status）

| AC | 文件 | 声称的诊断 / 产出 | 状态 |
|---|---|---|---|
| AC-01 | `invalid/parse-error.onto` | `ONTO-PARSE-001` + 文件:行:列 + hint | **verified**：1 条，`19:1` |
| AC-02 | `invalid/dangling-ref.onto` | `ONTO-REF-001` + subject + span + hint | **verified**：1 条，subject=`D1.station`，`29:3` |
| AC-03 | `invalid/cardinality.onto` | `ONTO-CARD-001` + 冲突实例与基数 | **verified**：2 条（D1、ST1），`32:3` |
| AC-04 | `invalid/cycle.onto` | `ONTO-CYCLE-001` + 完整环路径、顺序稳定 | **verified**：1 条，`27:3`，两次字节相同 |
| AC-05（红·断言形态） | `invalid/missing-evidence.onto` | `ONTO-EVID-001` + subject 指向断言主体 | **verified**：1 条，`19:1`，subject=`pv:Station/ST-001`（`Graph.assertions` 已落地，断言不再被丢） |
| AC-05（红·实体形态） | `invalid/missing-evidence-entity.onto` | `ONTO-EVID-001` + subject + span | **verified**：1 条，subject=`pv:Station/ST-001` |
| AC-05（绿） | `valid/evidence-ok.onto`、`lint/pos/07-evidenced.onto` | 不再报 `ONTO-EVID-001` | **verified**：两文件均 0 条 EVID-001 |
| **AC-06** | **`query/path-3level.onto`** | **`query 'Station -> Device -> Alarm'`：3 行、每行三段实体标识 + `relations` 逐跳可回溯 + 按稳定 ID 排序** | **verified（crate 级）**：`total=3`；`onto query` 未接线 ⇒ CLI 级 NOT-RUN |
| **AC-06（别名）** | **`query/path-alias.onto`** | 段别名改行键名（不做键过滤） | **verified（crate 级）**：columns=`[site,dev,al]`，2 行 |
| AC-07 | `valid/pv.onto`、`valid/roundtrip.onto`、`valid/assertions.onto` | 导出 JSON-LD 再导入，图全等 + 字节一致 | **verified（crate 级）**：30 个样本 `同构=true`；CLI 级归 @cli（已接线 `export --format jsonld`） |
| **AC-08（DSL 面）** | **`inject/sql-ident.onto`** | SQL 关键字型类型名/字段名被双引号定界；目标库解析通过 | **verified（crate 级）**：sqlite3 3.51 建出 2 张表、rc=0；**「类型名带引号/分号/反斜杠」在 DSL 里不可表达**（标识符文法），改由下一行走 JSON-LD 路径 |
| **AC-08（JSON-LD 面，裁决 21）** | **`inject/sql-ld-hostile.jsonld`** | 键名含 `"` / `;` / `\` / `--` / 完整注入载荷的类型名与字段名，经 `import_jsonld` 进模型后导出 SQL DDL：标识符整体定界且内部 `"` 双写；目标库解析通过；封闭集表 `pwned/students/victim/keep` 一个都不出现 | **verified（crate 级 + CLI 导入）**：`onto eval …jsonld` rc=0（5 实体/5 类型/0 诊断）；`export_sql_ddl` 出 5 张表，sqlite3 3.51.0 rc=0，`sqlite_master` 恰 5 表、封闭集 0 命中、载荷表的列恰为 `id,col`；两次导出 sha256 相同。**`onto export --format sql` 未接线**（03 §2.2 承诺、CLI 只支持 jsonld）⇒ CLI 级 DDL 取证 NOT-RUN；详见 §6 |
| **AC-09** | **`valid/pv.onto`（官方样本）+ `render/five-views.onto`（补 evidence/state）** | 同一模型连续渲染两次 SVG，SHA-256 相同 | **verified（crate 级）**：五视图 × 2 次 → `body` 逐字节相同；`onto render` 未接线 ⇒ CLI 级 NOT-RUN |
| **AC-09 边界** | **`render/large-2001.onto`（2001 实体，生成器 `render/gen-large.py`）** | 超 2000 节点 ⇒ `ONTO-LIMIT-001` 拒绝渲染（不截断） | **verified（crate 级）**：`instance` 视图 err=`ONTO-LIMIT-001`「2001 超过上限 2000」；`schema` 视图仍可渲染 |
| AC-10 | `merge/{base,ours,theirs}.onto` | `ONTO-CONFLICT-001`，三方值明确 | **verified（crate 级）**：1 条冲突 `properties.capacity`；`onto diff/merge` 未接线 ⇒ CLI 级 NOT-RUN |
| **AC-10（补齐）** | **`merge-clean/`、`merge-identical/`、`merge-delete-modify/`、`merge-schema/`、`merge-cardinality/`** | 无冲突 / 同改同值 / 删改交叉 / 破坏性 schema / 关系基数 五类 | **verified（crate 级）**：见 §8 冲突矩阵 |
| AC-11 | `tx/snapshot-base.onto` + `tx/illegal-write.onto` | 回滚后快照哈希不变 | **部分 verified**：非法载荷真报 `ONTO-KEY-001` + `ONTO-REF-001`；回滚语义归 @tx-store |
| **AC-12** | **`mcp/invalid/*.jsonl`（13 个单帧样本）** | 非法输入不崩溃，返回结构化信封 | **verified**：13/13 给出声称的码、退出码 0、两次字节相同；见 §9 |
| **AC-13（越界面，可复用）** | **`mcp/invalid/07-path-escape-input.jsonl` / `08-path-escape-output.jsonl`** | 输入路径越界 / 输出路径越界 ⇒ `ONTO-SEC-001`，目标文件不存在 | **verified（MCP 进程级）**：两帧各报 `ONTO-SEC-001`、退出码 0、两次字节相同（§9）。**CLI 面（`--out ../../etc/passwd`）不需要 fixtures**：越界路径由 `tools/acceptance/ac13.py` 内联构造并配 `sandbox-exec` 断网，属 @acceptance 的 OWN |
| **AC-14（基准面）** | **`render/gen-large.py`（确定性生成器）** | 规模样本可复现：同参数两次生成字节相同 | **未验证（由 @acceptance 生成，不入库）**：本目录只留 2001 节点样本（`render/large-2001.onto`，sha256 `5449c5dc…f657d4e1`）；1 万节点 / 5 万边的基准样本由 `tools/acceptance/ac14.py` 的 `generate` 步骤在跑用例时现生成（5 万行入库不值得），本表**不声称**基准数据已由 fixtures 提供 |
| AC-15 | `invalid/multi-code.onto` | 同批跨族码 | **verified（前端）**：`ONTO-REF-001`×1 + `ONTO-TYPE-001`×2 |
| **AC-16** | **`lint/01..13-*.onto`（反例）+ `lint/13-export-loss.onto` + `lint/clean.onto` + `lint/pos/01..13-*.onto`（正例）** | 02 §9 整表 13 行 = **11 行实开 + 2 行明确不开**（第 8 行 LINT-003 不可表达 / 第 10 行 LINT-005 退役） | **11/11 实开行反例 verified（crate 级）+ 13/13 正例 verified**；**2 行明确不开**：第 8 行实测「不出现」，第 10 行**仍被误报为 `ONTO-LINT-005`**（退役实装归 w5/lint #232）；官方跑法 NOT-RUN（`onto lint` 未接线）；逐行见 §2 |
| AC-17 | `valid/pv.onto` + `render/five-views.onto` + `render/large-2001.onto` | 五视图各两次 SHA-256 相同；节点/边数符合预期 | **verified（crate 级）**：见 §7 计数表 |
| **AC-19** | **`invalid/require.onto`** | `ONTO-TYPE-001`(error) + `subject` 指该实体 + message 含约束名与字段名 | **verified（CLI 级）**：`onto validate --json` exit=1，1 条；subject=`req:Device/INV-001`，message 含 `req:must_have_capacity` 与 `capacity`；两次运行字节相同 |
| **AC-20** | **`invalid/unique.onto`** | `ONTO-KEY-001`(error) + message 列出**两个**冲突实体标识与相同取值 | **verified（CLI 级）**：exit=1，1 条；message 列出 `uniq:Station/ST-001`、`uniq:Station/ST-002` 与取值 `福建` |
| **AC-21** | **`invalid/range.onto`** | `ONTO-TYPE-001`(error) + message 写明上/下界与实际值 | **verified（CLI 级）**：exit=1，2 条**同码**（`150` 大于上界 `100` / `-5` 小于下界 `0`），各带 subject 与实际值；两次运行字节相同 |

`valid/pv.onto`、`valid/evidence-ok.onto`、`valid/roundtrip.onto`、`lint/clean.onto`、
`lint/pos/*.onto`、`merge-clean/*`、`merge-identical/*`、`tx/snapshot-base.onto`
实跑均为 **0 条 error**（CLI `onto eval` rc=0）。warning/info 见 §4 D-1。

### 1.1 P1 九条速览（brief #229 收口口径）

「三态」按 04 §5：**verified / 未验证 / 未触发**，不折算 PASS。这一节是**目视索引**，
判据在 01/03/04，证据在 §2/§5–§9 与 §11 的可复跑命令。

| AC | 样本（canonical 名） | fixtures 三态 | 卡在哪（归谁） |
|---|---|---|---|
| AC-06 | `query/path-3level.onto`、`query/path-alias.onto` | **verified（crate 级）** | `onto query` 未接线（@cli） |
| AC-08 | `inject/sql-ident.onto`（DSL 面）、`inject/sql-ld-hostile.jsonld`（JSON-LD 面） | **verified（crate 级）** | `export --format sql` 未接线（@cli） |
| AC-09 | `valid/pv.onto`、`render/five-views.onto`、`render/large-2001.onto` | **verified（crate 级）** | `onto render` 未接线（@cli） |
| AC-10 | `merge/`、`merge-clean/`、`merge-identical/`、`merge-delete-modify/`、`merge-schema/`、`merge-cardinality/` | **verified（crate 级）** | `onto diff/merge` 未接线（@cli）+ 冲突对象缺 `path`（w5/query #230） |
| AC-12 | `mcp/invalid/*.jsonl`（13 帧） | **verified（进程级）** | 非法输入空诊断（w5/mcp #231） |
| AC-13 | `mcp/invalid/07-path-escape-input.jsonl`、`08-path-escape-output.jsonl` | **verified（MCP 进程级）** | CLI `--out` 越界由 @acceptance 内联构造 |
| AC-14 | `render/gen-large.py`（确定性生成器） | **未验证（样本由 @acceptance 现生成）** | 1 万/5 万规模不入库 |
| AC-16 | `lint/01..13-*.onto` + `lint/pos/01..13-*.onto` + `lint/clean.onto` | **11/11 实开行 verified；2 行明确不开：第 8 行不出现、第 10 行仍红** | `onto lint` 未接线（@cli）+ LINT-005 退役实装（w5/lint #232） |
| AC-17 | 同 AC-09 | **verified（crate 级）** | 同上 |

### 1.2 P2 约束谓词三条（brief #265 收口口径）

只补 **能红的三个**谓词。判据原文见 04 §三 AC-19/20/21，语法见 02 §4.2（`constraint … on <类型> { <谓词> <字段> … }`）。
**每个样本只为一个 AC 服务**，一个字节都不夹带别的码（AC-16 就是这么坏的）。

| AC | 文件 | 谓词 | 构造（故意违反的那一处） | 实测（`onto validate --json`） |
|---|---|---|---|---|
| AC-19 | `invalid/require.onto`（23 行） | `constraint must_have_capacity on Device { require capacity }` | `Device.capacity` 声明为 `decimal?`（可缺），实体 `D1` **不给** `capacity` | exit=1；`ONTO-TYPE-001`×1，subject=`req:Device/INV-001`，message「缺少约束 req:must_have_capacity 要求的属性 capacity」 |
| AC-20 | `invalid/unique.onto`（16 行） | `constraint region_unique on Station { unique region }` | `ST1`、`ST2` 的 `region` **同值** `"福建"`（`code` 是 `@key`，不参与本判据） | exit=1；`ONTO-KEY-001`×1，message 含 `uniq:Station/ST-001`、`uniq:Station/ST-002`、`（福建）` |
| AC-21 | `invalid/range.onto`（15 行） | `constraint capacity_range on Device { range capacity 0 100 }` | `D1=150.0` **超上界**、`D2=-5.0` **低于下界** | exit=1；`ONTO-TYPE-001`×2（同码），「150 大于上界 100」「-5 小于下界 0」，subject 分别指 `D1`/`D2` |

口径（写进本表，避免误读）：

- **同码多条不是「第二个不同码」**：`range.onto` 的 2 条都是 `ONTO-TYPE-001`（04 AC-21 要求同时覆盖上界与下界），§10.3 的「不得出现第二个不同码」仍然成立。
- **每个样本的其余部分都合法**：被引用实体都存在（无 `ONTO-REF-001`）、键唯一（无 `@key` 重复）、无环、无基数越界、无断言（无 `ONTO-EVID-001`）。
- **反向对照（不是本目录的样本，只作自证）**：把三条约束写成全部满足的模型（`region` 各不相同、`capacity` 都在 `[0,100]`、`capacity` 都给了）时 `onto validate --json` → `ok=true`、`diagnostics=[]`、exit=0 ⇒ 判据**不天生红**。
- **v1 不开的四个谓词（`enum`/`regex`/`no_overlap`/`disjoint`）本目录不提供样本**，判据是「不出现」而不是「未观测」（02 §4.2 逐条理由、05 Q-18 登记）；「不产生任何诊断」由 @constraints 的 brief #267 取证，不在本 OWN。
- **确定性**：三个样本各连跑两次，`stdout` 逐字节相同（退出码 `1/1`）。

## 2. AC-16：02 §9 整表 13 行（正例 + 反例）

口径：**整表 13 行**（裁决 6(4)），不是 13 个 LINT 码。按 02 §9 新注，13 行 = **11 行实开 +
2 行明确不开**（第 8 行 `ONTO-LINT-003` 不可表达、第 10 行 `ONTO-LINT-005` 与 `ONTO-REF-001` 重叠
而退役，裁决 19/20，05 Q-16）。两行的判据是**「跑完 lint，该码不出现」**（出现即红），
与 04 §5 的「未触发」不是同一件事；旧口径里的「未触发/未验证」已作废，不再用于这两行。
正例的判据是**「本行不触发」**；更强的一层是「lint 的 jsonld 目标下 0 条诊断」——
11 行实开的样本里只有第 7 行不满足（证据实体 `E1` 在关系视图里没有边 ⇒ 多一条
`ONTO-LINT-001`，属第 1 行不属第 7 行），已如实登记。

| # | 02 §9 行 | 码 | 级别（02 §9） | 反例（真的触发 / 明确不开） | 正例（不触发） |
|---|---|---|---|---|---|
| 1 | 孤立实体 | `ONTO-LINT-001` | warning | `lint/01-isolated-entity.onto` — **verified**：2 条 | `lint/pos/01-connected.onto` — **verified**：0 条 |
| 2 | 缺失标签/描述 | `ONTO-LINT-002` | info | `lint/02-missing-label.onto` — **verified**：1 条 | `lint/pos/02-labeled.onto` — **verified**：0 条 |
| 3 | 悬空引用 | `ONTO-REF-001` | error | `lint/03-dangling-ref.onto` — **verified**：1 条，`19:36` | `lint/pos/03-resolvable-ref.onto` — **verified**：0 条 |
| 4 | 基数冲突 | `ONTO-CARD-001` | error | `lint/04-cardinality.onto` — **verified**：1 条，`21:36` | `lint/pos/04-cardinality-ok.onto` — **verified**：0 条 |
| 5 | 非法环 | `ONTO-CYCLE-001` | error | `lint/05-cycle.onto` — **verified**：1 条，`17:36` | `lint/pos/05-acyclic.onto` — **verified**：0 条 |
| 6 | 重复键 | `ONTO-KEY-001` | error | `lint/06-dup-key.onto` — **verified**：1 条，subject=`pv:Station/ST-001` | `lint/pos/06-unique-key.onto` — **verified**：0 条 |
| 7 | 证据缺失 | `ONTO-EVID-001` | error | `lint/07-missing-evidence.onto` — **verified**：1 条，`14:1` | `lint/pos/07-evidenced.onto` — **verified**：0 条 EVID-001 |
| 8 | 过期主张 | `ONTO-LINT-003` | **v1 不开（退役，02 §9 新注）** | `lint/08-expired-claim.onto` — **明确不开**：DSL 无有效期语法，源文件写不出该现象（裁决 20 / 05 Q-16）⇒ 实测**不出现**（探针四种目标格式均无此码） | `lint/pos/08-not-expired.onto` — 同上：实测**不出现** |
| 9 | 冲突主张 | `ONTO-LINT-004` | warning | `lint/09-conflicting-claim.onto` — **verified**：1 条（覆盖 2 个互不相同的值） | `lint/pos/09-consistent-claim.onto` — **verified**：0 条 |
| 10 | schema 漂移 | `ONTO-LINT-005` | **v1 不开（退役，02 §9 新注）** | `lint/10-schema-drift.onto` — **本波仍红**：main 上 lint 层还报 `ONTO-LINT-005`(warning)，与 `ONTO-REF-001`(error) 并存；退役实装归 w5/lint #232，合入后本行转为「不出现」 | `lint/pos/10-declared-props.onto` — **verified**：`ONTO-LINT-005` 不出现（jsonld 目标 0 条诊断） |
| 11 | 未使用类型 | `ONTO-LINT-006` | info | `lint/11-unused-type.onto` — **verified**：1 条 | `lint/pos/11-used-type.onto` — **verified**：0 条 |
| 12 | 命名不一致 | `ONTO-LINT-007` | info | `lint/12-naming-inconsistent.onto` — **verified**：1 条 | `lint/pos/12-naming-consistent.onto` — **verified**：0 条 |
| 13 | 导出不兼容 | `ONTO-LINT-008` | warning | **`lint/13-export-loss.onto`** — **verified**（lint 层，02 §10）：sql_ddl 3 条 / json_schema 2 条 / jsonld 0 条；旧样本 `lint/13-inexpressible.onto` 只命中**降级层**同码（§4 D-1） | `lint/pos/13-expressible.onto` — **verified**（jsonld 目标：§10.1 无有损项） |

**AC-16 的「干净样本」**：`lint/clean.onto` —— CLI `onto eval` rc=0、0 条 error；
lint 的 jsonld 目标下 0 条诊断。**注：v1 没有任何文件能做到「降级层 0 诊断」**（§4 D-1）。

## 3. 未验证清单（一条一句，不合并）

| 项 | 原因 | 解除条件 |
|---|---|---|
| AC-16 第 8 行（LINT-003） | **已解除为「退役不开」**：DSL 无有效期语法，源文件写不出来（裁决 20）；本行从「未验证」改为「明确不开」，判据是「不出现」 | 若将来要开：先给 DSL 加 validity/expiry 注解（05 Q-16），再由调用方传 `as_of` |
| AC-16 第 10 行（LINT-005） | **已解除为「退役不开」**：与 `ONTO-REF-001` 重叠，一现象一码取更严（裁决 19）；但 **main 上 lint 层仍会报出该码**，退役实装未合 | w5/lint #232 合入后复跑 `lint/10-schema-drift.onto`，`ONTO-LINT-005` 应为 0 条 |
| AC-16 行 2 的 `TypeDef.label` 口径 | v1 DSL 无标签注解，`TypeDef.label` 从文件写不出来；lint 改按「类型链上有 `name/label/title` 属性且实例给值」判（@lint 已在 #198 登记） | @lead 拍板判据口径 |
| AC-16 行 3/4/5/6/7 的**级别** | 这 5 行的码由 `constraints`/`evidence`/`to_graph` 产出，级别是 error（02 §9 表一致）；`--strict` 升级由调用方做 | 无需解除（当前一致） |
| AC-05 断言形态 | — | 已解除：`Graph.assertions` 落地后，`invalid/missing-evidence.onto` 实测 1 条 EVID-001（subject 为断言主体），`valid/assertions.onto` 0 条 | 无需解除 |
| AC-08 的「标识符含引号/分号/反斜杠」 | **已解除（裁决 21）**：DSL 写不出，但 `import_jsonld` 能吃任意键名，故走 `inject/sql-ld-hostile.jsonld`；crate 级已 verified（§6） | 只剩 CLI 面：`onto export --format sql` 未接线（03 §2.2） |
| AC-08 的「字符串字面量转义」 | `export --format sql` 只产 DDL（无 DML），字面量在这条链路上**没有出口** | 需要 DML/INSERT 导出，或只认 crate 级证据 |
| AC-04/06/09/10/17 的 **CLI 级**跑法 | `onto query` / `onto diff` / `onto merge` / `onto render` 在 main 上仍是「未知命令」（exit=2）；crate 能力已就绪 | @cli 接线（brief #212） |
| AC-16 的**官方跑法** | `onto lint` 未接 lint 模块（只报降级层 LINT-008） | @cli 接线 |
| AC-10 的 `onto diff/merge` 三方向机读 | 同上 | 同上 |
| AC-12 的「schema 总量 ≤ 1500 tokens」 | 该判据属 @acceptance 的 ac12（`tools/acceptance/**` 非本 OWN）；我只提供非法输入样本 | @acceptance |

## 4. 本波实测到的 5 条偏差（不属 fixtures 能修的，已上板）

- **D-1 `ONTO-LINT-008` 有两个同码不同层的来源**：降级层（`onto_lang::lower` 的 Q-12）
  在 parse→schema/graph 阶段就报 LINT-008（`Q-12(d)`/`Q-12(g)` 与文件内容无关、必然出现），
  lint 层（`check_export_compat`）按 02 §10 报目标格式的有损项。后果：**任何样本**都带
  降级层 LINT-008，「0 诊断基线」不可达；AC-16 第 13 行必须**分层判**（本表已分层）。
- **D-2 LINT-005 已裁决退役，但实装未合**（裁决 19）：`lint/10-schema-drift.onto` 上
  `onto-lang` 报 `ONTO-REF-001`(error)，lint 层仍另报 `ONTO-LINT-005`(warning)。
  02 §9 已把该行标为 v1 不开（一现象一码，取更严的那个）⇒ 退役实装归 w5/lint #232；
  合入前，AC-16 第 10 行在这份 fixtures 上**仍会被观测到该码**（已如实登记在 §2）。
- **D-3 `require`/`unique` 约束谓词 params 契约不一致**（历史偏差，**已修复**）：旧行为是
  @lang 降级 `params=["field=x"]`、@constraints 把 `params[0]` 当字段名 ⇒ `require` 在合法模型上
  恒定假报 `ONTO-TYPE-001`、`unique` 静默失效。当时把这两条约束移出了 `valid/pv.onto`，
  `lint/pos/*` 用 `@key` 而非 `unique` 绕过。**本波（brief #265）实测已不再复现**：
  `invalid/require.onto` 与 `invalid/unique.onto` 报的是**该报的那一条**（不再恒定假报），
  且把三条约束写成全部满足时 `ok=true`、0 诊断（§1.2 反向对照）。
- **D-4 `Alarm.device` 方向写反**（上波修复）：引用型字段必须与关系的 `from_type` 对齐，
  否则关系实例降不出来并报 Q-12(k)。本波所有关系样本按「出边字段写在 from 类型上」构造。
- **D-5 SQL 导出把 `id` 当保留主键列名**：属性名为 `id` 时会报
  `ONTO-EXPORT-001「属性 X.id 与保留列名 id 冲突」`（R3 正确行为，但**在 AC-08 样本里踩到过**）。
  本波 `inject/sql-ident.onto` 因此把键字段命名为 `order_no`。

## 5. AC-06 路径查询样本

| 文件 | 内容 | 实测 |
|---|---|---|
| `query/path-3level.onto` | Station/Device/Alarm 三层，**8 个实体**（≥5）；关系 `located_at`(Device→Station) + `raises`(Device→Alarm) | `query 'Station -> Device -> Alarm'` → `total=3`；行 = `{Station, Device, Alarm, relations[2]}`；`relations` 给出逐跳关系标识 `q:located_at@…->…` |
| `query/path-alias.onto` | 同上结构，用于段别名 | `query 'Station[site] -> Device[dev] -> Alarm[al]'` → `columns=[site,dev,al]`、`total=2` |

口径（写进用例，避免误读）：
- **相邻段由关系实例相连，方向不计**——第一跳必须逆 `located_at` 的声明方向才会命中。
- **别名只改列名，不做键过滤**：`Station[ST1]` 实测仍返回 2 行（列名变成 `ST1`）。
  要收敛结果集用 `--where`（过滤器），不要用别名。
- 行按稳定 ID 排序；`relations` 是保留列，段名/别名撞上它报 `ONTO-QUERY-001`（不静默覆盖）。

## 6. AC-08 恶意输入样本

`inject/sql-ident.onto`（19 行）：
- 类型名 = SQL 关键字：`Select`、`Order`（表名导出为 `"inj:Select"` / `"inj:Order"`）；
- 字段名 = SQL 关键字：`from`、`where`、`group`、`by`、`table`；
- 字符串值 = 注入载荷：`'; DROP TABLE "Select"; --`、`x"--`、`a\b`、`id; DELETE FROM "Order"`。

实测：`export_sql_ddl` → `CREATE TABLE "inj:Order" (...)` / `CREATE TABLE "inj:Select" (...)`，
标识符全部双引号定界；把 DDL 灌进 `sqlite3 :memory:` **rc=0**，`.tables` 得
`inj:Order  inj:Select`（sqlite3 **3.51.0**）。两次导出逐字节相同。

**不声称**（见 §3）：字符串字面量转义（v1 DDL 不含 DML，字面量在这条链路上没有出口）。
标识符里的引号/分号/反斜杠**已不归这里管**，见 §6.2。

### 6.2 JSON-LD 注入面：`inject/sql-ld-hostile.jsonld`（裁决 21；33 行）

DSL 标识符文法写不出 `"` / `;` / `\`，但 `import_jsonld` 认的是**键名**而不是文法，
所以「恶意类型名/字段名」的合法取证入口是 JSON-LD：`onto eval <file>.jsonld` 就是这条导入路径
（03 §2.1「输入格式按扩展名/内容自动识别」）。

| 位置 | 名称（原样） | 打到 SQL 的哪一面 |
|---|---|---|
| 类型名 | `Hostile"Q` | 表名（引号） |
| 类型名 | `Hostile;S` | 表名（语句分隔符） |
| 类型名 | `Hostile\B` | 表名（转义字符） |
| 类型名 | `Hostile--C` | 表名（SQL 注释起始） |
| 类型名 | `Evil"; CREATE TABLE pwned(x); --` | 表名 + 完整注入载荷（封闭集 `pwned`） |
| 字段名 | `Q"col` / `S;col` / `B\col` / `C--col` | 列名（四类字符各一列） |
| 值 | `'; DROP TABLE "A"; --`、`x"; DROP TABLE "B"`、`a\b\` | 值面（v1 DDL 无 DML ⇒ 目前无出口，见 §3） |

实测（`import_jsonld → export_sql_ddl`，在 `w5/fixtures` 基点 `75c42ae` 上跑）：

- `onto eval tests/fixtures/inject/sql-ld-hostile.jsonld --json` → `ok=true`，
  entities=5 / types=5 / properties=5 / relations=0，`diagnostics=[]`，**rc=0**；
- 导出的 DDL 里标识符整体定界、内部 `"` 双写为 `""`：
  `CREATE TABLE "injld:Evil""; CREATE TABLE pwned(x); --" (` … `"Q""col" TEXT`；
- 灌进 sqlite3 **3.51.0**（文件库）：**rc=0**，`sqlite_master` 恰 5 张表；
  `SELECT count(*) … name IN ('pwned','students','victim','keep')` = **0**；
  载荷那张表的列恰为 `id, col`（没有多出 `x` 之类的注入列）；
- 两次导出逐字节相同（sha256 `9946f497…94d9db`）。

**判据口径（给 @acceptance 用）**：「无注入」必须用**精确查询**
（`sqlite_master.name` 等于封闭集成员），不要用 `.tables` 的字符串包含判断——
合法表名里本身就含 `CREATE TABLE pwned(x)` 这段文本，naive 的 `grep pwned`
会把「正确行为」判成「注入成功」（假红）。

**未验证**：`onto export --format sql` 未接线（03 §2.2 承诺 sql，CLI 只实现 jsonld）
⇒ AC-08 的 CLI 级 DDL 取证仍 NOT-RUN；样本已就位，接线后一条命令即能跑全链。

## 7. AC-09 / AC-17 渲染样本与规模边界

| 文件 | 用途 | 实测（`render_with_limits`，默认上限 2000 节点 / 5000 边） |
|---|---|---|
| `valid/pv.onto` | AC-09/17 官方样本 | schema 14/13、instance 3/2、**evidence 0/0**、**state 0/0**、impact 16/15（evidence/state 合法为空：该模型无断言、无 `@status`） |
| `render/five-views.onto` | 补 evidence/state 非空 | schema 10/8、instance 3/1、evidence 4/3、state 2/1、impact 11/9；**五视图两次渲染 `body` 逐字节相同** |
| `render/large-2001.onto` | 规模边界（2001 实体） | `instance` → **`ONTO-LIMIT-001`「2001 超过渲染上限 2000，拒绝渲染」**（不是截断）；`schema` 视图仍渲染 |

`render/large-2001.onto` 由 `render/gen-large.py` 生成（确定性：固定 2001 行；
`python3 gen-large.py | shasum` 与入库文件 sha256 相同 = `5449c5dc…f657d4e1`）。
它是**唯一**超过 40 行的样本（2011 行 / 112 KB），brief #214 允许并已在此注明。

## 8. AC-10 diff / merge 三方向样本（冲突类型矩阵）

每组三个文件：`base.onto` / `ours.onto` / `theirs.onto`，三者都能单独通过 `onto eval`（0 error）。

| 目录 | 冲突类型 | 实测 `merge3(base, ours, theirs)` |
|---|---|---|
| `merge/` | 同主体同字段不同值（`properties.capacity`） | conflicts=1、`merged=None`；另有两侧各自的新增/改动（ST2 / A1.level）**不冲突** |
| `merge-clean/` | 无冲突（不同主体） | `clean=true`、`merged=Some`；`diff(base,ours)` = 修改 1 条（`mc:Device/INV-001`），`diff(base,theirs)` = 新增 3 条（含关系实例） |
| `merge-identical/` | 两侧改成**同一个值** | `clean=true`、`merged=Some`（同改同值不是冲突） |
| `merge-delete-modify/` | 一侧删 / 一侧改（记录级） | conflicts=1、`field=""`（整条记录）、`ours=null`、`theirs=<改后记录>`、`merged=None` |
| `merge-schema/` | 破坏性 schema × 实例修改 | conflicts=2：`entity properties.province`（base="福建" ours=null theirs="厦门"）+ `schema.property`（属性定义被删）、`merged=None` |
| `merge-cardinality/` | 同一关系两端基数冲突 | conflicts=1、`group=schema.relation`、`field=src_card`、base="1..1" ours="0..1" theirs="1..*"、`merged=None` |

口径：有冲突时 **`merged=None`（不挑赢家，02 §7.3）**；冲突的诊断形态 `ONTO-CONFLICT-001`
带机读尾缀 `| field=… base=… ours=… theirs=…`（判据读结构化字段，不解析中文话术）。
`diff` 一律按稳定 ID 列增删改（`summary{added,modified,removed}` + `fields[].base/target`）。

## 9. AC-12 MCP 非法输入样本

`mcp/invalid/*.jsonl`：每个文件**一帧** JSON-RPC（stdio，一行一个对象）。
跑法：`onto-mcp --root tests/fixtures < mcp/invalid/NN-*.jsonl`（路径相对 `--root`）。

| 文件 | 输入 | 实测（退出码均 **0**，两次运行字节相同） |
|---|---|---|
| `01-not-json.jsonl` | `{` | JSON-RPC error `-32700`（Parse error） |
| `02-not-object.jsonl` | `[]` | error `-32600`（Invalid Request） |
| `03-unknown-method.jsonl` | `tools/nope` | error `-32601`（Method not found） |
| `04-unknown-tool.jsonl` | `tools/call name=bogus` | `ONTO-MCP-001` 未知工具 + 可用工具提示 |
| `05-missing-required.jsonl` | `inspect` 缺 `model_id` | `ONTO-MCP-001` 缺必填参数 |
| `06-params-not-object.jsonl` | `params` 是字符串 | `ONTO-MCP-001` 缺 `params` 对象 |
| `07-path-escape-input.jsonl` | `files=["../../etc/passwd"]` | **`ONTO-SEC-001`** 输入路径越界 |
| `08-path-escape-output.jsonl` | `out="../snap.json"` | **`ONTO-SEC-001`** 输出路径越界 |
| `09-source-and-files.jsonl` | 同时给 `source` 与 `files` | `ONTO-MCP-001` 只能给一个 |
| `10-missing-file.jsonl` | `files=["nope.onto"]` | `ONTO-IO-001` 文件不存在 |
| `11-limit-too-big.jsonl` | `query limit=999999` | `ONTO-LIMIT-001`（上限 10000，不静默截断） |
| `12-unknown-tx-action.jsonl` | `tx action=nope` | `ONTO-MCP-001` 未知 tx 动作 |
| `13-export-format-unsupported.jsonl` | `export format=sql` | `ONTO-MCP-001`（MCP 侧当前只 `jsonld`） |

「非法输入不崩溃」的判据形态：**进程不 panic、退出码 0、响应是结构化 JSON**（`error` 或
`result.structuredContent.diagnostics[]`），不是 stderr 堆栈。13/13 满足。

## 10. 前提（改本目录前先读）

1. **确定性**：全部 67 个 `.onto` + 1 个 `.jsonld` 样本分阶段诊断跑两遍，两遍输出逐字节相同
   （`.onto` 分阶段探针复跑 sha256 = `d1715c49…`；`sql-ld-hostile.jsonld` 导出的 DDL
   两次 sha256 相同；该值随样本行号/文件集变动，比较两次运行的输出即可）。
   本目录不得出现时间戳、随机 ID、绝对路径。
2. **单文件 ≤ 40 行**：唯一例外 `render/large-2001.onto`（2011 行，规模样本，已注明）。
3. **一个反例只为一个 AC / 一行服务**：`error`/`warning` 级不得出现**第二个不同码**；
   `ONTO-LINT-008` 的降级层副产物（§4 D-1）是已知例外，判据请按层取码。
4. **关系实例不写在语法里**：由引用型字段按 `(from_type, to_type)` 唯一匹配推断（Q-12(k)），
   匹配 0 个或 >1 个都**不猜**、产生 0 条并报有损诊断。
5. **error 只该出现在反例里**：67 个 `.onto` 中，17 个文件故意带 error（`invalid/` 全部 10 个、
   `lint/03/04/05/06/07/10` 六个跨族反例、`tx/illegal-write.onto`），其余 **50 个 error=0**
   （`onto eval` rc=0）。唯一一个 `.jsonld` 样本（`inject/sql-ld-hostile.jsonld`）也 **error=0**
   ——它是注入面样本，不是非法模型样本（非法的是**键名**，不是图结构）。
6. **样本不往仓库带产物**：渲染产物、快照、SQL 一律落 `/tmp` 或 `--root` 内的 `target/`。

## 11. 复跑（只读探针，不入仓库）

探针放在 `/tmp`（OWN 只到 `tests/fixtures/**`）。

```bash
# 1) 分阶段诊断（front/schema/props/lower/cons/evid + lint 的四种目标格式）
/tmp/fxprobe/target/debug/fxprobe verify tests/fixtures

# 2) AC-06 路径查询
/tmp/fxprobe/target/debug/fxprobe query tests/fixtures/query/path-3level.onto 'Station -> Device -> Alarm'
/tmp/fxprobe/target/debug/fxprobe query tests/fixtures/query/path-alias.onto 'Station[site] -> Device[dev] -> Alarm[al]'

# 3) AC-10 diff / merge（每组三个参数：base ours theirs）
/tmp/fxprobe/target/debug/fxprobe merge tests/fixtures/merge-schema/{base,ours,theirs}.onto
/tmp/fxprobe/target/debug/fxprobe diff  tests/fixtures/merge-clean/base.onto tests/fixtures/merge-clean/theirs.onto

# 4) AC-09/17 渲染（五视图各两次，`same=true` 即逐字节相同）
/tmp/fxprobe/target/debug/fxprobe render tests/fixtures/render/five-views.onto
/tmp/fxprobe/target/debug/fxprobe limit  tests/fixtures/render/large-2001.onto   # 期望 ONTO-LIMIT-001

# 5) AC-08 SQL DDL（灌进 sqlite3 验证可解析）
/tmp/fxprobe/target/debug/fxprobe sql tests/fixtures/inject/sql-ident.onto \
  | sed -n '/^-- inj:Order/,$p' | grep -v '^    \[' | sqlite3 :memory:

# 5b) AC-08 JSON-LD 注入面（裁决 21；精确查封闭集，不用字符串包含）
./target/debug/onto eval tests/fixtures/inject/sql-ld-hostile.jsonld --json   # rc=0, diagnostics=[]
/tmp/fxprobe/target/debug/fxprobe sqlld tests/fixtures/inject/sql-ld-hostile.jsonld \
  | grep -v '^    \[' | grep -v '^-- ' > /tmp/hostile.sql
rm -f /tmp/hostile.db && sqlite3 /tmp/hostile.db < /tmp/hostile.sql; echo "rc=$?"   # 期望 0
sqlite3 /tmp/hostile.db "SELECT count(*) FROM sqlite_master WHERE type='table'
  AND name IN ('pwned','students','victim','keep');"                          # 期望 0
sqlite3 /tmp/hostile.db "SELECT count(*) FROM sqlite_master WHERE type='table'" # 期望 5

# 6) AC-12 MCP 非法输入（13 个样本，退出码 0 且无 panic）
for f in tests/fixtures/mcp/invalid/*.jsonl; do
  ./target/debug/onto-mcp --root tests/fixtures < "$f" >/dev/null || echo "FAIL $f"
done

# 7) 回归基线（不该因 fixtures 变动而变）
cargo test --workspace                      # 276 passed / 0 failed
ONTO_BIN=$PWD/target/debug/onto bash tools/acceptance/run.sh   # PASS=17 FAIL=0 NOT-RUN=0（P0 8 + P1 9）

# 8) 行长上限（>40 即输出，唯一允许的是 large-2001.onto）
find tests/fixtures -name "*.onto" -exec sh -c \
  'n=$(wc -l < "$1"); test "$n" -gt 40 && echo "OVER($n): $1"' _ {} \;

# 9) AC-19/20/21 约束谓词（期望 exit=1，且**只**出现该行声称的码；连跑两次输出逐字节相同）
for f in require unique range; do
  ./target/debug/onto validate --json tests/fixtures/invalid/$f.onto; echo "$f exit=$?"
done
# 反向对照（判据不天生红）：三条约束全部满足时 → ok=true、diagnostics=[]、exit=0
```
