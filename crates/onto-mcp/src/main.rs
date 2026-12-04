//! `onto-mcp`：onto 的 MCP stdio 服务（02 第十三节、03 §5、AC-12）。
//!
//! ```text
//! onto-mcp [--root <dir>] [--log <path>]
//! ```
//!
//! - `--root <dir>`：读写沙箱根（默认当前目录）。所有路径相对它解析，越界报 `ONTO-SEC-001`。
//! - `--log <path>`：追加 JSONL 运行日志（N-05）。路径同样必须在沙箱内。
//! - `--version` / `--help`：打印后退化，不启动服务。
//!
//! 服务语义：
//! - stdin/stdout 只走 JSON-RPC 2.0（每行一个对象）；人类可读文本只出现在 stderr。
//! - 十二个工具：`eval` / `inspect` / `tx` / `query` / `export`（属性图面）+
//!   `owl_import` / `owl_export` / `owl_check` / `owl_profile` / `owl_render` / `owl_edit` /
//!   `owl_diff`（OWL 2 面，03 §5、02 §19.7 双入口），全部返回 03 §3.1 信封。
//! - **不做推理**（NG-01）：没有 `owl_reason` / `classify` / `consistency`。
//! - 非法输入（坏 JSON、坏参数、路径越界、模型不合法）**不崩溃、不吐栈**，返回结构化诊断。
//! - 退出码（03 §2.3）：0 = stdin EOF 正常结束；2 = 用法错误；5 = 沙箱/日志路径错误；
//!   3 = 内部错误。
//!
//! 确定性（R5）：同一串输入帧在同一 `--root` 上跑两次，stdout 逐字节相同 ——
//! 不含时间戳/随机 ID/耗时/绝对路径（耗时只进 `--log`）。

mod log;
mod owl;
mod pipeline;
mod protocol;
mod query;
mod sandbox;
mod server;
mod session;
mod sha256;
mod tools;

use std::io::{self, BufReader};
use std::process::ExitCode;

use server::Server;

const USAGE: &str = "\
用法: onto-mcp [--root <dir>] [--log <path>]

  --root <dir>   读写沙箱根（默认当前目录）；所有路径相对它解析
  --log <path>   追加 JSONL 运行日志（N-05）；路径必须在 --root 内
  --version      打印版本与模型格式版本后退出
  --help         打印本帮助后退出

传输: stdio，每行一个 JSON-RPC 2.0 对象。工具: eval / inspect / tx / query / export
";

/// 解析后的启动参数。
struct Startup {
    root: Option<String>,
    log: Option<String>,
}

enum Parsed {
    Run(Startup),
    Version,
    Help,
}

fn parse_args(argv: impl IntoIterator<Item = String>) -> Result<Parsed, String> {
    let mut startup = Startup {
        root: None,
        log: None,
    };
    let mut iter = argv.into_iter();
    while let Some(token) = iter.next() {
        if let Some(rest) = token.strip_prefix("--") {
            if rest.is_empty() {
                return Err("空的参数 `--`".to_string());
            }
            let (name, inline) = match rest.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (rest, None),
            };
            match name {
                "root" | "log" => {
                    let value = match inline {
                        Some(value) => value,
                        None => iter.next().ok_or_else(|| format!("`--{name}` 缺少值"))?,
                    };
                    if value.is_empty() {
                        return Err(format!("`--{name}` 的值不能为空"));
                    }
                    if name == "root" {
                        startup.root = Some(value);
                    } else {
                        startup.log = Some(value);
                    }
                }
                "version" => {
                    if inline.is_some() {
                        return Err("`--version` 是无值开关".to_string());
                    }
                    return Ok(Parsed::Version);
                }
                "help" => {
                    if inline.is_some() {
                        return Err("`--help` 是无值开关".to_string());
                    }
                    return Ok(Parsed::Help);
                }
                other => {
                    // 不静默接受：没实现的开关一律报用法错误（R4）。
                    return Err(format!("未知参数 `--{other}`；见 `--help`"));
                }
            }
        } else if token == "mcp" {
            // 允许 `onto-mcp mcp` 与 `onto mcp` 两种拼写落到同一个入口。
            continue;
        } else {
            return Err(format!("不支持的位置参数 `{token}`；见 `--help`"));
        }
    }
    Ok(Parsed::Run(startup))
}

fn main() -> ExitCode {
    let parsed = match parse_args(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("onto-mcp: {message}");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let startup = match parsed {
        Parsed::Version => {
            println!("onto-mcp {} (model format 0.1)", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Parsed::Help => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Parsed::Run(startup) => startup,
    };

    // `--log` 的路径先过沙箱：日志不许写到 `--root` 之外（02 §15）。
    let log_path = match &startup.log {
        None => None,
        Some(rel) => match sandbox::Sandbox::new(startup.root.as_deref())
            .and_then(|sb| sb.output(rel))
        {
            Ok(path) => Some(path),
            Err(error) => {
                // 诊断码一起打出来：越界必须能一眼看出是 ONTO-SEC-001。
                eprintln!("onto-mcp: {} --log {}", error.code, error.message);
                return ExitCode::from(5);
            }
        },
    };

    let mut server = match Server::new(startup.root.as_deref(), log_path) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("onto-mcp: {} ({})", error.message, error.code);
            let exit = match error.code.as_str() {
                "ONTO-SEC-001" | "ONTO-STORE-001" | "ONTO-LIMIT-001" => 5,
                "ONTO-INTERNAL-001" => 3,
                _ => 5,
            };
            return ExitCode::from(exit);
        }
    };

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    if let Err(error) = server.serve(BufReader::new(stdin.lock()), &mut writer) {
        // 传输层坏了（stdin/stdout 关闭）才算内部错误；单帧错误不会走到这里。
        eprintln!("onto-mcp: {}", error.message);
        return ExitCode::from(3);
    }
    if let Some(path) = server.log_path() {
        eprintln!("onto-mcp: 日志已写入 {}", path.display());
    }
    ExitCode::SUCCESS
}
