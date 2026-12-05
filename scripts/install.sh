#!/usr/bin/env bash
# onto 一行安装 —— 预编译二进制（人类友好缺口 ③：非开发者不必装 Rust 工具链）
#
# 用法：
#   curl -fsSL https://raw.githubusercontent.com/shark2202/onto/main/scripts/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --version v0.1.0 --prefix "$HOME/.local/bin"
#   bash scripts/install.sh --from-dist target/dist/onto-0.1.0-aarch64-apple-darwin   # 离线自检
#
# 为什么必须装**两个**二进制：
#   `onto mcp` 是代理，按 ONTO_MCP_BIN → **与 onto 同目录** → PATH 的顺序找 `onto-mcp`。
#   只装 onto 会让 MCP 模式直接报 ONTO-IO-001（缺陷 #32）。所以本脚本把两者装进**同一目录**，
#   装完后真跑一次 `onto mcp`（stdin 关闭）作为端到端自检 —— 不是只检查文件在不在。
#
# 判据（任何一条不过 ⇒ 非 0 退出，且安装目录里不留下半截文件）：
#   1. 平台必须在发布矩阵内（macOS arm64 / macOS x86_64 / Linux x86_64）；不在矩阵 ⇒ 明说，不 404
#   2. 下载物必须通过 sha256 校验；**取不到校验文件就算失败**，绝不静默跳过
#   3. 两个二进制的 sha256 必须与产物内 manifest.json 记录的逐字节一致
#   4. 先写同目录临时文件、两个都落地后才 rename：中途失败只有 .tmp 残留，不会出现
#      「新 onto + 旧 onto-mcp」这种 MCP 模式必坏的状态
#
# 退出码：0 成功 / 1 下载、校验、安装或自检失败 / 2 用法错误
set -euo pipefail

REPO=${ONTO_REPO:-shark2202/onto}
PREFIX=${ONTO_INSTALL_DIR:-$HOME/.local/bin}
VERSION=""
TARGET=""
FROM_DIST=""
TMPFILES=""
TMPDIR_INSTALL=""

die() { code=$1; shift; printf 'install: %s\n' "$*" >&2; exit "$code"; }

usage() {
  cat <<'USAGE'
用法：install.sh [选项]

  --version <tag>     要安装的版本（默认取最新 Release；接受 0.1.0 或 v0.1.0）
  --prefix <dir>      安装目录（默认 $HOME/.local/bin，可用 ONTO_INSTALL_DIR 覆盖）
  --target <triple>   强制目标三元组（默认按 uname -s / uname -m 推断）
  --repo <owner/name> 发布仓库（默认 shark2202/onto，可用 ONTO_REPO 覆盖）
  --from-dist <dir>   离线模式：不联网，直接从已装配的产物目录安装
                      （scripts/package.sh 的 target/dist/onto-<ver>-<target>）
  -h, --help          显示本帮助

发布矩阵：aarch64-apple-darwin / x86_64-apple-darwin / x86_64-unknown-linux-gnu
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version)   shift; VERSION=${1:-}; [ -n "$VERSION" ] || die 2 "--version 需要参数" ;;
    --prefix)    shift; PREFIX=${1:-};  [ -n "$PREFIX" ]  || die 2 "--prefix 需要参数" ;;
    --target)    shift; TARGET=${1:-};  [ -n "$TARGET" ]  || die 2 "--target 需要参数" ;;
    --repo)      shift; REPO=${1:-};    [ -n "$REPO" ]    || die 2 "--repo 需要参数" ;;
    --from-dist) shift; FROM_DIST=${1:-}; [ -n "$FROM_DIST" ] || die 2 "--from-dist 需要参数" ;;
    -h|--help)   usage; exit 0 ;;
    *)           usage >&2; die 2 "未知参数 \`$1\`" ;;
  esac
  shift
done

# 尾斜杠会让后面的「在不在 PATH 里」判断失效（":$PREFIX:" 拼出 //），统一先去掉
PREFIX=${PREFIX%/}

