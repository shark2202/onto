# tools/acceptance —— 独立验收检查器（@acceptance）

**判据从规格写，不从实现写。** 本目录只读 `01-需求.md` / `03-接口与命令.md` / `04-验收与测试.md`，
**不读 `crates/**` 的实现源码**，也不 import 任何 crate 的测试 —— 只调 CLI（`onto`）与读文件哈希。
读了实现就会照着实现写判据，假绿就是这么来的。

## 复跑

```bash
bash tools/acceptance/run.sh                # 全部 AC 全跑（P0 8 + P1 9 + 新增 3 + P2 15 = 35）
bash tools/acceptance/run.sh --case AC-01   # 只跑一条
bash tools/acceptance/run.sh --case AC-29c  # 只跑 OWL 语义层互等（需 judge/robot.jar，见 AC-29c 节）
bash tools/acceptance/run.sh --case AC-35   # 只跑 watch --emit（`onto watch` 未上岗时记 NOT-RUN）
bash tools/acceptance/run.sh --json         # 机器可读
bash tools/acceptance/selftest/run_selftest.sh   # 自证能变红（上岗门槛）
```

依赖：`bash` + `python3`（stdlib）。另有**两个第三方裁判**，按需：
`rdflib`（AC-22/23/29/29b 的 RDF 层；缺了记 NOT-RUN，不退回正则）与
ROBOT（AC-29c 的 OWL 语义层；`tools/acceptance/judge/robot.jar` 82MB、按 `.gitignore` 不入库，
缺了同样记 NOT-RUN 并点名缺什么）。二进制查找顺序：
`$ONTO_BIN` → `PATH` 里的 `onto` → `target/release/onto` → `target/debug/onto`。

**跑之前先构建：`cargo build -p onto-cli`。** 验收器现在会核对「你跑的那份二进制是不是用这份
源码建的」（见下节），旧产物会让整轮记 `NOT-RUN`（退出码 3），而不是给你一堆看不出来历的三态。

## 三态判定（NOT-RUN 绝不折算 PASS）

| 状态 | 含义 | 判据 |
|---|---|---|
| `PASS` | 命令跑到了，退出码/诊断码/字段全部符合规格 | 全部断言 ok |
| `FAIL` | 命令跑到了，但输出与规格不符 | 任一断言红（含超时、输出非 JSON、出现表外码） |
| `NOT-RUN` | **未观测到结论**，不是"没问题" | 见下 |

`NOT-RUN` 的条件写死在 `check.py`，只有三种：

1. `ontology` 二进制不存在（`ONTO_BIN` 未设置、PATH 无 `onto`、`target/{debug,release}/onto` 均缺失）；
2. 该用例的前置 fixture 缺失（`tests/fixtures/**` 属 @fixtures，不归检查器）；
3. 命令面不支持（`exit=2` 且 stderr 明说 unknown/unrecognized **subcommand**，或明说某个
   **开关**未知而我们确实传了它）。第二条是 P1 起加的：子命令在、某个开关没接线时 CLI 的现症是
   `exit=2` + `未知参数 --view`（与「子命令不存在」是同一类事实）。判据收紧在两点上：
   envelope 必须为空（输出能解析成信封还报 exit=2 仍判 FAIL），且报文必须**点名我们传过的那个开关**
   （不然任何「用法错误」都能被洗成「没跑」）。

第四条「判据需要规格里没有的命令入口」已删除：AC-07 曾因找 `import` / `inspect` 记 NOT-RUN，
而 03 §2.1 已定「`eval` 按扩展名/内容自动识别 `.jsonld`」（裁决 12）——**规格有入口，是判据没跟上**。
拿不到命令面就记 NOT-RUN 的写法会长期掩盖有损缺陷（AC-07 就是这样把「导出丢属性定义」藏了一整个阶段）。

**"无法判定"一律记 `NOT-RUN`，不记 `PASS`**；`NOT-RUN` 也不记 `FAIL` —— 否则"没测到"就被伪装成"测过了"。

### 检查器自身退出码

| 退出码 | 含义 |
|---|---|
| 0 | 八条 AC 全部 `PASS` |
| 1 | 存在至少一条 `FAIL` |
| 3 | 无 `FAIL`，但存在 `NOT-RUN`（**不得当作通过**） |
| 4 | SELFTEST-ONLY：喂的是测试替身，结果一律不可作为项目证据，且不写 verdict |

报告末尾**必须同时**打印 `PASS` / `FAIL` / `NOT-RUN` 三个计数（04 §十一 第 5 条）。

## 观测对象归因：判据吃的是哪份二进制（brief #319）

**事故**（AC-08/S3·S4）：@lead 手工复跑同一命令得到 `rc=0`、零诊断，验收器却记 `exit=1` +
1 条 `ONTO-EXPORT-001`（「@context 与本实现固定的上下文不一致」）。根因既不是 cwd/env，
也不是 work 目录残留 —— **是验收器吃的那份二进制和签出的源码不是同一次构建**：

| 二进制 | mtime | sha256（前 12） | 含 `@context 与本实现固定的…` | 同一命令 |
|---|---|---|---|---|
| `<worktree>/target/debug/onto`（旧） | 18:33:08 | `f293df349261` | 有（只存在于 `5440fb8^` 的 `import.rs`） | `rc=1`，1 条 EXPORT-001，0 字节 |
| 同路径重建后 | 19:49:02 | `d4fbe1784c8d` | 无（源码里该报文 0 次） | `rc=0`，零诊断，2989 字节 |

两行是**同一 cwd / 同一 env / 同一 argv / 同一 `--root` / 同一 fixture**，只有二进制不同。
@lead 那条「交互式 rc=0」用的是仓库根的 `onto/target/debug/onto`（19:44，新）——**同名不同内容**。
所以「同一二进制」这句话必须能机检，否则所有三态结论都建在无法归因的对象上。

两道判据（`check.py` 的 `binary_provenance` / `binary_staleness` / `apply_stale_gate`）：

1. 报告头与每条 `org/verdicts/AC-*.json` 都记 **`binary_sha256` + `bytes` + `mtime` + 归因结论**；
2. 二进制在 `<repo>/target/` 之内且比**最新源码**（`crates/**/*.rs|*.toml`、根 `Cargo.toml`/`Cargo.lock`）
   还旧 ⇒ 本轮**不产生任何三态结论**：每条用例降为 `NOT-RUN`，`original_verdict` 原样保留，
   报告里明说「原本的判定 = AC-08=FAIL」，退出码 3。

为什么降级而不是维持原判：旧产物可能把该红的判绿（假绿），也可能把绿的判红（这次）。
两种都不能入账；`FAIL` 的语义是「输出与规格不符」，而这里根本没观测到那份源码的行为。
为什么不是「自动 cargo build」：验收器不替被测实现做构建决策，它只核对身份。
`$ONTO_BIN` 指到 `<repo>/target` 之外（自测替身、别的 worktree）时返回「不可归因」并在报告写明
**未判** —— 不可归因 ≠ 新鲜。

**brief #342 补齐的三件事**（都在报告头，一眼可查）：

| 报告行 | 内容 |
|---|---|
| `binary` / `指纹` | 用的是哪一个二进制（绝对路径）+ `sha256` / `bytes` / `mtime` |
| `源码` | **最新源码**的 `mtime` 与文件（`crates/**/*.rs|*.toml` + 根 `Cargo.toml`/`Cargo.lock`） |
| `陈旧` | `是`（⇒ 本轮不出三态结论、退出码 3）/ `否` / `未判` |
| `候选` | `target/release/onto` 与 `target/debug/onto` **各自**的 `mtime` 与新鲜度 |

候选行只用于报告，**不参与选择**：`find_binary` 仍然 release 优先，release 陈旧时**不静默降级到
debug**——`debug` 比 `release` 新，恰恰是最容易把「我们声明要用的那份构建」悄悄换掉的情形，
于是本轮照样 NOT-RUN 并写明 `请 cargo build --release`。
自证：`㉛` 旧替身 ⇒ NOT-RUN + `exit=4`（SELFTEST-ONLY）；`㉜b` **真二进制** mtime 改早 ⇒
NOT-RUN=1 / PASS=0 / **`exit=3`** / 报「二进制陈旧」+ 重建命令，且同一轮里 `debug` 候选是新鲜的
却**没有**被采用；`㉜` 新鲜 ⇒ 不降级（证明这道门不是天生红）。

同一条教训的第二面（AC-13/S4）：`file_absent`（越界目录不得出现）会被**上一轮遗留的残留文件**
弄成假红（`<repo>/target/etc/passwd` 停在 18:47）。解法是步骤级的 `"clean": ["{repo}/target/etc"]`：
先清声明的观测面，再跑命令 —— 清完还会出现 ⇒ 确实是它写的。红路径已自证：用一个「先创建越界
文件再 exec 真二进制」的包装喂进去，`file_absent` 必红。

