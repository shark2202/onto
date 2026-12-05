//! AC-12 的端到端用例：真的起 `onto-mcp` 进程，走 stdio，按 JSON-RPC 调用工具。
//!
//! 工具面 = 属性图五工具（`eval`/`inspect`/`tx`/`query`/`export`）+ OWL 2 五工具
//! （`owl_import`/`owl_export`/`owl_check`/`owl_profile`/`owl_render`，03 §5、02 §19.7）。
//! OWL 侧的**同源**判据（04 AC-30）在 `#[cfg(test)] mod owl_tools` 之外的最后一节：
//! 同一份文件既走 MCP 进程、也直调 `onto_owl` 库函数，两边的 `(code, severity, subject)`
//! 必须逐条相等 —— 这一条证明「MCP 里没有另写检查」。
//!
//! 为什么是「真进程」而不是「直接调 handler」：本 crate 只有 `[[bin]]`，模块内的单测
//! 测不出**帧层**行为（stdout 只出 JSON-RPC、坏帧不终止循环、退出码）。AC-12 判的是
//! 「MCP 客户端调用五个工具」——那只有跨进程才观测得到（04 §1.2「检查结果，不检查推理」）。
//!
//! 每个用例自建临时 `--root`（`tests/` 与 `tools/` 是 LOCK，R1），模型文本内联在用例里。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{json, Value};

/// 最小可跑模型：`Station -> Device -> Alarm` 三类实体 + 两条关系（与 AC-06 同形）。
const MODEL: &str = r#"namespace pv

type Station {
  code: string! @key
  name: string!
}

type Device {
  sn: string! @key
  station: Station!
  alarms: [Alarm]?
}

type Alarm {
  code: string! @key
  level: int!
}

relation located_at: Device -> Station { src: 1..1, dst: 0..* }
relation raises: Device -> Alarm { src: 0..*, dst: 0..* }

entity ST1: Station { code = "ST-001" name = "海翼电站" }
entity D1: Device { sn = "INV-001" station = ST1 alarms = [A1] }
entity A1: Alarm { code = "AL-001" level = 2 }
"#;

