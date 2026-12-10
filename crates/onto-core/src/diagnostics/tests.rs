//! 码表自检：格式合法、覆盖 `03-接口与命令.md` §4 全表、源码字面量单向收录。
//!
//! 第三条是**单向**检查：扫 `crates/*/src` 里出现的每个 `ONTO-<族>-<3位序号>`
//! 字面量，都必须在注册表内。反向孤儿检查（注册表里有、源码里没人用）不在这里做，
//! 留给 W3 的 @acceptance。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{by_severity, lookup, table, validate_code_format, CodeFormatError, Family};
use crate::api::Severity;

/// `03-接口与命令.md` §4 的 25 个码，**硬编码**（不去解析 md，避免“读文档猜期望”）。
const EXPECTED_CODES: &[&str] = &[
    "ONTO-PARSE-001",
    "ONTO-TYPE-001",
    "ONTO-CARD-001",
    "ONTO-REF-001",
    "ONTO-CYCLE-001",
    "ONTO-KEY-001",
    "ONTO-TIME-001",
    "ONTO-EVID-001",
    "ONTO-LINT-001",
    "ONTO-LINT-002",
    "ONTO-LINT-003",
    "ONTO-LINT-004",
    "ONTO-LINT-005",
    "ONTO-LINT-006",
    "ONTO-LINT-007",
    "ONTO-LINT-008",
    "ONTO-LINT-009",
    "ONTO-CONFLICT-001",
    "ONTO-QUERY-001",
    "ONTO-EXPORT-001",
    "ONTO-STORE-001",
    "ONTO-SEC-001",
    "ONTO-IO-001",
    "ONTO-LIMIT-001",
    "ONTO-MCP-001",
    "ONTO-INTERNAL-001",
];

