# board_post —— 全组织唯一的写板入口。用法：(source org/board.sh; board_post <from> <channel> <type> <body> [refs-json])
# 不用 flock（macOS 默认没有），用 mkdir 做原子锁。
board_post() {   # usage: board_post <from> <channel> <type> <body> [refs-json]
  # 参数校验（v1.2）：type 必须是封闭枚举、channel 小写、body 非空。
  # 起因：seq#18 少传一个参数 → channel=note/type=整段消息/body=[7]，账本可解析但语义错位。
  case "$2" in '' ) echo "board_post: channel 不能为空" >&2; return 2;;
    *[!a-z0-9-]*) echo "board_post: 非法 channel '$2'（只允许小写字母、数字、短横线）" >&2; return 2;; esac
  case "$3" in brief|claim|progress|block|handoff|review|verdict|stall|narrate|note) ;;
    *) echo "board_post: 非法 type '$3'（只允许 brief/claim/progress/block/handoff/review/verdict/stall/narrate/note）" >&2; return 2;; esac
  [ -n "$4" ] || { echo "board_post: body 不能为空" >&2; return 2; }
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