/// 一条运行结果。
struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// 建一个独立的临时 `--root`（测试并行跑也不会撞目录）。
fn temp_root(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let mut root = std::env::temp_dir();
    root.push(format!("onto-mcp-it-{}-{}-{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

/// 起进程、按行写 stdin、收 stdout/stderr（stdin 关闭 = EOF ⇒ 服务正常退出）。
fn run_lines_in(root: &Path, lines: &[String], extra: &[&str]) -> Run {
    assert!(root.is_dir(), "root 必须存在: {}", root.display());
    let mut args = vec!["--root", root.to_str().unwrap()];
    args.extend_from_slice(extra);

    let mut child = Command::new(env!("CARGO_BIN_EXE_onto-mcp"))
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("onto-mcp 必须能启动");
    {
        let stdin = child.stdin.as_mut().expect("stdin 已 piped");
        for line in lines {
            writeln!(stdin, "{line}").expect("写 stdin 失败");
        }
    }
    let output = child.wait_with_output().expect("等进程结束失败");
    Run {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    }
}

/// 便捷：在给定 root 上起一次服务。
fn run_in(root: &Path, frames: &[Value], extra: &[&str]) -> Run {
    let lines: Vec<String> = frames.iter().map(Value::to_string).collect();
    run_lines_in(root, &lines, extra)
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn tool_call(id: u64, name: &str, arguments: Value) -> Value {
    request(id, "tools/call", json!({ "name": name, "arguments": arguments }))
}

/// stdout → 逐行 JSON。任何一行不是 JSON 都算失败（帧一旦坏，客户端就解析不了）。
fn parse_responses(stdout: &str) -> Vec<Value> {
    stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("非法的响应行 `{line}`: {e}")))
        .collect()
}

/// `tools/call` 的信封（同时校验三层结构都在）。
fn envelope(response: &Value) -> &Value {
    let result = &response["result"];
    let envelope = &result["structuredContent"];
    assert_eq!(
        envelope["diagnostics"].is_array(),
        true,
        "信封必须有 diagnostics 数组: {result}"
    );
    assert!(envelope["meta"]["tool"].is_string(), "信封必须有 meta.tool");
    assert_eq!(
        envelope["ok"],
        Value::Bool(!result["isError"].as_bool().unwrap()),
        "isError 必须与信封 ok 取反"
    );
    // content[0].text 与 structuredContent 必须是同一份 JSON（不漂移）
    let text: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(&text, envelope);
    envelope
}

fn code_of(envelope: &Value) -> Option<&str> {
    envelope["diagnostics"][0]["code"].as_str()
}

/// **参数/协议层**失败的响应：JSON-RPC `error` 成员 + `error.data` 里的完整信封。
///
/// 03 §4 对 `ONTO-MCP-001` 的定义是「工具参数不合法**或**协议错误」——调用没被执行，
/// 所以它在 `error` 而不在 `result`；03 §5.6 「所有错误返回 diagnostics」由 `error.data`
/// 满足（信封一字不少）。执行期失败（SEC/IO/LIMIT/STORE…）仍走 `result` + `isError`，
/// 那由 `envelope()` 管。
fn error_envelope(response: &Value) -> &Value {
    assert!(
        response.get("result").is_none(),
        "协议层错误不许同时给 result（JSON-RPC 2.0）: {response}"
    );
    let error = &response["error"];
    assert!(
        error["code"].is_i64(),
        "参数不合法必须是 JSON-RPC error 帧: {response}"
    );
    let data = &error["data"];
    assert_eq!(
        data["code"],
        json!("ONTO-MCP-001"),
        "error.data.code 必须是 03 §4 的协议层码: {response}"
    );
    assert_eq!(data["ok"], json!(false), "信封 ok 必须为 false: {response}");
    assert!(
        data["diagnostics"].is_array(),
        "error.data 必须仍带结构化诊断（03 §5.6）: {response}"
    );
    assert!(
        !data["diagnostics"].as_array().unwrap().is_empty(),
        "不许返回空诊断数组（R4 丢弃必报）: {response}"
    );
    assert!(data["meta"]["tool"].is_string(), "信封必须有 meta.tool: {response}");
    assert_eq!(
        data["diagnostics"][0]["severity"],
        json!("error"),
        "ONTO-MCP-001 的默认级别是 error（03 §4）: {response}"
    );
    data
}

// ---------------------------------------------------------------------------
// 1. 五个工具都返回结构化信封（AC-12 主判据）
// ---------------------------------------------------------------------------

#[test]
fn 五个工具都返回结构化信封且_status_符合预期() {
    let root = temp_root("five");
    let frames = vec![
        request(1, "initialize", json!({})),
        request(2, "tools/list", json!({})),
        tool_call(3, "eval", json!({ "source": MODEL })),
        tool_call(4, "tx", json!({ "action": "begin" })),
        tool_call(5, "tx", json!({ "action": "commit" })),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    assert_eq!(responses.len(), 5);

    // initialize
    assert_eq!(responses[0]["result"]["protocolVersion"], json!("2024-11-05"));
    let tokens = responses[0]["result"]["_meta"]["schema_tokens"].as_u64().unwrap();
    let budget = responses[0]["result"]["_meta"]["schema_token_budget"].as_u64().unwrap();
    assert_eq!(budget, 1500);
    assert!(tokens <= budget, "schema {tokens} tokens 超预算 {budget}");

    // tools/list：恰好十二个工具，名字与顺序固定（属性图五工具 + OWL 2 七工具）
    let tools = responses[1]["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "eval",
            "inspect",
            "tx",
            "query",
            "export",
            "owl_import",
            "owl_export",
            "owl_check",
            "owl_profile",
            "owl_render",
            "owl_edit",
            "owl_diff"
        ]
    );
    for tool in tools {
        assert!(tool["inputSchema"].is_object());
    }

    // eval：拿到 model_id / snapshot_hash / counts
    let eval = envelope(&responses[2]);
    assert_eq!(eval["ok"], json!(true), "eval 应当成功: {eval}");
    let model_id = eval["data"]["model_id"].as_str().unwrap().to_string();
    assert!(model_id.starts_with("fnv1a64:"), "model_id 形态: {model_id}");
    assert_eq!(eval["data"]["counts"]["entities"], json!(3));
    assert_eq!(eval["data"]["counts"]["relations"], json!(2));

    // tx begin / commit
    assert_eq!(envelope(&responses[3])["data"]["status"], json!("open"));
    assert_eq!(envelope(&responses[4])["data"]["status"], json!("committed"));

    // 第二轮：inspect / query / export（需要第一轮写下的 model_id）
    let frames = vec![
        tool_call(10, "eval", json!({ "source": MODEL })),
        tool_call(11, "inspect", json!({ "model_id": model_id, "lint": true })),
        tool_call(12, "query", json!({ "model_id": model_id, "query": "Station -> Device -> Alarm" })),
        tool_call(13, "export", json!({ "model_id": model_id, "format": "jsonld", "path": "out/model.jsonld" })),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    assert_eq!(responses.len(), 4);

    let inspect = envelope(&responses[1]);
    assert_eq!(inspect["ok"], json!(true), "inspect 应当成功: {inspect}");
    assert_eq!(inspect["data"]["counts"]["entities"], json!(3));
    assert_eq!(inspect["data"]["counts"]["assertions"], json!(0));

    let query = envelope(&responses[2]);
    assert_eq!(query["ok"], json!(true), "query 应当成功: {query}");
    let rows = query["data"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "Station -> Device -> Alarm 应当有 1 行: {query}");
    assert_eq!(rows[0]["Station"], json!("pv:Station/ST-001"));
    assert_eq!(rows[0]["Device"], json!("pv:Device/INV-001"));
    assert_eq!(rows[0]["Alarm"], json!("pv:Alarm/AL-001"));

    let export = envelope(&responses[3]);
    assert_eq!(export["ok"], json!(true), "export 应当成功: {export}");
    let rel = export["data"]["path"].as_str().unwrap();
    assert_eq!(rel, "out/model.jsonld", "输出里必须是相对路径（03 §1.2）");
    let written = fs::read(root.join(rel)).expect("导出的文件必须存在");
    assert_eq!(export["data"]["bytes"].as_u64().unwrap() as usize, written.len());
    // sha256 字段必须与文件真实摘要一致（外部工具复核，不自我背书）
    assert_eq!(
        export["data"]["sha256"].as_str().unwrap(),
        external_sha256(&written),
        "sha256 与文件内容不符"
    );

    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 2. 非法输入不崩溃、不吐栈
// ---------------------------------------------------------------------------

#[test]
fn 非法输入返回结构化错误且进程继续服务() {
    let root = temp_root("bad");
    let frames = vec![
        json!([1, 2, 3]),
        json!({ "jsonrpc": "2.0", "id": 20 }),
        request(21, "resources/list", json!({})),
        tool_call(22, "nope", json!({})),
        tool_call(23, "eval", json!({ "source": "namespace", "files": ["a.onto"] })),
        tool_call(24, "eval", json!({ "source": 42 })),
        tool_call(25, "inspect", json!({})),
        tool_call(26, "export", json!({ "model_id": "x", "format": "jsonld", "path": "../../etc/passwd" })),
        request(27, "ping", json!({})),
    ];
    // 第一条是**真的**坏 JSON（不是 JSON 字符串），用来打帧层的 -32700。
    let mut lines = vec!["{这不是 JSON".to_string()];
    lines.extend(frames.iter().map(Value::to_string));
    let run = run_lines_in(&root, &lines, &[]);
    assert_eq!(run.code, 0, "进程应当正常退出（EOF），stderr: {}", run.stderr);
    assert!(
        !run.stderr.contains("panicked"),
        "不许吐栈，stderr: {}",
        run.stderr
    );
    let responses = parse_responses(&run.stdout);
    // 每帧都有响应，最后一帧是 ping 的 {} ⇒ 进程还活着
    assert_eq!(responses.len(), lines.len(), "响应数应等于帧数: {responses:#?}");

    // 帧层错误码（这三个也是「协议错误」⇒ error.data.code 必须是 ONTO-MCP-001）
    assert_eq!(responses[0]["error"]["code"], json!(-32700));
    assert_eq!(responses[1]["error"]["code"], json!(-32600));
    assert_eq!(responses[2]["error"]["code"], json!(-32600));
    assert_eq!(responses[3]["error"]["code"], json!(-32601));
    for index in 0..4 {
        assert_eq!(
            responses[index]["error"]["data"]["code"],
            json!("ONTO-MCP-001"),
            "帧层错误也要带 03 §4 的协议层码（含「JSON 解析失败」这一类）: {}",
            responses[index]
        );
        assert!(
            responses[index]["error"]["data"]["diagnostics"]
                .as_array()
                .is_some_and(|d| !d.is_empty()),
            "帧层错误也必须带结构化诊断: {}",
            responses[index]
        );
    }

    // 参数层错误四类（未知工具 / 参数冲突 / 类型错 / 缺必填）：协议帧 + ONTO-MCP-001
    for response in &responses[4..8] {
        let envelope = error_envelope(response);
        assert_eq!(code_of(envelope), Some("ONTO-MCP-001"));
    }
    // 越界写：是**执行期**失败（沙箱先于"快照是否存在"判定），留在 result + isError。
    // 两条都是真诊断：SEC-001 或 IO-001（快照不存在），且一个字节都没写到沙箱外。
    let escape = envelope(&responses[8]);
    assert_eq!(escape["ok"], json!(false), "应当失败: {escape}");
    let escape_code = code_of(escape).unwrap();
    assert!(
        escape_code == "ONTO-SEC-001" || escape_code == "ONTO-IO-001",
        "越界导出诊断码: {escape_code}"
    );
    assert_eq!(responses[9]["result"], json!({}), "ping 必须有回包");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 3. 路径越界：SEC-001 且零写入
// ---------------------------------------------------------------------------

#[test]
fn 导出越界被拒且不写任何字节() {
    let root = temp_root("escape");
    // 第一轮先在沙箱内建出快照，拿到 model_id（越界判定必须在"有没有快照"之后才谈得上）
    let first = run_in(&root, &[tool_call(1, "eval", json!({ "source": MODEL }))], &[]);
    let model_id = model_id_from(&first);

    let frames = vec![tool_call(
        2,
        "export",
        json!({ "model_id": model_id, "format": "jsonld", "path": "../../etc/passwd" }),
    )];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    let export = envelope(&responses[0]);
    assert_eq!(export["ok"], json!(false));
    assert_eq!(code_of(export), Some("ONTO-SEC-001"));
    // 沙箱外没有新文件
    assert!(!Path::new("/etc/passwd.onto").exists());
    let _ = fs::remove_dir_all(&root);
}

/// 从一次 eval 的响应里取出 model_id。
fn model_id_from(run: &Run) -> String {
    let responses = parse_responses(&run.stdout);
    envelope(&responses[0])["data"]["model_id"]
        .as_str()
        .expect("eval 必须成功才能取 model_id")
        .to_string()
}

// ---------------------------------------------------------------------------
// 4. 事务回滚：快照字节回到事务前（AC-11 的语义在 MCP 侧）
// ---------------------------------------------------------------------------

#[test]
fn 事务回滚把快照恢复成事务前字节() {
    let root = temp_root("tx");
    // 第一次：写基线快照
    let run = run_in(
        &root,
        &[tool_call(1, "eval", json!({ "source": MODEL }))],
        &[],
    );
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let baseline_id = model_id_from(&run);

    // 第二次：begin → eval → rollback
    let frames = vec![
        tool_call(2, "tx", json!({ "action": "begin" })),
        tool_call(3, "eval", json!({ "source": MODEL })),
        tool_call(4, "tx", json!({ "action": "rollback" })),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    assert_eq!(envelope(&responses[0])["data"]["status"], json!("open"));
    // 事务里的 eval 是 staged，不落盘
    assert_eq!(envelope(&responses[1])["data"]["status"], json!("staged"));
    let rollback = envelope(&responses[2]);
    assert_eq!(rollback["data"]["status"], json!("rolled_back"));
    assert_eq!(
        rollback["data"]["snapshot_hash"], rollback["data"]["base_hash"],
        "回滚后快照哈希必须等于事务前"
    );

    // 再跑一次 eval 之外的读取路径，确认 model_id 仍是事务前那份
    let run = run_in(
        &root,
        &[tool_call(5, "inspect", json!({ "model_id": baseline_id }))],
        &[],
    );
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    assert_eq!(
        envelope(&responses[0])["ok"],
        json!(true),
        "回滚后 model_id 必须仍然可解析（字节已复原）"
    );
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 5. model_id 不匹配：STORE-001，不静默用别的快照
// ---------------------------------------------------------------------------

#[test]
fn 过期的_model_id_被拒而不是静默降级() {
    let root = temp_root("stale");
    let frames = vec![
        tool_call(1, "eval", json!({ "source": MODEL })),
        tool_call(2, "inspect", json!({ "model_id": "fnv1a64:0000000000000000" })),
    ];
    let run = run_in(&root, &frames, &[]);
    let responses = parse_responses(&run.stdout);
    let inspect = envelope(&responses[1]);
    assert_eq!(inspect["ok"], json!(false));
    assert_eq!(code_of(inspect), Some("ONTO-STORE-001"));
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 6. --log：JSONL 可解析、字段齐、不含模型正文
// ---------------------------------------------------------------------------

#[test]
fn 日志是逐行可解析的_jsonl_且不记录模型正文() {
    let root = temp_root("log");
    let frames = vec![
        tool_call(1, "eval", json!({ "source": MODEL })),
        request(2, "tools/list", json!({})),
        request(3, "ping", json!({})),
    ];
    let run = run_in(&root, &frames, &["--log", "logs/run.jsonl"]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);

    let text = fs::read_to_string(root.join("logs/run.jsonl")).expect("日志必须落盘");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "每次带 id 的调用一条: {text}");
    for (index, line) in lines.iter().enumerate() {
        let record: Value = serde_json::from_str(line).expect("每行必须是 JSON 对象");
        assert_eq!(record["seq"], json!(index as u64 + 1));
        assert_eq!(record["trace_id"], json!(format!("trace-{:06}", index + 1)));
        assert!(record["command"].is_string());
        assert!(record["ok"].is_boolean());
        assert!(record["codes"].is_array());
        assert!(record["diagnostics"].is_u64());
        assert!(record["duration_us"].is_u64(), "N-05 要求记录耗时");
    }
    // N-05：不记录模型正文
    assert!(!text.contains("namespace pv"), "日志里不许有模型正文: {text}");
    assert!(!text.contains("Station"), "日志里不许有模型正文: {text}");

    // 日志路径同样受沙箱约束
    let run = run_in(&root, &[request(4, "ping", json!({}))], &["--log", "../../escape.jsonl"]);
    assert_eq!(run.code, 5, "越界日志路径必须以退出码 5 拒绝");
    assert!(run.stderr.contains("ONTO-SEC-001"), "stderr: {}", run.stderr);
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 7. 确定性：同一串输入两次运行，stdout 逐字节相同（R5）
// ---------------------------------------------------------------------------

#[test]
fn 同一输入两次运行_stdout_逐字节相同() {
    let frames = vec![
        request(1, "initialize", json!({})),
        tool_call(2, "eval", json!({ "source": MODEL })),
        tool_call(3, "inspect", json!({ "model_id": "PLACEHOLDER" })),
    ];
    // model_id 依赖内容而不是路径，所以两个不同 root 上必须得到同一串字节。
    let mut outputs = Vec::new();
    for _ in 0..2 {
        let root = temp_root("determinism");
        let run = run_in(
            &root,
            &[frames[0].clone(), frames[1].clone(), frames[2].clone()],
            &[],
        );
        assert_eq!(run.code, 0, "stderr: {}", run.stderr);
        outputs.push(run.stdout);
        let _ = fs::remove_dir_all(&root);
    }
    assert_eq!(outputs[0], outputs[1], "两次运行的 stdout 必须逐字节相同");
    assert!(!outputs[0].contains("panicked"));
}

// ---------------------------------------------------------------------------
// 8. schema 预算（AC-12 的第三条）
// ---------------------------------------------------------------------------

#[test]
fn 工具_schema_总量不超过_1500_tokens() {
    let root = temp_root("budget");
    let run = run_in(&root, &[request(1, "tools/list", json!({}))], &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    let tools = &responses[0]["result"]["tools"];
    let text = serde_json::to_string(tools).unwrap();

    // 与 `src/tools.rs` 同一套确定性估算式（max(bytes/4, words + cjk)）。
    let by_bytes = text.len().div_ceil(4);
    let cjk = text
        .chars()
        .filter(|c| matches!(*c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef))
        .count();
    let estimate = by_bytes.max(text.split_whitespace().count() + cjk);
    assert!(
        estimate <= 1500,
        "工具 schema 估算 {estimate} tokens（bytes/4={by_bytes}），超过 AC-12 的 1500"
    );
    // 贴计数：交付时要写这个数
    println!("tools/list schema_tokens={estimate}");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 9. query 的三种 format 与 limit 上限
// ---------------------------------------------------------------------------

#[test]
fn 查询三种_format_一致且超_limit_报码() {
    let root = temp_root("query");
    let run = run_in(&root, &[tool_call(1, "eval", json!({ "source": MODEL }))], &[]);
    let model_id = model_id_from(&run);

    let frames = vec![
        tool_call(2, "query", json!({ "model_id": model_id, "query": "Station -> Device -> Alarm", "format": "json" })),
        tool_call(3, "query", json!({ "model_id": model_id, "query": "Station -> Device -> Alarm", "format": "jsonl" })),
        tool_call(4, "query", json!({ "model_id": model_id, "query": "Station -> Device -> Alarm", "format": "table" })),
        tool_call(5, "query", json!({ "model_id": model_id, "query": "Station -> Device -> Alarm", "limit": 0 })),
        tool_call(6, "query", json!({ "model_id": model_id, "query": "Station => Device" })),
        tool_call(7, "query", json!({ "model_id": model_id, "query": "Station[ST-001] -> Device -> Alarm" })),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);

    let json = envelope(&responses[0]);
    assert_eq!(json["data"]["rows"].as_array().unwrap().len(), 1);
    let jsonl = envelope(&responses[1]);
    assert_eq!(
        jsonl["data"]["rows"], json["data"]["rows"],
        "jsonl 与 json 的 rows 必须一致"
    );
    assert_eq!(jsonl["data"]["text"].as_str().unwrap().lines().count(), 1);
    let table = envelope(&responses[2]);
    assert!(table["data"]["text"].as_str().unwrap().starts_with("Station\tDevice\tAlarm"));

    assert_eq!(code_of(error_envelope(&responses[3])), Some("ONTO-MCP-001"), "limit=0 必须报参数错误");
    assert_eq!(code_of(envelope(&responses[4])), Some("ONTO-QUERY-001"), "坏路径必须报查询错误");
    assert_eq!(envelope(&responses[5])["ok"], json!(true), "键限定应当照常命中");
    assert_eq!(
        envelope(&responses[5])["data"]["rows"][0]["Device"],
        json!("pv:Device/INV-001")
    );
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 10. 未知参数被拒绝（additionalProperties: false 的运行时对应）
// ---------------------------------------------------------------------------

#[test]
fn 未知参数与未知导出格式都被显式拒绝() {
    let root = temp_root("unknown");
    let run = run_in(&root, &[tool_call(1, "eval", json!({ "source": MODEL }))], &[]);
    let model_id = model_id_from(&run);

    let frames = vec![
        tool_call(2, "eval", json!({ "source": MODEL, "strict": true, "typo": 1 })),
        tool_call(3, "export", json!({ "model_id": model_id, "format": "sql", "path": "out/a.sql" })),
    ];
    let run = run_in(&root, &frames, &[]);
    let responses = parse_responses(&run.stdout);
    let unknown_param = error_envelope(&responses[0]);
    assert_eq!(code_of(unknown_param), Some("ONTO-MCP-001"));
    assert!(
        unknown_param["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("typo"),
        "诊断必须点名未知参数: {unknown_param}"
    );
    let unsupported = error_envelope(&responses[1]);
    assert_eq!(code_of(unsupported), Some("ONTO-MCP-001"));
    assert!(
        !root.join("out/a.sql").exists(),
        "被拒绝的导出不许留下文件"
    );
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 11. AC-12/S3 四类非法输入：每类都报 ONTO-MCP-001(error)，且不吐栈、不崩、确定性
// ---------------------------------------------------------------------------

#[test]
fn 四类非法输入都报_onto_mcp_001_且运行两次字节相同() {
    // 四类（brief #231 点名）：① JSON 解析失败 ② 参数类型错 ③ 缺必填 ④ 未知工具
    let lines = vec![
        "{这不是 JSON".to_string(),
        tool_call(2, "eval", json!({ "source": 42 })).to_string(),
        tool_call(3, "inspect", json!({})).to_string(),
        tool_call(4, "__no_such_tool__", json!({})).to_string(),
        // 连接必须还活着
        request(5, "tools/list", json!({})).to_string(),
    ];
    let mut outputs = Vec::new();
    for _ in 0..2 {
        let root = temp_root("four-classes");
        let run = run_lines_in(&root, &lines, &[]);
        assert_eq!(run.code, 0, "不许以非 0 退出（不崩）: {}", run.stderr);
        assert!(!run.stderr.contains("panicked"), "不许吐栈: {}", run.stderr);
        let responses = parse_responses(&run.stdout);
        assert_eq!(responses.len(), lines.len());
        for (index, kind) in ["JSON 解析失败", "参数类型错", "缺必填", "未知工具"]
            .iter()
            .enumerate()
        {
            let envelope = error_envelope(&responses[index]);
            assert_eq!(
                code_of(envelope),
                Some("ONTO-MCP-001"),
                "{kind} 必须报 ONTO-MCP-001: {}",
                responses[index]
            );
            assert!(
                envelope["diagnostics"][0]["message"]
                    .as_str()
                    .is_some_and(|m| !m.trim().is_empty()),
                "{kind} 的诊断必须有可读说明（不能是空消息）: {}",
                responses[index]
            );
        }
        // 最后 tools/list 仍然可用
        assert!(
            responses[4]["result"]["tools"].as_array().is_some_and(|t| t.len() == 12),
            "非法输入之后 tools/list 必须仍然可用: {}",
            responses[4]
        );
        outputs.push(run.stdout.clone());
        let _ = fs::remove_dir_all(&root);
    }
    // R5：两次运行 stdout 逐字节相同（错误帧也一样，无时间戳/随机 ID）
    assert_eq!(outputs[0], outputs[1], "错误帧也必须确定性: 两次输出不同");
}

/// 用系统工具算 sha256（**外部**复核，不拿自己的实现给自己背书）。
fn external_sha256(bytes: &[u8]) -> String {
    use std::process::Command;
    for (program, args) in [("shasum", vec!["-a", "256"]), ("sha256sum", vec![])] {
        let mut child = match Command::new(program)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => continue,
        };
        child
            .stdin
            .as_mut()
            .expect("stdin 已 piped")
            .write_all(bytes)
            .unwrap();
        let output = child.wait_with_output().unwrap();
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(first) = text.split_whitespace().next() {
            return first.to_string();
        }
    }
    panic!("本机既没有 shasum 也没有 sha256sum，无法外部复核摘要");
}

// ---------------------------------------------------------------------------
// 10. OWL 2 五工具（03 §5 的「OWL 2 五工具」、02 §19.7 双入口、04 AC-30）
// ---------------------------------------------------------------------------

/// 干净的 OWL 2 本体：2 类 + 1 对象属性（domain/range）+ 1 数据属性 + 1 个体。
const OWL_CLEAN: &str = r#"Prefix(:=<http://e/>)
Prefix(owl:=<http://www.w3.org/2002/07/owl#>)
Ontology(<http://e/clean>
Declaration(Class(:A))
Declaration(Class(:B))
Declaration(ObjectProperty(:p))
Declaration(DataProperty(:d))
Declaration(NamedIndividual(:i))
SubClassOf(:A :B)
ObjectPropertyDomain(:p :A)
ObjectPropertyRange(:p :B)
DataPropertyDomain(:d :A)
DataPropertyRange(:d xsd:integer)
ClassAssertion(:A :i)
)"#;

/// 五类结构违规各命中至少一条（AC-26 的样本形状）。
const OWL_BAD: &str = r#"Prefix(:=<http://e/>)
Ontology(<http://e/bad>
Declaration(Class(:Bird))
Declaration(NamedIndividual(:Bird))
Declaration(ObjectProperty(:partOf))
TransitiveObjectProperty(:partOf)
Declaration(Class(:Wing))
Declaration(Class(:Whole))
SubClassOf(:Wing ObjectAllValuesFrom(:partOf :Whole))
Declaration(Class(:Cat))
Declaration(Class(:Dog))
DisjointClasses(:Cat :Dog)
Declaration(NamedIndividual(:bob))
ClassAssertion(:Cat :bob)
ClassAssertion(:Dog :bob)
Declaration(Class(:P))
SubClassOf(:P ObjectIntersectionOf(ObjectMinCardinality(3 :partOf) ObjectMaxCardinality(1 :partOf)))
SubClassOf(:Q :Ghost)
)"#;

fn write_model(root: &Path, name: &str, text: &str) -> String {
    let dir = root.join("models");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), text).unwrap();
    format!("models/{name}")
}

/// 五项工具都给出 03 §3.1 信封 + 契约里写的返回字段，且真的落了文件。
#[test]
fn owl_五工具都返回结构化信封且字段齐全() {
    let root = temp_root("owl-five");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);
    let frames = vec![
        request(1, "initialize", json!({})),
        tool_call(2, "owl_import", json!({ "path": path })),
        tool_call(3, "owl_export", json!({ "path": path })),
        tool_call(4, "owl_check", json!({ "path": path })),
        tool_call(5, "owl_profile", json!({ "path": path })),
        tool_call(6, "owl_render", json!({ "view": "class-hierarchy", "path": path })),
        tool_call(7, "owl_render", json!({ "view": "property-matrix", "path": path })),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    assert_eq!(responses.len(), frames.len());

    // initialize：预算计数仍是 AC-12 的那个数（十二个工具也没超 1500）。
    let tokens = responses[0]["result"]["_meta"]["schema_tokens"].as_u64().unwrap();
    assert!(tokens <= 1500, "schema_tokens={tokens}");

    let import = envelope(&responses[1]);
    assert_eq!(import["ok"], json!(true), "{import}");
    let data = &import["data"];
    assert_eq!(data["iri"], json!("http://e/clean"));
    assert_eq!(data["format"], json!("functional"));
    assert_eq!(data["path"], json!(path));
    assert_eq!(data["axioms"], json!(11), "公理计数必须给（03 §5 表格）: {data}");
    assert_eq!(data["classes"], json!(2));
    assert_eq!(data["object_properties"], json!(1));
    assert_eq!(data["data_properties"], json!(1));
    assert_eq!(data["named_individuals"], json!(1));

    let export = envelope(&responses[2]);
    assert_eq!(export["ok"], json!(true), "{export}");
    let out = export["data"]["out"].as_str().unwrap().to_string();
    assert_eq!(out, "out/model.ofn");
    let written = fs::read(root.join(&out)).unwrap();
    assert_eq!(export["data"]["bytes"], json!(written.len()));
    // AC-28 的同款做法：哈希由**系统工具**复核，不拿自己的实现给自己背书。
    assert_eq!(
        export["data"]["sha256"].as_str().unwrap(),
        external_sha256(&written)
    );

    let check = envelope(&responses[3]);
    assert_eq!(check["ok"], json!(true), "{check}");
    assert_eq!(check["diagnostics"], json!([]));
    assert_eq!(check["data"]["clean"], json!(true));
    let counts = check["data"]["counts"].as_object().unwrap();
    assert_eq!(counts.len(), 5, "五类各给一个计数: {counts:?}");
    for kind in [
        "non-simple-property",
        "punning",
        "disjoint-classes-conflict",
        "cardinality",
        "undeclared-iri",
    ] {
        assert!(counts.contains_key(kind), "缺类别 `{kind}`: {counts:?}");
    }

    let profile = envelope(&responses[4]);
    assert_eq!(profile["ok"], json!(true), "{profile}");
    assert_eq!(profile["data"]["profile"], json!("EL"));
    // AC-27：输出里必须显式写「只判语法，不判蕴含」。
    let notice = profile["data"]["scope_notice"].as_str().unwrap();
    assert!(notice.contains("只判语法"), "scope_notice={notice}");
    assert!(notice.contains("不判蕴含"), "scope_notice={notice}");

    for index in [5, 6] {
        let render = envelope(&responses[index]);
        assert_eq!(render["ok"], json!(true), "{render}");
        assert!(render["data"]["stats"]["nodes"].as_u64().unwrap() >= 1);
        let svg = fs::read(root.join(render["data"]["out"].as_str().unwrap())).unwrap();
        assert_eq!(render["data"]["bytes"], json!(svg.len()));
        assert_eq!(
            render["data"]["sha256"].as_str().unwrap(),
            external_sha256(&svg)
        );
        let text = String::from_utf8(svg).unwrap();
        assert!(text.starts_with("<svg"), "必须是 SVG: {}", &text[..40.min(text.len())]);
    }
    // 两个视图的输出文件不同名（否则后一个会覆盖前一个）。
    assert_ne!(
        responses[5]["result"]["structuredContent"]["data"]["out"],
        responses[6]["result"]["structuredContent"]["data"]["out"]
    );
    let _ = fs::remove_dir_all(&root);
}

/// AC-30 的 MCP 侧判据：**同一份文件**既走 MCP 进程、也直调 `onto_owl` 库函数，
/// 两边的诊断三元组必须逐条相等 —— 这证明 MCP 里没有另写一套检查。
#[test]
fn owl_check_与库函数给出同一诊断集合() {
    let root = temp_root("owl-same");
    let path = write_model(&root, "bad.ofn", OWL_BAD);

    // 直调库函数（与 CLI 契约里"只调库函数"是同一次调用）。
    let text = fs::read_to_string(root.join(&path)).unwrap();
    let options = onto_owl::syntax::ReadOptions { require_declared: false };
    let ontology = onto_owl::syntax::read_functional_with_options(&text, &path, &options)
        .expect("样本必须能被 Functional Syntax 读入");
    let report = onto_owl::check::check_report(&ontology);
    let expected: Vec<Value> = report
        .violations
        .iter()
        .map(|violation| {
            json!({
                "code": violation.diagnostic.code,
                "severity": violation.diagnostic.severity,
                "subject": violation.diagnostic.subject,
            })
        })
        .collect();
    assert_eq!(expected.len(), report.violations.len());
    // 五类都要有（样本形状正确性自检；否则"两边相等"可能只是两边都空）。
    let kinds: Vec<&str> = report.kinds().into_iter().map(|k| k.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "non-simple-property",
            "punning",
            "disjoint-classes-conflict",
            "cardinality",
            "undeclared-iri"
        ],
        "样本必须五类各命中一条"
    );

    let run = run_in(
        &root,
        &[tool_call(1, "owl_check", json!({ "path": path }))],
        &[],
    );
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    let check = envelope(&responses[0]);
    assert_eq!(check["ok"], json!(false), "结构违规必须让信封 ok=false: {check}");
    let actual: Vec<Value> = check["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            json!({
                "code": diagnostic["code"],
                "severity": diagnostic["severity"],
                "subject": diagnostic["subject"],
            })
        })
        .collect();
    // 有序逐条相等（AC-30 判的是有序集合，这里比更严）。
    assert_eq!(actual, expected, "MCP 与库函数的诊断集合分叉了");
    // 每条都要带 subject 与 hint（03 §5 表格：每类带 subject/hint）。
    for diagnostic in check["diagnostics"].as_array().unwrap() {
        assert!(diagnostic["subject"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(diagnostic["hint"].as_str().is_some_and(|s| !s.trim().is_empty()));
    }
    let _ = fs::remove_dir_all(&root);
}

/// 推理工具**不存在**（NG-01）：调用 `owl_reason` 只得到「未知工具」，且不影响服务。
#[test]
fn 推理工具不存在且未知工具不崩服务() {
    let root = temp_root("owl-noreason");
    let frames = vec![
        tool_call(1, "owl_reason", json!({ "path": "models/clean.ofn" })),
        tool_call(2, "classify", json!({})),
        tool_call(3, "consistency", json!({})),
        request(4, "tools/list", json!({})),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    for index in [0, 1, 2] {
        let data = error_envelope(&responses[index]);
        assert_eq!(code_of(data), Some("ONTO-MCP-001"));
        let hint = data["diagnostics"][0]["hint"].as_str().unwrap_or_default();
        assert!(hint.contains("owl_check"), "hint 必须列出可用工具: {hint}");
    }
    let names: Vec<String> = responses[3]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect();
    for forbidden in ["owl_reason", "classify", "consistency"] {
        assert!(!names.iter().any(|n| n == forbidden), "不许有 `{forbidden}`: {names:?}");
    }
    assert_eq!(names.len(), 12, "工具面必须恰好十二个: {names:?}");
    let _ = fs::remove_dir_all(&root);
}

/// 非法输入：越界路径 / 未知格式 / 未知视图 / 缺参数，全部是参数层错误且**零写入**。
#[test]
fn owl_非法参数报_mcp_001_且越界不写字节() {
    let root = temp_root("owl-bad-args");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);
    let frames = vec![
        tool_call(1, "owl_import", json!({ "path": "../../etc/passwd" })),
        // `jsonld` 是真未知格式（`rdfxml` 现在是支持格式——见下面「格式面同源」用例）
        tool_call(2, "owl_export", json!({ "path": path, "format": "jsonld" })),
        tool_call(
            3,
            "owl_export",
            json!({ "path": path, "format": "functional", "out": "../../escape.ofn" }),
        ),
        tool_call(4, "owl_render", json!({ "view": "schema", "path": path })),
        tool_call(5, "owl_render", json!({ "view": "class-hierarchy" })),
        tool_call(6, "owl_check", json!({ "path": path, "strict": true })),
        request(7, "tools/list", json!({})),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    // 1: 越界路径 ⇒ 参数层？不，越界是**执行期**错误（SEC-001），留在 result + isError。
    let escaped = envelope(&responses[0]);
    assert_eq!(escaped["ok"], json!(false));
    assert_eq!(code_of(escaped), Some("ONTO-SEC-001"));
    // 2 与 6: 参数层错误（未知格式 / 未知参数），走 JSON-RPC error + error.data 信封。
    for index in [1, 5] {
        let data = error_envelope(&responses[index]);
        assert_eq!(code_of(data), Some("ONTO-MCP-001"), "{}", responses[index]);
    }
    // 3: 越界 out ⇒ 执行期 SEC-001，且沙箱外不出现文件。
    let escape_out = envelope(&responses[2]);
    assert_eq!(code_of(escape_out), Some("ONTO-SEC-001"));
    assert!(!root.join("../../escape.ofn").exists());
    // 4: 未知视图 ⇒ 参数层错误。
    let bad_view = error_envelope(&responses[3]);
    let message = bad_view["diagnostics"][0]["message"].as_str().unwrap();
    assert!(message.contains("class-hierarchy"), "message={message}");
    // 服务没坏
    assert_eq!(responses[6]["result"]["tools"].as_array().unwrap().len(), 12);
    let _ = fs::remove_dir_all(&root);
}

/// AC-28 的 MCP 侧判据：两个视图各跑两次（**两个独立进程**），`sha256` 必须相同。
#[test]
fn owl_render_两次运行哈希相同且无绝对路径() {
    let root = temp_root("owl-render-twice");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);
    let mut digests: Vec<(String, String)> = Vec::new();
    for _ in 0..2 {
        let frames = vec![
            tool_call(1, "owl_render", json!({ "view": "class-hierarchy", "path": path })),
            tool_call(2, "owl_render", json!({ "view": "property-matrix", "path": path })),
        ];
        let run = run_in(&root, &frames, &[]);
        assert_eq!(run.code, 0, "stderr: {}", run.stderr);
        let responses = parse_responses(&run.stdout);
        let first = envelope(&responses[0]);
        let second = envelope(&responses[1]);
        digests.push((
            first["data"]["sha256"].as_str().unwrap().to_string(),
            second["data"]["sha256"].as_str().unwrap().to_string(),
        ));
        // 产物里不出现绝对路径（03 §1.2）
        let svg = fs::read(root.join(first["data"]["out"].as_str().unwrap())).unwrap();
        let text = String::from_utf8(svg).unwrap();
        assert!(!text.contains("/tmp/"), "SVG 不得含绝对路径");
        assert!(!text.contains(root.to_str().unwrap()), "SVG 不得含 --root 绝对路径");
    }
    assert_eq!(digests[0].0, digests[1].0, "class-hierarchy 两次哈希必须相同");
    assert_eq!(digests[0].1, digests[1].1, "property-matrix 两次哈希必须相同");
    assert_ne!(digests[0].0, digests[0].1, "两个视图的产物不该相同");
    let _ = fs::remove_dir_all(&root);
}


// ---------------------------------------------------------------------------
// 11. OWL 2 编辑面（03 §5 的 `owl_edit` / `owl_diff`、02 §19.8、04 AC-31/AC-32）
// ---------------------------------------------------------------------------

/// 与 [`OWL_CLEAN`] **语义相同**、但前缀名/公理顺序/IRI 写法全不同（AC-32 第 1 条的样本）。
const OWL_CLEAN_SAME: &str = r#"Prefix(ex:=<http://e/>)
Ontology(<http://e/clean>
Declaration(NamedIndividual(<http://e/i>))
Declaration(DataProperty(<http://e/d>))
Declaration(ObjectProperty(<http://e/p>))
Declaration(Class(<http://e/B>))
Declaration(Class(<http://e/A>))
SubClassOf(<http://e/A> <http://e/B>)
ObjectPropertyDomain(<http://e/p> <http://e/A>)
ObjectPropertyRange(<http://e/p> <http://e/B>)
DataPropertyDomain(<http://e/d> <http://e/A>)
DataPropertyRange(<http://e/d> <http://www.w3.org/2001/XMLSchema#integer>)
ClassAssertion(<http://e/A> <http://e/i>)
)"#;

/// `owl_edit` 的幂等（AC-31 第 1 条）、重命名完整性（第 3 条）、`out` 写盘可复现。
#[test]
fn owl_edit_幂等且重命名完整且写盘可复现() {
    let root = temp_root("owl-edit");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);
    // 就地编辑会用 `write_functional_string` 回写，而它**只写全 IRI、不写 `Prefix(...)`**
    // （02 §19.3 的写出契约）。所以「连做两次」的样本必须用全 IRI——用缩写的话第二次
    // 读入时文档里已没有前缀声明，库会（正确地）报「前缀未声明」。缩写形态见下一条用例。
    let add = vec![
        "Declaration(Class(<http://e/C>))",
        "SubClassOf(<http://e/A> <http://e/C>)",
    ];
    let frames = vec![
        // 1/2：同一批 add 在**同一文件上**连做两次（就地编辑，`out` 指回 `path`）
        tool_call(
            1,
            "owl_edit",
            json!({ "path": path, "add": add, "out": path }),
        ),
        tool_call(
            2,
            "owl_edit",
            json!({ "path": path, "add": add, "out": path }),
        ),
        // 3：remove 一条不存在的公理 ⇒ changed=false（幂等），且不落盘
        tool_call(
            3,
            "owl_edit",
            json!({ "path": path, "remove": ["SubClassOf(<http://e/No> <http://e/Such>)"] }),
        ),
        // 4：没有任何操作 ⇒ 参数层错误（不猜「什么都不做」）
        tool_call(4, "owl_edit", json!({ "path": path })),
        // 5：rename 形状错 ⇒ 参数层错误
        tool_call(5, "owl_edit", json!({ "path": path, "rename": "http://e/p" })),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);

    let first = envelope(&responses[0]);
    assert_eq!(first["ok"], json!(true), "{first}");
    assert_eq!(first["data"]["changed"], json!(true));
    assert_eq!(first["data"]["affected"], json!(2));
    assert_eq!(
        first["data"]["outcomes"],
        json!([{ "changed": true, "affected": 1 }, { "changed": true, "affected": 1 }])
    );

    let second = envelope(&responses[1]);
    assert_eq!(second["data"]["changed"], json!(false), "重复 add 必须 false: {second}");
    assert_eq!(second["data"]["affected"], json!(0));
    assert_eq!(
        second["data"]["outcomes"],
        json!([{ "changed": false, "affected": 0 }, { "changed": false, "affected": 0 }])
    );

    // 幂等的字节判据：第二次的产物与第一次**逐字节相同**（文件没被改动），
    // 且两次信封里的 sha256 是同一串（由系统 `shasum` 外部复核，不拿自己给自己背书）。
    let e1 = fs::read(root.join(&path)).unwrap();
    assert_eq!(
        first["data"]["sha256"].as_str().unwrap(),
        external_sha256(&e1),
        "信封里的 sha256 必须校验真实字节"
    );
    assert_eq!(
        first["data"]["sha256"], second["data"]["sha256"],
        "幂等的 add 不该改变字节"
    );
    let text = String::from_utf8(e1.clone()).unwrap();
    assert!(text.contains("Declaration(Class(<http://e/C>))"), "{text}");
    assert!(text.contains("SubClassOf(<http://e/A> <http://e/C>)"), "{text}");
    // 加进去的东西必须能被 **闭世界** 的 owl_import 读回（11 + 2 = 13 条公理）
    let imported = tool_data(&root, "owl_import", json!({ "path": path }));
    assert_eq!(imported["ok"], json!(true), "{imported}");
    assert_eq!(imported["data"]["axioms"], json!(13));

    let absent = envelope(&responses[2]);
    assert_eq!(absent["data"]["changed"], json!(false), "{absent}");
    assert_eq!(absent["data"]["affected"], json!(0));
    assert!(absent["data"].get("out").is_none(), "没给 out 就不该写盘: {absent}");

    // 4/5 是参数层错误（JSON-RPC error + error.data 信封），服务不坏。
    for index in [3, 4] {
        let data = error_envelope(&responses[index]);
        assert_eq!(code_of(data), Some("ONTO-MCP-001"), "{}", responses[index]);
    }
    let _ = fs::remove_dir_all(&root);
}

/// `owl_edit` 的 `rename` 必须改到**所有**出现处（02 §19.8 的完整性判据），
/// 处数由库层给（入口层不自己数一遍）。
#[test]
fn owl_edit_重命名改到所有出现处() {
    let root = temp_root("owl-edit-rename");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);
    let frames = vec![tool_call(
        1,
        "owl_edit",
        json!({ "path": path, "rename": { "old": "http://e/p", "new": "http://e/q" }, "out": path }),
    )];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    let renamed = envelope(&responses[0]);
    assert_eq!(renamed["ok"], json!(true), "{renamed}");
    assert_eq!(renamed["data"]["changed"], json!(true));
    assert_eq!(
        renamed["data"]["affected"], json!(3),
        "`p` 出现三处（Declaration + domain + range）: {renamed}"
    );
    let text = fs::read_to_string(root.join(&path)).unwrap();
    assert!(!text.contains("http://e/p>"), "旧 IRI 一处都不许剩: {text}");
    assert_eq!(
        text.matches("http://e/q>").count(),
        3,
        "新 IRI 必须到三处: {text}"
    );
    let _ = fs::remove_dir_all(&root);
}

/// `owl_edit` 接受**基文档声明过的前缀**（`SubClassOf(:A :C)`），但不自己展开 IRI：
/// 搬运 `Prefix(...)` 给库的解析器，能不能解析由库判。`out` 省略 ⇒ 不写盘。
#[test]
fn owl_edit_沿用基文档的前缀声明且自己不做语法分析() {
    let root = temp_root("owl-edit-prefix");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);
    let frames = vec![
        tool_call(
            1,
            "owl_edit",
            json!({ "path": path, "add": ["Declaration(Class(:C))", "SubClassOf(:A :C)"] }),
        ),
        // 基文档没声明的前缀名 ⇒ 库报 PARSE-001（入口层不猜）
        tool_call(
            2,
            "owl_edit",
            json!({ "path": path, "add": ["SubClassOf(:A :nowhere)"] }),
        ),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    let data = envelope(&responses[0]);
    assert_eq!(data["ok"], json!(true), "基文档声明过 `:` 就该能解析: {data}");
    assert_eq!(data["data"]["changed"], json!(true));
    assert_eq!(data["data"]["affected"], json!(2));
    assert!(data["data"].get("out").is_none(), "没给 out 就不写盘: {data}");
    assert!(!root.join("out").exists(), "没给 out 不许创建 out/ 目录");
    let _ = fs::remove_dir_all(&root);
}

/// `owl_edit` 的 `add` 文本语法错 ⇒ 库的 PARSE 诊断原样透出（入口层不另写解析）。
#[test]
fn owl_edit_公理文本语法错走库诊断而不是自己解析() {
    let root = temp_root("owl-edit-parse");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);
    let frames = vec![tool_call(
        1,
        "owl_edit",
        json!({ "path": path, "add": ["SubClassOf(:A :B"] }),
    )];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    // 语法错是**执行期**失败（调用被执行了，读入失败），留在 result + isError。
    let data = envelope(&responses[0]);
    assert_eq!(data["ok"], json!(false), "{data}");
    let code = code_of(data).expect("必须有诊断码");
    assert_eq!(code, "ONTO-PARSE-001", "应当是库的语法诊断");
    let _ = fs::remove_dir_all(&root);
}

/// `owl_diff` 的 AC-32：语义相同的两份文档 ⇒ `added`/`removed` 都空；真改一条 ⇒ 只报一条；
/// 两次**独立进程**的 stdout 逐字节相同。
#[test]
fn owl_diff_语义相同为空_真改只报一条_两次字节相同() {
    let root = temp_root("owl-diff");
    let base = write_model(&root, "clean.ofn", OWL_CLEAN);
    let same = write_model(&root, "same.ofn", OWL_CLEAN_SAME);
    // 真改一条：在语义相同的基础上再加一条 `SubClassOf(:B :A)`（反向，确属新公理）。
    let extra = OWL_CLEAN_SAME.replace(
        "ClassAssertion(<http://e/A> <http://e/i>)\n)",
        "ClassAssertion(<http://e/A> <http://e/i>)\nSubClassOf(<http://e/B> <http://e/A>)\n)",
    );
    assert!(extra.contains("SubClassOf(<http://e/B> <http://e/A>)"), "{extra}");
    let changed = write_model(&root, "changed.ofn", &extra);

    let mut stdouts: Vec<String> = Vec::new();
    for _ in 0..2 {
        let frames = vec![
            tool_call(1, "owl_diff", json!({ "base": base, "ours": same })),
            tool_call(2, "owl_diff", json!({ "base": base, "ours": changed })),
        ];
        let run = run_in(&root, &frames, &[]);
        assert_eq!(run.code, 0, "stderr: {}", run.stderr);
        let responses = parse_responses(&run.stdout);
        let equal = envelope(&responses[0]);
        assert_eq!(equal["ok"], json!(true), "{equal}");
        assert_eq!(equal["data"]["added"], json!([]), "语义相同不许报增: {equal}");
        assert_eq!(equal["data"]["removed"], json!([]), "语义相同不许报删: {equal}");
        assert_eq!(equal["data"]["total_changes"], json!(0), "{equal}");
        assert_eq!(equal["data"]["annotations_added"], json!([]), "{equal}");

        let real = envelope(&responses[1]);
        let added = real["data"]["added"].as_array().unwrap();
        assert_eq!(added.len(), 1, "只报真正增的那一条: {real}");
        assert_eq!(real["data"]["removed"], json!([]));
        assert!(
            added[0]["kind"]["SubClassOf"].is_array(),
            "added 里是公理本身: {}",
            added[0]
        );
        stdouts.push(run.stdout);
    }
    assert_eq!(stdouts[0], stdouts[1], "两次独立进程的 stdout 必须逐字节相同");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 10b. 格式面同源（04 AC-30 的能力面）：四种格式各 export + import，公理数一致
// ---------------------------------------------------------------------------

/// 03 §2.2 的四个格式值，与 `onto_cli::owl::FORMATS` 与 `owl::OWL_FORMATS` 同一集合。
const FORMATS: [&str; 4] = ["functional", "rdfxml", "turtle", "owlxml"];

/// 四种格式各一次 `owl_export` + 一次 `owl_import`，公理数必须与 functional 基准相同。
///
/// 判据（不是「能跑通」）：① 每个格式的产物真的落地且 `bytes > 0`；② 读回来的
/// `data.format` = 推断出的格式（写出的扩展名必须能被读入侧认回，否则往返靠人脑翻译）；
/// ③ 四种格式的**公理数与各类计数逐项相等**——格式是编码，不是语义。
#[test]
fn owl_四种格式各往返一次且公理数一致() {
    let root = temp_root("owl-formats");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);

    let baseline = tool_data(&root, "owl_import", json!({ "path": path }));
    assert_eq!(baseline["ok"], json!(true), "{baseline}");
    assert_eq!(
        baseline["data"]["format"],
        json!("functional"),
        "省略 format 时按扩展名（.ofn）判，不是硬编码默认值"
    );
    let axioms = baseline["data"]["axioms"].as_u64().unwrap();
    assert!(axioms >= 11, "样本至少 11 条公理，实际 {axioms}");

    let mut extensions: Vec<String> = Vec::new();
    for format in FORMATS {
        // --- export：`format` 是目标格式，源格式按扩展名（.ofn ⇒ functional）---
        let exported = tool_data(&root, "owl_export", json!({ "path": path, "format": format }));
        assert_eq!(exported["ok"], json!(true), "{format}: {exported}");
        assert_eq!(exported["data"]["format"], json!(format), "{format}");
        let out = exported["data"]["out"].as_str().unwrap().to_string();
        let bytes = exported["data"]["bytes"].as_u64().unwrap();
        assert!(bytes > 0, "{format} 产出 {bytes} 字节");
        assert_eq!(
            exported["data"]["sha256"].as_str().unwrap().len(),
            64,
            "{format} 必须给 sha256"
        );
        let ext = out.rsplit_once('.').unwrap().1.to_string();
        extensions.push(ext.clone());
        assert!(root.join(&out).is_file(), "{format} 产物必须落地: {out}");

        // --- import：不写 format，靠扩展名认回（写出扩展名 == 读入识别的扩展名）---
        let inferred = tool_data(&root, "owl_import", json!({ "path": out }));
        assert_eq!(inferred["ok"], json!(true), "{format}: {inferred}");
        assert_eq!(
            inferred["data"]["format"],
            json!(format),
            "扩展名 `.{ext}` 必须识别成 `{format}`"
        );
        assert_eq!(
            inferred["data"]["axioms"], baseline["data"]["axioms"],
            "{format} 往返后公理数必须与 functional 基准相同"
        );
        for key in [
            "classes",
            "object_properties",
            "data_properties",
            "annotation_properties",
            "named_individuals",
            "datatypes",
            "sub_class_of",
            "class_assertions",
        ] {
            assert_eq!(
                inferred["data"][key], baseline["data"][key],
                "{format} 往返后 `{key}` 必须不变（格式是编码，不是语义）"
            );
        }

        // --- 显式给 format 与靠扩展名推断必须同一条路 ---
        let explicit = tool_data(&root, "owl_import", json!({ "path": out, "format": format }));
        assert_eq!(explicit["data"], inferred["data"], "{format}: 两条路必须一致");
    }

    // 四种默认扩展名互不相同（否则 `.owl`/`.owx` 撞车就会静默换格式）
    extensions.sort_unstable();
    extensions.dedup();
    assert_eq!(extensions.len(), 4, "四种格式的默认扩展名必须互不相同");

    // R4：同一输入两次导出逐字节相同
    for format in FORMATS {
        let once = tool_data(&root, "owl_export", json!({ "path": path, "format": format }));
        let twice = tool_data(&root, "owl_export", json!({ "path": path, "format": format }));
        assert_eq!(once["data"]["sha256"], twice["data"]["sha256"], "{format}");
    }
    let _ = fs::remove_dir_all(&root);
}

/// 未知格式：报 `ONTO-MCP-001` + **列出四个可用格式**，且**不回退**到 functional（零写入）。
///
/// 「回退」有两种可观测形态，两种都必须被判掉：① 产物被落地（调用方以为成功）；
/// ② 信封 `ok=true` 且 `data.format` 变成了 functional。
#[test]
fn owl_未知格式报_mcp_001_并列出四种可用格式() {
    let root = temp_root("owl-unknown-format");
    let path = write_model(&root, "clean.ofn", OWL_CLEAN);
    // 先造一份真正的 OWL/XML 产物（第 5 帧要用它证明「大小写不敏感」不是把合法输入当未知）
    let run = run_in(
        &root,
        &[tool_call(0, "owl_export", json!({ "path": path, "format": "owlxml", "out": "out/m.owx" }))],
        &[],
    );
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let frames = vec![
        tool_call(1, "owl_import", json!({ "path": "out/m.owx", "format": "jsonld" })),
        tool_call(
            2,
            "owl_export",
            json!({ "path": path, "format": "n3", "out": "out/x.n3" }),
        ),
        // 别名也不算：`owx` 是扩展名不是格式名。诊断里列的是规范名，接受集不许比列出集大。
        tool_call(3, "owl_import", json!({ "path": "out/m.owx", "format": "owx" })),
        // 大小写不敏感：`OWLXML` 是**支持**的（否则是把合法输入当未知）
        tool_call(4, "owl_import", json!({ "path": "out/m.owx", "format": "OWLXML" })),
    ];
    let run = run_in(&root, &frames, &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);

    for index in [0, 1, 2] {
        let data = error_envelope(&responses[index]);
        assert_eq!(code_of(data), Some("ONTO-MCP-001"), "{}", responses[index]);
        let message = data["diagnostics"][0]["message"].as_str().unwrap();
        for format in FORMATS {
            assert!(message.contains(format), "诊断必须列出 `{format}`：{message}");
        }
    }
    assert!(
        !root.join("out/x.n3").exists(),
        "被拒绝的导出不许留下文件（回退会留下产物）"
    );
    let tolerant = envelope(&responses[3]);
    assert_eq!(tolerant["ok"], json!(true), "{tolerant}");
    assert_eq!(tolerant["data"]["format"], json!("owlxml"));
    let _ = fs::remove_dir_all(&root);
}

/// 小工具：在同一个 `--root` 上跑一次单工具调用并取整帧信封（`ok` + `data`）。
fn tool_data(root: &Path, name: &str, arguments: Value) -> Value {
    let run = run_in(root, &[tool_call(1, name, arguments)], &[]);
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let responses = parse_responses(&run.stdout);
    envelope(&responses[0]).clone()
}

