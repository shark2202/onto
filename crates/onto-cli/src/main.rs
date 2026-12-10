//! `onto` 命令行入口（命令面：03-接口与命令.md §2）。
//!
//! 命令面分两波落地：P0 五件事（`eval` / `validate` / `lint` / `tx` /
//! `export --format jsonld`）与 P1 六件（`query` / `diff` / `merge` / `render` /
//! `mcp` / `export --format sql|shacl|mermaid|svg`）；W11 又把 `export --format`
//! 补到 03 §2.2 的八个值（+ `turtle` / `ntriples` / `jsonschema`）。口径与退出码严格按 03 §2.3：
//!
//! | 退出码 | 含义 |
//! |---|---|
//! | 0 | 无 error 级诊断 |
//! | 1 | 有 error 级诊断（校验/lint 失败） |
//! | 2 | 用法错误（未知命令、缺参数） |
//! | 3 | 内部错误（如回滚后哈希不变的自检失败） |
//! | 4 | 版本或合并冲突（三方合并未解决） |
//! | 5 | 安全 / IO / 权限（路径越界、文件不存在、锁占用） |
//!
//! 输出纪律：`--json` 只输出**一个**单行 JSON 对象（03 §3.1 信封），不混人读文本；
//! 人读输出刻意简化（文档允许）。默认不写时间戳/随机 ID/绝对路径（R4）。
//!
//! 本模块只做**接线**：各库（query/diff/lint/render/sql+shacl/rdf/owl）的口径与
//! 诊断全在各自 crate 内，入口层不改松、不去重、不静默丢（R3/R4）。
//!
//! W14 接上 OWL 2 的五条子命令（`onto owl import|export|check|profile|render`，
//! 03 §2.2）。它们全在 [`owl`] 模块里，本模块只负责把 `owl` 分发过去——
//! 02 §19.7 的「双入口同源」要求 CLI 与 MCP 调**同一个**库函数，所以入口层
//! 不得有属于自己的一条检查。

mod adapter;
mod args;
mod init;
mod output;
mod owl;
mod pipeline;
mod sandbox;
mod sha256;
mod spec;
mod tx;
mod watch;

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};

use onto_core::api::{codes, Diagnostic, Envelope, ModelView, OntoError, Severity, View};
use onto_core::diff::merge3;
use onto_core::graph::Graph;
use onto_core::query::{self, Filter};
use onto_core::store::{atomic_write, content_hash};
use onto_export::{jsonld, jsonschema, ntriples, shacl, sql, turtle};
use onto_render::{self as render_crate, Format as RenderFormat};

use adapter::Adapter;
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
    // 03 §1.1 / 05 Q-22：全局 `--adapter <file|stub>`（默认 file）。
    // 非法值报用法错（退出码 2）并**列出可用值**——不静默退回默认：
    // 一个打错的 `--adapter stubb` 若被当成 file，就会在不落盘/落盘之间给出
    // 一个与命令行写法不一致的结论（R3）。
    let adapter = match args.opt("adapter") {
        None => Adapter::default(),
        Some(value) => match Adapter::parse(value) {
            Some(adapter) => adapter,
            None => {
                return usage(&format!(
                    "--adapter 只接受 {}（默认 `{}`）：收到 `{value}`",
                    adapter::NAMES.join(" | "),
                    Adapter::default().name()
                ))
            }
        },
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
    // `--log` 的路径**先**校验：越界要在“活干完了才报错”之前就失败，
    // 否则 stdout 已经输出了一份 ok:true 而退出码是 5（同一次调用两个结论）。
    if let (Some(log), false) = (args.opt("log"), args.command.as_deref() == Some("mcp")) {
        if let Err(error) = sandbox.output(log) {
            return fail(&out, error);
        }
    }

    let exit = match args.command.as_deref().unwrap_or_default() {
        "eval" => cmd_eval(&args, &out, &sandbox, adapter),
        "validate" => cmd_validate(&args, &out, &sandbox, adapter),
        "lint" => cmd_lint(&args, &out, &sandbox, adapter),
        "tx" => cmd_tx(&args, &out, &sandbox, adapter),
        "query" => cmd_query(&args, &out, &sandbox, adapter),
        "diff" => cmd_diff(&args, &out, &sandbox),
        "merge" => cmd_merge(&args, &out, &sandbox),
        "render" => cmd_render(&args, &out, &sandbox, adapter),
        // 零 JS 实时渲染的写侧（brief #454 / AC-35）：轮询模型 → 字节变了才原子重写 SVG。
        "watch" => watch::cmd_watch(&args, &out, &sandbox, adapter),
        "mcp" => cmd_mcp(&args, &sandbox, adapter),
        "export" => cmd_export(&args, &out, &sandbox, adapter),
        "spec" => cmd_spec(&args, &out),
        // 人类友好缺口 ③（brief #464）：一条命令生成一个**当场能通过校验**的项目骨架。
        "init" => init::cmd_init(&args, &out, &sandbox),
        // OWL 2 命令面（03 §2.2 的 `owl import|export|check|profile|render|edit|diff`）。
        // 全部接线在 `owl` 模块里，本入口不改松任何判据（02 §19.7 同源要求）。
        "owl" => owl::cmd_owl(&args, &out, &sandbox),
        other => usage(&format!(
            "未知命令 `{other}`：已实现 {}",
            args::implemented_summary()
        )),
    };

    // 03 §1.1 `--log <path>`：追加一行 JSONL 运行日志（**不写模型正文**、不写时间戳，
    // 故日志本身也是确定的）。`mcp` 不在这里记：`--log` 已转给 onto-mcp 子进程，
    // 它自己写（两处都写会出现重复行）。
    if let (Some(log), false) = (args.opt("log"), args.command.as_deref() == Some("mcp")) {
        if let Err(error) = append_run_log(&sandbox, log, args.command.as_deref(), exit) {
            return fail(&out, error);
        }
    }
    exit
}