## P1 九条 AC 的判据（brief #213）

| AC | 用例 | 判据摘要 | 需要的机读形状 |
|---|---|---|---|
| AC-06 | `cases/ac06.py` | 行非空且每行含三类实体标识；每行 `relations` 为 n-1 跳关系标识；行序 = 按 ID 升序。三份样本：`valid/pv.onto`（单行，04 点名）、`query/path-3level.onto`（3 行）、`query/path-alias.onto`（2 行，**按普通段名查**——03 §5.4 没有段别名语义，判不了的不假装判） | `data.rows[*].{段名}` + `rows[*].relations`（待 03 §5.4 补写） |
| AC-08 | `cases/ac08.py` | **用目标数据库当裁判**（04 §一 第 6 条：判据不得用正则解析结构化产物）：整份 DDL 交给 sqlite3 建立体执行 —— ① 建表成功；② 表数量 == 预期（只多不少）；③ 注入目标表 `sqlite_master` 计数为 0（按名整串比对，不用字符串包含）；④ 每个预期标识符作为**单个**标识符整串存在于 `sqlite_master.name`。两条取证路径（04 §三，裁决 21/22）：`inject/sql-ident.onto` 测 SQL 关键字；`inject/sql-ld-hostile.jsonld` 测引号/分号/反斜杠（DSL 文法写不出，只能经 JSON-LD 导入） | 无（文件字节 + sqlite3） |
| AC-09 | `cases/ac09.py` | 两次渲染产物 sha256 相同；XML 可解析；无时间戳/UUID/PID/绝对路径 | 无（文件字节） |
| AC-10 | `cases/ac10.py` | `changes[*]` 带 `{kind,id}`、kind ∈ added/removed/modified；冲突 exit=4 + `CONFLICT-001` + `conflicts[*].{path,base,ours,theirs}`；`--out` 不产出文件 | `data.changes` / `data.conflicts`（待 03 补写） |
| AC-12 | `cases/ac12.py` | 工具面**恰为 03 §五 定义的集合**（原有五 + OWL 七，从规格反解，见下）；schema ≤1500 tokens；5/5 次调用返回含 `ok`+`diagnostics` 的信封；非法输入报 `ONTO-MCP-001` 且连接不崩 | `tools/list` + `tools/call`（stdio JSON-RPC） |
| AC-13 | `cases/ac13.py` | 断网沙箱里 eval/validate/export 均 exit=0；`--out ../../etc/passwd` ⇒ exit=5 + `ONTO-SEC-001` + 目标文件不存在 | 无（`sandbox-exec` 真禁网） |
| AC-14 | `cases/ac14.py` | 1万/5万校验、三跳查询、2000/5000 渲染各自 exit=0 + 耗时记录；超 N-01（2s/500ms/3s）须在用例里写理由 | 无（计时）+ `data.stats` |
| AC-16 | `cases/ac16.py` | 02 §9 整表 **13 行 = 11 行实开 + 2 行明确不开**：实开行判「码 + 默认级别 + 退出码」，不开行（LINT-003 不可表达 / LINT-005 与 REF-001 重叠，裁决 19/20）判**该码不出现**，第 10 行另判该现象由 `ONTO-REF-001` 独占（02 §9 注 + §5.3）；clean 样本 0 error；同输入两次 diagnostics 一致 | 无 |
| AC-17 | `cases/ac17.py` | 五视图各两次 sha256 相同；XML 可解析；`stats.nodes>0`；instance 视图不得少于模型 entities/relations | `data.stats{nodes,edges,layers}`（待 03 补写） |

### 本轮（brief #228）只动取证，不动期望值

三处改动，都是「把判据放到它真正成立的地方」，**没有任何一条的期望值被降低**：

1. **路径按 fixtures README 的 canonical 名**（裁决 22）：AC-06 → `query/path-3level.onto` + `query/path-alias.onto`；
   AC-08 → `inject/sql-ident.onto`。判据文本一字未改（仍是「三类标识 + n-1 跳 relations + 按 ID 升序」）。
   **撤回首轮被发明的严格度**：首轮 fixture 契约里我自己点了两个新文件名（`path-3hop.onto`/`sql-malicious.onto`），
   04/02 原文没有这两个名字 —— 那是验收器自己发明的期望，撤回。
2. **AC-08 增开 JSON-LD 路径**（裁决 21）：`04 §三` 已写明 DSL 标识符文法写不出引号/分号/反斜杠，
   这条判据只能在 `import_jsonld` 出的模型上成立。S3/S4 是**新增**判据，不是替换（S1/S2 仍在跑）。
3. **AC-16 口径 = 11 实开 + 2 明确不开**（裁决 19/20 + `02 §9` 原文）：`02 §9` 表是 **13 行**，
   其中第 8 行（LINT-003 不可表达）与第 10 行（LINT-005 与 REF-001 重叠）标 `v1 不开`。
   brief #228 写「12 实开 + 2 不开」（= 14）与表长不符，属 brief 的算术笔误；本目录按规格原文的
   **行数守恒（11 + 2 = 13）**判，一行没删。**「不开」不是放宽**：那两行必须证明该码**不出现**
   （`code_absent`），第 10 行还要求该现象由 `ONTO-REF-001`（error）独占 —— 比原来只判 LINT-005 出现更严。

当前 P1 三态（main 构建 + 本轮 AC-08 修好检查器后实测，`PASS=7 / FAIL=2 / NOT-RUN=0`）与真因——都不是判据问题：

| AC | 三态 | 真因（归谁） |
|---|---|---|
| AC-06 / AC-08 / AC-09 / AC-12 / AC-13 / AC-14 / AC-17 | PASS | — |
| AC-10 | FAIL | 冲突对象缺 `path`（main 未合 @query 的 `w5/query`；@query 分支上该 AC = PASS） |
| AC-16 | FAIL | 仅第 10 行：main 上 `ONTO-LINT-005` 仍出现（@lint 的 `w5/lint` 已退役两码；合入后该 AC = PASS） |

> AC-08 曾记 NOT-RUN（S3/S4 缺 `inject/sql-ld-hostile.jsonld`），样本由 @fixtures 交付后**四条全 PASS**；
> 但那个 PASS 是假的，没意义 —— 旧检查器用 `CREATE TABLE \S+` 正则切 DDL，在引号内的空格处截断，
> 把「按 SQL 规范双写成 `""` 的正确转义」判成「未定界」（裁决 23）。现改为**数据库当裁判**：
> ① 建表成功 ② 表数量 == 预期 ③ 注入目标表计数 0 ④ 预期恶意名整串存在于 `sqlite_master.name`。
> 判据强度不降（差的只是手段）：自证 `⑰/⑱/⑲` 三组证明它既会绿（正确转义）也会红（注入被执行 /
> 恶意名被截断），后者正是旧正则的失效形态。

新增断言（`CHECKS` 里都在。P1 那批只读结构化字段/文件字节，**不解析 message**；
约束谓词那批（brief #266）新增的 `diag_message` 是唯一会读 `message` 的断言 ——
它只认**稳定 token**（标识符/数值）且按边界匹配，不解析措辞；理由与边界见下一节）：

`data_field` · `no_error_diagnostics` · `file_absent` · `sha_equal` · `xml_parses` ·
`file_text_clean` · `file_matches` · `rows_segments` · `rows_relations` · `rows_sorted` ·
`sql_ddl_safe` · `bench_under` · `mcp_tools` · `mcp_budget` · `mcp_envelopes` · `mcp_alive` ·
`list_objects_have_fields` · `list_objects_field_in` · `render_covers` ·
`diag_message` · `error_codes_subset_of`

三条口径，写在这里是为了让评审能直接反驳：

1. **`sha_equal` 不是 `sha_recorded`。** 后者比同一路径跨步骤（事务回滚），前者比**两个不同文件**
   的字节；两侧都必须存在且非空，否则先红——「两个都不存在所以相等」是假绿。
2. **`bench_under` 会真的红。** 04 §十二 说「AC 全过才算可用」，04 §9.2 又说「超限不是自动失败，
   但必须说明原因、影响、后续」。两者的唯一自洽解（brief #261）是 **超限必须被声明才算过**：

   | 情形 | 判定 | 输出 |
   |---|---|---|
   | 未超限 | PASS | `未超限` |
   | 超限 + `BENCH.md` 已声明 | **PASS** | 必须打印一行 `WARN ⚠ …`（实测 / 目标 / 倍数） |
   | 超限 + 未声明（含声明不全） | **FAIL** | 点名缺哪一项（超限标记 / 原因归因 / 影响 / 后续处理） |
   | 非 release 构建 | PASS（只记录） | `非 release 构建：仅记录` —— 现状保留 |

   声明的**唯一位置**是 `BENCH.md`（04 §9.2 要求的验收报告），用例里只写「这一步对应报告哪一组」
   （`ac14.py` 的 `BENCH_MD_GROUPS`）。机检口径：§二 表格里**组号整格相等**的那一行（`| 3 |` 与 `| 3′ |`
   不是一行）必须含「超限」或「未达成」，且该行或它指向的 `§小节` 里含 原因/归因、影响、后续处理。
   找不到行 / 行不唯一 / 标记不全 ⇒ FAIL —— 「没查到」不等于「合规」。N-01 只在 **release** 构建上比对。
