# tests/fixtures —— AC → 文件映射（待验收取材表）

## 0. 验证口径（先读这一节，否则会误读下表）

**verified** 的定义：本次在 `main`（commit `66d2ad0`）+ 本分支上，把一个 `.onto` 文件跑完整条流水线，
**真的看到它声称的那个诊断码冒出来**（含该 AC 要求的定位字段）。流水线：

```
onto_lang::parse                → 词法/语法/名称解析/类型检查（同一个 pub fn 内）
onto_lang::to_schema / to_properties  → Schema 中的类型、字段、约束
onto_lang::to_graph             → Graph 中的实体、属性、关系实例
onto_core::constraints::check_graph_with_properties   → 实例/结构/时间校验
onto_core::evidence::check_evidence                   → 证据缺失
onto_core::lint                                       → 【仍是占位模块】
```

**未验证**的三种子形态，表中分开标注，不许互相顶替：

| 标注 | 含义 | 谁能把它变成 verified |
|---|---|---|
| `未验证(占位)` | 语义层代码还没写（`lint/mod.rs` 只有一行 doc 注释） | @lint（本波无此成员） |
| `未验证(不可表达)` | DSL 里写不出该条件（如业务时间），不是代码没写 | 需要先加语法，属 Q-12/03 §6 范畴 |
| `未验证(被抢报)` | 现象出现了，但报的是别的码，与本行判据不一致 | @lang 或 @constraints（看板 note 已派） |

**LINT-008 的全局副产物**：`onto-lang` 的 lowering 把**每一条**有损降级都报成 `ONTO-LINT-008`
（info 级，Q-12(a)(g)(l) 三条与文件内容无关、必然出现）。因此**每个样本**都会命中 LINT-008，
无法与其它行做严格隔离；表中「隔离」一律指 **error / warning 级别上只命中本行**。
详见 §4 偏差 D-1。

## 1. AC → 文件（逐条 status）

| AC | 文件 | 声称的诊断 | 状态 |
|---|---|---|---|
| AC-01 | `invalid/parse-error.onto` | `ONTO-PARSE-001` + 文件:行:列 | **verified**：1 条，`parse-error.onto:19:1`，有 hint |
| AC-02 | `invalid/dangling-ref.onto` | `ONTO-REF-001` + subject + span + hint | **verified**：1 条，subject=`D1.station`，`29:3`，有 hint |
| AC-03 | `invalid/cardinality.onto` | `ONTO-CARD-001` + 冲突实例与基数 | **verified**：2 条（源端 D1、目标端 ST1），`32:3` |
| AC-04 | `invalid/cycle.onto` | `ONTO-CYCLE-001` + 完整环路径、顺序稳定 | **verified**：1 条，`27:3`，两次运行字节相同 |
| AC-05（红·断言形态） | `invalid/missing-evidence.onto` | `ONTO-EVID-001` | **未验证(占位/阻塞)**：main 上 `to_graph` 整体丢弃 `assert`（Q-12(c)），Graph 无 assertions；看板 #74 已裁决改落 `Graph::assertions`，等 @graph + @lang 落地 |
| AC-05（红·实体形态） | `invalid/missing-evidence-entity.onto` | `ONTO-EVID-001` + subject + span + hint | **verified**：1 条，subject=`pv:Station/ST-001`，`13:1`，有 hint |
| AC-05（绿） | `valid/evidence-ok.onto` | 不再报 `ONTO-EVID-001` | **verified**：0 条 EVID-001（补 @evidence(E1) 后消失） |
| AC-06 | `valid/pv.onto` | 三类实体 + 两条关系 | **verified（数据结构层）**：3 实体 / 2 关系（`located_at`、`raises`）实跑降级成功；查询判据归 @cli |
| AC-07 | `valid/pv.onto`、`valid/roundtrip.onto`、`valid/assertions.onto` | 导出 JSON-LD 再导入，图全等 + 字节一致 | **verified（crate 级）**：`export_jsonld→import_jsonld` 对全部 30 个样本 `同构=true`、`字节稳定=true`；**但** `assertions.onto` 的断言在 main 上已丢失，其往返只覆盖实体层；CLI 级判据归 @cli |
| AC-10 | `merge/{base,ours,theirs}.onto` | `ONTO-CONFLICT-001` | **未验证**：三份各 0 条 error/warning（干净载荷可读），三方冲突裁决归 @cli/@graph |
| AC-11 | `tx/snapshot-base.onto` + `tx/illegal-write.onto` | 回滚后快照哈希不变 | **部分 verified**：非法载荷真的报 `ONTO-KEY-001` + `ONTO-REF-001`（各 1 条）；「回滚后哈希不变」归 @tx-store |
| AC-15 | `invalid/multi-code.onto` | 同批跨族码 | **verified（前端）**：`ONTO-REF-001`×1 + `ONTO-TYPE-001`×2，无 PARSE 级联；三命令码集合一致归 @cli |
| AC-16 | `lint/01..13-*.onto` + `lint/clean.onto` | 02 §9 整表 13 行，每行一个反例 | **6/13 verified，7/13 未验证**：逐行见 §2 |
| AC-17 | `valid/pv.onto` | 五个视图各两次 SHA-256 相同 | **未验证**：渲染归 @render；本样本已验证「可解析、0 error」 |

