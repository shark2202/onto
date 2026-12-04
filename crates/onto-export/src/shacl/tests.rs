//! SHACL 导出用例（02-设计.md §10.2；brief #187 的 DONE 1..4；05 Q-08 有损声明）。
//!
//! 每个断言都对着一条内核诊断码：`ONTO-TYPE-001`（必填/类型/枚举/区间）、
//! `ONTO-CARD-001`（两端基数）、`ONTO-KEY-001`/`ONTO-CYCLE-001`/`ONTO-TIME-001`
//! （SHACL Core 表达不了 ⇒ 必须报清单项而不是假装覆盖）。

use onto_core::api::{codes, Severity};
use onto_core::graph::{Entity, Graph};
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, DataType, Namespace, PropertyDef, RelationDef,
    Schema, TypeDef, TypeKind, ValueRange,
};

use super::{
    constraint_shape_iri, export_shacl, local_name, loss_item, turtle_literal, LOSS_ITEMS,
    PREFIXES,
};

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

fn demo_schema() -> Schema {
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
    schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));

    let mut sn = PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String);
    sn.required = true;
    schema.add_property(sn);
    let mut capacity =
        PropertyDef::new("pv:Device.capacity", "pv:Device", "capacity", DataType::Decimal);
    capacity.range = Some(ValueRange::new(Some("0".into()), Some("1000".into())));
    schema.add_property(capacity);
    let mut kind = PropertyDef::new(
        "pv:Device.kind",
        "pv:Device",
        "kind",
        DataType::Enum("pv:DeviceKind".into()),
    );
    kind.enum_values = vec!["inverter".into(), "meter".into()];
    schema.add_property(kind);
    schema.add_property(PropertyDef::new(
        "pv:Device.station",
        "pv:Device",
        "station",
        DataType::Ref("pv:Station".into()),
    ));

    let mut located_at = RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
    located_at.src_card = Cardinality::parse("1..1").unwrap();
    located_at.dst_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(located_at);

    let mut unique_sn = ConstraintDef::new("pv:unique_sn", ConstraintKind::Unique, "pv:Device");
    unique_sn.params = vec!["sn".into()];
    schema.add_constraint(unique_sn);
    schema
}

fn demo_graph() -> Graph {
    Graph::new(demo_schema())
}

fn shape_count(ttl: &str) -> usize {
    ttl.match_indices("\n    a sh:").count()
}

/// 取某个形状自己的那一段（到下一个 `onto:` 主语为止），避免断言吃进后面的形状。
fn segment<'a>(ttl: &'a str, subject: &str) -> &'a str {
    // 必须从**行首**找主语：`sh:property onto:ps_...` 那种引用行不算。
    let needle = format!("\n{subject}\n");
    let found = ttl.find(&needle).expect("形状不存在（主语必须独立成行）");
    let rest = &ttl[found + 1..];
    match rest.find("\nonto:") {
        Some(end) => &rest[..end],
        None => rest,
    }
}

/// 限定名的短名部分（`pv:Device` → `Device`）。
fn short_name(qualified: &str) -> &str {
    qualified.rsplit_once(':').map(|(_, tail)| tail).unwrap_or(qualified)
}

// ---------------------------------------------------------------------------
// 1. IRI 与字面量：单射 + 不可能截断语句
// ---------------------------------------------------------------------------

#[test]
fn local_name_is_injective_and_pn_local_safe() {
    assert_eq!(local_name("Device").unwrap(), "Device");
    assert_eq!(local_name("pv:Device").unwrap(), "pv_3aDevice");
    assert_eq!(local_name("a_b").unwrap(), "a_5fb");
    assert_eq!(local_name("a.b").unwrap(), "a_2eb");
    assert_eq!(local_name("设备").unwrap(), "_e8_ae_be_e5_a4_87");

    // 单射：这些互不相同的标识不许撞成同一个局部名。
    let inputs = ["a_b", "a5fb", "a-b", "a_b_", "ab", "a.b", "a:b", ""];
    let mut seen = std::collections::BTreeSet::new();
    for input in inputs {
        if let Ok(name) = local_name(input) {
            assert!(seen.insert(name), "局部名冲突于 {input}");
        }
    }
    // 空标识无法单射 ⇒ 报错，不静默净化。
    assert_eq!(local_name("").unwrap_err().code, codes::EXPORT_001);
    // 只由 PN_LOCAL 安全字符组成（Turtle 里不会需要额外转义）。
    for input in ["pv:Device", "a b", "a\tb", "x/y"] {
        let name = local_name(input).unwrap();
        assert!(
            name.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'),
            "{input} → {name}"
        );
    }
}