/// 追加一行运行日志（03 §1.1）。路径同样过 `--root` 沙箱（越界报 `ONTO-SEC-001`）。
fn append_run_log(
    sb: &Sandbox,
    rel: &str,
    command: Option<&str>,
    exit: i32,
) -> Result<(), OntoError> {
    use std::io::Write;
    let path = sb.output(rel)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| OntoError::io(format!("创建日志目录失败: {e}")))?;
    }
    let line = json!({
        "tool": "onto",
        "version": env!("CARGO_PKG_VERSION"),
        "model_format": MODEL_FORMAT,
        "command": command.unwrap_or_default(),
        "exit": exit,
        "ok": exit == 0,
    });
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| OntoError::io(format!("打开日志 {} 失败: {e}", sb.display(&path))))?;
    writeln!(file, "{line}")
        .map_err(|e| OntoError::io(format!("写日志 {} 失败: {e}", sb.display(&path))))
}

fn print_help() {
    println!("onto {} (model_format {MODEL_FORMAT})", env!("CARGO_PKG_VERSION"));
    println!("用法: onto <命令> [参数]");
    println!("已实现: {}", args::implemented_summary());
    println!("全局参数: --json --root <dir> --strict --quiet --level <info|warning|error> --log <path> --adapter <file|stub> --version --help");
    println!("适配器: --adapter file（默认，快照落盘）| stub（进程内内存，不落盘）；非法值退出码 2");
    println!("显示级别: 默认只显示 error（03 §2.3）；warning/info 需显式 --level");
    println!("query: onto query '<A -> B -> C>' [源文件] [--where '<段.属性 op 值>']... [--format table|json|jsonl] [--limit N]");
    println!("diff:  onto diff <base> <target> [--summary]");
    println!("merge: onto merge <base> <ours> <theirs> [--out <path>]（有冲突则退出码 4 且不写文件）");
    println!("init:   onto init [<dir>] [--template minimal|owl]（生成 model.onto + README.md；owl 另加 ontology.ofn；目标目录非空则拒绝，退出码 2）");
    println!("render: onto render --view schema|instance|evidence|state|impact [源文件] [--out <path.svg>]");
    println!("watch:  onto watch --emit <dir> [--views schema,instance,evidence,state,impact] [--interval <ms>] [--once] [<source>]（默认全视图/300ms；模型未变则零写入）");
    println!("export: onto export --format jsonld|shacl|sql|mermaid|svg [源文件] [--out <path>] [--view <view>]");
    println!("mcp:    onto mcp [--log <path>]（stdio MCP 服务，转发给 onto-mcp 二进制）");
    println!("owl:    onto owl import|export|check|profile|render <file.ofn> [--format functional] [--out <path>] [--view class-hierarchy|property-matrix]（不做推理，NG-01）");
    println!("owl:    onto owl edit <file.ofn> --add <axiom>... [--remove <axiom>]... [--rename <old> <new>] [--out <path>]（幂等，02 §19.8）");
    println!("owl:    onto owl diff <base.ofn> <ours.ofn> [--summary]（语义 diff，公理级，不是字节）");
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

fn cmd_eval(args: &Args, out: &Out, sb: &Sandbox, adapter: Adapter) -> i32 {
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
        // 快照输入（`onto eval v1.json`）：只重跑对图的检查，不重新解析。
        Input::Snapshot(bytes) => match Graph::from_canonical_bytes(&bytes) {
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
    // 03 §1.1 / 05 Q-22：规范字节走**适配器**的「存 → 取回」，再用读回的字节重建图。
    // `file`（默认）与接入适配器之前逐字节等价（同一个 `atomic_write`，同一条路径）；
    // `stub` 只存进进程内存储、不落盘（「内存」的字面语义）。
    let readback = match adapter.roundtrip(&snapshot_path, &bytes) {
        Ok(readback) => readback,
        Err(error) => return fail(out, error),
    };
    // 读回的字节必须能重建成**同一个**图：适配器只换存取路径，不改模型语义（AC-18）。
    let graph = match Graph::from_canonical_bytes(&readback) {
        Ok(graph) => graph,
        Err(error) => return fail(out, error),
    };
    let hash = content_hash(&bytes);
    let data = json!({
        // v1 只有 FNV-1a 64（onto_core::store::content_hash），没有 sha256；
        // 这两个键同值是已知限制，已上板（#50 的 note），不是两个不同的哈希。
        "model_id": hash,
        "snapshot_hash": hash,
        // 适配器只换承载：`stub` 下快照没有路径，输出一个不存在的路径就是假话（R3）。
        "snapshot": adapter.carrier(&snapshot_path, &sb.display(&snapshot_path)),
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

fn cmd_validate(args: &Args, out: &Out, sb: &Sandbox, adapter: Adapter) -> i32 {
    run_check(args, out, sb, false, adapter)
}

fn cmd_lint(args: &Args, out: &Out, sb: &Sandbox, adapter: Adapter) -> i32 {
    run_check(args, out, sb, true, adapter)
}

/// `validate` 与 `lint` 共用：不给源文件时校验 `.onto/snapshot.json`（03 §七 的用法）。
///
/// `lint` 比 `validate` 多一步：并 `onto_core::lint::check_lint_with`（02 §9 的
/// ONTO-LINT-001..008）。两者共用同一条管线，lint 码**只加不减**，因此
/// `validate` 的诊断集合不变（P0 的 AC-02/03/04/05 判据不受影响）。
fn run_check(args: &Args, out: &Out, sb: &Sandbox, lint: bool, adapter: Adapter) -> i32 {
    let strict = args.has("strict");
    let (graph, shown, mut diagnostics) = match args.positionals.first() {
        Some(file) => {
            let (source, shown) = match read_source(sb, file) {
                Ok(pair) => pair,
                Err(error) => return fail(out, error),
            };
            match pipeline::check_source(&source, &shown, strict) {
                Ok(checked) => (checked.graph, shown, checked.diagnostics),
                Err(diagnostics) => return finish(out, None, diagnostics),
            }
        }
        None => {
            let (graph, shown) = match load_snapshot(sb, adapter) {
                Ok(pair) => pair,
                Err(error) => return fail(out, error),
            };
            let checked = pipeline::check_graph_only(&graph, strict);
            (checked.graph, shown, checked.diagnostics)
        }
    };

    if lint {
        // LINT-003（过期主张）需要参考时刻、LINT-008（导出不兼容）需要目标格式，
        // 而 03 §2.2 的 `lint` 行没有对应参数（只有 --json/--strict/--level）。
        // 缺参数就是「该规则未触发」，不是「该规则通过」——已上板请 @lead 补参数，
        // 这里不偷偷默认一个格式（那会让 LINT-008 的结论依赖一个没写进文档的默认值）。
        let options = onto_core::lint::LintOptions::default();
        let extra = onto_core::lint::check_lint_with(&graph, &options);
        diagnostics.extend(if strict {
            extra.into_iter().map(Diagnostic::escalated).collect::<Vec<_>>()
        } else {
            extra
        });
    }

    let data = json!({ "file": shown, "counts": counts(&graph) });
    if diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, diagnostics);
    }
    finish(out, Some(data), diagnostics)
}

// ---------------------------------------------------------------------------
// tx
// ---------------------------------------------------------------------------

fn cmd_tx(args: &Args, out: &Out, sb: &Sandbox, adapter: Adapter) -> i32 {
    // `tx` 的契约是**持久提交**（02 §6.2：快照 + 变更日志都落盘）。内存适配器没有持久面，
    // 静默退回 file 会让「我用了 stub」与「事实上写了盘」不一致，所以显式拒绝。
    if adapter.is_stub() {
        return usage(&format!(
            "tx 需要持久写入 .onto/，--adapter stub（内存）不支持：用 --adapter file（可用值 {}）",
            adapter::NAMES.join(" | ")
        ));
    }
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

fn cmd_export(args: &Args, out: &Out, sb: &Sandbox, adapter: Adapter) -> i32 {
    // 03 §2.2 的八个格式值。`turtle`/`ntriples`/`jsonschema` 由 W11 接线
    // （库函数在 onto-export 的 turtle/ntriples/jsonschema 三个模块里）。
    const FORMATS: &[&str] = &[
        "jsonld",
        "shacl",
        "jsonschema",
        "sql",
        "mermaid",
        "svg",
        "turtle",
        "ntriples",
    ];
    let Some(format) = args.opt("format") else {
        return usage(
            "export 需要 --format：jsonld | shacl | jsonschema | sql | mermaid | svg | turtle | ntriples（03 §2.2）",
        );
    };
    if !FORMATS.contains(&format) {
        return usage(&format!(
            "未知 --format `{format}`：jsonld | shacl | jsonschema | sql | mermaid | svg | turtle | ntriples（03 §2.2）"
        ));
    }

    let strict = args.has("strict");
    let (graph, mut diagnostics, source) = match args.positionals.first() {
        Some(rel) => {
            let loaded = match load_or_exit(out, sb, rel, strict) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            (loaded.graph, loaded.diagnostics, loaded.source)
        }
        None => match load_snapshot(sb, adapter) {
            Ok((graph, shown)) => (graph, Vec::new(), shown),
            Err(error) => return fail(out, error),
        },
    };

    // 导出路径上，「降级有损」语义变成「目标格式无法表达」——回到 ONTO-LINT-008 warning
    // （009 是 lint 口径的 info，不该在导出时仍是 info）。
    for diagnostic in &mut diagnostics {
        if diagnostic.code == onto_core::api::codes::LINT_009 {
            diagnostic.code = onto_core::api::codes::LINT_008.to_owned();
            diagnostic.severity = onto_core::api::Severity::Warning;
        }
    }

    // 有 error 就不导出：把带 error 的模型导出去，等于把已知的信息丢失固化进产物（R3）。
    if diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, diagnostics);
    }

    // 03 §1.1 / 05 Q-22 + 04 AC-18：导出前必须过一遍**适配器检查点** ——
    // 规范字节交适配器存取路径，读回后再 `from_canonical_bytes` 重建图，然后才导出。
    // `file`（默认）与接入适配器之前等价（字节原样交回，只做同一个读回检查）；
    // `stub` 真的多走一次内存存取。产物与诊断因此必须与默认路径逐字节/逐条相同。
    let graph = match reload_through_adapter(out, adapter, &graph) {
        Ok(graph) => graph,
        Err(code) => return code,
    };

    // 渲染类格式（mermaid/svg）走 onto-render，视图默认 schema（03 §2.1 的 render 示例）。
    let view = match format {
        "mermaid" | "svg" => match export_view(args) {
            Ok(view) => Some(view),
            Err(message) => return usage(&message),
        },
        _ => None,
    };
    let out_rel = args.opt("out").unwrap_or(match format {
        "jsonld" => "out/model.jsonld",
        "shacl" => "out/model.shacl.ttl",
        "jsonschema" => "out/model.schema.json",
        "sql" => "out/model.sql",
        "mermaid" => "out/model.mmd",
        "turtle" => "out/model.ttl",
        "ntriples" => "out/model.nt",
        _ => "out/model.svg",
    });
    let target = match sb.output(out_rel) {
        Ok(path) => path,
        Err(error) => return fail(out, error),
    };

    // 每个格式交回（字节, 自带诊断）：有损清单不吞（R3）。
    let (bytes, extra) = match format {
        "jsonld" => match jsonld::export_jsonld_bytes(&graph) {
            Ok(bytes) => (bytes, Vec::new()),
            Err(error) => return fail(out, error),
        },
        "shacl" => match shacl::export_shacl(&graph) {
            Ok(shacl) => {
                let (ttl, diags) = shacl.into_parts();
                (ttl.into_bytes(), diags)
            }
            Err(error) => return fail(out, error),
        },
        "sql" => match sql::export_sql_ddl(&graph) {
            Ok(ddl) => {
                let (text, diags) = ddl.into_parts();
                (text.into_bytes(), diags)
            }
            Err(error) => return fail(out, error),
        },
        // Turtle / N-Triples：有损清单写在产物文件头里（`rdf::LOSSES`），
        // 这两个导出器没有诊断通道，不是被入口层吞掉（R3）。
        "turtle" => match turtle::export_turtle_bytes(&graph) {
            Ok(bytes) => (bytes, Vec::new()),
            Err(error) => return fail(out, error),
        },
        "ntriples" => match ntriples::export_ntriples_bytes(&graph) {
            Ok(bytes) => (bytes, Vec::new()),
            Err(error) => return fail(out, error),
        },
        // JSON Schema 收的是 `&Schema`（JSON 侧载荷没有图谱层）。
        // 失败时 buf 里的半份内容**不落地**：下面 `fail` 会直接返回。
        "jsonschema" => {
            let mut buf: Vec<u8> = Vec::new();
            match jsonschema::export_jsonschema(graph.schema(), &mut buf) {
                Ok(doc) => (buf, doc.into_diagnostics()),
                Err(error) => return fail(out, error),
            }
        }
        // mermaid / svg：`Render::body` 已含结尾换行。
        _ => match render_crate::render(&graph, view.unwrap_or(View::Schema), render_format(format)) {
            Ok(rendered) => (rendered.body.into_bytes(), rendered.diagnostics),
            Err(diagnostic) => {
                let exit = exit_for_code(&diagnostic.code);
                return finish_with(out, None, vec![diagnostic], Some(exit));
            }
        },
    };
    diagnostics.extend(extra);

    if let Err(error) = atomic_write(&target, &bytes) {
        return fail(out, error);
    }
    finish(
        out,
        Some(json!({
            "source": source,
            "path": sb.display(&target),
            "format": format,
            "view": view.map(View::as_str),
            "bytes": bytes.len(),
            "hash": content_hash(&bytes),
        })),
        diagnostics,
    )
}

/// `--view` 的默认值（export 的渲染类格式与 render 共用）；未知取值是用法错误。
fn export_view(args: &Args) -> Result<View, String> {
    match args.opt("view") {
        None => Ok(View::Schema),
        Some(text) => View::parse(text).ok_or_else(|| {
            format!("--view 只接受 schema / instance / evidence / state / impact，收到 `{text}`")
        }),
    }
}

fn render_format(format: &str) -> RenderFormat {
    match format {
        "mermaid" => RenderFormat::Mermaid,
        _ => RenderFormat::Svg,
    }
}

// ---------------------------------------------------------------------------
// query（02 §8.1、AC-06）
// ---------------------------------------------------------------------------

fn cmd_query(args: &Args, out: &Out, sb: &Sandbox, adapter: Adapter) -> i32 {
    let Some(expr) = args.positionals.first() else {
        return usage("query 需要路径：onto query 'Station -> Device -> Alarm'（02 §8.1）");
    };
    // 02 §8.1 还列了 `impact <名>` / `evidence <名>` 两种形态。v1 内核只实现了
    // 「基数改动试算」（impact_of_cardinality），而 03 §2.2 没有为 query 列
    // `--src`/`--dst`（新基数）参数；evidence 链查询未实现。两者**显式拒绝**：
    // 当成路径去跑只会得到「类型 impact 未声明」，让人误以为模型写错了。
    for prefix in ["impact ", "evidence "] {
        if expr.trim_start().starts_with(prefix) {
            return usage(&format!(
                "02 §8.1 的 `{}<名>` 形态本波未接入：{}；路径查询可用，如 onto query 'Station -> Device'",
                prefix,
                if prefix.starts_with("impact") {
                    "影响试算需要新基数，03 §2.2 未列该参数（内核 impact_of_cardinality 已就绪）"
                } else {
                    "证据链查询未实现"
                }
            ));
        }
    }

    // 格式先定：非法取值是用法错误（退出码 2），不必先把模型读进来。
    let format = match args.opt("format") {
        Some(format) => format.to_owned(),
        None if args.has("json") => "json".to_owned(),
        None => "table".to_owned(),
    };
    if !matches!(format.as_str(), "json" | "jsonl" | "table") {
        return usage(&format!(
            "--format 只接受 table / json / jsonl（03 §2.2），收到 `{format}`"
        ));
    }
    // `--format json` 与 `--json` 等价，**失败路径也要一致**：否则同一命令在
    // 成功时是单对象信封、失败时却变成人读文本（下游解析会突然解析不到）。
    let json_out;
    let out = if format == "json" {
        json_out = out.as_json();
        &json_out
    } else {
        out
    };

    let strict = args.has("strict");
    let loaded = match args.positionals.get(1) {
        Some(rel) => match load_or_exit(out, sb, rel, strict) {
            Ok(loaded) => loaded,
            Err(code) => return code,
        },
        None => match load_snapshot(sb, adapter) {
            Ok((graph, shown)) => Loaded {
                graph,
                diagnostics: Vec::new(),
                source: shown,
            },
            Err(error) => return fail(out, error),
        },
    };
    if loaded.diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, loaded.diagnostics);
    }

    let path = match query::QueryPath::parse(expr) {
        Ok(path) => path,
        Err(diagnostic) => return finish(out, None, vec![diagnostic]),
    };
    let mut filters = Vec::new();
    for text in args.opt_all("where") {
        match Filter::parse(text) {
            Ok(filter) => filters.push(filter),
            Err(diagnostic) => return finish(out, None, vec![diagnostic]),
        }
    }
    let limit = match args.opt("limit") {
        None => query::DEFAULT_LIMIT,
        Some(text) => match text.parse::<usize>() {
            Ok(limit) => limit,
            Err(_) => return usage("--limit 需要一个非负整数"),
        },
    };

    let result = match query::query_path_with(&loaded.graph, &path, &filters, limit) {
        Ok(result) => result,
        Err(diagnostic) => {
            let exit = exit_for_code(&diagnostic.code);
            let mut diagnostics = loaded.diagnostics;
            diagnostics.push(diagnostic);
            return finish_with(out, None, diagnostics, Some(exit));
        }
    };

    let diagnostics = loaded.diagnostics;
    // 上限/结果为空都可机检：把行数与路径形态写进 data（03 §5.4 的 `rows`）。
    let mut data = result.to_json();
    if let Value::Object(map) = &mut data {
        map.insert("query".to_owned(), json!(path.as_text()));
        map.insert("source".to_owned(), json!(loaded.source));
        let (where_key, where_value) = wanted_filters(&filters);
        map.insert(where_key, where_value);
    }
    let format = format.as_str();
    match format {
        "json" => finish(out, Some(data), diagnostics),
        "jsonl" => {
            let exit = exit_of(&diagnostics);
            out.diagnostics_to_stderr(&diagnostics);
            for row in data["rows"].as_array().cloned().unwrap_or_default() {
                println!("{row}");
            }
            exit
        }
        _ => {
            let exit = exit_of(&diagnostics);
            out.diagnostics_to_stderr(&diagnostics);
            print!("{}", table_text(&result));
            exit
        }
    }
}

