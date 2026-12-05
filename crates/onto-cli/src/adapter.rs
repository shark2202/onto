//! 字节存取适配器（03 §1.1 `--adapter <file|stub>`、05 Q-22 裁决、04 §三 AC-18）。
//!
//! # 形状
//!
//! 全局参数 `--adapter <file|stub>`，默认 `file`。两个值都实现内核的
//! [`onto_core::api::Storage`]：替换点在内核眼里是**同一个 trait**，入口层只换实现，
//! 不改内核、不改检查、不改导出（02 §一「适配器通过接口注册，不修改内核」、R-16）。
//!
//! | 值 | 载体 | 落盘 | 用途 |
//! |---|---|---|---|
//! | `file`（默认） | [`FileBytes`]（按路径，与 `FileStorage` 同一套原语 `atomic_write`） | 是 | v1 的内置快照存储 |
//! | `stub` | [`MemoryStorage`]（进程内 `RefCell<Option<Vec<u8>>>`） | 否 | AC-18 的第二条载入路径（测试用适配器） |
//!
//! # 为什么不是 `FileStorage` 本身
//!
//! `FileStorage` 把快照路径**固定**成 `<root>/.onto/snapshot.json`；而 CLI 的快照路径由
//! `--out` 参数化（AC-11 就用 `eval --out snapshot.json`）。适配器要能对任意快照路径工作，
//! 所以文件侧复用同一套原语（[`atomic_write`]）按路径存取，写前同样先做
//! 「能被 `Graph::from_canonical_bytes` 吃回去」的校验——宁可拒写，也不落一份自己都读不
//! 回来的快照（`api::Storage` 的语义要求，与 `FileStorage::save_bytes` 一致）。
//!
//! # 语义边界（AC-18 的全部意义）
//!
//! 适配器**只改字节存取路径，不改模型语义**。因此：
//!
//! - `--adapter stub` 与默认 `file` 对同一输入的**诊断集合**相同（诊断全来自同一条管线，
//!   适配器在管线之后才介入）；
//! - 导出产物**逐字节相同**（产物只由重建出的 [`Graph`] 决定，而
//!   `Graph::from_canonical_bytes` 是 `to_canonical_bytes` 的严格逆运算）。
//!
//! 两条路径都**不跳过** `from_canonical_bytes` 这个检查点：适配器把规范字节交回来之后，
//! 一律用读回的字节重建图再导出。否则「字节往返是透明的」就只是口头断言。
//!
//! # 已知边界（不伪装）
//!
//! - `stub` 是**进程内**存储：CLI 每次调用都是新进程，所以「没有源文件、只读快照」的命令
//!   （如 `export` 不带位置参数）在 `stub` 下必然报「内存快照不存在」（`ONTO-STORE-001`，
//!   退出码 5）。这不是缺陷，是「内存」的字面语义；跨进程复用得靠 `file`。
//! - 导出路径上 `file` 适配器**不落盘**：03 §2.2 的 `export` 没有「写快照」的承诺
//!   （`--out` 只写导出产物），所以那里的检查点只做「字节 → 图」的读回，落盘留给
//!   `eval` / `tx`。`stub` 则**真的**多走一次内存存取（`save_bytes` → `load_bytes`），
//!   两者随后走完全相同的 `from_canonical_bytes` + 导出。
//! - `--adapter` 只影响快照读写面（`eval` 的快照产出、依赖 `.onto/snapshot.json` 的读入、
//!   `export` 的字节检查点）。`owl` / `spec` / `mermaid` 这类完全不碰存储的命令与之无关；
//!   `tx` 需要持久提交，`stub` 下显式拒绝（用法错），不静默写盘。

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use onto_core::api::{OntoError, Storage};
use onto_core::graph::Graph;
use onto_core::store::atomic_write;

/// 允许的适配器取值，**顺序即输出顺序**（用法错误里逐个列出，R3）。
///
/// 规格里只有这两个值（03 §1.1 / 05 Q-22），所以这里是封闭集合：不认环境变量、
/// 不认别名（隐式切换会让「用的是哪个适配器」不可从命令行复现）。
pub const NAMES: &[&str] = &["file", "stub"];

/// 快照字节存取适配器。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapter {
    /// 内置适配器：快照落到文件（`--out` / `.onto/snapshot.json`）。
    File,
    /// 测试用适配器：快照只存在本进程内存里，不落盘。
    Stub,
}

impl Default for Adapter {
    fn default() -> Self {
        Self::File
    }
}

