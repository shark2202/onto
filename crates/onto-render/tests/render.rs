//! `onto-render` 的验收用例（brief #186 的 DONE 五条 + 04 AC-09/AC-17）。
//!
//! 覆盖策略：**每条确定性断言都写成"两次运行字节相同"**，而不是"看起来一样"；
//! 每条有损路径都断言"诊断确实出现且带 subject"，避免"静默丢"复活。
//!
//! 样本来源两类：
//! - `tests/fixtures/valid/*.onto`（AC-09/AC-17 点名的样本，经 onto-lang 前端降级成 `Graph`）；
//! - 用例内手搭的 `Schema`/`Graph`（上限、环、截断、未声明端点这些样本不适合进 fixtures）。

use std::collections::BTreeMap;

use onto_core::api::{codes, Severity, View};
use onto_core::graph::{Entity, Graph, RelationInstance};
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, DataType, Namespace, PropertyDef, RelationDef,
    Schema, TypeDef, TypeKind,
};
use onto_render::{escape, project, Format, Limits, Projection, Render};

// ---------------------------------------------------------------------------
// 样本
// ---------------------------------------------------------------------------

/// 用 onto-lang 前端把 `tests/fixtures/valid/<name>` 降级成图。
fn fixture(name: &str) -> Graph {
    let path = format!(
        "{}/../../tests/fixtures/valid/{}",
        env!("CARGO_MANIFEST_DIR"),
        name
    );
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("读 {path} 失败: {e}"));
    let (ast, _) = onto_lang::parse(&src, name);
    let (symbols, _) = onto_lang::resolver::resolve(&ast);
    let (schema, _) = onto_lang::lower::to_schema(&ast, &symbols);
    let (graph, _) = onto_lang::lower::to_graph(&ast, &symbols, &schema);
    graph
}

/// 手搭 schema：Device/Station/Alarm 三个实体类型 + 两条关系 + 若干属性。
fn demo_schema() -> Schema {
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "https://example.invalid/pv/"));
    for (id, name) in [
        ("pv:Device", "Device"),
        ("pv:Station", "Station"),
        ("pv:Alarm", "Alarm"),
    ] {
        schema.add_type(TypeDef::new(id, name, TypeKind::Entity));
    }
    for (id, owner, name) in [
        ("pv:Device.sn", "pv:Device", "sn"),
        ("pv:Device.station", "pv:Device", "station"),
        ("pv:Station.code", "pv:Station", "code"),
    ] {
        schema.add_property(PropertyDef::new(id, owner, name, DataType::String));
    }
    let mut located_at = RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
    located_at.src_card = Cardinality::parse("1..1").unwrap();
    located_at.dst_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(located_at);
    let mut raises = RelationDef::new("pv:raises", "raises", "pv:Device", "pv:Alarm");
    raises.src_card = Cardinality::parse("0..*").unwrap();
    raises.dst_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(raises);
    schema
}

/// 手搭小图：Device/Station 各一个 + 一条关系。
fn demo_graph(schema: &Schema) -> Graph {
    let mut graph = Graph::new(schema.clone());
    graph
        .add_entity(Entity::with_key("pv", "Station", "ST-001"))
        .unwrap();
    graph
        .add_entity(Entity::with_key("pv", "Device", "INV-001"))
        .unwrap();
    graph
        .add_relation(RelationInstance::new(
            "pv:located_at@pv:Device/INV-001->pv:Station/ST-001",
            "located_at",
            "pv:Device/INV-001",
            "pv:Station/ST-001",
        ))
        .unwrap();
    graph
}

fn render(graph: &Graph, view: View, format: Format) -> Render {
    onto_render::render(graph, view, format).unwrap_or_else(|d| panic!("渲染失败: {d:?}"))
}

fn kinds(projection: &Projection) -> BTreeMap<&'static str, usize> {
    let mut out = BTreeMap::new();
    for node in &projection.nodes {
        *out.entry(node.kind).or_default() += 1;
    }
    out
}