fn wanted_filters(filters: &[Filter]) -> (String, Value) {
    (
        "where".to_owned(),
        json!(filters.iter().map(Filter::as_text).collect::<Vec<_>>()),
    )
}

/// `--format table` 的对齐文本（分隔符固定，**不含**浮点/时间，两次运行相同）。
fn table_text(result: &query::QueryResult) -> String {
    let mut header: Vec<String> = result.columns.clone();
    header.push(query::RELATIONS_KEY.to_owned());
    let rows: Vec<Vec<String>> = result
        .rows
        .iter()
        .map(|row| {
            let json = row.to_json(&result.columns);
            let mut cells: Vec<String> = result
                .columns
                .iter()
                .map(|column| cell_text(&json[column]))
                .collect();
            cells.push(cell_text(&json[query::RELATIONS_KEY]));
            cells
        })
        .collect();
    if rows.is_empty() {
        return format!("{}\n(0 行)\n", header.join(" | "));
    }
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for row in &rows {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(cell.chars().count());
        }
    }
    let mut text = String::new();
    let line = |cells: &[String], widths: &[usize]| -> String {
        let padded: Vec<String> = cells
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                let pad = widths[index].saturating_sub(cell.chars().count());
                format!("{cell}{}", " ".repeat(pad))
            })
            .collect();
        format!("{}\n", padded.join(" | "))
    };
    text.push_str(&line(&header, &widths));
    text.push_str(&line(
        &widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>(),
        &widths,
    ));
    for row in &rows {
        text.push_str(&line(row, &widths));
    }
    text
}

