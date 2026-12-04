//! OWL 2 的七个 MCP 工具（03 §5「OWL 2 七工具」、02 §19.7 双入口、04 AC-30 同源）。
//!
//! ## 同源（AC-30）—— 本模块最重要的约束
//!
//! 七个工具都**只调 `onto_owl` / `onto_render` 的公开库函数**，一行结构检查都不在这里重写：
//!
//! | 工具 | 唯一依赖的库函数 |
//! |---|---|
//! | `owl_import` | `onto_owl::{syntax,rdfxml,turtle,owlxml}` 的 `read_*`（按 `format` 分派） |
//! | `owl_export` | 同上 + 对应 `write_*_string` |
//! | `owl_check` | `onto_owl::check::check_report` |
//! | `owl_profile` | `onto_owl::profile::profile` |
//! | `owl_render` | `onto_render::owl_views::render` |
//! | `owl_edit` | `onto_owl::edit::apply_all`（`EditOp`） |
//! | `owl_diff` | `onto_owl::diff::diff` |
//!
//! 同一份本体经 CLI 与 MCP 得到的**诊断集合**因此结构性一致：两个入口算的是同一次函数
//! 调用的返回值，不是两套判据。谁要「再补一条检查」，请改 `onto-owl`，不要在入口层补。
//!
//! `owl_edit` 的「是否变更」也由库层算（`EditReport.changed`）：入口层若自己比较字节，
//! 就会与 CLI 的幂等口径分叉（02 §19.8 的幂等判据定义在 `edit` 模块）。
//!
//!
//! ## 不做推理（NG-01）
//!
//! 没有 `owl_reason` / `classify` / `consistency` 工具，也没有任何地方读蕴含。要推理就把
//! 本体 `owl_export --format functional` 交给 ELK/HermiT——「推理」留在本产品之外。
//!
//! ## 读入选项 `require_declared`（与 CLI 必须同口径，否则 AC-30 分叉）
//!
//! - `owl_import` / `owl_export` 用闭世界默认（`require_declared: true`，02 §19.3）；
//! - `owl_check` / `owl_profile` / `owl_render` 用 `false`：否则一份样本里**第一个**未声明
//!   IRI 会在**读入**阶段就中止解析，AC-26 的「未声明 IRI → `REF-001`」这一类永远拿不到，
//!   「5 类结构违规在同一份样本上一次性给出」也就不可能。放宽读入后由
//!   `check_undeclared_iris` 报**同一个码**（`ONTO-REF-001`）：码不变，来源更准。
//!
//! ## 支持面：与 CLI 同一格式集合（04 AC-30 的**能力面**同源）
//!
//! [`OWL_FORMATS`] 是 03 §2.2 的四个取值 `functional / rdfxml / turtle / owlxml`，
//! 与 `onto owl export --help` 认的集合**逐项相同**（CLI 侧是 `onto_cli::owl::FORMATS`）。
//! 两份实现各自分派到**同一组** `onto_owl` 库函数：
//!
//! | 格式 | 读入 | 写出 | 默认扩展名 |
//! |---|---|---|---|
//! | `functional` | `syntax::read_functional_with_options` | `syntax::write_functional_string` | `.ofn` |
//! | `rdfxml` | `rdfxml::read_rdfxml` | `rdfxml::write_rdfxml_string` | `.owl` |
//! | `turtle` | `turtle::read_turtle` | `turtle::write_turtle_string` | `.ttl` |
//! | `owlxml` | `owlxml::read_owlxml` | `owlxml::write_owlxml_string` | `.owx` |
//!
//! **分派只有两处**（[`read_ontology_in`] 与 [`write_ontology_string`]），一处一个 `match`：
//! 多一个「按格式 if」就是 CLI 与 MCP 分叉的起点。
//!
//! 未知格式报 **`ONTO-MCP-001` 并列出可用格式**，**不静默回退**到 `functional`
//! （回退会让调用方以为成功了：一份 RDF/XML 被当 Functional 解析，得到的是
//! 一堆 `PARSE-001` 而不是「格式不认识」）。
//!
//! `rdfxml` / `turtle` / `owlxml` 的读入**不吃** `require_declared`：RDF 图与 OWL/XML
//! 结构里没有「声明」这个概念，未声明 IRI 的闭世界判定仍在 `owl_check`（02 §19.3）。
//! 入口层不补检查——补了就是两个诊断集合（04 AC-30）。

use std::fs;

use serde_json::{json, Map, Value};

use onto_core::api::{codes, Diagnostic, Envelope, OntoError};
use onto_core::store::atomic_write;
use onto_owl::check::check_report;
use onto_owl::diff;
use onto_owl::edit::{self, EditOp};
use onto_owl::model::{Axiom, AxiomKind, Entity, Ontology};
use onto_owl::profile;
use onto_owl::syntax::{self, ReadOptions};
use onto_owl::{owlxml, rdfxml, turtle};
use onto_render::owl_views::{self, OwlProperty, OwlPropertyKind, OwlSignature, OwlView};

use crate::sandbox::Sandbox;
use crate::session::{Params, MAX_EXPORT_BYTES, MAX_INPUT_BYTES};
use crate::sha256;

/// MCP 侧支持的 OWL 序列化格式（03 §2.2，顺序即提示串顺序、与 `onto_cli::owl::FORMATS` 相同）。
///
/// 判据（04 AC-30 能力面）：这个数组的集合必须与 `onto owl export --help` 认的集合相等。
/// 只增不改名——改一个名字就是两个入口的能力面分叉。
pub const OWL_FORMATS: [&str; 4] = ["functional", "rdfxml", "turtle", "owlxml"];

/// OWL 2 序列化格式（03 §2.2）。
///
/// 存在这个枚举的唯一理由：让「按格式分派」是**穷尽 `match`**（库加格式则这里编译不过），
/// 而不是一个可以漏分支的 `if`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwlFormat {
    /// W3C OWL 2 Functional Syntax（`.ofn`）：`onto_owl::syntax`。
    Functional,
    /// RDF/XML（`.owl`）：`onto_owl::rdfxml`。
    RdfXml,
    /// Turtle（`.ttl`）：`onto_owl::turtle`。
    Turtle,
    /// OWL/XML（`.owx`）：`onto_owl::owlxml`——OWL 2 结构规范的 1:1 XML 编码。
    OwlXml,
}

