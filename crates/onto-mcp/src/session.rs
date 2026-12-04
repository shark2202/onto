//! 会话与五个工具的实现（03-接口与命令.md §5、02 第十三节、AC-12）。
//!
//! 三条设计约束：
//!
//! 1. **不 impl api trait**（R2）：工具面全是自由函数 + 一个普通 `Session` 结构，
//!    这样 `onto_core::api` 的签名被别人改时本 crate 不会连带编译失败。
//! 2. **错误一律进信封**（03 §5.6「所有错误返回 diagnostics，不抛裸异常」）：处理器
//!    返回 `Envelope`，不是 `Result`。参数不合法 → 一条 `ONTO-MCP-001`；路径越界 →
//!    `ONTO-SEC-001`；快照缺失/不匹配 → `ONTO-IO-001` / `ONTO-STORE-001`。
//!    （本层只管「给出一条真诊断」；把**只含 `ONTO-MCP-001` 的信封**放到 JSON-RPC
//!    `error` 成员、把执行期失败留在 `result` 里，是 `server.rs` 的事。）
//! 3. **不静默丢**（R4）：不认识的参数名、`out` 与事务冲突、超限的行数，都报诊断；
//!    没有一条路径是「悄悄忽略」。
//!
//! 确定性（R5）：同一输入序列在同一 `--root` 上跑两次，stdout 逐字节相同 —— 时间戳
//! 只出现在 `--log` 里，路径一律相对 `--root`，所有集合按标识排序。

use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use onto_core::api::{codes, Diagnostic, Envelope, ModelView, OntoError};
use onto_core::graph::Graph;
use onto_core::store::{atomic_write, content_hash};
use onto_core::tx::Transaction;
use onto_export::jsonld;

use crate::pipeline;
use crate::query;
use crate::sandbox::Sandbox;
use crate::sha256;

/// 默认快照路径（03 §5.1 `out`、02 §6.1）。
pub const DEFAULT_SNAPSHOT: &str = ".onto/snapshot.json";
/// 默认事务标识（与 CLI 的 `tx-0001` 同值）。
pub const DEFAULT_TX_ID: &str = "tx-0001";
/// 默认查询行上限（03 §2.2 `--limit N` 的示例值）。
pub const DEFAULT_QUERY_LIMIT: usize = 100;
/// 查询行上限的硬顶：超过它报 `ONTO-LIMIT-001`（03 §5.6「输出行数有上限」）。
pub const MAX_QUERY_LIMIT: usize = 10_000;
/// 单次 eval 输入字节上限（源文本 + 文件）。
pub const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;
/// 单次 export 产出字节上限。
pub const MAX_EXPORT_BYTES: usize = 64 * 1024 * 1024;

/// 一个打开的事务（`tx begin` 之后、`commit`/`rollback` 之前）。
pub struct OpenTx {
    pub id: String,
    pub transaction: Transaction,
}

/// MCP 会话：`--root` 沙箱 + 当前快照 + 事务状态（02 §5.3「服务端维护会话状态」）。
pub struct Session {
    sandbox: Sandbox,
    /// 上一次成功 `eval` 写下的快照绝对路径（`model_id` 的解析依据；**不**输出）。
    snapshot: Option<PathBuf>,
    tx: Option<OpenTx>,
}

impl Session {
    /// 按 `--root` 建会话。根不存在报 `ONTO-IO-001`（不自动创建）。
    pub fn new(root: Option<&str>) -> Result<Self, OntoError> {
        Ok(Self {
            sandbox: Sandbox::new(root)?,
            snapshot: None,
            tx: None,
        })
    }

    /// 当前是否有未结束的事务（进程退出时由 `Drop` 回滚）。
    pub fn open_tx_id(&self) -> Option<&str> {
        self.tx.as_ref().map(|open| open.id.as_str())
    }

    // -----------------------------------------------------------------------
    // eval
    // -----------------------------------------------------------------------

