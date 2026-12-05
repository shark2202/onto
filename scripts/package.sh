#!/usr/bin/env bash
# onto 打包脚本 —— 单文件二进制 + 许可证清单 + 发布清单（02 §17、04 AC-13/AC-14、N-01/N-02/N-10）
#
# 产出（<dist>/onto-<version>-<target>/）：
#   onto          CLI release 二进制（LTO + strip + panic=abort，除系统库外无运行时依赖）
#   onto-mcp      MCP stdio 服务端（`onto mcp` 转发给它；两者必须在**同一目录**，见 crates/onto-cli 的查找顺序：
#                 ONTO_MCP_BIN → 与 onto 同目录 → PATH）
#   LICENSES.md   依赖许可证清单，从 cargo metadata 生成（N-10）
#   manifest.json 版本/平台/体积/sha256/依赖清单/Cargo.lock 哈希（无时间戳、无绝对路径）
#
# 判据（脚本自己会红）：
#   1. 构建离线完成（--offline，不访问网络）—— 断网构建 AC-13
#   2. 依赖许可证必须在允许清单内，出现 copyleft 或未知标识符即失败退出 1（N-10）
#   3. 两次装配逐字节相同（--verify-twice 时强制）—— 确定性 04 §9.1
#   4. 体积超过 02 §17 的 ~10 MB 目标时**不静默放过**：manifest 标 size_within_target=false，
#      并在产物内写 SIZE-EXCEEDED.md 要求写原因（R-14）
#
# 用法：
#   scripts/package.sh                    # 离线构建 + 装配到 target/dist/
#   scripts/package.sh --verify-twice     # 额外做一次装配并逐字节比对（确定性自检）
#   scripts/package.sh --out /tmp/pkg     # 指定输出目录
#   scripts/package.sh --no-build         # 复用已有 target/release/onto
#   scripts/package.sh --target <triple>  # 交叉构建（产物改指 target/<triple>/release，产物目录名随之变）
#   scripts/package.sh --online           # 显式允许联网构建（仅首次拉依赖时用）
#   scripts/package.sh --license-check <metadata.json>   # 只跑许可证门禁（供自检注入坏数据）
#   scripts/package.sh --bench            # 只跑 N-01 基准（release 口径），不装配产物
#
# 退出码：0 成功 / 1 许可证门禁失败、确定性自检失败或基准超限 / 2 用法错误 / 5 构建或产物缺失
#
# --bench 的两条纪律（BENCH.md §一 / §五）：
#   - **只量 release**：bench 段拒绝非 target/release/ 的二进制。debug 数字与 N-01 不是同一把尺子
#     （验收器对非 release 构建也只记录、不比对）。
#   - **不静默改目标**：目标从 01 N-01 抄来（校验 2000 ms / 查询 500 ms / 渲染 3000 ms），
#     超限时脚本退出 1 并指向 BENCH.md §五 写原因，而不是把目标调松。
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$ROOT"

OFFLINE_FLAG=--offline
OUT=""
OPT_TARGET=""
VERIFY_TWICE=0
NO_BUILD=0
LICENSE_ONLY=""
BENCH_ONLY=0

usage() { awk 'NR>1 && /^set -euo/{exit} NR>1 && /^#/ {sub(/^# ?/, ""); print}' "${BASH_SOURCE[0]}"; }
die() { code=$1; shift; printf 'package: %s\n' "$*" >&2; exit "$code"; }

while [ $# -gt 0 ]; do
  case "$1" in
    --verify-twice) VERIFY_TWICE=1 ;;
    --no-build)     NO_BUILD=1 ;;
    --online)       OFFLINE_FLAG= ;;
    --bench)        BENCH_ONLY=1 ;;
    --out)          shift; OUT=${1:-} ; [ -n "$OUT" ] || die 2 "--out 需要参数" ;;
    --target)       shift; OPT_TARGET=${1:-}; [ -n "$OPT_TARGET" ] || die 2 "--target 需要三元组" ;;
    --license-check) shift; LICENSE_ONLY=${1:-}; [ -n "$LICENSE_ONLY" ] || die 2 "--license-check 需要 metadata.json 路径" ;;
    -h|--help)      usage; exit 0 ;;
    *)              die 2 "未知参数 \`$1\`" ;;
  esac
  shift
