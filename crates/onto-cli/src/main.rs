//! `onto` 命令行入口（P0 命令面：03-接口与命令.md §2）。
//!
//! 本波（brief #50）只做 P0 的五件事：`eval` / `validate` / `lint?` / `tx` /
//! `export --format jsonld`。口径与退出码严格按 03 §2.3：
//!
//! | 退出码 | 含义 |
//! |---|---|
//! | 0 | 无 error 级诊断 |
//! | 1 | 有 error 级诊断（校验/lint 失败） |
//! | 2 | 用法错误（未知命令、缺参数） |
//! | 3 | 内部错误（如回滚后哈希不变的自检失败） |
//! | 4 | 版本或合并冲突（P0 无命令产出） |
//! | 5 | 安全 / IO / 权限（路径越界、文件不存在、锁占用） |
//!
//! 输出纪律：`--json` 只输出**一个**单行 JSON 对象（03 §3.1 信封），不混人读文本；
//! 人读输出刻意简化（文档允许）。默认不写时间戳/随机 ID/绝对路径（R4）。

mod args;
mod output;
mod pipeline;
mod sandbox;
mod spec;
mod tx;

use std::fs;

use serde_json::{json, Value};

use onto_core::api::{codes, Diagnostic, Envelope, ModelView, OntoError, Severity};
use onto_core::graph::Graph;
use onto_core::store::{atomic_write, content_hash};
use onto_export::jsonld;

use args::Args;
use output::Out;
use sandbox::Sandbox;

/// 模型格式版本（03 §八：与 CLI 版本分别版本化）。
const MODEL_FORMAT: &str = "0.1";

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let args = match args::parse(raw) {
        Ok(parsed) => parsed,
        Err(message) => return usage(&message),
    };
    if args.has("version") {
        println!(
            "onto {} (model_format {})",
            env!("CARGO_PKG_VERSION"),
            MODEL_FORMAT
        );
        return 0;
    }
    if args.has("help") || args.command.is_none() {
        print_help();
        return if args.has("help") { 0 } else { 2 };
    }

    // 03 §2.3：默认（不带 --level）只显示 error 级；warning/info 只影响显示，
    // 必须显式 --level 才输出。非法取值是用法错误（退出码 2），不静默当成默认。
    let level = match args.opt("level") {
        None => Severity::Error,
        Some(text) => match Severity::parse(text) {
            Some(level) => level,
            None => return usage("--level 只接受 error / warning / info"),
        },
    };
    let out = Out::from(&args, level);
    let sandbox = match Sandbox::new(args.opt("root")) {
        Ok(sandbox) => sandbox,
        Err(error) => return fail(&out, error),
    };

    match args.command.as_deref().unwrap_or_default() {
        "eval" => cmd_eval(&args, &out, &sandbox),
        "validate" => cmd_validate(&args, &out, &sandbox),
        "lint" => cmd_lint(&args, &out, &sandbox),
        "tx" => cmd_tx(&args, &out, &sandbox),
        "export" => cmd_export(&args, &out, &sandbox),
        "spec" => cmd_spec(&args, &out),
        other => usage(&format!(
            "未知命令 `{other}`：P0 只实现 {}",
            args::implemented_summary()
        )),
    }
}

fn print_help() {
    println!("onto {} (model_format {MODEL_FORMAT})", env!("CARGO_PKG_VERSION"));
    println!("用法: onto <命令> [参数]");
    println!("已实现: {}", args::implemented_summary());
    println!("全局参数: --json --root <dir> --strict --quiet --level <info|warning|error> --version --help");
    println!("显示级别: 默认只显示 error（03 §2.3）；warning/info 需显式 --level");
}

// ---------------------------------------------------------------------------
// spec
// ---------------------------------------------------------------------------