3. **计时与判据文本分家。** AC-14 的毫秒数只写 `org/verdicts/AC-14.bench.json`，以及**超限告警那一行
   WARN**（这两处是显式声明为非确定性的产物）；`org/verdicts/AC-*.json` 与报告其余各行仍两次运行
   逐字节相同（R4）。判据文本（是否超限、声明位置）留在 verdict 里，数字由 bench 文件与 WARN 行提供。
4. **`mcp_*` 跑的是真会话。** MCP 是长连接 stdio 协议，没有「一条命令一个退出码」，所以检查器发
   JSON-RPC（initialize → tools/list → tools/call），把结构化结果汇总成一个**与 03 §3.1 同形的合成信封**
   （`meta.harness = acceptance-mcp-probe`），再交给同一套断言。合成信封是**观测记录**，不是被测实现的输出。
   token 计量口径 = `ceil(utf8_bytes / 3)`：对中文等值、对英文是上界 ⇒ 偏严不偏松。

## 新增三条 AC：约束谓词（brief #266，04 §三 AC-19/20/21）

v1 的 17 条 AC 全绿，但**约束谓词的语义没有一条 AC 覆盖** —— 这是「绿得可疑」的唯一来源。
实测里 `require` 曾在合法模型上恒定假报 error，抓它的是成员与手工探针，不是门禁。
本波把「能红且实现正确」的三个谓词补成用例（02 §4.2 + 05 Q-18）：

| AC | 用例 | 判据（04 §三 原文） | 机读形状 |
|---|---|---|---|
| AC-19 | `cases/ac19.py` | 退出码 1；`ONTO-TYPE-001`(error)；`subject` 指该实体；message 含**约束名与字段名** | `diag_message{subject, ids}` |
| AC-20 | `cases/ac20.py` | 退出码 1；`ONTO-KEY-001`(error)；message 列出**两个**冲突实体标识与**相同取值** | `diag_message{subject∈{两个}, ids=[两个标识 + 取值]}`，三者必须同一条 message |
| AC-21 | `cases/ac21.py` | 退出码 1；`ONTO-TYPE-001`(error)；message 写明**上/下界与实际值** | `diag_message{subject, numbers:[实际值], any_numbers:[边界值]}` × 两条 + `union_numbers:[两侧边界]` |

**`v1 不开` 的四个谓词（`enum`/`regex`/`no_overlap`/`disjoint`）没有 AC** —— 它们「不能红」，
按 02 §4.2 / 05 Q-18 记「不出现」而**不是**「未观测」；它们的证据在 AC-16 的 `code_absent` 与
`02 §4.2` 的登记，不在这里自造用例。这也是本波只补三条、而不是七条的原因。

### 新断言 `diag_message` 的口径（为什么不是 `needle in message`）

04 §三 对这三条只要求「message 里写出什么」，规格没有结构化字段（不像 AC-04 有 `| path=` 机读尾缀）。
所以判据落在**稳定 token** 上：标识符（`must_have_capacity`、`ST-001`）与数值字面量（`150`、`-5`、`0`）。

1. **标识符按边界匹配**：前后不得紧邻 `[A-Za-z0-9_]`。AC-19 的字段名 `capacity` 是约束名
   `must_have_capacity` 的**子串** —— 用 `in` 会把「只报了约束名、没报字段名」判成绿（空对空）。
   自证 ㉘ 就是这个形态：替身只报约束名时，AC-19 必须红。
2. **数值按数值比较**（`Decimal`）：`150` 与 `150.0` 等价；粘在标识符里的数字（`INV-001` 的 `001`）
   不算数值 token。
3. **同一条 message**（`ids`/`numbers`/`any_numbers`）与**跨诊断并集**（`union_ids`/`union_numbers`）分开写：
   AC-20 要求两个冲突标识出现在**同一条**里（「两条各报一个」丢掉了「谁和谁冲突」这件事）；
   AC-21 要求两个边界值都出现（可以各在一条），但**每个越界实体那条必须带它自己的实际值**
   与**它越过的那个边界值**。
4. **只卡 error 级码集合**（`error_codes_subset_of`）：03 §2.3 的退出码 1 由 error 决定；
   用「多一条 warning」判人红是过严，反过来也不许因此判绿（`code_present` 另行要求目标码出现）。

**自陈边界（这条判不了什么）：**

- 判不了「大于 / 小于 / 超出上界」这类**措辞方向** —— 那需要实现给出机读尾缀（像 AC-04 的 `| path=`）。
  AC-21 的方向是靠「哪个边界值与该实体的哪一侧越界配对」固定下来的（`BOUND_CASES` 表与此对应），
  不是从文字里读。**待补的机读形状已作为缺陷候选上报**（见 handoff），不在这里假装判过。
- 判不了 hint 内容（04 §三 没有这项要求；造了就是自造判据）。
- 判不了「多个冲突对的合并策略」：AC-20 的 fixture 只有一个冲突对。

**依赖提醒：** 三条用例消费 `tests/fixtures/invalid/{require,unique,range}.onto`（@fixtures #265 交付）。
样本未合入时这三条按 `NOT-RUN`（缺 fixture）计，退出码 3 —— **不折算 PASS**。

### fixtures 契约（本目录消费、不生产）

`tests/fixtures/**` 属 @fixtures，本目录只读。**路径一律以 `tests/fixtures/README.md` 的取材表为准**
（裁决 22：验收器曾猜 `query/path-3hop.onto` / `invalid/sql-malicious.onto`，fixtures 的交的是另一组名字，
两边都对，缺陷在 brief 没写死文件名）。本目录实际消费的样本：

| AC | 路径（canonical） | 契约 |
|---|---|---|
| AC-06 | `tests/fixtures/query/path-3level.onto`、`query/path-alias.onto` | `Station -> Device -> Alarm` 至少 5 个实体、能查出**多行**（单行时「按 ID 排序」是恒真的空判据） |
| AC-08 | `tests/fixtures/inject/sql-ident.onto` | 类型名/字段名 = SQL 关键字；字符串值 = 注入载荷（`'; DROP TABLE …`）。payload 若被执行会建出 `pwned/students/victim/keep` 之一（封闭集在 `ac08.py` 的 `INJECTION_TABLES`） |
| AC-08 | `tests/fixtures/inject/sql-ld-hostile.jsonld`（@fixtures #229 已交付） | JSON-LD 形态，类型名/属性名带 `"`、`;`、`\`、`--`；经 `export --format sql` 直接吃进 SQL 层。期望的表名整串（5 张）写在 `ac08.py` 的 `EXPECTED_IDENT_LD` |

AC-12 的非法参数载荷**内联在用例里**（它们是 JSON 字面量，「非法」必须由构造保证，落到磁盘反而多一层失效依赖）。

### AC-12 的工具面从规格反解，不抄写（brief #344）

03 §五 原来写「工具面固定为五个」，后来变成「原有五 + OWL 2 七 = **12**」。AC-12 里那句
`名字恰为 eval,inspect,tx,query,export` 的抄写值于是红了一条**已经升级的契约**——而红文案会
把人推去改**正确的实现**（与 #342 的陈旧产物假红同型：判据在说谎）。

现在 `chk_mcp_tools(..., "@spec")` 走 `load_mcp_toolset()`，**解析** 03 §五 的三处并交叉校验：

| 解析对象 | 用途 |
|---|---|
| `**原有N工具**：\`a\`、\`b\`…` 行 | 原有工具清单 |
| `**OWL 2 M工具**` 之后的表格首列 | OWL 工具清单 |
| `MCP 工具总数 = 原有 N + OWL M = **T**` | **规格自己的算术校验**（解析数 ≠ 声明数 ⇒ 硬错） |
| `**不做**：\`x\` / \`y\`…` | NG-01 的禁用推理工具 |

判据是**集合相等**（多一个少一个都红），`detail` 必须把**差集**列出来（`缺=[…] 多=[…]`），
否则「红了」但没人知道该改哪边。AC-30 的 OWL 工具面同样改成 `@spec`（它原来写死五个，
§五 变七个之后会假红「多出 owl_edit/owl_diff」）。

自证：`⑮` 替身（也从规格反解）⇒ PASS / `⑯` 多一个 ⇒ FAIL 且 `多=['extra']` /
`⑯b` **少一个** ⇒ FAIL 且 `缺=['owl_diff']` /
`⑯c` 受控规格（临时删掉 `owl_diff` 行并把等式改成 11）⇒ 同一个缺工具的替身**反而 PASS=1**：
期望集若还是抄写值，改规格不可能改变判定 —— 这条就是「反解生效」的机械证据。

