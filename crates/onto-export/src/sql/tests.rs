//! SQL DDL 导出用例（04-验收与测试.md AC-08；02-设计.md §10.4；05 Q-08 有损声明）。
//!
//! 用例按 brief #187 的 DONE 逐条对齐：
//! 1. 类型名含引号/分号/反斜杠/SQL 关键字时必须正确引用与转义、目标库可解析、无注入；
//! 2. 每个格式在文件头写有损清单，且**每条真的发生的有损**都报 `ONTO-LINT-008`（R4）；
//! 3. 确定性：两次导出字节完全一致（R5）；
//! 4. 范围外的内容（实例/断言/证据/双时态）不静默消失，而是逐类报清单项。

use onto_core::api::{codes, Severity};
use onto_core::graph::{Assertion, Entity, Graph, RelationInstance};
use onto_core::schema::{
    Cardinality, ConstraintDef, ConstraintKind, DataType, Namespace, PropertyDef, RelationDef,
    Schema, TypeDef, TypeKind, ValueRange,
};
use onto_core::version::Bitemporal;

use super::ddl::{
    export_sql_ddl, quote_ident, quote_text_literal, FROM_COLUMN, ID_COLUMN, TO_COLUMN,
};
use super::{loss_item, LOSS_ITEMS};

// ---------------------------------------------------------------------------
// 测试夹具
// ---------------------------------------------------------------------------

/// 与 `tests/fixtures/valid/pv.onto` 同构的最小模型（不依赖解析器，避免跨成员耦合）。
fn demo_schema() -> Schema {
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
    schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    schema.add_type(TypeDef::new("pv:Alarm", "Alarm", TypeKind::Entity));

    let mut sn = PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String);
    sn.required = true;
    sn.unique = true;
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

    // src 1..1 ⇒ 折叠成源表上的外键列。
    let mut located_at = RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
    located_at.src_card = Cardinality::parse("1..1").unwrap();
    located_at.dst_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(located_at);
    // src 0..* ⇒ 连接表。
    let mut raises = RelationDef::new("pv:raises", "raises", "pv:Device", "pv:Alarm");
    raises.src_card = Cardinality::parse("0..*").unwrap();
    raises.dst_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(raises);

    let mut unique_sn = ConstraintDef::new("pv:unique_sn", ConstraintKind::Unique, "pv:Device");
    unique_sn.params = vec!["sn".into()];
    schema.add_constraint(unique_sn);

    schema
}

fn demo_graph() -> Graph {
    Graph::new(demo_schema())
}

/// 把模型里所有可注入的位置都填成恶意值：引号、分号、反斜杠、SQL 关键字、注释起始。
const MALICIOUS: &str = "x\"; DROP TABLE \"pv:Station\"; --\\order'select";

fn malicious_graph() -> Graph {
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
    schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
    // 类型名本身带注入载荷。
    schema.add_type(TypeDef::new(
        format!("pv:{MALICIOUS}"),
        MALICIOUS,
        TypeKind::Entity,
    ));
    let mut property = PropertyDef::new(
        format!("pv:{MALICIOUS}.{MALICIOUS}"),
        format!("pv:{MALICIOUS}"),
        MALICIOUS,
        DataType::String,
    );
    property.enum_values = vec![format!("{MALICIOUS}'"), "ok".into()];
    property.range = Some(ValueRange::new(Some("0".into()), Some("10; DROP TABLE t".into())));
    schema.add_property(property);
    Graph::new(schema)
}

fn diagnostics_of(ddl: &super::ddl::SqlDdl) -> Vec<(String, Option<String>)> {
    ddl.diagnostics()
        .iter()
        .map(|d| (d.code.clone(), d.subject.clone()))
        .collect()
}

// ---------------------------------------------------------------------------
// 1. 标识符引用与转义（AC-08）
// ---------------------------------------------------------------------------

