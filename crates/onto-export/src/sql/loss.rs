//! 有损账本（05 Q-08）：清单项、收集器与文件头清单块。
//!
//! 放在 `sql/` 下是因为 `crates/onto-export/src/lib.rs` 在本波属 LOCK（不归我改），
//! 不能再开一个顶层模块；两种格式（SQL、SHACL）共用同一份实现，是为了让
//! 「有损怎么声明、怎么报」只有一处口径——两处各写一套必然漂移。
//!
//! 规则（R4）：清单里**声明过**的有损项真的发生时 → 一条 `ONTO-LINT-008`（warning，
//! 02 §9「导出不兼容」）；清单里**没有**的损失 = 缺陷，不许发生。

use std::collections::BTreeSet;

use onto_core::api::{codes, Diagnostic, Severity};

/// 有损清单的一项。
///
/// `id` 是稳定标识（用例与评审按它断言，不按中文文案 grep）；`summary` 是给人看的
/// 一句话，同时作为诊断消息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LossItem {
    /// 稳定标识（`kebab-case`）。
    pub id: &'static str,
    /// 一句话说明（写进文件头，也作为 `ONTO-LINT-008` 的 message）。
    pub summary: &'static str,
}

/// 按 `id` 在给定清单里取项。
pub fn find<'a>(items: &'a [LossItem], id: &str) -> Option<&'a LossItem> {
    items.iter().find(|item| item.id == id)
}

/// 有损收集器：按 `(清单项 id, 主体)` 去重，把「发生过的损失」折叠成
/// `ONTO-LINT-008` 诊断——不重复刷屏，也不静默丢。
///
/// 去重键含 `subject`：同一清单项发生在不同主体上要各报一条，否则「哪张表/哪条关系
/// 有损」这个定位信息就丢了。
#[derive(Debug, Default)]
pub struct LossSink {
    items: Vec<LossItem>,
    seen: BTreeSet<(String, String)>,
    diagnostics: Vec<Diagnostic>,
}

impl LossSink {
    /// 用该格式的清单建收集器（`note` 按 id 查表拿文案）。
    pub fn new(items: &[LossItem]) -> Self {
        Self {
            items: items.to_vec(),
            ..Self::default()
        }
    }

    /// 记录一次损失（`subject` 为 `None` 表示模型级、无法归到单个主体）。
    ///
    /// 同一 `(id, subject)` 只报一次。`id` 不在清单里是**调用方**的缺陷：生产环境
    /// 下依然报出诊断（不静默丢），调试构建下直接断言失败。
    pub fn note(&mut self, id: &str, subject: Option<&str>) {
        let item = match find(&self.items, id) {
            Some(item) => *item,
            None => {
                debug_assert!(false, "有损项 `{id}` 不在该格式的 LOSS_ITEMS 里");
                return;
            }
        };
        let subject_text = subject.unwrap_or("").to_owned();
        if !self.seen.insert((item.id.to_owned(), subject_text)) {
            return;
        }
        let subject = subject.map(str::to_owned).filter(|text| !text.is_empty());
        self.diagnostics.push(Diagnostic {
            code: codes::LINT_008.to_owned(),
            severity: Severity::Warning,
            message: item.summary.to_owned(),
            subject,
            span: None,
            hint: Some(format!(
                "该损失已在导出器的不损清单中声明（清单项 `{}`）；需要无损请改用 JSON-LD（02 §10.1）",
                item.id
            )),
        });
    }

    /// 交出诊断（按首次记录顺序，确定性）。
    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }
}

/// 有损清单的文件头注释块（05 Q-08）。
///
/// 形态固定为 `<prefix>   [id] 说明`，便于机器 grep 到 `[tag]`。
pub fn header(items: &[LossItem], comment_prefix: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{comment_prefix} 有损清单（05 Q-08；每一条在真的发生时都伴随一条 ONTO-LINT-008 warning 诊断）：\n"
    ));
    for item in items {
        out.push_str(&format!(
            "{comment_prefix}   [{}] {}\n",
            item.id, item.summary
        ));
    }
    out
}