## AC-30 双入口同源（brief #319）

`cases/ac30.py` 按 04 §三 AC-30 与 02 §19.7 判「同一本体经 CLI 与 MCP 得到同一诊断集合」。
**相等单位 = （码 / severity / subject）三元组的多重集**（排序后逐条比）：
比 `message` 会把两套话术判红；比条数会让「换了个实体」判绿；只比 `code` 会让「级别写错」判绿。
四条步骤两侧都跑（违规样本 + 干净样本）：

| 步 | 入口 | 判据 |
|---|---|---|
| S1 | CLI `onto owl check --json` | 违规样本 `exit=1`、诊断非空、每条 `subject` 非空、码在 03 §4 表内 |
| S2 | MCP `owl_check` | 三元组有序集合 == S1；信封**字段集**相同；`owl_*` 工具**恰为**五个且无 `owl_reason`/`classify`/`consistency` |
| S3 | CLI（干净样本） | `exit=0` 且**零**诊断（拒绝「永远报同一份诊断」的实现） |
| S4 | MCP（干净样本） | 两端均 0 条（空集侧也是同一集合） |

样本 `samples/owl/ac30-{violations,clean}.ofn` 由本目录承载（`tests/fixtures/**` 属 @fixtures，
且此前无 AC-26/30 可用的 OWL 2 样本）。违规样本故意让**两条违规共用同一个码、subject 不同**
（非简单属性 + punning），所以「只对 code」「只数条数」两种弱判据都过不了。
样本的**可报性**已在 crate 级实测（`read_functional` + `check_report` ⇒ 2 条 `ONTO-TYPE-001`，
干净样本 0 条），不是写完就算。

**入口未上岗时记 NOT-RUN、不折算 PASS**：CLI 侧靠 `needs_cmd: owl`（`--help` 里无 `owl`），
MCP 侧靠 `require_tools`（`tools/list` 里无 `owl_check`）。入口合入后同一条用例自动可判定，
判据一个字不用改。自证：㉝ 两端一致 ⇒ PASS / ㉞ MCP 级别写错（码与条数全对）⇒ FAIL /
㉟ 多一个 `owl_reason` ⇒ FAIL / ㊱ 工具面未接 ⇒ NOT-RUN。

### 格式面（能力面同源，brief #422）

**同源不只是「诊断集合相同」。** S1–S4 只比 `owl_check` 的三元组，而「MCP 只支持一种格式」
在诊断集合里**看不出来** —— 不存在的格式根本没人调它。缺陷 #27 因此在 MCP 侧复发而 AC-30 绿着。
所以补三条：

| 步 | 取证 | 判据 |
|---|---|---|
| S5 | `onto owl export --format <f>` 逐格式跑 | 文档里每个格式 `exit=0`；文档里没有的格式被拒且**报文列出可用项** |
| S6 | `initialize` + `tools/list` + `tools/call` | 带 `format` 参数的 OWL 工具，其 `inputSchema…enum` 与**逐格式真调一次**都要记录 |
| S7 | 三处比对 | 文档集合 == CLI 认的 == MCP 声明的 == MCP 真能导出的；不等即红并列差集 |

三处来源**全部解析**，判据里没有一个格式名（04 §一 第 6 条）：文档集合从 `03 §2.1` 的
`owl import` / `owl export` 行的 `--format a/b/c` 反解（`check.load_owl_format_spec()`），
格式集合或参数名在规格里不自洽时**硬错退出**（不猜）；CLI 侧靠退出码；MCP 侧靠 schema 枚举。

**为什么既读 enum 又真调一次**：enum 是**声明**，调用才是**凭据**。只读枚举，一个
「声明四种、实现一种」的实现照样绿 —— 那正是缺陷 #27 的形态（声明≠凭据）。

**判据边界（自陈）**：CLI 侧是**探针**，证明「文档里的每个格式都认」+「一个非文档格式被拒」，
**不是 CLI 接受域的穷举** —— 实现若多认一个文档没有的格式，本判据看不见（MCP 侧是集合相等，
没有这个缺口）。另：`.owl`/`.ttl` 这类**扩展名映射**不参与本判据（格式集合是能力面，
扩展名是路径识别，混在一起会把「按扩展名猜格式」的缺口洗成「格式不支持」）。

自证：`p2checks.py` 十条成对（删 MCP 一个格式 / 两入口分叉 / 枚举缺失 / CLI 少一个 /
MCP 多一个 / 声明了导不出 / 接受未知格式 / 拒绝但不报码 / 拒绝但不列可用项）；
`selftest.sh` 两条端到端（㊱b `ONTO_STUB_OWL_FMT_DROP` ⇒ FAIL、㊱c `ONTO_STUB_OWL_FMT_CLI_DROP` ⇒ FAIL），
㉝ 控制组证明它**也会绿**（判据不是天生红）。

## AC-18 适配器契约：第二条载入路径不得改语义（brief #437）

04 §三 AC-18 要的是**两条载入路径**（内置 `file` / 测试用 `stub`）对同一模型给出
**同一份规范化 JSON-LD** 与 **同一个诊断集合**。入口形状由 `05 §Q-22` 裁定：全局
`--adapter <file|stub>`（默认 `file`；**不提供** `ONTO_ADAPTER` 环境变量）。

早先 S2 记 `NOT-RUN`（理由是「03 §2.1 没有适配器入口」）。现在它可判了：

| 步 | 取证 | 判据 |
|---|---|---|
| S1 | `export --format jsonld`（不加 flag） | 产物过 02 §10.1（`@version 1.1`、expansion 后全绝对 IRI、无占位域名）—— **逐字节基准件** |
| S2 | 探针：**默认** + 每个规格取值 + 一个规格外名字，各一条真进程 | 产物 sha256 / 诊断三元组 / 退出码 / 报文 |
| S2·`adapter_surface` | 入口面 | 规格取值全 `exit=0`；规格外的名字必须**用法错**（`exit=2`）+ 报文点名 `--adapter` + **列出全部可用值**（R3） |
| S2·`adapter_identity` | 语义面 | 每个取值的产物与 **S1 的产物逐字节相同**；诊断三元组（`code`/`severity`/`subject`）与默认运行**完全相同** |

**取值域从规格反解，不写死**：`check.load_adapter_spec()` 按**用例声明的来源表**
（`cases/ac18.py` 的 `ADAPTER_SPEC_SOURCES`：05 权威、03 对照）扫 `--adapter <a|b>` 声明
（markdown 的 `\|` 转义照收）；一处都没有 ⇒ 硬错（不能拿空集当「全接受」）。

**规格漂移（brief #442）**：来源表里的每份文档都能被 `ONTO_ACCEPTANCE_SPEC_<doc>`
换成一份**受控规格**，受控的那份就是**这一跑的规格**，取值域与 detail 的
`文档05={file}` 都跟着它变（集合字典序、花括号包裹）。规则三层，缺一层就成了「放宽」：
  ① 单份文档里多处**互相矛盾**的声明 ⇒ 硬错；
  ② **受控**文档之间不一致 ⇒ 硬错（受控规格自己打架，拒绝判人）；
  ③ 生产跑法（无任何受控覆盖）行为不变：**所有**声明了的文档必须一致，不一致 ⇒ 硬错；
     受控与非受控文档不一致时（受控规格优先），detail 里**明示**「未受控文档不同步」。
自证 ㊴e 用受控规格（`ONTO_ACCEPTANCE_SPEC_05` 里只剩 `file`）证明期望集**真的跟着规格变**。

**为什么入口面要单独一条**：一个**被静默忽略**的 `--adapter` 也会让产物逐字节相同（它什么都没做）。
只比字节就把「参数根本没接线」洗成「适配器语义一致」。所以规格外的名字必须被**拒绝且列可用值**。

**判据边界（自陈）**：本判据证明「flag 被解析、值域被校验、两条路径的外部产物相同」，
**不证明** stub 路径内部真的走了内存 `Storage` —— 那要观测实现内部（等于从实现写判据），
而「字节存取路径换了、字节不变」本来就是它的外部语义。

**两份文档的状态**：`05 §Q-22` 是裁决行；`03 §1.1` 的全局参数表已在 `b9c4bf0` 补上
`--adapter <file\|stub>` 一行。两处一致时 detail 打印 `文档05={file,stub} ｜ 文档03={file,stub}`；
任一被受控规格替换时，取值域以受控的那份为准并在 detail 里明示不同步 —— 红/绿取决于**行为**，
不取决于另一份文档的排版。

自证：`p2checks.py` 17 条成对（入口面 5 条 + 语义面 5 条 + 基准件缺失 + 规格漂移 6 条：生产跑法 /
受控只剩 file / 受控多一个漂移值 / 受控无声明回落 / 两处受控矛盾 / 受控路径读不到）；
`run_selftest.sh` ㊴ 控制组 + ㊴b `ONTO_STUB_ADAPTER_EXTRA_DIAG`（stub 多一条诊断 ⇒ FAIL）
+ ㊴c `ONTO_STUB_ADAPTER_BYTES_DIFF`（产物字节不同 ⇒ FAIL）
+ ㊴d `ONTO_STUB_ADAPTER_ACCEPT_ANY`（什么名字都认 ⇒ FAIL）+ ㊴e 规格漂移。