fn node<'a>(projection: &'a Projection, id: &str) -> &'a onto_render::RenderNode {
    projection
        .nodes
        .iter()
        .find(|node| node.id == id)
        .unwrap_or_else(|| panic!("缺少节点 {id}；实际有 {:?}", projection.nodes.iter().map(|n| &n.id).collect::<Vec<_>>()))
}

// ---------------------------------------------------------------------------
// 结构检查：不引入 XML 解析依赖，但也不是"看着像"
// ---------------------------------------------------------------------------

/// 检查 SVG 的标签配对与自闭合形态，并确认所有坐标都是整数。
fn assert_svg_wellformed(body: &str) {
    assert!(body.starts_with("<svg "), "SVG 必须以 <svg 开头");
    assert!(body.ends_with("</svg>\n"), "SVG 必须以 </svg> + 换行结尾");
    let opens = body.matches("<g ").count();
    let closes = body.matches("</g>").count();
    assert_eq!(opens, closes, "<g> 与 </g> 数量必须相等");
    for (open, close) in [
        ("<defs>", "</defs>"),
        ("<style>", "</style>"),
        ("<title>", "</title>"),
        ("<desc>", "</desc>"),
        ("<marker ", "</marker>"),
    ] {
        assert_eq!(
            body.matches(open).count(),
            body.matches(close).count(),
            "{open} 与 {close} 数量必须相等"
        );
    }
    for line in body.lines() {
        if line.starts_with("<line ") || line.starts_with("<rect ") || line.starts_with("<path ") {
            assert!(line.ends_with(" />"), "自闭合元素必须自闭合: {line}");
        }
        if line.starts_with("<text ") {
            assert!(line.ends_with("</text>"), "文本元素必须闭合: {line}");
        }
        // 所有 & 必须是实体引用，裸 & 会让 XML 解析器拒绝整份文档。
        let mut rest = line;
        while let Some(pos) = rest.find('&') {
            let tail = &rest[pos + 1..];
            assert!(
                ["amp;", "lt;", "gt;", "quot;", "apos;"]
                    .iter()
                    .any(|entity| tail.starts_with(entity)),
                "非法裸 & : {line}"
            );
            rest = tail;
        }
    }
}