done

command -v python3 >/dev/null || die 5 "需要 python3（解析 cargo metadata）"

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# ---- 许可证门禁（N-10）--------------------------------------------------
# 允许清单只收宽松许可；copyleft 与**未知标识符**都判红——未知不等于没问题，
# 它只是还没人裁决过（R7：判据不许改松）。
license_gate() {
  python3 - "$1" "$2" <<'PY'
import json, sys, re

ALLOWED = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC",
           "Unlicense", "Zlib", "0BSD", "CC0-1.0", "Unicode-3.0", "CC-BY-4.0"}
COPYLEFT = re.compile(r'^(A?GPL|LGPL|SSPL|CPAL|EPL|MPL|CDDL|OSL|RPL|CC-BY-(NC|SA|ND))')

path, mode = sys.argv[1], sys.argv[2]
try:
    with open(path, encoding='utf-8') as fh:
        meta = json.load(fh)
except Exception as exc:                                   # 坏输入不许崩栈
    print(f"package: 读不了 metadata（{exc}）", file=sys.stderr)
    sys.exit(5)

rows, bad = [], []
for p in meta.get("packages", []):
    if p.get("source") is None:      # 本工作区 crate：许可证由项目决定，不在本门禁范围
        continue
    raw = p.get("license") or p.get("license_file")
    if not raw:
        bad.append((p["name"], p["version"], "<缺失>"))
        continue
    expr = str(raw)
    tokens = [t for t in re.split(r'[()\s]+|AND|OR|WITH', expr) if t]
    if any(COPYLEFT.match(t) for t in tokens):
        bad.append((p["name"], p["version"], expr))
    elif any(t not in ALLOWED for t in tokens):
        bad.append((p["name"], p["version"], expr))
    else:
        rows.append((p["name"], p["version"], expr))

if bad:
    for n, v, l in sorted(bad):
        print(f"  DENY  {n} {v}  license={l}", file=sys.stderr)
    print(f"package: 许可证门禁失败（{len(bad)} 个依赖不在允许清单内；"
          f"清单见 LICENSE-AUDIT.md §2，需 @lead/用户裁决）", file=sys.stderr)
    sys.exit(1)

if mode == "report":
    for n, v, l in sorted(rows):
        print(f"{n}\t{v}\t{l}")
sys.exit(0)
PY
}

if [ -n "$LICENSE_ONLY" ]; then
  [ -f "$LICENSE_ONLY" ] || die 2 "没有这个文件：$LICENSE_ONLY"
  license_gate "$LICENSE_ONLY" report
  exit $?
fi

# ---- 元数据 -------------------------------------------------------------
META_TMP=$(mktemp -t onto-meta.XXXXXX)
trap 'rm -f "$META_TMP"' EXIT

# ${OFFLINE_FLAG:+"$OFFLINE_FLAG"}：--online 时它是空串，直接传 "" 会让 cargo metadata
# 把它当位置参数报 `unexpected argument ''` —— 那样 --online 就是个**死开关**：
# 加 --online 反而必然失败，而报错文案还在让人「用 --online」（本波实测踩到，已修）。
cargo metadata --format-version 1 ${OFFLINE_FLAG:+"$OFFLINE_FLAG"} > "$META_TMP" 2>/dev/null \
  || die 5 "cargo metadata 失败（离线失败？本地 registry 缓存缺失时用 --online）"

# 打包参数：唯一配置源是 Cargo.toml 的 [workspace.metadata.package]
eval "$(python3 - "$META_TMP" <<'PY'
import json, shlex, sys
meta = json.load(open(sys.argv[1], encoding='utf-8'))
cfg = meta["metadata"]["package"]
for k in ("binary", "crate", "size_target_bytes", "dist_dir", "licenses_file", "manifest_file", "license_audit"):
    print(f"CFG_{k.upper()}={shlex.quote(str(cfg[k]))}")