## P2 十一条 AC 的判据（brief #354）

04 §三 定义了 **32** 条 AC。补齐前只有 21 条有用例，缺口 11 条（AC-18、AC-22～AC-29、AC-31、AC-32）
只会以「未观测」出现在覆盖率里。本波把这 11 条全部落地：

```
覆盖率: 规格 AC 32 条 / 有用例 32 条 / 缺用例 0 条（无缺口）
```

**有用例 ≠ 三态绿。** 当前全量三态（main + `cargo build --release`）：

| AC | 三态 | 判据面 | 当前红的真因（如实登记，不调低期望值） |
|---|---|---|---|
| AC-18 | **NOT-RUN** | 内置适配器与 stub 适配器同语义 | 03 §2.1 **没有适配器入口**（R-16 的 P2 适配器未定义命令行面）⇒ 「第二个载入路径」不可观测。S2 用 `needs_cmd: {name: adapter}` 记 NOT-RUN；S1（内置侧导出 JSON-LD 过 02 §10.1 规范）已 PASS |
| AC-22 | PASS | JSON-LD 1.1 合规（真处理器 expansion） | — |
| AC-23 | **FAIL** | 八种格式全通 + 三 RDF 序列化等价 | ① `shacl` 产物**不是合法 Turtle**：用了 `time:hasBeginning` 却没有 `@prefix time:`（rdflib 报 `Prefix "time:" not bound`）；② 关系实例 IRI 含 `>`：`urn:onto:pv:located_at@pv:Device/INV-001->pv:Station/ST-001`，RFC 3987 不允许，rdflib 拒绝规范化（jsonld/turtle/ntriples 三处都在） |
| AC-24 | PASS | PROV-O 证据 + OWL-Time 双时态映射 | — |
| AC-25 | **FAIL** | OWL 2 读写等价（三种序列化） | `owl export --format rdfxml` / `--format turtle` **退出码 2 显式拒绝**（写出模块仍是空模块，@owl-rdf 的 OWN 面）。functional 往返（计数逐项相等 + 两圈规范字节相同）已 PASS |
| AC-26 | PASS | DL 结构校验五类各报确定码 | — |
| AC-27 | PASS | profile 判定 EL/QL/RL/DL/Full + 不声称推理 | — |
| AC-28 | PASS | 两类只读视图两次 SHA-256 相同 | — |
| AC-29 | **FAIL** | Protégé 兼容（第三方 rdflib 判定） | 同 AC-25：两种序列化产物不存在。判定器仍是 rdflib 7.6（RDF 层），**OWL API 无头判定仍缺 `hppcrt`**（05 Q-20），不许读成「已通过 OWL API 验证」 |
| AC-31 | **NOT-RUN** | 编辑幂等 + rename 完整 + 事务回滚 | `onto owl edit` 未接线（`--add` 报「未知参数」⇒ 命令面缺失，按既有口径记 NOT-RUN）。用例已写好，入口合入后自动可判定 |
| AC-32 | **NOT-RUN** | 语义 diff（公理级） | 同上：`onto owl diff` 未接线（「未知 owl 动作 diff」） |

### 用例不是「写完就算」：在 @cli 的实现上实测可判定

`w17/cli` 的 7790b62 已把 `onto owl edit`/`diff` 接线（板上 #359）。把本目录的 `tools/acceptance/`
原样拷到那个提交上（`git archive 7790b62 | tar -x -C /tmp/ac-scratch`，不动任何人的 worktree）后实测：

| 提交 | PASS / FAIL / NOT-RUN | 分组 | P2 里红/未判 |
|---|---|---|---|
| `main`（本波基线） | 26 / 3 / 3 | P0 8/0/0 · P1 9/0/0 · 新增 3/0/0 · P2 6/3/3 | AC-23、AC-25、AC-29 红；AC-18、AC-31、AC-32 未判（入口未接线） |
| `w17/cli` 7790b62 | **28 / 3 / 1** | 同上 | 同一批三条红；**AC-31、AC-32 转 PASS**，只剩 AC-18 未判 |

同一套判据、同一个入口，差别只在被测实现 —— 这正是「三态是结论、不是立场」的证据：
AC-31 十条判据与 AC-32 三条判据**既不是天生红，也不是天生绿**。

这次实测还抓出**我自己用例里的一个 bug**：`_apply_pred` 只有 `bool_true` 没有 `bool_false`，
于是「第二次 add 必须 `changed=false`」被判成「未知断言」而红 —— 而实现是对的
（`data.changed=False`、两次字节相同）。修法是把 `bool_false` 加进谓词表，并**判 `is False`**
（`null`/缺键/`0` 都不算「明确返回了 false」），同时在 `p2checks.py` 加三组（false 绿 / true 红 /
缺键红）。教训：**判据报红先怀疑判据**，但**不许**为了让红变绿去放宽它 —— 这里放宽的只有
「怎么读一个布尔字段」，期望值一个字没动。

### 「FAIL 还是 NOT-RUN」的一条硬线（这次新增，写下来免得以后各自解释）

```
命令面不存在（未知子命令 / 未知动作 / 我们传的开关不被识别）⇒ NOT-RUN（未观测到结论）
命令面在、但实现显式拒绝或产出不符规格              ⇒ FAIL   （观测到了，且与规格不符）
```

按这条线：`owl edit --add` ⇒ NOT-RUN（动作不存在），而 `owl export --format rdfxml` ⇒ **FAIL**
（`--format` 在，02 §19.3 的表写的是「读 + 写」，实现说「当前 main 上仍是 1 行空模块：入口层显式拒绝」）。
把后者洗成 NOT-RUN 会让「规格承诺 RDF/XML 与 Turtle 写出」这件事**永远不算红** ——
AC-07 当年就是这么把有损导出藏了一个阶段的。

### 判据一律交给真裁判（04 §一 第 6 条）

新判据没有一个用正则读产物结构：

| 产物 | 裁判 | 断言 |
|---|---|---|
| JSON（JSON-LD / JSON Schema） | `json` 解析器 | `json_at`（含 `jeq:` 按 JSON 类型比）、`jsonld_context_declares`、`jsonld_node_field` |
| JSON-LD expansion | `rdflib` 的 json-ld 处理器 | `jsonld_expands_absolute`：处理器接受上下文 + 展开后全绝对 IRI + **回到 JSON 值**判无相对引用（rdflib 会拿文件路径当 base 把相对 `@id` 补成 `file:///…`，只看展开结果会恒真） |
| RDF（turtle / ntriples / rdfxml） | `rdflib` + `rdflib.compare.isomorphic` | `rdf_isomorphic`（严格同构）、`rdf_covers`（单向覆盖）、`rdf_iris_valid`（处理器零抱怨 + scheme 判定）、`rdf_no_predicates`、`rdf_roundtrip` |
| SQL DDL | `sqlite3` | `sql_executes`：建立体执行并数表 |
| SVG | `xml.etree.ElementTree` | 既有 `xml_parses` |
| OWL 信封计数 | 库函数给的 `data.counts` | `owl_counts_equal`（逐项比，**全 0 判红**：空对空不算往返保真） |

Mermaid **没有**离线可用的第三方解析器 ⇒ 只判「退出码 0 + 非空」，并在 `cases/ac23.py` 里
**显式声明这是边界**，不假装判过语法。

### 三个新判据必须能红（自证 ㊳）

`selftest/p2checks.py` 直接调断言函数，给每条判据喂**一对**输入（合规 + 一处不合规），
36 组全过才上岗。它抓出的两个真问题都写进了判据：

1. `jsonld_expands_absolute` 早先只看展开结果 ⇒ rdflib 拿**文件路径当 base**，把 `"@id": "Device/D1"`
   补成 `file:///…` ⇒ 相对 IRI 也「全是绝对 IRI」（**假绿**）。现在回到 JSON 值上判相对引用，
   并按 JSON-LD 1.1 语义区分三种情形：含 `:`（绝对/紧凑 IRI）、`_:x`/`#frag`（空白节点/片段）、
   无 `:` 的词项（**只有声明了 `@vocab` 才能展开**）。
2. `rdf_isomorphic` 遇到非法 IRI 时 rdflib 会挑一个抛裸异常，挑哪个由集合顺序决定 ⇒ 同一输入两次
   报告不同（违反 R4）。现在先做**排序后的** IRI 体检再比图，报告逐字节可复现。

### 样本放哪、为什么

`tests/fixtures/**` 属 @fixtures（R1 不越界），所以 P2 的判据取材放在本目录：

