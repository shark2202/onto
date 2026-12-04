//! version —— 双时态与变更集合（02-设计.md §3.4、§7.1）。
//!
//! 本模块在 W1 只做**数据承载**：两套时间字段 + `Changeset` 占位。
//! `diff` / `merge`（§7.2、§7.3）不在本 brief 范围内。
//!
//! 确定性约定（R-02）：不读系统时钟、不生成随机 ID —— 时间戳由调用方以
//! 归一化后的 UTC 文本传入，同输入同输出。

/// 双时态（02 §3.4）。
///
/// - `valid_from` / `valid_to`：业务时间，事实在现实世界中何时成立。
/// - `tx_from` / `tx_to`：系统时间，记录何时被写入或替换。
///
/// 删除采用关闭 `tx_to`，不物理删除历史（§3.4）。
/// 四个字段都是可选的：缺省即「未声明」，不自动推断（§5.3 闭世界语义）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bitemporal {
    /// 业务时间起点（含）。
    pub valid_from: Option<String>,
    /// 业务时间终点（不含）；`None` 表示仍在生效。
    pub valid_to: Option<String>,
    /// 系统时间起点（含）。
    pub tx_from: Option<String>,
    /// 系统时间终点（不含）；`None` 表示当前版本。
    pub tx_to: Option<String>,
}

impl Bitemporal {
    /// 全未声明的双时态。
    pub fn new() -> Self {
        Self::default()
    }

    /// 只声明业务区间。
    pub fn with_valid(
        mut self,
        valid_from: Option<String>,
        valid_to: Option<String>,
    ) -> Self {
        self.valid_from = valid_from;
        self.valid_to = valid_to;
        self
    }

    /// 只声明系统时间起点。
    pub fn with_tx_from(mut self, tx_from: impl Into<String>) -> Self {
        self.tx_from = Some(tx_from.into());
        self
    }

    /// 该记录是否为当前系统版本（未被闭环）。
    pub fn is_tx_open(&self) -> bool {
        self.tx_to.is_none()
    }

    /// 该事实是否已关闭业务有效期。
    pub fn is_valid_closed(&self) -> bool {
        self.valid_to.is_some()
    }

    /// 关闭系统时间（逻辑删除）；`at` 为归一化 UTC 文本。
    pub fn close_tx(&mut self, at: impl Into<String>) {
        self.tx_to = Some(at.into());
    }
}

/// 一次提交的变更集合（02 §3.1 `ChangeSet`）。
///
/// `operations` 在 W1 是**不透明占位**：变更操作的具体结构由 tx 模块（R-09）
/// 定义，本模块只保证字段与顺序稳定，不预设操作语义。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changeset {
    /// 变更集合标识。
    pub id: String,
    /// 父版本；初始提交为 `None`（版本链线性，§7.1）。
    pub parent: Option<String>,
    /// 操作列表，按提交顺序保存。
    pub operations: Vec<String>,
    /// 提交者。
    pub author: String,
    /// 提交时间（调用方传入的 UTC 文本）。
    pub created_at: String,
    /// 提交说明。
    pub message: String,
}

impl Changeset {
    /// 构造一条变更集合。
    pub fn new(
        id: impl Into<String>,
        author: impl Into<String>,
        created_at: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            parent: None,
            operations: Vec::new(),
            author: author.into(),
            created_at: created_at.into(),
            message: message.into(),
        }
    }

    /// 指定父版本。
    pub fn with_parent(mut self, parent: impl Into<String>) -> Self {
        self.parent = Some(parent.into());
        self
    }

    /// 追加一个操作占位。
    pub fn push_operation(mut self, operation: impl Into<String>) -> Self {
        self.operations.push(operation.into());
        self
    }
}
