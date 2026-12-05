#!/usr/bin/env bash
# 自证能变红 —— acceptance 上岗门槛。
# 四步：① 替身 + 正确判据 ⇒ PASS（证明判据不是天生红）
#       ② 把期望退出码改错（1 → 0）                 ⇒ 必须 FAIL
#       ③ 把期望诊断码改成不存在的码                 ⇒ 必须 FAIL
#       ④ 二进制缺失                                  ⇒ 必须 NOT-RUN 且退出码 3（不得折算 PASS）
#       ⑤ AC-05 控制组（subject 非空 + span 落断言行）⇒ 必须 PASS
#       ⑥ 替身带 03 §3.2 机读尾缀                      ⇒ AC-04 必须 PASS
#       ⑦ 替身缺机读尾缀                              ⇒ AC-04 必须 FAIL（只认尾缀，不解析自由文本）
#       ⑧–㉓ P1/基准/安全/渲染…（每组一行，见下方）
#       ㉔–㉚ 约束谓词（brief #266）：3 控制组 + 改期望码 + 改期望退出码 + 缺冲突标识
#              + 缺字段名（只报约束名、靠子串蒙混）+ 缺边界值 + 分组三态行必须打印
#       ⑯–⑯c 工具面反解（brief #344）：多一个/少一个都必须红；规格漂移时期望集必须跟着变
#       ㉛–㉟ 观测对象归因（brief #319/#342）：
#              P2 判据自证（brief #354）：直接调断言函数，喂合规/不合规产物各一份 ⇒ 见 ㊳
#       ㉛–㉟ 观测对象归因（brief #319/#342）：旧构建产物 ⇒ 全 NOT-RUN（真二进制时退出码 3）；新鲜 ⇒ 不降级；
#              AC-30 双入口：两端一致 ⇒ PASS / MCP 级别写错 ⇒ FAIL / 多一个推理工具 ⇒ FAIL /
#              入口未上岗 ⇒ NOT-RUN（不折算 PASS）
set -u
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
acc="$(cd "${here}/.." && pwd)"
repo="$(cd "${acc}/../.." && pwd)"
stub="${here}/stub-onto.py"
chmod +x "${stub}"
fails=0
# ⑳–㉓ 用：受控的 release/debug 形态替身与受控 BENCH.md（落在临时目录，不污染仓库）
seltmp="$(mktemp -d "${TMPDIR:-/tmp}/onto-acc-selftest.XXXXXX")"
trap 'rm -rf "${seltmp}"' EXIT

run_case() { # $1=label $2=expect_grep $3..=args
  local label="$1" expect="$2"; shift 2
  local outp rc
  outp="$(ONTO_BIN="${stub}" python3 "${acc}/check.py" "$@" 2>&1)"; rc=$?
  if grep -q -- "${expect}" <<<"${outp}"; then
    echo "  ok   ${label}（命中 ${expect}, exit=${rc}）"
  else
    echo "  RED  ${label}（未命中 ${expect}, exit=${rc}）"
    sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
    fails=$((fails+1))
  fi
}

echo "== ① 控制组：替身 + 正确判据 ⇒ 必须 PASS（否则说明判据天生红，证红无意义）"
run_case "AC-01 控制组" "PASS=1" --case AC-01
echo "== ② 突变：期望退出码 1 → 0 ⇒ 必须 FAIL"
run_case "AC-01 exit 突变" "FAIL=1" --case AC-01 --mutate 'AC-01:exit=eq:0'
echo "== ③ 突变：期望诊断码改成不存在的码 ⇒ 必须 FAIL"
run_case "AC-03 诊断码突变" "FAIL=1" --case AC-03 --mutate 'AC-03:codes_present=ONTO-CARD-999'
echo "== ④ 二进制缺失 ⇒ 必须 NOT-RUN 且退出码 3（NOT-RUN 不折算 PASS）"
outp="$(ONTO_BIN=/nonexistent/onto python3 "${acc}/check.py" --case AC-01 --no-binary 2>&1)"; rc=$?
if grep -q "NOT-RUN=1" <<<"${outp}" && grep -q "PASS=0" <<<"${outp}" && [ "${rc}" -eq 3 ]; then
  echo "  ok   缺二进制 ⇒ NOT-RUN=1 PASS=0 exit=3"
else
  echo "  RED  缺二进制时判定不正确（exit=${rc}）"
  sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑤ AC-05 控制组：替身 + 裁决 18 口径（subject 非空 + span 落断言行）⇒ 必须 PASS"
run_case "AC-05 控制组" "PASS=1" --case AC-05
echo "== ⑥ 机读尾缀（裁决 15）：替身带 ' | path=' ⇒ AC-04 必须 PASS（证明只解析尾缀也能绿）"
run_case "AC-04 控制组" "PASS=1" --case AC-04
echo "== ⑦ 缺机读尾缀 ⇒ AC-04 必须 FAIL（证明判据没改松：不接受"从自由文本里猜路径"）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_NO_CYCLE_PATH=1 python3 "${acc}/check.py" --case AC-04 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "机读尾缀" <<<"${outp}"; then
  echo "  ok   缺尾缀 ⇒ FAIL=1 exit=1（报「message 缺 03 §3.2 机读尾缀」）"