ws = [p for p in meta["packages"] if p["source"] is None and p["name"] == cfg["crate"]]
if not ws:
    sys.exit(f"package: 找不到 workspace crate {cfg['crate']}")
print(f"VERSION={shlex.quote(ws[0]['version'])}")
PY
)"

HOST_TRIPLE=$(rustc -vV | awk '/^host:/{print $2}')
TARGET_TRIPLE=${OPT_TARGET:-$HOST_TRIPLE}
RUSTC_LINE=$(rustc -vV | sed -n '1p')
DIST_DIR=${OUT:-$CFG_DIST_DIR}
PKG_NAME="onto-${VERSION}-${TARGET_TRIPLE}"
PKG_DIR="$DIST_DIR/$PKG_NAME"

# 二进制目录与 cargo 参数跟着「有没有显式 --target」走，而不是跟着「三元组是否等于 host」走：
#   - 不传 --target：cargo 的产物在 target/release/（与本波之前逐字节相同，老用法零影响）。
#     判据同输入同字节，所以这里**不**去嗅 target/<host>/release/。
#   - 传了 --target：cargo 一定把产物放 target/<triple>/release/（--target 与 host 相同时也一样），
#     构建命令必须带同一个 --target，否则 --no-build 会拿错目录。
# bash 3.2 下 `set -u` 会把空数组的 ${arr[@]} 判成 unbound，所以用字符串而不是数组。
if [ -n "$OPT_TARGET" ]; then
  BIN_DIR="target/$TARGET_TRIPLE/release"
  CARGO_TARGET_FLAG="--target $TARGET_TRIPLE"
else
  BIN_DIR="target/release"
  CARGO_TARGET_FLAG=""
fi

# ---- 构建 ---------------------------------------------------------------
if [ "$NO_BUILD" -eq 0 ]; then
  printf 'package: 构建 %s %s（%s）\n' "$CFG_CRATE" "$VERSION" "${OFFLINE_FLAG:-在线}" >&2
  # --locked：Cargo.lock 与清单不一致时失败，而不是悄悄升依赖
  cargo build --release --locked -p "$CFG_CRATE" --bin "$CFG_BINARY" $CARGO_TARGET_FLAG ${OFFLINE_FLAG:+"$OFFLINE_FLAG"} >&2 \
    || die 5 "release 构建失败"
fi

BIN_SRC="$BIN_DIR/$CFG_BINARY"
[ -f "$BIN_SRC" ] || die 5 "产物不存在：$BIN_SRC（先跑一次构建，别用 --no-build）"

# ---- 基准（N-01 / 04 §9.2 / AC-14；--bench）-------------------------------
# 目标值来自 01-需求.md §六 N-01（**不是**在这里定义的）：校验 2 s / 查询 500 ms / 渲染 3 s。
# 改这三个数 = 改目标，必须上板裁决（04 §9.2），不许在脚本里静默调松。
if [ "$BENCH_ONLY" -eq 1 ]; then
  # 形状断言（会红，不是装饰）：release profile 开了 strip=symbols，所以定义符号几乎为 0；
  # debug 产物有上万个。--no-build 复用一份被换掉的二进制时，这里才拦得住（R2）。
  if command -v nm >/dev/null 2>&1; then
    DEFINED=$(nm "$BIN_SRC" 2>/dev/null | grep -cE ' [TtDdBbSsRr] ' || true)
    [ "${DEFINED:-0}" -le 50 ] \
      || die 2 "请求的二进制看着不是 strip 过的 release 产物（定义符号 $DEFINED 个）：$BIN_SRC"
  else
    printf 'package: 警告 —— 没有 nm，跳过「是不是 release 产物」的形状校验\n' >&2
  fi
  mkdir -p target/bench
  # 模型确定性生成（同参数逐字节相同）；已存在则复用，不重写
  gen() { out=$1; shift; [ -s "$out" ] || python3 scripts/gen-bench.py "$@" > "$out"; }
  gen target/bench/n10k-e50k.onto     --stations 4000  --devices 5000  --alarms 1000  --alarms-per-device 9
  gen target/bench/n100k-e100k.onto   --stations 40000 --devices 50000 --alarms 10000 --alarms-per-device 1
  gen target/bench/n2k-e5k.onto       --stations 800   --devices 1000  --alarms 200   --alarms-per-device 4
  python3 - "$BIN_SRC" <<'PY'
