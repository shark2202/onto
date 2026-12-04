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

echo "== ⑯ P1 变红：MCP 多一个工具 ⇒ AC-12 必须 FAIL 且点名「工具面是」"
outp="$(ONTO_BIN="${stub}" ONTO_STUB_MCP_SIX_TOOLS=1 python3 "${acc}/check.py" --case AC-12 2>&1)"; rc=$?
if grep -q "FAIL=1" <<<"${outp}" && [ "${rc}" -eq 1 ] && grep -q "工具面是" <<<"${outp}"; then
  echo "  ok   六工具 ⇒ FAIL=1 exit=1（报「工具面是」）"
else
  echo "  RED  六工具时判定不正确（exit=${rc}）"
  sed -n '1,120p' <<<"${outp}" | sed 's/^/       /'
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
if [ "${fails}" -eq 0 ]; then
  echo "SELFTEST OK: 判据会绿（控制组）也会红（突变 + 缺机读尾缀 + 有损往返 + 缺一类计数 + 非确定性渲染 + 产物带时间戳 + 行序倒置 + MCP 六工具 + SQL 注入/标识符截断 + AC-14 超限未声明/声明不全 + 约束谓词缺冲突标识/缺字段名/缺边界值），NOT-RUN 不折算 PASS。"
  exit 0
fi
echo "SELFTEST FAIL: ${fails} 项未达预期 —— 检查器不可信，不得上岗。"
exit 1
