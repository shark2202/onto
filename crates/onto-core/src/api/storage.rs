//! 快照存储适配器接口。

use super::error::OntoError;

/// 快照读写适配器（02-设计.md §6.1 存储形态、§6.2 原子写入）。
///
/// 内核只认这个 trait，不认识具体载体（文件、内存、未来的数据库）。
///
/// # 字节级接缝（05 Q-11 裁决）
///
/// W0 冻结的 `load(&self) -> Box<dyn ModelView>` / `save(&self, &dyn ModelView)` 取不到
/// 规范字节（trait object 无法向下转型，见 `store::file` 的实测）。Q-11 裁决改为
/// **字节级**：字节由 [`ModelView::to_canonical_bytes`](super::ModelView::to_canonical_bytes)
/// 产出，存储侧不再接触模型对象，只做原子存取。
///
/// 由此产生的分工：
/// - 规范字节的**内容与确定性**由模型侧负责；
/// - 写入的**原子性与并发**由存储实现负责（本层不提供实现）。
///
/// 实现语义要求（由实现者负责）：
/// - [`Storage::save_bytes`] **必须是原子的**：写同目录临时文件 → `fsync` → `rename` 覆盖；
///   任一步失败都不改变现有快照，也不留下半份快照。
/// - v1 单写者：写操作串行，锁被占用返回 `ONTO-STORE-001`，**不得静默覆盖**。
/// - 失败一律返回 [`OntoError`]（`ONTO-STORE-001` / `ONTO-IO-001` / `ONTO-SEC-001`），
///   不 panic、不把裸 `io::Error` 抛给入口层。
pub trait Storage {
    /// 读取规范快照的原始字节。
    ///
    /// 快照不存在或损坏时返回 `ONTO-STORE-001` / `ONTO-IO-001`，**不返回空字节**——
    /// 「没有快照」与「快照是空模型」必须可区分（02 §5.3 闭世界语义）。
    ///
    /// 字节的解释权在模型侧：本层只保证交出的就是落盘时的字节，一个比特都不改写。
    fn load_bytes(&self) -> Result<Vec<u8>, OntoError>;

    /// 原子写入规范快照字节（临时文件 + `fsync` + `rename`），成功即落盘完成。
    ///
    /// 实现应在写盘前先判定字节自洽（例如能否被自己的回读路径解析），
    /// 宁可拒写，也不落一份自己都读不回来的快照。字节不合法返回 `ONTO-STORE-001`。
    fn save_bytes(&self, bytes: &[u8]) -> Result<(), OntoError>;
}