impl OwlFormat {
    /// 解析 `format` 参数：**只认 [`OWL_FORMATS`] 里的四个规范名**（大小写不敏感）。
    ///
    /// 刻意不吃别名（CLI 的 `--format` 吃 `owx` / `ttl` 等）：诊断里列的是规范名，
    /// 若这里再接受规范名之外的写法，「接受集」就比「列出集」大 —— 那是 R3
    /// （未知输入必须报码并列出可用项）的反面。
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "functional" => Some(Self::Functional),
            "rdfxml" => Some(Self::RdfXml),
            "turtle" => Some(Self::Turtle),
            "owlxml" => Some(Self::OwlXml),
            _ => None,
        }
    }

    /// 规范名（回给调用方的 `data.format`）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Functional => "functional",
            Self::RdfXml => "rdfxml",
            Self::Turtle => "turtle",
            Self::OwlXml => "owlxml",
        }
    }

    /// `out` 省略时的默认扩展名（与 `onto export` 的 `out/model.<ext>` 惯例一致）。
    pub fn extension(self) -> &'static str {
        match self {
            Self::Functional => "ofn",
            Self::RdfXml => "owl",
            Self::Turtle => "ttl",
            Self::OwlXml => "owx",
        }
    }
}

/// 视图取值域（03 §2.2 `owl render --view`）。
pub const OWL_VIEWS: [&str; 2] = ["class-hierarchy", "property-matrix"];

// ---------------------------------------------------------------------------
// owl_import
// ---------------------------------------------------------------------------

/// `owl_import`：读入 OWL 2 本体，返回标识与公理计数（03 §5「信封 + 公理计数」）。
pub fn import(sandbox: &Sandbox, args: &Value) -> Envelope {
    let params = match Params::new(args) {
        Ok(params) => params,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let path = match params.required_string("path") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let format_name = match params.string("format") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["path", "format"]) {
        return Envelope::error(diagnostic);
    }
    // `format` 是**源**格式（03 §2.2 `owl import`）：给了就认给的，没给按扩展名判
    // （与 CLI 的 `resolve_format` 同口径的宽松版：认不出的扩展名按 functional 读，
    // 读不动时库会一条不漏地报 PARSE/REF，不是静默丢）。
    let format = match format_name {
        Some(name) => match check_format("owl_import", &name) {
            Ok(format) => format,
            Err(diagnostic) => return Envelope::error(diagnostic),
        },
        None => infer_format(&path),
    };

    let (ontology, shown) = match read_ontology_in(sandbox, &path, format, true) {
        Ok((ontology, shown, _)) => (ontology, shown),
        Err(envelope) => return envelope,
    };
    let mut data = match serde_json::to_value(ontology.summary()) {
        Ok(value) => value,
        Err(error) => return Envelope::error(internal(error)),
    };
    if let Some(object) = data.as_object_mut() {
        object.insert("path".to_string(), json!(shown));
        object.insert("format".to_string(), json!(format.as_str()));
        object.insert("iri".to_string(), json!(ontology.iri));
        object.insert("version_iri".to_string(), json!(ontology.version_iri));
    }
    Envelope::success(Some(data))
}

// ---------------------------------------------------------------------------
// owl_export
// ---------------------------------------------------------------------------

/// `owl_export`：把本体写回文件，返回字节数与 `sha256`（03 §5「信封 + 字节数/哈希」）。
///
/// `out` 省略时按仓库既有惯例落在 `out/model.<ext>`（与 `onto export` 的
/// `out/model.<ext>` 同约定）。失败时**一个字节都不写**（先渲染进内存）。
pub fn export(sandbox: &Sandbox, args: &Value) -> Envelope {
    let params = match Params::new(args) {
        Ok(params) => params,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let path = match params.required_string("path") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let format_name = match params.string("format") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let out = match params.string("out") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["path", "format", "out"]) {
        return Envelope::error(diagnostic);
    }
    // `format` 是**目标**格式（03 §2.2 `owl export`：源格式按扩展名判，目标格式取 `format`）。
    // 这同时是能力面同源的前提：`{"path": "m.ofn", "format": "rdfxml"}` 就是 CLI 的
    // `onto owl export --format rdfxml m.ofn`，两个入口调的是同一个 `write_rdfxml_string`。
    let format = match format_name {
        Some(name) => match check_format("owl_export", &name) {
            Ok(format) => format,
            Err(diagnostic) => return Envelope::error(diagnostic),
        },
        // 省略 = functional（本工具从第一版起就是这个默认，不在这里改口径）。
        None => OwlFormat::Functional,
    };

    let (ontology, shown) = match read_ontology_in(sandbox, &path, infer_format(&path), true) {
        Ok((ontology, shown, _)) => (ontology, shown),
        Err(envelope) => return envelope,
    };
    let text = match write_ontology_string(&ontology, format) {
        Ok(text) => text,
        Err(diagnostics) => return Envelope::failure(diagnostics),
    };
    let bytes = text.into_bytes();
    if bytes.len() > MAX_EXPORT_BYTES {
        return Envelope::error(
            Diagnostic::error(
                codes::LIMIT_001,
                format!("导出 {} 字节，超过上限 {MAX_EXPORT_BYTES} 字节", bytes.len()),
            )
            .with_hint("拆分本体后分次导出"),
        );
    }
    let out_rel = out.unwrap_or_else(|| format!("out/model.{}", format.extension()));
    let target = match sandbox.output(&out_rel) {
        Ok(path) => path,
        Err(error) => return Envelope::error(error.into_diagnostic()),
    };
    if let Err(error) = atomic_write(&target, &bytes) {
        return Envelope::error(error.into_diagnostic());
    }
    Envelope::success(Some(json!({
        "path": shown,
        "format": format.as_str(),
        // 03 §1.2：输出里不出现绝对路径。
        "out": sandbox.display(&target),
        "bytes": bytes.len(),
        "sha256": sha256::hex_digest(&bytes),
    })))
}

