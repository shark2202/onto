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

    let out = Out::from(&args);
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
    println!("全局参数: --json --root <dir> --strict --quiet --version --help");
}

// ---------------------------------------------------------------------------
// eval
// ---------------------------------------------------------------------------

fn cmd_eval(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let Some(file) = args.positionals.first() else {
        return usage("eval 需要一个源文件：onto eval <file.onto>");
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
        // 02 §5.2：校验失败不出快照（写一份带着 error 的快照等于把缺陷固化）
        return finish(out, None, checked.diagnostics);
    }

    let bytes = match checked.graph.to_canonical_bytes() {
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
        "counts": counts(&checked.graph),
    });
    finish(out, Some(data), checked.diagnostics)
}

// ---------------------------------------------------------------------------
// validate / lint
// ---------------------------------------------------------------------------

fn cmd_validate(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    run_check(args, out, sb, None)
}

fn cmd_lint(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let level = match args.opt("level") {
        None => None,
        Some(text) => match Severity::parse(text) {
            Some(level) => Some(level),
            None => return usage("--level 只接受 error / warning / info"),
        },
    };
    run_check(args, out, sb, level)
}

/// `validate` 与 `lint` 共用：不给源文件时校验 `.onto/snapshot.json`（03 §七 的用法）。
fn run_check(args: &Args, out: &Out, sb: &Sandbox, level: Option<Severity>) -> i32 {
    let strict = args.has("strict");
    let (data, mut diagnostics) = match args.positionals.first() {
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

    if let Some(level) = level {
        diagnostics.retain(|d| rank(d.severity) >= rank(level));
    }
    if diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, diagnostics);
    }
    finish(out, data, diagnostics)
}

fn rank(severity: Severity) -> u8 {
    match severity {
        Severity::Error => 2,
        Severity::Warning => 1,
        Severity::Info => 0,
    }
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