    /// `eval`：解析 + 校验 + 写快照，返回 `model_id` / `snapshot_hash`（03 §5.1）。
    pub fn eval(&mut self, args: &Value) -> Envelope {
        let params = match Params::new(args) {
            Ok(params) => params,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let source = match params.string("source") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let files = match params.string_array("files") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let strict = match params.boolean("strict") {
            Ok(value) => value.unwrap_or(false),
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let out = match params.string("out") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        if let Err(diagnostic) = params.reject_unknown(&["source", "files", "strict", "out"]) {
            return Envelope::error(diagnostic);
        }

        // `source` 与 `files` 二选一（03 §5.1）。
        let (input, shown) = match (source, files) {
            (Some(_), Some(_)) => {
                return Envelope::error(
                    Diagnostic::error(codes::MCP_001, "`source` 与 `files` 只能给一个")
                        .with_hint("内联文本用 `source`，文件用 `files`"),
                )
            }
            (None, None) => {
                return Envelope::error(
                    Diagnostic::error(codes::MCP_001, "缺参数：`source` 或 `files` 必须给一个")
                        .with_hint("`{\"source\": \"namespace pv ...\"}`"),
                )
            }
            (Some(text), None) => (Input::Dsl(text), "source".to_string()),
            (None, Some(mut paths)) => {
                if paths.len() != 1 {
                    // 多文件合并需要图合并（`merge` 由 @query 的 brief #184 实现），
                    // 本版本没有它；静默只取第一个就是丢数据（R4），所以拒绝。
                    return Envelope::error(
                        Diagnostic::error(
                            codes::MCP_001,
                            format!("`files` 本版本只支持 1 个文件，实际给了 {} 个", paths.len()),
                        )
                        .with_hint("多文件请先在调用方合并成一份 `.onto` 文本，用 `source` 传入"),
                    );
                }
                let rel = paths.remove(0);
                match self.read_input(&rel) {
                    Ok(pair) => pair,
                    Err(error) => return Envelope::error(error.into_diagnostic()),
                }
            }
        };

        if input.byte_len() > MAX_INPUT_BYTES {
            return Envelope::error(
                Diagnostic::error(
                    codes::LIMIT_001,
                    format!(
                        "输入 {} 字节，超过上限 {MAX_INPUT_BYTES} 字节",
                        input.byte_len()
                    ),
                )
                .with_hint("拆分模型，或用 `--root` 指到更贴近的目录"),
            );
        }

        let format = input.format_name();
        let (graph, diagnostics) = match input {
            Input::Dsl(text) => match pipeline::check_source(&text, &shown, strict) {
                Ok(checked) => (checked.graph, checked.diagnostics),
                Err(diagnostics) => return Envelope::failure(diagnostics),
            },
            Input::JsonLd(bytes) => match jsonld::import_jsonld(&bytes) {
                Ok(graph) => {
                    let checked = pipeline::check_graph_only(&graph, strict);
                    (checked.graph, checked.diagnostics)
                }
                Err(error) => return Envelope::error(error.into_diagnostic()),
            },
        };
        if diagnostics.iter().any(Diagnostic::is_error) {
            // 02 §5.2：校验失败不出快照（写一份带 error 的快照等于把缺陷固化）。
            return Envelope::failure(diagnostics);
        }

        let bytes = match graph.to_canonical_bytes() {
            Ok(bytes) => bytes,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        let hash = content_hash(&bytes);

        // 事务打开时，`out` 只能是默认快照路径：否则这条写入不会被 `tx rollback` 兜住
        // （回滚只恢复 `.onto/snapshot.json`），静默放行就是「以为有事务保护其实没有」。
        if let Some(open) = &mut self.tx {
            let given = out.as_deref().unwrap_or(DEFAULT_SNAPSHOT);
            if given != DEFAULT_SNAPSHOT {
                return Envelope::error(
                    Diagnostic::error(
                        codes::MCP_001,
                        format!("事务 {} 打开时 `out` 只能是 `{DEFAULT_SNAPSHOT}`", open.id),
                    )
                    .with_hint("先 `tx commit`/`rollback`，或去掉 `out`"),
                );
            }
            if let Err(error) = open.transaction.stage_bytes(bytes) {
                return Envelope::error(error.into_diagnostic());
            }
            let data = json!({
                "model_id": hash,
                "snapshot_hash": hash,
                "snapshot": DEFAULT_SNAPSHOT,
                "source": shown,
                "format": format,
                "counts": counts(&graph),
                "tx_id": open.id,
                "status": "staged",
            });
            return Envelope::new(Some(data), diagnostics);
        }

        let snapshot_rel = out.as_deref().unwrap_or(DEFAULT_SNAPSHOT);
        let snapshot_path = match self.sandbox.output(snapshot_rel) {
            Ok(path) => path,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        if let Err(error) = atomic_write(&snapshot_path, &bytes) {
            return Envelope::error(error.into_diagnostic());
        }
        let data = json!({
            // v1 只有 FNV-1a 64（`onto_core::store::content_hash`），没有 sha256；
            // 两个键同值是已知限制（看板 #50 的 note），不是两个不同的哈希。
            // 与 CLI `eval` 同值（G-05：同一模型在 CLI 与 MCP 下行为一致）。
            "model_id": hash,
            "snapshot_hash": hash,
            "snapshot": self.sandbox.display(&snapshot_path),
            "source": shown,
            "format": format,
            "counts": counts(&graph),
            "identity": identity(&graph),
            "status": "written",
        });
        self.snapshot = Some(snapshot_path);
        Envelope::new(Some(data), diagnostics)
    }

    // -----------------------------------------------------------------------
    // inspect
    // -----------------------------------------------------------------------

    /// `inspect`：五类计数 + 可选检查诊断（03 §5.2）。
    pub fn inspect(&mut self, args: &Value) -> Envelope {
        let params = match Params::new(args) {
            Ok(params) => params,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let model_id = match params.required_string("model_id") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let lint = match params.boolean("lint") {
            Ok(value) => value.unwrap_or(false),
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        if let Err(diagnostic) = params.reject_unknown(&["model_id", "lint"]) {
            return Envelope::error(diagnostic);
        }

        let graph = match self.load_model(&model_id) {
            Ok(graph) => graph,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        // `lint: true` 目前跑的是**校验**管线（约束 + 证据）；`ONTO-LINT-*` 由
        // @lint 的 brief #185 落地后接入（`onto_core::lint` 现在还是占位模块）。
        // 这里如实标注 `lint_codes: "check-only"`，不假装 lint 规则已生效。
        let diagnostics = if lint {
            pipeline::check_graph_only(&graph, false).diagnostics
        } else {
            Vec::new()
        };
        let data = json!({
            "model_id": model_id,
            "counts": counts(&graph),
            "lint_codes": if lint { "check-only" } else { "disabled" },
            "identity": identity(&graph),
        });
        Envelope::new(Some(data), diagnostics)
    }

    // -----------------------------------------------------------------------
    // tx
    // -----------------------------------------------------------------------

    /// `tx`：会话级事务（03 §5.3、02 §5.3「未提交的事务在进程退出时回滚」）。
    pub fn tx(&mut self, args: &Value) -> Envelope {
        let params = match Params::new(args) {
            Ok(params) => params,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let action = match params.required_string("action") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let tx_id = match params.string("tx_id") {
            Ok(value) => value.unwrap_or_else(|| DEFAULT_TX_ID.to_string()),
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        if let Err(diagnostic) = params.reject_unknown(&["action", "tx_id"]) {
            return Envelope::error(diagnostic);
        }
        if let Err(error) = validate_tx_id(&tx_id) {
            return Envelope::error(error.into_diagnostic());
        }

        match action.as_str() {
            "begin" => {
                if let Some(open) = self.open_tx_id() {
                    return Envelope::error(
                        Diagnostic::error(
                            codes::MCP_001,
                            format!("事务 {open} 还没结束，不能重复 `begin`"),
                        )
                        .with_hint("先 `commit` 或 `rollback`"),
                    );
                }
                match Transaction::begin_at(self.sandbox.root()) {
                    Ok(transaction) => {
                        let base_hash = transaction.base_hash();
                        self.tx = Some(OpenTx {
                            id: tx_id.clone(),
                            transaction,
                        });
                        Envelope::success(Some(json!({
                            "tx_id": tx_id,
                            "status": "open",
                            "base_hash": base_hash,
                        })))
                    }
                    Err(error) => Envelope::error(error.into_diagnostic()),
                }
            }
            "commit" | "rollback" => {
                let Some(open) = self.tx.take() else {
                    return Envelope::error(
                        Diagnostic::error(
                            codes::MCP_001,
                            format!("没有打开的事务，无法 `{action}`"),
                        )
                        .with_hint(format!("先 `{{\"action\":\"begin\"}}`，默认标识 {DEFAULT_TX_ID}")),
                    );
                };
                if open.id != tx_id {
                    let open_id = open.id.clone();
                    self.tx = Some(open);
                    return Envelope::error(
                        Diagnostic::error(
                            codes::MCP_001,
                            format!("事务标识不匹配：打开的是 `{open_id}`，收到 `{tx_id}`"),
                        )
                        .with_hint("用 `begin` 返回的 `tx_id`"),
                    );
                }
                let base_hash = open.transaction.base_hash();
                let result = if action == "commit" {
                    open.transaction.commit()
                } else {
                    open.transaction.rollback()
                };
                if let Err(error) = result {
                    return Envelope::error(error.into_diagnostic());
                }
                let snapshot_hash = match self.current_snapshot_hash() {
                    Ok(hash) => hash,
                    Err(error) => return Envelope::error(error.into_diagnostic()),
                };
                if action == "rollback" && snapshot_hash != base_hash {
                    // AC-11 的判据本身：回滚后快照字节必须与事务前**完全一致**。
                    return Envelope::error(
                        Diagnostic::error(
                            codes::STORE_001,
                            format!(
                                "回滚后快照哈希 {} 与事务前 {} 不一致",
                                snapshot_hash.as_deref().unwrap_or("<无快照>"),
                                base_hash.as_deref().unwrap_or("<无快照>")
                            ),
                        )
                        .with_hint("这是实现缺陷：回滚没有恢复基线字节"),
                    );
                }
                Envelope::success(Some(json!({
                    "tx_id": tx_id,
                    "status": if action == "commit" { "committed" } else { "rolled_back" },
                    "base_hash": base_hash,
                    "snapshot_hash": snapshot_hash,
                })))
            }
            other => Envelope::error(
                Diagnostic::error(
                    codes::MCP_001,
                    format!("未知 tx 动作 `{other}`：begin | commit | rollback"),
                )
                .with_hint("`{\"action\": \"begin\"}`"),
            ),
        }
    }

    // -----------------------------------------------------------------------
    // query
    // -----------------------------------------------------------------------

    /// `query`：路径查询（02 §8、03 §5.4）。
    pub fn query(&mut self, args: &Value) -> Envelope {
        let params = match Params::new(args) {
            Ok(params) => params,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let model_id = match params.required_string("model_id") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let expr = match params.required_string("query") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let format = match params.string("format") {
            Ok(value) => value.unwrap_or_else(|| "json".to_string()),
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let limit = match params.unsigned("limit") {
            Ok(value) => value.unwrap_or(DEFAULT_QUERY_LIMIT as u64),
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        if let Err(diagnostic) = params.reject_unknown(&["model_id", "query", "format", "limit"]) {
            return Envelope::error(diagnostic);
        }
        if !matches!(format.as_str(), "json" | "jsonl" | "table") {
            return Envelope::error(
                Diagnostic::error(
                    codes::MCP_001,
                    format!("未知 format `{format}`：json | jsonl | table"),
                )
                .with_hint("默认 `json`"),
            );
        }
        if limit == 0 {
            return Envelope::error(
                Diagnostic::error(codes::MCP_001, "`limit` 必须 ≥ 1").with_hint("默认 100"),
            );
        }
        if limit > MAX_QUERY_LIMIT as u64 {
            return Envelope::error(
                Diagnostic::error(
                    codes::LIMIT_001,
                    format!("`limit` 上限是 {MAX_QUERY_LIMIT}，收到 {limit}"),
                )
                .with_hint("分页或加键限定条件"),
            );
        }

        let segments = match query::parse_path(&expr) {
            Ok(segments) => segments,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        let graph = match self.load_model(&model_id) {
            Ok(graph) => graph,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        let rows = match query::run_path(&graph, &segments, limit as usize) {
            Ok(rows) => rows,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };

        // 行转对象：键取段名短名；同一段名重复时按出现次序加 `#2`、`#3`（确定性、
        // 不静默覆盖）。`json!` 的 Map 默认保留插入序，但为了稳定我们按段名排序构建。
        let mut keys: Vec<String> = Vec::with_capacity(segments.len());
        let mut seen: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for segment in &segments {
            let short = segment
                .type_name
                .rsplit_once(':')
                .map(|(_, tail)| tail)
                .unwrap_or(segment.type_name.as_str())
                .to_string();
            let count = seen.entry(short.clone()).or_insert(0);
            *count += 1;
            keys.push(if *count == 1 {
                short
            } else {
                format!("{short}#{count}")
            });
        }
        let objects: Vec<Value> = rows
            .iter()
            .map(|row| {
                let mut map = serde_json::Map::new();
                for (key, id) in keys.iter().zip(row) {
                    map.insert(key.clone(), Value::String(id.clone()));
                }
                Value::Object(map)
            })
            .collect();

        let mut data = json!({
            "model_id": model_id,
            "query": expr,
            "format": format,
            "count": objects.len(),
            "rows": objects,
        });
        // 03 §2.2 的三种格式都给出机器可读的 `text`：jsonl = 每行一个行对象；
        // table = 制表符分隔（表头是段名）。两者都由同一份 `objects` 派生，不会漂移。
        let text = match format.as_str() {
            "jsonl" => objects
                .iter()
                .map(|object| serde_json::to_string(object).expect("行对象只含可序列化字段"))
                .collect::<Vec<_>>()
                .join("\n"),
            "table" => {
                let mut lines = vec![keys.join("\t")];
                for row in &rows {
                    lines.push(row.join("\t"));
                }
                lines.join("\n")
            }
            _ => String::new(),
        };
        if !text.is_empty() {
            data["text"] = Value::String(text);
        }
        Envelope::success(Some(data))
    }

    // -----------------------------------------------------------------------
    // export
    // -----------------------------------------------------------------------

    /// `export`：导出到文件，返回 `path` / `bytes` / `sha256`（03 §5.5）。
    pub fn export(&mut self, args: &Value) -> Envelope {
        let params = match Params::new(args) {
            Ok(params) => params,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let model_id = match params.required_string("model_id") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let format = match params.required_string("format") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        let path = match params.required_string("path") {
            Ok(value) => value,
            Err(diagnostic) => return Envelope::error(diagnostic),
        };
        if let Err(diagnostic) = params.reject_unknown(&["model_id", "format", "path"]) {
            return Envelope::error(diagnostic);
        }
        if format != "jsonld" {
            // 03 §2.2 的 `export` 还列了 shacl/jsonschema/sql/mermaid/svg，
            // 那些实现属 @export-sql 的 brief #187（`crates/onto-export/src/{sql,shacl}/**`），
            // 尚未合入 main。本版本显式拒绝，不静默导出成别的格式（R4）。
            return Envelope::error(
                Diagnostic::error(
                    codes::MCP_001,
                    format!("本版本 MCP `export` 只支持 `jsonld`，收到 `{format}`"),
                )
                .with_hint("shacl / jsonschema / sql / mermaid / svg 由 @export-sql 的 brief #187 落地后接入"),
            );
        }
        let graph = match self.load_model(&model_id) {
            Ok(graph) => graph,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        let bytes = match jsonld::export_jsonld_bytes(&graph) {
            Ok(bytes) => bytes,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        if bytes.len() > MAX_EXPORT_BYTES {
            return Envelope::error(
                Diagnostic::error(
                    codes::LIMIT_001,
                    format!("导出 {} 字节，超过上限 {MAX_EXPORT_BYTES} 字节", bytes.len()),
                )
                .with_hint("拆分模型后分次导出"),
            );
        }
        let target = match self.sandbox.output(&path) {
            Ok(path) => path,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        if let Err(error) = atomic_write(&target, &bytes) {
            return Envelope::error(error.into_diagnostic());
        }
        Envelope::success(Some(json!({
            "model_id": model_id,
            "format": format,
            // 03 §1.2：输出里不出现绝对路径。
            "path": self.sandbox.display(&target),
            "bytes": bytes.len(),
            "sha256": sha256::hex_digest(&bytes),
        })))
    }

    // -----------------------------------------------------------------------
    // OWL 2 七工具（03 §5、02 §19.7 双入口）
    // -----------------------------------------------------------------------
    //
    // 七个都是一次「读文件 → 调库函数 → 拼信封」，**没有会话状态**（不写快照、不碰事务，
    // `owl_edit` 也只在给了 `out` 时写它自己声明的那个文件）。
    // 实现在 `src/owl.rs`：那里只有库函数调用，没有一行结构检查（04 AC-30 同源）。

    /// `owl_import`：读入 OWL 2 本体并给出公理计数。
    pub fn owl_import(&mut self, args: &Value) -> Envelope {
        crate::owl::import(&self.sandbox, args)
    }

    /// `owl_export`：把本体写回文件，返回字节数与 `sha256`。
    pub fn owl_export(&mut self, args: &Value) -> Envelope {
        crate::owl::export(&self.sandbox, args)
    }

    /// `owl_check`：DL 结构校验（5 类，不推理）。
    pub fn owl_check(&mut self, args: &Value) -> Envelope {
        crate::owl::check(&self.sandbox, args)
    }

    /// `owl_profile`：profile 语法片段判定（只判语法，不判蕴含）。
    pub fn owl_profile(&mut self, args: &Value) -> Envelope {
        crate::owl::profile_of(&self.sandbox, args)
    }

    /// `owl_render`：类层次 / 属性矩阵只读视图。
    pub fn owl_render(&mut self, args: &Value) -> Envelope {
        crate::owl::render(&self.sandbox, args)
    }

    /// `owl_edit`：公理级编辑原语（幂等，02 §19.8、04 AC-31）。
    pub fn owl_edit(&mut self, args: &Value) -> Envelope {
        crate::owl::edit_axioms(&self.sandbox, args)
    }

    /// `owl_diff`：两份本体的语义 diff（公理级，04 AC-32）。
    pub fn owl_diff(&mut self, args: &Value) -> Envelope {
        crate::owl::diff_ontologies(&self.sandbox, args)
    }

    // -----------------------------------------------------------------------
    // 内部
    // -----------------------------------------------------------------------

    /// 读输入并按 03 §2.1 识别格式（与 CLI 同规则，G-05）。
    ///
    /// 返回 `(输入, 相对 --root 的显示路径)`；显示路径进诊断的 `span.file` 与输出的
    /// `source` 字段，**绝不**是绝对路径（03 §1.2）。
    fn read_input(&self, rel: &str) -> Result<(Input, String), OntoError> {
        let path = self.sandbox.input(rel)?;
        let shown = self.sandbox.display(&path);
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
                .with_hint("源文件必须是 UTF-8 文本；JSON-LD 用 .jsonld 扩展名")
        })?;
        Ok((Input::Dsl(text), shown))
    }

    /// 解析 `model_id` 到图：哈希必须与磁盘上的快照相符，否则报 `ONTO-STORE-001`。
    ///
    /// 为什么用「哈希相符」而不是「进程内缓存」：MCP 会话可能跨多次调用，而快照
    /// 也可能被 CLI 改掉。哈希是唯一能证明「你拿到的是你说的那份」的东西。
    fn load_model(&self, model_id: &str) -> Result<Graph, OntoError> {
        let path = match &self.snapshot {
            Some(path) => path.clone(),
            None => self.sandbox.onto_dir().join("snapshot.json"),
        };
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(OntoError::io(format!("快照不存在: {}", self.sandbox.display(&path)))
                    .with_hint("先调用 `eval` 生成快照，再用它返回的 `model_id`"))
            }
            Err(e) => return Err(OntoError::io(format!("读取快照失败: {e}"))),
        };
        let hash = content_hash(&bytes);
        if hash != model_id {
            return Err(OntoError::store(format!(
                "model_id 不匹配：快照是 `{hash}`，收到 `{model_id}`"
            ))
            .with_hint("用最近一次 `eval` 返回的 `model_id`；快照可能已被别的进程改写"));
        }
        Graph::from_canonical_bytes(&bytes)
    }

    fn current_snapshot_hash(&self) -> Result<Option<String>, OntoError> {
        let path = match &self.snapshot {
            Some(path) => path.clone(),
            None => self.sandbox.onto_dir().join("snapshot.json"),
        };
        Ok(match fs::read(&path) {
            Ok(bytes) => Some(content_hash(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(OntoError::io(format!("读取快照失败: {e}"))),
        })
    }
}

/// eval 的输入（与 CLI 的 `Input` 同语义）。
enum Input {
    /// `.onto` DSL 文本。
    Dsl(String),
    /// JSON-LD 字节（导出物回读，AC-07）。
    JsonLd(Vec<u8>),
}

impl Input {
    fn byte_len(&self) -> usize {
        match self {
            Input::Dsl(text) => text.len(),
            Input::JsonLd(bytes) => bytes.len(),
        }
    }

    fn format_name(&self) -> &'static str {
        match self {
            Input::Dsl(..) => "onto",
            Input::JsonLd(..) => "jsonld",
        }
    }
}

/// 内容嗅探：JSON 对象 + 带 `@context`（与 CLI 同一规则）。
fn looks_like_jsonld(bytes: &[u8]) -> bool {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace());
    matches!(start, Some(i) if bytes[i] == b'{')
        && bytes.windows(b"@context".len()).any(|w| w == b"@context")
}

/// 五类计数（与 CLI `eval` 的 `counts` 同形同序，G-05）。
fn counts(graph: &Graph) -> Value {
    json!({
        "types": graph.schema().types().count(),
        "properties": graph.schema().property_count(),
        "entities": graph.entity_count(),
        "relations": graph.relation_count(),
        "assertions": graph.assertion_count(),
    })
}

/// 标识集合（与 CLI `eval` 的 `identity` 同形，AC-07 的机读判据面）。
fn identity(graph: &Graph) -> Value {
    let mut entities: Vec<&str> = graph.entity_ids().collect();
    entities.sort_unstable();
    let mut relations: Vec<String> = graph
        .relation_ids()
        .map(|id| {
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

/// 事务标识只许出现在一段文件名里（拒绝分隔符与 `..`，否则就是路径穿越）。
fn validate_tx_id(id: &str) -> Result<(), OntoError> {
    let bad = id.is_empty()
        || id == "."
        || id == ".."
        || id.contains('/')
        || id.contains('\\')
        || id.contains('\0')
        || id.starts_with('-')
        || id.len() > 64;
    if bad {
        return Err(OntoError::security(format!("非法事务标识: `{id}`"))
            .with_hint("事务标识只允许字母、数字、下划线、连字符，最长 64 字符"));
    }
    Ok(())
}

/// 工具参数校验：类型不对、缺必填、出现未知键，都报 `ONTO-MCP-001`（03 §5.6）。
pub(crate) struct Params<'a> {
    object: &'a serde_json::Map<String, Value>,
}

impl<'a> Params<'a> {
    pub(crate) fn new(args: &'a Value) -> Result<Self, Diagnostic> {
        match args.as_object() {
            Some(object) => Ok(Self { object }),
            None if args.is_null() => Err(missing_args()),
            None => Err(Diagnostic::error(
                codes::MCP_001,
                format!("`arguments` 必须是 JSON 对象，实际是 {}", kind_of(args)),
            )
            .with_hint("`{\"arguments\": {\"model_id\": \"...\"}}`")),
        }
    }

    pub(crate) fn string(&self, key: &str) -> Result<Option<String>, Diagnostic> {
        match self.object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(other) => Err(Diagnostic::error(
                codes::MCP_001,
                format!("参数 `{key}` 必须是字符串，实际是 {}", kind_of(other)),
            )),
        }
    }

    pub(crate) fn required_string(&self, key: &str) -> Result<String, Diagnostic> {
        self.string(key)?.ok_or_else(|| {
            Diagnostic::error(codes::MCP_001, format!("缺必填参数 `{key}`"))
                .with_hint("见 `tools/list` 的 `inputSchema.required`")
        })
    }

    pub(crate) fn string_array(&self, key: &str) -> Result<Option<Vec<String>>, Diagnostic> {
        match self.object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(items)) => {
                let mut out = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    match item {
                        Value::String(text) => out.push(text.clone()),
                        other => {
                            return Err(Diagnostic::error(
                                codes::MCP_001,
                                format!(
                                    "参数 `{key}[{index}]` 必须是字符串，实际是 {}",
                                    kind_of(other)
                                ),
                            ))
                        }
                    }
                }
                Ok(Some(out))
            }
            Some(other) => Err(Diagnostic::error(
                codes::MCP_001,
                format!("参数 `{key}` 必须是字符串数组，实际是 {}", kind_of(other)),
            )),
        }
    }

    pub(crate) fn boolean(&self, key: &str) -> Result<Option<bool>, Diagnostic> {
        match self.object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(value)) => Ok(Some(*value)),
            Some(other) => Err(Diagnostic::error(
                codes::MCP_001,
                format!("参数 `{key}` 必须是布尔值，实际是 {}", kind_of(other)),
            )),
        }
    }

    pub(crate) fn unsigned(&self, key: &str) -> Result<Option<u64>, Diagnostic> {
        match self.object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(number)) => match number.as_u64() {
                Some(value) => Ok(Some(value)),
                None => Err(Diagnostic::error(
                    codes::MCP_001,
                    format!("参数 `{key}` 必须是非负整数，实际是 {number}"),
                )),
            },
            Some(other) => Err(Diagnostic::error(
                codes::MCP_001,
                format!("参数 `{key}` 必须是非负整数，实际是 {}", kind_of(other)),
            )),
        }
    }

    /// 未知键报错（`additionalProperties: false` 的运行时对应项）——R4：不静默忽略。
    pub(crate) fn reject_unknown(&self, allowed: &[&str]) -> Result<(), Diagnostic> {
        for key in self.object.keys() {
            if !allowed.contains(&key.as_str()) {
                return Err(Diagnostic::error(
                    codes::MCP_001,
                    format!("未知参数 `{key}`"),
                )
                .with_hint(format!("本工具只接受：{}", allowed.join(", "))));
            }
        }
        Ok(())
    }
}

fn missing_args() -> Diagnostic {
    Diagnostic::error(codes::MCP_001, "缺 `arguments`")
        .with_hint("`{\"name\": \"eval\", \"arguments\": {\"source\": \"...\"}}`")
}

/// 参数的 JSON 类型名（诊断用；不打印值，避免把模型正文写进诊断）。
fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
