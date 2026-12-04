//! 快照存储适配器接口。

use super::error::OntoError;
use super::model::ModelView;

/// 快照读写适配器（02-设计.md §6.1 存储形态、§6.2 原子写入）。
///
/// 内核只认这个 trait，不认识具体载体（文件、内存、未来的数据库）。
///
/// 实现语义要求（由实现者负责，本层不提供实现）：
/// - [`Storage::save`] **必须是原子的**：写同目录临时文件 → `fsync` → `rename` 覆盖；
///   任一步失败都不改变现有快照。
/// - v1 单写者：写操作串行，锁被占用返回 `ONTO-STORE-001`，**不得静默覆盖**。
/// - 失败一律返回 [`OntoError`]（`ONTO-STORE-001` / `ONTO-IO-001` / `ONTO-SEC-001`），
///   不 panic、不把裸 `io::Error` 抛给入口层。
pub trait Storage {
    /// 读取规范快照，返回只读视图。
    ///
    /// 快照不存在或损坏时返回 `ONTO-STORE-001` / `ONTO-IO-001`，不返回空模型。
    fn load(&self) -> Result<Box<dyn ModelView>, OntoError>;

    /// 原子写入快照（临时文件 + `fsync` + `rename`），成功即落盘完成。
    fn save(&self, model: &dyn ModelView) -> Result<(), OntoError>;
}
