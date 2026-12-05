//! `onto init [<dir>] [--template minimal|owl]`：生成一个**当场能通过校验**的项目骨架
//! （brief #464）。
//!
//! 人类友好缺口：新手打开仓库先读五份规范，才知道从哪个文件开始。`init` 是"五分钟上手"
//! 的第一步，所以它的判据不是"写了几个文件"，而是**写完之后立刻能跑绿**：
//!
//! 1. **模板是常量字符串**：没有时间戳、没有随机 ID、没有绝对路径、没有机器名 ——
//!    两次 init 到不同目录的产物**逐字节相同**（R4）。也因此模板可以被 diff、被评审。
//! 2. **不覆盖**：目标目录存在且非空 ⇒ 用法错误（退出码 2）并且**一个字节都不写**。
//!    判据在"创建目录/打开文件"之前完成，所以拒绝是**零副作用**的（不是"写了再回滚"）。
//! 3. **生成即刻自检**：写完**从磁盘读回**字节，跑一遍 `validate` 的同一条管线
//!    （`pipeline::check_source`）；`owl` 模板另跑一遍 `owl check` 的结构校验。
//!    失败 ⇒ **删掉刚生成的文件**（含为它新建的目录）并报错：**不留半成品**。
//!    为什么是读回来校验而不是校验常量：常量本身有单元测试，读回来才能证明
//!    "落在盘上的字节"通过了校验（编码/BOM/换行都不会偷换）。
//! 4. **零参数可跑**：`onto init` 直接在 `--root`（默认当前目录）里生成 `model.onto`。
//!
//! 入口层不新造诊断码（R2）：自检失败时交回的就是 validate / owl check 本身产生的
//! 那组 `ONTO-*` 诊断，退出码取 03 §2.3 的"内部错误"（3）——模板是二进制里的常量，
//! 它没通过自己的校验是 onto 的缺陷，不是用户的模型有问题。

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use onto_core::api::{Diagnostic, OntoError};

use crate::args::Args;
use crate::output::Out;
use crate::pipeline;
use crate::sandbox::Sandbox;
use crate::usage;

/// `--template` 的取值（顺序即提示串顺序）。
pub const TEMPLATES: [&str; 2] = ["minimal", "owl"];

/// `minimal` 模板的模型：3 个类型 + 1 条关系 + 1 条 `require` 约束。
///
/// 三个类型都有 `@key` 与 `name`（`name` 让 `lint` 的 LINT-002 不报"没有人类可读标签"），
/// 三个实体各一条，于是**每条关系都有实例**：生成的样本立刻能被 `query` / `render`
/// 用起来，而不是一个空模型（空模型也"通过校验"，但学不到任何东西）。
pub const MINIMAL_MODEL: &str = "\
// onto 起步模型（由 `onto init` 生成，模板 minimal）
//
// 3 个类型 + 1 条关系 + 1 条 require 约束 + 3 个实体。
// 改完立刻自检：`onto validate model.onto`
namespace demo

type Station {
  code: string! @key
  name: string!
}

type Device {
  sn: string! @key
  name: string!
  station: Station!
}

type Alarm {
  id: string! @key
  name: string!
  device: Device!
}

relation located_at: Device -> Station { src: 1..1, dst: 0..* }

constraint station_required on Device { require station }