#[test]
fn turtle_literal_escapes_quotes_backslashes_and_controls() {
    assert_eq!(turtle_literal("plain"), "\"plain\"");
    assert_eq!(turtle_literal("a\"b"), "\"a\\\"b\"");
    assert_eq!(turtle_literal("a\\b"), "\"a\\\\b\"");
    assert_eq!(turtle_literal("a\nb"), "\"a\\nb\"");
    assert_eq!(turtle_literal("a\u{1}b"), "\"a\\u0001b\"");
    // 载荷不能长出语句：引号被转义，句点留在字面量里。
    let literal = turtle_literal("\" . onto:evil a sh:NodeShape ; rdfs:comment \"");
    assert!(literal.starts_with('"') && literal.ends_with('"'));
    assert_eq!(literal.matches("\\\"").count(), 2);
}

// ---------------------------------------------------------------------------
// 2. 形状结构（每个类型/属性/关系/约束都有对应的 shape）
// ---------------------------------------------------------------------------

#[test]
fn one_node_shape_per_type_with_target_class_and_closed_world() {
    let shacl = export_shacl(&demo_graph()).unwrap();
    let ttl = shacl.ttl();
    for id in ["pv:Station", "pv:Device"] {
        let iri = format!("onto:ts_{}", local_name(id).unwrap());
        assert!(ttl.contains(&format!("{iri}\n    a sh:NodeShape ;")), "缺类型形状 {id}");
        assert!(
            ttl.contains(&format!("sh:targetClass <{id}> ;")),
            "缺 targetClass {id}（必须与 JSON-LD 的 @type 同 IRI）"
        );
    }
    assert_eq!(ttl.matches("sh:closed true").count(), 2);
    assert_eq!(ttl.matches("sh:ignoredProperties ( rdf:type onto:kind").count(), 2);
    // 豁免集必须覆盖 JSON-LD 写在节点上的全部元数据谓词（复用其常量）。
    for key in ["onto:kind", "onto:from", "onto:to", "time:hasBeginning", "onto:txTo", "prov:wasDerivedFrom"] {
        assert!(ttl.contains(key), "闭世界豁免缺 {key}");
    }
}

#[test]
fn property_shapes_carry_kernel_code_mapped_assertions() {
    let shacl = export_shacl(&demo_graph()).unwrap();
    let ttl = shacl.ttl();
    let device = segment(ttl, "onto:ps_pv_3aDevice_2esn");
    assert!(device.contains("ONTO-TYPE-001"), "shape 必须标注对应内核码");
    assert!(device.contains("sh:path vocab:sn"));
    assert!(device.contains("sh:datatype xsd:string"));
    assert!(device.contains("sh:minCount 1"), "required ⇒ minCount 1");
    assert!(device.contains("sh:maxCount 1"), "单值 ⇒ maxCount 1");

    let capacity = segment(ttl, "onto:ps_pv_3aDevice_2ecapacity");
    assert!(capacity.contains("sh:datatype xsd:decimal"));
    assert!(capacity.contains("sh:minInclusive 0"));
    assert!(capacity.contains("sh:maxInclusive 1000"));

    let kind = segment(ttl, "onto:ps_pv_3aDevice_2ekind");
    assert!(kind.contains("sh:in ( \"inverter\" \"meter\" )"));

    let station = segment(ttl, "onto:ps_pv_3aDevice_2estation");
    // 引用型属性在导出里是字符串字面量：只能约束词法类型，并显式报有损。
    assert!(station.contains("sh:datatype xsd:string"));
    assert!(!station.contains("sh:nodeKind sh:IRI"), "不能假装引用值是 IRI");
}

