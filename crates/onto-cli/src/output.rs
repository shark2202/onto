//! 输出：`--json` 走 03-接口与命令.md §3.1 信封，人读输出刻意简化（文档允许）。
//!
//! **显示级别**（03 §2.3）：默认只显示 `error`；`warning` / `info` 需显式 `--level`。
//! 过滤只改**显示**，不改退出码 —— 退出码在 [`crate::finish`] 里按未过滤的诊断算，
//! 而 error 永远不会被这个过滤器拿掉，两者因此不会相互影响。
//!
//! 确定性（R4）：JSON 用 `Envelope::to_json_string`（`serde_json::Map` 键序固定），
//! 人读输出只按诊断顺序与数据键序（BTreeMap 序）打印，不写时间戳、不写绝对路径。

use serde_json::Value;

use onto_core::api::{Diagnostic, Envelope, Severity};

use crate::args::Args;

/// 输出通道。
#[derive(Clone, Debug)]
pub struct Out {
    json: bool,
    quiet: bool,
    /// 显示级别下限（右侧是最高级别）：默认 [`Severity::Error`]。
    level: Severity,
}

impl Out {
    pub fn from(args: &Args, level: Severity) -> Self {
        Self {
            json: args.has("json"),
            quiet: args.has("quiet"),
            level,
        }
    }

    /// 同一通道，但强制 JSON 信封。`query --format json` 与 `--json` 必须等价，
    /// 否则同一份数据会有两种 stdout 形态（03 §3.1 只定义了单对象信封）。
    pub fn as_json(&self) -> Self {
        Self {
            json: true,
            ..self.clone()
        }
    }

    /// 只保留不低于 `level` 的诊断（保住原有顺序）。
    fn visible<'a>(&self, diagnostics: &'a [Diagnostic]) -> Vec<&'a Diagnostic> {
        diagnostics
            .iter()
            .filter(|d| rank(d.severity) >= rank(self.level))
            .collect()
    }

    /// 行式输出（`--format table|jsonl`）：诊断走 **stderr**，stdout 只留数据行，
    /// 这样下游可以只管道解析 stdout（03 §1.2「诊断不写进 stdout 的自由文本」）。
    /// 退出码仍按 03 §2.3 由**未过滤**的诊断决定，与显示级别无关。
    pub fn diagnostics_to_stderr(&self, diagnostics: &[Diagnostic]) {
        for diagnostic in self.visible(diagnostics) {
            let mut line = format!(
                "{} {}: {}",
                diagnostic.severity.as_str(),
                diagnostic.code,
                diagnostic.message
            );
            if let Some(span) = &diagnostic.span {
                line.push_str(&format!(" ({span})"));
            }
            if let Some(subject) = &diagnostic.subject {
                line.push_str(&format!(" [{subject}]"));
            }
            eprintln!("{line}");
            if let Some(hint) = &diagnostic.hint {
                eprintln!("  hint: {hint}");
            }
        }
    }

    /// 输出一个信封；`--json` 时**只**输出一个 JSON 对象（单行 + 换行）。
    pub fn emit(&self, envelope: &Envelope) {
        let visible = self.visible(&envelope.diagnostics);
        if self.json {
            // 信封重建成过滤后的形态：`ok` 只由“有没有 error”决定，error 不被过滤 ⇒ 同值。
            let filtered = Envelope::new(envelope.data.clone(), visible.into_iter().cloned().collect());
            println!("{}", filtered.to_json_string());
            return;
        }
        let has_error = visible.iter().any(|d| d.is_error());
        if self.quiet && !has_error {
            return;
        }
        for diagnostic in &visible {
            let mut line = format!(
                "{} {}: {}",
                diagnostic.severity.as_str(),
                diagnostic.code,
                diagnostic.message
            );
            if let Some(span) = &diagnostic.span {
                line.push_str(&format!(" ({span})"));
            }
            if let Some(subject) = &diagnostic.subject {
                line.push_str(&format!(" [{subject}]"));
            }
            println!("{line}");
            if let Some(hint) = &diagnostic.hint {
                println!("  hint: {hint}");
            }
        }
        if let Some(data) = &envelope.data {
            match data {
                Value::Object(map) => {
                    for (key, value) in map {
                        println!("{key}: {value}");
                    }
                }
                other => println!("{other}"),
            }
        }
        if !envelope.diagnostics.iter().any(Diagnostic::is_error) && envelope.data.is_none() {
            println!("ok");
        }
    }
}

/// 级别高低（越大越严重）。
fn rank(severity: Severity) -> u8 {
    match severity {
        Severity::Error => 2,
        Severity::Warning => 1,
        Severity::Info => 0,
    }
}