// ---------------------------------------------------------------------------
// owl_check
// ---------------------------------------------------------------------------

/// `owl_check`：DL **结构**校验（5 类，不推理），违规即 error（AC-26 退出码 1 的 MCP 面）。
///
/// 违规**逐条进 `diagnostics`**，与 CLI `onto owl check --json` 是同一个
/// `CheckReport::into_diagnostics()`；`data.counts` 只是同一份数据的按类计数，
/// 不是第二套判据（AC-30 比的是 `diagnostics` 的 `(code, severity, subject)` 集合）。
pub fn check(sandbox: &Sandbox, args: &Value) -> Envelope {
    let params = match Params::new(args) {
        Ok(params) => params,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let path = match params.required_string("path") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["path"]) {
        return Envelope::error(diagnostic);
    }

    let (ontology, shown) = match read_ontology(sandbox, &path, false) {
        Ok(pair) => pair,
        Err(envelope) => return envelope,
    };
    let report = check_report(&ontology);
    let mut counts = Map::new();
    for kind in onto_owl::check::CheckKind::ALL {
        counts.insert(kind.as_str().to_string(), json!(report.count(kind)));
    }
    let kinds: Vec<&str> = report.kinds().into_iter().map(|kind| kind.as_str()).collect();
    let data = json!({
        "path": shown,
        "clean": report.is_clean(),
        "total": report.violations.len(),
        "counts": Value::Object(counts),
        "kinds": kinds,
    });
    Envelope::new(Some(data), report.into_diagnostics())
}

// ---------------------------------------------------------------------------
// owl_profile
// ---------------------------------------------------------------------------

/// `owl_profile`：OWL 2 profile 的**语法片段**判定（AC-27）。
///
/// 输出里必须带「只判语法，不判蕴含」——`ProfileReport::scope_notice` 就是
/// `profile::SCOPE_NOTICE` 的原文，由库函数给，不由入口层另写一句。
pub fn profile_of(sandbox: &Sandbox, args: &Value) -> Envelope {
    let params = match Params::new(args) {
        Ok(params) => params,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let path = match params.required_string("path") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["path"]) {
        return Envelope::error(diagnostic);
    }

    let (ontology, shown) = match read_ontology(sandbox, &path, false) {
        Ok(pair) => pair,
        Err(envelope) => return envelope,
    };
    let report = profile::profile(&ontology);
    let mut data = match serde_json::to_value(&report) {
        Ok(value) => value,
        Err(error) => return Envelope::error(internal(error)),
    };
    if let Some(object) = data.as_object_mut() {
        object.insert("path".to_string(), json!(shown));
    }
    Envelope::success(Some(data))
}

// ---------------------------------------------------------------------------
// owl_render
// ---------------------------------------------------------------------------