import os, re, subprocess, sys, time

BIN = sys.argv[1]
OUT = "target/bench/.stdout"

# (label, argv, n, N-01 目标 ms；None = 无耗时目标，仅记录)
CASES = [
    ("1  validate  1万/5万",        ["validate", "--json", "target/bench/n10k-e50k.onto"], 7, 2000),
    ("2  eval      1万/5万",        ["eval", "--json", "target/bench/n10k-e50k.onto"], 7, 2000),
    ("3  query     三跳",           ["query", "Station -> Device -> Alarm",
                                     "target/bench/n10k-e50k.onto", "--format", "json",
                                     "--limit", "50000"], 7, 500),
    ("4  render    instance 2k/5k", ["render", "--view", "instance", "--out",
                                     "target/bench/bench.svg", "target/bench/n2k-e5k.onto"], 7, 3000),
    ("5  eval      10万/10万",       ["eval", "--json", "target/bench/n100k-e100k.onto"], 5, None),
    ("6  validate  10万/10万",       ["validate", "--json", "target/bench/n100k-e100k.onto"], 3, None),
]

def once(argv):
    with open(OUT, "wb") as fh:
        p = subprocess.run(["/usr/bin/time", "-l", BIN] + argv,
                           stdout=fh, stderr=subprocess.PIPE)
    m = re.search(rb"(\d+)\s+maximum resident set size", p.stderr)
    return (int(m.group(1)) / 1048576.0 if m else float("nan")), p.returncode

def pct(xs, p):
    xs = sorted(xs)
    if len(xs) == 1:
        return xs[0]
    k = (len(xs) - 1) * p
    lo = int(k)
    hi = min(lo + 1, len(xs) - 1)
    return xs[lo] + (xs[hi] - xs[lo]) * (k - lo)

w = sys.stderr.write
w("基准（release）：%s\n" % BIN)
w("  尺寸 %d 字节　sha256 %s\n" % (os.path.getsize(BIN),
                                __import__("hashlib").sha256(open(BIN, "rb").read()).hexdigest()))
w("%-26s %3s %8s %8s %8s %9s %3s %9s %s\n" % ("场景", "n", "p50(s)", "p95(s)",
                                             "max(s)", "峰值MB", "rc", "目标ms", "判定"))
bad = []
for label, argv, n, target in CASES:
    once(argv)                                    # 预热，丢弃
    ts, rs, rc = [], [], None
    for _ in range(n):
        t0 = time.monotonic()
        rss, rc = once(argv)
        ts.append(time.monotonic() - t0)
        rs.append(rss)
    p50 = pct(ts, 0.50)
    if target is None:
        verdict = "可加载"
    elif p50 * 1000 <= target:
        verdict = "PASS（%.1f×）" % (target / (p50 * 1000))
    else:
        verdict = "超限 %.2f×" % (p50 * 1000 / target)
        bad.append(label)
    w("%-26s %3d %8.3f %8.3f %8.3f %9.1f %3d %9s %s\n" % (
        label, n, p50, pct(ts, 0.95), max(ts), max(rs), rc,
        "-" if target is None else target, verdict))

if bad:
    w("\n基准：%d 项超出 N-01 初定目标（%s）。\n" % (len(bad), "；".join(bad)))
    w("基准：目标未改 —— 04 §9.2 要求超限在验收报告中写原因/影响/后续处理，\n")
    w("        写进 BENCH.md §五 后本项才可判 PASS；脚本不代替裁决。\n")
    sys.exit(1)