#[test]
fn relation_shapes_target_the_reified_relation_node() {
    // JSON-LD 把关系导出成节点（@type = 关系限定名，两端 onto:from / onto:to），
    // 所以关系形状必须打在「关系实例的类」上，否则它永远找不到 focus node（假绿）。
    let shacl = export_shacl(&demo_graph()).unwrap();
    let ttl = shacl.ttl();
    let relation = segment(ttl, "onto:rs_pv_3alocated_5fat");
    assert!(relation.contains("ONTO-CARD-001"));
    assert!(relation.contains("sh:targetClass <pv:located_at> ;"));
    // 每条关系实例恰有一个源、一个目标 —— 这一面 SHACL Core 能表达，必须落成 shapes。
    assert!(
        relation.contains("sh:property [ sh:path onto:from ; sh:minCount 1 ; sh:maxCount 1 ; sh:nodeKind sh:IRI ; sh:class <pv:Device> ]"),
        "{relation}"
    );
    assert!(
        relation.contains("sh:property [ sh:path onto:to ; sh:minCount 1 ; sh:maxCount 1 ; sh:nodeKind sh:IRI ; sh:class <pv:Station> ]"),
        "{relation}"
    );
    // 跨实例基数（src 1..1）表达不了 ⇒ 必须报清单项，不许假装覆盖。
    assert!(shacl
        .diagnostics()
        .iter()
        .any(|d| d.subject.as_deref() == Some("pv:located_at")
            && d.message == loss_item("relation-cardinality").unwrap().summary));
}

#[test]
fn every_constraint_produces_exactly_one_shape() {
    let mut schema = demo_schema();
    let cases = [
        ("pv:c_require", ConstraintKind::Require, vec!["sn"]),
        ("pv:c_unique", ConstraintKind::Unique, vec!["sn"]),
        ("pv:c_range", ConstraintKind::Range, vec!["capacity", "0", "100"]),
        ("pv:c_enum", ConstraintKind::Enum, vec!["kind", "inverter"]),
        ("pv:c_regex", ConstraintKind::Regex, vec!["sn", "^INV-"]),
        (
            "pv:c_card",
            ConstraintKind::Cardinality,
            vec!["located_at", "1..1", "0..1"],
        ),
        ("pv:c_acyclic", ConstraintKind::Acyclic, vec!["located_at"]),
        (
            "pv:c_disjoint",
            ConstraintKind::Disjoint,
            vec!["pv:Station", "pv:Device"],
        ),
        ("pv:c_no_overlap", ConstraintKind::NoOverlap, vec!["sn"]),
    ];
    for (id, kind, params) in &cases {
        let mut constraint = ConstraintDef::new(*id, *kind, "pv:Device");
        constraint.params = params.iter().map(|text| text.to_string()).collect();
        schema.add_constraint(constraint);
    }
    let shacl = export_shacl(&Graph::new(schema)).unwrap();
    let ttl = shacl.ttl();

    for (id, kind, _) in &cases {
        let iri = constraint_shape_iri(id).unwrap();
        let occurrences = ttl
            .match_indices(&format!("{iri}\n    a sh:"))
            .count();
        assert_eq!(occurrences, 1, "约束 {id}（{kind}）必须恰好一条 shape，实际 {occurrences}");
    }
    // 可映射的谓词真的带上了断言。
    assert!(ttl.contains("ONTO-TYPE-001 约束 pv:c_require 作用于 pv:Device.sn"));
    assert!(ttl.contains("sh:pattern \"^INV-\""));
    // cardinality 约束表达不了跨实例计数 ⇒ 报清单项，但仍留一条说明性 shape。
    assert!(shacl
        .diagnostics()
        .iter()
        .any(|d| d.subject.as_deref() == Some("pv:c_card")
            && d.message == loss_item("relation-cardinality").unwrap().summary));
}