fn cell_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(cell_text).collect::<Vec<_>>().join(","),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// diff / merge（02 §7.2、§7.3；AC-10）
// ---------------------------------------------------------------------------

fn cmd_diff(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let (Some(base_rel), Some(target_rel)) =
        (args.positionals.first(), args.positionals.get(1))
    else {
        return usage("diff 需要两个输入：onto diff <base> <target>（03 §2.1）");
    };
    let strict = args.has("strict");
    let base = match load_or_exit(out, sb, base_rel, strict) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let target = match load_or_exit(out, sb, target_rel, strict) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let mut diagnostics = base.diagnostics;
    diagnostics.extend(target.diagnostics);
    if diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, diagnostics);
    }

    let report = onto_core::diff::diff(&base.graph, &target.graph);
    // `--summary` 只给计数（03 §2.2）；两种形态都带上 base/target 两个源名，
    // 否则“增删改”到底相对谁看就没有机读答案。
    let mut data = if args.has("summary") {
        report.to_summary_json()
    } else {
        report.to_json()
    };
    if let Value::Object(map) = &mut data {
        map.insert("base".to_owned(), json!(base.source));
        map.insert("target".to_owned(), json!(target.source));
        map.insert("empty".to_owned(), json!(report.is_empty()));
    }
    finish(out, Some(data), diagnostics)
}