w("\n基准：全部在 N-01 初定目标内（目标值见 01-需求.md §六 N-01）。\n")
PY
  exit $?
fi

# ---- 装配（可重入；--verify-twice 会跑两遍并逐字节比对）-----------------
assemble() {
  dest=$1
  rm -rf "$dest"
  mkdir -p "$dest"
  cp "$BIN_SRC" "$dest/$CFG_BINARY"
  chmod 755 "$dest/$CFG_BINARY"
  # MCP 服务端：`onto mcp` 是代理，找不到同目录的 onto-mcp 就整条 MCP 模式不可用。
  # 单文件时代这里只有 onto，打出来的产物 MCP 直接报 ONTO-IO-001（缺陷 #32）。
  MCP_SRC="$BIN_DIR/onto-mcp"
  mcp_bytes=0; mcp_sha=""
  if [ -f "$MCP_SRC" ]; then
    cp "$MCP_SRC" "$dest/onto-mcp"
    chmod 755 "$dest/onto-mcp"
    mcp_bytes=$(wc -c < "$dest/onto-mcp" | tr -d ' ')
    mcp_sha=$(sha256_of "$dest/onto-mcp")
  else
    die 1 "缺 MCP 服务端（$MCP_SRC）—— 产物不完整：onto mcp 会找不到它"
  fi

  bin_bytes=$(wc -c < "$dest/$CFG_BINARY" | tr -d ' ')
  bin_sha=$(sha256_of "$dest/$CFG_BINARY")
  total_bytes=$((bin_bytes + mcp_bytes))
  lock_sha=$(sha256_of Cargo.lock)

  # 许可证清单（N-10）：从 metadata 生成，排序固定，无时间戳
  license_gate "$META_TMP" report > "$dest/.licenses.tsv" \
    || { rm -rf "$dest"; die 1 "许可证门禁失败，产物未生成"; }
  {
    printf '# %s %s — 依赖许可证清单（N-10）\n\n' "$CFG_BINARY" "$VERSION"
    printf '本文件由 `scripts/package.sh` 从 `cargo metadata` 生成，勿手改。\n'
    printf '允许清单与判定规则见仓库根 `%s`。\n\n' "$CFG_LICENSE_AUDIT"
    printf '平台：`%s`　构建：release（LTO + strip + panic=abort）\n\n' "$TARGET_TRIPLE"
    printf '| crate | version | license |\n|---|---|---|\n'
    while IFS=$'\t' read -r n v l; do printf '| `%s` | %s | %s |\n' "$n" "$v" "$l"; done < "$dest/.licenses.tsv"
    printf '\n## 本项目\n\n'
    printf '`%s` %s：**MIT**（见仓库根 `LICENSE`；`LICENSE-AUDIT.md` §5 记录选型理由）。\n' "$CFG_CRATE" "$VERSION"
    printf '依赖层面无可传染许可证：0 个 copyleft（判据可复跑，见 `%s`）。\n' "$CFG_LICENSE_AUDIT"
  } > "$dest/$CFG_LICENSES_FILE"
  rm -f "$dest/.licenses.tsv"

  # 发布清单：键排序、无绝对路径、无时间戳；同输入同字节
  python3 - "$META_TMP" "$dest/$CFG_MANIFEST_FILE" "$dest" \
    "$total_bytes" "$bin_sha" "$lock_sha" "$VERSION" "$TARGET_TRIPLE" "$RUSTC_LINE" \
    "$mcp_bytes" "$mcp_sha" \
    "$CFG_BINARY" "$CFG_CRATE" "$CFG_SIZE_TARGET_BYTES" "$CFG_LICENSES_FILE" <<'PY'
import json, sys
(meta_path, out_path, dest) = sys.argv[1:4]
(bin_bytes, bin_sha, lock_sha, version, triple, rustc_line,
 mcp_bytes, mcp_sha, binary, crate, size_target, licenses_file) = sys.argv[4:16]
size_target = int(size_target)

meta = json.load(open(meta_path, encoding='utf-8'))
deps = sorted(
    ({"name": p["name"], "version": p["version"], "license": p.get("license")}
     for p in meta["packages"] if p.get("source") is not None),
    key=lambda d: (d["name"], d["version"]))

manifest = {
    "schema": "onto-package-manifest/1",
    "version": version,
    "target_triple": triple,
    "rustc": rustc_line,
    "profile": "release",
    "features": "default-only（无 optional feature，见 LICENSE-AUDIT.md §4）",
    "binary": {"name": binary, "bytes": int(bin_bytes), "sha256": bin_sha},
    "mcp_binary": {"name": "onto-mcp", "bytes": int(mcp_bytes), "sha256": mcp_sha},
    "crate": crate,
    "cargo_lock_sha256": lock_sha,
    "size_target_bytes": size_target,
    "size_within_target": int(bin_bytes) <= size_target,  # bin_bytes 已是 onto + onto-mcp 合计
    "licenses_file": licenses_file,
    "dependencies": deps,
}
with open(out_path, "w", encoding="utf-8") as fh:
    json.dump(manifest, fh, ensure_ascii=False, indent=2, sort_keys=True)
    fh.write("\n")

if not manifest["size_within_target"]:
    over = int(bin_bytes) - size_target
    with open(dest + "/SIZE-EXCEEDED.md", "w", encoding="utf-8") as fh:
        fh.write("# 体积超出目标（需在发布说明写原因）\n\n")
        fh.write(f"- 实测：{bin_bytes} 字节\n- 目标：{size_target} 字节（02 §17 / R-14，约 10 MB）\n")
        fh.write(f"- 超出：{over} 字节\n\n")
        fh.write("原因：<必须填> —— 02 §17 要求超出时在发布说明给出原因，不得静默修改目标。\n")
PY

  printf '%s\n' "$dest"
}

