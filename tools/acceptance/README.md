# tools/acceptance —— 独立验收检查器（@acceptance）

**判据从规格写，不从实现写。** 本目录只读 `01-需求.md` / `03-接口与命令.md` / `04-验收与测试.md`，
**不读 `crates/**` 的实现源码**，也不 import 任何 crate 的测试 —— 只调 CLI（`onto`）与读文件哈希。
读了实现就会照着实现写判据，假绿就是这么来的。

## 复跑

```bash
bash tools/acceptance/run.sh                # P0 八条 AC 全跑
bash tools/acceptance/run.sh --case AC-01   # 只跑一条
bash tools/acceptance/run.sh --json         # 机器可读
bash tools/acceptance/selftest/run_selftest.sh   # 自证能变红（上岗门槛）
```

依赖只有 `bash` + `python3`（stdlib，无第三方包）。二进制查找顺序：
`$ONTO_BIN` → `PATH` 里的 `onto` → `target/release/onto` → `target/debug/onto`。

## 三态判定（NOT-RUN 绝不折算 PASS）

| 状态 | 含义 | 判据 |
|---|---|---|
| `PASS` | 命令跑到了，退出码/诊断码/字段全部符合规格 | 全部断言 ok |
| `FAIL` | 命令跑到了，但输出与规格不符 | 任一断言红（含超时、输出非 JSON、出现表外码） |
| `NOT-RUN` | **未观测到结论**，不是"没问题" | 见下 |

`NOT-RUN` 的条件写死在 `check.py`，只有三种：

1. `ontology` 二进制不存在（`ONTO_BIN` 未设置、PATH 无 `onto`、`target/{debug,release}/onto` 均缺失）；
2. 该用例的前置 fixture 缺失（`tests/fixtures/**` 属 @fixtures，不归检查器）；
3. 命令面不支持（`exit=2` 且 stderr 明说 unknown/unrecognized subcommand）。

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

## 目录

```
tools/acceptance/
  run.sh                    入口（bash → check.py）
  check.py                  引擎：命令执行、信封解析、三态聚合、报告、verdict 落盘
  cases/ac01.py … ac15.py   P0 八条 AC，每条一个用例脚本（声明式 STEPS）
  selftest/                 测试替身 + 自证变红脚本（不是被测实现）
  org-verdicts 输出         → ../../org/verdicts/AC-xx.json
```

每条用例的 `STEPS[*]` 显式包含：前置 `fixtures` 路径、要执行的 `argv`、期望 `exit` 规则、
期望出现/不出现的诊断码（`code_present` / `code_absent`）、以及结构性判定（`span.file/line/column`、
`subject`、`hint`、环路径闭合、基数要求、跨命令码一致、sha256 不变、无临时文件）。

`fixtures` 里的文件会被复制进 `<root>/work/`，所以 `argv` 只写 `{rel}/<文件名>`；写路径也用 `{rel}/…`。

`capture` 只接**字符串**（供后续 `argv` 模板用，如 `tx_id`）；结构化观测值（`data.counts`、`data.identity`）
用 `capture_json` —— 它存 dict/list、**不参与 argv 展开**，只供 `counts_five` / `counts_equal` /
`identity_equal` 这类断言读取。捕获在断言**之前**执行，所以同一个 step 可以先取本步计数再比对。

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
