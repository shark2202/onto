#!/usr/bin/env bash
# 取 ROBOT（OWL API 4.5.29 = Protégé 5.5 同版本）作为 AC-29c 的裁判。
# 82 MB fat jar，不入库（见 .gitignore）。没有它 AC-29c 记 NOT-RUN，不折算 PASS。
#
# 用法: bash tools/acceptance/judge/fetch-robot.sh
#      ONTO_ROBOT_JAR=<path> 可指定已有 jar
set -eu
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="${here}/robot.jar"
if [ -n "${ONTO_ROBOT_JAR:-}" ] && [ -f "${ONTO_ROBOT_JAR}" ]; then
  cp "${ONTO_ROBOT_JAR}" "${out}"; echo "已复制: ${out}"; exit 0
fi
[ -f "${out}" ] && { echo "已存在: ${out}（$(wc -c < "${out}" | tr -d ' ') 字节）"; exit 0; }
url="https://github.com/ontodev/robot/releases/download/v1.9.11/robot.jar"
echo "下载 ${url} ..."
curl -sSL --fail -o "${out}.part" "${url}"
mv "${out}.part" "${out}"
echo "完成: ${out}（$(wc -c < "${out}" | tr -d ' ') 字节）"
echo "提示: 需要 java。Protégé 自带 JRE 可用: /Applications/Protégé.app/Contents/jre/bin/java"
