//! `onto tx begin|write|commit|rollback` 的**跨进程**事务状态。
//!
//! 为什么不是直接用 `onto_core::tx::Transaction`：它的基线（`base`）活在进程内存里，
//! 且 `Drop` 时会回滚。而 03-接口与命令.md §2.1/§2.2 把 `tx begin` / `tx commit` /
//! `tx rollback` 定义成**三条独立命令**，必然是三个进程（§5.3 的「进程退出即回滚」
//! 只适用于单进程的 MCP 会话）。因此 CLI 必须把基线落盘：
//!
//! ```text
//! .onto/tx/<id>.json   # {format,id,base_hash,staged_hash,base_present}
//! .onto/tx/<id>.base   # 事务前快照的原始字节（begin 时快照不存在则没有此文件）
//! ```
//!
//! 事务边界用 `.onto/tx/<id>.json` 的 `create_new` 语义表示：同一 id 不能重复 begin。
//! 每次读写窗口内仍拿 `tx::WriteLock`（02 §6.2 第 1 步）：锁只在窗口里持有，事务的
//! "开着"由状态文件表示。两者都不写时间戳、不写随机 ID（R4）。
//!
//! 回滚的判据是**字节哈希相等**：`content_hash(snapshot) == base_hash`。

use std::fs;
use std::path::PathBuf;

use onto_core::api::{codes, OntoError, Storage};
use onto_core::store::atomic_write;
use onto_core::store::{changes, content_hash, ChangeRecord, FileStorage};
use onto_core::tx::WriteLock;
use serde_json::{json, Value};

use crate::sandbox::Sandbox;

/// 事务状态文件格式版本。
pub const TX_FORMAT: u32 = 1;

/// 默认事务标识（确定性：同一条命令两次运行的标识相同）。
pub const DEFAULT_ID: &str = "tx-0001";

/// 一个进行中的事务。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TxState {
    pub id: String,
    /// 事务前快照的哈希；`None` = 事务前没有快照。
    pub base_hash: Option<String>,
    /// 已写入快照的候选内容哈希；`None` = 还没写过。
    pub staged_hash: Option<String>,
    pub base_present: bool,
}