impl Adapter {
    /// 解析 `--adapter` 的取值。`None` = 非法值，调用方必须报用法错（退出码 2）。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "file" => Some(Self::File),
            "stub" => Some(Self::Stub),
            _ => None,
        }
    }

    /// 规范里的名字（与 [`NAMES`] 同源）。
    pub fn name(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Stub => "stub",
        }
    }

    pub fn is_stub(self) -> bool {
        self == Self::Stub
    }

    /// 输出的「实际承载」标识：`stub` 下快照没有路径，输出不得给出一个不存在的路径。
    pub fn carrier(self, path: &Path, shown: &str) -> String {
        match self {
            Self::File => shown.to_string(),
            Self::Stub => {
                let _ = path;
                MEMORY_CARRIER.to_string()
            }
        }
    }

    /// 规范字节走一遍「存 → 取回」，返回**取回**的字节（`eval` 走这条路）。
    ///
    /// `file` 落盘后读回（原子写，与 `FileStorage` 同一套原语）；`stub` 存进进程内存储再读回。
    pub fn roundtrip(self, path: &Path, canonical: &[u8]) -> Result<Vec<u8>, OntoError> {
        let storage: Box<dyn Storage> = match self {
            Self::File => Box::new(FileBytes::new(path)),
            Self::Stub => Box::new(MemoryStorage::new()),
        };
        storage.save_bytes(canonical)?;
        storage.load_bytes()
    }

    /// 只读检查点：把规范字节交给适配器交回（`export` 走这条路）。
    ///
    /// `file` 在这里**不落盘**（03 §2.2 的 `export` 不承诺写快照，`--out` 只写导出产物）；
    /// `stub` 真的多走一次内存存取。两条路径之后都由调用方做同一个
    /// `Graph::from_canonical_bytes`，再导出——所以「产物逐字节相同」是被 `from_canonical_bytes`
    /// 的逆运算性质**验证**出来的，不是口头约定。
    pub fn checkpoint(self, canonical: &[u8]) -> Result<Vec<u8>, OntoError> {
        match self {
            Self::File => Ok(canonical.to_vec()),
            Self::Stub => {
                let storage = MemoryStorage::new();
                storage.save_bytes(canonical)?;
                storage.load_bytes()
            }
        }
    }

    /// 读快照字节（不带源文件、只读快照的命令走这条路）。
    pub fn load(self, path: &Path) -> Result<Vec<u8>, OntoError> {
        match self {
            Self::File => FileBytes::new(path).load_bytes(),
            // 进程内存储：新进程里必然为空 —— 报码而不是返回空字节（闭世界语义）。
            Self::Stub => MemoryStorage::new().load_bytes(),
        }
    }
}

/// `stub` 适配器在输出里代表快照的承载名（不是路径，`<`/`>` 明示它不是文件系统路径）。
pub const MEMORY_CARRIER: &str = "<memory>";

/// 进程内快照存储（`--adapter stub`）：`api::Storage` 的内存实现。
///
/// 语义与 `FileStorage` 逐条对齐，只有载体不同：
/// - `save_bytes` 先校验字节能被 `Graph::from_canonical_bytes` 吃回去，否则拒存（`ONTO-STORE-001`）；
/// - `load_bytes` 在「没有快照」时报 `ONTO-STORE-001`，**不返回空字节**（「没有快照」与
///   「快照是空模型」必须可区分，02 §5.3 闭世界语义）；
/// - 交出的字节就是存进去的字节，一个比特都不改写。
#[derive(Debug, Default)]
pub struct MemoryStorage {
    bytes: RefCell<Option<Vec<u8>>>,
}

impl MemoryStorage {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Storage for MemoryStorage {
    fn load_bytes(&self) -> Result<Vec<u8>, OntoError> {
        self.bytes.borrow().clone().ok_or_else(|| {
            OntoError::store("内存快照不存在：stub 适配器是进程内存储，跨进程不保留")
                .with_hint("从源文件载入（`onto export … <file.onto>`）或改用 --adapter file（默认）")
        })
    }

    fn save_bytes(&self, bytes: &[u8]) -> Result<(), OntoError> {
        // 与 `FileStorage::save_bytes` 同一条写前校验：宁可拒存，也不存一份自己都读不回来的快照。
        Graph::from_canonical_bytes(bytes)?;
        *self.bytes.borrow_mut() = Some(bytes.to_vec());
        Ok(())
    }
}

/// 按路径的文件快照存储：`api::Storage` 的文件实现（`file` 适配器）。
///
/// 与 `FileStorage` 的差别只有一处：路径不固定（`FileStorage` 恒为 `.onto/snapshot.json`，
/// CLI 的快照路径由 `--out` 参数化）。原子性与写前校验完全相同。
#[derive(Debug)]
pub struct FileBytes {
    path: PathBuf,
}

impl FileBytes {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl Storage for FileBytes {
    /// 「快照不在」沿用 CLI 既有口径 `ONTO-IO-001`（与接入适配器之前的 `load_snapshot`
    /// 一字不差的报文与退出码 5），不借机改口径。
    fn load_bytes(&self) -> Result<Vec<u8>, OntoError> {
        fs::read(&self.path).map_err(|e| {
            OntoError::io(format!(
                "读快照 {} 失败: {e}",
                self.path.display()
            ))
        })
    }

