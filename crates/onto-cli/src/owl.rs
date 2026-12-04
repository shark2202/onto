//! `onto owl` 命令面：OWL 2 的**编辑面 + 结构校验 + 交换**（02 §19、03 §2.2 的七条 `owl *`）。
//!
//! 边界（02 §19.1、NG-01）：**不做推理**。没有 `owl_reason` / `classify` / `consistency`，
//! 本模块也不含任何闭包/求解/分类代码。要推理就 `onto owl export --format functional`
//! 交给 ELK/HermiT。
//!
//! # 判据只在库里（04 AC-30 的一半）
//!
//! 本模块**没有任何一条检查逻辑**：`check` 只调 [`onto_owl::check::check_report`]，
//! `profile` 只调 [`onto_owl::profile::profile`]，读写只调 [`onto_owl::syntax`]，
//! 视图只调 [`onto_render::owl_views`]，编辑只调 [`onto_owl::edit`]，语义差异只调
//! [`onto_owl::diff`]。入口层做的事只有四件——
//! 解析参数、读文件、把库的返回值放进 03 §3.1 信封、按 03 §2.3 给退出码。
//! 这样 CLI 与 MCP 才是**同一诊断集合**（同源同信封）。用例
//! `owl_check_diagnostics_are_the_library_set` 直接拿库的返回值逐条比 CLI 的 stdout：
//! 谁在入口层私加一条检查，它就红。
//!
//! # 格式（四格式都在库里，入口只做分派）
//!
//! 03 §2.2 的四个值 `functional / rdfxml / turtle / owlxml` **两端都已实现**
//! （`onto_owl::syntax`、`onto_owl::turtle`、`onto_owl::rdfxml`、`onto_owl::owlxml`）。
//! 入口层对格式的分派只有两处：[`load_owl`]（按格式选读入函数）与
//! [`write_owl`]（按格式选写出函数）。
//! **没有第三处** —— 多一个「按格式 if」就是 CLI 与 MCP 分叉的起点。
//!
//! OWL/XML 是 OWL 2 结构规范的 **1:1 XML 编码**（`.owx`，Protégé 的默认存盘格式之一），
//! 与 Functional Syntax 语义等价；库侧 24 条用例已实现，入口层此前不放行 ——
//! 那是缺陷 #27「库实现了但入口拒绝 = 功能不存在」的形态，本模块把它接上。
//!
//! RDF/XML 与 Turtle 的读入**不吃** [`ReadMode`]：RDF 图里没有「声明」这个概念
//! （`Declaration(Class(<C>))` 就是一条 `rdf:type owl:Class` 三元组），未声明 IRI 的
//! 闭世界判定仍在 `onto owl check`（02 §19.3）。OWL/XML 同理（结构编码，非图）。
//! 入口层也不许再包一层自己的检查——那会让 CLI 与 MCP 给出两个诊断集合（04 AC-30）。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use serde_json::{json, Value};

use onto_core::api::{codes, Diagnostic, OntoError};
use onto_core::store::{atomic_write, content_hash};
use onto_owl::check::{self, CheckKind};
use onto_owl::diff;
use onto_owl::edit::{self, EditOp};
use onto_owl::model::{Axiom, AxiomKind, ClassExpression, Entity, Ontology, PropertyExpression};
use onto_owl::profile;
use onto_owl::syntax;
use onto_owl::{owlxml, rdfxml, turtle};
use onto_render::owl_views::{self, OwlProperty, OwlPropertyKind, OwlSignature, OwlView, SubClassOf};

use crate::args::Args;
use crate::output::Out;
use crate::sandbox::Sandbox;
use crate::tx;

/// 03 §2.2 的 `owl *` 格式取值（顺序即提示串顺序）。
pub const FORMATS: [&str; 4] = ["functional", "rdfxml", "turtle", "owlxml"];

/// OWL 2 序列化格式（03 §2.2）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// W3C OWL 2 Functional Syntax（`.ofn`）：`onto_owl::syntax`。
    Functional,
    /// RDF/XML（`.owl` / `.rdfxml`）：`onto_owl::rdfxml`。
    Rdfxml,
    /// Turtle（`.ttl`）：`onto_owl::turtle`。
    Turtle,
    /// OWL/XML（`.owx`）：`onto_owl::owlxml`——OWL 2 结构规范的 1:1 XML 编码。
    OwlXml,
}

impl Format {
    /// `--format` 的取值（附常见别名；大小写不敏感）。
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "functional" | "func" | "ofn" => Some(Self::Functional),
            "rdfxml" | "rdf-xml" | "rdf" | "xml" | "owl" => Some(Self::Rdfxml),
            "turtle" | "ttl" => Some(Self::Turtle),
            // `owlxml` / `owx`：与 `.owx` 扩展名、Protégé 的存盘格式同名。
            // 注意 `xml` 仍然归 RDF/XML（历史别名，改它会让既有调用方静默换格式）。
            "owlxml" | "owl-xml" | "owx" => Some(Self::OwlXml),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Functional => "functional",
            Self::Rdfxml => "rdfxml",
            Self::Turtle => "turtle",
            Self::OwlXml => "owlxml",
        }
    }

    /// 按扩展名判定（03 §2.2：不写 `--format` 时靠扩展名）。
    ///
    /// 无扩展名/未知扩展名返回 `None`，由入口层报用法错误——**不猜**成 functional
    /// （猜错就是把一份 RDF/XML 当 Functional Syntax 解析，然后报一堆 PARSE-001）。
    pub fn from_path(rel: &str) -> Option<Self> {
        let name = rel.rsplit(['/', '\\']).next().unwrap_or(rel);
        let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase())?;
        match ext.as_str() {
            "ofn" | "func" | "functional" => Some(Self::Functional),
            "owl" | "rdfxml" | "rdf" | "xml" => Some(Self::Rdfxml),
            "ttl" | "turtle" => Some(Self::Turtle),
            // Protégé 把 OWL/XML 存成 `.owx`；`.owlxml` 是同一个东西的显式写法。
            "owx" | "owlxml" => Some(Self::OwlXml),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// 载入
// ---------------------------------------------------------------------------

/// 载入失败：IO/沙箱错（`OntoError`）与「文法层没读动」（诊断集合）必须分开——
/// 后者要把**全部**诊断交回去，只报第一条就等于丢信息（R3）。
enum LoadError {
    Onto(OntoError),
    Diagnostics(Vec<Diagnostic>),
}

fn emit_load_error(out: &Out, error: LoadError, strict: bool) -> i32 {
    match error {
        LoadError::Onto(error) => crate::fail(out, error),
        LoadError::Diagnostics(diagnostics) => {
            crate::finish(out, None, escalate(diagnostics, strict))
        }
    }
}

/// 读入模式（`ReadOptions::require_declared` 的两个口径，02 §19.3）。
///
/// **为什么必须有两个**：未声明 IRI 在两条命令面里是两件不同的事——
///
/// - `import` / `export` 是**交换**：产物要被 Protégé/OWL API 打开（02 §19.3.1 第 4 条
///   要求显式 `Declaration`）。所以这里保持闭世界默认（`true`）：未声明 ⇒ `ONTO-REF-001`
///   ⇒ 退出码 1，**不偷偷补声明**。
/// - `check` / `profile` / `render` 是**诊断/看**：未声明 IRI 是 `check` 的**第 5 类**
///   （`check_undeclared_iris` ⇒ `ONTO-REF-001`，带 subject/hint，04 AC-26 要按类取证）。
///   读入层若先拦下来，这一类就**永远不可达**（用户只看到一条读失败、其它四类一条也看不见）。
///   所以走 `true` ⇒ `false`，让库里那份检查自己报。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadMode {
    /// 闭世界：未声明 IRI 在读入层就是 error（import/export）。
    ClosedWorld,
    /// 未声明 IRI 交给 `check` / `profile` 判定（check/profile/render）。
    DeferUndeclared,
}

