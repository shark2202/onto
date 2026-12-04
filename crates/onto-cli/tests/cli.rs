//! `onto` CLI 的**命令级**验收（brief #50 的 5 条 AC 逐条对应，另加确定性与退出码）。
//!
//! 判据只认「进程 + 退出码 + 真实 stdout」，不 import 被测实现（与 04 §十二 的
//! 验收纪律一致）。fixture 只读，不写：`tests/fixtures/**` 归 @fixtures。
//!
//! 复跑：`cargo test -p onto-cli`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_onto");

// ---------------------------------------------------------------------------
// 测试脚手架
// ---------------------------------------------------------------------------

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// 仓库根：AC 命令按 04 §十二 的字面路径跑（`tests/fixtures/...`）。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 独立的临时根目录；测试之间不共享状态。
fn temp_root(tag: &str) -> PathBuf {
    let mut root = std::env::temp_dir();
    root.push(format!("onto-cli-test-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

/// 把 fixture 复制进临时根（沙箱内路径都能用相对路径）。
fn copy_fixture(root: &Path, name: &str, as_name: &str) -> PathBuf {
    let target = root.join(as_name);
    fs::copy(fixture(name), &target).unwrap();
    target
}

/// 跑一次 CLI，返回 `(退出码, stdout, stderr)`。
fn run(root: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(BIN)
        .args(["--root", root.to_str().unwrap()])
        .args(args)
        .output()
        .expect("启动 onto 失败");
    (
        output.status.code().expect("进程被信号杀死"),
        String::from_utf8(output.stdout).expect("stdout 不是 UTF-8"),
        String::from_utf8(output.stderr).expect("stderr 不是 UTF-8"),
    )
}

fn envelope(stdout: &str) -> Value {
    let line = stdout.lines().next().unwrap_or_default();
    serde_json::from_str(line).unwrap_or_else(|e| panic!("stdout 不是单个 JSON 对象: {e}\n{stdout}"))
}

fn codes_of(envelope: &Value) -> Vec<String> {
    envelope["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap().to_string())
        .collect()
}

fn first_diagnostic<'a>(envelope: &'a Value, code: &str) -> &'a Value {
    envelope["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == code)
        .unwrap_or_else(|| panic!("期望出现 {code}，实际: {:?}", codes_of(envelope)))
}

fn no_tmp_residue(dir: &Path) -> bool {
    match fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")),
        Err(_) => true,
    }
}

// ---------------------------------------------------------------------------
// AC-01：eval 解析失败 → 退出码非 0，ONTO-PARSE-001 带 file/line/column
// ---------------------------------------------------------------------------

#[test]
fn ac01_eval_parse_error_exits_nonzero_with_position() {
    // 字面命令（04 §十二 AC-01）：解析失败时 eval 不写任何东西，所以在仓库根跑是安全的。
    let (code, stdout, _) = run(
        &repo_root(),
        &["eval", "--json", "tests/fixtures/invalid/parse-error.onto"],
    );
    assert_ne!(code, 0, "解析失败必须非 0");
    assert_eq!(code, 1, "error 级诊断 → 退出码 1（03 §2.3）");
    let env = envelope(&stdout);
    assert_eq!(env["ok"], Value::Bool(false));
    let diag = first_diagnostic(&env, "ONTO-PARSE-001");
    assert_eq!(diag["severity"], "error");
    assert_eq!(
        diag["span"]["file"],
        "tests/fixtures/invalid/parse-error.onto",
        "span.file 必须是相对 --root 的路径（不出绝对路径）"
    );
    assert!(diag["span"]["line"].as_u64().unwrap() >= 1);
    assert!(diag["span"]["column"].as_u64().unwrap() >= 1);
}

// ---------------------------------------------------------------------------
// AC-02：validate 悬空引用 → 退出码 1，ONTO-REF-001 带 subject+span+hint
// ---------------------------------------------------------------------------

#[test]
fn ac02_validate_dangling_ref_has_subject_span_hint() {
    // 字面命令（04 §十二 AC-02）；validate 从不写盘。
    let (code, stdout, _) = run(
        &repo_root(),
        &["validate", "--json", "tests/fixtures/invalid/dangling-ref.onto"],
    );
    assert_eq!(code, 1);
    let env = envelope(&stdout);
    assert_eq!(env["ok"], Value::Bool(false));
    let diag = first_diagnostic(&env, "ONTO-REF-001");
    assert_eq!(diag["subject"], "D1.station", "subject 必须是源实体字段");
    assert_eq!(
        diag["span"]["file"],
        "tests/fixtures/invalid/dangling-ref.onto"
    );
    assert!(diag["span"]["line"].as_u64().unwrap() > 0);
    let hint = diag["hint"].as_str().expect("必须有 hint");
    assert!(!hint.is_empty(), "hint 不能是空串");
    assert!(
        diag["message"].as_str().unwrap().contains("ST9"),
        "要指出缺失的目标"
    );
}

// ---------------------------------------------------------------------------
// AC-03：tx begin → 写入非法数据 → rollback → 快照哈希与事务前一致
// ---------------------------------------------------------------------------

#[test]
fn ac03_tx_rejects_illegal_write_and_rollback_restores_hash() {
    let root = temp_root("ac03");
    copy_fixture(&root, "tx/snapshot-base.onto", "snapshot-base.onto");
    copy_fixture(&root, "tx/illegal-write.onto", "illegal-write.onto");
    copy_fixture(&root, "merge/base.onto", "other.onto");

    let (code, stdout, _) = run(&root, &["eval", "--json", "snapshot-base.onto"]);
    assert_eq!(code, 0, "基线必须干净：{stdout}");
    let snapshot = root.join(".onto/snapshot.json");
    let before = fs::read(&snapshot).expect("eval 必须落盘快照");

    let (code, stdout, _) = run(&root, &["tx", "begin", "--json", "--id", "tx-0001"]);
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["status"], "open");
    assert_eq!(env["data"]["base_hash"].as_str().unwrap().starts_with("fnv1a64:"), true);

    // (1) 非法数据：拒绝写入，快照一个字节都不动
    let (code, stdout, _) = run(&root, &["tx", "write", "--json", "--id", "tx-0001", "--file", "illegal-write.onto"]);
    assert_eq!(code, 1, "非法写入必须红：{stdout}");
    let env = envelope(&stdout);
    assert!(codes_of(&env).iter().any(|c| c == "ONTO-REF-001"));
    assert!(codes_of(&env).iter().any(|c| c == "ONTO-KEY-001"));
    assert_eq!(fs::read(&snapshot).unwrap(), before, "拒绝写入时快照不得变化");

    // (2) 合法数据写进去，证明快照真的会变
    let (code, stdout, _) = run(&root, &["tx", "write", "--json", "--id", "tx-0001", "--file", "other.onto"]);
    assert_eq!(code, 0, "{stdout}");
    let staged = fs::read(&snapshot).unwrap();
    assert_ne!(staged, before, "合法写入必须真的改变快照，否则回滚判据没有意义");

    // (3) 回滚：快照字节必须回到事务前
    let (code, stdout, _) = run(&root, &["tx", "rollback", "--json", "--id", "tx-0001"]);
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["status"], "rolled_back");
    assert_eq!(fs::read(&snapshot).unwrap(), before, "回滚后快照字节必须与事务前一致");
    assert_eq!(
        env["data"]["snapshot_hash"].as_str().unwrap(),
        env["data"]["base_hash"].as_str().unwrap(),
        "回滚后哈希必须等于基线哈希"
    );
    assert!(no_tmp_residue(&root.join(".onto")), "不得残留 .tmp");
    assert!(!root.join(".onto/lock").exists(), "回滚必须释放锁");
    // 事务状态清干净：同 id 可以重新 begin
    let (code, _, _) = run(&root, &["tx", "begin", "--json", "--id", "tx-0001"]);
    assert_eq!(code, 0);
    assert_eq!(run(&root, &["tx", "rollback", "--json", "--id", "tx-0001"]).0, 0);
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-04：export --format jsonld 出文件，且能被 import_jsonld 回读
// ---------------------------------------------------------------------------

#[test]
fn ac04_export_jsonld_writes_file_and_roundtrips() {
    let root = temp_root("ac04");
    copy_fixture(&root, "tx/snapshot-base.onto", "model.onto");
    let (code, stdout, _) = run(
        &root,
        &["export", "--json", "--format", "jsonld", "--out", "out/model.jsonld", "model.onto"],
    );
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["path"], "out/model.jsonld");
    assert_eq!(env["data"]["format"], "jsonld");

    let path = root.join("out/model.jsonld");
    let bytes = fs::read(&path).expect("必须真的出文件");
    assert_eq!(env["data"]["bytes"].as_u64().unwrap() as usize, bytes.len());

    // 回读：import_jsonld 必须能吃回去，且实体/关系数量与规范字节一致
    let restored = onto_export::jsonld::import_jsonld(&bytes).expect("导出物必须可回读");
    assert_eq!(restored.entity_count(), 2);
    assert_eq!(restored.relation_count(), 1);

    // 默认输出路径（不给 --out）：out/model.jsonld
    let (code, stdout, _) = run(&root, &["export", "--json", "--format", "jsonld", "model.onto"]);
    assert_eq!(code, 0, "{stdout}");
    assert_eq!(envelope(&stdout)["data"]["path"], "out/model.jsonld");

    // 不带源文件：从 .onto/snapshot.json 导出
    let (code, _, _) = run(&root, &["eval", "--json", "model.onto"]);
    assert_eq!(code, 0);
    let (code, stdout, _) = run(&root, &["export", "--json", "--format", "jsonld"]);
    assert_eq!(code, 0, "{stdout}");
    assert_eq!(envelope(&stdout)["data"]["source"], ".onto/snapshot.json");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-05：--out 越界 → ONTO-SEC-001，且一个字节都不写
// ---------------------------------------------------------------------------

#[test]
fn ac05_out_path_escape_is_rejected_without_writing() {
    let root = temp_root("ac05");
    copy_fixture(&root, "tx/snapshot-base.onto", "model.onto");
    fs::create_dir_all(root.join("sub")).unwrap();

    let outside = std::env::temp_dir().join(format!("onto-cli-escape-{}.jsonld", std::process::id()));
    let _ = fs::remove_file(&outside);

    // (1) 相对路径往上逃
    let (code, stdout, _) = run(
        &root,
        &["export", "--json", "--format", "jsonld", "--out", "../../etc/passwd", "model.onto"],
    );
    assert_eq!(code, 5, "越界是安全错误 → 退出码 5（03 §2.3）");
    let env = envelope(&stdout);
    assert_eq!(codes_of(&env), vec!["ONTO-SEC-001".to_string()]);
    assert_eq!(env["ok"], Value::Bool(false));

    // (2) 绝对路径指向沙箱外：同样拒绝
    let abs = outside.to_str().unwrap();
    let (code, stdout, _) = run(
        &root,
        &["export", "--json", "--format", "jsonld", "--out", abs, "model.onto"],
    );
    assert_eq!(code, 5);
    assert_eq!(codes_of(&envelope(&stdout)), vec!["ONTO-SEC-001".to_string()]);
    assert!(!outside.exists(), "越界的输出路径不得产生任何文件");

    // (3) 沙箱内正常路径仍然可以写（不是把功能一刀切掉）
    let (code, _, _) = run(
        &root,
        &["export", "--json", "--format", "jsonld", "--out", "sub/model.jsonld", "model.onto"],
    );
    assert_eq!(code, 0);
    assert!(root.join("sub/model.jsonld").exists());
    // 沙箱里除了 .onto/ 的临时文件，不许有越界产物
    assert!(no_tmp_residue(&root));
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 确定性（R4）：两次运行字节相同
// ---------------------------------------------------------------------------

#[test]
fn cli_output_is_byte_identical_across_runs() {
    let root = temp_root("determinism");
    copy_fixture(&root, "invalid/dangling-ref.onto", "dangling.onto");
    copy_fixture(&root, "tx/snapshot-base.onto", "clean.onto");

    for args in [
        vec!["validate", "--json", "dangling.onto"],
        vec!["eval", "--json", "clean.onto"],
        vec!["eval", "--json", "clean.onto"],
    ] {
        let first = run(&root, &args);
        let second = run(&root, &args);
        assert_eq!(first.0, second.0);
        assert_eq!(first.1, second.1, "同一输入两次运行的 stdout 必须逐字节相同: {args:?}");
    }

    let first = fs::read(root.join(".onto/snapshot.json")).unwrap();
    let _ = run(&root, &["eval", "--json", "clean.onto"]);
    let second = fs::read(root.join(".onto/snapshot.json")).unwrap();
    assert_eq!(first, second, "重跑 eval 的快照字节必须相同");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 退出码与用法错误（03 §2.3）
// ---------------------------------------------------------------------------

#[test]
fn usage_errors_exit_two_and_unknown_command_is_not_silently_ok() {
    let root = temp_root("usage");
    let (code, stdout, stderr) = run(&root, &["frobnicate"]);
    assert_eq!(code, 2);
    assert!(stdout.is_empty(), "--json 之外不应往 stdout 写自由文本");
    assert!(stderr.contains("未知命令"));

    let (code, _, stderr) = run(&root, &["eval"]);
    assert_eq!(code, 2, "缺源文件是用法错误");
    assert!(stderr.contains("源文件"));

    // P0 未实现的参数不静默接受
    let (code, _, stderr) = run(&root, &["validate", "--trace", "x.onto"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("未知参数"));

    // 未实现的导出格式：用已列码 ONTO-EXPORT-001 报错，不假装成功
    copy_fixture(&root, "tx/snapshot-base.onto", "model.onto");
    let (code, stdout, _) = run(&root, &["export", "--json", "--format", "shacl", "model.onto"]);
    assert_eq!(code, 1);
    assert_eq!(codes_of(&envelope(&stdout)), vec!["ONTO-EXPORT-001".to_string()]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn version_and_help_exit_zero_without_touching_disk() {
    let root = temp_root("version");
    let output = Command::new(BIN).arg("--version").output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("onto "));
    assert!(text.contains("model_format 0.1"));

    let output = Command::new(BIN).arg("--help").output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn validate_without_source_checks_the_snapshot_and_lint_filters_levels() {
    let root = temp_root("snapshot");
    copy_fixture(&root, "tx/snapshot-base.onto", "model.onto");
    assert_eq!(run(&root, &["eval", "--json", "model.onto"]).0, 0);

    // validate 不带源文件 → 读 .onto/snapshot.json
    let (code, stdout, _) = run(&root, &["validate", "--json"]);
    assert_eq!(code, 0, "{stdout}");
    assert_eq!(envelope(&stdout)["data"]["file"], ".onto/snapshot.json");
    assert_eq!(envelope(&stdout)["data"]["counts"]["entities"], 2);

    // lint --level error 只留 error 级（源文件上的降级有损项都是 info，故被过滤掉）
    let (code, stdout, _) = run(&root, &["lint", "--json", "--level", "error", "model.onto"]);
    assert_eq!(code, 0);
    assert!(codes_of(&envelope(&stdout)).is_empty(), "info 级诊断应被 --level error 过滤");
    let (code, stdout, _) = run(&root, &["lint", "--json", "--level", "info", "model.onto"]);
    assert_eq!(code, 0);
    assert!(!codes_of(&envelope(&stdout)).is_empty(), "info 级应被保留");

    // 没有快照时 validate 报 IO 类错误，退出码 5
    let empty = temp_root("snapshot-empty");
    let (code, stdout, _) = run(&empty, &["validate", "--json"]);
    assert_eq!(code, 5);
    assert!(codes_of(&envelope(&stdout))
        .iter()
        .any(|c| c == "ONTO-IO-001"));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&empty);
}

#[test]
fn tx_refuses_path_traversal_ids_and_double_begin() {
    let root = temp_root("tx-guard");
    copy_fixture(&root, "tx/snapshot-base.onto", "model.onto");
    assert_eq!(run(&root, &["eval", "--json", "model.onto"]).0, 0);

    let (code, stdout, _) = run(&root, &["tx", "begin", "--json", "--id", "../../etc/evil"]);
    assert_eq!(code, 5);
    assert_eq!(codes_of(&envelope(&stdout)), vec!["ONTO-SEC-001".to_string()]);
    assert!(!root.join("../etc/evil.json").exists());

    assert_eq!(run(&root, &["tx", "begin", "--json", "--id", "tx-0001"]).0, 0);
    // 同一 id 二次 begin：拒绝（不静默覆盖基线）
    let (code, stdout, _) = run(&root, &["tx", "begin", "--json", "--id", "tx-0001"]);
    assert_eq!(code, 5);
    assert_eq!(codes_of(&envelope(&stdout)), vec!["ONTO-STORE-001".to_string()]);

    // 没有进行中的事务时 rollback 报 STORE-001，不 silent ok
    let (code, stdout, _) = run(&root, &["tx", "rollback", "--json", "--id", "nope"]);
    assert_eq!(code, 5);
    assert_eq!(codes_of(&envelope(&stdout)), vec!["ONTO-STORE-001".to_string()]);
    assert_eq!(run(&root, &["tx", "rollback", "--json", "--id", "tx-0001"]).0, 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn human_output_carries_code_span_and_hint() {
    let root = temp_root("human");
    copy_fixture(&root, "invalid/parse-error.onto", "parse-error.onto");
    let (code, stdout, _) = run(&root, &["eval", "parse-error.onto"]);
    assert_eq!(code, 1);
    assert!(stdout.contains("ONTO-PARSE-001"));
    assert!(stdout.contains("parse-error.onto:"), "人读输出也要带位置");
    assert!(stdout.contains("hint:"));
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// spec --json（03 §2.1、§八）：语言参考 + 码表的机读准绳（AC-15/S4 依赖）
// ---------------------------------------------------------------------------

/// 从 03 §四 解析诊断码表（与 `tools/acceptance/check.py` 同一口径，不手抄码）。
fn spec_codes_03() -> Vec<String> {
    let text = fs::read_to_string(repo_root().join("03-接口与命令.md")).expect("读 03 规格");
    let mut codes = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("| `ONTO-") else {
            continue;
        };
        let Some((head, _)) = rest.split_once('`') else {
            continue;
        };
        codes.push(format!("ONTO-{head}"));
    }
    codes.sort();
    codes.dedup();
    codes
}

#[test]
fn spec_json_lists_the_whole_code_table_and_every_emitted_code() {
    let root = temp_root("spec");
    let (rc, spec_stdout, _) = run(&root, &["spec", "--json"]);
    assert_eq!(rc, 0, "spec --json 必须退出 0：{spec_stdout}");
    let env = envelope(&spec_stdout);
    assert_eq!(env["ok"], Value::Bool(true));
    assert!(codes_of(&env).is_empty(), "spec 不该有诊断");

    let listed: Vec<String> = env["data"]["codes"]["table"]
        .as_array()
        .expect("data.codes.table 必须是数组")
        .iter()
        .map(|e| e["code"].as_str().unwrap().to_string())
        .collect();
    // 03 §4 全表：规格里的每一条都必须在 spec 输出里（码表与文档一致）
    let want = spec_codes_03();
    assert!(!want.is_empty(), "03 §4 未解析到任何码 —— 规格格式变了");
    for code in &want {
        assert!(listed.contains(code), "onto spec 漏了 {code}");
    }
    assert_eq!(listed.len(), want.len(), "spec 码表与 03 §4 条数不一致");
    assert_eq!(env["data"]["codes"]["families"].as_array().unwrap().len(), 18);

    // 实跑报出的码必须都能查到（03 §八：spec 是机读准绳）
    let (code, stdout, _) = run(
        &repo_root(),
        &["validate", "--json", "tests/fixtures/invalid/multi-code.onto"],
    );
    assert_eq!(code, 1);
    for emitted in codes_of(&envelope(&stdout)) {
        assert!(listed.contains(&emitted), "实跑报出的 {emitted} 不在 spec 码表里");
    }

    // 语言参考摘要不能是空壳
    let keywords = env["data"]["language"]["keywords"].as_array().unwrap();
    assert!(keywords.len() >= 8, "03 §6.1 有 8 个关键字");

    // 两次运行字节相同（R4）
    let (_, spec_again, _) = run(&root, &["spec", "--json"]);
    let (_, spec_first, _) = run(&root, &["spec", "--json"]);
    assert_eq!(spec_first, spec_again, "spec 输出必须逐字节确定");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn spec_rejects_unimplemented_gbnf_instead_of_silently_ignoring() {
    let root = temp_root("spec-gbnf");
    let (code, stdout, stderr) = run(&root, &["spec", "--gbnf"]);
    assert_eq!(code, 2, "未实现参数是用法错误");
    assert!(stdout.is_empty());
    assert!(stderr.contains("--gbnf"), "提示必须点名参数：{stderr}");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-07：eval 按扩展名识别 .jsonld 回读，节点/边/标识集合与源一致（03 §2.1、04 §3.2）
// ---------------------------------------------------------------------------

#[test]
fn ac07_eval_reads_jsonld_and_is_isomorphic_with_the_source() {
    let root = temp_root("ac07");
    copy_fixture(&root, "valid/pv.onto", "model.onto");

    let (code, stdout, _) = run(
        &root,
        &["export", "--json", "--format", "jsonld", "--out", "a.jsonld", "model.onto"],
    );
    assert_eq!(code, 0, "导出必须成功：{stdout}");
    assert!(root.join("a.jsonld").is_file());

    // 源模型：记录标识集合与规范快照
    let (code, src_stdout, _) = run(&root, &["eval", "--json", "--out", "src.snap", "model.onto"]);
    assert_eq!(code, 0, "{src_stdout}");
    let src = envelope(&src_stdout);

    // 回读：不给 --level 也不该有 error；退出码 0（04 §12.1 AC-07「成功即空诊断」）
    let (code, rt_stdout, _) = run(&root, &["eval", "--json", "--out", "rt.snap", "a.jsonld"]);
    assert_eq!(code, 0, "回读必须退出 0：{rt_stdout}");
    let rt = envelope(&rt_stdout);
    assert_eq!(rt["data"]["format"], "jsonld", "回读要标出它读的是 JSON-LD");
    assert_eq!(src["data"]["format"], "onto");
    assert_eq!(rt["data"]["source"], "a.jsonld");
    assert!(codes_of(&rt).is_empty(), "回读的成功路径不该有诊断");

    // 04 §3.2：节点集合（按标识）、边集合（按 from,type,to）、类型集合逐项相等。
    // 先钉住「源侧非空且条数对」（否则两边都缺 identity 也会判相等 —— 假绿），再比相等。
    let src_identity = &src["data"]["identity"];
    assert_eq!(
        src_identity["entities"].as_array().map(Vec::len),
        Some(3),
        "valid/pv.onto 有 3 个实体：{src_identity}"
    );
    assert_eq!(src_identity["relations"].as_array().map(Vec::len), Some(2));
    assert_eq!(src_identity["types"].as_array().map(Vec::len), Some(3));
    assert_eq!(
        src_identity, &rt["data"]["identity"],
        "回读后标识集合必须与源一致"
    );
    assert_eq!(
        src["data"]["counts"]["entities"], rt["data"]["counts"]["entities"]
    );
    assert_eq!(
        src["data"]["counts"]["relations"], rt["data"]["counts"]["relations"]
    );
    assert_eq!(src["data"]["counts"]["types"], rt["data"]["counts"]["types"]);

    // 「每个节点的类型与属性值」「双时态字段」：规范快照里的整段必须逐字节相同
    let src_snapshot: Value = serde_json::from_slice(&fs::read(root.join("src.snap")).unwrap()).unwrap();
    let rt_snapshot: Value = serde_json::from_slice(&fs::read(root.join("rt.snap")).unwrap()).unwrap();
    assert_eq!(
        src_snapshot["model"]["entities"], rt_snapshot["model"]["entities"],
        "节点（含类型、属性值、双时态字段）必须逐字相同"
    );
    assert_eq!(
        src_snapshot["model"]["relations"], rt_snapshot["model"]["relations"],
        "边（含属性与双时态字段）必须逐字相同"
    );

    // 两次回读字节相同（R4）
    let (_, again, _) = run(&root, &["eval", "--json", "--out", "rt2.snap", "a.jsonld"]);
    let rt2 = envelope(&again);
    assert_eq!(rt["data"]["snapshot_hash"], rt2["data"]["snapshot_hash"]);

    // 回读路径同样受沙箱约束：越界 --out 仍报 SEC-001 且不写
    let (code, stdout, _) = run(&root, &["eval", "--json", "--out", "../escape.snap", "a.jsonld"]);
    assert_eq!(code, 5);
    assert_eq!(codes_of(&envelope(&stdout)), vec!["ONTO-SEC-001".to_string()]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn eval_rejects_jsonld_that_is_not_a_self_exported_document() {
    let root = temp_root("jsonld-dirty");
    fs::write(root.join("broken.jsonld"), br#"{ "@context": {} }"#).unwrap();
    let (code, stdout, _) = run(&root, &["eval", "--json", "broken.jsonld"]);
    assert_eq!(code, 1, "回读失败必须非 0：{stdout}");
    let codes = codes_of(&envelope(&stdout));
    assert!(
        codes.iter().any(|c| c == "ONTO-EXPORT-001" || c == "ONTO-PARSE-001"),
        "回读不可还原要报已列码，不许静默成功：{codes:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 显示级别（03 §2.3）：默认只显示 error，warning/info 需 --level
// ---------------------------------------------------------------------------

#[test]
fn default_display_level_is_error_and_does_not_change_exit_codes() {
    let root = temp_root("level");
    copy_fixture(&root, "valid/pv.onto", "model.onto");

    // 默认：v1 的 LINT-008 是 info（05 Q-14），默认不显示；退出码仍是 0
    let (code, stdout, _) = run(&root, &["lint", "--json", "model.onto"]);
    assert_eq!(code, 0);
    assert!(
        codes_of(&envelope(&stdout)).is_empty(),
        "默认级别下不得输出 info/warning：{}",
        stdout
    );
    // 人读输出同样不显示 info
    let (code, human, _) = run(&root, &["lint", "model.onto"]);
    assert_eq!(code, 0);
    assert!(!human.contains("ONTO-LINT-008"), "人读输出默认也不显示 info：{human}");

    // --level info 才显示（数量 >0 才算真的过滤掉了东西）
    let (code, stdout, _) = run(&root, &["lint", "--json", "--level", "info", "model.onto"]);
    assert_eq!(code, 0);
    assert!(!codes_of(&envelope(&stdout)).is_empty(), "info 级应被 --level info 保留");

    // --level error 显式等于默认
    let (code, stdout, _) = run(&root, &["lint", "--json", "--level", "error", "model.onto"]);
    assert_eq!(code, 0);
    assert!(codes_of(&envelope(&stdout)).is_empty());

    // 过滤不改退出码：error 级在默认级别下仍然可见且退出 1
    copy_fixture(&root, "invalid/dangling-ref.onto", "dangling.onto");
    let (code, stdout, _) = run(&root, &["lint", "--json", "dangling.onto"]);
    assert_eq!(code, 1);
    assert!(codes_of(&envelope(&stdout)).iter().any(|c| c == "ONTO-REF-001"));

    // 非法级别取值：用法错误（不静默当默认）
    let (code, _, stderr) = run(&root, &["lint", "--level", "verbose", "model.onto"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--level"));
    let _ = fs::remove_dir_all(&root);
}
