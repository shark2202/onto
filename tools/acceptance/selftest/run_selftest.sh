#!/usr/bin/env bash
# 自证能变红 —— acceptance 上岗门槛。
# 四步：① 替身 + 正确判据 ⇒ PASS（证明判据不是天生红）
#       ② 把期望退出码改错（1 → 0）                 ⇒ 必须 FAIL
#       ③ 把期望诊断码改成不存在的码                 ⇒ 必须 FAIL
#       ④ 二进制缺失                                  ⇒ 必须 NOT-RUN 且退出码 3（不得折算 PASS）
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

echo
if [ "${fails}" -eq 0 ]; then
  echo "SELFTEST OK: 判据会绿（控制组）也会红（两处突变），NOT-RUN 不折算 PASS。"
  exit 0
fi
echo "SELFTEST FAIL: ${fails} 项未达预期 —— 检查器不可信，不得上岗。"
exit 1