impl ReadMode {
    fn options(self) -> syntax::ReadOptions {
        match self {
            Self::ClosedWorld => syntax::ReadOptions::default(),
            Self::DeferUndeclared => syntax::ReadOptions {
                require_declared: false,
            },
        }
    }
}

/// 读一个 OWL 2 文档的**原文**（`owl edit` 的 `--add`/`--remove` 要沿用其中的 `Prefix(…)`）。
///
/// 与 [`load_owl`] 分开只为拿到原文：解析仍全部交给库，入口层不预判语法。
fn read_document(sb: &Sandbox, rel: &str) -> Result<(String, String), LoadError> {
    let path = sb.input(rel).map_err(LoadError::Onto)?;
    let shown = sb.display(&path);
    let text = fs::read_to_string(&path).map_err(|e| {
        LoadError::Onto(
            OntoError::io(format!("读文件 {shown} 失败: {e}"))
                .with_hint("OWL 2 文档必须是 UTF-8 文本；路径相对 --root 解析"),
        )
    })?;
    Ok((text, shown))
}

/// 把**已读到的文本**按格式解析（[`load_owl`] 与 `owl edit` 共用同一处分派）。
///
/// 三个库函数的形状相同（`Result<Ontology, Vec<Diagnostic>>`），所以这里是**逐格式
/// 一一对应**的调用，没有 fallback：某格式读不动就把它那**整份**诊断交回（R3），
/// 不截断、不重排、不包一层自己的检查。
fn parse_owl(
    text: &str,
    shown: &str,
    format: Format,
    mode: ReadMode,
) -> Result<Ontology, Vec<Diagnostic>> {
    match format {
        Format::Functional => syntax::read_functional_with_options(text, shown, &mode.options()),
        // RDF/XML 与 Turtle 没有「声明」概念，两个读入函数**不收** ReadOptions：
        // 闭世界判定留在 `onto owl check`（02 §19.3、@owl-rdf 的交接口径）。
        Format::Rdfxml => rdfxml::read_rdfxml(text, shown),
        Format::Turtle => turtle::read_turtle(text, shown),
        // OWL/XML 是**结构编码**（不是 RDF 图），所以与 RDF 两格式同理不收 ReadOptions：
        // 闭世界判定留在 `onto owl check`（02 §19.3）。
        Format::OwlXml => owlxml::read_owlxml(text, shown),
    }
}

/// 按格式载入一个 OWL 2 文档。
///
/// 入口层不拦、不改、不补声明：Functional 侧未声明 IRI 的处置由 [`ReadMode`] 决定，
/// RDF 侧的读不懂三元组由库报 `ONTO-REF-001`。
fn load_owl(
    sb: &Sandbox,
    rel: &str,
    format: Format,
    mode: ReadMode,
) -> Result<(Ontology, String), LoadError> {
    let (text, shown) = read_document(sb, rel)?;
    match parse_owl(&text, &shown, format, mode) {
        Ok(onto) => Ok((onto, shown)),
        Err(diagnostics) => Err(LoadError::Diagnostics(diagnostics)),
    }
}

/// 按格式写出一个 OWL 2 文档（[`load_owl`] 的对偶，同样是**唯一**的写出分派点）。
///
/// 写失败（空/相对 IRI、`datatype`+`language` 并存、n 元操作数不足、XML 1.0 控制字符…）
/// 一律原样交回库的 `ONTO-EXPORT-001` / `ONTO-REF-001` 集合，不落地半份产物。
fn write_owl(onto: &Ontology, format: Format) -> Result<String, Vec<Diagnostic>> {
    match format {
        Format::Functional => syntax::write_functional_string(onto),
        Format::Rdfxml => rdfxml::write_rdfxml_string(onto),
        Format::Turtle => turtle::write_turtle_string(onto),
        Format::OwlXml => owlxml::write_owlxml_string(onto),
    }
}

/// `--strict`：warning 升级为 error（03 §2.3）。只改严重级，不改条数/内容。
fn escalate(diagnostics: Vec<Diagnostic>, strict: bool) -> Vec<Diagnostic> {
    if strict {
        diagnostics.into_iter().map(Diagnostic::escalated).collect()
    } else {
        diagnostics
    }
}

// ---------------------------------------------------------------------------
// 入口分派
// ---------------------------------------------------------------------------

/// `onto owl <动作> ...`（03 §2.2）。
pub fn cmd_owl(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    match args.positionals.first().map(String::as_str) {
        Some("import") => cmd_import(args, out, sb),
        Some("export") => cmd_export(args, out, sb),
        Some("check") => cmd_check(args, out, sb),
        Some("profile") => cmd_profile(args, out, sb),
        Some("render") => cmd_render(args, out, sb),
        Some("edit") => cmd_edit(args, out, sb),
        Some("diff") => cmd_diff(args, out, sb),
        Some(other) => crate::usage(&format!(
            "未知 owl 动作 `{other}`：import | export | check | profile | render | edit | diff（03 §2.2）"
        )),
        None => crate::usage(
            "owl 需要一个动作：import | export | check | profile | render | edit | diff",
        ),
    }
}

/// 目标格式：`--format` 优先，否则按扩展名；都不行就是用法错误（退出码 2）。
fn resolve_format(args: &Args, rel: &str) -> Result<Format, String> {
    match args.opt("format") {
        Some(text) => Format::parse(text).ok_or_else(|| {
            format!(
                "未知 --format `{text}`：{}（03 §2.2）",
                FORMATS.join(" | ")
            )
        }),
        None => Format::from_path(rel).ok_or_else(|| {
            format!(
                "无法从扩展名判定 `{rel}` 的 OWL 格式；请显式给 --format {}（03 §2.2）",
                FORMATS.join(" | ")
            )
        }),
    }
}