#[test]
fn quote_ident_escapes_quotes_semicolons_backslashes_and_keywords() {
    // 定界标识符：整体包在双引号里，内部 `"` 双写。分号、反斜杠、单引号、
    // `--` 都留在标识符内部，因此不可能成为语句分隔符或注释起始。
    assert_eq!(quote_ident("Device").unwrap(), "\"Device\"");
    assert_eq!(quote_ident("pv:Device").unwrap(), "\"pv:Device\"");
    assert_eq!(quote_ident("a\"b").unwrap(), "\"a\"\"b\"");
    assert_eq!(quote_ident("a;b").unwrap(), "\"a;b\"");
    assert_eq!(quote_ident("a\\b").unwrap(), "\"a\\b\"");
    assert_eq!(quote_ident("order").unwrap(), "\"order\"");
    assert_eq!(quote_ident("--").unwrap(), "\"--\"");
    assert_eq!(quote_ident("x\"; DROP TABLE t; --").unwrap(), "\"x\"\"; DROP TABLE t; --\"");

    // 字符串字面量：单引号双写。
    assert_eq!(quote_text_literal("it's").unwrap(), "'it''s'");
    assert_eq!(quote_text_literal("\"; DROP").unwrap(), "'\"; DROP'");
}

#[test]
fn quote_helpers_reject_empty_and_control_characters() {
    for bad in ["", "a\nb", "a\u{0}b", "a\u{7f}b"] {
        let error = quote_ident(bad).unwrap_err();
        assert_eq!(error.code, codes::EXPORT_001, "{bad:?}");
        assert!(error.hint.is_some(), "有损/无法表达必须给修复方向: {bad:?}");
    }
    for bad in ["a\nb", "a\u{0}b"] {
        assert_eq!(quote_text_literal(bad).unwrap_err().code, codes::EXPORT_001);
    }
    // 合法但少见的字符不拒绝（不静默净化，原样定界）。
    assert_eq!(quote_ident("设备").unwrap(), "\"设备\"");
}

// ---------------------------------------------------------------------------
// 2. DDL 结构
// ---------------------------------------------------------------------------

#[test]
fn ddl_has_one_table_per_type_and_a_primary_key() {
    let ddl = export_sql_ddl(&demo_graph()).unwrap();
    let text = ddl.ddl();

    assert_eq!(text.matches("CREATE TABLE ").count(), 4, "3 类型 + 1 关系连接表");
    for table in ["\"pv:Station\"", "\"pv:Device\"", "\"pv:Alarm\"", "\"pv:raises\""] {
        assert!(text.contains(&format!("CREATE TABLE {table} (")), "缺表 {table}");
    }
    // 每张表都有主键列；连接表用复合主键。
    assert_eq!(text.matches(&format!("\"{ID_COLUMN}\" TEXT PRIMARY KEY")).count(), 3);
    assert!(text.contains(&format!(
        "PRIMARY KEY (\"{FROM_COLUMN}\", \"{TO_COLUMN}\")"
    )));
    // 引用型属性生成外键。
    assert!(text.contains("\"station\" TEXT REFERENCES \"pv:Station\" (\"id\")"));
}

#[test]
fn ddl_relations_fold_into_fk_column_or_join_table() {
    let ddl = export_sql_ddl(&demo_graph()).unwrap();
    let text = ddl.ddl();

    // located_at: src 1..1 ⇒ 源表上的外键列，且 NOT NULL（至少一条）。
    assert!(text.contains("\"located_at_id\" TEXT NOT NULL REFERENCES \"pv:Station\" (\"id\")"));
    // raises: src 0..* ⇒ 连接表，两端外键。
    let join = text
        .split("CREATE TABLE \"pv:raises\"")
        .nth(1)
        .expect("连接表缺失");
    assert!(join.contains("\"from_id\" TEXT NOT NULL REFERENCES \"pv:Device\" (\"id\")"));
    assert!(join.contains("\"to_id\" TEXT NOT NULL REFERENCES \"pv:Alarm\" (\"id\")"));
    assert!(!join.contains("UNIQUE"), "dst 0..* 不应加 UNIQUE（至多一条来源才加）");
}

#[test]
fn ddl_property_attributes_become_column_constraints() {
    let ddl = export_sql_ddl(&demo_graph()).unwrap();
    let device = ddl
        .ddl()
        .split("CREATE TABLE \"pv:Device\" (")
        .nth(1)
        .expect("Device 表缺失");

    assert!(device.contains("\"sn\" TEXT NOT NULL UNIQUE"), "{device}");
    assert!(device.contains("\"kind\" TEXT CHECK (\"kind\" IN ('inverter', 'meter'))"));
    assert!(
        device.contains("\"capacity\" DECIMAL CHECK (\"capacity\" >= 0 AND \"capacity\" <= 1000)"),
        "区间边界是十进制时必须是数值字面量：{device}"
    );
}

