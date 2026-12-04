#!/usr/bin/env bash
# onto 独立验收检查器 —— 入口。依赖只有 bash + python3(stdlib)，无第三方包。
#   bash tools/acceptance/run.sh                     # 跑 P0 八条 AC
#   bash tools/acceptance/run.sh --case AC-01        # 只跑一条
#   bash tools/acceptance/run.sh --mutate 'AC-01:exit=eq:0'   # 自证变红（判据改错必须红了）
#   bash tools/acceptance/run.sh --json              # 机器可读
# 退出码: 0=全部 PASS / 1=有 FAIL / 3=有 NOT-RUN 无 FAIL（不当通过）/ 4=SELFTEST-ONLY
set -u
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if ! command -v python3 >/dev/null 2>&1; then
  echo "check: 缺 python3（仅用 stdlib，无第三方依赖）" >&2
  exit 3
fi

exec python3 "${here}/check.py" "$@"