/// `OntologySummary` → 信封里的 `counts`（字段名即库的类型字段，键序由 serde 固定）。
fn counts_of(onto: &Ontology) -> Value {
    // `OntologySummary` 实现了 Serialize，直接序列化：入口层不重抄一遍字段表，
    // 否则库加一个计数就要在 CLI 里补一次（那正是两边分叉的起点）。
    serde_json::to_value(onto.summary()).unwrap_or_else(|_| json!({}))
}

/// `owl import`：读入 OWL 2 本体，报计数；`--out` 时落一份**规范化**序列化。
///
/// 「规范化」= 库的读入函数读出即 `canonicalize()`（公理按
/// `(类型, 主语, 谓词, 对象)` 排序），因此 `import --out X` 的产物与输入顺序无关，
/// 也是 `owl export` 的输入形态。`--out` 的格式按**目标路径扩展名**判定（03 §2.2），
/// 认不出时落 Functional Syntax（`.ofn` 是规范形式）。
fn cmd_import(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let Some(rel) = args.positionals.get(1) else {
        return crate::usage(
            "owl import 需要一个 OWL 2 源文件：onto owl import <file.ofn> [--format functional] [--out <path>]",
        );
    };
    let format = match resolve_format(args, rel) {
        Ok(format) => format,
        Err(message) => return crate::usage(&message),
    };
    let (onto, shown) = match load_owl(sb, rel, format, ReadMode::ClosedWorld) {
        Ok(pair) => pair,
        Err(error) => return emit_load_error(out, error, args.has("strict")),
    };

    let mut data = json!({
        "source": shown,
        "format": format.as_str(),
        "ontology": onto.iri,
        "version_iri": onto.version_iri,
        "imports": onto.imports,
        "counts": counts_of(&onto),
    });

    if let Some(out_rel) = args.opt("out") {
        let target = match sb.output(out_rel) {
            Ok(path) => path,
            Err(error) => return crate::fail(out, error),
        };
        // 写失败（空/相对 IRI 等）由库报 EXPORT-001：一条不丢地交回信封，不落地半份产物。
        let out_format = Format::from_path(out_rel).unwrap_or(Format::Functional);
        let text = match write_owl(&onto, out_format) {
            Ok(text) => text,
            Err(diagnostics) => {
                return crate::finish(out, None, escalate(diagnostics, args.has("strict")))
            }
        };
        let bytes = text.into_bytes();
        if let Err(error) = atomic_write(&target, &bytes) {
            return crate::fail(out, error);
        }
        data["path"] = json!(sb.display(&target));
        data["out_format"] = json!(out_format.as_str());
        data["bytes"] = json!(bytes.len());
        data["hash"] = json!(content_hash(&bytes));
    }

    crate::finish(out, Some(data), Vec::new())
}

/// `owl export`：把一个 OWL 2 文档写成目标格式（`--format functional|rdfxml|turtle|owlxml`）。
///
/// 两侧都可能跨格式：**源**格式按扩展名判定，**目标**格式取 `--format`（03 §2.2）。
fn cmd_export(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let Some(text) = args.opt("format") else {
        return crate::usage(&format!(
            "owl export 需要 --format：{}（03 §2.2）",
            FORMATS.join(" | ")
        ));
    };
    let target_format = match Format::parse(text) {
        Some(format) => format,
        None => {
            return crate::usage(&format!(
                "未知 --format `{text}`：{}（03 §2.2）",
                FORMATS.join(" | ")
            ))
        }
    };
    let Some(rel) = args.positionals.get(1) else {
        return crate::usage(
            "owl export 需要一个 OWL 2 源文件：onto owl export --format functional <file.ofn> [--out <path>]",
        );
    };
    // 源侧格式：`--format` 是**目标**格式，源格式只能按扩展名判（03 §2.2）。
    // 认不出的扩展名沿用 functional 读入：猜 RDF 侧只会得到一串 PARSE-001（显式诊断、
    // 不是静默丢），而「按 Functional 读」是唯一不会把两个 RDF 语法互相误认的选择。
    let source_format = Format::from_path(rel).unwrap_or(Format::Functional);
    let (onto, shown) = match load_owl(sb, rel, source_format, ReadMode::ClosedWorld) {
        Ok(pair) => pair,
        Err(error) => return emit_load_error(out, error, args.has("strict")),
    };
    let out_rel = args
        .opt("out")
        .map(str::to_owned)
        .unwrap_or_else(|| default_out(target_format));
    let target = match sb.output(&out_rel) {
        Ok(path) => path,
        Err(error) => return crate::fail(out, error),
    };
    let text = match write_owl(&onto, target_format) {
        Ok(text) => text,
        Err(diagnostics) => {
            return crate::finish(out, None, escalate(diagnostics, args.has("strict")))
        }
    };
    let bytes = text.into_bytes();
    if let Err(error) = atomic_write(&target, &bytes) {
        return crate::fail(out, error);
    }
    crate::finish(
        out,
        Some(json!({
            "source": shown,
            "format": target_format.as_str(),
            "path": sb.display(&target),
            "bytes": bytes.len(),
            "hash": content_hash(&bytes),
            "counts": counts_of(&onto),
        })),
        Vec::new(),
    )
}

/// 默认输出文件名（沿用 `out/model.<ext>` 惯例）。
fn default_out(format: Format) -> String {
    match format {
        Format::Functional => "out/model.ofn".to_string(),
        Format::Rdfxml => "out/model.owl".to_string(),
        Format::Turtle => "out/model.ttl".to_string(),
        Format::OwlXml => "out/model.owx".to_string(),
    }
}

/// `owl check`：DL **结构**校验五类（02 §19.4）。
///
/// 诊断集合**原样**来自 `onto_owl::check::check_report`；本函数只补类别计数
/// （`ONTO-TYPE-001` 同时承载 non-simple 与 punning，只靠码分不开这两类）。
fn cmd_check(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let Some(rel) = args.positionals.get(1) else {
        return crate::usage("owl check 需要一个 OWL 2 源文件：onto owl check <file.ofn> [--json]");
    };
    let format = match resolve_format(args, rel) {
        Ok(format) => format,
        Err(message) => return crate::usage(&message),
    };
    let (onto, shown) = match load_owl(sb, rel, format, ReadMode::DeferUndeclared) {
        Ok(pair) => pair,
        Err(error) => return emit_load_error(out, error, args.has("strict")),
    };

    let report = check::check_report(&onto);
    let clean = report.is_clean();
    let mut by_kind = serde_json::Map::new();
    for kind in CheckKind::ALL {
        by_kind.insert(kind.as_str().to_string(), json!(report.count(kind)));
    }
    by_kind.insert("total".to_string(), json!(report.violations.len()));
    let diagnostics = escalate(report.into_diagnostics(), args.has("strict"));

    crate::finish_with(
        out,
        Some(json!({
            "source": shown,
            "format": format.as_str(),
            "ontology": onto.iri,
            "clean": clean,
            "counts": Value::Object(by_kind),
        })),
        diagnostics,
        // 退出码按库的判定（`is_clean`）：有违规即 1（AC-26），不按“有没有 error 级”二次推断。
        Some(if clean { 0 } else { 1 }),
    )
}