/// `owl_render`：类层次 / 属性矩阵两种只读视图（AC-28），返回 SVG 的 `sha256`。
pub fn render(sandbox: &Sandbox, args: &Value) -> Envelope {
    let params = match Params::new(args) {
        Ok(params) => params,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let view_name = match params.required_string("view") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let path = match params.required_string("path") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let out = match params.string("out") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["view", "path", "out"]) {
        return Envelope::error(diagnostic);
    }
    let Some(view) = OwlView::parse(&view_name) else {
        return Envelope::error(
            Diagnostic::error(
                codes::MCP_001,
                format!("未知 view `{view_name}`：{}", OWL_VIEWS.join(" | ")),
            )
            .with_hint("`{\"view\": \"class-hierarchy\"}`"),
        );
    };

    let (ontology, shown) = match read_ontology(sandbox, &path, false) {
        Ok(pair) => pair,
        Err(envelope) => return envelope,
    };
    let (signature, mut diagnostics) = signature_of(&ontology);
    let rendered = match owl_views::render(&signature, view) {
        Ok(rendered) => rendered,
        // `Err` 只有 `ONTO-LIMIT-001`（规模超限**拒绝**，不截断）。
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    diagnostics.extend(rendered.diagnostics.iter().cloned());
    diagnostics.sort_by(|left, right| {
        (&left.code, left.subject.as_deref(), &left.message)
            .cmp(&(&right.code, right.subject.as_deref(), &right.message))
    });
    diagnostics.dedup();

    let bytes = rendered.body.as_bytes();
    if bytes.len() > MAX_EXPORT_BYTES {
        return Envelope::error(
            Diagnostic::error(
                codes::LIMIT_001,
                format!("渲染 {} 字节，超过上限 {MAX_EXPORT_BYTES} 字节", bytes.len()),
            )
            .with_hint("用 `--view` 换更小的视图，或拆分本体"),
        );
    }
    let out_rel = out.unwrap_or_else(|| format!("out/{}.svg", view.as_str()));
    let target = match sandbox.output(&out_rel) {
        Ok(path) => path,
        Err(error) => return Envelope::error(error.into_diagnostic()),
    };
    if let Err(error) = atomic_write(&target, bytes) {
        return Envelope::error(error.into_diagnostic());
    }

    let mut data = json!({
        "path": shown,
        "view": view.as_str(),
        "out": sandbox.display(&target),
        "bytes": bytes.len(),
        "sha256": sha256::hex_digest(bytes),
        "stats": {
            "nodes": rendered.stats.nodes,
            "edges": rendered.stats.edges,
            "layers": rendered.stats.layers,
        },
    });
    if let Some(object) = data.as_object_mut() {
        object.insert("view_data".to_string(), view_data(&rendered));
    }
    Envelope::new(Some(data), diagnostics)
}

/// 视图的数据面（AC-28 的「节点/边数符合预期」由 `stats` 与这里两份互校）。
fn view_data(rendered: &owl_views::OwlRender) -> Value {
    if let Some(hierarchy) = &rendered.hierarchy {
        let classes: Vec<Value> = hierarchy
            .classes
            .iter()
            .map(|node| {
                json!({
                    "iri": node.iri,
                    "direct": node.direct,
                    "ancestors": node.ancestors,
                })
            })
            .collect();
        let edges: Vec<Value> = hierarchy
            .edges
            .iter()
            .map(|edge| {
                json!({ "subclass": edge.subclass, "superclass": edge.superclass })
            })
            .collect();
        return json!({ "classes": classes, "edges": edges });
    }
    if let Some(matrix) = &rendered.matrix {
        let cells: Vec<Value> = matrix
            .cells
            .iter()
            .map(|cell| {
                json!({
                    "domain": cell.domain,
                    "range": cell.range,
                    "properties": cell.properties,
                })
            })
            .collect();
        let unplaced: Vec<Value> = matrix
            .unplaced
            .iter()
            .map(|property| json!({ "iri": property.iri, "missing": property.missing }))
            .collect();
        return json!({
            "domains": matrix.domains,
            "ranges": matrix.ranges,
            "cells": cells,
            "unplaced": unplaced,
        });
    }
    Value::Null
}

// ---------------------------------------------------------------------------
// owl_edit
// ---------------------------------------------------------------------------

/// `owl_edit`：公理级编辑原语（02 §19.8、04 AC-31），返回**是否变更**。
///
/// # 为什么参数里多一个 `path`
///
/// 03 §5 的表格只列了 `add[]`、`remove[]`、`rename`、`out`，但编辑必须先有**基文档**
/// （CLI 的 `onto owl edit` 同样以文件为位置参数）。`path` 是那一条的必然前提，已上板
/// 请 @lead 裁决；其余键与表一字不差。
///
/// # 操作顺序（确定性）
///
/// `add[]` → `remove[]` → `rename`。重命名放最后，是因为调用方给的 `add`/`remove` 公理
/// 文本按**改名前**的 IRI 写的（AC-31 的脚本形态就是先 add 再 rename）；反过来会让
/// 「add 一条还没重命名的公理」静默改成新 IRI。
///
/// # `out` 省略时不写盘
///
/// 与 `owl_export` 不同，编辑的默认副作用不应是“每次都写文件”：幂等复核（AC-31 的
/// “连做两次”）需要一个不落盘的形态。因此 `out` 缺省 = 纯计算，只回答 `changed`。
///
/// # `add[]` / `remove[]` 的公理文本与前缀
///
/// 每条是**一条** OWL 2 Functional Syntax 公理（不是整份文档）。文本里可以用基文档
/// 声明过的前缀（`Prefix(:=<http://e/>)` ⇒ `SubClassOf(:A :B)`）：本模块把基文档里的
/// `Prefix(…)` 原样搬给库的解析器，能不能解析、怎么展开由库判，入口层不碰 IRI。
///
/// **已知边界（如实）**：`write_functional_string` 只写全 IRI、不写 `Prefix(…)`（02 §19.3
/// 的写出契约），所以**就地回写之后**文档里就没有前缀声明了，第二次再用缩写写 `add` 会得到
/// 库的 `ONTO-PARSE-001 前缀未声明`（不是入口层拒绝）。要连做两次就用全 IRI：
/// `SubClassOf(<http://e/A> <http://e/C>)`。这条对 CLI 的 `onto owl edit` 一样成立。
///
/// # 读入用 `require_declared: false`
///
/// 与 `owl_check` / `owl_profile` / `owl_render` 同口径：未声明 IRI 是 **check 的一类违规**，
/// 不是读失败。若在这里先拦，带未声明 IRI 的文档就永远改不了（而 rename 正是修它的手段）。
pub fn edit_axioms(sandbox: &Sandbox, args: &Value) -> Envelope {
    let params = match Params::new(args) {
        Ok(params) => params,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let path = match params.required_string("path") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let add = match params.string_array("add") {
        Ok(value) => value.unwrap_or_default(),
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let remove = match params.string_array("remove") {
        Ok(value) => value.unwrap_or_default(),
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let out = match params.string("out") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let rename = match rename_param(args) {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["path", "add", "remove", "rename", "out"]) {
        return Envelope::error(diagnostic);
    }
    if add.is_empty() && remove.is_empty() && rename.is_none() {
        return Envelope::error(
            Diagnostic::error(
                codes::MCP_001,
                "没有可执行的操作：`add` / `remove` / `rename` 至少给一个",
            )
            .with_hint("`{\"path\": \"m.ofn\", \"add\": [\"SubClassOf(:A :B)\"]}`"),
        );
    }

    let (mut ontology, shown, text) = match read_ontology_text(sandbox, &path, false) {
        Ok(triple) => triple,
        Err(envelope) => return envelope,
    };
    // `add`/`remove` 的公理文本可以沿用**基文档里的前缀声明**（`Prefix(:=<…>)`）：
    // 解析仍全部交给 `onto_owl::syntax`，这里只是把声明原样搬过去。
    let prefixes = prefix_declarations(&text);

    let mut ops: Vec<EditOp> = Vec::with_capacity(add.len() + remove.len() + 1);
    for (index, source) in add.iter().enumerate() {
        match parse_axiom(source, &prefixes, &format!("add[{index}]")) {
            Ok(axiom) => ops.push(EditOp::Add(axiom)),
            Err(diagnostics) => return Envelope::failure(diagnostics),
        }
    }
    for (index, source) in remove.iter().enumerate() {
        match parse_axiom(source, &prefixes, &format!("remove[{index}]")) {
            Ok(axiom) => ops.push(EditOp::Remove(axiom)),
            Err(diagnostics) => return Envelope::failure(diagnostics),
        }
    }
    if let Some((old, new)) = rename {
        ops.push(EditOp::Rename { old, new });
    }

    let report = match edit::apply_all(&mut ontology, &ops) {
        Ok(report) => report,
        Err(error) => return Envelope::error(error.into_diagnostic()),
    };
    let outcomes: Vec<Value> = report
        .outcomes
        .iter()
        .map(|outcome| json!({ "changed": outcome.changed, "affected": outcome.affected }))
        .collect();
    let mut data = json!({
        "path": shown,
        "changed": report.changed,
        "affected": report.affected,
        "outcomes": outcomes,
        "axioms": ontology.axioms.len(),
    });

    if let Some(out_rel) = out {
        let text = match syntax::write_functional_string(&ontology) {
            Ok(text) => text,
            Err(diagnostics) => return Envelope::failure(diagnostics),
        };
        let bytes = text.into_bytes();
        if bytes.len() > MAX_EXPORT_BYTES {
            return Envelope::error(
                Diagnostic::error(
                    codes::LIMIT_001,
                    format!("写出 {} 字节，超过上限 {MAX_EXPORT_BYTES} 字节", bytes.len()),
                )
                .with_hint("拆分本体后分次编辑"),
            );
        }
        let target = match sandbox.output(&out_rel) {
            Ok(path) => path,
            Err(error) => return Envelope::error(error.into_diagnostic()),
        };
        if let Err(error) = atomic_write(&target, &bytes) {
            return Envelope::error(error.into_diagnostic());
        }
        if let Some(object) = data.as_object_mut() {
            object.insert("out".to_string(), json!(sandbox.display(&target)));
            object.insert("bytes".to_string(), json!(bytes.len()));
            object.insert("sha256".to_string(), json!(sha256::hex_digest(&bytes)));
        }
    }
    Envelope::success(Some(data))
}

// ---------------------------------------------------------------------------
// owl_diff
// ---------------------------------------------------------------------------

/// `owl_diff`：两份本体的**语义** diff（02 §19.8 末条、04 AC-32）。
///
/// `added` / `removed` 是**逻辑公理**桶（AC-32 的判据面，顺序由库固定）；注解断言与
/// 本体级差异在 `annotations_added` / `annotations_removed` / `meta` 三个单独桶里，
/// **不并进** `added`/`removed`（并进去就会把“没改逻辑”报成“改了”），也不丢。
pub fn diff_ontologies(sandbox: &Sandbox, args: &Value) -> Envelope {
    let params = match Params::new(args) {
        Ok(params) => params,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let base = match params.required_string("base") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let ours = match params.required_string("ours") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["base", "ours"]) {
        return Envelope::error(diagnostic);
    }

    // 两侧各自读入（不调 `diff_documents*`：那只能给一个 file 标签，err 会归错边）。
    // `require_declared: false`：空白节点主体与未声明 IRI 是 check 的违规，不是读失败；
    // 若在这里拦，“语义相同”的两份文档（一份用缩写一份用全 IRI）就永远比不了。
    let (base_onto, base_shown, _) = match read_ontology_text(sandbox, &base, false) {
        Ok(triple) => triple,
        Err(envelope) => return envelope,
    };
    let (ours_onto, ours_shown, _) = match read_ontology_text(sandbox, &ours, false) {
        Ok(triple) => triple,
        Err(envelope) => return envelope,
    };
    let difference = diff::diff(&base_onto, &ours_onto);
    let mut data = match serde_json::to_value(&difference) {
        Ok(value) => value,
        Err(error) => return Envelope::error(internal(error)),
    };
    if let Some(object) = data.as_object_mut() {
        object.insert("base".to_string(), json!(base_shown));
        object.insert("ours".to_string(), json!(ours_shown));
        object.insert(
            "total_changes".to_string(),
            json!(difference.total_changes()),
        );
    }
    Envelope::success(Some(data))
}

/// `rename` 参数：`{"old": "…", "new": "…"}`（03 §5 的单个 `rename`）。
fn rename_param(args: &Value) -> Result<Option<(String, String)>, Diagnostic> {
    let Some(value) = args.get("rename") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(object) = value.as_object() else {
        return Err(Diagnostic::error(
            codes::MCP_001,
            "参数 `rename` 必须是 `{\"old\": …, \"new\": …}` 对象",
        )
        .with_hint("`{\"rename\": {\"old\": \"http://e/A\", \"new\": \"http://e/B\"}}`"));
    };
    for key in object.keys() {
        if key != "old" && key != "new" {
            return Err(Diagnostic::error(
                codes::MCP_001,
                format!("`rename` 的未知键 `{key}`"),
            )
            .with_hint("`rename` 只接受 `old` 与 `new`"));
        }
    }
    let read = |key: &str| -> Result<String, Diagnostic> {
        match object.get(key) {
            Some(Value::String(text)) => Ok(text.clone()),
            Some(other) => Err(Diagnostic::error(
                codes::MCP_001,
                format!("`rename.{key}` 必须是字符串，实际是 {}", kind_name(other)),
            )),
            None => Err(Diagnostic::error(
                codes::MCP_001,
                format!("`rename` 缺必填键 `{key}`"),
            )
            .with_hint("`rename` 的两个键 `old` / `new` 都是必填")),
        }
    };
    let old = read("old")?;
    let new = read("new")?;
    Ok(Some((old, new)))
}

fn kind_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// 把**一条** Functional Syntax 公理文本解析成 [`Axiom`]。
///
/// 入口层不做语法分析：把公理包进一份最小文档（`Prefix(…)` 原样带上 + 一个临时本体 IRI）
/// 再交给 `onto_owl::syntax`。判定、展开、诊断全部来自库函数（04 AC-30 同源）。
///
/// `label` 只进诊断的 `span.file`，便于用户定位是 `add[1]` 还是 `remove[0]` 写错了。
fn parse_axiom(source: &str, prefixes: &[String], label: &str) -> Result<Axiom, Vec<Diagnostic>> {
    let mut document = String::new();
    for prefix in prefixes {
        document.push_str(prefix.trim());
        document.push('\n');
    }
    document.push_str("Ontology(<urn:onto:mcp:edit>\n");
    document.push_str(source);
    document.push_str("\n)\n");
    let options = ReadOptions {
        require_declared: false,
    };
    let parsed = syntax::read_functional_with_options(&document, label, &options)?;
    if parsed.axioms.len() != 1 {
        return Err(vec![Diagnostic::error(
            codes::MCP_001,
            format!(
                "`{label}` 必须恰好是一条公理，解析出 {} 条",
                parsed.axioms.len()
            ),
        )
        .with_hint("一次只给一条，例如 `SubClassOf(<http://e/A> <http://e/B>)`")]);
    }
    Ok(parsed.axioms.into_iter().next().expect("长度已判为 1"))
}

/// 从源文档里取出 `Prefix(…)` 声明（原样文本，供 [`parse_axiom`] 用）。
///
/// 只是括号配平的**搬运**，不是语法分析：前缀是否合法、能不能展开，全部由库的解析器判。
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
// Ontology → OwlSignature（`onto-render` 的最小签名层）
// ---------------------------------------------------------------------------

/// 把 `onto_owl` 的本体映射成 `onto-render` 的签名层。
///
/// 映射逐条写死，**搬不动就报**（R3/R4）：
///
/// | 公理 | 映射 |
/// |---|---|
/// | `SubClassOf(Atomic, Atomic)` | 一条 `SubClassOf` |
/// | `SubClassOf(匿名, …)` | **不表达**（匿名类没有稳定 IRI，造 ID 就是丢）⇒ `ONTO-EXPORT-001` |
/// | `ObjectPropertyDomain/Range(ObjectProperty(p), Atomic)` | `OwlProperty{kind: Object, domains/ranges}` |
/// | `DataPropertyDomain(DataProperty(p), 类表达式)` | `OwlProperty{kind: Data, domains}` |
/// | `DataPropertyRange(DataProperty(p), DataRange)` | `OwlProperty{kind: Data, ranges = DataRange::key()}` |
/// | `Declaration(Object/Data/AnnotationProperty(p))` | `OwlProperty{kind}`（无 domain/range ⇒ 由视图报「放不进矩阵」） |
///
/// **逆属性**（`ObjectInverseOf(p)` 作 domain/range 主语）不表达：矩阵的行是属性本身，
/// 把 `p⁻` 折成 `p` 就是把两条不同的事实画在一起（属于推理，NG-01）⇒ 报 `ONTO-EXPORT-001`。
///
/// 声明了但没有 `SubClassOf` 的类**不报**：类层次视图的定义域就是 `SubClassOf` 公理
/// （`onto-render` 模块头的「视图作用域」一栏），没有父类不是有损。
fn signature_of(ontology: &Ontology) -> (OwlSignature, Vec<Diagnostic>) {
    let mut signature = OwlSignature::new();
    let mut losses: Vec<Diagnostic> = Vec::new();
    for axiom in &ontology.axioms {
        match &axiom.kind {
            AxiomKind::SubClassOf(subclass, superclass) => {
                match (subclass.as_atomic(), superclass.as_atomic()) {
                    (Some(sub), Some(sup)) => signature
                        .sub_class_of
                        .push(owl_views::SubClassOf::new(sub.clone(), sup.clone())),
                    _ => losses.push(loss(
                        "SubClassOf",
                        &format!("SubClassOf({} {})", subclass.key(), superclass.key()),
                    )),
                }
            }
            AxiomKind::ObjectPropertyDomain(property, filler) => {
                push_property(
                    &mut signature,
                    &mut losses,
                    property,
                    true,
                    filler.as_atomic().cloned(),
                    &format!("ObjectPropertyDomain({} {})", property.key(), filler.key()),
                );
            }
            AxiomKind::ObjectPropertyRange(property, filler) => {
                push_property(
                    &mut signature,
                    &mut losses,
                    property,
                    false,
                    filler.as_atomic().cloned(),
                    &format!("ObjectPropertyRange({} {})", property.key(), filler.key()),
                );
            }
            AxiomKind::DataPropertyDomain(property, filler) => match filler.as_atomic() {
                Some(class) => signature.properties.push(OwlProperty::new(
                    property.clone(),
                    OwlPropertyKind::Data,
                    vec![class.clone()],
                    Vec::<String>::new(),
                )),
                None => losses.push(loss(
                    "DataPropertyDomain",
                    &format!("DataPropertyDomain({property} {})", filler.key()),
                )),
            },
            AxiomKind::DataPropertyRange(property, range) => {
                signature.properties.push(OwlProperty::new(
                    property.clone(),
                    OwlPropertyKind::Data,
                    Vec::<String>::new(),
                    vec![range.key()],
                ));
            }
            AxiomKind::Declaration(entity) => match entity {
                Entity::ObjectProperty(iri) => signature.properties.push(OwlProperty::new(
                    iri.clone(),
                    OwlPropertyKind::Object,
                    Vec::<String>::new(),
                    Vec::<String>::new(),
                )),
                Entity::DataProperty(iri) => signature.properties.push(OwlProperty::new(
                    iri.clone(),
                    OwlPropertyKind::Data,
                    Vec::<String>::new(),
                    Vec::<String>::new(),
                )),
                Entity::AnnotationProperty(iri) => signature.properties.push(OwlProperty::new(
                    iri.clone(),
                    OwlPropertyKind::Annotation,
                    Vec::<String>::new(),
                    Vec::<String>::new(),
                )),
                // 类 / 个体 / 数据类型的声明不构成矩阵的边；类层次只画 `SubClassOf`。
                _ => {}
            },
            _ => {}
        }
    }
    // 有损诊断排序去重：同一形状出现多次时只报一条（确定性，R5）。
    losses.sort_by(|left, right| {
        (&left.code, left.subject.as_deref(), &left.message)
            .cmp(&(&right.code, right.subject.as_deref(), &right.message))
    });
    losses.dedup();
    (signature.normalized(), losses)
}

/// 记一条对象属性的 domain 或 range；逆属性与匿名填充都报有损。
fn push_property(
    signature: &mut OwlSignature,
    losses: &mut Vec<Diagnostic>,
    property: &onto_owl::model::PropertyExpression,
    is_domain: bool,
    filler: Option<String>,
    shown: &str,
) {
    // 逆属性（`p⁻`）不是矩阵的行：把 `p⁻` 折成 `p` 就是把两条不同事实画在一起（推理）。
    if property.is_inverse() {
        losses.push(loss(
            if is_domain {
                "ObjectPropertyDomain(ObjectInverseOf)"
            } else {
                "ObjectPropertyRange(ObjectInverseOf)"
            },
            shown,
        ));
        return;
    }
    let Some(filler) = filler else {
        losses.push(loss(
            if is_domain {
                "ObjectPropertyDomain(匿名)"
            } else {
                "ObjectPropertyRange(匿名)"
            },
            shown,
        ));
        return;
    };
    let (domains, ranges) = if is_domain {
        (vec![filler], Vec::<String>::new())
    } else {
        (Vec::<String>::new(), vec![filler])
    };
    signature.properties.push(OwlProperty::new(
        property.iri().to_string(),
        OwlPropertyKind::Object,
        domains,
        ranges,
    ));
}

fn loss(shape: &str, subject: &str) -> Diagnostic {
    Diagnostic::warning(
        codes::EXPORT_001,
        format!("{shape} 无法落进类层次/属性矩阵视图（视图只表达命名类与命名属性）：{subject}"),
    )
    .with_subject(subject.to_string())
    .with_hint("有损项不静默丢；类表达式本身的判定在 `owl_check` / `owl_profile`")
}

// ---------------------------------------------------------------------------
// 内部
// ---------------------------------------------------------------------------

/// 读一个 OWL 2 本体（Functional Syntax）。
///
/// 返回 `(本体, 相对 --root 的显示路径)`；任何失败都变成**带诊断的信封**（03 §5.6）。
/// 读入解析失败时把**全部**诊断放进 `diagnostics`（不是只取第一条）。
fn read_ontology(
    sandbox: &Sandbox,
    rel: &str,
    require_declared: bool,
) -> Result<(Ontology, String), Envelope> {
    read_ontology_text(sandbox, rel, require_declared)
        .map(|(ontology, shown, _)| (ontology, shown))
}

/// 按**格式**读入（`owl_import` / `owl_export` 的唯一入口）。
///
/// 四种格式各调 `onto_owl` 的对应 `read_*`；入口层不解析任何语法（04 AC-30）。
fn read_ontology_in(
    sandbox: &Sandbox,
    rel: &str,
    format: OwlFormat,
    require_declared: bool,
) -> Result<(Ontology, String, String), Envelope> {
    if format == OwlFormat::Functional {
        // `require_declared` 只对 Functional 有意义（另外三种是图/结构编码，没有「声明」）。
        return read_ontology_text(sandbox, rel, require_declared);
    }
    let (text, shown) = read_source(sandbox, rel)?;
    let parsed = match format {
        OwlFormat::RdfXml => rdfxml::read_rdfxml(&text, &shown),
        OwlFormat::Turtle => turtle::read_turtle(&text, &shown),
        OwlFormat::OwlXml => owlxml::read_owlxml(&text, &shown),
        OwlFormat::Functional => unreachable!("上面已提前返回"),
    };
    match parsed {
        Ok(ontology) => Ok((ontology, shown, text)),
        Err(diagnostics) => Err(Envelope::failure(diagnostics)),
    }
}

/// 读源文件（沙箱 + 大小上限 + UTF-8），返回 `(文本, 相对 --root 的显示路径)`。
fn read_source(sandbox: &Sandbox, rel: &str) -> Result<(String, String), Envelope> {
    let path = sandbox
        .input(rel)
        .map_err(|error| Envelope::error(error.into_diagnostic()))?;
    let shown = sandbox.display(&path);
    let bytes = fs::read(&path).map_err(|error| {
        Envelope::error(
            OntoError::io(format!("读文件 {shown} 失败: {error}"))
                .with_hint("路径相对 --root 解析")
                .into_diagnostic(),
        )
    })?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(Envelope::error(
            Diagnostic::error(
                codes::LIMIT_001,
                format!("输入 {} 字节，超过上限 {MAX_INPUT_BYTES} 字节", bytes.len()),
            )
            .with_hint("拆分本体，或用 `--root` 指到更贴近的目录"),
        ));
    }
    let text = String::from_utf8(bytes).map_err(|_| {
        Envelope::error(
            OntoError::io(format!("读文件 {shown} 失败: 不是合法 UTF-8"))
                .with_hint("OWL 2 文档必须是 UTF-8 文本；路径相对 --root 解析")
                .into_diagnostic(),
        )
    })?;
    Ok((text, shown))
}

/// 同 [`read_ontology`]，但把源文本一并返回（`owl_edit` 要把它里的 `Prefix(…)` 带给解析器）。
fn read_ontology_text(
    sandbox: &Sandbox,
    rel: &str,
    require_declared: bool,
) -> Result<(Ontology, String, String), Envelope> {
    let (text, shown) = read_source(sandbox, rel)?;
    let options = ReadOptions { require_declared };
    match syntax::read_functional_with_options(&text, &shown, &options) {
        Ok(ontology) => Ok((ontology, shown, text)),
        Err(diagnostics) => Err(Envelope::failure(diagnostics)),
    }
}

/// 按格式写出（`owl_export` 的唯一出口）。失败时**不产生半份产物**（各库函数已保证）。
fn write_ontology_string(
    ontology: &Ontology,
    format: OwlFormat,
) -> Result<String, Vec<Diagnostic>> {
    match format {
        OwlFormat::Functional => syntax::write_functional_string(ontology),
        OwlFormat::RdfXml => rdfxml::write_rdfxml_string(ontology),
        OwlFormat::Turtle => turtle::write_turtle_string(ontology),
        OwlFormat::OwlXml => owlxml::write_owlxml_string(ontology),
    }
}

/// 格式白名单：**未知格式报 `ONTO-MCP-001` 并列出可用格式**，不回退到 `functional`。
///
/// 回退是最坏的静默失败：调用方给了 `rdfxml`，拿到 0 字节错误的 `PARSE-001` 洪流
/// 或（更糟）一个「成功」的 Functional 产物，而它以为自己拿到了 RDF/XML。
fn check_format(tool: &str, format: &str) -> Result<OwlFormat, Diagnostic> {
    match OwlFormat::parse(format) {
        Some(parsed) => Ok(parsed),
        None => Err(Diagnostic::error(
            codes::MCP_001,
            format!(
                "`{tool}` 不认识 format `{format}`；可用格式：{}",
                OWL_FORMATS.join(" / ")
            ),
        )
        .with_subject(format.to_string())
        .with_hint(r#"`{"format": "rdfxml"}`；省略 `format` 等价于 `functional`"#)),
    }
}

/// 按路径扩展名判格式（03 §2.2；与 `onto_cli::owl::Format::from_path` 同一张表）。
///
/// 认不出的扩展名/无扩展名 ⇒ `Functional`：这是唯一不会把两个 RDF 语法互相误认的选择
/// （猜 RDF 侧只会得到一串 `PARSE-001`）。CLI 的 `owl export` 源侧用的是同一条兜底。
fn infer_format(rel: &str) -> OwlFormat {
    let name = rel.rsplit(['/', '\\']).next().unwrap_or(rel);
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());
    match ext.as_deref() {
        Some("owl") | Some("rdfxml") | Some("rdf") | Some("xml") => OwlFormat::RdfXml,
        Some("ttl") | Some("turtle") => OwlFormat::Turtle,
        Some("owx") | Some("owlxml") => OwlFormat::OwlXml,
        _ => OwlFormat::Functional,
    }
}

fn internal(error: serde_json::Error) -> Diagnostic {
    Diagnostic::error(
        codes::INTERNAL_001,
        format!("OWL 结果序列化失败: {error}"),
    )
    .with_hint("这是实现缺陷：模型只含可序列化字段")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 四种格式都放行且分派到库函数() {
        for name in OWL_FORMATS {
            let parsed = check_format("owl_import", name).expect(name);
            assert_eq!(parsed.as_str(), name, "规范名必须回环");
            assert_eq!(OwlFormat::parse(name), Some(parsed));
        }
        // 四个规范名恰好四条（集合相等，不是 ≥4）
        assert_eq!(OWL_FORMATS.len(), 4);
        assert_eq!(
            OwlFormat::parse("FUNCTIONAL"),
            Some(OwlFormat::Functional),
            "大小写不敏感"
        );
        assert_eq!(
            OwlFormat::parse(" turtle "),
            Some(OwlFormat::Turtle),
            "两端空白不影响（与 CLI 的 parse 同口径）"
        );
    }

    #[test]
    fn 未知格式报_mcp_001_并列出四种可用格式且不回退() {
        for format in ["jsonld", "n3", "owx", "ttl", "owl", "", "function", "turtle2"] {
            let diagnostic = check_format("owl_import", format).unwrap_err();
            assert_eq!(diagnostic.code, codes::MCP_001, "{format}");
            let message = &diagnostic.message;
            for name in OWL_FORMATS {
                assert!(message.contains(name), "必须列出 `{name}`：{message}");
            }
            assert!(
                diagnostic.hint.is_some(),
                "拒绝必须给下一步：{format}"
            );
            assert!(
                OwlFormat::parse(format).is_none(),
                "未在 OWL_FORMATS 里的写法不得被当成格式：{format}"
            );
        }
    }

    #[test]
    fn 视图取值域与_render_的解析一致() {
        for name in OWL_VIEWS {
            assert!(OwlView::parse(name).is_some(), "{name} 必须可解析");
        }
        assert!(OwlView::parse("schema").is_none(), "内核 View 名不得混进 OWL 视图");
    }

    #[test]
    fn 默认扩展名四种各一个且未知根本走不到() {
        assert_eq!(OwlFormat::Functional.extension(), "ofn");
        assert_eq!(OwlFormat::RdfXml.extension(), "owl");
        assert_eq!(OwlFormat::Turtle.extension(), "ttl");
        assert_eq!(OwlFormat::OwlXml.extension(), "owx");
        // 没有 `unknown` 分支：未知格式在 `check_format` 就报码，不会拿到一个默认扩展名。
        assert!(OWL_FORMATS.iter().all(|name| switch_extension(name).is_some()));
    }

    #[test]
    fn 扩展名推断与格式表一一对应() {
        // 每种格式的默认扩展名，读入侧都要能认回同一个格式（往返不靠人脑翻译）
        for name in OWL_FORMATS {
            let format = OwlFormat::parse(name).expect(name);
            let path = format!("models/m.{}", format.extension());
            assert_eq!(infer_format(&path), format, "{path}");
        }
        // 常见同义扩展名
        assert_eq!(infer_format("a/b/x.owl"), OwlFormat::RdfXml);
        assert_eq!(infer_format("a/b/x.rdfxml"), OwlFormat::RdfXml);
        assert_eq!(infer_format("a/b/x.ttl"), OwlFormat::Turtle);
        assert_eq!(infer_format("a/b/x.owlxml"), OwlFormat::OwlXml);
        assert_eq!(infer_format("x.OFN"), OwlFormat::Functional);
        assert_eq!(infer_format("x.OFN"), OwlFormat::Functional, "大小写不敏感");
        // 无扩展名/未知扩展名 ⇒ functional（与 CLI `owl export` 的源侧兜底同口径）
        assert_eq!(infer_format("noext"), OwlFormat::Functional);
        assert_eq!(infer_format("a/b/x.jsonld"), OwlFormat::Functional);
    }

    /// 辅助：确认每个规范名都能映射到扩展名（不经过 `parse` 以外的路径）。
    fn switch_extension(name: &str) -> Option<&'static str> {
        OwlFormat::parse(name).map(OwlFormat::extension)
    }
}
