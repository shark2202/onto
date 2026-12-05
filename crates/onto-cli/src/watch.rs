//! `onto watch --emit <dir>`：零 JS 实时渲染的**写侧**（brief #454 / AC-35）。
//!
//! 为什么不需要推送、也不需要一行 JS：Markdown 靠**编辑器监听文件**、HTML 靠
//! `<meta http-equiv="refresh">` —— 两者都只要求一件事：**模型变了就把 SVG 文件重写掉**。
//! 所以这里不做服务器、不做 WebSocket，只做四件确定性的事：
//!
//! 1. **轮询**：每 `--interval` 毫秒重新载入一次模型，算**规范字节**的 hash
//!    （`onto_core::store::content_hash`，与 `eval` 的 `model_id` 同值）。
//!    用规范字节而不是源文件字节：改注释、改空白不会触发重渲染（模型没变）。
//! 2. **字节变了才写**：先算新 SVG 的 `sha256`，与现有文件比；相同 ⇒ **不打开文件写**。
//!    模型 hash 未变时一轮下来一个字都不落盘（连 manifest 也不动）。
//! 3. **原子重写**：`<view>.svg.tmp` → `fsync` → `rename`（复用 `atomic_write`），
//!    读者要么看到旧字节、要么看到新字节，不存在 0 字节/半截状态。
//! 4. **manifest 同拍**：视图先写、`manifest.json` 后写，清单不会指到还不存在的文件；
//!    内容 = `{model:{hash}, views:{<view>:{file,sha256,bytes}}, onto_version, model_format}`
//!    （键有序靠 `serde_json::Map` = BTreeMap；**无时间戳、无绝对路径**，R4）。
//!
//! 三条与"零 JS"直接相关的取舍：
//!
//! - **未变零写入是硬要求**：编辑器按 mtime 触发刷新、git 按内容算脏。写同样内容
//!   = 无意义刷新 + 不必要的 index 抖动。判据不是"看起来一样"，而是把输出目录
//!   改成只读后 `--once` 仍然 exit=0（`tests/cli.rs::watch_unchanged_writes_nothing`）。
//! - **编辑中途的语法错误不杀 watch**：保存的瞬间文件可能是半截。进程一退出就再也
//!   不刷新了，所以坏模型只报诊断（同一条只报一次，不刷屏）并继续轮询。
//! - **坏模型不落进 SVG**：与 `eval` 同口径（校验失败不出快照）——有 error 级诊断
//!   就不渲染、不写盘，宁可让画布停在上一版正确图形上。
//!
//! `--once` 渲染一次即退出（CI 用）；SIGINT 干净退出（rc=0：Ctrl-C 是收工不是失败）。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{json, Map, Value};

use onto_core::api::{Diagnostic, Envelope, OntoError, View};
use onto_core::graph::Graph;
use onto_core::api::ModelView;
use onto_core::store::{atomic_write, content_hash};
use onto_render::{self as render_crate, Format as RenderFormat};

use crate::adapter::Adapter;
use crate::args::Args;
use crate::output::Out;
use crate::sandbox::Sandbox;
use crate::sha256;
use crate::{finish, pipeline, usage, LoadFailure, Loaded, MODEL_FORMAT};

/// `--interval` 的默认值（brief #454 定 300ms）。
const DEFAULT_INTERVAL_MS: u64 = 300;

/// manifest 文件名（`<dir>/manifest.json`）。
const MANIFEST: &str = "manifest.json";

/// `--views` 不写时的默认视图集：`render --view` 能出的五个全出。
///
/// 为什么默认全出而不是只出 schema：零 JS 的用法是"一份文档里的几张图挂在同一个
/// 目录下"，少出一张图就等于文档里有一张永远不刷新。用户要少写就显式 `--views`。
const ALL_VIEWS: [View; 5] = [
    View::Schema,
    View::Instance,
    View::Evidence,
    View::State,
    View::Impact,
];