```
samples/owl/ac25-*.ofn   AC-25 的四类公理样本 + 未声明 IRI 样本
samples/owl/ac26-*.ofn   AC-26 五类结构违规各一份（两类共用 ONTO-TYPE-001 是规格原文）
samples/owl/ac27-*.ofn   AC-27 EL/QL/RL/DL/Full 各一份，期望值由 02 §19.5 反推
samples/owl/ac28-views.ofn  AC-28 类层次（4 类 3 条 SubClassOf）+ 属性矩阵（2 条带 domain+range 的对象属性）
samples/owl/ac29-ontology.ofn AC-29（命名空间用 urn:，避开 AC-29 第 2 条禁止的占位域名）
samples/owl/ac31-base.ofn / ac32-{base,same,changed}.ofn  编辑与语义 diff 的三份样本
samples/jsonld/ac24-bitemporal.jsonld  AC-24 的双时态样本（带 @version 1.1 —— tests/fixtures/temporal 的
                                       那份没有 @version，会被 importer 按 02 §10.1 正确拒绝）
```

### 判据自身的新机制（都记在这里，免得下次重复发明）

| 机制 | 用途 | 语义 |
|---|---|---|
| `requires_files: [...]` | AC-29/S3-S4、AC-31/S2-S5、AC-25/S2-S4 | 上游产物缺席 ⇒ **NOT-RUN**（不是「文件不存在 ⇒ 红」）。上游没产出 ≠ 判据失败 |
| `requires_flags: [...]` | AC-31/S10 | 没观测到「事务中的编辑真的改了模型」⇒ 这一步不许判绿（否则「回滚后相同」是**空对空**） |
| `sha_recorded: changed` | AC-31/S8 | 就地编辑后文件 sha 必须**变了**（`baseline`/`unchanged` 是「必须相同」，`changed` 是「必须不同」） |
| `needs_cmd: {name, why}` | AC-18/S2 | 带理由的「命令面缺失」；判定条件与字符串形态一致，只是把「为什么没有入口」写进报告 |
| `step.track` + `sha_recorded` | AC-31 | 同一文件跨步骤比 sha（事务前 / 编辑后 / 回滚后） |

## AC-29b「Protégé 基准」三级判据（brief #385，02 §19.3.0）

**口径是三级不是五级**：L0 可读 / L1 往返保真 / L2 结构等价是承诺；**L3 语义（推理）/ L4 GUI
明确不承诺**，不在「兼容」的词义里。所以「AC-29b 绿」只说 L0~L2，**不说**「Protégé 打开后语义不丢」
（那要 OWL API 无头判定，05 Q-20 仍缺 `hppcrt`）。这条边界做成了机检字段：用例模块的
`NOT_PROMISED`，被 `not_promised` 断言核对 —— 删掉边界会让用例红，而不是让报告悄悄多承诺两级。

被测样本（判据吃的是**别人写的**文件，04 AC-29b 第 4 条禁止「只测自己导出的文件」）：

| 优先级 | 目录 | 归属 |
|---|---|---|
| ① | `tests/fixtures/protege/` | brief #384/#398 / @fixtures（规范位置，6 个 Protégé 风格样本） |
| ② | `tools/acceptance/samples/protege/` | 本目录（@acceptance 手写，**判据自证**用，同形状 5 份） |

②是兜底不是替代：它在，AC-29b 立刻可判定；①一旦落地自动接管。`FIXTURE_ROOT` 的解析结果**打印在
每一步的 spec 里**，报告能自证这一轮判的是哪份样本。两份都缺 ⇒ `fixture 缺失` ⇒ **NOT-RUN**。

六个样本 × 三级（brief #401）：

