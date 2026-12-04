# tests/fixtures —— AC → 文件映射

验证方式：`onto-lang` 前端（词法/语法/名称解析/类型检查）实跑每个样本。
**verified** = 本次实跑真的报出了该码；**未验证** = 该码的语义层（constraints / evidence / lint）
在本波仍是占位模块（`mod.rs` 只有一行注释），样本形态已备好但无法证红，不许当成已通过。

| AC | 文件 | 期望码 | 状态 |
|---|---|---|---|
| AC-01 | `invalid/parse-error.onto` | `ONTO-PARSE-001`（含 file:line:col） | verified：1 条，`parse-error.onto:17:1` |
| AC-02 | `invalid/dangling-ref.onto` | `ONTO-REF-001`（subject+span+hint） | verified：1 条，subject=`D1.station`，`26:3`，有 hint |
| AC-03 | `invalid/cardinality.onto` | `ONTO-CARD-001` | 未验证（@constraints 占位） |
| AC-04 | `invalid/cycle.onto` | `ONTO-CYCLE-001` | 未验证（@constraints 占位） |
| AC-05 | `invalid/missing-evidence.onto`（红）+ `valid/evidence-ok.onto`（绿） | `ONTO-EVID-001` | 未验证（@evidence 占位；且 #37 裁决断言 v1 不落 Graph） |
| AC-07 | `valid/pv.onto` | 导出→回读同构 | 语言层 verified（0 诊断）；同构判定归 @jsonld |
| AC-11 | `tx/snapshot-base.onto`（快照）+ `tx/illegal-write.onto`（非法载荷） | 回滚后快照哈希不变 | 非法载荷的 `ONTO-REF-001` verified；`ONTO-KEY-001` 未验证（重复键已构成，语义层占位） |
| AC-15 | `invalid/multi-code.onto` | 同批码跨命令一致 | verified：同时报 `ONTO-REF-001` + `ONTO-TYPE-001`（两个族，无 PARSE 级联） |
| AC-10 | `merge/{base,ours,theirs}.onto` | `ONTO-CONFLICT-001` | 语言层 verified（三者各 0 诊断）；三方冲突判定归 @cli/@graph，未验证 |
| AC-16 | `lint/clean.onto` + `lint/dirty.onto` | `ONTO-LINT-001/002/006/007` | 语言层 verified（0 error）；lint 码未验证（@lint 占位） |

其余样本（`valid/pv.onto`、`merge/*`、`tx/snapshot-base.onto`、`lint/clean.onto`）实跑均为 **0 条诊断**，
可直接当作「干净基线」使用。

## 两条前提（改动本目录前先读）

1. **确定性**：15 个样本各解析两次，AST 的 `serde_json` 字节完全相同（断言在验证器里）。
   本目录不得出现时间戳、随机 ID、绝对路径。
2. **单文件 ≤ 40 行**：`find tests/fixtures -name '*.onto'` 当前最大 38 行。
   关系实例不出现在语法里，它由 `ref` 类型字段降到图（见 `invalid/cardinality.onto` 的注释）。

## 复跑

```bash
# 字数上限与清点
find tests/fixtures -name '*.onto' -exec sh -c 'test $(wc -l < "$1") -gt 40 && echo "OVER: $1"' _ {} \;
# 语义验证（只读，不落仓库）
cd /tmp/fxverify && CARGO_TARGET_DIR=/tmp/fxverify/target cargo run --offline -q -- \
  /Users/mac/本体论/onto-wt/fixtures/tests/fixtures
```