/// 抽出所有 `x=`/`y=`/`width=`/`height=`/`viewBox` 里的数字，断言它们都是整数。
fn assert_svg_integer_geometry(body: &str) {
    for (key, rest) in body.split('=').zip(body.split('=').skip(1)) {
        let key = key.rsplit(' ').next().unwrap_or("").trim();
        if !matches!(key, "x" | "y" | "width" | "height") {
            continue;
        }
        let rest = rest.trim_start_matches('"');
        let value = rest.split('"').next().unwrap_or("");
        for part in value.split(' ') {
            if part.is_empty() {
                continue;
            }
            assert!(
                part.parse::<i32>().is_ok(),
                "{key} 必须是整数坐标，实际 {part:?}"
            );
        }
    }
    // viewBox 也必须是四个整数。
    for line in body.lines().filter(|line| line.starts_with("<svg ")) {
        let view_box = line
            .split("viewBox=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("SVG 必须有 viewBox");
        let parts: Vec<&str> = view_box.split(' ').collect();
        assert_eq!(parts.len(), 4, "viewBox 必须四个数: {view_box}");
        for part in parts {
            assert!(part.parse::<i32>().is_ok(), "viewBox 必须是整数: {part}");
        }
    }
}

/// Mermaid 结构：注释头 + `flowchart LR` + 每节点一行 + 每边一行 + 合法 id。
fn assert_mermaid_wellformed(body: &str, render: &Render) {
    let lines: Vec<&str> = body.lines().collect();
    assert!(lines[0].starts_with("%% onto render | view="), "缺头部标记");
    assert!(
        lines.iter().any(|line| *line == "flowchart LR"),
        "缺 flowchart LR"
    );
    let node_lines: Vec<&&str> = lines.iter().filter(|line| line.contains("[\"")).collect();
    let edge_lines: Vec<&&str> = lines.iter().filter(|line| line.contains(" -->|\"")).collect();
    assert_eq!(node_lines.len(), render.stats.nodes, "Mermaid 节点行数");
    assert_eq!(edge_lines.len(), render.stats.edges, "Mermaid 边行数");
    for line in node_lines {
        let id = line.trim().split('[').next().unwrap_or("");
        assert!(
            id.starts_with("n_") && id.len() == 34 && id[2..].chars().all(|c| c.is_ascii_hexdigit()),
            "Mermaid 节点 id 必须由稳定标识派生: {id}"
        );
    }
}

// ---------------------------------------------------------------------------
// 1-5：五个视图各自的投影内容（"节点/边数量符合预期"）
// ---------------------------------------------------------------------------

#[test]
fn schema_view_projects_types_properties_relations() {
    let graph = fixture("pv.onto");
    let projection = project(&graph, View::Schema);

    // pv.onto：3 个类型 + 11 个属性 = 14 节点；11 条属性归属 + 2 条关系签名 = 13 边。
    assert_eq!(kinds(&projection), BTreeMap::from([("type", 3), ("property", 11)]));
    assert_eq!(projection.edges.len(), 13);
    assert!(projection.notes.is_empty(), "干净样本不该有有损诊断");

    let device = node(&projection, "pv:Device");
    assert_eq!(device.kind, "type");
    assert!(
        device.detail.iter().any(|line| line == "properties: 5"),
        "Device 有 5 个属性: {:?}",
        device.detail
    );
    assert!(projection.nodes.iter().any(|n| n.kind == "property" && n.label == "Device.sn"));
    assert!(
        projection
            .edges
            .iter()
            .any(|e| e.from == "pv:Device" && e.to == "pv:Station" && e.label.contains("located_at")),
        "关系签名必须成为类型之间的边"
    );
}

#[test]
fn instance_view_projects_entities_and_relations() {
    let graph = fixture("pv.onto");
    let projection = project(&graph, View::Instance);

    assert_eq!(kinds(&projection), BTreeMap::from([("entity", 3)]));
    assert_eq!(projection.edges.len(), 2);
    let labels: Vec<&str> = projection.edges.iter().map(|e| e.label.as_str()).collect();
    assert!(labels.iter().any(|label| label.starts_with("located_at")));
    assert!(labels.iter().any(|label| label.starts_with("raises")));

    let device = node(&projection, "pv:Device/INV-001");
    // 标签 = 去掉命名空间前缀的稳定标识（`pv:Device/INV-001` → `Device/INV-001`）。
    assert_eq!(device.label, "Device/INV-001");
    assert!(device.detail.iter().any(|line| line == "type: pv:Device"));
    assert!(device.detail.iter().any(|line| line.starts_with("station = ")));
}

#[test]
fn evidence_view_renders_assertions_evidence_and_uncovered_status() {
    let graph = fixture("assertions.onto");
    let projection = project(&graph, View::Evidence);

    // 2 条断言 + 1 个断言主体 + 1 个证据 = 4 节点；2 条 asserts + 1 条 evidenced_by = 3 边。
    assert_eq!(
        kinds(&projection),
        BTreeMap::from([("assertion", 2), ("subject", 1), ("evidence", 1)])
    );
    assert_eq!(projection.edges.len(), 3);

    let assertions: Vec<&onto_render::RenderNode> = projection
        .nodes
        .iter()
        .filter(|node| node.kind == "assertion")
        .collect();
    // 带证据的那条：status verified + evidenced_by；缺证据的那条必须显式写 "evidence: none"。
    assert!(assertions.iter().any(|node| node
        .detail
        .iter()
        .any(|line| line == "status: verified")));
    assert!(
        assertions
            .iter()
            .any(|node| node.detail.iter().any(|line| line == "evidence: none")),
        "无证据的断言必须显式标注，不能只是少一条边"
    );
    assert!(projection
        .edges
        .iter()
        .any(|edge| edge.label == "evidenced_by"));
}

#[test]
fn state_view_groups_statuses_by_type() {
    let graph = fixture("evidence-ok.onto");
    let projection = project(&graph, View::State);

    assert_eq!(kinds(&projection), BTreeMap::from([("status", 1), ("type", 1)]));
    assert_eq!(projection.edges.len(), 1);
    let status = projection
        .nodes
        .iter()
        .find(|node| node.kind == "status")
        .expect("必须有状态节点");
    assert_eq!(status.label, "verified");
    assert!(status.detail.iter().any(|line| line == "type: pv:Station"));
    assert!(status.detail.iter().any(|line| line == "entities: 1"));

    // 没有 @status 的模型：state 视图为空（视图作用域，不是丢弃，见 lib.rs 的边界表）。
    let pv = fixture("pv.onto");
    assert_eq!(project(&pv, View::State).nodes.len(), 0);
}

#[test]
fn impact_view_computes_dependents() {
    let graph = fixture("pv.onto");
    let projection = project(&graph, View::Impact);

    // 3 类型 + 11 属性 + 2 关系签名 = 16 节点；11 declared_in + 4 src/dst = 15 边。
    assert_eq!(projection.nodes.len(), 16);
    assert_eq!(projection.edges.len(), 15);
    assert!(projection
        .nodes
        .iter()
        .all(|node| node.detail.iter().any(|line| line.starts_with("dependents: "))));

    // 独立的计数口径：改 Device 会波及 5 个属性 + 2 条关系的源端 = 7。
    let expected = 5 + 2;
    let device = node(&projection, "pv:Device");
    assert!(
        device.detail.contains(&format!("dependents: {expected}")),
        "Device 的影响面应为 {expected}: {:?}",
        device.detail
    );
}

// ---------------------------------------------------------------------------
// 6-8：确定性与"无时间戳 / 无绝对路径 / 无浮点"（AC-09 / AC-17）
// ---------------------------------------------------------------------------

#[test]
fn five_views_two_formats_are_byte_identical_across_runs() {
    for name in ["pv.onto", "assertions.onto", "evidence-ok.onto"] {
        let graph = fixture(name);
        for view in [
            View::Schema,
            View::Instance,
            View::Evidence,
            View::State,
            View::Impact,
        ] {
            let mut stats = None;
            for format in [Format::Svg, Format::Mermaid] {
                let first = render(&graph, view, format);
                let second = render(&graph, view, format);
                assert_eq!(
                    first.body, second.body,
                    "{name} / {} / {} 两次渲染字节不同",
                    view.as_str(),
                    format.as_str()
                );
                assert!(first.body.ends_with('\n'), "必须以单个换行结尾");
                assert!(!first.body.contains('\r'), "只允许 \\n 行分隔");
                if format == Format::Svg {
                    assert_svg_wellformed(&first.body);
                } else {
                    assert_mermaid_wellformed(&first.body, &first);
                }
                // 两种格式必须说同一张图：统计量逐项相等。
                match stats {
                    None => stats = Some(first.stats),
                    Some(expected) => assert_eq!(first.stats, expected, "两种格式的图规模必须一致"),
                }
            }
        }
    }
}

#[test]
fn svg_element_ids_are_derived_from_stable_identifiers() {
    let graph = fixture("pv.onto");
    let projection = project(&graph, View::Schema);
    let render = render(&graph, View::Schema, Format::Svg);

    let mut seen = std::collections::BTreeSet::new();
    for node in &projection.nodes {
        let id = escape::stable_element_id("n", &node.id);
        assert!(
            render.body.contains(&format!("<g id=\"{id}\"")),
            "节点 {} 的 SVG id 必须由稳定标识派生: {id}",
            node.id
        );
        assert!(seen.insert(id), "SVG 元素 id 必须唯一");
    }
    assert_eq!(
        render.body.matches("<g id=\"n-").count(),
        projection.nodes.len(),
        "每个投影节点恰好一个 <g>"
    );
    // 反证：不是自增序号（"1","2",… 这样的 id 一律不该出现）。
    assert!(!render.body.contains("<g id=\"1\""));
}

#[test]
fn output_has_no_absolute_path_no_timestamp_no_float() {
    let graph = fixture("pv.onto");
    for view in [View::Schema, View::Instance, View::Evidence, View::State, View::Impact] {
        for format in [Format::Svg, Format::Mermaid] {
            let body = render(&graph, view, format).body;
            for forbidden in [
                env!("CARGO_MANIFEST_DIR"),
                "/Users/",
                "/home/",
                "target/debug",
                "target/release",
            ] {
                assert!(
                    !body.contains(forbidden),
                    "产物不得含绝对路径 {forbidden}（{} / {}）",
                    view.as_str(),
                    format.as_str()
                );
            }
            // 时间戳的两种常见形态：ISO 时刻（`T12:`）与日期（`2026-`）。
            assert!(!body.contains("T00:"), "产物不得含时间戳");
            assert!(!body.contains("T12:"), "产物不得含时间戳");
            if format == Format::Svg {
                assert_svg_integer_geometry(&body);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 9-11：规模上限（ONTO-LIMIT-001）与明细截断（ONTO-EXPORT-001）
// ---------------------------------------------------------------------------

#[test]
fn node_limit_is_refused_without_truncation() {
    let schema = demo_schema();
    let graph = demo_graph(&schema);
    let error = onto_render::render_with_limits(
        &graph,
        View::Instance,
        Format::Svg,
        Limits::new(1, 5000, 8),
    )
    .expect_err("节点超限必须拒绝渲染");
    assert_eq!(error.code, codes::LIMIT_001);
    assert_eq!(error.severity, Severity::Error);
    assert!(error.message.contains('2'), "报出实际规模: {}", error.message);
    assert!(error.hint.is_some(), "超限诊断必须给下一步动作");

    // 默认上限下同一图正常渲染：拒绝的是"超限"，不是"有节点"。
    let ok = render(&graph, View::Instance, Format::Svg);
    assert_eq!(ok.stats.nodes, 2);
}

#[test]
fn edge_limit_is_refused_not_truncated() {
    let schema = demo_schema();
    let graph = demo_graph(&schema);
    let error = onto_render::render_with_limits(
        &graph,
        View::Instance,
        Format::Mermaid,
        Limits::new(2000, 0, 8),
    )
    .expect_err("边超限必须拒绝渲染");
    assert_eq!(error.code, codes::LIMIT_001);
    assert!(error.message.contains("渲染边"), "{}", error.message);
}

#[test]
fn detail_truncation_is_reported_with_subject() {
    let schema = demo_schema();
    let mut graph = demo_graph(&schema);
    let mut entity = Entity::with_key("pv", "Alarm", "AL-001");
    for index in 0..12 {
        entity
            .properties
            .insert(format!("p{index:02}"), serde_json::json!(index));
    }
    graph.add_entity(entity).unwrap();

    // 上限 4 行：节点明细被截断，且**每一处截断都报一条 ONTO-EXPORT-001**。
    let truncated_render = onto_render::render_with_limits(
        &graph,
        View::Instance,
        Format::Svg,
        Limits::new(2000, 5000, 4),
    )
    .unwrap();
    let projection = project(&graph, View::Instance);
    let alarm = node(&projection, "pv:Alarm/AL-001");
    // type + key + 12 个属性 = 14 行；投影阶段完整，截断只发生在序列化前。
    assert_eq!(alarm.detail.len(), 14, "投影阶段是完整的");

    assert_eq!(truncated_render.stats.nodes, 3);
    let truncated = truncated_render
        .diagnostics
        .iter()
        .find(|d| d.code == codes::EXPORT_001)
        .expect("截断必须报 ONTO-EXPORT-001");
    assert_eq!(truncated.severity, Severity::Warning);
    assert_eq!(truncated.subject.as_deref(), Some("pv:Alarm/AL-001"));
    assert!(
        truncated.message.contains("14 条"),
        "报出实际行数: {}",
        truncated.message
    );
    assert!(!truncated_render.is_lossless());

    // 默认上限 8 行同样会截断报警（4 个属性 + type/key… 超过 8 行的样本在上面）。
    let with_default_limits = render(&graph, View::Instance, Format::Svg);
    assert!(with_default_limits
        .diagnostics
        .iter()
        .any(|d| d.code == codes::EXPORT_001 && d.subject.as_deref() == Some("pv:Alarm/AL-001")));

    // 产物里只剩 4 行明细：截断是真实的，不是只在诊断里说说。
    let body = truncated_render.body;
    assert!(body.contains("p00"), "保留前 4 行");
    assert!(!body.contains("p05"), "第 6 行必须已被截断");
}

// ---------------------------------------------------------------------------
// 12-14：未声明 / 环 也不许静默丢
// ---------------------------------------------------------------------------

#[test]
fn unresolvable_constraint_target_is_reported_not_dropped() {
    let mut schema = demo_schema();
    schema.add_constraint(ConstraintDef::new("c-ghost", ConstraintKind::Unique, "pv:Nope"));
    let graph = demo_graph(&schema);

    let render = render(&graph, View::Schema, Format::Svg);
    assert!(
        render
            .diagnostics
            .iter()
            .any(|d| d.code == codes::EXPORT_001 && d.subject.as_deref() == Some("c-ghost")),
        "约束目标定位不了必须报诊断: {:?}",
        render.codes()
    );
    // 约束节点本身仍在图里（不丢），只是没有边。
    assert_eq!(render.stats.nodes, 3 + 3 + 1);
}

#[test]
fn undeclared_relation_endpoint_degrades_to_node_with_diagnostic() {
    let mut schema = demo_schema();
    schema.add_relation(RelationDef::new(
        "pv:ghost_link",
        "ghost_link",
        "pv:Ghost",
        "pv:Device",
    ));
    let graph = demo_graph(&schema);

    let projection = project(&graph, View::Schema);
    assert!(
        projection
            .nodes
            .iter()
            .any(|node| node.id == "relation:pv:ghost_link" && node.kind == "relation"),
        "端点未声明的关系必须降级成节点"
    );
    let note = projection
        .notes
        .iter()
        .find(|d| d.code == codes::EXPORT_001 && d.subject.as_deref() == Some("pv:ghost_link"))
        .expect("降级必须报诊断（R4）");
    assert!(note.message.contains("pv:Ghost"), "{}", note.message);
}

#[test]
fn property_with_undeclared_owner_is_reported_not_silently_dropped() {
    // schema 漂移：属性声明在一个不存在的类型上（LINT-005 的输入形态）。
    let mut schema = demo_schema();
    schema.add_property(PropertyDef::new(
        "pv:Ghost.x",
        "pv:Ghost",
        "x",
        DataType::String,
    ));
    let graph = demo_graph(&schema);

    let projection = project(&graph, View::Schema);
    assert!(
        projection
            .nodes
            .iter()
            .any(|node| node.id == "property:pv:Ghost.x"),
        "属性节点本身仍在图里"
    );
    let note = projection
        .notes
        .iter()
        .find(|d| d.code == codes::EXPORT_001 && d.subject.as_deref() == Some("property:pv:Ghost.x"))
        .expect("宿主类型未声明导致边画不出来，必须报诊断（R4）");
    assert!(note.message.contains("pv:Ghost"), "{}", note.message);

    let render = render(&graph, View::Schema, Format::Svg);
    assert!(render.codes().contains(&codes::EXPORT_001));
}

#[test]
fn cyclic_relations_terminate_and_stay_deterministic() {
    let schema = demo_schema();
    let mut graph = Graph::new(schema.clone());
    for key in ["D1", "D2", "D3"] {
        graph.add_entity(Entity::with_key("pv", "Device", key)).unwrap();
    }
    let chain = [("D1", "D2"), ("D2", "D3"), ("D3", "D1")];
    for (from, to) in chain {
        graph
            .add_relation(RelationInstance::new(
                format!("pv:raises@pv:Device/{from}->pv:Device/{to}"),
                "raises",
                format!("pv:Device/{from}"),
                format!("pv:Device/{to}"),
            ))
            .unwrap();
    }

    let first = render(&graph, View::Instance, Format::Svg);
    let second = render(&graph, View::Instance, Format::Svg);
    assert_eq!(first.body, second.body, "环上两次渲染必须字节相同");
    assert_eq!(first.stats.nodes, 3);
    assert_eq!(first.stats.edges, 3, "环上的边一条都不许丢");
    assert!(
        first.stats.layers <= first.stats.nodes,
        "分层必须在节点数内收敛（DFS 回边剔除），实际 {} 层",
        first.stats.layers
    );
}

// ---------------------------------------------------------------------------
// 15-18：转义、浮点、空图、格式/视图取值
// ---------------------------------------------------------------------------

#[test]
fn quotes_in_labels_are_escaped_in_both_formats() {
    let graph = fixture("pv.onto");
    let svg = render(&graph, View::Instance, Format::Svg).body;
    assert!(svg.contains("&quot;"), "SVG 必须转义引号");
    assert!(!svg.contains("海翼 \"光伏\""), "SVG 里不得出现裸引号");

    let mermaid = render(&graph, View::Instance, Format::Mermaid).body;
    assert!(mermaid.contains("#quot;"), "Mermaid 必须用 #quot; 转义引号");
    // 标签外的引号只剩我们自己的定界符：数一数每行的引号必须成对。
    for line in mermaid.lines().filter(|line| line.contains("[\"")) {
        assert_eq!(line.matches('"').count() % 2, 0, "引号必须成对: {line}");
    }
}

#[test]
fn float_property_values_format_stably() {
    let schema = demo_schema();
    let mut graph = demo_graph(&schema);
    let mut entity = Entity::with_key("pv", "Alarm", "AL-001");
    entity.properties.insert("a".to_owned(), serde_json::json!(1.0));
    entity
        .properties
        .insert("b".to_owned(), serde_json::json!(0.1_f64 + 0.2_f64));
    entity
        .properties
        .insert("c".to_owned(), serde_json::json!(1e300_f64));
    graph.add_entity(entity).unwrap();

    let first = render(&graph, View::Instance, Format::Svg);
    let second = render(&graph, View::Instance, Format::Svg);
    assert_eq!(first.body, second.body, "浮点属性值两次渲染必须字节相同");
    assert!(first.body.contains("a = 1.0"), "浮点格式必须固定为 serde_json 的规范文本");
    assert!(first.body.contains("b = 0.30000000000000004"));
    assert!(!first.body.contains("NaN") && !first.body.contains("inf"));
}

#[test]
fn empty_graph_renders_valid_output() {
    let graph = Graph::new(demo_schema());
    // demo_schema 有 3 类型 + 3 属性 = 6 节点；3 条 declared_in + 2 条关系签名 = 5 边。
    let svg = render(&graph, View::Schema, Format::Svg);
    assert_eq!(svg.stats.nodes, 6);
    assert_eq!(svg.stats.edges, 5);
    assert!(svg.stats.layers > 0, "有节点就必须有层");
    assert_svg_wellformed(&svg.body);

    // 真正的空图（连 schema 都没有声明）。
    let blank = Graph::new(Schema::new("pv"));
    let blank_svg = render(&blank, View::Schema, Format::Svg);
    assert_eq!(blank_svg.stats.nodes, 0);
    assert_svg_wellformed(&blank_svg.body);
    assert_svg_integer_geometry(&blank_svg.body);
    let blank_mermaid = render(&blank, View::Schema, Format::Mermaid);
    assert_mermaid_wellformed(&blank_mermaid.body, &blank_mermaid);
    assert!(
        blank_svg.body.contains("nodes=0"),
        "空图也必须给出规模，便于判据比较"
    );
}

#[test]
fn format_and_view_values_are_explicit() {
    assert_eq!(Format::parse("svg"), Some(Format::Svg));
    assert_eq!(Format::parse("mermaid"), Some(Format::Mermaid));
    assert_eq!(Format::parse("sql"), None, "未实现格式必须拒绝，不静默当 svg");
    assert_eq!(Format::Svg.as_str(), "svg");
    assert_eq!(View::parse("impact"), Some(View::Impact));
    assert_eq!(View::parse("web"), None);
}