else
  echo "  RED  缺尾缀时判定不正确（exit=${rc}）"
  sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑧ AC-07 控制组：替身 + 正确往返（五类计数全等）⇒ 必须 PASS"
run_case "AC-07 控制组" "PASS=1" --case AC-07
echo "== ⑨ 有损往返（properties/assertions 归零）⇒ AC-07 必须 FAIL=1 且点名「五类计数不等」"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_LOSSY=1 python3 "${acc}/check.py" --case AC-07 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "五类计数不等" <<<"${outp}" \
   && grep -q "properties 11→0" <<<"${outp}" && grep -q "assertions 2→0" <<<"${outp}"; then
  echo "  ok   有损往返 ⇒ FAIL=1 exit=1（报 properties 11→0 与 assertions 2→0）"
else
  echo "  RED  有损往返时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi
echo "== ⑩ 回读少报一类计数（缺 properties）⇒ AC-07 必须 FAIL（缺项不按 0、不许跳过）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_DROP_COUNT_KEY=properties python3 "${acc}/check.py" --case AC-07 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "缺五类计数中的" <<<"${outp}"; then
  echo "  ok   缺一类计数 ⇒ FAIL=1 exit=1（报「缺五类计数中的」）"
else
  echo "  RED  缺一类计数时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo
echo "== ⑪ P1 控制组：替身确定性渲染 ⇒ AC-09 必须 PASS（证明 sha_equal 不是天生红）"
run_case "AC-09 控制组" "PASS=1" --case AC-09

echo "== ⑫ P1 变红：两次渲染带不同 nonce ⇒ AC-09 必须 FAIL 且点名「两次产物 SHA-256 不同」"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_NONDETERMINISTIC=1 python3 "${acc}/check.py" --case AC-09 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "两次产物 SHA-256 不同" <<<"${outp}"; then
  echo "  ok   非确定性渲染 ⇒ FAIL=1 exit=1（报「两次产物 SHA-256 不同」）"
else
  echo "  RED  非确定性渲染时判定不正确（exit=${rc}）"
  sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑬ P1 变红：产物里带当前时间 ⇒ AC-09 必须 FAIL 且点名确定性输出禁止集"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_LEAK_TIMESTAMP=1 python3 "${acc}/check.py" --case AC-09 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "iso_datetime" <<<"${outp}"; then
  echo "  ok   产物带时间戳 ⇒ FAIL=1 exit=1（报 iso_datetime 命中）"
else
  echo "  RED  产物带时间戳时判定不正确（exit=${rc}）"
  sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑭ P1 变红：查询行序倒置 ⇒ AC-06 必须 FAIL 且点名「行序不是按 ID 升序」"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_UNSORTED=1 python3 "${acc}/check.py" --case AC-06 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "行序不是按 ID 升序" <<<"${outp}"; then
  echo "  ok   行序倒置 ⇒ FAIL=1 exit=1（报「行序不是按 ID 升序」）"
else
  echo "  RED  行序倒置时判定不正确（exit=${rc}）"
  sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑮ P1 控制组：替身 MCP 五工具 ⇒ AC-12 必须 PASS"
run_case "AC-12 控制组" "PASS=1" --case AC-12

echo "== ⑯ P1 变红：MCP 多一个工具 ⇒ AC-12 必须 FAIL 且 detail 里列出「多=」差集"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_MCP_SIX_TOOLS=1 python3 "${acc}/check.py" --case AC-12 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "多=\['extra'\]" <<<"${outp}"; then
  echo "  ok   多一个工具 ⇒ FAIL=1 exit=1（差集 多=['"'"'extra'"'"']）"
else
  echo "  RED  多一个工具时判定不正确（exit=${rc}）"
  sed -n '1,140p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑯b P1 变红：工具面**少一个** ⇒ AC-12 必须 FAIL 且点名缺哪个（brief #344）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_MCP_DROP_TOOL=owl_diff python3 "${acc}/check.py" --case AC-12 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "缺=\['owl_diff'\]" <<<"${outp}"; then
  echo "  ok   少一个工具 ⇒ FAIL=1 exit=1（差集 缺=['"'"'owl_diff'"'"']）"
else
  echo "  RED  少一个工具时判定不正确（exit=${rc}）"
  sed -n '1,140p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑯c AC-12 的期望集**确实来自规格**：受控规格删掉 owl_diff 一行（等式同步改 11）⇒ 同一个缺工具的替身反而不红"
# 期望集若还是「抄写值」，改规格不会改变判定；只有真反解时才跟着规格走。
spec2="${seltmp}/03-drift.md"
python3 - "${repo}/03-接口与命令.md" "${spec2}" <<'PY2'
import re, sys
src, dst = sys.argv[1], sys.argv[2]
t = open(src, encoding="utf-8").read()
t2 = t.replace("| `owl_diff` | `base`、`ours` | `{added, removed}` 公理列表（顺序确定） |\n", "")
assert t2 != t, "受控规格的漂移构造失败（owl_diff 行没找到）"
t2 = t2.replace("原有 5 + OWL 7 = **12**", "原有 5 + OWL 6 = **11**")
t2 = t2.replace("**OWL 2 七工具**", "**OWL 2 六工具**")
open(dst, "w", encoding="utf-8").write(t2)
PY2
outp="$(ONTO_ACCEPTANCE_SPEC_03="${spec2}" ONTO_BIN="${stub}" ONTO_STUB_MCP_DROP_TOOL=owl_diff \
        python3 "${acc}/check.py" --case AC-12 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && [ "${rc}" -eq 4 ] && grep -q "OWL 6" <<<"${outp}"; then
  echo "  ok   规格与实现同步漂移 ⇒ PASS=1（报 OWL 6；证明期望集是解析出来的，不是抄写的）"
