//! OWL 2 的七个 MCP 工具（03 §5「OWL 2 七工具」、02 §19.7 双入口、04 AC-30 同源）。
//!
//! ## 同源（AC-30）—— 本模块最重要的约束
//!
//! 七个工具都**只调 `onto_owl` / `onto_render` 的公开库函数**，一行结构检查都不在这里重写：
//!
//! | 工具 | 唯一依赖的库函数 |
//! |---|---|
//! | `owl_import` | `onto_owl::syntax::read_functional_with_options` |
//! | `owl_export` | 上面 + `onto_owl::syntax::write_functional_string` |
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
//! ## 支持面（如实）
//!
//! 序列化格式只接 `functional`：`rdfxml` / `turtle` 的实现属 `@owl-rdf` 的 brief #295，
//! 尚未合入。本模块**显式拒绝**另外两种（`ONTO-MCP-001` + hint），不静默换成别的格式
//! （R4「丢弃必报」的反面：能力缺失也必须报，不许假装成功）。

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
use onto_render::owl_views::{self, OwlProperty, OwlPropertyKind, OwlSignature, OwlView};

use crate::sandbox::Sandbox;
use crate::session::{Params, MAX_EXPORT_BYTES, MAX_INPUT_BYTES};
use crate::sha256;

/// 本版本 MCP 侧支持的 OWL 序列化格式（`rdfxml`/`turtle` 待 `@owl-rdf` #295 合入）。
pub const OWL_FORMATS: [&str; 1] = ["functional"];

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
    let format = match params.string("format") {
        Ok(value) => value.unwrap_or_else(|| OWL_FORMATS[0].to_string()),
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["path", "format"]) {
        return Envelope::error(diagnostic);
    }
    if let Err(diagnostic) = check_format("owl_import", &format) {
        return Envelope::error(diagnostic);
    }

    let (ontology, shown) = match read_ontology(sandbox, &path, true) {
        Ok(pair) => pair,
        Err(envelope) => return envelope,
    };
    let mut data = match serde_json::to_value(ontology.summary()) {
        Ok(value) => value,
        Err(error) => return Envelope::error(internal(error)),
    };
    if let Some(object) = data.as_object_mut() {
        object.insert("path".to_string(), json!(shown));
        object.insert("format".to_string(), json!(format));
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
    let format = match params.string("format") {
        Ok(value) => value.unwrap_or_else(|| OWL_FORMATS[0].to_string()),
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    let out = match params.string("out") {
        Ok(value) => value,
        Err(diagnostic) => return Envelope::error(diagnostic),
    };
    if let Err(diagnostic) = params.reject_unknown(&["path", "format", "out"]) {
        return Envelope::error(diagnostic);
    }
    if let Err(diagnostic) = check_format("owl_export", &format) {
        return Envelope::error(diagnostic);
    }

    let (ontology, shown) = match read_ontology(sandbox, &path, true) {
        Ok(pair) => pair,
        Err(envelope) => return envelope,
    };
    let text = match syntax::write_functional_string(&ontology) {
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
    let out_rel = out.unwrap_or_else(|| format!("out/model.{}", extension(&format)));
    let target = match sandbox.output(&out_rel) {
        Ok(path) => path,
        Err(error) => return Envelope::error(error.into_diagnostic()),
    };
    if let Err(error) = atomic_write(&target, &bytes) {
        return Envelope::error(error.into_diagnostic());
    }
    Envelope::success(Some(json!({
        "path": shown,
        "format": format,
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

/// 同 [`read_ontology`]，但把源文本一并返回（`owl_edit` 要把它里的 `Prefix(…)` 带给解析器）。
fn read_ontology_text(
    sandbox: &Sandbox,
    rel: &str,
    require_declared: bool,
) -> Result<(Ontology, String, String), Envelope> {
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
                .with_hint("OWL 2 Functional Syntax 必须是 UTF-8 文本")
                .into_diagnostic(),
        )
    })?;
    let options = ReadOptions { require_declared };
    match syntax::read_functional_with_options(&text, &shown, &options) {
        Ok(ontology) => Ok((ontology, shown, text)),
        Err(diagnostics) => Err(Envelope::failure(diagnostics)),
    }
}

/// 本版本只支持 `functional`；别的格式**显式拒绝**（能力缺失也要报）。
fn check_format(tool: &str, format: &str) -> Result<(), Diagnostic> {
    if OWL_FORMATS.contains(&format) {
        return Ok(());
    }
    Err(
        Diagnostic::error(
            codes::MCP_001,
            format!(
                "本版本 MCP `{tool}` 只支持 `{}`，收到 `{format}`",
                OWL_FORMATS.join(" / ")
            ),
        )
        .with_hint("rdfxml / turtle 由 @owl-rdf 的 brief #295 落地后接入；现在拒绝而不是换格式写"),
    )
}

/// 格式 → 默认扩展名（与 `onto export` 的 `out/model.<ext>` 惯例一致）。
fn extension(format: &str) -> &'static str {
    match format {
        "rdfxml" => "owl",
        "turtle" => "ttl",
        _ => "ofn",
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
    fn 只支持_functional_且别的格式显式拒绝() {
        assert!(check_format("owl_import", "functional").is_ok());
        for format in ["rdfxml", "turtle", "jsonld", ""] {
            let diagnostic = check_format("owl_import", format).unwrap_err();
            assert_eq!(diagnostic.code, codes::MCP_001, "{format}");
            assert!(diagnostic.hint.is_some(), "拒绝必须给下一步：{format}");
        }
    }

    #[test]
    fn 视图取值域与_render_的解析一致() {
        for name in OWL_VIEWS {
            assert!(OwlView::parse(name).is_some(), "{name} 必须可解析");
        }
        assert!(OwlView::parse("schema").is_none(), "内核 View 名不得混进 OWL 视图");
        assert_eq!(extension("functional"), "ofn");
        assert_eq!(extension("rdfxml"), "owl");
        assert_eq!(extension("turtle"), "ttl");
    }

    #[test]
    fn 默认扩展名对_unknown_不撒谎() {
        // 未知格式不会走到这里（`check_format` 先拒），但函数本身仍要确定性。
        assert_eq!(extension("bogus"), "ofn");
    }
}