| 样本 | 用什么专测 | L0 现状 |
|---|---|---|
| `basic.owl` / `basic.ttl` / `basic.ofn` | 同一份本体的三种语法（基础映射） | PASS（拒绝即退化） |
| `annotations.owl` | `xml:base` 相对 IRI + `rdf:nodeID` 共享空白节点 + `owl:imports` | PASS |
| `collections.owl` | `rdf:parseType="Collection"` 的 intersectionOf/unionOf/**类位置 oneOf** | **NOT-RUN**（点名 `oneOf`：ObjectOneOf 的 OWL 2 RDF 映射尚未实现） |
| `advanced.owl` | brief #398 的 8 个新结构：类位置 oneOf / hasSelf / hasKey / 负断言 / datatypeDefinition / equivalentProperty / AllDisjointProperties | **NOT-RUN**（点名 `oneOf`/`hasKey`/`NegativePropertyAssertion`/`AllDisjointProperties`） |
| `basic.ofn` | 无 RDF 原文件 ⇒ 不判 restriction 条数（只判逐条合法） | PASS |

L0 的三条出路（这是本 AC 最容易被做松的地方，逐个写死）：

| 观测 | 三态 | 理由 |
|---|---|---|
| `exit=0` 且 `data.counts.axioms > 0` | PASS | 读入并解出公理 |
| `exit=0` 但公理数 = 0 / 没有该字段 | **FAIL** | 静默丢：读得动却什么都没解出 |
| 崩溃（`exit=3` / panic / 超时） | **FAIL** | 崩溃不是「报码」 |
| `exit=1` + 03 §4 的码 + 报文**点名**缺哪种结构 | **NOT-RUN** | 04 AC-29b 第 1 条自己允许「明确报 NOT-RUN」 |
| 报码但报文没写缺哪种结构 | **FAIL** | 「报码」不含「说清楚缺什么」时不算明确 |
| **基础样本**被拒绝 | **FAIL** | 只含 02 §19.3 已承诺的基础映射，拒绝是退化 |

最后一行是防「永远明确拒绝」把 AC-29b 永久钉在 NOT-RUN 上：没有它，NOT-RUN 就是免死金牌。

### 「点名」那一环的棘轮（`named_structures_cover`，brief #401）

「报文点名缺哪种结构」有两种写松的方式，本用例都不许：

① 只判「报了码」⇒ 用户只拿到「不支持」四个字；
② 只判「**本样本**用到的一种结构被点名」⇒ 点名覆盖**可以回退**（今天点 4 种、明天点 1 种仍是绿）。

所以每个「允许明确拒绝」的样本在 `SAMPLES` 里带一个 `named_baseline`（必须被点名的结构名**下界**），
由 `named_structures_cover` 逐样本核对：下界里每一种都必须出现在**本次** error 报文的并集里，少一种 ⇒ **FAIL**。
样本转为可读时闸门**空过**（不判红），所以它不会把「以后真支持了」判成失败。

**自陈边界**：它判**下界不回退**，**不**判「样本用到的每一种结构都被点名」。已知成因是 **D-4**：
`dedup_diags` 按 `(code, subject)` 去重而 `fail()` 不设 subject，同一样本里多条 `fail()` 塌成第一条
（`crates/onto-owl/src/{rdfxml,turtle}.rs`，不在本 OWN）。实测 `advanced.owl` 的 `hasSelf` /
`datatypeDefinition` / `equivalentProperty` 在任何 error 报文里一次都不出现（`grep -c hasSelf` = 0）。
这不是「静默丢公理」（整份文档被明确拒绝，没有一条公理被悄悄导入），但确实是**点名不全**；
把闸门写成「必须全部点名」会在 D-4 修好之前把它判红，而 D-4 不在本 OWN ⇒ 记成**下界基线**，
D-4 修好后基线随之抬升，回归即红。**不许**把 L0 绿读成「点名完整」。

新增断言（都在 `check.py`，自证在 `selftest/p2checks.py` ㊳，每组喂合规/不合规一对输入）：

| 断言 | 判什么 | 裁判 |
|---|---|---|
| `l0_readable` | L0 可读 + 明确拒绝/崩溃/静默丢的三态分流 | 信封字段 + 03 §4 码表 |
| `named_structures_cover` | L0「点名」的**棘轮**：`named_baseline` 不许回退（R3 不许静默丢） | 信封 diagnostics 报文并集 |
| `stdout_stable`（复用） | R4：**读失败**的那一路也要两次逐字节相同 | 信封 stdout 字节 |
| `rdf_preserves` | L1：产物相对**原文件**一条三元组都不许丢；多出的只许是补的 `Declaration` | `rdflib.compare.graph_diff`（空白节点感知） |
| `owl_structure_complete` | L2：本体头 + 四类声明 + 隐式 IRI 已补 Declaration | rdflib 读图 |
| `owl_restrictions_match` | L2：restriction 逐条合法（`onProperty` + 恰一个限定符）且条数与原文件一致 | rdflib 读图 |
| `not_promised` | L3/L4 边界写在 `NOT_PROMISED` 字段里 | 用例模块字段 |

**L3/L4 为什么不判（理由写在这里，不只是「不在承诺范围」四个字）**：02 §19.3.0 把 L3 语义一致定义为
「Protégé + HermiT/ELK 的一致性/分类结论与我们的一致」—— 而 `NG-01` 明确**不做推理**，我们这一侧
没有可以拿来比的结论；L4 交互（GUI 画布、类层次树、DL Query、SPARQL tab）被 `NG-04`（headless）
整类排除。强行判只有两条路：自己实现推理机（超出 v1）或拿别人的结论当自己的（造假）。
所以边界写成 `NOT_PROMISED` 字段并被 `not_promised` 机检 —— 删掉边界会让用例红，而不是让报告
悄悄多承诺两级。

## AC-29c OWL 语义层互等（裁判 = ROBOT 1.9.11 / OWL API 4.5.29，brief #448）

**一条判据，两种裁判，两层事实**：AC-29/29b 的裁判是 `rdflib`，判 **RDF 图层**（三元组、IRI、
图同构）；AC-29c 的裁判是 **ROBOT**，判 **公理集合**（OWL 2 结构映射层）。
两层不是「更严/更松」，是**不同的东西** —— 实测里 RDF 层抓不到的两类缺陷正是公理层的：
属性种类误判（`ObjectPropertyDomain` 被写成 `DataPropertyDomain`）与凭空多出的 `HasSelf`/`HasKey`
之类公理，在 RDF 图上都只是「一条不同的/多出的三元组」。

### 裁判从哪来（缺了记 NOT-RUN，不折算 PASS）
`tools/acceptance/judge/robot.jar`（82MB，第三方产物，**按 `.gitignore` 不入库** ⇒ 工作副本里没有它
是常态）+ 一个 JVM。java 的查找顺序：`ONTO_ACCEPTANCE_JAVA`（**受控覆盖，设了即权威、不回落**）
→ `/Applications/Protégé.app/Contents/jre/bin/java`（Protégé 5.5 自带 Temurin 11；ROBOT 的 OWL API
与 Protégé 自带版本相同，用同一个 JRE 才是「Protégé 视角」）→ PATH 里的 `java`。
jar 同理：`ONTO_ACCEPTANCE_ROBOT_JAR` → 仓库内默认位置。
两种缺失**分开说**（缺 jar / 缺 java 是两件事），都记 NOT-RUN 且报文点名缺什么。

### 为什么判**裁定语**而不是退出码（本判据最容易踩的假绿）
实测 ROBOT 1.9.11 在「两份不同」时**退出码也是 0**（差异写在报文里）。用退出码当判据会把**每一份**
本体都判绿，而报告上完全看不出来。所以判据只认 `Ontologies are identical` 这句裁定；
零输出 / 裁判自己 exit≠0 / 超时 一律 **FAIL**（跑到了但没拿到合格裁定），不是 PASS、也不是 NOT-RUN。

### 不等时的唯一出路：**基准校准**（三条条件，少一条就是放宽）
「与原文件 identical」隐含前提「原文件是 OWL API 的不动点」。实测这个前提**并非对每份样本都成立**：
`annotations.owl` 里 `hasPart`/`Impeller` 只在 restriction 里出现（隐式 IRI、无 `Declaration`），
**ROBOT 自己读→写一遍也会多出同样那 2 条 `Declaration`**（`robot convert` 后 `robot diff` 原文件
⇒ 2 axioms in right）。拿它当「必须 identical」的目标，就是让我们为**裁判自己也做不到**的目标担责任。
所以不等时走校准分支，三个条件缺一不可：

| # | 条件 | 为什么缺不了 |
|---|---|---|
| ① | 原文件 ≠ 我们的产物 | 确实不等，不许白拿一个绿 |
| ② | 原文件 ≠ 裁判自己往返的产物 | 前提真的不成立；**裁判能往返 ⇒ 差异在我们这侧，必须红**（本分支的反滥用闸门） |
| ③ | 我们的产物 ≡ 裁判自己往返的产物（**逐公理**） | 分支的分量：`#33` 属性种类误判（OWL API 写的是 `ObjectPropertyDomain`）与 `#34` 凭空多出的 `HasKey` 都不可能通过它 |

三条证据都打进 detail（含差异公理原文），所以这条绿是**自曝的**。边界也要说清：它证明「与 OWL API
写出的一致」，**不**证明「原文件可逐公理复现」（那份样本判别本身写不回去 —— 真 Protégé 会把
signature 里的实体全部声明出来，而该样本故意省了）。

### `owl:imports` 与 catalog
`annotations.owl` 的 `owl:imports` 指向远程 IRI，ROBOT 会去 dereference（离线必然失败）。判据在
`<root>/work/` 里生成 OASIS catalog（`--left-catalog`/`--right-catalog`），把该 IRI 映射到本目录的
样本（`IMPORT_MAP`）。映射用**第三方 rdflib 读出样本真的声明了哪些 imports**（不扫 XML 文本），
缺项就 FAIL 并点名。注意 `--catalog`（不带 left/right 前缀）**不管用** —— 实测仍会联网，
必须两侧各给一份。

### 自证能红
喂一对**已知不同**的样本（`basic.owl` vs `collections.owl`）⇒ 裁判必须报出差异，且报文里至少有一条
`+`/`-` 公理行（「报了差异」要落实成一条具体公理，不接受「不同」四个字）。没有这一步，
「必须 identical」可能是个恒真谓词，而报告上永远是绿的。

### 这一条的三态（以及一个**规格**而不是实现的问题）
`PASS=34 FAIL=0 NOT-RUN=0`（6 个样本里 5 个逐公理 identical，`annotations.owl` 走校准分支）。
**但 `04-验收与测试.md §三` 里还没有 AC-29c 这一行**（04 属 docs OWN）⇒ 报告会同时打印
`规格反向缺口: 用例 AC-29c 在 04 §三 里没有定义`。`check.undocumented_cases()` 就是为此加的：
**缺用例**会让报告更好看（最危险的假绿），**多出用例**不会，但它让「覆盖率全等」这句话失真。
反向缺口**不改变任何 AC 的三态** —— 把一条已经判出结论的用例记成 NOT-RUN 就是用红换绿。

## AC-35 `watch --emit` 现场监视（brief #455：零 JS 实时渲染的文件判据）

**判的是文件事实，不是「推送」**：Markdown 靠**编辑器监听文件**、HTML 靠**浏览器 meta refresh**，
两者都只要求「模型变了就把 SVG 文件重写掉」。所以这一条只判四件事：

| 步 | 判据 | 判什么（不是判什么） |
|---|---|---|
| S1 | `--once` ⇒ exit=0，SVG 与 manifest 在场，`manifest.views.<v>.sha256` == 文件**实际** sha256（`bytes`/`file` 也对上），`model.hash` 非空、键有序、无时间戳/UUID/PID/绝对路径 | 判**文件与 manifest 的一致性**；不判 JSON 信封面（brief 没定义 `watch` 的 `--json` 形状） |
| S2 | 后台起 watch → **换掉被监视模型** ⇒ **每个**视图的 SVG sha256 都变、`manifest.model.hash` 也变 | 判 hash 变化，不判时间窗口 |
| S3 | 模型不动、等 ≥2 个 interval ⇒ 三个 SVG + manifest 的 **mtime_ns 全部一字不变** | 判「**没打开文件写**」；「写了同样内容」同样算违背（编辑器会白刷新、git 会脏） |
| S4 | watch 运行期间**制造改写压力**，反复读 SVG：不得 0 字节、不得截断；收尾时过 XML 解析 | 判**原子重写**；读取次数/重写次数不足判「观测不足」，不判通过 |
| S5 | `--emit ../ac35-outside` ⇒ exit=5 + `ONTO-SEC-001`(error) + 越界目标不产出 | 与 AC-13 同口径（03 §2.3 / §4） |

### 三个容易做成假绿/假红的地方（都实测过）
1. **样本必须让三个视图都真的变**：只改实例时 `schema`/`impact` 本来就该逐字节不变 ——
   「每个视图 sha256 都必须变」就会把**正确**实现判红。所以 `samples/watch/ac35-model-changed.onto`
   同时加类型与关系（动 schema/impact）和实体（动 instance）。
2. **基线内容只能从仓库样本读**：`work/` 里的源文件会被前面的步骤换成改后版本，拿它当基线
   会让「改前 = 改后」，改写压力为零而判据全绿（**实测踩过一次假绿**，S4 因此改成从
   `{repo}/samples/watch/*.onto` 读两份内容，并要求两份不同）。
3. **detail 里不写耗时/次数**（R4：两次运行的 verdict 必须逐字节相同）。违规只报**去重后的种类**，
   阈值只报常量（`≥60 次读取`、`≥2 次改写`）。

### 自证能红（selftest ㊶–㊶e，替身 = `selftest/stub-onto.py` 的 `watch` 动词）
控制组（按规格 emit）⇒ `PASS=1`；四个负例各打一个开关，必须**各自**红：
`WRITE_ALWAYS`（未变也写 ⇒ mtime 变）、`NONATOMIC`（先截断再分两段写 ⇒ 读到半截）、
`MANIFEST_SHA_BAD`（manifest 的 sha256 与文件不符）、`SEC_ACCEPT`（越界照收）。

### 这一条的三态（以及规格侧缺口）
`onto watch` 在 main 上**尚未实现**（brief #454 属 @cli OWN）⇒ 本用例**五步全 NOT-RUN**，
报告写明「命令面不支持：watch」——**不折算 PASS**（`needs_cmd` 在起进程之前就拦下）。
`04-验收与测试.md §三` 也还没有 AC-35 这一行（docs OWN）⇒ 报告同时打印
`规格反向缺口: 用例 AC-35 … 没有定义`。两者都不改变任何 AC 的三态。

## 目录

```
tools/acceptance/
  run.sh                    入口（bash → check.py）
  check.py                  引擎：命令执行、信封解析、三态聚合、报告、verdict 落盘
  cases/ac01.py … ac21.py   每条 AC 一个用例脚本（声明式 STEPS）
                            P0 = 01/02/03/04/05/07/11/15；P1 = 06/08/09/10/12/13/14/16/17
                            新增（约束谓词，brief #266）= 19/20/21
                            P2（标准互操作与 OWL 2）= 18、22–32 + 29b/29c（brief #354/#385/#448）
                            + 35（watch --emit，brief #455）
                            （覆盖率报告末尾会打印「规格 AC / 有用例 / 缺用例」与**反向缺口**）
                            分组常量在 check.py 的 P0_SET / P1_SET / NEW_SET / P2_SET，报告末尾打印
                            「分组三态（PASS/FAIL/NOT-RUN）: P0 x/y/z | P1 x/y/z | 新增 x/y/z | P2 x/y/z」
                            —— 总数变绿不得掩盖单条失守。
  samples/owl/              P2 的 OWL 2 样本（AC-25/26/27/28/29/30/31/32），本目录自产、可审
  samples/watch/            AC-35 的被监视模型（基线与改后版本，差异刻意横跨三个视图）
  samples/jsonld/           AC-24 的双时态样本（带 @version 1.1）
  selftest/                 测试替身 + 自证变红脚本（不是被测实现）；p2checks.py = P2 谓词逐条自证
  org-verdicts 输出         → ../../org/verdicts/AC-xx.json
```

每条用例的 `STEPS[*]` 显式包含：前置 `fixtures` 路径、要执行的 `argv`、期望 `exit` 规则、
期望出现/不出现的诊断码（`code_present` / `code_absent`）、以及结构性判定（`span.file/line/column`、
`subject`、`hint`、环路径闭合、基数要求、跨命令码一致、sha256 不变、无临时文件）。

`fixtures` 里的文件会被复制进 `<root>/work/`，所以 `argv` 只写 `{rel}/<文件名>`；写路径也用 `{rel}/…`。

`capture` 只接**字符串**（供后续 `argv` 模板用，如 `tx_id`）；结构化观测值（`data.counts`、`data.identity`）
用 `capture_json` —— 它存 dict/list、**不参与 argv 展开**，只供 `counts_five` / `counts_equal` /
`identity_equal` 这类断言读取。捕获在断言**之前**执行，所以同一个 step 可以先取本步计数再比对。
`capture_json` 的路径写 `"$"` 就是**整个信封**（AC-30 比两端信封字段集时用）。
步骤级还有两个可选字段：`"clean": ["{repo}/target/etc"]`（跑之前先清声明的观测面，防上一轮残留把
「不存在」类断言弄成假红）与 `"require_tools": [...]`（在 `mcp` 段里，缺工具记 NOT-RUN 而不是 FAIL）。

## 关键判据口径（写给将来接手的人）

- **退出码只认 03 §2.3 的语义。** `AC-01` 的 `exit: nonzero` 不是"非 0 就行"：
  `2`（用法错误）`3`（内部错误）`4`（冲突）`5`（安全 IO）都会被判红 —— 只有 `1` 表示"有 error 级诊断"。
- **码表运行时从 03 §四 解析**，不手抄。解析到 0 条直接退出（空表会把任何码都判成已知码，是假绿）。
- **AC-15 的"未知错误不伪装"** 实现为：任何 `diagnostics[].code` 必须在 03 §四 表内，且不得是
  `ONTO-INTERNAL-001`；"码表与实现一致"用 `onto spec --json`（03 §八：机读准绳）交叉。
- **AC-04 只认机读尾缀**（裁决 15）：`ONTO-CYCLE-001` 的 `message` 必须以 `03 §3.2` 的
  ` | path=<id> -> <id> -> … -> <id>` 结尾，检查器只按 `\ \|\ path=(.*)$` 提取后按 ` -> ` 切分，
  **绝不解析自由文本**。缺尾缀 = `FAIL`（不是 NOT-RUN）：规格要求带，没带就是输出不合规。
- **AC-07 不为凑 PASS 而替换判据**：导出两次字节一致是 AC-09 的确定性，不是同构；同构必须回读比对。
  导出用 `--json` 调用（03 §1.1/§1.2 全局开关）：不带 `--json` 时输出是自由文本，就没法判码表。

### AC-07 同构判据（口径与边界）

回读入口就是 `eval`（03 §2.1 自动识别 `.jsonld`，裁决 12）；**不依赖** `import` / `inspect`（命令表里没有，
`inspect` 只是 03 §5.2 的 MCP 工具）。三个样本级判据：

1. **五类计数逐项相等** —— `entities` / `relations` / `types` / `properties` / `assertions`，
   取自 `eval --json` 的 `data.counts`。类别常量是 `check.py` 的 `RT_COUNT_KEYS`（唯一定义处），
   `counts_five` 与 `counts_equal` 都按它遍历：想「从比对里删一项」必须改常量，评审看得见。
2. **`data.identity` 全等** —— 节点按标识、边按 `(from,type,to)`、类型按限定名（04 §3.2 前两项）。
3. **规范快照同构** —— 两份 `eval --out` 快照的 `model.entities / relations / assertions` 去 `span` 后逐条一致
   （04 §3.2 的属性值与双时态都在实体里）。去 `span` 是**有据的放宽**：04 §3.2 的四项不含源位置，
   把行号列号留在比对里会把合法的重新编号判成有损，那是过严。

两条防假绿的门：

- **拒绝空对空**：源侧 `entities=0` 直接 FAIL；
- **`nonzero` 闸门**：每个样本声明「我必须真带哪几类」，某类**源侧**计数为 0 即 FAIL。
  两个样本刻意分工（`pv.onto` 带 properties 11 / assertions 0；`assertions.onto` 带 properties 4 /
  assertions 2），确保五类里每一类都被至少一个样本以非零源计数覆盖 —— 因为实测缺陷正好是
  「properties 11→0」与「assertions 2→0」两种，单样本只能抓住一半。

**自陈边界**：本用例**不比** `model.schema` 的内部结构（如 `PropertyDef.datatype`）——04 §3.2 只列四项；
schema 层的**数量**损失由五类计数里的 `types` / `properties` 抓住。要覆盖 schema 内部结构需要新判据，
不能靠嘴上说「schema 也对了」。
- 所有命令在 fixture 的**副本**上跑，不改 `tests/fixtures/**`；`ACCEPTANCE_KEEP_WORK=1` 可保留现场。

### 工作根必须在 `--root` 之内（裁决 14）

每条 AC 的工作根是 `target/acceptance/<ac>/`（在仓库内、被 `.gitignore` 覆盖），其下 `work/` 放 fixture 副本与全部输出：

```
target/acceptance/ac-11/          ← --root（显式传，每一条命令都带 --root）
  work/snapshot-base.onto         ← fixture 副本（argv 写作 work/<名>，相对 --root）
  work/snapshot.json              ← --out
  .onto/                          ← CLI 自己的快照/事务状态，随 root 一起删掉
```

两条不可退让的点：

1. **不用 `tempfile.mkdtemp()`**。它落在 `/var/folders/…`，`--out` 就在 `--root` 之外，会被沙箱按 AC-13
   正确地报 `ONTO-SEC-001` —— 那是**取证路径非法**，不是实现有问题。沙箱不放宽，改的是取证方式。
2. **不依赖 cwd 默认值**：`--root` 显式传给每一条命令（相对 REPO 传，verdict 里因此不出现本机绝对路径），
   命令的 cwd 固定为 REPO，`argv` 里的路径一律用 `{rel}/<名>`（`{rel}` = `work`，相对 `--root`）。
   `{work}` 只给检查器自己用（`os.path.isfile` 需要绝对路径）。

附带收益：工作根固定且可预测 ⇒ 两次运行的报告与 `org/verdicts/*.json` **逐字节相同**（R4）。
两个显式例外（不是漏网，是声明过的）：`org/verdicts/AC-14.bench.json` 的毫秒数，以及 AC-14 超限时
打印的那一行 `WARN ⚠`（它必须带实测值/目标值/倍数 ⇒ 天然逐次不同）。verdict 文件不受影响。