else
  echo "  RED  受控规格下判定不正确（exit=${rc}）"
  sed -n '1,140p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑰ P1 控制组：替身产出**正确转义**的恶意标识符 DDL ⇒ AC-08 必须 PASS"
run_case "AC-08 控制组" "PASS=1" --case AC-08

echo "== ⑱ P1 变红：引号提前闭合、注入真被执行 ⇒ AC-08 必须 FAIL 且点名「注入被执行」"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_SQL_INJECT=1 python3 "${acc}/check.py" --case AC-08 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "注入被执行" <<<"${outp}"; then
  echo "  ok   注入被执行 ⇒ FAIL=1 exit=1（报「注入被执行」）"
else
  echo "  RED  注入被执行时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ⑲ P1 变红：恶意名被截断（表数对得上、无注入表）⇒ AC-08 必须 FAIL 且点名「整串标识符」"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_SQL_TRUNCATE=1 python3 "${acc}/check.py" --case AC-08 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "整串标识符 红" <<<"${outp}"; then
  echo "  ok   标识符被截断 ⇒ FAIL=1 exit=1（报「④ 整串标识符 红」）"
else
  echo "  RED  标识符被截断时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi
echo "== ⑳ P1 控制组：AC-14 超限但 BENCH.md **已声明** ⇒ 必须 PASS，且必须打印一行醒目 WARN（实测/目标/倍数）"
# release 形态的替身 + 受控 BENCH.md：数字来自真进程墙钟（ONTO_STUB_SLEEP_MS），不伪造 ctx.bench。
sel_release="${seltmp}/release/onto"
sel_debug="${seltmp}/debug/onto"
mkdir -p "$(dirname "${sel_release}")" "$(dirname "${sel_debug}")"
cp "${stub}" "${sel_release}"; cp "${stub}" "${sel_debug}"; chmod +x "${sel_release}" "${sel_debug}"
cat > "${seltmp}/BENCH.declared.md" <<'MD'
## 二、六组场景

| # | 场景 | 判定 |
|---|---|---|
| 3 | 路径查询 | **超限 1.39×**（原因见 §五，目标未改） |

## 五、超限项

原因：冷加载占 81%。
影响：每次 query 多付 0.57 s。
后续处理：进程内复用图，压到 135 ms。
MD
cat > "${seltmp}/BENCH.undeclared.md" <<'MD'
## 二、六组场景

| # | 场景 | 判定 |
|---|---|---|
| 3 | 路径查询 | **PASS**（余量 3×） |
MD
cat > "${seltmp}/BENCH.incomplete.md" <<'MD'
## 二、六组场景

| # | 场景 | 判定 |
|---|---|---|
| 3 | 路径查询 | **超限 1.39×** |
MD
outp="$(ONTO_BIN="${sel_release}" ONTO_STUB_SLEEP_MS=700 ONTO_BENCH_MD="${seltmp}/BENCH.declared.md" \
        python3 "${acc}/check.py" --case AC-14 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && grep -q "FAIL=0" <<<"${outp}" \
   && grep -q "WARN ⚠ 超限但已按 04 §9.2 声明，判 PASS" <<<"${outp}" \
   && grep -Eq "实测 [0-9]+\.[0-9] ms / 目标 500 ms = [0-9]+\.[0-9]{2}×" <<<"${outp}"; then
  echo "  ok   超限且已声明 ⇒ PASS=1 FAIL=0 且打 WARN（实测/目标/倍数齐全）"
else
  echo "  RED  超限且已声明时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉑ P1 变红：AC-14 超限且 BENCH.md **未声明** ⇒ 必须 FAIL（不许靠沉默过关）"
outp="$(ONTO_BIN="${sel_release}" ONTO_STUB_SLEEP_MS=700 ONTO_BENCH_MD="${seltmp}/BENCH.undeclared.md" \
        python3 "${acc}/check.py" --case AC-14 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "超限且未按 04 §9.2 声明 ⇒ FAIL" <<<"${outp}" \
   && grep -q "超限标记" <<<"${outp}" && ! grep -q "WARN ⚠" <<<"${outp}"; then
  echo "  ok   超限未声明 ⇒ FAIL=1 exit=1（报「超限且未声明」+ 缺超限标记，且无 WARN）"
else
  echo "  RED  超限未声明时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉒ P1 变红：声明了「超限」但没写原因/影响/后续 ⇒ 必须 FAIL（声明不全也不算过）"
outp="$(ONTO_BIN="${sel_release}" ONTO_STUB_SLEEP_MS=700 ONTO_BENCH_MD="${seltmp}/BENCH.incomplete.md" \
        python3 "${acc}/check.py" --case AC-14 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "声明不全" <<<"${outp}" \
   && grep -q "原因/归因" <<<"${outp}" && grep -q "后续处理" <<<"${outp}"; then
  echo "  ok   声明不全 ⇒ FAIL=1 exit=1（缺原因/影响/后续均点名）"