#[test]
fn code_table_entries_are_well_formed() {
    let entries = table();
    assert!(
        entries.len() >= 25,
        "码表条目数 {} 少于 03 §4 的 25 条",
        entries.len()
    );

    for entry in entries {
        // 1) 码形状合法，且族段与登记的 family 一致。
        let family = validate_code_format(entry.code).unwrap_or_else(|err| {
            panic!("码 {:?} 格式非法：{err}", entry.code);
        });
        assert_eq!(
            family, entry.family,
            "码 {:?} 的族段与登记族不一致",
            entry.code
        );

        // 2) 默认级别必须是三个合法取值之一，并能原样回读。
        let severity_text = entry.default_severity.as_str();
        assert_eq!(
            Severity::parse(severity_text),
            Some(entry.default_severity),
            "码 {:?} 的默认级别 {:?} 不是合法级别",
            entry.code,
            severity_text
        );

        // 3) 文案字段非空；关联 AC 一律形如 AC-NN 且至少含覆盖全表的 AC-15。
        assert!(!entry.meaning.is_empty(), "码 {:?} 缺含义", entry.code);
        assert!(!entry.trigger.is_empty(), "码 {:?} 缺触发条件", entry.code);
        assert!(
            entry.acs.contains(&"AC-15"),
            "码 {:?} 必须关联 AC-15（码表与实现一致）",
            entry.code
        );
        for ac in entry.acs {
            let digits = ac.strip_prefix("AC-").unwrap_or_else(|| {
                panic!("码 {:?} 的关联 AC {:?} 不是 AC-NN 形式", entry.code, ac)
            });
            assert!(
                digits.len() >= 2 && digits.bytes().all(|b| b.is_ascii_digit()),
                "码 {:?} 的关联 AC {:?} 不是 AC-NN 形式",
                entry.code,
                ac
            );
        }
    }

    // 4) 表须按码字典序排列且无重复——这是“同输入同输出”的一半。
    let codes: Vec<&str> = entries.iter().map(|e| e.code).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    assert_eq!(codes, sorted, "码表未按码字典序排列");
    sorted.dedup();
    assert_eq!(sorted.len(), codes.len(), "码表存在重复码");

    // 5) 同族内序号不重复（格式层面已保证 3 位，这里查语义层面）。
    let mut seen: BTreeSet<(&'static str, String)> = BTreeSet::new();
    for entry in entries {
        let serial = entry.code[entry.code.len() - 3..].to_string();
        assert!(
            seen.insert((entry.family.as_str(), serial.clone())),
            "族 {:?} 内序号 {:?} 重复",
            entry.family,
            serial
        );
    }
}

#[test]
fn code_table_covers_doc_section_4() {
    let actual: BTreeSet<&str> = table().iter().map(|e| e.code).collect();
    let expected: BTreeSet<&str> = EXPECTED_CODES.iter().copied().collect();

    let missing: Vec<&&str> = expected.difference(&actual).collect();
    let extra: Vec<&&str> = actual.difference(&expected).collect();
    assert!(missing.is_empty(), "03 §4 的码未登记进码表：{missing:?}");
    assert!(
        extra.is_empty(),
        "码表里有 03 §4 之外的码（要么补文档，要么删掉）：{extra:?}"
    );
    assert_eq!(actual.len(), 26, "码表条目数应与 03 §4 的 26 条一致");

    // 默认级别抽样对照 03 §4（lint 三类级别是唯一非 error 的码）。
    let warnings = by_severity(Severity::Warning)
        .map(|e| e.code)
        .collect::<Vec<_>>();
    assert_eq!(
        warnings,
        vec![
            "ONTO-LINT-001",
            "ONTO-LINT-003",
            "ONTO-LINT-004",
            "ONTO-LINT-005",
            "ONTO-LINT-008",
        ],
        "warning 级码集合与 03 §4 不一致"
    );
    let infos = by_severity(Severity::Info)
        .map(|e| e.code)
        .collect::<Vec<_>>();
    assert_eq!(
        infos,
        // 009（降级有损）自 v0.1.3 起为 info：Q-14 的升级触发条件（CI 严格门禁）已出现
        vec![
            "ONTO-LINT-002",
            "ONTO-LINT-006",
            "ONTO-LINT-007",
            "ONTO-LINT-009",
        ],
        "info 级码集合与 03 §4 不一致"
    );
    assert_eq!(
        by_severity(Severity::Error).count(),
        17,
        "error 级码数应与 03 §4 一致（25 - 5 warning - 3 info）"
    );
}

#[test]
fn every_onto_literal_in_sources_is_in_registry() {
    let crates = repo_root().join("crates");
    let files = rs_files_under_crate_sources(&crates);
    assert!(
        !files.is_empty(),
        "没扫到任何 .rs 源文件，扫描根 = {}",
        crates.display()
    );

    let mut scanned = 0usize;
    let mut offenders: Vec<String> = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|err| panic!("读不到 {}：{err}", path.display()));
        let relative = path.strip_prefix(&crates).unwrap_or(path);
        for code in extract_codes(&text) {
            scanned += 1;
            if lookup(&code).is_none() {
                offenders.push(format!("crates/{}: {code}", relative.display()));
            }
        }
    }

    assert!(
        scanned > 0,
        "一个 ONTO- 字面量都没扫到；扫描根 = {}，文件数 = {}",
        crates.display(),
        files.len()
    );
    assert!(
        offenders.is_empty(),
        "以下源码字面量不在码表内（新增码请走 docs/diagnostic-codes.md §四 的流程）：{offenders:#?}"
    );
}

#[test]
fn lookup_and_severity_filter_are_deterministic() {
    // lookup 命中登记的码，返回的族与码前缀一致；未登记的码返回 None。
    let ref_001 = lookup("ONTO-REF-001").expect("ONTO-REF-001 必须已登记");
    assert_eq!(ref_001.family, Family::Ref);
    assert_eq!(ref_001.default_severity, Severity::Error);
    assert_eq!(
        lookup("ONTO-LINT-001").unwrap().default_severity,
        Severity::Warning
    );
    assert!(
        lookup(&build_code("REF", "999")).is_none(),
        "未登记的码不得命中"
    );
    assert!(lookup("onto-ref-001").is_none(), "码大小写敏感");

    // 过滤保持表序：两次调用结果一致，且顺序等于表内出现顺序。
    let first: Vec<&str> = by_severity(Severity::Error).map(|e| e.code).collect();
    let second: Vec<&str> = by_severity(Severity::Error).map(|e| e.code).collect();
    assert_eq!(first, second, "按级别过滤的两次结果不一致");

    let in_table: Vec<&str> = table()
        .iter()
        .filter(|e| e.default_severity == Severity::Error)
        .map(|e| e.code)
        .collect();
    assert_eq!(first, in_table, "按级别过滤未保持表序");

    // 全部级别过滤后互不重叠、并集等于全表。
    let total = by_severity(Severity::Error).count()
        + by_severity(Severity::Warning).count()
        + by_severity(Severity::Info).count();
    assert_eq!(total, table().len(), "三个级别的过滤结果未覆盖全表");
}