/// `onto spec --json`：语言参考 + 诊断码表的机器可读来源（03 §2.1、§八）。
///
/// 判据：退出码 0；`data.codes.table` 覆盖 03 §4 全表（取自 `onto_core::diagnostics`，
/// 不手抄），因此实现实际报出的每个码都能在这里查到。
fn cmd_spec(args: &Args, out: &Out) -> i32 {
    // `--gbnf`（03 §2.2）未实现：由 [`args::UNIMPLEMENTED_OPTIONS`] 在解析期显式拒绝，
    // 不会静默走到这里。当前只提供 `--json`。
    let _ = args;
    finish(out, Some(spec::data()), Vec::new())
}

// ---------------------------------------------------------------------------
// eval
// ---------------------------------------------------------------------------

fn cmd_eval(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let Some(file) = args.positionals.first() else {
        return usage("eval 需要一个源文件：onto eval <file.onto>");
    };
    let (input, shown) = match read_input(sb, file) {
        Ok(pair) => pair,
        Err(error) => return fail(out, error),
    };
    let strict = args.has("strict");
    // 03 §2.1：`eval` 按扩展名/内容识别输入格式。`.onto`（DSL）跑完整管线；
    // `.jsonld` 走 JSON-LD 回读（AC-07 的同构回读由此可从命令行取证）。
    let format = input.format_name();
    let (graph, diagnostics) = match input {
        Input::Dsl(source) => match pipeline::check_source(&source, &shown, strict) {
            Ok(checked) => (checked.graph, checked.diagnostics),
            Err(diagnostics) => return finish(out, None, diagnostics),
        },
        Input::JsonLd(bytes) => match jsonld::import_jsonld(&bytes) {
            // 回读得到的是完整图（含 schema），因此只跑“对已有图”的检查。
            Ok(graph) => {
                let checked = pipeline::check_graph_only(&graph, strict);
                (checked.graph, checked.diagnostics)
            }
            Err(error) => return fail(out, error),
        },
    };
    if diagnostics.iter().any(Diagnostic::is_error) {
        // 02 §5.2：校验失败不出快照（写一份带着 error 的快照等于把缺陷固化）
        return finish(out, None, diagnostics);
    }

    let bytes = match graph.to_canonical_bytes() {
        Ok(bytes) => bytes,
        Err(error) => return fail(out, error),
    };
    let snapshot_rel = args.opt("out").unwrap_or(".onto/snapshot.json");
    let snapshot_path = match sb.output(snapshot_rel) {
        Ok(path) => path,
        Err(error) => return fail(out, error),
    };
    if let Err(error) = atomic_write(&snapshot_path, &bytes) {
        return fail(out, error);
    }
    let hash = content_hash(&bytes);
    let data = json!({
        // v1 只有 FNV-1a 64（onto_core::store::content_hash），没有 sha256；
        // 这两个键同值是已知限制，已上板（#50 的 note），不是两个不同的哈希。
        "model_id": hash,
        "snapshot_hash": hash,
        "snapshot": sb.display(&snapshot_path),
        "source": shown,
        // 回读格式：`.onto`（DSL）或 `jsonld`。AC-07 用它区分“源”与“回读物”。
        "format": format,
        "counts": counts(&graph),
        // AC-07 的机读判据面（04 §3.2「节点集合（按标识）」「边集合（按 from,type,to）」）：
        // 源与回读物各跑一次 eval，这一块的集合必须逐项相等。排序固定（R4）。
        "identity": identity(&graph),
    });
    finish(out, Some(data), diagnostics)
}

// ---------------------------------------------------------------------------
// validate / lint
// ---------------------------------------------------------------------------

fn cmd_validate(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    run_check(args, out, sb)
}

fn cmd_lint(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    run_check(args, out, sb)
}

