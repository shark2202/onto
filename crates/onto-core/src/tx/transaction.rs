//! 事务：`begin` → `stage` → `commit` / `rollback`（02-设计.md §6.2、§6.3）。
//!
//! 顺序固定（与 §6.2 一致）：
//!
//! 1. `begin`：拿单写者锁 → 清理崩溃残留 `.tmp` → 记录事务前快照字节（内存基线）。
//! 2. `stage`：把候选字节在内存里校验一遍（不合法直接拒，不落盘）。
//! 3. `commit`：原子替换 `snapshot.json` → 追加 `changes.jsonl` + `fsync` → 释放锁。
//! 4. `rollback`：把 `snapshot.json` 字节恢复成事务前的内容（不存在则删掉新文件）→
//!    清理 `.tmp` → 释放锁；结束时快照字节哈希与事务前**完全一致**。
//!
//! 任一步失败都不改变快照；未显式结束的事务在 `Drop` 时尽力回滚。

use std::fs;
use std::path::PathBuf;

use crate::api::OntoError;

use super::lock::WriteLock;
use crate::store::atomic::{atomic_write, clean_stale_tmp, content_hash};
use crate::store::changes::append_change;
use crate::store::file::FileStorage;
use crate::store::snapshot::{SnapshotModel, SnapshotView};

/// 一个进行中的写事务。
#[derive(Debug)]
pub struct Transaction {
    storage: FileStorage,
    lock: Option<WriteLock>,
    /// 事务前快照字节；`None` 表示事务开始时快照不存在。
    base: Option<Vec<u8>>,
    /// 已 stage 的候选字节。
    staged: Option<Vec<u8>>,
    /// 是否已显式结束（commit 或 rollback）。
    finished: bool,
}

impl Transaction {
    /// 开启事务：拿锁 → 清残留 tmp → 记录基线。
    ///
    /// 锁被占用时返回 `ONTO-STORE-001`，不做任何写入。
    pub fn begin(storage: &FileStorage) -> Result<Self, OntoError> {
        let lock = WriteLock::acquire(storage.layout().lock_path())?;
        // 持有锁的地盘里，残留 .tmp 只可能来自上一次崩溃。
        clean_stale_tmp(&storage.layout().onto_dir())?;
        let base = storage.read_snapshot_bytes()?;
        Ok(Self {
            storage: storage.clone(),
            lock: Some(lock),
            base,
            staged: None,
            finished: false,
        })
    }

    /// 便捷入口：按项目根目录开启事务。
    pub fn begin_at(root: impl Into<PathBuf>) -> Result<Self, OntoError> {
        Self::begin(&FileStorage::new(root))
    }

    pub fn storage(&self) -> &FileStorage {
        &self.storage
    }

    /// 事务前快照的内容指纹（`None` = 事务前没有快照）。
    pub fn base_hash(&self) -> Option<String> {
        self.base.as_deref().map(content_hash)
    }

    /// 磁盘上当前快照的内容指纹。
    pub fn current_hash(&self) -> Result<Option<String>, OntoError> {
        Ok(self.storage.read_snapshot_bytes()?.as_deref().map(content_hash))
    }

    /// 事务前字节。
    pub fn base_bytes(&self) -> Option<&[u8]> {
        self.base.as_deref()
    }

    /// 已 stage 的候选字节。
    pub fn staged_bytes(&self) -> Option<&[u8]> {
        self.staged.as_deref()
    }

    /// 暂存候选字节。结构不合法（非 JSON / `format` 不支持 / 缺 `model`）返回
    /// `ONTO-STORE-001`，快照与已暂存内容都不变。
    pub fn stage_bytes(&mut self, bytes: Vec<u8>) -> Result<(), OntoError> {
        // 先校验再赋值：非法数据连暂存区都进不去。
        SnapshotModel::from_bytes(&bytes)?;
        self.staged = Some(bytes);
        Ok(())
    }

    /// 暂存模型（走 [`SnapshotView`]，不依赖具体模型类型）。
    pub fn stage_model<M: SnapshotView + ?Sized>(&mut self, model: &M) -> Result<(), OntoError> {
        self.stage_bytes(model.to_snapshot_bytes()?)
    }

    /// 把已暂存内容原子落盘，但**不**追加变更日志、也不结束事务。
    ///
    /// 正常流程由 [`commit`](Self::commit) 调用；单独暴露是为了让「写到一半失败 → 回滚」
    /// 这条路径可被测试直接驱动。
    pub fn apply(&mut self) -> Result<(), OntoError> {
        let Some(bytes) = self.staged.clone() else {
            return Err(OntoError::store("事务没有暂存内容").with_hint("先调用 stage_model/stage_bytes"));
        };
        atomic_write(&self.storage.layout().snapshot_path(), &bytes)
    }

    /// 提交：原子替换快照 → 追加变更日志 → 释放锁。
    ///
    /// 未暂存任何内容时提交视为空提交：不写盘、不写日志，只释放锁。
    pub fn commit(mut self) -> Result<(), OntoError> {
        let result = match self.staged.clone() {
            None => Ok(()),
            Some(bytes) => {
                atomic_write(&self.storage.layout().snapshot_path(), &bytes)?;
                append_change(
                    &self.storage.layout().changes_path(),
                    &crate::store::changes::ChangeRecord::new(bytes.len(), content_hash(&bytes)),
                )
            }
        };
        match result {
            Ok(()) => {
                self.finished = true;
                self.release()
            }
            Err(e) => {
                // 提交失败：把快照恢复成事务前状态，再放锁。
                let _ = self.restore();
                self.finished = true;
                let _ = self.release();
                Err(e)
            }
        }
    }

    /// 回滚：快照字节恢复成事务前内容，清理 `.tmp`，释放锁。
    ///
    /// 结束时快照内容指纹必然等于 [`base_hash`](Self::base_hash)。
    pub fn rollback(mut self) -> Result<(), OntoError> {
        let restored = self.restore();
        self.finished = true;
        let released = self.release();
        restored.and(released)
    }

    /// 恢复基线字节：快照不存在则删掉事务期间新建的文件。
    fn restore(&mut self) -> Result<(), OntoError> {
        let snapshot = self.storage.layout().snapshot_path();
        match &self.base {
            Some(base) => {
                let current = self.storage.read_snapshot_bytes()?;
                if current.as_deref() != Some(base.as_slice()) {
                    atomic_write(&snapshot, base)?;
                }
            }
            None => {
                if snapshot.exists() {
                    fs::remove_file(&snapshot).map_err(|e| {
                        OntoError::io(format!("回滚删除快照 {} 失败: {e}", snapshot.display()))
                    })?;
                }
            }
        }
        clean_stale_tmp(&self.storage.layout().onto_dir())?;
        Ok(())
    }

    fn release(&mut self) -> Result<(), OntoError> {
        match self.lock.take() {
            Some(lock) => lock.release(),
            None => Ok(()),
        }
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.restore();
            let _ = self.release();
            self.finished = true;
        }
    }
}