fn cmd_merge(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let inputs = &args.positionals;
    if inputs.len() != 3 {
        return usage("merge 需要三个输入：onto merge <base> <ours> <theirs>（03 §2.1）");
    }
    let strict = args.has("strict");
    let mut loaded = Vec::with_capacity(3);
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    for rel in inputs {
        match load_or_exit(out, sb, rel, strict) {
            Ok(item) => {
                diagnostics.extend(item.diagnostics.clone());
                loaded.push(item);
            }
            Err(code) => return code,
        }
    }
    if diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, diagnostics);
    }

    let outcome = match merge3(&loaded[0].graph, &loaded[1].graph, &loaded[2].graph) {
        Ok(outcome) => outcome,
        Err(error) => return fail(out, error),
    };
    diagnostics.extend(outcome.diagnostics());

    let mut data = outcome.conflicts_json();
    if let Value::Object(map) = &mut data {
        map.insert(
            "inputs".to_owned(),
            json!({
                "base": loaded[0].source,
                "ours": loaded[1].source,
                "theirs": loaded[2].source,
            }),
        );
    }

    if outcome.has_conflicts() {
        // 03 §2.3 退出码 4。有冲突就不写 `--out`：写一半等于把未解决的冲突
        // 固化成一份“看起来合法”的文件（02 §7.3 不自动选赢家）。
        if let Value::Object(map) = &mut data {
            map.insert("path".to_owned(), Value::Null);
            map.insert("written".to_owned(), json!(false));
        }
        return finish_with(out, Some(data), diagnostics, Some(4));
    }

    let bytes = match outcome.merged_canonical_bytes() {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return fail(
                out,
                OntoError::internal("合并无冲突但没有产出图（不变量被破坏）"),
            )
        }
        Err(error) => return fail(out, error),
    };
    match args.opt("out") {
        Some(out_rel) => {
            let target = match sb.output(out_rel) {
                Ok(path) => path,
                Err(error) => return fail(out, error),
            };
            if let Err(error) = atomic_write(&target, &bytes) {
                return fail(out, error);
            }
            if let Value::Object(map) = &mut data {
                map.insert("path".to_owned(), json!(sb.display(&target)));
                map.insert("written".to_owned(), json!(true));
                map.insert("bytes".to_owned(), json!(bytes.len()));
                map.insert("hash".to_owned(), json!(content_hash(&bytes)));
            }
        }
        None => {
            // 不给 --out：只报冲突报告。把字节数/哈希报出来，让“合并成功”有
            // 可核凭据（否则只看到 clean=true）。
            if let Value::Object(map) = &mut data {
                map.insert("path".to_owned(), Value::Null);
                map.insert("written".to_owned(), json!(false));
                map.insert("bytes".to_owned(), json!(bytes.len()));
                map.insert("hash".to_owned(), json!(content_hash(&bytes)));
            }
        }
    }
    finish(out, Some(data), diagnostics)
}

