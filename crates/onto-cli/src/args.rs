//! 极简参数解析（03-接口与命令.md §2 的命令面）。
//!
//! 只做**语法**：把 `onto <command> <positional..> --flag --opt value` 拆成三堆。
//! 语义（哪些参数属于哪个命令）在各命令自己那边判，避免这里长成一个框架。
//!
//! 未实现的参数不静默接受：`--gbnf` / `--trace` / `--shapes` / `--as-of-*` 等
//! 未实现的开关一律报用法错误（退出码 2），提示里写明"未实现"，不给"看起来生效了"
//! 的错觉（R3）。
//!
//! 可重复选项（`--where` 过滤器）保留**全部**出现，见 [`Args::opt_all`]：
//! 只留最后一个等于静默丢掉前面几条过滤器。

use std::collections::{BTreeMap, BTreeSet};

/// 不需要值的开关。
pub const FLAGS: &[&str] = &["json", "strict", "quiet", "version", "help", "summary", "once"];

/// 需要值的选项。
pub const OPTIONS: &[&str] = &[
    "root", "out", "format", "id", "file", "level", "where", "limit", "view", "log",
    // 03 §1.1 全局 `--adapter <file|stub>`（05 Q-22）：取值面在 [`crate::adapter`]，
    // 这里只把它当普通有值选项收下（语义与「只接受两个值」的判定不在语法层做）。
    "adapter",
    // 03 §2.2 `owl edit`：可重复（`--add a --add b`）；`--rename <old> <new>` 走
    // [`PAIRED_OPTIONS`]（两个值），不在这里。
    "add", "remove",
    // 03 §2.2 / brief #454 `watch --emit`：输出目录、视图集（逗号分隔）、轮询间隔毫秒。
    "emit", "views", "interval",
    // brief #464 `init --template minimal|owl`：取值面在 [`crate::init::TEMPLATES`]。
    "template",
];

/// **双值**选项（一次吃掉两个 token）。
///
/// 03 §2.2 把 `owl edit` 的 `--rename` 定成 `--rename <old> <new>`（两个值）：
/// 若按单值选项解析，`<new>` 会掉进位置参数堆里，与「位置参数是源文件」冲突。
/// 这里把两个值都按出现顺序记进 [`Args::pairs`]，用 [`Args::opt_pairs`] 读回来。
pub const PAIRED_OPTIONS: &[&str] = &["rename"];

/// 文档列出但本波**未实现**的参数：显式拒绝，不静默忽略（R3）。
///
/// 不给它们开值/开关位——只要开了任何一位，就会在别的命令里被“当成生效了”。
/// `--as-of-valid` / `--as-of-tx`（03 §2.2 的时间回溯）同理：v1 没有可见集口径，
/// 显式拒绝好过静默返回“当前视图”（那会把未实现伪装成结论）。
pub const UNIMPLEMENTED_OPTIONS: &[&str] = &[
    "gbnf",
    "trace",
    "shapes",
    "unit",
    "as-of-valid",
    "as-of-tx",
];

/// 解析结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// 第一个非选项参数，如 `eval` / `validate` / `tx` / `export`。
    pub command: Option<String>,
    /// 其余非选项参数，按出现顺序。
    pub positionals: Vec<String>,
    /// 无值开关。
    pub flags: BTreeSet<String>,
    /// 有值选项（同名后者覆盖前者）。
    pub options: BTreeMap<String, String>,
    /// 有值选项的**全部**出现，按命令行顺序（可重复选项用）。
    pub pairs: Vec<(String, String)>,
}

impl Args {
    pub fn has(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    pub fn opt(&self, name: &str) -> Option<&str> {
        self.options.get(name).map(String::as_str)
    }

    /// 某个选项的全部取值，按出现顺序（`--where` 这类可重复选项用）。
    pub fn opt_all(&self, name: &str) -> Vec<&str> {
        self.pairs
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    /// 双值选项（[`PAIRED_OPTIONS`]）的全部出现，每对 `(第一个值, 第二个值)`。
    ///
    /// `--rename <old> <new> --rename <old2> <new2>` ⇒ `[(old, new), (old2, new2)]`。
    pub fn opt_pairs(&self, name: &str) -> Vec<(&str, &str)> {
        let values: Vec<&str> = self
            .pairs
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .collect();
        values
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| (pair[0], pair[1]))
            .collect()
    }
}

/// 解析命令行（不含 argv[0]）。
///
/// `Err` 是**用法错误**的消息，调用方负责打印并以退出码 2 结束。
pub fn parse<I: IntoIterator<Item = String>>(argv: I) -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = argv.into_iter();
    while let Some(token) = it.next() {
        if let Some(rest) = token.strip_prefix("--") {
            if rest.is_empty() {
                return Err("空的参数 `--`：v1 不支持位置分隔符".to_string());
            }
            let (name, inline) = match rest.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (rest, None),
            };
            if FLAGS.contains(&name) {
                if inline.is_some() {
                    return Err(format!("`--{name}` 是无值开关，不接受 `=value`"));
                }
                args.flags.insert(name.to_string());
            } else if PAIRED_OPTIONS.contains(&name) {
                if inline.is_some() {
                    return Err(format!(
                        "`--{name}` 需要两个值：`--{name} <old> <new>`，不接受 `=` 形式"
                    ));
                }
                let first = it
                    .next()
                    .ok_or_else(|| format!("`--{name}` 需要两个值：`--{name} <old> <new>`"))?;
                let second = it
                    .next()
                    .ok_or_else(|| format!("`--{name}` 需要两个值：`--{name} <old> <new>`"))?;
                args.options.insert(name.to_string(), first.clone());
                args.pairs.push((name.to_string(), first));
                args.pairs.push((name.to_string(), second));
            } else if OPTIONS.contains(&name) {
                let value = match inline {
                    Some(v) => v,
                    None => it
                        .next()
                        .ok_or_else(|| format!("`--{name}` 缺少值"))?,
                };
                args.options.insert(name.to_string(), value.clone());
                args.pairs.push((name.to_string(), value));
            } else if UNIMPLEMENTED_OPTIONS.contains(&name) {
                return Err(format!(
                    "未知参数 `--{name}`：03 §1.1/§2.2 列出但本波未实现，用已实现的能力或等后续波次"
                ));
            } else {
                return Err(format!(
                    "未知参数 `--{name}`：已实现的命令面只有 {}",
                    implemented_summary()
                ));
            }
        } else if args.command.is_none() {
            args.command = Some(token);
        } else {
            args.positionals.push(token);
        }
    }
    Ok(args)
}

/// 已实现的能力小结，用于用法错误提示（不假装更多）。
pub fn implemented_summary() -> &'static str {
    "eval / validate / lint / query / diff / merge / mcp / spec / init / \
     owl import|export|check|profile|render|edit|diff / \
     tx begin|write|commit|rollback / \
     export --format jsonld|shacl|jsonschema|sql|mermaid|svg|turtle|ntriples / render --view ... / \
     watch --emit ... \
     （--json --root --strict --quiet --level --out --id --file --format --where --limit --view --log --summary --add --remove --rename --adapter --emit --views --interval --once --template）"
}