impl TxState {
    pub fn to_bytes(&self) -> Vec<u8> {
        let value = json!({
            "format": TX_FORMAT,
            "id": self.id,
            "base_hash": self.base_hash,
            "staged_hash": self.staged_hash,
            "base_present": self.base_present,
        });
        let mut bytes = serde_json::to_vec(&value).expect("TxState 只含可序列化字段");
        bytes.push(b'\n');
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, OntoError> {
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|e| OntoError::store(format!("事务状态不是合法 JSON: {e}")))?;
        match value.get("format").and_then(Value::as_u64) {
            Some(n) if n == TX_FORMAT as u64 => {}
            other => {
                return Err(OntoError::store(format!(
                    "事务状态格式版本不支持: {other:?}（只认 {TX_FORMAT}）"
                ))
                .with_hint("删掉 .onto/tx/ 下的残留状态后重新 begin（确认没有别的进程在写）"))
            }
        }
        Ok(Self {
            id: str_field(&value, "id")?.unwrap_or_default(),
            base_hash: str_field(&value, "base_hash")?,
            staged_hash: str_field(&value, "staged_hash")?,
            base_present: value
                .get("base_present")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

fn str_field(value: &Value, key: &str) -> Result<Option<String>, OntoError> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(other) => Err(OntoError::store(format!(
            "事务状态的 {key} 必须是字符串或 null，实际是 {other}"
        ))),
    }
}

/// 事务标识只许出现在**一段**文件名里：拒绝分隔符与 `..`（否则就是路径穿越）。
pub fn validate_id(id: &str) -> Result<(), OntoError> {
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

fn tx_dir(sb: &Sandbox) -> PathBuf {
    sb.onto_dir().join("tx")
}

fn state_path(sb: &Sandbox, id: &str) -> PathBuf {
    tx_dir(sb).join(format!("{id}.json"))
}

fn base_path(sb: &Sandbox, id: &str) -> PathBuf {
    tx_dir(sb).join(format!("{id}.base"))
}

/// 在 `.onto/lock` 的单写者锁下执行一段操作；无论成功失败都释放锁。
fn with_lock<T>(
    sb: &Sandbox,
    f: impl FnOnce(&FileStorage) -> Result<T, OntoError>,
) -> Result<T, OntoError> {
    let storage = FileStorage::new(sb.root());
    let lock = WriteLock::acquire(storage.layout().lock_path())?;
    let result = f(&storage);
    let released = lock.release();
    // 释放锁失败也要上报：留下的锁文件会让下一次写入神秘报「锁被占用」（R3）。
    result.and_then(|value| released.map(|()| value))
}

/// 读取事务前快照的原始字节（`None` = 事务前没有快照）。
pub fn base_bytes(sb: &Sandbox, id: &str) -> Result<Option<Vec<u8>>, OntoError> {
    let state = load_state(sb, id)?;
    if !state.base_present {
        return Ok(None);
    }
    match fs::read(base_path(sb, id)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(OntoError::store(format!(
            "事务 {id} 的基线文件丢失: {}",
            base_path(sb, id).display()
        ))
        .with_hint("事务状态已损坏，用 `onto tx rollback` 结束它，或人工确认后删 .onto/tx/")),
        Err(e) => Err(OntoError::io(format!("读基线文件失败: {e}"))),
    }
}

pub fn load_state(sb: &Sandbox, id: &str) -> Result<TxState, OntoError> {
    let path = state_path(sb, id);
    match fs::read(&path) {
        Ok(bytes) => TxState::from_bytes(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(OntoError::store(format!("没有进行中的事务 {id}"))
                .with_hint("先用 `onto tx begin --id <id>` 开启事务"))
        }
        Err(e) => Err(OntoError::io(format!("读事务状态失败: {e}"))),
    }
}

fn save_state(sb: &Sandbox, state: &TxState) -> Result<(), OntoError> {
    atomic_write(&state_path(sb, &state.id), &state.to_bytes())
}

fn clear_state(sb: &Sandbox, id: &str) -> Result<(), OntoError> {
    let mut paths = vec![state_path(sb, id), base_path(sb, id), docs_path(sb, id)];
    for index in document_blob_indices(sb, id)? {
        paths.push(document_blob_path(sb, id, index));
    }
    for path in paths {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(OntoError::io(format!(
                    "清理事务文件 {} 失败: {e}",
                    path.display()
                )))
            }
        }
    }
    Ok(())
}

/// `tx begin`：记基线（字节 + 哈希），并建事务状态。
pub fn begin(sb: &Sandbox, id: &str) -> Result<TxState, OntoError> {
    validate_id(id)?;
    if state_path(sb, id).exists() {
        return Err(OntoError::store(format!("事务 {id} 已经开着"))
            .with_hint("先 `onto tx commit` 或 `onto tx rollback`，或换一个 --id"));
    }
    with_lock(sb, |storage| {
        fs::create_dir_all(tx_dir(sb))
            .map_err(|e| OntoError::io(format!("建事务目录失败: {e}")))?;
        let base = storage.read_snapshot_bytes()?;
        if let Some(bytes) = &base {
            atomic_write(&base_path(sb, id), bytes)?;
        }
        let state = TxState {
            id: id.to_string(),
            base_hash: base.as_deref().map(content_hash),
            staged_hash: None,
            base_present: base.is_some(),
        };
        // create_new 语义由上游的 exists 检查 + 单写者锁共同保证；状态文件本身用
        // atomic_write 落盘（临时文件 + rename），不会留半份状态。
        save_state(sb, &state)?;
        Ok(state)
    })
}

/// `tx write`：把候选字节写进快照（先过存储层信封校验），并记为已暂存。
///
/// 注意：**是不是"非法数据"由调用方在写之前判定**（管线有 error 诊断就不进来）。
/// 本函数只保证"就算写，也写不进一份自己读不回来的快照"（`ONTO-STORE-001`）。
pub fn write(sb: &Sandbox, id: &str, bytes: &[u8]) -> Result<String, OntoError> {
    let mut state = load_state(sb, id)?;
    with_lock(sb, |storage| {
        <FileStorage as Storage>::save_bytes(storage, bytes)?;
        let hash = content_hash(bytes);
        state.staged_hash = Some(hash.clone());
        save_state(sb, &state)?;
        Ok(hash)
    })
}

/// `tx commit`：追加一条变更日志，清掉事务状态。返回 `(base_hash, snapshot_hash)`。
pub fn commit(sb: &Sandbox, id: &str) -> Result<(Option<String>, Option<String>), OntoError> {
    let state = load_state(sb, id)?;
    with_lock(sb, |storage| {
        let current = storage.read_snapshot_bytes()?;
        if state.staged_hash.is_some() {
            if let Some(bytes) = &current {
                changes::append_change(
                    &storage.layout().changes_path(),
                    &ChangeRecord::new(bytes.len(), content_hash(bytes)),
                )?;
            }
        }
        clear_state(sb, id)?;
        Ok((
            state.base_hash.clone(),
            current.as_deref().map(content_hash),
        ))
    })
}

/// `tx rollback`：把快照恢复成事务前字节，清掉事务状态。返回 `(base_hash, snapshot_hash)`。
pub fn rollback(sb: &Sandbox, id: &str) -> Result<(Option<String>, Option<String>), OntoError> {
    let state = load_state(sb, id)?;
    let base = base_bytes(sb, id)?;
    with_lock(sb, |storage| {
        // 先还原**文档**（`owl edit --out` 在事务开着时改的那些），再还原快照：
        // 两者是两套东西（快照住 `.onto/`，文档是用户的 `.ofn`），04 AC-31 两条都要回滚。
        restore_documents(sb, id)?;
        match &base {
            Some(bytes) => {
                <FileStorage as Storage>::save_bytes(storage, bytes)?;
            }
            None => {
                let snapshot = storage.layout().snapshot_path();
                match fs::remove_file(&snapshot) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        return Err(OntoError::io(format!("回滚删除快照失败: {e}")))
                    }
                }
            }
        }
        let after = storage.read_snapshot_bytes()?;
        clear_state(sb, id)?;
        Ok((state.base_hash.clone(), after.as_deref().map(content_hash)))
    })
}

