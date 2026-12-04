#!/usr/bin/env bash
# 自证能变红 —— acceptance 上岗门槛。
# 四步：① 替身 + 正确判据 ⇒ PASS（证明判据不是天生红）
#       ② 把期望退出码改错（1 → 0）                 ⇒ 必须 FAIL
#       ③ 把期望诊断码改成不存在的码                 ⇒ 必须 FAIL
#       ④ 二进制缺失                                  ⇒ 必须 NOT-RUN 且退出码 3（不得折算 PASS）
#       ⑤ AC-05 控制组（subject 非空 + span 落断言行）⇒ 必须 PASS
#       ⑥ 替身带 03 §3.2 机读尾缀                      ⇒ AC-04 必须 PASS
#       ⑦ 替身缺机读尾缀                              ⇒ AC-04 必须 FAIL（只认尾缀，不解析自由文本）
set -u
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
acc="$(cd "${here}/.." && pwd)"
repo="$(cd "${acc}/../.." && pwd)"
stub="${here}/stub-onto.py"
chmod +x "${stub}"
fails=0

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

echo
if [ "${fails}" -eq 0 ]; then
  echo "SELFTEST OK: 判据会绿（控制组）也会红（突变 + 缺机读尾缀 + 有损往返 + 缺一类计数 + 非确定性渲染 + 产物带时间戳 + 行序倒置 + MCP 六工具 + SQL 注入/标识符截断），NOT-RUN 不折算 PASS。"
  exit 0
fi
echo "SELFTEST FAIL: ${fails} 项未达预期 —— 检查器不可信，不得上岗。"
exit 1
