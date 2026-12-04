# 04-验收与测试.md §十二 待插入文本（@acceptance 提案，@lead 落笔）

## 位置

插入到 **§十二 通过标准** 的第一条列表项之后、第二条列表项之前。
即锚点 `- P0 对应的 AC-01 至 AC-05、AC-07、AC-11、AC-15 全部通过。` 这一行之后插入。

## 精确待插入内容

```markdown
### 12.1 P0 八条 AC 的证据路径

P0 的每一条 AC 都由独立检查器 `tools/acceptance/` 产出可复跑证据，不接受实现者自评。
复跑方式：`bash tools/acceptance/run.sh`（单条：`--case AC-01`）。
判据只认「命令 + 退出码 + 输出」；**NOT-RUN 不折算 PASS**，报告必须同时给出 PASS / FAIL / NOT-RUN 三个计数。
每轮的 verdict 落盘在 `org/verdicts/AC-xx.json`，字段含 `cmd` / `exit` / `status` / `evidence`。
每条 AC 的工作根是 `target/acceptance/<ac>/` 并**显式传 `--root`**（裁决 14）：取证路径必须在沙箱根之内，
否则 `--out` 会被按 AC-13 正确地拒绝，那是取证路径非法、不是实现有问题——**沙箱不放宽**。

| AC | 判据出处 | 检查器用例 | 命令 | 期望退出码 | 期望诊断码 | 额外取证 |
|---|---|---|---|---|---|---|
| AC-01 | 01 §七；04 §三；03 §2.3/§3.2 | `tools/acceptance/cases/ac01.py` | `onto eval --json tests/fixtures/invalid/parse-error.onto` | 非 0（语义上必须是 1） | `ONTO-PARSE-001`（error） | `span.file` 含文件名、`span.line`/`span.column` 为正整数 |
| AC-02 | 01 §七；04 §三；03 §2.3/§3.2 | `tools/acceptance/cases/ac02.py` | `onto validate --json tests/fixtures/invalid/dangling-ref.onto` | 1 | `ONTO-REF-001`（error） | `subject` 指向源实体 D1、`span` 指向源位置、`hint` 非空、`message` 含缺失目标 ST9 |
| AC-03 | 01 §七；04 §三；03 §3.2 示例 | `tools/acceptance/cases/ac03.py` | `onto validate --json tests/fixtures/invalid/cardinality.onto` | 1 | `ONTO-CARD-001`（error） | `subject` 非空（冲突实例）、诊断文本写明基数要求（`n..m`） |
| AC-04 | 01 §七；04 §三；04 §9.1；03 §3.2 | `tools/acceptance/cases/ac04.py` | `onto --root target/acceptance/ac-04 validate --json work/cycle.onto` | 1 | `ONTO-CYCLE-001`（error） | 环路径**只**从 03 §3.2 机读尾缀 ` | path=(.*)$` 取（不解析自由文本），首尾闭合、同输入两次 `diagnostics` 序列一致 |
| AC-05 | 01 §七；04 §三；03 §4 | `tools/acceptance/cases/ac05.py` | `onto lint --json tests/fixtures/invalid/missing-evidence.onto`（红）<br>`onto lint --json tests/fixtures/valid/evidence-ok.onto`（绿） | 红=1；绿不约束 | 红：出现 `ONTO-EVID-001`（error，`subject` 非空、`span` 落到断言声明行——裁决 18；不要求 subject 含断言名 A1）<br>绿：**不得出现** `ONTO-EVID-001` | 绿样本只判「该码不出现」，不要求零诊断 |
| AC-07 | 01 §七；04 §三/§3.2/§八；03 §2.1（`.jsonld` 由 `eval` 自动识别，裁决 12） | `tools/acceptance/cases/ac07.py` | `onto --root target/acceptance/ac-07 export --json --format jsonld --out work/<样例>.jsonld work/<样例>.onto` → `onto --root … eval --json --out work/<样例>.rt.snap work/<样例>.jsonld` | 导出=0；回读=0 | 无（导出与回读成功均空诊断） | 产出文件存在且为可解析 JSON；**五类计数逐项相等**（entities / relations / types / properties / assertions，一项都不许删）；`data.identity` 全等；两份规范快照的 `model.entities/relations/assertions` 去 `span` 后逐条同构（04 §3.2 属性值与双时态）。两个样本分工防「0==0」假绿：`pv.onto`（properties 11 / assertions 0）与 `valid/assertions.onto`（assertions 2），某类源侧计数为 0 即 FAIL。**不比** `model.schema` 内部结构（自陈边界，见 README） |
| AC-11 | 01 §七；01 R-10；04 §三；03 §5.3 | `tools/acceptance/cases/ac11.py` | `onto --root target/acceptance/ac-11 eval --out work/snapshot.json work/snapshot-base.onto` → `onto --root … tx begin --json` → `… eval --out work/snapshot.json work/illegal-write.onto` → `… tx rollback` → 复跑 | 基线=0；非法写入非 0（=1）；回滚=0 | 非法写入报 `ONTO-KEY-001` 或 `ONTO-REF-001` | 快照 sha256 与事务前一致（含"失败不落盘"）、无 `*.tmp/*.lock/*~` 残留、回滚后基线可重放 |
| AC-15 | 01 §七；04 §三；03 §4/§8 | `tools/acceptance/cases/ac15.py` | `onto eval|validate|lint --json tests/fixtures/invalid/multi-code.onto` + `onto spec --json` | 三条均为 1；`spec`=0 | 三条命令**都必须**报出 `ONTO-REF-001` + `ONTO-TYPE-001` | 任何 `code` 必须在 03 §四 表内、不得为 `ONTO-INTERNAL-001`；`onto spec --json` 必须列出实际报出的每个码 |

检查器自身退出码：`0` 全 PASS；`1` 有 FAIL；`3` 无 FAIL 但有 NOT-RUN（**不得当作通过**）；`4` SELFTEST-ONLY。
```

## 理由（给评审看）

1. 原文 §十二 只说"P0 八条全部通过"，没有说"哪条命令、哪个文件、什么退出码、谁来跑"。
   缺这层，通过与否只能靠实现者自述 —— 与 §一 第 4 条「默认不通过」冲突。
2. 证据路径必须挂在 §十二（通过标准）而不是 §三（用例表）旁边：
   §三 是用例的**语义**来源，§十二 是**判定入口**；把可复跑的入口写在判定处，才不会出现
   "用例表写得很全、没人跑过"的形态。
3. AC-07 曾记 NOT-RUN（03 §2.1 当时没有回读命令、`inspect` 只在 MCP）。裁决 12 把「`.jsonld` 由 `eval`
   自动识别」写进 03 §2.1 之后，**规格有入口了**：NOT-RUN 消失，判据改为 `export → eval --json` 回读。
   结果是它立刻变红并抓到真缺陷（JSON-LD 导出静默丢 `properties` 与 `assertions`）——
   这说明「拿不到命令面就记 NOT-RUN」会长期掩盖有损。判据里**保留**五类计数（含 properties/assertions），
   不为变绿而从比对里删项。