/// 回滚后的自检：哈希必须与事务前一致，否则是内部缺陷（退出码 3，不谎报成功）。
pub fn assert_restored(
    base_hash: &Option<String>,
    after_hash: &Option<String>,
) -> Result<(), OntoError> {
    if base_hash == after_hash {
        return Ok(());
    }
    Err(OntoError::new(
        codes::INTERNAL_001,
        format!("回滚后快照哈希与事务前不一致: 事务前 {base_hash:?}，回滚后 {after_hash:?}"),
    )
    .with_hint("快照已被外部改写或基线文件损坏；请人工核对 .onto/ 后再试"))
}

// ---------------------------------------------------------------------------
// 文档级基线（04 AC-31 的 `tx begin → owl edit → tx rollback` 那一条腿）
// ---------------------------------------------------------------------------

/// 文档记录格式版本（`.onto/tx/<id>.docs.json`）。
pub const DOCS_FORMAT: u32 = 1;

fn docs_path(sb: &Sandbox, id: &str) -> PathBuf {
    tx_dir(sb).join(format!("{id}.docs.json"))
}

fn document_blob_path(sb: &Sandbox, id: &str, index: usize) -> PathBuf {
    tx_dir(sb).join(format!("{id}.doc{index}"))
}

/// 已登记文档条目的全部下标（用于清场；只认 `<id>.doc<数字>` 形态）。
fn document_blob_indices(sb: &Sandbox, id: &str) -> Result<Vec<usize>, OntoError> {
    let prefix = format!("{id}.doc");
    let mut out = Vec::new();
    let entries = match fs::read_dir(tx_dir(sb)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(OntoError::io(format!("读事务目录失败: {e}"))),
    };
    for entry in entries {
        let entry = entry.map_err(|e| OntoError::io(format!("读事务目录失败: {e}")))?;
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        if let Some(index) = rest.parse::<usize>().ok() {
            out.push(index);
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn load_documents(sb: &Sandbox, id: &str) -> Result<Vec<Value>, OntoError> {
    match fs::read(docs_path(sb, id)) {
        Ok(bytes) => {
            let value: Value = serde_json::from_slice(&bytes).map_err(|e| {
                OntoError::store(format!("事务 {id} 的文档基线不是合法 JSON: {e}"))
                    .with_hint("删掉 .onto/tx/ 下的残留状态后重新 begin（确认没有别的进程在写）")
            })?;
            match value.get("format").and_then(Value::as_u64) {
                Some(n) if n == DOCS_FORMAT as u64 => {}
                other => {
                    return Err(OntoError::store(format!(
                        "事务 {id} 的文档基线格式版本不支持: {other:?}（只认 {DOCS_FORMAT}）"
                    )))
                }
            }
            Ok(value
                .get("files")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(OntoError::io(format!("读事务文档基线失败: {e}"))),
    }
}

fn save_documents(sb: &Sandbox, id: &str, files: &[Value]) -> Result<(), OntoError> {
    let mut bytes = serde_json::to_vec(&json!({"format": DOCS_FORMAT, "files": files}))
        .map_err(|e| OntoError::internal(format!("序列化文档基线失败: {e}")))?;
    bytes.push(b'\n');
    atomic_write(&docs_path(sb, id), &bytes)
}

/// 事务开着时，把文档 `rel` 的**当前字节**记进事务（`tx rollback` 要还原它们）。
///
/// 为什么需要：`onto tx` 的基线是 `.onto/snapshot.json`（图快照），而 `owl edit --out`
/// 改的是用户的 `.ofn` 文档——两者不是同一个东西。04 AC-31 要求「`tx begin` → 编辑 →
/// `tx rollback` 后规范字节与事务前完全一致」，所以文档的改前字节必须随事务记住。
///
/// 三条口径：
/// - **事务没开就是 no-op**：`owl edit` 不依赖事务，不带事务跑是正常用法；
/// - **同一文档在一次事务里只记第一次的字节**：连做两次编辑仍回滚到事务前；
/// - **改前不存在也记**（`present: false`）：回滚要删掉这一轮新造出来的文件。
///
/// 写入顺序是「先记基线，再写文档」（`cmd_edit`），中间没有第二次判定。
pub fn record_document(sb: &Sandbox, id: &str, rel: &str) -> Result<(), OntoError> {
    if !state_path(sb, id).exists() {
        return Ok(());
    }
    let mut files = load_documents(sb, id)?;
    if files
        .iter()
        .any(|entry| entry.get("rel").and_then(Value::as_str) == Some(rel))
    {
        return Ok(());
    }
    let path = sb.root().join(rel);
    match fs::read(&path) {
        Ok(bytes) => {
            let index = files.len();
            atomic_write(&document_blob_path(sb, id, index), &bytes)?;
            files.push(json!({"rel": rel, "present": true, "blob": index}));
        }
        // 改前不存在：不是错，回滚时删掉即可（新建的文档要被撤销）。
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            files.push(json!({"rel": rel, "present": false}));
        }
        Err(e) => return Err(OntoError::io(format!("读 {rel} 的改前字节失败: {e}"))),
    }
    save_documents(sb, id, &files)
}

/// 把登记过的文档还原成事务前字节（`tx rollback` 的文档腿）。
fn restore_documents(sb: &Sandbox, id: &str) -> Result<(), OntoError> {
    for entry in load_documents(sb, id)? {
        let rel = entry
            .get("rel")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let path = sb.root().join(&rel);
        if entry.get("present").and_then(Value::as_bool) == Some(true) {
            let index = entry.get("blob").and_then(Value::as_u64).unwrap_or(0) as usize;
            let blob = document_blob_path(sb, id, index);
            let bytes = fs::read(&blob).map_err(|e| {
                OntoError::store(format!("事务 {id} 的文档基线丢失（{}）: {e}", blob.display()))
                    .with_hint("基线文件被外部删除；人工核对后再 rollback")
            })?;
            atomic_write(&path, &bytes)?;
        } else {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(OntoError::io(format!("回滚删除 {rel} 失败: {e}")))
                }
            }
        }
    }
    Ok(())
}