#[test]
fn code_format_validation_rejects_bad_shapes() {
    assert_eq!(validate_code_format("ONTO-PARSE-001"), Ok(Family::Parse));
    assert_eq!(
        validate_code_format("ONTO-INTERNAL-001"),
        Ok(Family::Internal)
    );

    let rejected: [(String, CodeFormatError); 11] = [
        ("PARSE-001".to_string(), CodeFormatError::MissingPrefix),
        ("onto-parse-001".to_string(), CodeFormatError::MissingPrefix),
        ("ONTO-".to_string(), CodeFormatError::MissingFamily),
        ("ONTO--001".to_string(), CodeFormatError::MissingFamily),
        (build_code("FOO", "001"), CodeFormatError::UnknownFamily),
        ("ONTO-parse-001".to_string(), CodeFormatError::UnknownFamily),
        ("ONTO-PARSE".to_string(), CodeFormatError::BadSerial),
        ("ONTO-PARSE-01".to_string(), CodeFormatError::BadSerial),
        ("ONTO-PARSE-0001".to_string(), CodeFormatError::BadSerial),
        ("ONTO-PARSE-01a".to_string(), CodeFormatError::BadSerial),
        (
            "ONTO-PARSE-001-EXTRA".to_string(),
            CodeFormatError::TrailingSegment,
        ),
    ];
    for (input, expected) in rejected {
        assert_eq!(
            validate_code_format(&input),
            Err(expected),
            "输入 {input:?} 应被拒绝为 {expected:?}"
        );
    }
}

/// 运行时拼码：用例里的**反例**不能以字面量出现，否则会被
/// `every_onto_literal_in_sources_is_in_registry` 当成真事码扫到。
fn build_code(family: &str, serial: &str) -> String {
    format!("ONTO-{family}-{serial}")
}

/// 仓库根：`CARGO_MANIFEST_DIR` = `crates/onto-core`。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("仓库根不可解析")
}

/// 收集 `crates/<crate>/src/**/*.rs`，按路径排序（确定性）。
fn rs_files_under_crate_sources(crates: &Path) -> Vec<PathBuf> {
    let mut crate_dirs = read_dir_sorted(crates);
    crate_dirs.retain(|p| p.is_dir());
    let mut files = Vec::new();
    for crate_dir in crate_dirs {
        let src = crate_dir.join("src");
        if src.is_dir() {
            collect_rs_files(&src, &mut files);
        }
    }
    files.sort();
    files
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for path in read_dir_sorted(dir) {
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("读不到目录 {}：{err}", dir.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|err| panic!("目录项不可读：{err}"))
                .path()
        })
        .collect();
    paths.sort();
    paths
}

/// 从源码文本里抽出形如 `ONTO-<族>-<3位序号>` 的字面量（不含 `ONTO-<AREA>-<NNN>`
/// 这类占位写法；序号多于 3 位也不认，避免把 `ONTO-PARSE-0001` 截成合法码）。
fn extract_codes(text: &str) -> Vec<String> {
    const PREFIX: &str = "ONTO-";
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + PREFIX.len() <= bytes.len() {
        if &bytes[i..i + PREFIX.len()] != PREFIX.as_bytes() {
            i += 1;
            continue;
        }
        let mut j = i + PREFIX.len();
        while j < bytes.len() && bytes[j].is_ascii_uppercase() {
            j += 1;
        }
        let family_len = j - (i + PREFIX.len());
        if family_len > 0 && j < bytes.len() && bytes[j] == b'-' {
            let serial_start = j + 1;
            let mut k = serial_start;
            while k < bytes.len() && bytes[k].is_ascii_digit() {
                k += 1;
            }
            let at_boundary = k == bytes.len() || !bytes[k].is_ascii_digit();
            if k - serial_start == 3 && at_boundary {
                out.push(text[i..k].to_string());
            }
            i = k;
        } else {
            i = j;
        }
    }
    out
}
