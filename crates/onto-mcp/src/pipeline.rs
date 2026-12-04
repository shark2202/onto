//! 检查管线：源文本 → 诊断（02-设计.md §5.2 的固定顺序）。
//!
//! 顺序（与本模块的 `extend` 顺序一一对应，输出因此确定）：
//!
//! 1. `onto_lang::parse`（词法 → 语法 → 名称解析 → 类型检查）
//! 2. 有 `ONTO-PARSE-001` 就**停**：不硬往下走，避免级联诊断把第一现场埋掉
//! 3. `to_schema` / `to_graph`（结构层、实例层降级，含全部已知有损项）
//! 4. `constraints::check_schema`（schema 自身合法）
//! 5. `constraints::check_graph_with_properties`（实例 → 结构 → 时间）
//! 6. `evidence::check_evidence`（已验证断言必须有证据）
//!
//! 与 `onto-cli::pipeline` 是同一条契约的两份实现：MCP 与 CLI 必须同源同判据
//! （G-05「同一模型在 CLI 与 MCP 下行为一致」），但 `crates/onto-cli/**` 是别人的
//! OWN（R1），且 `[[bin]]` crate 不能被依赖，所以这里按同一顺序重写一遍。
//! 两边任一处改动都必须同步，否则 G-05 破。

use onto_core::api::{codes, Diagnostic};
use onto_core::constraints;
use onto_core::evidence;
use onto_core::graph::Graph;
use onto_core::schema::{PropertyDef, Schema};
use onto_lang::lower;

/// 一条源文件跑完管线的结果。
pub struct Checked {
    pub graph: Graph,
    pub diagnostics: Vec<Diagnostic>,
}

/// 跑完整管线。`Err` = 语法阶段失败（只有解析诊断，没有 schema/graph）。
pub fn check_source(src: &str, file: &str, strict: bool) -> Result<Checked, Vec<Diagnostic>> {
    let (ast, mut diagnostics) = onto_lang::parse(src, file);
    if diagnostics.iter().any(|d| d.code == codes::PARSE_001) {
        return Err(escalate(diagnostics, strict));
    }

    // `parse()` 内部已经跑过 resolver::resolve（同一 AST ⇒ 同一诊断），这里只为拿
    // `Symbols`；把它的诊断再报一遍就是重复，故丢弃（信息没丢）。
    let (symbols, _) = onto_lang::resolver::resolve(&ast);

    let (schema, schema_diags) = lower::to_schema(&ast, &symbols);
    diagnostics.extend(schema_diags);
    let (graph, graph_diags) = lower::to_graph(&ast, &symbols, &schema);
    diagnostics.extend(graph_diags);

    // 与 CLI 同一条过渡接线：`lower::to_schema` 尚未把 PropertyDef 塞进 `Schema` 时，
    // 用同一份 `to_properties` 产物从扩展入口补上（必填/类型/枚举/范围/字段唯一
    // 五类检查都靠它）。`to_properties` 的诊断已由 `to_schema` 上报过，丢弃不算丢信息。
    let properties = declared_properties(&ast, &symbols, &schema);
    diagnostics.extend(check_structures(&graph, &schema, &properties));

    Ok(Checked {
        graph,
        diagnostics: escalate(diagnostics, strict),
    })
}

/// 对**已有**图跑检查（`inspect --lint` 从快照重建时走这里）。
pub fn check_graph_only(graph: &Graph, strict: bool) -> Checked {
    let schema = graph.schema().clone();
    let properties = registered_properties(&schema);
    let diagnostics = escalate(check_structures(graph, &schema, &properties), strict);
    Checked {
        graph: graph.clone(),
        diagnostics,
    }
}

fn declared_properties(
    ast: &onto_lang::Ast,
    symbols: &onto_lang::Symbols,
    schema: &Schema,
) -> Vec<PropertyDef> {
    if schema.property_count() > 0 {
        registered_properties(schema)
    } else {
        lower::to_properties(ast, symbols).0
    }
}

fn registered_properties(schema: &Schema) -> Vec<PropertyDef> {
    schema.properties().cloned().collect()
}

fn check_structures(
    graph: &Graph,
    schema: &Schema,
    properties: &[PropertyDef],
) -> Vec<Diagnostic> {
    let mut out = constraints::check_schema(schema);
    out.extend(constraints::check_graph_with_properties(
        graph, schema, properties,
    ));
    out.extend(evidence::check_evidence(graph));
    out
}

fn escalate(diagnostics: Vec<Diagnostic>, strict: bool) -> Vec<Diagnostic> {
    if strict {
        diagnostics.into_iter().map(Diagnostic::escalated).collect()
    } else {
        diagnostics
    }
}