#[test]
fn unsupported_constraints_report_lint_008_and_keep_an_explanatory_shape() {
    let mut schema = demo_schema();
    for (id, kind) in [
        ("pv:c_unique", ConstraintKind::Unique),
        ("pv:c_acyclic", ConstraintKind::Acyclic),
        ("pv:c_no_overlap", ConstraintKind::NoOverlap),
        ("pv:c_disjoint", ConstraintKind::Disjoint),
    ] {
        let mut constraint = ConstraintDef::new(id, kind, "pv:Device");
        constraint.params = vec!["sn".into()];
        schema.add_constraint(constraint);
    }
    let shacl = export_shacl(&Graph::new(schema)).unwrap();
    let reported: Vec<&str> = shacl
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.code, codes::LINT_008);
            assert_eq!(diagnostic.severity, Severity::Warning);
            diagnostic.subject.as_deref().unwrap_or("<model>")
        })
        .collect();
    for id in ["pv:c_unique", "pv:c_acyclic", "pv:c_no_overlap", "pv:c_disjoint"] {
        assert!(reported.contains(&id), "{id} 没报有损诊断");
        // 说明性 shape 仍然存在（brief：每个约束一条 shape）。
        let iri = constraint_shape_iri(id).unwrap();
        assert!(shacl.ttl().contains(&format!("{iri}\n    a sh:NodeShape ;")));
    }
    // 清单 id 与诊断消息必须对得上，不能只报个代号。
    assert!(shacl
        .diagnostics()
        .iter()
        .any(|d| d.message == loss_item("acyclic-cycle").unwrap().summary));
}

#[test]
fn unresolved_constraints_are_reported_not_silently_dropped() {
    let mut schema = demo_schema();
    let mut ghost = ConstraintDef::new("pv:c_ghost", ConstraintKind::Range, "pv:Nope");
    ghost.params = vec!["capacity".into(), "0".into(), "1".into()];
    schema.add_constraint(ghost);
    let shacl = export_shacl(&Graph::new(schema)).unwrap();
    assert!(shacl
        .diagnostics()
        .iter()
        .any(|d| d.subject.as_deref() == Some("pv:c_ghost")
            && d.message == loss_item("reference-unresolved").unwrap().summary));
    assert!(shacl.ttl().contains("无法映射为 SHACL Core 断言"));
}

// ---------------------------------------------------------------------------
// 3. 有损清单（05 Q-08）
// ---------------------------------------------------------------------------

#[test]
fn header_carries_the_loss_list_and_diagnostics_use_its_ids() {
    let shacl = export_shacl(&demo_graph()).unwrap();
    let header = shacl
        .ttl()
        .lines()
        .take_while(|line| line.starts_with('#') || line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(header.contains("有损清单（05 Q-08"));
    for item in LOSS_ITEMS {
        assert!(header.contains(&format!("[{}]", item.id)), "缺清单项 {}", item.id);
    }
    // 清单项 id 唯一。
    let mut ids: Vec<&str> = LOSS_ITEMS.iter().map(|item| item.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), LOSS_ITEMS.len());
    // 每个诊断的 message 必须是清单里某一条的 summary（不许现编文案）。
    for diagnostic in shacl.diagnostics() {
        assert!(
            LOSS_ITEMS.iter().any(|item| item.summary == diagnostic.message),
            "诊断消息不在清单里：{}",
            diagnostic.message
        );
    }
    // 闭世界近似 + 关系谓词近似这两条应当真的发生。
    assert!(shacl
        .diagnostics()
        .iter()
        .any(|d| d.message == loss_item("closed-world").unwrap().summary));
    assert!(shacl
        .diagnostics()
        .iter()
        .any(|d| d.message == loss_item("relation-cardinality").unwrap().summary));
}

// ---------------------------------------------------------------------------
// 4. 确定性（R5）
// ---------------------------------------------------------------------------