entity ST1: Station { code = \"ST-001\" name = \"一号站\" }
entity INV1: Device { sn = \"INV-001\" name = \"一号逆变器\" station = ST1 }
entity AL1: Alarm { id = \"AL-001\" name = \"过温告警\" device = INV1 }
";

/// `minimal` 模板的 README：下一步三条命令（每条都在生成的项目里实测可跑）。
pub const MINIMAL_README: &str = "\
# 我的第一个 onto 项目

`model.onto` 是**唯一必需的文件**（纯文本，进 git）。它现在有：

- 3 个类型：`Station` / `Device` / `Alarm`
- 1 条关系：`located_at`（`Device -> Station`）
- 1 条约束：`station_required`（`Device` 必须有 `station`）
- 3 个实体：`ST1` / `INV1` / `AL1`

## 下一步三条命令

```sh
onto validate model.onto                              # 1. 校验：有 error 级诊断则退出码 1
onto render --view schema model.onto --out schema.svg # 2. 出图（五个视图：schema/instance/evidence/state/impact）
onto query 'Station -> Device' model.onto             # 3. 查数据：类型 -> 类型，出表格
```

改完模型可以一直重跑第 1 条；想看实时图就跑
`onto watch --emit .onto/views --once model.onto`（一次生成五个 SVG + `manifest.json`，
去掉 `--once` 就是轮询重渲染，模型没变时一个字节都不写）。

## 目录约定

- `model.onto` —— 模型正文，手写或由别的工具生成
- `.onto/` —— onto 自己的运行状态（快照 `snapshot.json`、事务日志），**可以删**
- 找不到某个诊断码？`onto spec --json` 列出全部码表
";

/// `owl` 模板额外生成的本体：2 个类 + 1 个 ObjectProperty + 1 条 SubClassOf。
///
/// 声明写全（`Declaration(...)`）：`onto owl check` 的闭世界判定要求"用到的 IRI
/// 必须有声明"，模板自己就该是这条规则的样板。
pub const OWL_ONTOLOGY: &str = "\
Prefix(:=<http://example.org/demo#>)
Prefix(owl:=<http://www.w3.org/2002/07/owl#>)
Prefix(rdf:=<http://www.w3.org/1999/02/22-rdf-syntax-ns#>)
Prefix(rdfs:=<http://www.w3.org/2000/01/rdf-schema#>)
Prefix(xsd:=<http://www.w3.org/2001/XMLSchema#>)

Ontology(<http://example.org/demo>

Declaration(Class(:Equipment))
Declaration(Class(:Inverter))
Declaration(ObjectProperty(:locatedAt))

SubClassOf(:Inverter :Equipment)
ObjectPropertyDomain(:locatedAt :Equipment)
ObjectPropertyRange(:locatedAt :Equipment)
)
";

/// `owl` 模板的 README：三条命令都走 `onto owl *`。
pub const OWL_README: &str = "\
# 我的第一个 onto 项目（含 OWL 2 本体）

生成了两份模型，二者**互不引用**，各自独立可用：

- `model.onto` —— onto 原生 DSL（类型 / 关系 / 约束 / 实体），人读友好
- `ontology.ofn` —— OWL 2 Functional Syntax：2 个类（`Equipment` / `Inverter`）、
  1 个对象属性（`locatedAt`）、1 条 `SubClassOf`（`Inverter ⊑ Equipment`）

## 下一步三条命令

```sh
onto validate model.onto                                       # 1. 校验原生模型
onto owl check ontology.ofn                                    # 2. OWL 结构校验（闭世界：用到的 IRI 必须有声明）
onto owl export ontology.ofn --format turtle --out ontology.ttl # 3. 转成 Turtle 交给别的工具
```

其它常用：`onto owl profile ontology.ofn`（EL/QL/RL/DL 语法片段判定，**不做推理**）、
`onto owl render ontology.ofn --view class-hierarchy --out classes.svg`、
`onto owl edit ontology.ofn --add 'Declaration(Class(:Site))' --out ontology2.ofn`。
推理请导出后交给 ELK/HermiT（NG-01：onto 不做推理）。

## 目录约定

- `model.onto` —— 原生模型正文；`.onto/` —— onto 的运行状态（快照/事务日志），可以删
- 找不到某个诊断码？`onto spec --json` 列出全部码表
";

/// 一次生成要落的文件（名字 + 内容），顺序即报告顺序。
fn template_files(name: &str) -> &'static [(&'static str, &'static str)] {
    if name == "owl" {
        &[
            ("model.onto", MINIMAL_MODEL),
            ("ontology.ofn", OWL_ONTOLOGY),
            ("README.md", OWL_README),
        ]
    } else {
        &[("model.onto", MINIMAL_MODEL), ("README.md", MINIMAL_README)]
    }
}

/// `onto init [<dir>] [--template minimal|owl]`。
pub fn cmd_init(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    // --template：未知值报用法错误并列出可用值，不静默退回默认（打错一个字母
    // 就得到另一份项目，是"看起来生效了"的典型形态）。
    let template = args.opt("template").unwrap_or("minimal");
    if !TEMPLATES.contains(&template) {
        return usage(&format!(
            "--template 只接受 {}（默认 `minimal`）：收到 `{template}`",
            TEMPLATES.join(" | ")
        ));
    }
    // 位置参数：0 个 = `--root` 本身（零参数可跑）；1 个 = 相对 `--root` 的子目录。
    if args.positionals.len() > 1 {
        return usage(&format!(
            "init 最多接受一个目录，收到 {} 个：{}",
            args.positionals.len(),
            args.positionals.join(" ")
        ));
    }
    let target = match target_dir(args, sb) {
        Ok(path) => path,
        // 越界：ONTO-SEC-001 / 退出码 5，且在创建任何目录之前失败。
        Err(error) => return crate::fail(out, error),
    };
    let shown_dir = if target == sb.root() {
        ".".to_string()
    } else {
        sb.display(&target)
    };

    // 拒绝面：存在但不是目录 / 存在且非空。**都在创建任何东西之前**判定，
    // 所以"拒绝"是零副作用，而不是"写了再回滚"。
    if target.exists() {
        if !target.is_dir() {
            return usage(&format!("目标 `{shown_dir}` 已存在且不是目录：onto init 只写目录"));
        }
        let entries = match fs::read_dir(&target) {
            Ok(entries) => entries,
            Err(e) => return crate::fail(out, OntoError::io(format!("读目录失败: {e}"))),
        };
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => return crate::fail(out, OntoError::io(format!("读目录项失败: {e}"))),
            };
            names.push(entry.file_name().to_string_lossy().replace('\\', "/"));
        }
        if !names.is_empty() {
            // 排序只为让**报错文案**也确定（read_dir 的顺序取决于文件系统，R4）。
            names.sort();
            return usage(&format!(
                "目标目录 `{shown_dir}` 非空（{} 项，如 `{}`）：onto init 不覆盖已有项目；换一个空目录或先清空",
                names.len(),
                names[0]
            ));
        }
    }

    // 记录副作用，供自检失败时整体撤销。
    let mut created_dir: Option<PathBuf> = None;
    if !target.exists() {
        if let Err(e) = fs::create_dir_all(&target) {
            return crate::fail(out, OntoError::io(format!("创建目录 `{shown_dir}` 失败: {e}")));
        }
        created_dir = Some(target.clone());
    }

    let files = template_files(template);
    let mut written: Vec<PathBuf> = Vec::new();
    for (name, text) in files {
        let path = target.join(name);
        // 原子写：复用 store 的 tmp+rename，半截文件不会出现在别人眼里。
        if let Err(e) = onto_core::store::atomic_write(&path, text.as_bytes()) {
            rollback(&written, created_dir.as_deref(), sb.root());
            return crate::fail(
                out,
                OntoError::io(format!("写 `{}` 失败: {e}", join(&shown_dir, name))),
            );
        }
        written.push(path);
    }

    // 生成即刻自检：**读回磁盘上的字节**再校验（证明落盘的这份通过了校验）。
    let checks = match self_check(&target, files, &shown_dir) {
        Ok(report) => report,
        Err(diagnostics) => {
            // 不留半成品：删掉刚生成的文件，再把为它建的目录删掉。
            rollback(&written, created_dir.as_deref(), sb.root());
            eprintln!(
                "onto: init 自检失败：已删除刚生成的 {} 个文件（不留半成品）",
                written.len()
            );
            // 诊断就是 validate / owl check 自己产出的那组（不新造码），退出码按 03 §2.3
            // 的"内部错误"（3）——模板是常量，它没通过自己的校验是 onto 的缺陷。
            return crate::finish_with(out, None, diagnostics, Some(3));
        }
    };

    let names: Vec<String> = files.iter().map(|(name, _)| (*name).to_string()).collect();
    crate::finish(
        out,
        Some(json!({
            "dir": shown_dir,
            "template": template,
            "files": names,
            "checks": checks,
        })),
        Vec::new(),
    )
}

/// 目标目录：无位置参数（或 `.`）⇒ `--root` 本身；否则按沙箱解析子目录。
fn target_dir(args: &Args, sb: &Sandbox) -> Result<PathBuf, OntoError> {
    let rel = match args.positionals.first() {
        None => return Ok(sb.root().to_path_buf()),
        Some(rel) => rel.as_str(),
    };
    if rel.is_empty() || rel == "." || rel == "./" {
        return Ok(sb.root().to_path_buf());
    }
    sb.output(rel)
}

/// 自检：`model.onto` 走与 `validate` 同一条管线；`ontology.ofn` 走 `owl check` 的库判定。
///
/// 返回 `Ok(每个文件的检查摘要)` 或 `Err(诊断)`（任一文件不合格）。
fn self_check(
    target: &Path,
    files: &[(&str, &str)],
    shown_dir: &str,
) -> Result<Vec<serde_json::Value>, Vec<Diagnostic>> {
    let mut report = Vec::new();
    for (name, _) in files {
        let path = target.join(name);
        let shown = join(shown_dir, name);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                return Err(vec![OntoError::io(format!("自检读 `{shown}` 失败: {e}")).into_diagnostic()])
            }
        };
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => {
                return Err(vec![OntoError::io(format!(
                    "自检读 `{shown}` 失败: 不是合法 UTF-8"
                ))
                .into_diagnostic()])
            }
        };
        match name.rsplit('.').next().unwrap_or_default() {
            "onto" => {
                // `validate` 的判据：语法/结构/实例/证据四层，有 error 即失败。
                let checked = match pipeline::check_source(&text, &shown, false) {
                    Ok(checked) => checked,
                    Err(diagnostics) => return Err(diagnostics),
                };
                if checked.has_errors() {
                    return Err(filter_errors(checked.diagnostics));
                }
                report.push(json!({
                    "file": shown,
                    "check": "validate",
                    "ok": true,
                    "counts": crate::counts(&checked.graph),
                }));
            }
            "ofn" => {
                // `owl check` 的判据与库里完全一致（入口层不加自己的检查）。
                let options = onto_owl::syntax::ReadOptions {
                    require_declared: false,
                };
                let ontology =
                    match onto_owl::syntax::read_functional_with_options(&text, &shown, &options) {
                        Ok(ontology) => ontology,
                        Err(diagnostics) => return Err(diagnostics),
                    };
                let report_data = onto_owl::check::check_report(&ontology);
                if !report_data.is_clean() {
                    return Err(report_data.into_diagnostics());
                }
                report.push(json!({
                    "file": shown,
                    "check": "owl check",
                    "ok": true,
                    "counts": serde_json::to_value(ontology.summary()).unwrap_or_else(|_| json!({})),
                }));
            }
            // 非模型文件（README.md）不参与自检：它不是模型，没有校验语义。
            _ => {}
        }
    }
    Ok(report)
}

/// 自检失败时只把 **error 级**诊断交回去：warning 不是失败的理由，交回去反而会让人
/// 以为"因为警告所以失败"（退出码仍由 `finish_with` 的 forced=3 决定）。
fn filter_errors(diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    diagnostics.into_iter().filter(Diagnostic::is_error).collect()
}

/// 撤销：先删文件，再删（若为本次新建且已空）目录，**并沿上游删掉空出来的中间目录**。
///
/// `init a/b/c` 的 `create_dir_all` 会连 `a`、`a/b` 一起建出来；失败时只删 `c`
/// 会在盘上留下两级空目录 —— 那也算半成品。这里从最深处往上删，遇到非空即停
/// （`remove_dir` 对非空目录会失败，正好保证不误删别人的东西），`--root` 本身不碰。
fn rollback(written: &[PathBuf], created_dir: Option<&Path>, root: &Path) {
    for path in written {
        let _ = fs::remove_file(path);
    }
    let Some(dir) = created_dir else { return };
    let _ = fs::remove_dir(dir);
    let mut cur = dir.parent();
    while let Some(path) = cur {
        if path == root || !path.starts_with(root) {
            break;
        }
        if fs::remove_dir(path).is_err() {
            break;
        }
        cur = path.parent();
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir == "." || dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 模板常量本身的自检：改模板时先在这里红，而不是让 `onto init` 运行时才发现。
    #[test]
    fn minimal_template_passes_validate() {
        let checked = pipeline::check_source(MINIMAL_MODEL, "model.onto", false).expect("不该有解析失败");
        let errors: Vec<&Diagnostic> = checked.diagnostics.iter().filter(|d| d.is_error()).collect();
        assert!(errors.is_empty(), "模板必须零 error：{errors:?}");
    }

    /// `owl` 模板必须过 `owl check`（同一份库判定，入口层不加检查）。
    #[test]
    fn owl_template_passes_owl_check() {
        let options = onto_owl::syntax::ReadOptions {
            require_declared: false,
        };
        let ontology = onto_owl::syntax::read_functional_with_options(OWL_ONTOLOGY, "ontology.ofn", &options)
            .expect("owl 模板不该有语法错误");
        let report = onto_owl::check::check_report(&ontology);
        assert!(report.is_clean(), "owl 模板必须 clean：{report:?}");
        // 内容对得上 brief：2 个类 + 1 个对象属性 + 1 条 SubClassOf。
        let summary = ontology.summary();
        assert_eq!(summary.classes, 2, "{summary:?}");
        assert_eq!(summary.object_properties, 1, "{summary:?}");
        assert_eq!(summary.sub_class_of, 1, "{summary:?}");
    }

    /// 模板里不许出现"非确定"的东西（时间戳/绝对路径/用户名）：一旦出现，
    /// 两次 init 就不再逐字节相同（R4）。
    #[test]
    fn templates_carry_no_timestamps_or_absolute_paths() {
        for (name, text) in template_files("minimal").iter().chain(template_files("owl")) {
            assert!(!text.contains("/Users/"), "{name} 含绝对路径");
            assert!(!text.contains("/home/"), "{name} 含绝对路径");
            assert!(!text.contains("/tmp/"), "{name} 含绝对路径");
            assert!(!has_iso_date(text), "{name} 含 ISO 日期（模板必须是常量）");
        }
    }

    /// 自检失败必须**被发现**，并且 [`rollback`] 真能把刚生成的文件删干净
    /// （`cmd_init` 里那条"不留半成品"的分支就是这两步拼起来的）。
    #[test]
    fn self_check_detects_corruption_and_rollback_removes_everything() {
        let dir = std::env::temp_dir().join(format!("onto-cli-init-rollback-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let files = template_files("minimal");
        let mut written = Vec::new();
        for (name, text) in files {
            let path = dir.join(name);
            fs::write(&path, text).unwrap();
            written.push(path);
        }
        // 好字节：自检通过
        assert!(self_check(&dir, files, ".").is_ok(), "模板本身必须自检通过");
        // 坏字节：自检必须报出来（这里模拟"磁盘上的那份不是模板那份"）
        fs::write(dir.join("model.onto"), "namespace demo\ntype Broken {\n").unwrap();
        let diagnostics = self_check(&dir, files, ".").expect_err("坏模型必须被自检拦下");
        assert!(
            diagnostics.iter().any(Diagnostic::is_error),
            "自检失败必须带 error 级诊断：{diagnostics:?}"
        );
        // 撤销：文件全没了，目录也清空（不误删别人的东西——这里都是我们写的）
        rollback(&written, None, &dir);
        assert!(!dir.join("model.onto").exists());
        assert!(!dir.join("README.md").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// `YYYY-MM-DD` 形态的时间戳扫描（模板里一个都不许有：两次 init 必须逐字节相同）。
    fn has_iso_date(text: &str) -> bool {
        let bytes = text.as_bytes();
        bytes.windows(10).any(|w| {
            w[0].is_ascii_digit()
                && w[1].is_ascii_digit()
                && w[2].is_ascii_digit()
                && w[3].is_ascii_digit()
                && w[4] == b'-'
                && w[5].is_ascii_digit()
                && w[6].is_ascii_digit()
                && w[7] == b'-'
                && w[8].is_ascii_digit()
                && w[9].is_ascii_digit()
        })
    }

    /// 报告里的路径永远是相对 `--root` 的形式（03 §1.2：输出不出现绝对路径）。
    #[test]
    fn join_keeps_paths_relative() {
        assert_eq!(join(".", "model.onto"), "model.onto");
        assert_eq!(join("proj", "model.onto"), "proj/model.onto");
    }
}