`valid/pv.onto`、`valid/evidence-ok.onto`、`valid/roundtrip.onto`、`lint/clean.onto`、
`merge/*`、`tx/snapshot-base.onto` 实跑均为 **0 条 error / 0 条 warning**（只有 LINT-008 info），
可直接当干净基线用。

## 2. AC-16：02 §9 整表 13 行（口径 = 裁决6(4) 的「整表 13 行」，不是 13 个 LINT 码）

| # | 02 §9 行 | 码 | §9 默认级别 | 反例文件 | 状态 |
|---|---|---|---|---|---|
| 1 | 孤立实体 | `ONTO-LINT-001` | warning | `lint/01-isolated-entity.onto` | **未验证(占位)** |
| 2 | 缺失标签/描述 | `ONTO-LINT-002` | info | `lint/02-missing-label.onto` | **未验证(占位)** |
| 3 | 悬空引用 | `ONTO-REF-001` | error | `lint/03-dangling-ref.onto` | **verified**：1 条，`19:36`，subject=`D1.station` |
| 4 | 基数冲突 | `ONTO-CARD-001` | error | `lint/04-cardinality.onto` | **verified**：1 条，`21:36` |
| 5 | 非法环 | `ONTO-CYCLE-001` | error | `lint/05-cycle.onto` | **verified**：1 条，`17:36` |
| 6 | 重复键 | `ONTO-KEY-001` | error | `lint/06-dup-key.onto` | **verified**：1 条，subject=`pv:Station/ST-001` |
| 7 | 证据缺失 | `ONTO-EVID-001` | error | `lint/07-missing-evidence.onto` | **verified**：1 条，`14:1` |
| 8 | 过期主张 | `ONTO-LINT-003` | warning | `lint/08-expired-claim.onto` | **未验证(不可表达)**：DSL 无业务时间语法（Q-12 未列此项，03 §6） |
| 9 | 冲突主张 | `ONTO-LINT-004` | warning | `lint/09-conflicting-claim.onto` | **未验证(占位+不可表达)**：lint 占位、assert 被丢弃、「同一有效期」需时间语法 |
| 10 | schema 漂移 | `ONTO-LINT-005` | warning | `lint/10-schema-drift.onto` | **未验证(被抢报)**：实测报 `ONTO-REF-001`(error) + `ONTO-TYPE-001`(error)，与裁决6(5) 不符 |
| 11 | 未使用类型 | `ONTO-LINT-006` | info | `lint/11-unused-type.onto` | **未验证(占位)** |
| 12 | 命名不一致 | `ONTO-LINT-007` | info | `lint/12-naming-inconsistent.onto` | **未验证(占位)** |
| 13 | 导出不兼容 | `ONTO-LINT-008` | warning | `lint/13-inexpressible.onto` | **verified(部分)**：码真的报出（enum 身份丢失），但级别是 info ≠ §9 的 warning，且每个样本都会命中（见 §4 D-1） |

**AC-16 的「正例」**：`lint/clean.onto` 一个文件同时满足 13 行的正例要求
（两个类型都实例化、都在关系里、键唯一、无环、基数满足、无 verified-无证据、字段全声明、命名一致），
实跑 **0 error / 0 warning**。AC-16 原文要求「干净样本无 error」——满足。
**注：v1 没有任何文件能做到「0 诊断」**，因为 LINT-008 的全局副产物必然出现（§4 D-1）。

## 3. 未验证的原因（一条一句，不合并）

