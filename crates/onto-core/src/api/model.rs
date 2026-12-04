//! 内核对外的最小只读视图。

use super::error::OntoError;

/// 内核对外暴露的**只读**模型视图。
///
/// 用途：导出器（[`Exporter`](super::Exporter)）、渲染器（[`Renderer`](super::Renderer)）
/// 和快照存储（[`Storage`](super::Storage)）只通过这个视图读模型，拿不到任何可变句柄，
/// 因此适配器无法绕过内核改数据（02-设计.md §2「适配器通过接口注册，不修改内核」）。
///
/// 约定：实现必须是只读的；`ModelView` 不暴露写操作。
///
/// # 规范字节（05 Q-11 裁决）
///
/// W0 冻结时本 trait 是空 trait，导致 `Storage::save(&dyn ModelView)` 取不到规范字节
/// （trait object 无法向下转型）。Q-11 的裁决是：**模型侧**提供规范字节，**存储侧**
/// 只做字节级原子存取。见 [`ModelView::to_canonical_bytes`] 与 [`Storage`](super::Storage)。
///
/// 本 trait 仍然 object-safe（`dyn ModelView` 可用），但 v1 的 `Exporter` / `Renderer`
/// 按 Q-11 裁决接收具体类型 `&Graph`，不做 `dyn` 多态。
pub trait ModelView {
    /// 产出模型的**规范字节**（02-设计.md §6.1 `snapshot.json`：派生结果，可哈希、可重建）。
    ///
    /// 契约：
    /// - **确定性**（R-02、R4）：同一模型任意两次调用必然产出同一串字节；实现不得写入
    ///   时间戳、随机 ID、绝对路径，也不得依赖 `HashMap` 迭代序（容器一律 `BTreeMap` / `Vec`）。
    /// - **无损**：模型里的每个字段都必须出现在字节里。无法表达的结构**不许静默丢**，
    ///   必须返回 [`OntoError`]（03 §5.6：不把裸异常/`panic` 抛给入口层）。
    /// - 失败一律是 [`OntoError`]（`ONTO-STORE-001` / `ONTO-INTERNAL-001`），不 panic。
    /// - 字节形态由实现自己规定（[`Storage`](super::Storage) 只管原子落盘，不解释字节）；
    ///   v1 唯一约定是顶层形态与 `store::snapshot` 的快照文档一致，使字节可直接落盘。
    fn to_canonical_bytes(&self) -> Result<Vec<u8>, OntoError>;
}