/// `validate` 与 `lint` 共用：不给源文件时校验 `.onto/snapshot.json`（03 §七 的用法）。
fn run_check(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let strict = args.has("strict");
    let (data, diagnostics) = match args.positionals.first() {
        Some(file) => {
            let (source, shown) = match read_source(sb, file) {
                Ok(pair) => pair,
                Err(error) => return fail(out, error),
            };
            match pipeline::check_source(&source, &shown, strict) {
                Ok(checked) => (
                    Some(json!({ "file": shown, "counts": counts(&checked.graph) })),
                    checked.diagnostics,
                ),
                Err(diagnostics) => (None, diagnostics),
            }
        }
        None => {
            let (graph, shown) = match load_snapshot(sb) {
                Ok(pair) => pair,
                Err(error) => return fail(out, error),
            };
            let checked = pipeline::check_graph_only(&graph, strict);
            (
                Some(json!({ "file": shown, "counts": counts(&checked.graph) })),
                checked.diagnostics,
            )
        }
    };

    if diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, diagnostics);
    }
    finish(out, data, diagnostics)
}

// ---------------------------------------------------------------------------
// tx
// ---------------------------------------------------------------------------

fn cmd_tx(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let id = args.opt("id").unwrap_or(tx::DEFAULT_ID).to_string();
    match args.positionals.first().map(String::as_str) {
        Some("begin") => match tx::begin(sb, &id) {
            Ok(state) => finish(
                out,
                Some(json!({
                    "tx_id": state.id,
                    "status": "open",
                    "base_hash": state.base_hash,
                })),
                Vec::new(),
            ),
            Err(error) => fail(out, error),
        },
        Some("write") => {
            let Some(file) = args.opt("file") else {
                return usage("tx write 需要 --file <源文件>");
            };
            let (source, shown) = match read_source(sb, file) {
                Ok(pair) => pair,
                Err(error) => return fail(out, error),
            };
            let checked = match pipeline::check_source(&source, &shown, args.has("strict")) {
                Ok(checked) => checked,
                Err(diagnostics) => return finish(out, None, diagnostics),
            };
            if checked.has_errors() {
                // AC-11 的"写入非法数据"：管线有 error 就拒绝写，快照一个字节都不动。
                // 不额外伪造一条诊断（R2）：拒绝是 error 诊断的**后果**，用 status 明示，
                // 诊断数组里只放真实原因。
                return finish(
                    out,
                    Some(json!({
                        "tx_id": id,
                        "status": "refused",
                        "snapshot_unchanged": true,
                    })),
                    checked.diagnostics,
                );
            }
            let bytes = match checked.graph.to_canonical_bytes() {
                Ok(bytes) => bytes,
                Err(error) => return fail(out, error),
            };
            let staged = match tx::write(sb, &id, &bytes) {
                Ok(hash) => hash,
                Err(error) => return fail(out, error),
            };
            finish(
                out,
                Some(json!({
                    "tx_id": id,
                    "status": "open",
                    "staged_hash": staged,
                    "source": shown,
                    "counts": counts(&checked.graph),
                })),
                checked.diagnostics,
            )
        }
        Some("commit") => match tx::commit(sb, &id) {
            Ok((base_hash, snapshot_hash)) => finish(
                out,
                Some(json!({
                    "tx_id": id,
                    "status": "committed",
                    "base_hash": base_hash,
                    "snapshot_hash": snapshot_hash,
                })),
                Vec::new(),
            ),
            Err(error) => fail(out, error),
        },
        Some("rollback") => match tx::rollback(sb, &id) {
            Ok((base_hash, snapshot_hash)) => {
                if let Err(error) = tx::assert_restored(&base_hash, &snapshot_hash) {
                    return fail(out, error);
                }
                finish(
                    out,
                    Some(json!({
                        "tx_id": id,
                        "status": "rolled_back",
                        "base_hash": base_hash,
                        "snapshot_hash": snapshot_hash,
                    })),
                    Vec::new(),
                )
            }
            Err(error) => fail(out, error),
        },
        Some(other) => usage(&format!(
            "未知 tx 动作 `{other}`：begin | write | commit | rollback"
        )),
        None => usage("tx 需要动作：begin | write | commit | rollback"),
    }
}

// ---------------------------------------------------------------------------
// export
// ---------------------------------------------------------------------------