/// `owl profile`：EL / QL / RL / DL / Full 的**语法片段**判定（02 §19.5）。
///
/// 输出必带「只判语法，不判蕴含」这句（`profile::SCOPE_NOTICE`，AC-27 逐字校验）。
/// profile 违规是**分类结论的数据**（`{rule, profile, feature, message}`），
/// 不是 `ONTO-*` 诊断，因此不进 `diagnostics`、也不改退出码——判定成功就是 0。
fn cmd_profile(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let Some(rel) = args.positionals.get(1) else {
        return crate::usage("owl profile 需要一个 OWL 2 源文件：onto owl profile <file.ofn> [--json]");
    };
    let format = match resolve_format(args, rel) {
        Ok(format) => format,
        Err(message) => return crate::usage(&message),
    };
    let (onto, shown) = match load_owl(sb, rel, format, ReadMode::DeferUndeclared) {
        Ok(pair) => pair,
        Err(error) => return emit_load_error(out, error, args.has("strict")),
    };

    let report = profile::profile(&onto);
    let rules: Vec<&str> = report.rules().into_iter().map(|rule| rule.as_str()).collect();
    let violations = serde_json::to_value(&report.violations).unwrap_or_else(|_| json!([]));
    crate::finish(
        out,
        Some(json!({
            "source": shown,
            "format": format.as_str(),
            "ontology": onto.iri,
            "profile": report.profile.as_str(),
            "violations": violations,
            // 原样带上库的边界声明，**不删不改**（AC-27：不得让人把“属于 EL”读成“能推理”）。
            "scope_notice": report.scope_notice,
            "counts": {"violations": report.violations.len(), "rules": rules},
        })),
        // profile 不做判定性失败：语法读不动已在上一步（退出码 1）结束。
        Vec::new(),
    )
}

/// `owl render`：类层次 / 属性矩阵两个只读视图（02 §19.6）。
///
/// 视图的输入是 [`OwlSignature`]（@owl-render 的最小签名层），由本函数从 `AxiomKind`
/// 映射过去——**这就是入口层的全部工作**，布局与产物都在 `onto_render::owl_views`。
fn cmd_render(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let view_text = args.opt("view").unwrap_or("class-hierarchy");
    let view = match OwlView::parse(view_text) {
        Some(view) => view,
        None => {
            return crate::usage(&format!(
                "--view 只接受 class-hierarchy / property-matrix（02 §19.6），收到 `{view_text}`"
            ))
        }
    };
    let Some(rel) = args.positionals.get(1) else {
        return crate::usage(
            "owl render 需要一个 OWL 2 源文件：onto owl render --view class-hierarchy|property-matrix <file.ofn> [--out <path.svg>]",
        );
    };
    let format = match resolve_format(args, rel) {
        Ok(format) => format,
        Err(message) => return crate::usage(&message),
    };
    let (onto, shown) = match load_owl(sb, rel, format, ReadMode::DeferUndeclared) {
        Ok(pair) => pair,
        Err(error) => return emit_load_error(out, error, args.has("strict")),
    };

    let (signature, mapping) = signature_of(&onto);
    let rendered = match owl_views::render(&signature, view) {
        Ok(rendered) => rendered,
        // 唯一的 Err 是 ONTO-LIMIT-001（拒绝、不截断）：按 03 §2.3 归退出码 5。
        Err(diagnostic) => {
            let exit = crate::exit_for_code(&diagnostic.code);
            return crate::finish_with(out, None, vec![diagnostic], Some(exit));
        }
    };

    let out_rel = args
        .opt("out")
        .map(str::to_owned)
        .unwrap_or_else(|| format!("out/owl.{}.svg", view.as_str()));
    let target = match sb.output(&out_rel) {
        Ok(path) => path,
        Err(error) => return crate::fail(out, error),
    };
    let bytes = rendered.body.clone().into_bytes();
    if let Err(error) = atomic_write(&target, &bytes) {
        return crate::fail(out, error);
    }

    let mut data = json!({
        "source": shown,
        "format": format.as_str(),
        "view": view.as_str(),
        "path": sb.display(&target),
        "bytes": bytes.len(),
        "hash": content_hash(&bytes),
        "stats": {
            "nodes": rendered.stats.nodes,
            "edges": rendered.stats.edges,
            "layers": rendered.stats.layers,
        },
        // 两个视图都报视图作用域（02 §19.6）：这里说话的是**视图**，不是推理。
        "scope": "只读视图：类层次是 SubClassOf 的图上可达闭包，属性矩阵是按公理逐条展开的 domain×range 网格；不含分类、不含一致性、不推等价（NG-01）",
    });
    if let Some(hierarchy) = &rendered.hierarchy {
        data["classes"] = json!(hierarchy.classes.len());
        data["class_edges"] = json!(hierarchy.edges.len());
    }
    if let Some(matrix) = &rendered.matrix {
        data["domains"] = json!(matrix.domains.len());
        data["ranges"] = json!(matrix.ranges.len());
        data["cells"] = json!(matrix.cells.len());
        // 放不进网格的属性必须出现在信封里（R3）：视图内也报了 EXPORT-001，这里给机器面。
        let unplaced: Vec<Value> = matrix
            .unplaced
            .iter()
            .map(|item| json!({"property": item.iri, "missing": item.missing}))
            .collect();
        data["unplaced"] = Value::Array(unplaced);
    }

    let mut diagnostics = mapping;
    diagnostics.extend(rendered.diagnostics);
    crate::finish(out, Some(data), diagnostics)
}

// ---------------------------------------------------------------------------
// owl edit / owl diff（03 §2.1、02 §19.8～§19.9、04 AC-31/AC-32）
// ---------------------------------------------------------------------------