#[test]
fn ddl_constraint_defs_become_table_level_constraints() {
    let ddl = export_sql_ddl(&demo_graph()).unwrap();
    assert!(ddl
        .ddl()
        .contains("CONSTRAINT \"unique_sn\" UNIQUE (\"sn\")"));
    // 可映射的约束不应产生有损诊断。
    assert!(
        !ddl
            .diagnostics()
            .iter()
            .any(|d| d.subject.as_deref() == Some("pv:unique_sn")),
        "可映射的 unique 约束不该被报成有损"
    );
}

#[test]
fn ddl_non_numeric_range_bounds_degrade_to_string_literals() {
    // 区间边界不是十进制数（例如日期）⇒ 字符串字面量，且引号被转义。
    let mut schema = demo_schema();
    let mut property =
        PropertyDef::new("pv:Alarm.code", "pv:Alarm", "code", DataType::Date);
    property.range = Some(ValueRange::new(Some("2024-01-01".into()), None));
    schema.add_property(property);
    let ddl = export_sql_ddl(&Graph::new(schema)).unwrap();
    assert!(
        ddl.ddl().contains("\"code\" DATE CHECK (\"code\" >= '2024-01-01')"),
        "{}",
        ddl.ddl()
    );
}

// ---------------------------------------------------------------------------
// 3. 有损清单（05 Q-08）与「丢弃必报诊断」（R4）
// ---------------------------------------------------------------------------

#[test]
fn ddl_header_carries_the_loss_list() {
    let ddl = export_sql_ddl(&demo_graph()).unwrap();
    let header = ddl
        .ddl()
        .lines()
        .take_while(|line| line.starts_with("--") || line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        header.contains("有损清单（05 Q-08"),
        "文件头必须有有损清单：{header}"
    );
    for item in LOSS_ITEMS {
        assert!(
            header.contains(&format!("[{}]", item.id)),
            "文件头缺清单项 {}",
            item.id
        );
    }
    assert!(header.contains("ONTO-LINT-008"), "清单要写明对应诊断码");
    // 清单项 id 唯一且 kebab-case（用例与评审按 id 断言）。
    let mut ids: Vec<&str> = LOSS_ITEMS.iter().map(|item| item.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), LOSS_ITEMS.len());
    for id in ids {
        assert!(
            id.chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-'),
            "非 kebab-case: {id}"
        );
        assert!(loss_item(id).is_some());
    }
}

#[test]
fn each_occurring_loss_reports_lint_008_with_subject() {
    // 造一个「每种有损都发生一次」的模型。
    let mut schema = Schema::new("pv");
    schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
    let mut parent = TypeDef::new("pv:Asset", "Asset", TypeKind::Entity);
    parent.is_abstract = true;
    parent.label = Some("资产".into());
    schema.add_type(parent);
    let mut child = TypeDef::new("pv:Device", "Device", TypeKind::Entity);
    child.parent = Some("pv:Asset".into());
    schema.add_type(child);
    let mut tags = PropertyDef::new(
        "pv:Device.tags",
        "pv:Device",
        "tags",
        DataType::List(Box::new(DataType::String)),
    );
    tags.span = Some(onto_core::api::SourceSpan::new("model.onto", 3, 3));
    schema.add_property(tags);
    schema.add_property(PropertyDef::new(
        "pv:Device.payload",
        "pv:Device",
        "payload",
        DataType::Json,
    ));
    let mut relation = RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Device");
    relation.src_card = Cardinality::parse("1..1").unwrap();
    relation.dst_card = Cardinality::parse("1..1").unwrap();
    relation.acyclic = true;
    relation.inverse = Some("pv:hosts".into());
    schema.add_relation(relation);
    let mut unsupported = ConstraintDef::new("pv:no_cycle", ConstraintKind::Acyclic, "pv:Device");
    unsupported.params = vec!["located_at".into()];
    schema.add_constraint(unsupported);
    let mut unresolved = ConstraintDef::new("pv:ghost", ConstraintKind::Unique, "pv:Nope");
    unresolved.params = vec!["sn".into()];
    schema.add_constraint(unresolved);

    let mut graph = Graph::new(schema);
    let mut entity = Entity::new("pv:Device/D1", "pv:Device");
    entity.evidence_refs = vec!["ev:1".into()];
    entity.temporal = Bitemporal::new().with_tx_from("2024-01-01T00:00:00Z");
    graph.add_entity(entity).unwrap();
    graph.add_relation(RelationInstance::new("pv:located_at/1", "pv:located_at", "pv:Device/D1", "pv:Device/D1"))
        .unwrap();
    graph.add_assertion(Assertion::new("pv:Device/D1", "sn", serde_json::json!("D1")));

    let ddl = export_sql_ddl(&graph).unwrap();
    let reported: Vec<&str> = ddl
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.code, codes::LINT_008);
            assert_eq!(diagnostic.severity, Severity::Warning);
            assert!(diagnostic.hint.is_some(), "有损必须给替代方案");
            diagnostic.subject.as_deref().unwrap_or("<model>")
        })
        .collect();

    for item in [
        "inheritance",
        "multi-valued",
        "json-datatype",
        "type-metadata",
        "abstract-type",
        "relation-cardinality",
        "relation-metadata",
        "constraint-unsupported",
        "constraint-unresolved",
        "namespace-iri-base",
        "instance-data",
        "assertions",
        "evidence",
        "temporal",
        "source-span",
    ] {
        let summary = loss_item(item).expect("清单项存在").summary;
        assert!(
            ddl.diagnostics().iter().any(|d| d.message == summary),
            "清单项 {item} 发生了但没报诊断"
        );
    }
    // 主体归属：能归到单个对象的必须归（否则「哪张表有损」丢失）。
    assert!(reported.contains(&"pv:Device"));
    assert!(reported.contains(&"pv:Device.tags"));
    assert!(reported.contains(&"pv:no_cycle"));
    assert!(reported.contains(&"pv:ghost"));
    assert!(reported.contains(&"<model>"));
}

