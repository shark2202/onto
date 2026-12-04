//! store —— 快照存储：单文件快照 + 变更日志（02-设计.md §6.1、§6.2）。
//!
//! 形态：
//!
//! ```text
//! .onto/
//!   snapshot.json    # 规范快照，权威派生结果，只读、可哈希
//!   changes.jsonl    # 已提交变更日志，追加写、可审计
//!   lock             # 单写者锁（见 crate::tx）
//! ```
//!
//! 三条硬约束：
//! - **原子**：写入走 临时文件 → `fsync` → `rename`，失败不改变现有快照（[`atomic`]）。
//! - **确定性**：规范字节 = 键排序的紧凑 JSON + 单个换行，同输入同输出（[`snapshot`]）。
//! - **坏输入不炸**：残留 `.tmp`、被截断的日志尾行都按可恢复情形处理，不 panic。
//!
//! R-10 的写侧（锁 + 事务 + 回滚）在 [`crate::tx`]；本模块只负责「字节怎么安全落盘」。

pub mod atomic;
pub mod changes;
pub mod file;
pub mod snapshot;

pub use atomic::{atomic_write, clean_stale_tmp, content_hash, stale_tmp_paths, tmp_path_for};
pub use changes::{append_change, last_change, read_changes, ChangeRecord, CHANGES_FORMAT};
pub use file::{FileStorage, Layout};
pub use snapshot::{SnapshotModel, SnapshotView, SNAPSHOT_FORMAT};