else
  echo "  RED  声明不全时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉓ 控制组：**debug** 构建超限且未声明 ⇒ 只记录不比对（PASS，且不打 WARN）——现状保留"
outp="$(ONTO_BIN="${sel_debug}" ONTO_STUB_SLEEP_MS=700 ONTO_BENCH_MD="${seltmp}/BENCH.undeclared.md" \
        python3 "${acc}/check.py" --case AC-14 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && grep -q "非 release 构建：仅记录" <<<"${outp}" && ! grep -q "WARN ⚠" <<<"${outp}"; then
  echo "  ok   debug 只记录 ⇒ PASS=1（报「非 release 构建：仅记录」，无 WARN）"
else
  echo "  RED  debug 口径判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo
echo "== ㉔ 新增控制组：替身三约束谓词罐头 ⇒ AC-19/20/21 各自必须 PASS（证明判据不是天生红）"
run_case "AC-19 控制组" "PASS=1" --case AC-19
run_case "AC-20 控制组" "PASS=1" --case AC-20
run_case "AC-21 控制组" "PASS=1" --case AC-21

echo "== ㉕ 新增变红：AC-19 期望码改错 ⇒ 必须 FAIL（改期望码）"
run_case "AC-19 诊断码突变" "FAIL=1" --case AC-19 --mutate 'AC-19:codes_present=ONTO-TYPE-999'

echo "== ㉖ 新增变红：AC-19 期望退出码 1 → 0 ⇒ 必须 FAIL（改期望退出码）"
run_case "AC-19 exit 突变" "FAIL=1" --case AC-19 --mutate 'AC-19:exit=eq:0'

echo "== ㉗ 新增变红：unique 只列一个冲突实体 ⇒ AC-20 必须 FAIL 且点名缺哪个标识（去掉冲突标识）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_CONSTRAINT_DROP_ID=1 python3 "${acc}/check.py" --case AC-20 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "标识符 'ST-002' 不在 message 里" <<<"${outp}"; then
  echo "  ok   只列一个冲突实体 ⇒ FAIL=1 exit=1（点名缺 ST-002）"
else
  echo "  RED  去掉冲突标识时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉘ 新增变红：require 只报约束名、不报字段名 ⇒ AC-19 必须 FAIL（字段名不得靠约束名子串蒙混）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_CONSTRAINT_DROP_FIELD=1 python3 "${acc}/check.py" --case AC-19 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "标识符 'capacity' 不在 message 里" <<<"${outp}"; then
  echo "  ok   只报约束名 ⇒ FAIL=1 exit=1（报 capacity 不在 message 里）"
else
  echo "  RED  字段名缺失时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉙ 新增变红：range 只写实际值、不写边界值 ⇒ AC-21 必须 FAIL 且点名边界数值"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_CONSTRAINT_NO_BOUND=1 python3 "${acc}/check.py" --case AC-21 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "message 里没有" <<<"${outp}" \
   && grep -q "'100'" <<<"${outp}"; then
  echo "  ok   不写边界值 ⇒ FAIL=1 exit=1（报 message 里没有边界数值 ['100']）"
else
  echo "  RED  不写边界值时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉚ 新增控制组：未分组/P0/P1/新增 三态拆分必须打印（总数变绿不得掩盖单条失守）"
outp="$(ONTO_BIN="${stub}" python3 "${acc}/check.py" --case AC-19 --case AC-20 --case AC-21 2>&1)"; rc=$?
if grep -q "分组三态（PASS/FAIL/NOT-RUN）: 新增 3/0/0" <<<"${outp}"; then
  echo "  ok   分组三态行存在：新增 3/0/0（exit=${rc}）"
else
  echo "  RED  分组三态行缺失或不对（exit=${rc}）"
  sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo
echo "== ㉛ 观测对象归因：二进制比最新源码**旧**（旧构建产物）⇒ 必须全记 NOT-RUN、原判保留、不当通过"
# 受控假仓库：<fakeroot>/target/debug/onto（旧）+ <fakeroot>/crates/**（新）。
# 不碰仓库里的 target/：这条自证只验证「判据会不会因为这个事实降级」。
fakeroot="${seltmp}/fakeroot"
mkdir -p "${fakeroot}/target/debug" "${fakeroot}/crates/demo/src"
cp "${stub}" "${fakeroot}/target/debug/onto"; chmod +x "${fakeroot}/target/debug/onto"
echo '[package]' > "${fakeroot}/crates/demo/Cargo.toml"
echo '// newer than the binary' > "${fakeroot}/crates/demo/src/lib.rs"
touch -t 202601010101 "${fakeroot}/target/debug/onto"   # 二进制：一年前
outp="$(ONTO_BIN="${fakeroot}/target/debug/onto" ONTO_ACCEPTANCE_SRC_ROOT="${fakeroot}" \
        python3 "${acc}/check.py" --case AC-01 2>&1)"; rc=$?
# 替身（ONTO-TEST-DOUBLE）⇒ SELFTEST-ONLY 退出码 4；与 ④ 的 3 是同一语义（NOT-RUN 不折算 PASS）。
if grep -q "NOT-RUN=1" <<<"${outp}" && grep -q "PASS=0" <<<"${outp}" && [ "${rc}" -eq 4 ] \
   && grep -q "旧构建产物" <<<"${outp}" && grep -q "降为 NOT-RUN" <<<"${outp}" \
   && grep -q "原本的判定" <<<"${outp}"; then
  echo "  ok   旧产物 ⇒ NOT-RUN=1 PASS=0 exit=4（SELFTEST-ONLY；报「旧构建产物」+ 降级对照）"