#[test]
fn same_loss_is_reported_once_per_subject() {
    // 两个 list 属性 ⇒ 两条（主体不同）；同一属性只报一次。
    let mut schema = demo_schema();
    schema.add_property(PropertyDef::new(
        "pv:Device.tags",
        "pv:Device",
        "tags",
        DataType::List(Box::new(DataType::String)),
    ));
    let ddl = export_sql_ddl(&Graph::new(schema)).unwrap();
    let multi: Vec<&Option<String>> = ddl
        .diagnostics()
        .iter()
        .filter(|d| d.message == loss_item("multi-valued").unwrap().summary)
        .map(|d| &d.subject)
        .collect();
    assert_eq!(multi.len(), 1, "同一主体的同一有损项只报一次");
    assert_eq!(multi[0].as_deref(), Some("pv:Device.tags"));
}

// ---------------------------------------------------------------------------
// 4. 无法表达 ⇒ 报错，不静默改名
// ---------------------------------------------------------------------------

#[test]
fn property_named_id_conflicts_with_reserved_column() {
    let mut schema = demo_schema();
    schema.add_property(PropertyDef::new(
        "pv:Device.id",
        "pv:Device",
        ID_COLUMN,
        DataType::String,
    ));
    let error = export_sql_ddl(&Graph::new(schema)).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
    assert!(error.message.contains("id"), "{}", error.message);
}

#[test]
fn relation_target_without_type_is_reported_not_written_dangling() {
    let mut schema = demo_schema();
    let mut relation = RelationDef::new("pv:orphan", "orphan", "pv:Device", "pv:Nowhere");
    relation.src_card = Cardinality::parse("1..1").unwrap();
    relation.dst_card = Cardinality::parse("0..*").unwrap();
    schema.add_relation(relation);
    let error = export_sql_ddl(&Graph::new(schema)).unwrap_err();
    assert_eq!(error.code, codes::EXPORT_001);
    assert!(error.message.contains("pv:Nowhere"), "{}", error.message);
}

#[test]
fn empty_schema_has_no_create_table_statement() {
    let ddl = export_sql_ddl(&Graph::new(Schema::new("pv"))).unwrap();
    assert!(
        !ddl.ddl().contains("CREATE TABLE \""),
        "空模型不许生成表"
    );
    assert!(ddl.ddl().contains("不含 CREATE TABLE 语句"));
    assert!(ddl.diagnostics().is_empty(), "空模型没有可丢失的东西");
}

// ---------------------------------------------------------------------------
// 5. 确定性（R5）
// ---------------------------------------------------------------------------

#[test]
fn ddl_is_byte_identical_across_two_runs() {
    let graph = malicious_graph();
    let first = export_sql_ddl(&graph).unwrap();
    let second = export_sql_ddl(&graph).unwrap();
    assert_eq!(first.bytes(), second.bytes(), "两次导出必须逐字节相同（R5）");
    // 诊断序列也必须确定。
    assert_eq!(diagnostics_of(&first), diagnostics_of(&second));
    // 不含时间戳/绝对路径这类非确定成分。
    let text = first.ddl();
    assert!(!text.contains("/Users/"), "不许写绝对路径");
    assert!(!text.contains("/tmp/"), "不许写绝对路径");
}

