//! 渲染器适配器接口与视图枚举。

use std::fmt;
use std::str::FromStr;

use super::error::OntoError;
use crate::graph::Graph;

/// `onto render --view` 的五个取值（03-接口与命令.md §2.2、02-设计.md §11.2）。
///
/// 渲染必须确定性（02 §11.1）：同一模型两次渲染的字节完全一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum View {
    /// 类型、属性、关系、约束 —— 本体结构评审。
    Schema,
    /// 指定类型或路径的实例子图 —— 数据核对。
    Instance,
    /// 断言 → 证据 → 来源 —— 追溯与审计。
    Evidence,
    /// 状态与迁移 —— 行为建模。
    State,
    /// 变更对象及其影响范围 —— 影响分析。
    Impact,
}

impl View {
    /// CLI/JSON 中的小写取值。
    pub fn as_str(self) -> &'static str {
        match self {
            View::Schema => "schema",
            View::Instance => "instance",
            View::Evidence => "evidence",
            View::State => "state",
            View::Impact => "impact",
        }
    }

    /// 解析 `--view` 的取值；未知值返回 `None`（由入口层报用法错误，退出码 2）。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "schema" => Some(View::Schema),
            "instance" => Some(View::Instance),
            "evidence" => Some(View::Evidence),
            "state" => Some(View::State),
            "impact" => Some(View::Impact),
            _ => None,
        }
    }
}

impl fmt::Display for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for View {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        View::parse(s).ok_or("view 只能是 schema、instance、evidence、state 或 impact")
    }
}

/// 渲染适配器（02-设计.md §11；输出 SVG / Mermaid）。
///
/// 约定：
/// - **收具体类型**（05 Q-11 裁决 3）：v1 直接接收 [`Graph`]，不做 `dyn` 多态——
///   理由与 [`Exporter`](super::Exporter) 相同（空 trait 读不到东西，复制一份只读 API
///   只会让两处签名长期不同步）。
/// - 同一输入两次输出字节一致；不使用随机初始位置、自增 ID 或时间戳。
/// - 单图默认上限 2000 节点 / 5000 边，超限返回 `ONTO-LIMIT-001`（02 §11.3）。
pub trait Renderer {
    /// 把 `graph` 的 `view` 视图渲染到 `out`。
    ///
    /// 渲染结果必须只由 `graph` 与 `view` 决定（确定性，02 §11.1）；模型无法在
    /// 该视图下表达时返回 `ONTO-EXPORT-001` 或 `ONTO-LIMIT-001`，**不得静默丢节点/边**。
    fn render(
        &self,
        graph: &Graph,
        view: View,
        out: &mut dyn std::io::Write,
    ) -> Result<(), OntoError>;
}