/// `owl edit`：**公理级**编辑原语（`add` / `remove` / `rename`），幂等。
///
/// # 判据全在库里（与 MCP 的 `owl_edit` 同源）
///
/// 「这次改了没有」直接取 [`onto_owl::edit::EditReport::changed`]——入口层**不比字节**。
/// 自己比字节会与库分叉在「注解合并」这类情形上（库用规范快照字节判，`set_annotation`
/// 同值重复设置也算未变）。
///
/// # 操作顺序（与 MCP 逐条对齐，否则两端会给出不同结果）
///
/// `--add` → `--remove` → `--rename`：`rename` 放最后，因为调用方给的 `add`/`remove`
/// 公理文本是按**改名前**的 IRI 写的。
///
/// # 一个必踩的坑（写出来省得当成 bug）
///
/// `write_functional_string` 只写全 IRI、不写 `Prefix(...)`（02 §19.3 写出契约），
/// 所以就地回写之后文档里就没有前缀声明了：第二次再用缩写写 `--add SubClassOf(:A :C)`
/// 会得到库的 `ONTO-PARSE-001`「前缀 : 未声明」。这不是入口层拒绝，是写出契约。
fn cmd_edit(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    const USAGE: &str = "owl edit 需要一个 OWL 2 源文件：onto owl edit <file.ofn> \
        --add <axiom>\u{2026} [--remove <axiom>]\u{2026} [--rename <old> <new>] [--out <path>]";
    let Some(rel) = args.positionals.get(1) else {
        return crate::usage(USAGE);
    };
    let format = match resolve_format(args, rel) {
        Ok(format) => format,
        Err(message) => return crate::usage(&message),
    };
    let adds = args.opt_all("add");
    let removes = args.opt_all("remove");
    let renames = args.opt_pairs("rename");
    if adds.is_empty() && removes.is_empty() && renames.is_empty() {
        return crate::usage(
            "owl edit 没有可执行的操作：--add / --remove / --rename 至少给一个（03 §2.2）",
        );
    }

    // 编辑是**修**未声明 IRI 的手段（check 的第 5 类），所以读入口径与 check/profile/render
    // 一致：`require_declared: false`，否则「带未声明 IRI 的文档」根本改不动。
    let (text, shown) = match read_document(sb, rel) {
        Ok(pair) => pair,
        Err(error) => return emit_load_error(out, error, args.has("strict")),
    };
    let mut onto = match parse_owl(&text, &shown, format, ReadMode::DeferUndeclared) {
        Ok(onto) => onto,
        Err(diagnostics) => {
            return crate::finish(out, None, escalate(diagnostics, args.has("strict")))
        }
    };
    // `--add`/`--remove` 的公理文本**一律按 Functional Syntax** 解析（03 §2.2 的编辑面），
    // 所以只搬 Functional 基文档里的 `Prefix(...)`；解析仍全交给库，入口层只把声明原样
    // 搬过去（不自己展开 IRI、不自己切语法）。RDF/XML 与 Turtle 源没有 `Prefix(...)` 声明
    // ⇒ 那两种源下 `--add`/`--remove` 必须写**全 IRI**，写缩写会得到库的
    // `ONTO-PARSE-001`「前缀未声明」（显式报错，不静默猜绑定）。
    let prefixes = if format == Format::Functional {
        prefix_declarations(&text)
    } else {
        Vec::new()
    };

    let mut ops: Vec<EditOp> = Vec::with_capacity(adds.len() + removes.len() + renames.len());
    for (index, source) in adds.iter().enumerate() {
        match parse_axiom(source, &prefixes, &format!("--add[{index}]")) {
            Ok(axiom) => ops.push(EditOp::Add(axiom)),
            Err(diagnostics) => {
                return crate::finish(out, None, escalate(diagnostics, args.has("strict")))
            }
        }
    }
    for (index, source) in removes.iter().enumerate() {
        match parse_axiom(source, &prefixes, &format!("--remove[{index}]")) {
            Ok(axiom) => ops.push(EditOp::Remove(axiom)),
            Err(diagnostics) => {
                return crate::finish(out, None, escalate(diagnostics, args.has("strict")))
            }
        }
    }
    for (old, new) in &renames {
        ops.push(EditOp::Rename {
            old: (*old).to_string(),
            new: (*new).to_string(),
        });
    }

    let report = match edit::apply_all(&mut onto, &ops) {
        Ok(report) => report,
        Err(error) => return crate::fail(out, error),
    };
    let outcomes: Vec<Value> = report
        .outcomes
        .iter()
        .map(|outcome| json!({"changed": outcome.changed, "affected": outcome.affected}))
        .collect();
    // 信封键序固定（R4）：同一输入两次运行的 stdout 逐字节相同。
    let mut data = json!({
        "source": shown,
        "format": format.as_str(),
        "changed": report.changed,
        "affected": report.affected,
        "outcomes": outcomes,
        "axioms": onto.axioms.len(),
    });

    // `--out` 省略时**不写盘**（幂等复核需要「只判变更、不落盘」的形态，与 MCP 同口径）。
    if let Some(out_rel) = args.opt("out") {
        let target = match sb.output(out_rel) {
            Ok(path) => path,
            Err(error) => return crate::fail(out, error),
        };
        // 事务开着时**先记改前字节**再写（04 AC-31 的 `tx begin → edit → tx rollback` 腿）。
        // 事务没开就是 no-op：编辑不依赖事务。
        let tx_id = args.opt("id").unwrap_or(tx::DEFAULT_ID);
        if let Err(error) = tx::record_document(sb, tx_id, &sb.display(&target)) {
            return crate::fail(out, error);
        }
        // 回写的格式与**源**格式一致（就地编辑同一份文档，不悄悄换语法）。
        let text = match write_owl(&onto, format) {
            Ok(text) => text,
            Err(diagnostics) => {
                return crate::finish(out, None, escalate(diagnostics, args.has("strict")))
            }
        };
        let bytes = text.into_bytes();
        if let Err(error) = atomic_write(&target, &bytes) {
            return crate::fail(out, error);
        }
        data["out"] = json!(sb.display(&target));
        data["bytes"] = json!(bytes.len());
        data["hash"] = json!(content_hash(&bytes));
    }

    crate::finish(out, Some(data), Vec::new())
}