// ---------------------------------------------------------------------------
// render（02 §11；AC-09 / AC-17）
// ---------------------------------------------------------------------------

fn cmd_render(args: &Args, out: &Out, sb: &Sandbox, adapter: Adapter) -> i32 {
    let view = match export_view(args) {
        Ok(view) => view,
        Err(message) => return usage(&message),
    };
    if args.opt("view").is_none() {
        return usage("render 需要 --view schema|instance|evidence|state|impact（03 §2.2）");
    }
    let out_rel = args
        .opt("out")
        .map(str::to_owned)
        .unwrap_or_else(|| format!("out/{}.svg", view.as_str()));
    // render 没有 `--format`（03 §2.2），格式由 `--out` 扩展名定，不改判据。
    let format = match out_rel.rsplit_once('.') {
        Some((_, "mmd")) | Some((_, "mermaid")) => RenderFormat::Mermaid,
        Some((_, "svg")) | None => RenderFormat::Svg,
        Some((_, other)) => {
            return usage(&format!(
                "--out 的扩展名 `.{other}` 无法判断渲染格式：只支持 .svg / .mmd / .mermaid"
            ))
        }
    };

    let strict = args.has("strict");
    let loaded = match args.positionals.first() {
        Some(rel) => match load_or_exit(out, sb, rel, strict) {
            Ok(loaded) => loaded,
            Err(code) => return code,
        },
        None => match load_snapshot(sb, adapter) {
            Ok((graph, shown)) => Loaded {
                graph,
                diagnostics: Vec::new(),
                source: shown,
            },
            Err(error) => return fail(out, error),
        },
    };
    if loaded.diagnostics.iter().any(Diagnostic::is_error) {
        return finish(out, None, loaded.diagnostics);
    }

    let rendered = match render_crate::render(&loaded.graph, view, format) {
        Ok(rendered) => rendered,
        Err(diagnostic) => {
            // 规模超限（ONTO-LIMIT-001）拒绝渲染而不截断（02 §15.1）。
            let exit = exit_for_code(&diagnostic.code);
            let mut diagnostics = loaded.diagnostics;
            diagnostics.push(diagnostic);
            return finish_with(out, None, diagnostics, Some(exit));
        }
    };
    let target = match sb.output(out_rel.as_str()) {
        Ok(path) => path,
        Err(error) => return fail(out, error),
    };
    let body = rendered.body.into_bytes();
    if let Err(error) = atomic_write(&target, &body) {
        return fail(out, error);
    }
    let mut diagnostics = loaded.diagnostics;
    diagnostics.extend(rendered.diagnostics);
    finish(
        out,
        Some(json!({
            "source": loaded.source,
            "view": view.as_str(),
            "format": format.as_str(),
            "path": sb.display(&target),
            "bytes": body.len(),
            "hash": content_hash(&body),
            "stats": {
                "nodes": rendered.stats.nodes,
                "edges": rendered.stats.edges,
                "layers": rendered.stats.layers,
            },
        })),
        diagnostics,
    )
}

// ---------------------------------------------------------------------------
// mcp（02 §13、03 §5；AC-12）
// ---------------------------------------------------------------------------