else
  echo "  RED  旧产物时判定不正确（exit=${rc}）"
  sed -n '1,160p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉜ 控制组：二进制比源码新 ⇒ 不降级，AC-01 仍然 PASS（证明这道门不是天生红）"
touch "${fakeroot}/target/debug/onto"
outp="$(ONTO_BIN="${fakeroot}/target/debug/onto" ONTO_ACCEPTANCE_SRC_ROOT="${fakeroot}" \
        python3 "${acc}/check.py" --case AC-01 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && grep -q "判定：新鲜" <<<"${outp}" && ! grep -q "降为 NOT-RUN" <<<"${outp}"; then
  echo "  ok   新鲜产物 ⇒ PASS=1（报「判定：新鲜」，无降级）"
else
  echo "  RED  新鲜产物时误降级（exit=${rc}）"
  sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉜b 真二进制 + mtime 改早 ⇒ 必须 NOT-RUN 且退出码 **3**（brief #342 的负例）"
# 用**真二进制**（不是替身）才能测到 3 与 4 的区别：3 = 「有 FAIL 或 NOT-RUN 的真实跑」，
# 4 = SELFTEST-ONLY（喂的是替身）。替身上永远拿不到 3，所以这条必须吃真构建产物。
realfake="${seltmp}/realfake"
mkdir -p "${realfake}/target/release" "${realfake}/target/debug" "${realfake}/crates/demo/src"
realbin=""
for c in "${repo}/target/release/onto" "${repo}/target/debug/onto"; do
  [ -x "${c}" ] && { realbin="${c}"; break; }
done
if [ -z "${realbin}" ]; then
  echo "  RED  没有可用的真二进制（先 cargo build --release）：这条负例测不到 rc=3"
  fails=$((fails+1))
else
  cp "${realbin}" "${realfake}/target/release/onto"
  cp "${realbin}" "${realfake}/target/debug/onto"
  printf '[package]\n' > "${realfake}/crates/demo/Cargo.toml"
  printf '// 比 release 产物新、比 debug 产物旧\n' > "${realfake}/crates/demo/src/lib.rs"
  # 源码 = now-1h；release 产物 = now-3h（陈旧）；debug 产物 = now（新鲜，但**不得**被静默采用）
  python3 - "${realfake}" <<'PY2'
import os, sys, time
root, now = sys.argv[1], time.time()
for rel, off in (("crates/demo/Cargo.toml", -3600), ("crates/demo/src/lib.rs", -3600),
                 ("target/release/onto", -10800), ("target/debug/onto", 0)):
    p = os.path.join(root, rel)
    os.utime(p, (now + off, now + off))
PY2
  outp="$(ONTO_BIN="${realfake}/target/release/onto" ONTO_ACCEPTANCE_SRC_ROOT="${realfake}" \
          python3 "${acc}/check.py" --case AC-01 2>&1)"; rc=$?
  if [ "${rc}" -eq 3 ] && grep -q "NOT-RUN=1" <<<"${outp}" && grep -q "PASS=0" <<<"${outp}" \
     && grep -q "二进制陈旧" <<<"${outp}" && grep -q "cargo build --release" <<<"${outp}" \
     && grep -q "原本的判定" <<<"${outp}"; then
    echo "  ok   真二进制陈旧 ⇒ NOT-RUN=1 PASS=0 exit=3（报「二进制陈旧」+ 重建命令 + 原判保留）"
  else
    echo "  RED  真二进制陈旧时判定不正确（exit=${rc}）"
    sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
    fails=$((fails+1))
  fi
  # 同一次跑里：debug 候选是新鲜的，但既然 release 优先，就**不得**换用它（换了就是把结论
  # 建在一份我们没声明要用的构建上）。
  if grep -q "候选   : target/release/onto .*陈旧" <<<"${outp}" \
     && grep -q "候选   : target/debug/onto .*新鲜" <<<"${outp}" \
     && grep -q "binary : .*/target/release/onto" <<<"${outp}"; then
    echo "  ok   报告头同时打印两个候选，且未静默降级到（更新鲜的）debug"
  else
    echo "  RED  报告头缺失候选/降级信息"
    sed -n '1,20p' <<<"${outp}" | sed 's/^/       /'
    fails=$((fails+1))
  fi
fi

echo "== ㉝ AC-30 控制组：两端同源（同一套库函数 ⇒ 同一诊断三元组集合）⇒ 必须 PASS"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_OWL=1 python3 "${acc}/check.py" --case AC-30 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && grep -q "两端诊断三元组有序集合相同" <<<"${outp}"; then
  echo "  ok   双入口同源 ⇒ PASS=1（报「两端诊断三元组有序集合相同」，exit=${rc}）"
else
  echo "  RED  双入口同源时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉞ AC-30 变红：MCP 侧把一条诊断的级别写错（码相同、条数相同、subject 相同）⇒ 必须 FAIL"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_OWL=1 ONTO_STUB_OWL_MCP_DIVERGES=1 \
        python3 "${acc}/check.py" --case AC-30 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "两端诊断集合不同" <<<"${outp}"; then
  echo "  ok   两端分叉 ⇒ FAIL=1 exit=1（报「两端诊断集合不同」，码/条数都对得上也能红）"