/// `owl diff`：两份本体的**语义** diff（公理级，不是字节；02 §19.8 末条、04 AC-32）。
///
/// 载荷直接是 [`onto_owl::diff::OntologyDiff`] 的序列化结果：`added` / `removed` 严格是
/// **逻辑公理**桶（AC-32 的判据面）；注解断言与本体级差异在 `annotations_added` /
/// `annotations_removed` / `meta` 三个单独桶里，**不并进** `added`（并进去就会把
/// 「没改逻辑」报成「改了」），也不丢。
///
/// 退出码：diff 是**报告**不是校验——两侧都读得动就 0（03 §2.3 的 1 只给「校验或 lint 失败」）。
fn cmd_diff(args: &Args, out: &Out, sb: &Sandbox) -> i32 {
    let (Some(base_rel), Some(ours_rel)) = (args.positionals.get(1), args.positionals.get(2)) else {
        return crate::usage(
            "owl diff 需要两个 OWL 2 文档：onto owl diff <base.ofn> <ours.ofn> [--json] [--summary]",
        );
    };
    // 两侧格式**各自**判定（可以一边 `.ofn` 一边 `.ttl`；`--format` 给了就强制两侧都用它）。
    // 用法错误在**任何一侧读入之前**先判完：否则第一侧已经读出错来，第二侧的用法错
    // 会把那些诊断顶掉（R3：诊断不许丢）。
    let mut formats: Vec<Format> = Vec::with_capacity(2);
    for rel in [base_rel, ours_rel] {
        match resolve_format(args, rel) {
            Ok(format) => formats.push(format),
            Err(message) => return crate::usage(&message),
        }
    }

    // 两侧各自读入（不用 `diff_documents*`：它只能给一个 file 标签，报错会归错边）。
    // 读不动的诊断**两侧合并**（base 在前），不只报第一条（R3）。
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut loaded: Vec<Option<(Ontology, String)>> = Vec::with_capacity(2);
    for (rel, format) in [base_rel, ours_rel].into_iter().zip(formats) {
        match load_owl(sb, rel, format, ReadMode::DeferUndeclared) {
            Ok(pair) => loaded.push(Some(pair)),
            Err(LoadError::Onto(error)) => return crate::fail(out, error),
            Err(LoadError::Diagnostics(items)) => {
                diagnostics.extend(items);
                loaded.push(None);
            }
        }
    }
    if loaded.iter().any(Option::is_none) {
        // 有一侧没读动：无法比对，交回全部诊断（exit 由 error 级决定），不假装「无差异」。
        return crate::finish(out, None, escalate(diagnostics, args.has("strict")));
    }
    let (base, base_shown) = loaded[0].take().expect("两侧都已读动");
    let (ours, ours_shown) = loaded[1].take().expect("两侧都已读动");
    let difference = diff::diff(&base, &ours);

    let data = if args.has("summary") {
        // `--summary` 只给计数（03 §2.2）：逐条公理太长时给脚本一个稳定的形状。
        json!({
            "base": base_shown,
            "ours": ours_shown,
            "added": difference.added.len(),
            "removed": difference.removed.len(),
            "annotations_added": difference.annotations_added.len(),
            "annotations_removed": difference.annotations_removed.len(),
            "meta_changed": !difference.meta.is_empty(),
            "total_changes": difference.total_changes(),
            "logically_empty": difference.is_logically_empty(),
            "empty": difference.is_empty(),
        })
    } else {
        let mut value = match serde_json::to_value(&difference) {
            Ok(value) => value,
            Err(error) => {
                return crate::fail(
                    out,
                    OntoError::internal(format!("OntologyDiff 序列化失败: {error}")),
                )
            }
        };
        if let Value::Object(map) = &mut value {
            // 两个源名与总数：否则「增删是相对谁看」没有机读答案。
            map.insert("base".to_owned(), json!(base_shown));
            map.insert("ours".to_owned(), json!(ours_shown));
            map.insert("total_changes".to_owned(), json!(difference.total_changes()));
        }
        value
    };
    crate::finish(out, Some(data), diagnostics)
}

/// 把一段公理文本解析成**恰好一条** [`Axiom`]（`--add` / `--remove` 的取值）。
///
/// 与 MCP 的 `owl_edit` 同一手法：**入口层不写解析器**——把「基文档里的 `Prefix(…)` +
/// 一段 `Ontology(…)` 外壳 + 这段文本」交给 [`syntax::read_functional_with_options`]，
/// 语法错原样透出库的 `ONTO-PARSE-001`（`span.file` 是 `--add[0]` 这样的标签，便于定位）。
fn parse_axiom(source: &str, prefixes: &[String], label: &str) -> Result<Axiom, Vec<Diagnostic>> {
    let mut document = String::new();
    for prefix in prefixes {
        document.push_str(prefix.trim());
        document.push('\n');
    }
    document.push_str("Ontology(<urn:onto:cli:edit>\n");
    document.push_str(source);
    document.push_str("\n)\n");
    let parsed = syntax::read_functional_with_options(
        &document,
        label,
        &ReadMode::DeferUndeclared.options(),
    )?;
    if parsed.axioms.len() != 1 {
        // 不造新码：`ONTO-PARSE-001` 的语义就是「这段文本按公理读不出来（恰好一条）」。
        return Err(vec![Diagnostic::error(
            codes::PARSE_001,
            format!(
                "`{label}` 必须恰好是一条公理，解析出 {} 条",
                parsed.axioms.len()
            ),
        )
        .with_hint("一次只给一条，例如 `--add 'SubClassOf(<http://e/A> <http://e/B>)'`")]);
    }
    Ok(parsed.axioms.into_iter().next().expect("长度已判为 1"))
}

/// 从源文档里取出 `Prefix(…)` 声明（原样文本，供 [`parse_axiom`] 用）。
///
/// 只是括号配平的**搬运**，不是语法分析：前缀是否合法、能不能展开，全部由库的解析器判。
/// 与 `onto-mcp` 的同名函数逐行一致（两端搬同一批声明，否则同一段 `--add` 在两端行为不同）。
fn prefix_declarations(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut declarations = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index..].starts_with(b"Prefix(") {
            let start = index;
            let mut depth = 0usize;
            let mut cursor = index;
            while cursor < bytes.len() {
                match bytes[cursor] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            cursor += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                cursor += 1;
            }
            if depth == 0 {
                declarations.push(text[start..cursor].to_string());
            }
            index = cursor.max(index + 1);
        } else {
            index += 1;
        }
    }
    declarations.sort();
    declarations.dedup();
    declarations
}

// ---------------------------------------------------------------------------
// AxiomKind → OwlSignature（入口层的唯一映射，02 §19.2 的映射表）
// ---------------------------------------------------------------------------