FINAL=$(assemble "$PKG_DIR")

if [ "$VERIFY_TWICE" -eq 1 ]; then
  VERIFY_DIR="$PKG_DIR.verify"
  assemble "$VERIFY_DIR" >/dev/null
  if diff -r "$PKG_DIR" "$VERIFY_DIR" >/dev/null; then
    printf 'package: 确定性自检 OK —— 两次装配逐字节相同（%s）\n' "$PKG_NAME" >&2
  else
    diff -r "$PKG_DIR" "$VERIFY_DIR" >&2 || true
    rm -rf "$VERIFY_DIR"
    die 1 "确定性自检失败：两次装配字节不同"
  fi
  rm -rf "$VERIFY_DIR"
fi

# ---- 摘要 ---------------------------------------------------------------
BIN_BYTES=$(wc -c < "$FINAL/$CFG_BINARY" | tr -d ' ')
BIN_SHA=$(sha256_of "$FINAL/$CFG_BINARY")
printf 'package: 产物目录 %s\n' "$FINAL" >&2
printf 'package: %s %s 字节（%.2f MiB）sha256=%s\n' \
  "$CFG_BINARY" "$BIN_BYTES" "$(echo "$BIN_BYTES" | awk '{printf "%.2f", $1/1048576}')" "$BIN_SHA" >&2
printf 'package: 目标上限 %s 字节（约 10 MB）\n' "$CFG_SIZE_TARGET_BYTES" >&2
if [ "$BIN_BYTES" -gt "$CFG_SIZE_TARGET_BYTES" ]; then
  printf 'package: 警告 —— 超出体积目标 %s 字节，已写 %s/SIZE-EXCEEDED.md，发布说明必须写原因\n' \
    "$((BIN_BYTES - CFG_SIZE_TARGET_BYTES))" "$FINAL" >&2
fi
printf 'package: 依赖 %s 个，许可证门禁通过（0 copyleft）\n' \
  "$(python3 -c 'import json,sys;print(len(json.load(open(sys.argv[1]))["dependencies"]))' "$FINAL/$CFG_MANIFEST_FILE")" >&2