    fn save_bytes(&self, bytes: &[u8]) -> Result<(), OntoError> {
        Graph::from_canonical_bytes(bytes)?;
        atomic_write(&self.path, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use onto_core::api::codes;
    use onto_core::api::ModelView;
    use onto_core::graph::{Entity, Graph};
    use onto_core::schema::Schema;

    /// 编译期契约：两个实现都是 `api::Storage`（替换点对内核是同一个 trait）。
    fn assert_storage<T: Storage>(_: &T) {}

    fn sample_graph() -> Graph {
        let mut graph = Graph::new(Schema::new("pv"));
        graph
            .add_entity(Entity::new("pv:Unit/u1", "Unit"))
            .expect("加入实体");
        graph
    }

    #[test]
    fn both_implementations_are_api_storage() {
        let memory = MemoryStorage::new();
        let file = FileBytes::new("/tmp/onto-adapter-not-used.json");
        assert_storage(&memory);
        assert_storage(&file);
    }

    #[test]
    fn memory_storage_roundtrip_is_byte_identical() {
        let bytes = sample_graph().to_canonical_bytes().unwrap();
        let storage = MemoryStorage::new();
        storage.save_bytes(&bytes).unwrap();
        let back = storage.load_bytes().unwrap();
        assert_eq!(back, bytes, "存取一个比特都不许改写");
        // 读回的字节必须能重建成**同一个**图（往返幂等）。
        let graph = Graph::from_canonical_bytes(&back).unwrap();
        assert_eq!(graph.to_canonical_bytes().unwrap(), bytes);
    }

    #[test]
    fn memory_storage_distinguishes_missing_snapshot_from_empty_model() {
        let storage = MemoryStorage::new();
        let error = storage.load_bytes().unwrap_err();
        assert_eq!(error.code, codes::STORE_001);
        assert!(!error.message.is_empty());
        // 空模型也是「有快照」，与「没有快照」必须可区分（02 §5.3）。
        let empty = Graph::new(Schema::new("pv")).to_canonical_bytes().unwrap();
        storage.save_bytes(&empty).unwrap();
        assert_eq!(storage.load_bytes().unwrap(), empty);
    }

    #[test]
    fn memory_storage_refuses_bytes_it_cannot_read_back() {
        let storage = MemoryStorage::new();
        let error = storage.save_bytes(b"not a canonical snapshot").unwrap_err();
        assert_eq!(error.code, codes::STORE_001, "坏字节必须拒存，不新增诊断码（R2）");
        assert!(
            storage.load_bytes().is_err(),
            "拒存后不得留下半份快照（仍然没有快照）"
        );
    }

    #[test]
    fn file_bytes_roundtrip_and_missing_snapshot_reports_io() {
        let mut root = std::env::temp_dir();
        root.push(format!("onto-cli-adapter-{}-{}", std::process::id(), "file"));
        let _ = fs::remove_dir_all(&root);
        let path = root.join("sub/snapshot.json");
        let storage = FileBytes::new(&path);
        let error = storage.load_bytes().unwrap_err();
        assert_eq!(error.code, codes::IO_001, "快照不在沿用 CLI 既有口径");
        let bytes = sample_graph().to_canonical_bytes().unwrap();
        storage.save_bytes(&bytes).unwrap();
        assert_eq!(storage.load_bytes().unwrap(), bytes);
        assert!(path.exists(), "文件适配器必须真的落盘");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adapter_parse_is_a_closed_set_matching_names() {
        for name in NAMES {
            let adapter = Adapter::parse(name).unwrap_or_else(|| panic!("{name} 必须被接受"));
            assert_eq!(adapter.name(), *name, "NAME 表与 parse 必须同源");
        }
        assert_eq!(Adapter::parse("file"), Some(Adapter::File));
        assert_eq!(Adapter::parse("stub"), Some(Adapter::Stub));
        assert_eq!(Adapter::default(), Adapter::File, "默认必须是 file");
        for bad in ["", "File", "STUB", "memory", "postgres", "stub "] {
            assert_eq!(Adapter::parse(bad), None, "非法值 `{bad}` 必须被拒");
        }
    }

    #[test]
    fn both_adapters_carry_the_same_canonical_bytes() {
        let bytes = sample_graph().to_canonical_bytes().unwrap();
        let file = Adapter::File.checkpoint(&bytes).unwrap();
        let stub = Adapter::Stub.checkpoint(&bytes).unwrap();
        assert_eq!(stub, file, "checkpoint 取回的字节必须逐字节相同");
        let path = std::env::temp_dir().join(format!("onto-cli-adapter-{}.json", std::process::id()));
        let file_rt = Adapter::File.roundtrip(&path, &bytes).unwrap();
        let stub_rt = Adapter::Stub.roundtrip(&path, &bytes).unwrap();
        assert_eq!(stub_rt, file_rt, "roundtrip 取回的字节必须逐字节相同");
        let _ = fs::remove_file(&path);
    }
}