else
  echo "  RED  两端分叉时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㉟ AC-30 变红：MCP 多挂一个推理工具 owl_reason ⇒ 必须 FAIL（NG-01）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_OWL=1 ONTO_STUB_OWL_EXTRA_REASONING=1 \
        python3 "${acc}/check.py" --case AC-30 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "无推理工具 红" <<<"${outp}"; then
  echo "  ok   多一个推理工具 ⇒ FAIL=1 exit=1（报「无推理工具 红」）"
else
  echo "  RED  推理工具存在时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊱ AC-30 未上岗（MCP 没有 owl_* 工具）⇒ 必须 NOT-RUN 且退出码 3（不折算 PASS）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_NO_OWL=1 python3 "${acc}/check.py" --case AC-30 2>&1)"; rc=$?
if grep -q "NOT-RUN=1" <<<"${outp}" && [ "${rc}" -eq 4 ] && grep -q "MCP 工具面没接完" <<<"${outp}"; then
  echo "  ok   工具面未接 ⇒ NOT-RUN=1 exit=4（SELFTEST-ONLY；报「MCP 工具面没接完」）"
else
  echo "  RED  未上岗时判定不正确（exit=${rc}）"
  sed -n '1,160p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊱b AC-30 变红：MCP 的 format 枚举里删掉一个格式（能力面不同源）⇒ 必须 FAIL"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_OWL=1 ONTO_STUB_OWL_FMT_DROP=owlxml \
        python3 "${acc}/check.py" --case AC-30 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "MCP owl_export 缺" <<<"${outp}"; then
  echo "  ok   少一个格式 ⇒ FAIL=1 exit=1（detail 点名差集：MCP owl_export 缺 ['owlxml']）"
else
  echo "  RED  格式面不同源时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊱c AC-30 变红：CLI 不认文档里有的一个格式（另一侧不同源）⇒ 必须 FAIL"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_OWL=1 ONTO_STUB_OWL_FMT_CLI_DROP=owlxml \
        python3 "${acc}/check.py" --case AC-30 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && grep -q "CLI 不认 \['owlxml'\]" <<<"${outp}"; then
  echo "  ok   CLI 缺一个格式 ⇒ FAIL=1（detail 点名：CLI 不认 ['owlxml']）"
else
  echo "  RED  CLI 侧格式缺失时判定不正确（exit=${rc}）"
  sed -n '1,200p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊲ 缺用例的 AC 必须现身（删一个 case 文件 ⇒ 覆盖率报缺口 + NOT-RUN，不折算 PASS）"
mv "${acc}/cases/ac01.py" "${acc}/cases/.ac01.py.hidden"
outp="$(ONTO_BIN="${stub}" python3 "${acc}/check.py" 2>&1)"; rc=$?  # 全量跑：覆盖率只在全量模式判定
mv "${acc}/cases/.ac01.py.hidden" "${acc}/cases/ac01.py"
if grep -q "覆盖率:" <<<"${outp}" && grep -q "AC-01" <<<"${outp}" && grep -q "NOT-RUN=[1-9]" <<<"${outp}"; then
  echo "  ok   缺用例 ⇒ 覆盖率列出 AC-01 且 NOT-RUN>0（exit=${rc}；删用例不会让报告更好看）"
else
  echo "  RED  缺用例未被发现（exit=${rc}）—— 删掉用例文件报告会变绿，这是最危险的假绿"
  sed -n '1,80p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊳ P2 判据自证：直接调断言函数，喂合规/不合规产物各一份（brief #354）"
if python3 "${here}/p2checks.py" > "${seltmp}/p2checks.log" 2>&1; then
  echo "  ok   $(tail -1 "${seltmp}/p2checks.log")"
else
  echo "  RED  P2 判据自证不通过（下面是被判红的项）"
  grep "RED" "${seltmp}/p2checks.log" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊴ AC-18 控制组：--adapter stub 与默认（file）同语义 ⇒ 必须 PASS（brief #437）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_ADAPTER=1 python3 "${acc}/check.py" --case AC-18 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && [ "${rc}" -eq 4 ] \
   && grep -q "产物逐字节相同、诊断三元组相同" <<<"${outp}" \
   && grep -q "规格取值全认、规格外必拒且列出可用值" <<<"${outp}"; then
  echo "  ok   两条载入路径同语义 ⇒ PASS=1（exit=${rc}；入口面与产物面都报了结论）"
else
  echo "  RED  AC-18 控制组不正确（exit=${rc}）"
  sed -n '/AC-18 适配器/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊴b AC-18 变红：stub 路径**多报一条诊断**（适配器改了语义）⇒ 必须 FAIL"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_ADAPTER=1 ONTO_STUB_ADAPTER_EXTRA_DIAG=1 \
        python3 "${acc}/check.py" --case AC-18 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "诊断集合不同：stub" <<<"${outp}"; then
  echo "  ok   适配器多报一条诊断 ⇒ FAIL=1 exit=1（detail 列出仅 stub 有的那一条）"
