//! 单写者锁（02-设计.md §6.2 第 1 步、§6.3）。
//!
//! macOS 没有可靠的 `flock`，因此用 `O_EXCL` 语义的 `create_new` 建锁文件：
//! 建成功即持锁，`AlreadyExists` 即锁被占用 → `ONTO-STORE-001`，**不静默覆盖**。
//!
//! 锁文件内容只有 `pid=<n>`，不写时间戳（确定性无关，但也就没有过期时间语义）。
//! 崩溃残留的锁需要人确认后删除；提示语里写清楚这一点，避免「锁住了却不知道为什么」。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::api::OntoError;

/// 持有的写锁；`Drop` 时尽力删除锁文件。
#[derive(Debug)]
pub struct WriteLock {
    path: PathBuf,
    held: bool,
}

impl WriteLock {
    /// 建锁。锁已被占用（含上次崩溃的残留）返回 `ONTO-STORE-001`。
    pub fn acquire(path: impl Into<PathBuf>) -> Result<Self, OntoError> {
        let path = path.into();
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                fs::create_dir_all(dir)
                    .map_err(|e| OntoError::io(format!("无法创建目录 {}: {e}", dir.display())))?;
            }
        }
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                let _ = f.write_all(format!("pid={}\n", std::process::id()).as_bytes());
                let _ = f.sync_all();
                Ok(Self { path, held: true })
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(
                OntoError::store(format!("写锁已被占用: {}", path.display())).with_hint(
                    "v1 单写者：等对方提交完成；确认无其他进程在写后，删除 .onto/lock 再重试",
                ),
            ),
            Err(e) => Err(OntoError::io(format!(
                "创建写锁 {} 失败: {e}",
                path.display()
            ))),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    /// 显式释放；锁文件已被别人删掉也算释放成功。
    pub fn release(mut self) -> Result<(), OntoError> {
        self.drop_lock()
    }

    fn drop_lock(&mut self) -> Result<(), OntoError> {
        if !self.held {
            return Ok(());
        }
        self.held = false;
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(OntoError::io(format!(
                "释放写锁 {} 失败: {e}",
                self.path.display()
            ))),
        }
    }
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        let _ = self.drop_lock();
    }
}

/// 锁文件是否存在（只读探测，不建锁）。
pub fn is_locked(path: &Path) -> bool {
    path.exists()
}
