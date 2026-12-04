//! 输出：`--json` 走 03-接口与命令.md §3.1 信封，人读输出刻意简化（文档允许）。
//!
//! 确定性（R4）：JSON 用 `Envelope::to_json_string`（`serde_json::Map` 键序固定），
//! 人读输出只按诊断顺序与数据键序（BTreeMap 序）打印，不写时间戳、不写绝对路径。

use serde_json::Value;

use onto_core::api::{Diagnostic, Envelope};

use crate::args::Args;

/// 输出通道。
pub struct Out {
    json: bool,
    quiet: bool,
}

impl Out {
    pub fn from(args: &Args) -> Self {
        Self {
            json: args.has("json"),
            quiet: args.has("quiet"),
        }
    }

    /// 输出一个信封；`--json` 时**只**输出一个 JSON 对象（单行 + 换行）。
    pub fn emit(&self, envelope: &Envelope) {
        if self.json {
            println!("{}", envelope.to_json_string());
            return;
        }
        let has_error = envelope.diagnostics.iter().any(Diagnostic::is_error);
        if self.quiet && !has_error {
            return;
        }
        for diagnostic in &envelope.diagnostics {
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
        if !has_error && envelope.data.is_none() {
            println!("ok");
        }
    }
}