#[test]
fn export_is_byte_identical_across_two_runs() {
    let mut schema = demo_schema();
    // 打乱声明顺序不影响输出（BTreeMap 迭代序）。
    let mut reversed = Schema::new("pv");
    reversed.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
    let collected: Vec<TypeDef> = schema.types().cloned().collect();
    for type_def in collected.into_iter().rev() {
        reversed.add_type(type_def);
    }
    let collected: Vec<PropertyDef> = schema.properties().cloned().collect();
    for property in collected.into_iter().rev() {
        reversed.add_property(property);
    }
    let collected: Vec<RelationDef> = schema.relations().cloned().collect();
    for relation in collected.into_iter().rev() {
        reversed.add_relation(relation);
    }
    for constraint in schema.constraints().to_vec() {
        reversed.add_constraint(constraint);
    }

    let first = export_shacl(&demo_graph()).unwrap();
    let second = export_shacl(&demo_graph()).unwrap();
    assert_eq!(first.bytes(), second.bytes(), "两次导出必须逐字节相同（R5）");

    let reordered = export_shacl(&Graph::new(reversed)).unwrap();
    assert_eq!(
        first.bytes(),
        reordered.bytes(),
        "声明顺序不应改变输出（确定性容器）"
    );
    assert!(!first.ttl().contains("/Users/"), "不许写绝对路径");
    // 前缀块固定（不联网、不按 schema 动态生成）。
    assert!(first.ttl().contains(PREFIXES));
    let _ = &mut schema;
}

// ---------------------------------------------------------------------------
// 5. Turtle 结构（目标方言可解析）
// ---------------------------------------------------------------------------