cleanup() {
  [ -n "$TMPDIR_INSTALL" ] && rm -rf "$TMPDIR_INSTALL"
  # 只会剩下 .tmp 文件；被 rename 掉的名字已不在这个列表里也无妨（rm -f）
  [ -n "$TMPFILES" ] && rm -f $TMPFILES
  return 0
}
trap cleanup EXIT INT TERM

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# 从产物 manifest.json 里读某个二进制块的 sha256（无 python 依赖，安装器只要 curl+tar+sha256）。
# 两个块的键分别是 "binary"（onto）与 "mcp_binary"（onto-mcp）。
manifest_sha() {
  awk -v key="^  \"$2\": {" '
    $0 ~ key { inside = 1; next }
    inside && /"sha256":/ { gsub(/[",]/, "", $2); print $2; exit }
  ' "$1"
}

# 读 manifest.json 里的标量字段（version / target_triple）
manifest_field() {
  awk -v key="^  \"$2\":" '
    $0 ~ key { sub(/.*: *"/, ""); sub(/".*/, ""); print; exit }
  ' "$1"
}

# 产物自检：两个二进制都在、且 sha256 与 manifest.json 记录一致。
# 在线（解包后）与离线（--from-dist）走**同一条**判据，不存在「离线路径少校验一次」。
verify_manifest() {
  dir=$1
  mf="$dir/manifest.json"
  [ -f "$mf" ] || die 1 "产物不完整：找不到 ${mf}（不是 package.sh 装配出来的目录？）"
  for pair in "binary:onto" "mcp_binary:onto-mcp"; do
    key=${pair%%:*}
    name=${pair##*:}
    [ -f "$dir/$name" ] || die 1 "产物不完整：找不到 $dir/$name"
    want=$(manifest_sha "$mf" "$key")
    [ -n "$want" ] || die 1 "manifest.json 里读不到 $key.sha256 —— 无法校验，拒绝安装（不静默跳过校验）"
    got=$(sha256_of "$dir/$name")
    [ "$want" = "$got" ] || die 1 "sha256 不匹配：$name 期望 $want 实际 ${got}（拒绝安装）"
    printf 'install: 校验 %-9s %s\n' "$name" "$got" >&2
  done
}

detect_target() {
  os=$(uname -s)
  arch=$(uname -m)
  case "$os" in
    Darwin)
      case "$arch" in
        arm64|aarch64) printf 'aarch64-apple-darwin\n' ;;
        x86_64)        printf 'x86_64-apple-darwin\n' ;;
        *) return 1 ;;
      esac ;;
    Linux)
      case "$arch" in
        x86_64|amd64)  printf 'x86_64-unknown-linux-gnu\n' ;;
        *) return 1 ;;
      esac ;;
    *) return 1 ;;
  esac
}

# 取最新 Release 的 tag：读 releases/latest 的最终 URL，避开 API 限流
resolve_tag() {
  eff=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest") \
    || return 1
  case "$eff" in
    */tag/*) printf '%s\n' "${eff##*/tag/}" ;;
    *) return 1 ;;
  esac
}

# ---- 源目录：离线直接用产物目录，在线走「下载 → 校验 sha256 → 解包」---------
if [ -n "$FROM_DIST" ]; then
  [ -d "$FROM_DIST" ] || die 2 "没有这个产物目录：$FROM_DIST"
  SRC=$(cd "$FROM_DIST" && pwd)
  printf 'install: 离线模式，从 %s 安装\n' "$SRC" >&2
else
  command -v curl >/dev/null 2>&1 || die 1 "需要 curl"
  command -v tar  >/dev/null 2>&1 || die 1 "需要 tar"

  if [ -z "$TARGET" ]; then
    TARGET=$(detect_target) || die 1 "本平台无法自动判定目标三元组（uname -s=$(uname -s) uname -m=$(uname -m)）。