/// 把 OWL 公理映射成视图签名。
///
/// 只映射**能无歧义落进视图**的形状：`SubClassOf` 两端的命名类、
/// 属性 domain/range 上的命名类（对象属性）与数据范围（数据属性）。
/// 落不进去的每一种都报一条 `ONTO-EXPORT-001`（有损，显式上报）——不静默丢（R3）。
///
/// 注解属性**不进**签名：视图是 domain×range 网格，注解属性没有 domain/range 语义，
/// 把它塞进去只会得到一堆"缺 domain、缺 range"的假有损。
fn signature_of(onto: &Ontology) -> (OwlSignature, Vec<Diagnostic>) {
    let mut sub_class_of: Vec<SubClassOf> = Vec::new();
    let mut kinds: BTreeMap<String, OwlPropertyKind> = BTreeMap::new();
    let mut domains: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut ranges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    for axiom in &onto.axioms {
        match &axiom.kind {
            AxiomKind::Declaration(Entity::ObjectProperty(iri)) => {
                kinds.insert(iri.clone(), OwlPropertyKind::Object);
            }
            AxiomKind::Declaration(Entity::DataProperty(iri)) => {
                kinds.insert(iri.clone(), OwlPropertyKind::Data);
            }
            // 类/个体/注解属性/数据类型的声明与两个视图无关（类层次只画 SubClassOf 的边）。
            AxiomKind::Declaration(_) => {}

            AxiomKind::SubClassOf(sub, sup) => match (sub.as_atomic(), sup.as_atomic()) {
                (Some(sub), Some(sup)) => sub_class_of.push(SubClassOf::new(sub.clone(), sup.clone())),
                _ => diagnostics.push(loss(
                    &format!(
                        "SubClassOf({} {})",
                        sub.key(),
                        sup.key()
                    ),
                    "类层次视图只画命名类之间的边：匿名类表达式没有稳定 IRI",
                )),
            },

            AxiomKind::ObjectPropertyDomain(property, class) => {
                record_terms(
                    property,
                    OwlPropertyKind::Object,
                    class,
                    &mut kinds,
                    &mut domains,
                    &mut diagnostics,
                );
            }
            AxiomKind::ObjectPropertyRange(property, class) => {
                record_terms(
                    property,
                    OwlPropertyKind::Object,
                    class,
                    &mut kinds,
                    &mut ranges,
                    &mut diagnostics,
                );
            }
            AxiomKind::DataPropertyDomain(property, class) => {
                let name = property.clone();
                kinds.insert(name.clone(), OwlPropertyKind::Data);
                match class.as_atomic() {
                    Some(domain) => {
                        domains.entry(name).or_default().insert(domain.clone());
                    }
                    None => diagnostics.push(loss(
                        &format!("DataPropertyDomain({name} {})", class.key()),
                        "属性矩阵的 domain 列只放命名类：匿名类表达式没有稳定 IRI",
                    )),
                }
            }
            AxiomKind::DataPropertyRange(property, range) => {
                kinds.insert(property.clone(), OwlPropertyKind::Data);
                // 数据范围没有 IRI 却有**确定性文本**（`DataRange::key()`）：
                // `DatatypeRestriction(xsd:integer <xsd:minInclusive> "0"^^xsd:integer)`
                // 的完整结构都在里面，所以取 key 不丢信息。
                ranges
                    .entry(property.clone())
                    .or_default()
                    .insert(range.key());
            }
            _ => {}
        }
    }

    let properties: Vec<OwlProperty> = kinds
        .iter()
        .map(|(iri, kind)| {
            OwlProperty::new(
                iri.clone(),
                *kind,
                domains.get(iri).cloned().unwrap_or_default(),
                ranges.get(iri).cloned().unwrap_or_default(),
            )
        })
        .collect();

    diagnostics.sort_by(|a, b| {
        (a.code.as_str(), a.subject.as_deref().unwrap_or(""), a.message.as_str()).cmp(&(
            b.code.as_str(),
            b.subject.as_deref().unwrap_or(""),
            b.message.as_str(),
        ))
    });
    diagnostics.dedup_by(|a, b| a.code == b.code && a.subject == b.subject && a.message == b.message);

    (
        OwlSignature {
            sub_class_of,
            properties,
        },
        diagnostics,
    )
}

/// 记一条对象属性的 domain 或 range。
fn record_terms(
    property: &PropertyExpression,
    kind: OwlPropertyKind,
    class: &ClassExpression,
    kinds: &mut BTreeMap<String, OwlPropertyKind>,
    target: &mut BTreeMap<String, BTreeSet<String>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if property.is_inverse() {
        diagnostics.push(loss(
            &format!("ObjectInverseOf({})", property.iri()),
            "逆属性没有独立的 IRI 归属：矩阵的行/列按属性 IRI 排布，逆属性会把两条不同约束压到同一个 IRI 上",
        ));
        return;
    }
    let iri = property.iri().to_string();
    kinds.insert(iri.clone(), kind);
    match class.as_atomic() {
        Some(class) => {
            target.entry(iri).or_default().insert(class.clone());
        }
        None => diagnostics.push(loss(
            &format!("{} {}", kind.as_str(), iri),
            "属性矩阵的行/列只放命名类：匿名类表达式没有稳定 IRI",
        )),
    }
}