fn cmd_export(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let Some(format) = args.opt("format") else {
        return usage("export 需要 --format（P0 只支持 jsonld）");
    };
    if format != "jsonld" {
        return fail(
            out,
            OntoError::new(
                codes::EXPORT_001,
                format!("v1 只支持 --format jsonld，不支持 `{format}`"),
            )
            .with_hint("shacl / jsonschema / sql / mermaid / svg 尚未实现（03 §2.2）"),
        );
    }

    let (graph, diagnostics, source) = match args.positionals.first() {
        Some(file) => {
            let (text, shown) = match read_source(sb, file) {
                Ok(pair) => pair,
                Err(error) => return fail(out, error),
            };
            match pipeline::check_source(&text, &shown, args.has("strict")) {
                Ok(checked) => (checked.graph, checked.diagnostics, shown),
                Err(diagnostics) => return finish(out, None, diagnostics),
            }
        }
        None => {
            let (graph, shown) = match load_snapshot(sb) {
                Ok(pair) => pair,
                Err(error) => return fail(out, error),
            };
            let checked = pipeline::check_graph_only(&graph, args.has("strict"));
            (checked.graph, checked.diagnostics, shown)
        }
    };

    // 有 error 就不导出：把带 error 的模型导出去，等于把已知的信息丢失固化进产物（R3）。
    if diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, diagnostics);
    }

    let bytes = match jsonld::export_jsonld_bytes(&graph) {
        Ok(bytes) => bytes,
        Err(error) => return fail(out, error),
    };
    let out_rel = args.opt("out").unwrap_or("out/model.jsonld");
    let target = match sb.output(out_rel) {
        Ok(path) => path,
        Err(error) => return fail(out, error),
    };
    if let Err(error) = atomic_write(&target, &bytes) {
        return fail(out, error);
    }
    finish(
        out,
        Some(json!({
            "source": source,
            "path": sb.display(&target),
            "format": "jsonld",
            "bytes": bytes.len(),
            "hash": content_hash(&bytes),
        })),
        diagnostics,
    )
}

// ---------------------------------------------------------------------------
// 公共小工具
// ---------------------------------------------------------------------------

/// `eval` 的输入形态（03 §2.1：按扩展名/内容自动识别）。
enum Input {
    /// `.onto` DSL 文本。
    Dsl(String),
    /// JSON-LD 字节（导出物回读）。
    JsonLd(Vec<u8>),
}

impl Input {
    /// 输出里的 `format` 字段：`onto` 或 `jsonld`。
    fn format_name(&self) -> &'static str {
        match self {
            Input::Dsl(_) => "onto",
            Input::JsonLd(_) => "jsonld",
        }
    }
}

/// 读源文件并按 03 §2.1 识别格式，返回 `(输入, 相对 --root 的显示路径)`。
///
/// 识别规则（确定，不靠猜）：
/// 1. 扩展名 `.jsonld` ⇒ JSON-LD；
/// 2. 扩展名 `.onto` ⇒ DSL；
/// 3. 其他/无扩展名 ⇒ 看内容：首个非空白字节是 `{` 且含 `@context` ⇒ JSON-LD，否则 DSL。
///    （DSL 声明一定以 `namespace`/`import`/... 开头，不可能以 `{` 开头。）
fn read_input(sb: &Sandbox, rel: &str) -> Result<(Input, String), OntoError> {
    let path = sb.input(rel)?;
    let shown = sb.display(&path);
    let bytes = fs::read(&path)
        .map_err(|e| OntoError::io(format!("读文件 {shown} 失败: {e}")).with_hint("路径相对 --root 解析"))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_jsonld = match ext.as_str() {
        "jsonld" => true,
        "onto" => false,
        _ => looks_like_jsonld(&bytes),
    };
    if is_jsonld {
        return Ok((Input::JsonLd(bytes), shown));
    }
    let text = String::from_utf8(bytes).map_err(|_| {
        OntoError::io(format!("读文件 {shown} 失败: 不是合法 UTF-8"))
            .with_hint("源文件必须是 UTF-8 文本；JSON-LD 请用 .jsonld 扩展名")
    })?;
    Ok((Input::Dsl(text), shown))
}