发布矩阵：aarch64-apple-darwin / x86_64-apple-darwin / x86_64-unknown-linux-gnu
该平台暂无预编译产物；请改用源码构建（见 README §十 10.3），或用 --target 指定三元组。"
  fi

  if [ -z "$VERSION" ]; then
    VERSION=$(resolve_tag) || die 1 "取不到最新 Release（${REPO}）——用 --version <tag> 指定版本"
  fi
  ver=${VERSION#v}
  TAG="v$ver"
  asset="onto-${ver}-${TARGET}.tar.gz"
  url="https://github.com/$REPO/releases/download/$TAG/$asset"

  TMPDIR_INSTALL=$(mktemp -d "${TMPDIR:-/tmp}/onto-install.XXXXXX")
  printf 'install: 下载 %s\n' "$url" >&2
  curl -fsSL --proto '=https' --retry 3 --retry-delay 1 -o "$TMPDIR_INSTALL/$asset" "$url" \
    || die 1 "下载失败：$url"
  # 校验文件取不到 = 失败，不是「跳过校验」（否则一次 404 就静默装了个来路不明的二进制）
  curl -fsSL --proto '=https' --retry 3 --retry-delay 1 -o "$TMPDIR_INSTALL/$asset.sha256" "$url.sha256" \
    || die 1 "取不到校验文件：$url.sha256 —— 拒绝安装未校验的二进制"
  want=$(awk 'NF { print $1; exit }' "$TMPDIR_INSTALL/$asset.sha256")
  [ -n "$want" ] || die 1 "校验文件是空的：$asset.sha256"
  got=$(sha256_of "$TMPDIR_INSTALL/$asset")
  [ "$want" = "$got" ] || die 1 "sha256 校验失败：$asset 期望 $want 实际 $got"
  printf 'install: 校验 %-9s %s\n' "$asset" "$got" >&2

  mkdir -p "$TMPDIR_INSTALL/x"
  tar -xzf "$TMPDIR_INSTALL/$asset" -C "$TMPDIR_INSTALL/x" || die 1 "解包失败：$asset"
  SRC="$TMPDIR_INSTALL/x"
fi

verify_manifest "$SRC"

# 版本与平台以产物 manifest.json 为准（--version/--target 显式给了就认显式值）
[ -n "$VERSION" ] || VERSION=$(manifest_field "$SRC/manifest.json" version)
[ -n "$TARGET" ]  || TARGET=$(manifest_field "$SRC/manifest.json" target_triple)
printf 'install: 目标 %s %s\n' "${VERSION#v}" "${TARGET:-?}" >&2

# ---- 安装：先写临时文件，两个都落地才 rename ---------------------------------
mkdir -p "$PREFIX" || die 1 "无法创建安装目录：$PREFIX"
[ -w "$PREFIX" ] || die 1 "安装目录不可写：${PREFIX}（用 --prefix 指定可写目录）"

for name in onto onto-mcp; do
  tmpf="$PREFIX/.$name.tmp.$$"
  TMPFILES="$TMPFILES $tmpf"
  cp "$SRC/$name" "$tmpf" || die 1 "写入失败：$tmpf"
  chmod 755 "$tmpf"
done
# 两个都写好了才 rename —— 任一步失败都只有 .tmp 残留，不会出现半新半旧的组合
for name in onto onto-mcp; do
  mv -f "$PREFIX/.$name.tmp.$$" "$PREFIX/$name" || die 1 "安装失败：$PREFIX/$name"
done

# ---- 端到端自检：真跑一次 `onto mcp`（缺陷 #32 的正向判据）------------------
ver_out=$("$PREFIX/onto" --version 2>&1) || die 1 "自检失败：$PREFIX/onto --version 退出非 0（${ver_out}）"
# stdin 关掉：MCP 服务端读到 EOF 即退出。找不到 onto-mcp 时这里会是 ONTO-IO-001 + 退出码 5。
mcp_out=$(env -u ONTO_MCP_BIN "$PREFIX/onto" mcp </dev/null 2>&1) && mcp_rc=0 || mcp_rc=$?
case "$mcp_out" in
  *ONTO-IO-001*) die 1 "自检失败：MCP 模式找不到同目录的 onto-mcp（${mcp_out}）" ;;
esac
[ "$mcp_rc" -eq 0 ] || die 1 "自检失败：onto mcp 退出码 ${mcp_rc}（${mcp_out}）"

printf '\ninstall: 已安装 %s\n' "$ver_out"
printf 'install:   %s/onto\n' "$PREFIX"
printf 'install:   %s/onto-mcp   （两个二进制同目录，缺一个 MCP 模式就报 ONTO-IO-001）\n' "$PREFIX"
printf 'install: 卸载：rm -f %s/onto %s/onto-mcp\n' "$PREFIX" "$PREFIX"
case ":$PATH:" in
  *":$PREFIX:"*) ;;
  *) printf 'install: 提示：%s 不在 PATH 里，请把下面一行加进 shell 配置：\n' "$PREFIX"
     printf '         export PATH="%s:$PATH"\n' "$PREFIX" ;;
esac