/// 一条"视图装不下"的诊断（`ONTO-EXPORT-001`，**有损必须上报**，R3）。
fn loss(what: &str, reason: &str) -> Diagnostic {
    Diagnostic::warning(
        codes::EXPORT_001,
        format!("{what} 未落进 OWL 视图：{reason}（有损，显式上报）"),
    )
    .with_subject(what.to_string())
    .with_hint("要看本体的全部公理，用 `onto owl export --format functional`（Functional Syntax 保真）")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 入口层必须能分派到的全部格式（新增一个格式就往这里加一项，两个往返用例同时覆盖）。
    const ALL_FORMATS: [Format; 4] = [
        Format::Functional,
        Format::Rdfxml,
        Format::Turtle,
        Format::OwlXml,
    ];

    /// `owlxml` 走入口分派时必须是**真 OWL/XML**，不是碰巧可读的别的东西：
    /// 根元素在 OWL 2 名字空间、公理数/IRI 集合与 Functional 侧一致（缺陷 #27 的判据）。
    #[test]
    fn owlxml_dispatch_writes_real_owlxml_and_preserves_counts() {
        let onto = syntax::read_functional(DOC, "t.ofn").expect("样例应可读");
        let text = write_owl(&onto, Format::OwlXml).expect("owlxml 应可写出");
        assert!(
            text.trim_start().starts_with('<'),
            "OWL/XML 产物应是 XML 文档：{text}"
        );
        assert!(
            text.contains("http://www.w3.org/2002/07/owl#"),
            "根/子元素必须在 OWL 2 名字空间（否则不是 OWL/XML）：{text}"
        );
        let back = parse_owl(&text, "m.owx", Format::OwlXml, ReadMode::DeferUndeclared)
            .expect("读不回");
        assert_eq!(back.axioms.len(), onto.axioms.len(), "公理数必须一致");
        // 公理集合逐条相同（同一条判据库侧也在用：`turtle::axiom_set_key`）。
        assert_eq!(
            onto_owl::turtle::axiom_set_key(&back),
            onto_owl::turtle::axiom_set_key(&onto),
            "公理集合必须逐条一致"
        );
        // IRI 集合不再单列：模型的每个 IRI 都是字段（`Iri = String`），全模型相等 ⇔ IRI 逐项相等，
        // 比「各计一个数」严一层。
        assert_eq!(back, onto, "往返后模型逐字段相同（含全部 IRI）");
        assert_eq!(
            counts_of(&back),
            counts_of(&onto),
            "信封里的 counts（含公理/实体计数）必须一致"
        );
    }

    /// 扩展名分派：`.owx` 走 OWL/XML 而不走 RDF/XML（否则 `.owx` 文件会被当 RDF/XML 报 PARSE-001）。
    #[test]
    fn owx_extension_selects_owlxml_not_rdfxml() {
        assert_eq!(Format::from_path("m.owx"), Some(Format::OwlXml));
        assert_ne!(Format::from_path("m.owx"), Some(Format::Rdfxml));
        let onto = syntax::read_functional(DOC, "t.ofn").expect("样例应可读");
        let text = write_owl(&onto, Format::from_path("m.owx").unwrap()).expect("可写出");
        assert_eq!(
            parse_owl(&text, "m.owx", Format::OwlXml, ReadMode::DeferUndeclared)
                .ok()
                .as_ref(),
            Some(&onto)
        );
    }

    #[test]
    fn format_parse_is_case_insensitive_and_rejects_unknown() {
        assert_eq!(Format::parse("Functional"), Some(Format::Functional));
        assert_eq!(Format::parse(" OFN "), Some(Format::Functional));
        assert_eq!(Format::parse("rdfxml"), Some(Format::Rdfxml));
        assert_eq!(Format::parse("ttl"), Some(Format::Turtle));
        assert_eq!(Format::parse("OWLXML"), Some(Format::OwlXml));
        assert_eq!(Format::parse(" owx "), Some(Format::OwlXml));
        assert_eq!(Format::parse("owl-xml"), Some(Format::OwlXml));
        // `xml` 仍是 RDF/XML 的历史别名：不许静默把既有调用方换成 OWL/XML。
        assert_eq!(Format::parse("xml"), Some(Format::Rdfxml));
        assert_eq!(Format::parse("jsonld"), None);
        assert_eq!(Format::parse(""), None);
    }

    #[test]
    fn format_from_path_does_not_guess_on_unknown_extension() {
        assert_eq!(Format::from_path("m.ofn"), Some(Format::Functional));
        assert_eq!(Format::from_path("a/b/m.owl"), Some(Format::Rdfxml));
        assert_eq!(Format::from_path("m.ttl"), Some(Format::Turtle));
        // Protégé 存的是 `.owx`；`.owl` 仍然归 RDF/XML（两者不能混）。
        assert_eq!(Format::from_path("m.owx"), Some(Format::OwlXml));
        assert_eq!(Format::from_path("a/b/M.OWX"), Some(Format::OwlXml));
        assert_eq!(Format::from_path("m.owl"), Some(Format::Rdfxml));
        // 关键：不认识的扩展名**不猜** functional（猜错会得到一串 PARSE-001）
        assert_eq!(Format::from_path("m.onto"), None);
        assert_eq!(Format::from_path("m"), None);
    }

    /// 四种格式各一次往返：`write_owl` → `parse_owl` 必须回到**逐字段相同**的模型。
    ///
    /// 这是 AC-25「多种序列化语义等价」在**入口层**的判据：入口只做分派，所以任何一侧
    /// 接错（例如 Turtle 走成 rdfxml、写出还写死 functional、OwlXml 分派到 RDF/XML）在这里
    /// 立刻红 —— 而且红在「模型不相等」，不是红在「文件不在」，比只看退出码硬一条。
    #[test]
    fn all_formats_round_trip_through_the_entry_dispatch() {
        let onto = syntax::read_functional(DOC, "t.ofn").expect("样例应可读");
        for format in ALL_FORMATS {
            let text = write_owl(&onto, format)
                .unwrap_or_else(|d| panic!("{} 写不出: {d:?}", format.as_str()));
            assert!(!text.trim().is_empty(), "{} 产物为空", format.as_str());
            let back = parse_owl(&text, "m", format, ReadMode::DeferUndeclared)
                .unwrap_or_else(|d| panic!("{} 读不回: {d:?}", format.as_str()));
            assert_eq!(back, onto, "{} 往返后模型必须逐字段相同", format.as_str());
        }
    }

    /// R4 确定性：同一模型两次写出**逐字节相同**（四格式各一条）。
    #[test]
    fn writing_each_format_twice_is_byte_identical() {
        let onto = syntax::read_functional(DOC, "t.ofn").expect("样例应可读");
        for format in ALL_FORMATS {
            let first = write_owl(&onto, format).expect("可写出");
            let second = write_owl(&onto, format).expect("可写出");
            assert_eq!(first, second, "{} 两次写出必须逐字节相同", format.as_str());
        }
    }

    const DOC: &str = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:Animal))
Declaration(Class(:Bird))
Declaration(Class(:Cat))
Declaration(ObjectProperty(:partOf))
Declaration(ObjectProperty(:likes))
Declaration(DataProperty(:age))
SubClassOf(:Bird :Animal)
SubClassOf(:Cat :Animal)
SubClassOf(:Animal ObjectSomeValuesFrom(:partOf :Bird))
ObjectPropertyDomain(:likes :Animal)
ObjectPropertyRange(:likes :Animal)
DataPropertyDomain(:age :Animal)
DataPropertyRange(:age <http://www.w3.org/2001/XMLSchema#integer>)
)"#;

    #[test]
    fn signature_maps_named_classes_and_reports_every_loss() {
        let onto = syntax::read_functional(DOC, "t.ofn").expect("样例应可读");
        let (signature, diagnostics) = signature_of(&onto);
        // 命名类的 SubClassOf 两条落进签名；匿名类的那条进诊断。
        let pairs: Vec<(&str, &str)> = signature
            .sub_class_of
            .iter()
            .map(|axiom| axiom.key())
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("http://e/Bird", "http://e/Animal"),
                ("http://e/Cat", "http://e/Animal"),
            ]
        );
        assert_eq!(signature.properties.len(), 3);
        // 匿名类的那条必须报有损，不许静默丢。
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, codes::EXPORT_001);
        assert!(diagnostics[0].message.contains("ObjectSomeValuesFrom"));
    }

    #[test]
    fn data_property_range_keeps_full_structural_key() {
        let doc = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:Animal))
Declaration(DataProperty(:age))
DataPropertyDomain(:age :Animal)
DataPropertyRange(:age DatatypeRestriction(<http://www.w3.org/2001/XMLSchema#integer> <http://www.w3.org/2001/XMLSchema#minInclusive> "0"^^<http://www.w3.org/2001/XMLSchema#integer>))
)"#;
        let onto = syntax::read_functional(doc, "t.ofn").expect("样例应可读");
        let (signature, diagnostics) = signature_of(&onto);
        assert!(diagnostics.is_empty());
        assert_eq!(
            signature.properties[0].ranges,
            vec![
                "DatatypeRestriction(http://www.w3.org/2001/XMLSchema#integer <http://www.w3.org/2001/XMLSchema#minInclusive> \"0\"^^<http://www.w3.org/2001/XMLSchema#integer>)".to_string()
            ]
        );
    }

    #[test]
    fn inverse_property_is_reported_not_silently_folded() {
        let doc = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:A))
Declaration(ObjectProperty(:p))
ObjectPropertyDomain(ObjectInverseOf(:p) :A)
)"#;
        let onto = syntax::read_functional(doc, "t.ofn").expect("样例应可读");
        let (_signature, diagnostics) = signature_of(&onto);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, codes::EXPORT_001);
        assert!(diagnostics[0].message.contains("ObjectInverseOf"));
    }

    #[test]
    fn annotation_properties_do_not_pollute_the_matrix_with_fake_losses() {
        let doc = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:A))
Declaration(AnnotationProperty(:note))
AnnotationAssertion(:note :A "hi")
)"#;
        let onto = syntax::read_functional(doc, "t.ofn").expect("样例应可读");
        let (signature, diagnostics) = signature_of(&onto);
        assert!(signature.properties.is_empty());
        assert!(diagnostics.is_empty());
    }
}