/// 内容嗅探：JSON 对象 + 带 `@context`（`import_jsonld` 只认自己导出的形态）。
fn looks_like_jsonld(bytes: &[u8]) -> bool {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace());
    matches!(start, Some(i) if bytes[i] == b'{')
        && bytes
            .windows(b"@context".len())
            .any(|w| w == b"@context")
}

/// 读源文件，返回 `(文本, 相对 --root 的显示路径)`。
fn read_source(sb: &Sandbox, rel: &str) -> Result<(String, String), OntoError> {
    let path = sb.input(rel)?;
    let text = fs::read_to_string(&path).map_err(|e| {
        OntoError::io(format!("读文件 {} 失败: {e}", sb.display(&path)))
            .with_hint("源文件必须是 UTF-8 文本；路径相对 --root 解析")
    })?;
    Ok((text, sb.display(&path)))
}

/// 从 `.onto/snapshot.json` 重建图（`validate`/`lint`/`export` 不带源文件时）。
fn load_snapshot(sb: &Sandbox) -> Result<(Graph, String), OntoError> {
    const REL: &str = ".onto/snapshot.json";
    let path = sb.input(REL)?;
    let bytes = fs::read(&path)
        .map_err(|e| OntoError::io(format!("读快照 {} 失败: {e}", sb.display(&path))))?;
    let graph = Graph::from_canonical_bytes(&bytes)?;
    Ok((graph, REL.to_string()))
}

/// 图的可比标识集合（04 §3.2 AC-07 的机读判据面，排序固定）。
fn identity(graph: &Graph) -> Value {
    let mut entities: Vec<&str> = graph.entity_ids().collect();
    entities.sort_unstable();
    let mut relations: Vec<String> = graph
        .relation_ids()
        .map(|id| {
            // `relation_ids` 来自同一张表，取不到就是内部不一致（不静默跳过）。
            let relation = graph
                .relation(id)
                .expect("relation_ids 与 relation() 必须来自同一张表");
            format!("{}|{}|{}", relation.from, relation.type_name, relation.to)
        })
        .collect();
    relations.sort_unstable();
    let mut types: Vec<&str> = graph.schema().types().map(|t| t.id.as_str()).collect();
    types.sort_unstable();
    json!({
        "entities": entities,
        "relations": relations,
        "types": types,
    })
}

fn counts(graph: &Graph) -> Value {
    json!({
        "types": graph.schema().types().count(),
        "properties": graph.schema().property_count(),
        "entities": graph.entity_count(),
        "relations": graph.relation_count(),
        "assertions": graph.assertion_count(),
    })
}

/// 输出信封并按 03 §2.3 给退出码（只看有没有 error 级诊断）。
fn finish(out: &Out, data: Option<Value>, diagnostics: Vec<Diagnostic>) -> i32 {
    let envelope = Envelope::new(data, diagnostics);
    let exit = if envelope.diagnostics.iter().any(Diagnostic::is_error) {
        1
    } else {
        0
    };
    out.emit(&envelope);
    exit
}

/// 把 `OntoError` 变成 03 §3.2 诊断，并按 03 §2.3 归类退出码。
fn fail(out: &Out, error: OntoError) -> i32 {
    let exit = match error.code.as_str() {
        codes::IO_001 | codes::STORE_001 | codes::SEC_001 | codes::LIMIT_001 => 5,
        codes::INTERNAL_001 => 3,
        codes::CONFLICT_001 => 4,
        _ => 1,
    };
    out.emit(&Envelope::failure(vec![error.into_diagnostic()]));
    exit
}

/// 用法错误（03 §2.3 退出码 2）。走 stderr，不伪造诊断码（R2：码表里没有"用法"族）。
fn usage(message: &str) -> i32 {
    eprintln!("onto: {message}");
    2
}