| 项 | 原因 | 解除条件 |
|---|---|---|
| LINT-001 / 002 / 006 / 007 | `onto-core/src/lint/mod.rs` 仍是占位（1 行 doc 注释），没有任何 lint 规则实现 | @lint 落地后重跑本表 |
| LINT-003 | 同上 **且** 再加一条：DSL 无法表达业务有效期，样本里写不出「已过期」的实例 | 先有 lint，再有时间语法 |
| LINT-004 | lint 占位 + main 上 `assert` 整体丢弃 + 「同一有效期」需时间语法，三重 | #74 落地 + lint + 时间语法 |
| LINT-005 | 现象存在但报错归属不同：前端报 `ONTO-REF-001`、constraints 报 `ONTO-TYPE-001`，均非 LINT-005（见 §4 D-2） | @lead 指派 @lang/@constraints 之一改判 |
| AC-05 断言形态 / `valid/assertions.onto` | main 的 `to_graph` 对每条 `assert` 只产一条「不落 Graph」的 LINT-008 info，`Graph` 无 `assertions` 字段，`check_evidence` 看不到断言 | `Graph::assertions`(#77) + @lang 降级（#79）落地 |
| AC-10 | 三方冲突裁决不在 fixtures 层 | @cli/@graph 跑 diff/merge |
| AC-11 回滚语义 | 事务/快照归 @tx-store | @tx-store 用例 |
| AC-17 | 渲染归 @render | @render 用例 |

## 4. 本波实测发现的 4 条偏差（不属 fixtures 能修的，已上板）

- **D-1 `ONTO-LINT-008` 被 lowering 当作通用有损码**：级别 info，02 §9 写 warning；语义是
  「导出不兼容」，但 lowering 在**解析/降级阶段**就用它报 `Q-12(a)(g)(l)` 等与导出无关的有损项。
  后果：每个文件都命中 LINT-008，AC-16 第 13 行无法与其它行隔离，「0 诊断」基线不可达。
- **D-2 LINT-005 与 REF-001/§5.3 闭世界三重撞车**：裁决6(5) 定「LINT-005 warning 只管未声明属性名」，
  但实测同一现象被 **两条 error** 抢报（前端 `ONTO-REF-001`、constraints `ONTO-TYPE-001`）。
- **D-3 `require`/`unique` 约束谓词 params 契约不一致**：@lang 降级出 `params=["field=station"]`，
  @constraints 却把 `params[0]` 直接当字段名用 → `require station` 对**每个**目标实体误报
  `ONTO-TYPE-001`（error），`unique sn` 则静默失效（键不存在，`by_value` 恒空）。
  最小复现：`constraint c on Device { require station }` + 一个确实带 `station` 的实例。
  **后果**：`valid/pv.onto` 原本两条约束据此产生 1 条假 error，本波已把这两条约束
  从 `valid/pv.onto` 移出（`require`/`unique` 的覆盖由 @constraints 的 13 个 crate 用例承担），
  以保证 AC-06/07/17 的干净基线成立。**这不算修复，只是避免把缺陷固化进黄金样本。**
- **D-4 `Alarm.device` 方向写反**（上波遗留）：`raises: Device -> Alarm` 但实例写成 `Alarm.device: Device!`，
  匹配不上任何 relation → 关系实例不落图（Q-12(k) 有损）。本波改为 `Device.alarms: [Alarm]?`，
  现在 `pv.onto` 真的有 `located_at` + `raises` 两条边（AC-06 的 `Station -> Device -> Alarm` 可达）。

## 5. 前提（改本目录前先读）

1. **确定性**：30 个样本各跑两次，全流水线诊断逐字节相同；JSON-LD 导出字节也相同。
   本目录不得出现时间戳、随机 ID、绝对路径。
2. **单文件 ≤ 40 行**：当前最大 39 行（`invalid/cardinality.onto`）。
3. **隔离（R3）**：一个反例只为一个 AC / 一行服务，**error 与 warning 级别不得出现第二个码**。
   为此本波收窄了两处基数（`invalid/dangling-ref.onto`、`tx/illegal-write.onto` 的 `src: 1..1 → 0..1`）：
   悬空目标天然降不出关系实例，`1..1` 的下限会顺带报 CARD-001，把单点缺陷变成两点。
4. **关系实例不写在语法里**：由引用型字段按 `(from_type, to_type)` 唯一匹配推断（Q-12(k)），
   匹配 0 个或 >1 个都**不猜**、产生 0 条并报有损诊断。

## 6. 复跑（只读，不入仓库）

```bash
# 1) 全流水线诊断（前端 → schema → graph → constraints → evidence）
cd /tmp/fxdump && CARGO_TARGET_DIR=/tmp/fxdump/target \
  cargo run --offline -q -- /Users/mac/本体论/onto-wt/fixtures/tests/fixtures

# 2) JSON-LD 往返回读同构（AC-07）
cd /tmp/rtprobe && CARGO_TARGET_DIR=/tmp/rtprobe/target \
  cargo run --offline -q -- /Users/mac/本体论/onto-wt/fixtures/tests/fixtures

# 3) 行长上限（>40 即失败，无输出=通过）
find tests/fixtures -name "*.onto" -exec sh -c \
  'n=$(wc -l < "$1"); test "$n" -gt 40 && echo "OVER($n): $1"' _ {} \;
```

两个探针都在 `/tmp`，属一次性只读证据，不入库（OWN 只到 `tests/fixtures/**`，
把探针放进来要另派 OWN 到 `crates/`）。
