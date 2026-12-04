# board_post —— 全组织唯一的写板入口。用法：(source org/board.sh; board_post <from> <channel> <type> <body> [refs-json])
# 不用 flock（macOS 默认没有），用 mkdir 做原子锁。
board_post() {   # usage: board_post <from> <channel> <type> <body> [refs-json]
  local board="${BOARD:-org/board.jsonl}" lock="${BOARD:-org/board.jsonl}.lockdir"
  mkdir -p "$(dirname "$board")"; : >> "$board"
  local n=0
  while ! mkdir "$lock" 2>/dev/null; do          # mkdir 原子，macOS / Linux 通用
    [ -n "$(find "$lock" -maxdepth 0 -mmin +1 2>/dev/null)" ] && rm -rf "$lock"   # 接管陈旧锁
    n=$((n+1)); [ "$n" -gt 600 ] && { echo "board_post: lock timeout" >&2; return 1; }
    sleep 0.1
  done
  local seq=$(( $(wc -l < "$board") + 1 ))
  jq -c -n --argjson seq "$seq" --arg ts "$(date -u +%FT%TZ)" \
    --arg from "$1" --arg ch "$2" --arg type "$3" --arg body "$4" \
    --argjson refs "${5:-[]}" \
    '{seq:$seq,ts:$ts,from:$from,channel:$ch,type:$type,body:$body,refs:$refs}' >> "$board"
  local rc=$?
  rmdir "$lock"
  return $rc
}
board_tail() { tail -n "${1:-30}" "${BOARD:-org/board.jsonl}" | jq -r '"\(.seq)|\(.from)|\(.type)|\(.channel)|\(.body)"'; }