/// 极简 Turtle 结构校验器：**只**验证「引号/IRI/注释/括号/语句边界是否闭合」。
///
/// 这是「目标方言可解析」的退化路径（本机没有 pySHACL/rdflib 时用它），
/// 因此它自己也要能红——见 `turtle_validator_catches_broken_input`。
fn validate_turtle(ttl: &str) -> Result<usize, String> {
    let bytes = ttl.as_bytes();
    let mut i = 0;
    let mut statements = 0usize;
    let mut square = 0i32;
    let mut round = 0i32;
    let mut last_significant: Option<u8> = None;
    while i < bytes.len() {
        if !bytes[i].is_ascii_whitespace() {
            last_significant = Some(bytes[i]);
        }
        match bytes[i] {
            b'#' => {
                last_significant = None;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'<' => {
                while i < bytes.len() && bytes[i] != b'>' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return Err("未闭合的 IRI `<...>`".to_owned());
                }
            }
            b'"' => {
                i += 1;
                loop {
                    if i >= bytes.len() {
                        return Err("未闭合的字符串字面量".to_owned());
                    }
                    match bytes[i] {
                        b'\\' => i += 2,
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
                continue;
            }
            b'[' => square += 1,
            b']' => {
                square -= 1;
                if square < 0 {
                    return Err("`[` 与 `]` 不配对".to_owned());
                }
            }
            b'(' => round += 1,
            b')' => {
                round -= 1;
                if round < 0 {
                    return Err("`(` 与 `)` 不配对".to_owned());
                }
            }
            b'.' if square == 0 && round == 0 => {
                // 语句结束符：本行剩余必须是空白（否则是前缀名里的点或小数）。
                let mut j = i + 1;
                let mut only_space = true;
                while j < bytes.len() && bytes[j] != b'\n' {
                    if !bytes[j].is_ascii_whitespace() {
                        only_space = false;
                        break;
                    }
                    j += 1;
                }
                if only_space {
                    statements += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if square != 0 || round != 0 {
        return Err("括号未闭合".to_owned());
    }
    if last_significant == Some(b';') {
        return Err("语句以 `;` 结尾但缺少结束符 `.`".to_owned());
    }
    Ok(statements)
}

#[test]
fn turtle_validator_catches_broken_input() {
    assert!(validate_turtle("onto:x a sh:NodeShape .").is_ok());
    assert!(validate_turtle("onto:x a sh:NodeShape ;\n").is_err());
    assert!(validate_turtle("onto:x a sh:NodeShape ; rdfs:comment \"oops .\n").is_err());
    assert!(validate_turtle("onto:x a sh:NodeShape ; sh:property [ sh:path y ;\n").is_err());
    assert_eq!(validate_turtle("onto:x a sh:NodeShape .\n").unwrap(), 1);
}

#[test]
fn exported_turtle_is_structurally_closed_and_matches_shape_count() {
    let shacl = export_shacl(&demo_graph()).unwrap();
    let statements = validate_turtle(shacl.ttl()).expect("Turtle 结构必须闭合");
    // 前缀声明本身也是以 `.` 结尾的语句，要减掉。
    let prefix_statements = PREFIXES.matches(" .\n").count();
    assert_eq!(
        statements - prefix_statements,
        shape_count(shacl.ttl()),
        "每条语句恰好一个形状（主语 + `a` + 谓词宾语 + 句点）"
    );
    assert!(statements > 0);
}

#[test]
fn malicious_names_cannot_break_out_of_terms() {
    let payload = "x\" . onto:evil a sh:NodeShape ; rdfs:comment \"\\ \n#";
    let mut schema = Schema::new("pv");
    let mut type_def = TypeDef::new(format!("pv:{payload}"), payload, TypeKind::Entity);
    type_def.label = Some(payload.to_owned());
    schema.add_type(type_def);
    let mut property = PropertyDef::new(
        format!("pv:{payload}.{payload}"),
        format!("pv:{payload}"),
        payload,
        DataType::String,
    );
    property.enum_values = vec![payload.to_owned()];
    schema.add_property(property);
    let mut constraint = ConstraintDef::new(format!("pv:{payload}"), ConstraintKind::Regex, format!("pv:{payload}"));
    constraint.params = vec![payload.to_owned(), payload.to_owned()];
    schema.add_constraint(constraint);

    let mut graph = Graph::new(schema);
    graph.add_entity(Entity::new(format!("pv:{payload}/1"), format!("pv:{payload}"))).unwrap();

    let shacl = export_shacl(&graph).unwrap();
    let ttl = shacl.ttl();
    // 结构闭合：载荷没有长出新的语句。
    let statements = validate_turtle(ttl).expect("载荷破坏了 Turtle 结构");
    assert_eq!(
        statements - PREFIXES.matches(" .\n").count(),
        shape_count(ttl)
    );
    assert!(
        !ttl
            .lines()
            .any(|line| line.trim_start().starts_with("onto:evil")),
        "注入长成了独立的主语行（逃出字面量）"
    );
    // 每个形状恰好一条语句：载荷里的 `;` `#` 都被关在字面量或六进制局部名里。
    let shapes = shape_count(ttl);
    assert!(shapes >= 2, "{ttl}");
}

#[test]
fn vocab_collision_is_declared_when_short_names_clash() {
    // 正例：demo 模型没有短名撞车 ⇒ 不报。
    let clean = export_shacl(&demo_graph()).unwrap();
    assert!(!clean
        .diagnostics()
        .iter()
        .any(|d| d.message == loss_item("vocab-collision").unwrap().summary));
    // 反例：另一个命名空间下的同名类型 ⇒ 撞成同一个 vocab IRI，必须报。
    let mut schema = demo_schema();
    schema.add_namespace(Namespace::new("zz", "zz", "https://example.com/zz/"));
    schema.add_type(TypeDef::new("zz:Device", "Device", TypeKind::Entity));
    let shacl = export_shacl(&Graph::new(schema)).unwrap();
    assert!(shacl
        .diagnostics()
        .iter()
        .any(|d| d.message == loss_item("vocab-collision").unwrap().summary));
}

#[test]
fn empty_schema_has_no_shapes() {
    let shacl = export_shacl(&Graph::new(Schema::new("pv"))).unwrap();
    assert_eq!(shape_count(shacl.ttl()), 0);
    assert!(shacl.ttl().contains("不含 shape"));
    assert!(shacl.diagnostics().is_empty(), "空模型没有可丢失的东西");
}