fn cmd_mcp(args: &Args, sb: &Sandbox, adapter: Adapter) -> i32 {
    // `onto mcp` 是 onto-mcp 的透明代理（透传 --root/--log 等固定几个旗标）。
    // `--adapter` 没有透传面：静默丢掉会让「我用了 stub」与「子进程其实写了盘」
    // 不一致，所以内存适配器显式拒绝（与 tx 同口径）。
    if adapter.is_stub() {
        return usage(&format!(
            "onto mcp 会把存储交给 onto-mcp 子进程，--adapter stub（内存）无法透传：用 --adapter file（可用值 {}）",
            adapter::NAMES.join(" | ")
        ));
    }
    match args.positionals.first() {
        None => {}
        Some(other) => {
            return usage(&format!(
                "mcp 不接受位置参数 `{other}`：onto mcp [--root <dir>] [--log <path>]"
            ))
        }
    }
    // stdio 服务在 onto-mcp crate（独立二进制，crates/onto-mcp 是 LOCK，本波不可
    // 加 lib target）。所以 `onto mcp` 是**透明代理**：找到二进制、透传 --root/--log、
    // 继承 stdin/stdout/stderr、回传子进程退出码。不在这里重建一份服务端（R2）。
    let bin = match mcp_binaries() {
        Some(bin) => bin,
        None => {
            return fail(
                &Out::from(args, Severity::Error),
                OntoError::io("找不到 onto-mcp 二进制（`onto mcp` 的 stdio 服务端）").with_hint(
                    "先 cargo build --workspace，或把环境变量 ONTO_MCP_BIN 指向 onto-mcp 的绝对路径",
                ),
            )
        }
    };
    let root = sb.root().to_string_lossy().to_string();
    let mut command = Command::new(&bin);
    command.arg("--root").arg(root);
    if let Some(log) = args.opt("log") {
        command.arg("--log").arg(log);
    }
    for flag in ["strict", "quiet", "json"] {
        if args.has(flag) {
            // 显式拒绝而不静默丢掉：这些开关对 MCP 协议帧无意义。
            return usage(&format!("`onto mcp` 不接受 --{flag}：协议帧固定为 JSON-RPC 2.0（03 §5）"));
        }
    }
    match command.status() {
        Ok(status) => status.code().unwrap_or(3),
        Err(error) => fail(
            &Out::from(args, Severity::Error),
            OntoError::io(format!("启动 {} 失败: {error}", bin.display()))
                .with_hint("确认二进制可执行，或用 ONTO_MCP_BIN 指定路径"),
        ),
    }
}

/// 找 `onto-mcp` 二进制：`ONTO_MCP_BIN` → 与 `onto` 同目录 → `PATH`。
fn mcp_binaries() -> Option<PathBuf> {
    const NAME: &str = "onto-mcp";
    if let Some(given) = std::env::var_os("ONTO_MCP_BIN") {
        let path = PathBuf::from(given);
        return path.is_file().then_some(path);
    }
    let file = if cfg!(windows) {
        format!("{NAME}.exe")
    } else {
        NAME.to_owned()
    };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(&file);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(&file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 公共小工具
// ---------------------------------------------------------------------------

/// `eval` / `diff` / `merge` / `render` / `export` 的输入形态（03 §2.1：按扩展名/内容识别）。
enum Input {
    /// `.onto` DSL 文本。
    Dsl(String),
    /// JSON-LD 字节（导出物回读）。
    JsonLd(Vec<u8>),
    /// 规范字节快照（`{"format":1,"model":{...}}`）。03 §2.1 的 `onto diff v1 v2`
    /// 就是“两个快照或版本”，所以快照必须能被当输入读。
    Snapshot(Vec<u8>),
}

impl Input {
    /// 输出里的 `format` 字段：`onto` / `jsonld` / `snapshot`。
    fn format_name(&self) -> &'static str {
        match self {
            Input::Dsl(_) => "onto",
            Input::JsonLd(_) => "jsonld",
            Input::Snapshot(_) => "snapshot",
        }
    }
}

/// 读源文件并按 03 §2.1 识别格式，返回 `(输入, 相对 --root 的显示路径)`。
///
/// 识别规则（确定，不靠猜）：
/// 1. 扩展名 `.jsonld` ⇒ JSON-LD；
/// 2. 扩展名 `.onto` ⇒ DSL；
/// 3. 其他/无扩展名 ⇒ 看内容：首个非空白字节是 `{` ⇒  JSON 家族：含 `@context`
///    则 JSON-LD，否则按快照读（读不成快照就报 `ONTO-STORE-001`，不猜成 DSL）；
///    否则 DSL（DSL 声明一定以 `namespace`/`import`/... 开头，不可能以 `{` 开头）。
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
    match ext.as_str() {
        "jsonld" => return Ok((Input::JsonLd(bytes), shown)),
        "onto" => {}
        _ => {
            if looks_like_json(&bytes) {
                let input = if contains(&bytes, b"@context") {
                    Input::JsonLd(bytes)
                } else {
                    Input::Snapshot(bytes)
                };
                return Ok((input, shown));
            }
        }
    }
    let text = String::from_utf8(bytes).map_err(|_| {
        OntoError::io(format!("读文件 {shown} 失败: 不是合法 UTF-8"))
            .with_hint("源文件必须是 UTF-8 文本；JSON-LD 请用 .jsonld 扩展名")
    })?;
    Ok((Input::Dsl(text), shown))
}

/// 内容嗅探：首个非空白字节是 `{`。
fn looks_like_json(bytes: &[u8]) -> bool {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace());
    matches!(start, Some(i) if bytes[i] == b'{')
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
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
///
/// 03 §1.1 / 05 Q-22：快照**读入**同样走适配器。`file`（默认）与接入适配器之前
/// 逐字节等价（同一条路径、同一个 `ONTO-IO-001` 口径）；`stub` 读的是进程内存储，
/// 新进程里必然为空 ⇒ 报 `ONTO-STORE-001`（退出码 5），不返回空字节
/// （「没有快照」与「快照是空模型」必须可区分，02 §5.3）。
fn load_snapshot(sb: &Sandbox, adapter: Adapter) -> Result<(Graph, String), OntoError> {
    const REL: &str = ".onto/snapshot.json";
    // 不用 `sb.input`：存在性由适配器判（`stub` 没有文件可查，见 `Sandbox::input_path`）。
    let path = sb.input_path(REL)?;
    let bytes = adapter.load(&path)?;
    let graph = Graph::from_canonical_bytes(&bytes)?;
    // `stub` 没有路径：输出里写一个不存在的路径就是假话（R3）。
    Ok((graph, adapter.carrier(&path, REL)))
}