else
  echo "  RED  stub 路径多一条诊断时未被抓红（exit=${rc}）"
  sed -n '/AC-18 适配器/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊴c AC-18 变红：stub 路径**产物字节不同**（两条路径不再逐字节相同）⇒ 必须 FAIL"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_ADAPTER=1 ONTO_STUB_ADAPTER_BYTES_DIFF=1 \
        python3 "${acc}/check.py" --case AC-18 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && grep -q "产物与 S1 不同" <<<"${outp}"; then
  echo "  ok   产物字节不同 ⇒ FAIL=1（detail 给出两侧 sha256 前 16 位与字节数）"
else
  echo "  RED  产物字节不同时未被抓红（exit=${rc}）"
  sed -n '/AC-18 适配器/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊴d AC-18 变红：**什么适配器名都认**（R3 的用法错判据失效）⇒ 必须 FAIL"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_ADAPTER=1 ONTO_STUB_ADAPTER_ACCEPT_ANY=1 \
        python3 "${acc}/check.py" --case AC-18 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && grep -q "接受了规格里没有的适配器" <<<"${outp}"; then
  echo "  ok   接受规格外取值 ⇒ FAIL=1（入口面判红：取值域不受规格约束）"
else
  echo "  RED  接受规格外取值时未被抓红（exit=${rc}）"
  sed -n '/AC-18 适配器/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊴e AC-18 规格漂移：05 里 --adapter 只剩 file ⇒ 期望集必须跟着变（不写死 stub）"
spec5="${seltmp}/05-adapter-file-only.md"
python3 - "${repo}/05-追踪矩阵与路线图.md" "${spec5}" <<'PY3'
import sys
src, dst = sys.argv[1], sys.argv[2]
t = open(src, encoding="utf-8").read()
new = t.replace("--adapter <file\\|stub>", "--adapter <file>")
assert new != t, "受控规格未改动：05 里没有 `--adapter <file|stub>` 声明"
open(dst, "w", encoding="utf-8").write(new)
PY3
outp="$(ONTO_ACCEPTANCE_SPEC_05="${spec5}" ONTO_BIN="${stub}" ONTO_STUB_ADAPTER=1 \
        python3 "${acc}/check.py" --case AC-18 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && grep -q "文档05={file}" <<<"${outp}"; then
  echo "  ok   受控规格（只剩 file）下仍 PASS=1 且报「文档05={file}」（期望集是解析出来的）"
else
  echo "  RED  规格漂移时期望集没跟着变（exit=${rc}）"
  sed -n '/AC-18 适配器/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊵ AC-29c 控制组：OWL 语义层互等（裁判 = ROBOT 替身演「identical」）⇒ 必须 PASS（brief #448）"
fakejava="${here}/fake-robot-java.py"
chmod +x "${fakejava}"
stubjar="${seltmp}/robot-stub.jar"
: > "${stubjar}"
outp="$(ONTO_BIN="${stub}" ONTO_ACCEPTANCE_JAVA="${fakejava}" ONTO_ACCEPTANCE_ROBOT_JAR="${stubjar}" \
        python3 "${acc}/check.py" --case AC-29c 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && [ "${rc}" -eq 4 ] \
   && grep -q "Ontologies are identical" <<<"${outp}" \
   && grep -q "自证能红" <<<"${outp}" && grep -q "报出 [1-9]" <<<"${outp}"; then
  echo "  ok   6 个样本全部 identical + 自证能红一组（exit=${rc}；裁判身份与版本都打进 detail）"
else
  echo "  RED  AC-29c 控制组不正确（exit=${rc}）"
  sed -n '/AC-29c/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊵b AC-29c 变红：裁判报出差异公理 ⇒ 必须 FAIL（判据不是恒真谓词）"
outp="$(ONTO_BIN="${stub}" ONTO_ACCEPTANCE_JAVA="${fakejava}" ONTO_ACCEPTANCE_ROBOT_JAR="${stubjar}" \
        ONTO_STUB_ROBOT_FORCE_DIFF=1 python3 "${acc}/check.py" --case AC-29c 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "OWL 语义层不等" <<<"${outp}" \
   && grep -q "不许拿校准洗白" <<<"${outp}"; then
  echo "  ok   语义层不等 ⇒ FAIL=1 exit=1（detail 列差异公理条数与原文；校准不洗白）"
else
  echo "  RED  语义层不等时未被抓红（exit=${rc}）"
  sed -n '/AC-29c/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊵c AC-29c 缺裁判：robot.jar 不在 ⇒ 必须 NOT-RUN 并写明缺什么（不折算 PASS）"
outp="$(ONTO_BIN="${stub}" ONTO_ACCEPTANCE_JAVA="${fakejava}" \
        ONTO_ACCEPTANCE_ROBOT_JAR="${seltmp}/no-such-robot.jar" \
        python3 "${acc}/check.py" --case AC-29c 2>&1)"; rc=$?
if grep -q "NOT-RUN=1" <<<"${outp}" && grep -q "PASS=0" <<<"${outp}" && [ "${rc}" -eq 4 ] \
   && grep -q "缺 ROBOT 裁判" <<<"${outp}"; then
  echo "  ok   缺 jar ⇒ NOT-RUN=1 PASS=0 exit=${rc}（报文点名 robot.jar 与「不入库」这个事实）"
else
  echo "  RED  缺 jar 时判定不正确（exit=${rc}）"
  sed -n '/AC-29c/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊵d AC-29c 缺 JVM：java 不可用 ⇒ 必须 NOT-RUN 且点名 java（与缺 jar 分开说）"