// ---------------------------------------------------------------------------
// 6. 目标库可解析（AC-08）
// ---------------------------------------------------------------------------

/// 极简 SQL 结构校验器：**只**验证「引号/括号/语句边界是否闭合」。
///
/// 这是「目标库可解析」的**退化路径**（本机没有 sqlite3 时用它），因此它自己也要
/// 能红——见 `validator_catches_unbalanced_quotes`。
fn validate_structure(ddl: &str) -> Result<Vec<String>, String> {
    let bytes = ddl.as_bytes();
    let mut i = 0;
    let mut tables = Vec::new();
    let mut depth = 0i32;
    let mut statements = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                loop {
                    if i >= bytes.len() {
                        return Err(format!("未闭合的 {} 定界符", quote as char));
                    }
                    if bytes[i] == quote {
                        if i + 1 < bytes.len() && bytes[i + 1] == quote {
                            i += 2; // 双写转义
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return Err("括号不配对".to_owned());
                }
            }
            b';' => {
                if depth != 0 {
                    return Err("语句在括号内结束".to_owned());
                }
                statements += 1;
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return Err("括号未闭合".to_owned());
    }
    if statements == 0 && ddl.contains("CREATE TABLE") {
        return Err("有 CREATE TABLE 但没有语句结束符 `;`".to_owned());
    }
    for line in ddl.lines() {
        if let Some(rest) = line.strip_prefix("CREATE TABLE ") {
            tables.push(rest.trim_end_matches(" (").to_owned());
        }
    }
    Ok(tables)
}

#[test]
fn validator_catches_unbalanced_quotes() {
    // 校验器自己必须会红，否则「通过」不是证据。
    assert!(validate_structure("CREATE TABLE \"a (\"id\" TEXT);").is_err());
    assert!(validate_structure("CREATE TABLE \"a\" (\"id\" TEXT;").is_err());
    assert!(validate_structure("CREATE TABLE \"a\" (\"id\" TEXT);").is_ok());
}

#[test]
fn malicious_names_stay_inside_their_identifiers() {
    let ddl = export_sql_ddl(&malicious_graph()).unwrap();
    let text = ddl.ddl();
    let tables = validate_structure(text).expect("结构必须闭合");
    // 只有两张表：载荷被定界，没有多出 `DROP TABLE` 语句。
    assert_eq!(tables.len(), 2, "{tables:?}");
    assert_eq!(text.matches("CREATE TABLE ").count(), 2);
    assert!(!text.contains("DROP TABLE pv:Station;"), "注入逃出了标识符");
    // 载荷原样出现在定界标识符里（不静默净化）。
    assert!(text.contains("x\"\"; DROP TABLE \"\"pv:Station\"\"; --\\order'select"));
    // 枚举字面量与区间边界都被定界（单引号定界里 `"` 无需转义，`'` 双写）。
    assert!(
        text.contains("IN ('x\"; DROP TABLE \"pv:Station\"; --\\order''select''', 'ok')"),
        "枚举字面量应原样承载载荷：{text}"
    );
    assert!(text.contains("<= '10; DROP TABLE t'"));
}

/// 真实目标库解析：`sqlite3` 可用时跑，否则打印 NOT-RUN 声明（不假装通过）。
#[test]
fn ddl_parses_in_real_sqlite3() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    if Command::new("sqlite3").arg("--version").output().is_err() {
        eprintln!(
            "NOT-RUN ddl_parses_in_real_sqlite3: 本机没有 sqlite3；已用 validate_structure + \
             malicious_names_stay_inside_their_identifiers 覆盖结构闭合与定界，但「真实目标库解析通过」这一级未触发"
        );
        return;
    }

    for (label, graph) in [("demo", demo_graph()), ("malicious", malicious_graph())] {
        let ddl = export_sql_ddl(&graph).unwrap();
        let mut child = Command::new("sqlite3")
            .arg(":memory:")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("启动 sqlite3");
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(ddl.bytes())
            .expect("写 DDL");
        let output = child.wait_with_output().expect("等待 sqlite3");
        assert!(
            output.status.success(),
            "{label}: sqlite3 拒绝该 DDL（exit={:?}）：{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stderr.is_empty(),
            "{label}: sqlite3 有解析告警：{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