/// 适配器检查点：规范字节 → 适配器 → 读回的字节 → 重建图。
///
/// 两条适配器路径之后走的是**同一个** `Graph::from_canonical_bytes`，所以
/// 「产物逐字节相同」是被「`from_canonical_bytes` 是 `to_canonical_bytes` 的逆运算」
/// 这条内核性质验证出来的（04 AC-18），不是口头约定。
fn reload_through_adapter(
    out: &Out,
    adapter: Adapter,
    graph: &Graph,
) -> Result<Graph, i32> {
    let bytes = graph.to_canonical_bytes().map_err(|error| fail(out, error))?;
    let readback = adapter
        .checkpoint(&bytes)
        .map_err(|error| fail(out, error))?;
    Graph::from_canonical_bytes(&readback).map_err(|error| fail(out, error))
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
    finish_with(out, data, diagnostics, None)
}

/// [`finish`] 的显式退出码版（只有 03 §2.3 有专列的码才用得上，比如合并冲突 = 4）。
fn finish_with(
    out: &Out,
    data: Option<Value>,
    diagnostics: Vec<Diagnostic>,
    forced: Option<i32>,
) -> i32 {
    let envelope = Envelope::new(data, diagnostics);
    let exit = forced.unwrap_or_else(|| exit_of(&envelope.diagnostics));
    out.emit(&envelope);
    exit
}

/// 诊断集合 → 退出码（03 §2.3：有 error 即 1，否则 0）。
fn exit_of(diagnostics: &[Diagnostic]) -> i32 {
    if diagnostics.iter().any(Diagnostic::is_error) {
        1
    } else {
        0
    }
}

/// 诊断码 → 退出码（03 §2.3）。
///
/// 与 [`fail`] 共用同一张表：同一个码不论来自 `OntoError` 还是库直接返回的
/// `Diagnostic`，退出码必须一致（否则 `onto render` 与 `onto export` 会给出
/// 两种退出码）。`ONTO-LIMIT-001` 归 5 是 P0 已有的映射，这里沿用，不改口径。
fn exit_for_code(code: &str) -> i32 {
    match code {
        codes::IO_001 | codes::STORE_001 | codes::SEC_001 | codes::LIMIT_001 => 5,
        codes::INTERNAL_001 => 3,
        codes::CONFLICT_001 => 4,
        _ => 1,
    }
}

/// 把 `OntoError` 变成 03 §3.2 诊断，并按 03 §2.3 归类退出码。
fn fail(out: &Out, error: OntoError) -> i32 {
    let exit = exit_for_code(&error.code);
    out.emit(&Envelope::failure(vec![error.into_diagnostic()]));
    exit
}

/// 读进来的一个图源（`.onto` / `.jsonld` / 快照都走这里）。
struct Loaded {
    graph: Graph,
    /// 落到这个源上的诊断（parse/lower/结构检查全在里面，不丢）。
    diagnostics: Vec<Diagnostic>,
    /// 相对 `--root` 的显示路径（输出里不出绝对路径，03 §1.2）。
    source: String,
}

/// 载入失败：要么是 IO/沙箱错（与 `--json` 无关地结束），要么是**只有诊断**
/// （语法阶段就失败了，没有图）。两种必须分开：后者要把**全部**诊断交回去。
enum LoadFailure {
    Onto(OntoError),
    Diagnostics(Vec<Diagnostic>),
}

/// 载入一个图源：`.onto`（完整管线）/ `.jsonld`（回读）/ 其他（快照规范字节）。
fn load_graph(sb: &Sandbox, rel: &str, strict: bool) -> Result<Loaded, LoadFailure> {
    let (input, shown) = read_input(sb, rel).map_err(LoadFailure::Onto)?;
    let graph = match input {
        Input::JsonLd(bytes) => jsonld::import_jsonld(&bytes).map_err(LoadFailure::Onto)?,
        Input::Snapshot(bytes) => Graph::from_canonical_bytes(&bytes).map_err(LoadFailure::Onto)?,
        Input::Dsl(source) => {
            return match pipeline::check_source(&source, &shown, strict) {
                Ok(checked) => Ok(Loaded {
                    graph: checked.graph,
                    diagnostics: checked.diagnostics,
                    source: shown,
                }),
                Err(diagnostics) => Err(LoadFailure::Diagnostics(diagnostics)),
            }
        }
    };
    // 回读/快照得到的是完整图（含 schema），所以只跑“对已有图”的检查。
    let checked = pipeline::check_graph_only(&graph, strict);
    Ok(Loaded {
        graph: checked.graph,
        diagnostics: checked.diagnostics,
        source: shown,
    })
}

/// 载入并已把两种失败都输出成信封；失败时直接拿到退出码。
fn load_or_exit(
    out: &Out,
    sb: &Sandbox,
    rel: &str,
    strict: bool,
) -> Result<Loaded, i32> {
    match load_graph(sb, rel, strict) {
        Ok(loaded) => Ok(loaded),
        Err(LoadFailure::Onto(error)) => Err(fail(out, error)),
        Err(LoadFailure::Diagnostics(diagnostics)) => Err(finish(out, None, diagnostics)),
    }
}

/// 用法错误（03 §2.3 退出码 2）。走 stderr，不伪造诊断码（R2：码表里没有"用法"族）。
fn usage(message: &str) -> i32 {
    eprintln!("onto: {message}");
    2
}