outp="$(ONTO_BIN="${stub}" ONTO_ACCEPTANCE_JAVA="${seltmp}/no-such-java" \
        ONTO_ACCEPTANCE_ROBOT_JAR="${stubjar}" \
        python3 "${acc}/check.py" --case AC-29c 2>&1)"; rc=$?
if grep -q "NOT-RUN=1" <<<"${outp}" && [ "${rc}" -eq 4 ] && grep -q "缺 java" <<<"${outp}"; then
  echo "  ok   缺 java ⇒ NOT-RUN=1 exit=${rc}（受控覆盖不回落，否则这一组在本机永远绿）"
else
  echo "  RED  缺 java 时判定不正确（exit=${rc}）"
  sed -n '/AC-29c/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊶ AC-35 控制组：watch 替身按规格 emit（变了才写 / 原子 / manifest 对得上）⇒ 必须 PASS（brief #455）"
outp="$(ONTO_BIN="${stub}" python3 "${acc}/check.py" --case AC-35 2>&1)"; rc=$?
if grep -q "PASS=1" <<<"${outp}" && [ "${rc}" -eq 4 ] \
   && grep -q "全部一字未变" <<<"${outp}" \
   && grep -q "无 0 字节、无半截、无缺失" <<<"${outp}" \
   && grep -q "与 manifest 一致" <<<"${outp}"; then
  echo "  ok   5 步全 PASS=1（exit=${rc}；未变零写入 / 原子读 / manifest sha256 都对上了）"
else
  echo "  RED  AC-35 控制组不正确（exit=${rc}）"
  sed -n '/AC-35 watch/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊶b AC-35 变红：模型未变也写（不是「写了同样内容」，是 mtime 真变）⇒ 必须 FAIL"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_WATCH_WRITE_ALWAYS=1 python3 "${acc}/check.py" --case AC-35 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "mtime 变了" <<<"${outp}"; then
  echo "  ok   未变也写 ⇒ FAIL=1 exit=1（detail 点名哪个文件 mtime 变了；「写了同样内容」也算违背）"
else
  echo "  RED  未变也写时未被抓红（exit=${rc}）"
  sed -n '/AC-35 watch/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊶c AC-35 变红：非原子写（先截断再分两段写）⇒ 必须 FAIL（读者会看到 0 字节/半截）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_WATCH_NONATOMIC=1 python3 "${acc}/check.py" --case AC-35 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "读到半截" <<<"${outp}"; then
  echo "  ok   非原子写 ⇒ FAIL=1 exit=1（detail 列违规种类；有改写压力才抓得到）"
else
  echo "  RED  非原子写时未被抓红（exit=${rc}）"
  sed -n '/AC-35 watch/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊶d AC-35 变红：manifest 的 sha256 与文件实际不符 ⇒ 必须 FAIL（manifest 不是装饰）"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_WATCH_MANIFEST_SHA_BAD=1 python3 "${acc}/check.py" --case AC-35 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "≠ 文件实际" <<<"${outp}"; then
  echo "  ok   manifest sha256 不对应 ⇒ FAIL=1 exit=1（detail 给出 manifest 值与文件实测值）"
else
  echo "  RED  manifest sha256 不对应时未被抓红（exit=${rc}）"
  sed -n '/AC-35 watch/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo "== ㊶e AC-35 变红：--emit 越界照收（ONTO-SEC-001 判据失效）⇒ 必须 FAIL"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_WATCH_SEC_ACCEPT=1 python3 "${acc}/check.py" --case AC-35 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "ONTO-SEC-001" <<<"${outp}" \
   && grep -q "竟然存在" <<<"${outp}"; then
  echo "  ok   越界照收 ⇒ FAIL=1 exit=1（既报缺 ONTO-SEC-001，又报越界目标竟然被写了）"
else
  echo "  RED  越界照收时未被抓红（exit=${rc}）"
  sed -n '/AC-35 watch/,/=> /p' <<<"${outp}" | sed 's/^/       /'
  fails=$((fails+1))
fi

echo
if [ "${fails}" -eq 0 ]; then
  echo "SELFTEST OK（57 组）: 判据会绿（控制组）也会红（突变 + 缺机读尾缀 + 有损往返 + 缺一类计数 + 非确定性渲染 + 产物带时间戳 + 行序倒置 + MCP 多一个/少一个工具 + 规格漂移时期望集跟着变 + SQL 注入/标识符截断 + AC-14 超限未声明/声明不全 + 约束谓词缺冲突标识/缺字段名/缺边界值 + 旧构建产物降级（真二进制 exit=3、不降级到 debug） + AC-30 两端分叉/多推理工具/格式面 CLI 或 MCP 少一个格式 + AC-18 stub 路径多一条诊断/产物字节不同/取值域不受规格约束 + AC-35 未变也写（mtime 变）/非原子写（读到半截）/manifest sha256 不对应/--emit 越界照收 + P2 新判据在合规/不合规产物上分别绿/红 + AC-29c 缺裁判（jar/java 分开说）时记 NOT-RUN 不折算 PASS），NOT-RUN 不折算 PASS。"
  exit 0
fi
echo "SELFTEST FAIL: ${fails} 项未达预期 —— 检查器不可信，不得上岗。"
exit 1