// ---------------------------------------------------------------------------
// Ctrl-C：std 没有信号 API，又不能在 R2 下引 `signal-hook`
// ---------------------------------------------------------------------------

/// 收到过 SIGINT 没有。处理器只置这一个位（async-signal-safe）。
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// SIGINT 的编号：Unix 与 Windows CRT 都是 2。
const SIGINT: i32 = 2;

extern "C" {
    /// C 标准库的 `signal`（`<signal.h>`）。返回旧处理器，这里不需要，故用 `usize` 兜住。
    ///
    /// 用 FFI 声明而不是新增依赖：R2 明写"不引入新依赖（轮询即可）"，为了"退出码是
    /// 0 还是 130"去动 `Cargo.lock` 不划算。`libc`/`msvcrt` 是进程的标准运行时，
    /// 不是新的第三方依赖。
    fn signal(signum: i32, handler: usize) -> usize;
}

extern "C" fn on_interrupt(_signum: i32) {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

fn install_interrupt_handler() {
    let handler: extern "C" fn(i32) = on_interrupt;
    // SAFETY: `signal` 只登记一个函数指针；处理器只做一次原子 store，不做分配、
    // 不取锁、不做 IO（async-signal-safe）。返回值（旧处理器）丢弃。
    unsafe {
        signal(SIGINT, handler as usize);
    }
}

fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// 可中断的 sleep：切成 ≤20ms 的片，Ctrl-C 后最迟 20ms 就退出。
fn sleep_interruptibly(duration: Duration) {
    const STEP: Duration = Duration::from_millis(20);
    let mut remaining = duration;
    while !interrupted() && !remaining.is_zero() {
        let slice = remaining.min(STEP);
        std::thread::sleep(slice);
        remaining -= slice;
    }
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

/// `onto watch --emit <dir> [--views a,b] [--interval <ms>] [--once] [<source>]`。
pub fn cmd_watch(args: &Args, out: &Out, sb: &Sandbox, adapter: Adapter) -> i32 {
    let Some(dir_rel) = args.opt("emit").map(str::to_owned) else {
        return usage(
            "watch 需要 --emit <dir>：onto watch --emit <dir> [--views schema,instance,...] [--interval <ms>] [--once] [<source>]",
        );
    };
    let source = match args.positionals.len() {
        0 => None,
        1 => Some(args.positionals[0].clone()),
        _ => {
            return usage(&format!(
                "watch 最多接受一个源文件，收到 {} 个：{}",
                args.positionals.len(),
                args.positionals.join(" ")
            ))
        }
    };
    let views = match parse_views(args) {
        Ok(views) => views,
        Err(message) => return usage(&message),
    };
    let interval = match parse_interval(args) {
        Ok(interval) => interval,
        Err(message) => return usage(&message),
    };
    // `--adapter stub` 是进程内存储：新进程里必然空，轮询永远看不到"变化"，
    // 那会把"没反应"伪装成"模型没变"（R3）。与 `mcp` / `tx` 同口径地显式拒绝。
    if adapter.is_stub() {
        return usage(
            "watch 观察的是外部载体（源文件或快照）的变化，--adapter stub 是进程内存储、新进程必然为空：用 --adapter file",
        );
    }
    let dir = match sb.output(&dir_rel) {
        Ok(path) => path,
        // 越界：ONTO-SEC-001 / 退出码 5，且在打开任何文件之前失败。
        Err(error) => return crate::fail(out, error),
    };

    let dir_display = sb.display(&dir);
    let watcher = Watcher {
        sb,
        out,
        adapter,
        strict: args.has("strict"),
        source,
        views,
        dir,
        dir_display,
    };
    if args.has("once") {
        watcher.run_once()
    } else {
        watcher.run_forever(interval)
    }
}

fn parse_views(args: &Args) -> Result<Vec<View>, String> {
    let Some(text) = args.opt("views") else {
        return Ok(ALL_VIEWS.to_vec());
    };
    let mut views: Vec<View> = Vec::new();
    for part in text.split(',') {
        let name = part.trim();
        if name.is_empty() {
            return Err(format!("--views 里有空的视图名：`{text}`"));
        }
        match View::parse(name) {
            Some(view) => {
                if !views.contains(&view) {
                    views.push(view);
                }
            }
            None => {
                return Err(format!(
                    "--views 只接受 schema / instance / evidence / state / impact，收到 `{name}`"
                ))
            }
        }
    }
    // 规范顺序（`View` 的 Ord 是声明顺序）：`--views impact,schema` 与
    // `--views schema,impact` 必须产出同样的 manifest 与同样的 `wrote` 顺序。
    views.sort();
    Ok(views)
}

fn parse_interval(args: &Args) -> Result<Duration, String> {
    let Some(text) = args.opt("interval") else {
        return Ok(Duration::from_millis(DEFAULT_INTERVAL_MS));
    };
    match text.parse::<u64>() {
        Ok(ms) if ms > 0 => Ok(Duration::from_millis(ms)),
        _ => Err(format!(
            "--interval 需要正整数毫秒（默认 {DEFAULT_INTERVAL_MS}），收到 `{text}`"
        )),
    }
}

// ---------------------------------------------------------------------------
// 轮询 / 渲染 / 写盘
// ---------------------------------------------------------------------------

struct Watcher<'a> {
    sb: &'a Sandbox,
    out: &'a Out,
    adapter: Adapter,
    strict: bool,
    /// `None` ⇒ 观察 `.onto/snapshot.json`（与 `render` / `export` 不带源文件时同源）。
    source: Option<String>,
    views: Vec<View>,
    dir: PathBuf,
    /// 相对 `--root` 的显示路径（输出里不出绝对路径，03 §1.2）。
    dir_display: String,
}

/// 一次轮询看到的模型。
struct Snapshot {
    graph: Graph,
    /// 规范字节的 hash：**"模型变没变"的唯一判据**（与 `eval` 的 `model_id` 同值）。
    hash: String,
}

/// 一次 emit 的结果。
struct Emitted {
    /// 信封 `data`：manifest 本体 + `emit` / `wrote` / `unchanged`。
    data: Value,
    /// 渲染阶段的有损/截断诊断（`ONTO-EXPORT-001`，R4：丢弃必报）。
    diagnostics: Vec<Diagnostic>,
}

/// watch 的三类失败：库错误（IO/安全/存储）、坏模型（有 error 级诊断）、渲染被拒。
///
/// 分开是为了**退出码不串味**：`ONTO-SEC-001`/`ONTO-IO-001` 归 5、`ONTO-LIMIT-001`
/// 归 5、模型本身有 error 归 1（与 `render`/`render --once` 同口径，03 §2.3）。
enum WatchError {
    Onto(OntoError),
    Model(Vec<Diagnostic>),
    Render(Diagnostic),
}

impl WatchError {
    /// 同一失败重复出现时用它去重（不刷屏）。只由码与消息构成，**不含时刻**（R4）。
    fn signature(&self) -> String {
        match self {
            WatchError::Onto(error) => format!("{}|{}", error.code, error.message),
            WatchError::Model(diagnostics) => diagnostics
                .iter()
                .map(|d| format!("{}|{}", d.code, d.message))
                .collect::<Vec<_>>()
                .join(";"),
            WatchError::Render(diagnostic) => format!("{}|{}", diagnostic.code, diagnostic.message),
        }
    }

    fn diagnostics(&self) -> Vec<Diagnostic> {
        match self {
            WatchError::Onto(error) => vec![error.clone().into_diagnostic()],
            WatchError::Model(diagnostics) => diagnostics.clone(),
            WatchError::Render(diagnostic) => vec![diagnostic.clone()],
        }
    }

    /// 03 §2.3 的退出码（与 [`crate::exit_for_code`] 同一张表，不另造一套）。
    fn exit_code(&self) -> i32 {
        match self {
            WatchError::Onto(error) => crate::exit_for_code(&error.code),
            WatchError::Render(diagnostic) => crate::exit_for_code(&diagnostic.code),
            WatchError::Model(diagnostics) => crate::exit_of(diagnostics),
        }
    }
}

impl<'a> Watcher<'a> {
    fn run_once(self) -> i32 {
        let snapshot = match self.poll() {
            Ok(snapshot) => snapshot,
            Err(error) => return self.report(&error),
        };
        match self.emit(&snapshot) {
            Ok(emitted) => finish(self.out, Some(emitted.data), emitted.diagnostics),
            Err(error) => self.report(&error),
        }
    }

    fn run_forever(self, interval: Duration) -> i32 {
        install_interrupt_handler();
        let mut last_hash: Option<String> = None;
        let mut last_failure: Option<String> = None;
        loop {
            if interrupted() {
                return 0;
            }
            match self.poll() {
                Ok(snapshot) => {
                    if last_hash.as_deref() != Some(snapshot.hash.as_str()) {
                        match self.emit(&snapshot) {
                            Ok(emitted) => {
                                last_failure = None;
                                last_hash = Some(snapshot.hash);
                                finish(self.out, Some(emitted.data), emitted.diagnostics);
                            }
                            // 写不进去（目录只读、磁盘满）：**不**记下这个 hash ——
                            // 修好之后同一个模型还要能重试成功；报错按签名去重。
                            Err(error) => last_failure = self.report_new(&error, last_failure),
                        }
                    }
                }
                // 保存中途的半截文件是常态：报一次、继续轮询，绝不退出。
                Err(error) => last_failure = self.report_new(&error, last_failure),
            }
            sleep_interruptibly(interval);
        }
    }

    /// 报告一次失败并按它给退出码（`--once` 用）。
    fn report(&self, error: &WatchError) -> i32 {
        self.out.emit(&Envelope::new(None, error.diagnostics()));
        error.exit_code()
    }

    /// 报告一次失败，返回新的"上次失败签名"（同一条诊断只打一次）。
    fn report_new(&self, error: &WatchError, last: Option<String>) -> Option<String> {
        let signature = error.signature();
        if last.as_deref() == Some(signature.as_str()) {
            return last;
        }
        self.out.emit(&Envelope::new(None, error.diagnostics()));
        Some(signature)
    }

    /// 载入当前模型并算它的规范字节 hash。
    fn poll(&self) -> Result<Snapshot, WatchError> {
        let loaded = match &self.source {
            Some(rel) => match crate::load_graph(self.sb, rel, self.strict) {
                Ok(loaded) => loaded,
                Err(LoadFailure::Onto(error)) => return Err(WatchError::Onto(error)),
                Err(LoadFailure::Diagnostics(diagnostics)) => {
                    return Err(WatchError::Model(diagnostics))
                }
            },
            None => {
                let (graph, shown) = match crate::load_snapshot(self.sb, self.adapter) {
                    Ok(pair) => pair,
                    Err(error) => return Err(WatchError::Onto(error)),
                };
                let checked = pipeline::check_graph_only(&graph, self.strict);
                Loaded {
                    graph: checked.graph,
                    diagnostics: checked.diagnostics,
                    source: shown,
                }
            }
        };
        // 与 `eval` 同口径：有 error 级诊断的模型**不渲染**（否则把缺陷画成图）。
        if loaded.diagnostics.iter().any(Diagnostic::is_error) {
            return Err(WatchError::Model(loaded.diagnostics));
        }
        let bytes = loaded.graph.to_canonical_bytes().map_err(WatchError::Onto)?;
        Ok(Snapshot {
            graph: loaded.graph,
            hash: content_hash(&bytes),
        })
    }

    /// 渲染并**只在字节变了时**原子写盘；返回信封数据。
    fn emit(&self, snapshot: &Snapshot) -> Result<Emitted, WatchError> {
        let mut bodies: Vec<(View, Vec<u8>)> = Vec::new();
        let mut diagnostics: Vec<Diagnostic> = Vec::new();
        for view in &self.views {
            match render_crate::render(&snapshot.graph, *view, RenderFormat::Svg) {
                Ok(rendered) => {
                    diagnostics.extend(rendered.diagnostics);
                    bodies.push((*view, rendered.body.into_bytes()));
                }
                // 规模超限（ONTO-LIMIT-001）：拒绝而不是截断（02 §15.1）。
                // 一个视图都写不出去 ⇒ 整轮不写，避免 manifest 描述一半的目录。
                Err(diagnostic) => return Err(WatchError::Render(diagnostic)),
            }
        }
        diagnostics.sort_by(|a, b| {
            (a.code.as_str(), a.subject.as_deref().unwrap_or(""))
                .cmp(&(b.code.as_str(), b.subject.as_deref().unwrap_or("")))
        });
        diagnostics.dedup_by(|a, b| a.code == b.code && a.subject == b.subject);

        let manifest = build_manifest(
            bodies.iter().map(|(view, body)| (*view, body.as_slice())),
            &snapshot.hash,
        );
        let manifest_bytes = manifest_file_bytes(&manifest);

        // 不预先 `create_dir_all`：目录由 `atomic_write` 在真要写的时候建。
        // "未变 ⇒ 零写入"要把**建目录**也算进写入面（空目录也算一次文件系统改动）。
        let mut wrote: Vec<String> = Vec::new();
        for (view, body) in &bodies {
            let name = format!("{}.svg", view.as_str());
            let path = self.dir.join(&name);
            if same_bytes(&path, body) {
                continue; // 零写入：不打开文件写，mtime 不动
            }
            atomic_write(&path, body).map_err(WatchError::Onto)?;
            wrote.push(name);
        }
        let manifest_path = self.dir.join(MANIFEST);
        if !same_bytes(&manifest_path, &manifest_bytes) {
            atomic_write(&manifest_path, &manifest_bytes).map_err(WatchError::Onto)?;
            wrote.push(MANIFEST.to_string());
        }

        // 信封数据 = manifest 本体 + 本轮事实（`emit` / `wrote` / `unchanged`）。
        let mut data = match manifest.clone() {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        data.insert("emit".to_owned(), json!(self.dir_display));
        data.insert("unchanged".to_owned(), json!(wrote.is_empty()));
        data.insert("wrote".to_owned(), json!(wrote));

        Ok(Emitted {
            data: Value::Object(data),
            diagnostics,
        })
    }
}

/// manifest 的 JSON 值（键序由 `Map` = BTreeMap 保证；无时间戳、无绝对路径）。
fn build_manifest<'a>(bodies: impl Iterator<Item = (View, &'a [u8])>, model_hash: &str) -> Value {
    let mut views = Map::new();
    for (view, body) in bodies {
        views.insert(
            view.as_str().to_owned(),
            json!({
                "file": format!("{}.svg", view.as_str()),
                "sha256": sha256::hex_digest(body),
                "bytes": body.len(),
            }),
        );
    }
    json!({
        "model": { "hash": model_hash },
        "views": Value::Object(views),
        "onto_version": env!("CARGO_PKG_VERSION"),
        "model_format": MODEL_FORMAT,
    })
}

/// manifest 落盘字节：紧凑 JSON + 单个换行（与 `.onto/snapshot.json` 的规范字节同风格）。
fn manifest_file_bytes(manifest: &Value) -> Vec<u8> {
    let mut text = serde_json::to_string(manifest).expect("manifest 只含可序列化字段");
    text.push('\n');
    text.into_bytes()
}

/// 现有文件是否已经是这些字节（不存在 ⇒ `false`）。
///
/// 判"要不要写"只读一次文件，不用 mtime/大小这种近似判断：git 按内容算脏，
/// mtime 相同而内容不同（或反过来）都会给出错的结论。
fn same_bytes(path: &std::path::Path, bytes: &[u8]) -> bool {
    match fs::read(path) {
        Ok(existing) => existing == bytes,
        Err(_) => false,
    }
}
