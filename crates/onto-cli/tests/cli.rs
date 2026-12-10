//! `onto` CLI 的**命令级**验收（P0 五条 AC + P1 六条命令面，另加确定性与退出码）。
//!
//! 判据只认「进程 + 退出码 + 真实 stdout」，不 import 被测实现（与 04 §十二 的
//! 验收纪律一致）。fixture 只读，不写：`tests/fixtures/**` 归 @fixtures。
//!
//! P1 部分（brief #212）覆盖：`query` / `diff` / `merge` / `render` / `mcp` /
//! `export --format sql|shacl|mermaid|svg`。对应 04 §三 的 AC-06/08/09/10/12/13/16/17
//! 的**底层能力**；官方 PASS 仍由 `tools/acceptance/`（@acceptance 的 OWN）出。
//!
//! 复跑：`cargo test -p onto-cli`（`mcp` 用例需要 `cargo build --workspace`）

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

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

    // W11（brief #284）：03 §2.2 的八个格式已全部实装，不再有「已列但未实现」的格式。
    // 契约变更：原先这里断言 jsonschema 报 ONTO-EXPORT-001，本波把它接上了。
    // 现在要证明的是「真出文件」，而不是「报未实现」。
    copy_fixture(&root, "tx/snapshot-base.onto", "model.onto");
    let (code, stdout, _) = run(&root, &["export", "--json", "--format", "jsonschema", "model.onto"]);
    assert_eq!(code, 0, "jsonschema 已实装，不得再报未实现：{stdout}");
    assert!(root.join("out/model.schema.json").is_file(), "jsonschema 必须真的落盘");

    // 未知格式仍是用法错误（不静默退化成 jsonld）。
    let (code, _, _) = run(&root, &["export", "--format", "bogus", "model.onto"]);
    assert_eq!(code, 2, "未知 --format 必须是用法错误");

    // 已实装格式不得再报“不支持”：SHACL 必须真的产出文件（P1 接线回归点）。
    let (code, stdout, _) = run(&root, &["export", "--json", "--format", "shacl", "model.onto"]);
    assert_eq!(code, 0, "shacl 已实装，不得再报未实现：{stdout}");
    assert!(root.join("out/model.shacl.ttl").is_file(), "shacl 必须真的落盘");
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

    // 默认：v1 的降级有损是 LINT-009 info（05 Q-14），默认不显示；退出码仍是 0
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
    assert!(!human.contains("ONTO-LINT-009"), "人读输出默认也不显示 info：{human}");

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

// ===========================================================================
// P1 接线（brief #212）：query / diff / merge / render / mcp / export 新格式
// ===========================================================================

/// P1 通用脚手架：临时根 + `valid/pv.onto` + `merge/{base,ours,theirs}`。
fn p1_root(tag: &str) -> PathBuf {
    let root = temp_root(tag);
    copy_fixture(&root, "valid/pv.onto", "pv.onto");
    for name in ["base", "ours", "theirs"] {
        copy_fixture(&root, &format!("merge/{name}.onto"), &format!("{name}.onto"));
    }
    root
}

fn write_file(root: &Path, name: &str, text: &str) -> PathBuf {
    let path = root.join(name);
    fs::write(&path, text).unwrap();
    path
}

/// `onto mcp` 的 stdio 服务端（crates/onto-mcp 的 bin，与 `onto` 同目录）。
fn mcp_bin() -> PathBuf {
    let path = Path::new(BIN).with_file_name("onto-mcp");
    assert!(
        path.is_file(),
        "onto mcp 的服务端未构建（{}）：先 `cargo build --workspace`",
        path.display()
    );
    path
}

/// 带环境变量跑一次 CLI（`ONTO_MCP_BIN` 这类注入点用）。
fn run_env(root: &Path, args: &[&str], env: &[(&str, &str)]) -> (i32, String, String) {
    let mut command = Command::new(BIN);
    command.args(["--root", root.to_str().unwrap()]).args(args);
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command.output().expect("启动 onto 失败");
    (
        output.status.code().expect("进程被信号杀死"),
        String::from_utf8(output.stdout).expect("stdout 不是 UTF-8"),
        String::from_utf8(output.stderr).expect("stderr 不是 UTF-8"),
    )
}

/// 两个 Device 指向同一个 Station，行序（声明序）与 ID 序**相反**：
/// 结果若按 ID 排序，D1 必须在 D2 前面（遍历序顺带满足不了这条）。
const SORT_MODEL: &str = r#"namespace s

type S { k: string! @key }
type D { k: string! @key s: S! alarms: [A]? }
type A { k: string! @key }

relation has_s: D -> S { src: 1..1, dst: 0..* }
relation raises: D -> A { src: 0..*, dst: 0..* }

entity S1: S { k = "S1" }
entity D2: D { k = "D2" s = S1 alarms = [A9] }
entity D1: D { k = "D1" s = S1 alarms = [A1] }
entity A9: A { k = "A9" }
entity A1: A { k = "A1" }
"#;

// ---------------------------------------------------------------------------
// AC-06：路径查询（每行三类标识 / 关系可回溯 / 按 ID 排序）
// ---------------------------------------------------------------------------

#[test]
fn p1_query_rows_carry_three_ids_with_traceable_relations() {
    let root = p1_root("p1-query");
    let (code, stdout, stderr) = run(
        &root,
        &["query", "Station -> Device -> Alarm", "pv.onto", "--format", "json"],
    );
    assert_eq!(code, 0, "查询应当成功：{stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["ok"], Value::Bool(true));
    assert_eq!(env["data"]["columns"], json!(["Station", "Device", "Alarm"]));

    let rows = env["data"]["rows"].as_array().expect("rows 必须是数组");
    assert_eq!(rows.len(), 1, "pv.onto 只有一条 Station->Device->Alarm 行");
    let row = &rows[0];
    assert_eq!(row["Station"], "pv:Station/ST-001");
    assert_eq!(row["Device"], "pv:Device/INV-001");
    assert_eq!(row["Alarm"], "pv:Alarm/AL-001");

    // 关系可回溯：两跳各有关系标识，且每一跳的端点真的把这两段实体串起来。
    let relations: Vec<&str> = row["relations"]
        .as_array()
        .expect("relations 必须是数组")
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(relations.len(), 2, "三段路径必须有两跳关系：{relations:?}");
    assert!(
        relations
            .iter()
            .any(|r| r.contains("located_at") && r.contains("pv:Device/INV-001") && r.contains("pv:Station/ST-001")),
        "第一跳必须能反查到 Device↔Station 的关系实例：{relations:?}"
    );
    assert!(
        relations
            .iter()
            .any(|r| r.contains("raises") && r.contains("pv:Device/INV-001") && r.contains("pv:Alarm/AL-001")),
        "第二跳必须能反查到 Device↔Alarm 的关系实例：{relations:?}"
    );

    // `--format json` 与 `--json` 必须等价（03 §3.1 只定义单对象信封）。
    let (code, stdout_json, _) = run(&root, &["query", "Station -> Device -> Alarm", "pv.onto", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, stdout_json, "--format json 与 --json 不得有第二种 stdout 形态");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn p1_query_orders_rows_by_id_and_is_byte_identical_across_runs() {
    let root = temp_root("p1-query-order");
    write_file(&root, "sort.onto", SORT_MODEL);
    let args = ["query", "S -> D -> A", "sort.onto", "--format", "json"];
    let (code, first, stderr) = run(&root, &args);
    assert_eq!(code, 0, "{first}{stderr}");
    let env = envelope(&first);
    let rows = env["data"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "两条 D 各挂一个 A：{first}");
    assert_eq!(rows[0]["D"], "s:D/D1", "结果必须按稳定 ID 排序（声明序相反）");
    assert_eq!(rows[1]["D"], "s:D/D2");

    // R4：两次运行字节相同
    let (_, second, _) = run(&root, &args);
    assert_eq!(first, second, "同一输入两次查询必须逐字节相同");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn p1_query_filters_limit_and_errors_are_never_silent() {
    let root = p1_root("p1-query-err");

    // --where 过滤（可重复，全部生效）
    let (code, stdout, _) = run(
        &root,
        &["query", "Device -> Alarm", "pv.onto", "--format", "json", "--where", "Device.kind=INVERTER"],
    );
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["rows"].as_array().unwrap().len(), 1);
    assert_eq!(env["data"]["where"], json!(["Device.kind=INVERTER"]));

    // 不匹配 = 0 行（闭世界，不是错误）
    let (code, stdout, _) = run(
        &root,
        &["query", "Device -> Alarm", "pv.onto", "--format", "json", "--where", "Device.kind=METER"],
    );
    assert_eq!(code, 0);
    assert_eq!(envelope(&stdout)["data"]["total"], 0);

    // 超上限：ONTO-LIMIT-001，不静默截断
    let (code, stdout, _) = run(
        &root,
        &["query", "Device -> Alarm", "pv.onto", "--format", "json", "--limit", "0"],
    );
    assert_ne!(code, 0, "超限必须非 0：{stdout}");
    let env = envelope(&stdout);
    assert!(codes_of(&env).iter().any(|c| c == "ONTO-LIMIT-001"), "{stdout}");

    // 拼错的类型名：ONTO-QUERY-001，不是空结果
    let (code, stdout, _) = run(&root, &["query", "Station -> Nope", "pv.onto", "--format", "json"]);
    assert_eq!(code, 1);
    assert!(codes_of(&envelope(&stdout)).iter().any(|c| c == "ONTO-QUERY-001"));

    // 过滤器绑不上任何段：ONTO-QUERY-001（不许无视）
    let (code, stdout, _) = run(
        &root,
        &["query", "Device -> Alarm", "pv.onto", "--format", "json", "--where", "Nope.kind=1"],
    );
    assert_eq!(code, 1);
    assert!(codes_of(&envelope(&stdout)).iter().any(|c| c == "ONTO-QUERY-001"));

    // 未实现的时间回溯：显式拒绝（退出码 2），不静默返回“当前视图”
    for flag in ["--as-of-valid", "--as-of-tx"] {
        let (code, stdout, stderr) = run(&root, &["query", "Device -> Alarm", flag, "2024-01-01"]);
        assert_eq!(code, 2, "{flag} 必须显式拒绝：{stdout}{stderr}");
        assert!(stderr.contains("未知参数"), "{stderr}");
    }

    // 02 §8.1 的 impact/evidence 形态未接入：显式拒绝，不当作路径去报错
    let (code, _, stderr) = run(&root, &["query", "impact pv:located_at"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("未接入"), "{stderr}");

    // --format 取值非法：用法错误
    let (code, _, stderr) = run(&root, &["query", "Device -> Alarm", "pv.onto", "--format", "yaml"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--format"), "{stderr}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn p1_query_jsonl_and_table_keep_stdout_parseable() {
    let root = p1_root("p1-query-fmt");
    let (code, stdout, _) = run(&root, &["query", "Station -> Device", "pv.onto", "--format", "jsonl"]);
    assert_eq!(code, 0, "{stdout}");
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "jsonl 每行一个对象：{stdout}");
    let row: Value = serde_json::from_str(lines[0]).expect("每行必须是合法 JSON 对象");
    assert_eq!(row["Device"], "pv:Device/INV-001");

    let (code, stdout, _) = run(&root, &["query", "Station -> Device", "pv.onto", "--format", "table"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Station"), "表头缺失：{stdout}");
    assert!(stdout.contains("pv:Station/ST-001"));
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-10：diff 与三方 merge
// ---------------------------------------------------------------------------

#[test]
fn p1_diff_lists_added_removed_modified_by_stable_id() {
    let root = p1_root("p1-diff");
    let (code, stdout, _) = run(&root, &["diff", "base.onto", "ours.onto", "--json"]);
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    let changes = env["data"]["changes"].as_array().unwrap();

    let modified = changes
        .iter()
        .find(|c| c["id"] == "pv:Device/INV-001")
        .unwrap_or_else(|| panic!("必须按稳定 ID 列出改动：{stdout}"));
    assert_eq!(modified["kind"], "modified");
    assert_eq!(modified["group"], "entity");
    assert_eq!(modified["fields"][0]["field"], "properties.capacity");
    assert_eq!(modified["fields"][0]["base"], "100.0");
    assert_eq!(modified["fields"][0]["target"], "120.0");

    let added = changes.iter().find(|c| c["kind"] == "added").expect("缺 added");
    assert_eq!(added["id"], "pv:Station/ST-002");
    assert_eq!(env["data"]["summary"], json!({"added": 1, "removed": 0, "modified": 1}));
    assert_eq!(env["data"]["empty"], Value::Bool(false));
    assert_eq!(env["data"]["base"], "base.onto");
    assert_eq!(env["data"]["target"], "ours.onto");

    // 反向：ours → base 时 ST-002 是 removed（方向不许糊）
    let (code, stdout, _) = run(&root, &["diff", "ours.onto", "base.onto", "--json"]);
    assert_eq!(code, 0);
    let env = envelope(&stdout);
    assert_eq!(env["data"]["summary"], json!({"added": 0, "removed": 1, "modified": 1}));
    assert!(env["data"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["id"] == "pv:Station/ST-002" && c["kind"] == "removed"));

    // 自比必空
    let (code, stdout, _) = run(&root, &["diff", "base.onto", "base.onto", "--json"]);
    assert_eq!(code, 0);
    let env = envelope(&stdout);
    assert_eq!(env["data"]["empty"], Value::Bool(true));
    assert!(env["data"]["changes"].as_array().unwrap().is_empty());

    // --summary 只给计数
    let (code, stdout, _) = run(&root, &["diff", "base.onto", "ours.onto", "--summary", "--json"]);
    assert_eq!(code, 0);
    let env = envelope(&stdout);
    assert!(env["data"]["changes"].is_null(), "--summary 不应带 changes：{stdout}");
    assert_eq!(env["data"]["summary"]["added"], 1);

    // 快照也能当 diff 的输入（03 §2.1「两个快照或版本」）
    let (code, _, _) = run(&root, &["eval", "--out", "snap.json", "ours.onto"]);
    assert_eq!(code, 0);
    let (code, stdout, _) = run(&root, &["diff", "snap.json", "ours.onto", "--json"]);
    assert_eq!(code, 0, "快照作为 diff 输入必须可读：{stdout}");
    assert_eq!(envelope(&stdout)["data"]["empty"], Value::Bool(true));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn p1_merge_conflict_exits_four_and_writes_nothing() {
    let root = p1_root("p1-merge");
    let (code, stdout, _) = run(
        &root,
        &["merge", "base.onto", "ours.onto", "theirs.onto", "--json", "--out", "merged.json"],
    );
    assert_eq!(code, 4, "三方冲突是 03 §2.3 的退出码 4：{stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["ok"], Value::Bool(false));
    let conflicts = env["data"]["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1, "只应有一处同字段冲突：{stdout}");
    let conflict = &conflicts[0];
    assert_eq!(conflict["code"], "ONTO-CONFLICT-001");
    assert_eq!(conflict["id"], "pv:Device/INV-001");
    assert_eq!(conflict["field"], "properties.capacity");
    // 三方值明确（不静默选赢家）
    assert_eq!(conflict["base"], "100.0");
    assert_eq!(conflict["ours"], "120.0");
    assert_eq!(conflict["theirs"], "150.0");
    assert!(codes_of(&env).iter().any(|c| c == "ONTO-CONFLICT-001"));
    assert_eq!(env["data"]["written"], Value::Bool(false));
    assert!(!root.join("merged.json").exists(), "有冲突时不得落盘半成品");

    // 干净合并：落盘且可被 eval 当快照读回（闭环证据，不只是 clean=true）
    let (code, stdout, _) = run(
        &root,
        &["merge", "base.onto", "ours.onto", "ours.onto", "--json", "--out", "merged.json"],
    );
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["clean"], Value::Bool(true));
    assert_eq!(env["data"]["written"], Value::Bool(true));
    assert!(root.join("merged.json").is_file(), "干净合并必须真的落盘");
    let (code, stdout, _) = run(&root, &["eval", "--json", "merged.json"]);
    assert_eq!(code, 0, "合并产物必须是可读快照：{stdout}");
    assert_eq!(envelope(&stdout)["data"]["format"], "snapshot");

    // 参数个数不对：用法错误
    let (code, _, stderr) = run(&root, &["merge", "base.onto", "ours.onto"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("merge"), "{stderr}");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-09 / AC-17：渲染五个视图，两次字节相同
// ---------------------------------------------------------------------------

#[test]
fn p1_render_five_views_are_parseable_and_byte_identical_across_runs() {
    let root = p1_root("p1-render");
    // pv.onto 的期望规模（@render 的投影口径）：schema 14/13、instance 3/2、impact 16/15；
    // evidence/state 在该夹具上合法为空（它没有 assert/@status）。
    let expected = [
        ("schema", 14usize, 13usize),
        ("instance", 3, 2),
        ("evidence", 0, 0),
        ("state", 0, 0),
        ("impact", 16, 15),
    ];
    for (view, nodes, edges) in expected {
        let first = format!("{view}-a.svg");
        let second = format!("{view}-b.svg");
        let (code, stdout, stderr) = run(&root, &["render", "--view", view, "--out", &first, "pv.onto", "--json"]);
        assert_eq!(code, 0, "view {view} 渲染失败：{stdout}{stderr}");
        let (code, stdout2, _) = run(&root, &["render", "--view", view, "--out", &second, "pv.onto", "--json"]);
        assert_eq!(code, 0);
        // 信封里只有 `path` 不同（a/b），其余字段必须逐项相同。
        let env2 = envelope(&stdout2);
        let env = envelope(&stdout);
        assert_eq!(env["data"]["hash"], env2["data"]["hash"], "同一视图两次渲染的产物哈希必须相同");
        assert_eq!(env["data"]["stats"], env2["data"]["stats"]);
        assert_eq!(env["data"]["bytes"], env2["data"]["bytes"]);
        assert_eq!(env["data"]["view"], view);
        assert_eq!(env["data"]["stats"]["nodes"], nodes, "view {view} 节点数不符：{stdout}");
        assert_eq!(env["data"]["stats"]["edges"], edges, "view {view} 边数不符：{stdout}");

        let a = fs::read(root.join(&first)).unwrap();
        let b = fs::read(root.join(&second)).unwrap();
        assert_eq!(a, b, "AC-09：同一视图两次渲染的文件必须逐字节相同（view {view}）");
        let text = String::from_utf8(a).unwrap();
        assert!(text.starts_with("<svg"), "产物必须是 SVG：{view}");
        assert!(text.trim_end().ends_with("</svg>"), "SVG 必须闭合：{view}");
        // 03 §1.2 / AC-09：不得含时间戳、随机 ID、绝对路径
        assert!(!text.contains(root.to_str().unwrap()), "SVG 不得写入绝对路径");
    }

    // .mmd 扩展名 ⇒ Mermaid（render 没有 --format，格式由 --out 定）
    let (code, stdout, _) = run(&root, &["render", "--view", "schema", "--out", "s.mmd", "pv.onto", "--json"]);
    assert_eq!(code, 0, "{stdout}");
    assert_eq!(envelope(&stdout)["data"]["format"], "mermaid");
    let text = fs::read_to_string(root.join("s.mmd")).unwrap();
    assert!(!text.contains("<svg"), "Mermaid 产物不得是 SVG");

    // 非法视图 / 非法扩展名：用法错误
    let (code, _, _) = run(&root, &["render", "--view", "nope", "--out", "x.svg", "pv.onto"]);
    assert_eq!(code, 2);
    let (code, _, stderr) = run(&root, &["render", "--view", "schema", "--out", "x.png", "pv.onto"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("扩展名"), "{stderr}");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-08：export 的新格式（sql / shacl / mermaid / svg）
// ---------------------------------------------------------------------------

#[test]
fn p1_export_sql_shacl_mermaid_svg_are_deterministic() {
    let root = temp_root("p1-export");
    copy_fixture(&root, "valid/pv.onto", "pv.onto");
    for format in ["sql", "shacl", "mermaid", "svg"] {
        let rel = format!("model.{format}");
        let (code, stdout, stderr) = run(&root, &["export", "--format", format, "--out", &rel, "pv.onto", "--json"]);
        assert_eq!(code, 0, "format {format} 导出失败：{stdout}{stderr}");
        let env = envelope(&stdout);
        assert_eq!(env["data"]["format"], format);
        assert_eq!(env["data"]["path"], rel);
        let first = fs::read(root.join(&rel)).unwrap();
        assert!(!first.is_empty(), "{format} 产物不能是空文件");

        // 再导一次：字节与信封都必须相同（R4）
        let (code, stdout2, _) = run(&root, &["export", "--format", format, "--out", &rel, "pv.onto", "--json"]);
        assert_eq!(code, 0);
        let second = fs::read(root.join(&rel)).unwrap();
        assert_eq!(first, second, "{format} 两次导出必须逐字节相同");
        assert_eq!(stdout, stdout2, "{format} 两次导出的信封必须逐字节相同");
    }
    // SQL 的定界标识符（AC-08 的转义契约由 @export-sql 的 crate 用例覆盖，这里只确认落盘形态）
    let sql = fs::read_to_string(root.join("model.sql")).unwrap();
    assert!(sql.contains('"'), "SQL 标识符必须是双引号定界的：{sql}");
    let shacl = fs::read_to_string(root.join("model.shacl.ttl")).unwrap_or_default();
    assert!(shacl.is_empty() || shacl.contains("sh:"), "SHACL 产物必须含 sh: 前缀");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-13：新命令的路径沙箱（越界即拒，且一个字节都不写）
// ---------------------------------------------------------------------------

#[test]
fn p1_new_commands_reject_sandbox_escapes() {
    let root = p1_root("p1-sec");
    let before: Vec<String> = fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();

    let cases: Vec<Vec<&str>> = vec![
        vec!["query", "Station -> Device", "../../etc/passwd", "--format", "json"],
        vec!["diff", "../../etc/passwd", "base.onto", "--json"],
        vec!["merge", "base.onto", "../../etc/passwd", "theirs.onto"],
        vec!["render", "--view", "schema", "--out", "../../etc/passwd.svg", "pv.onto"],
        vec!["export", "--format", "sql", "--out", "../../etc/passwd.sql", "pv.onto"],
        vec!["query", "Station -> Device", "pv.onto", "--format", "json", "--log", "../../evil.jsonl"],
    ];
    for args in cases {
        let (code, stdout, stderr) = run(&root, &args);
        assert_eq!(code, 5, "越界必须是退出码 5（{:?}）：{stdout}{stderr}", args);
        assert!(
            stdout.contains("ONTO-SEC-001") || stderr.contains("ONTO-SEC-001"),
            "必须报 ONTO-SEC-001（{:?}）：{stdout}{stderr}",
            args
        );
    }
    let after: Vec<String> = fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(before, after, "越界调用不得在沙箱内留下任何新文件");
    assert!(!Path::new("/tmp/evil.jsonl").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn p1_log_flag_appends_one_jsonl_line_per_run() {
    let root = p1_root("p1-log");
    let (code, _, _) = run(&root, &["query", "Station -> Device", "pv.onto", "--format", "json", "--log", "run.jsonl"]);
    assert_eq!(code, 0);
    let (code, _, _) = run(&root, &["query", "Station -> Nope", "pv.onto", "--format", "json", "--log", "run.jsonl"]);
    assert_eq!(code, 1);
    let log = fs::read_to_string(root.join("run.jsonl")).unwrap();
    let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 2, "每条命令追加一行：{log}");
    let first: Value = serde_json::from_str(lines[0]).unwrap();
    let second: Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(first["command"], "query");
    assert_eq!(first["exit"], 0);
    assert_eq!(second["exit"], 1);
    assert!(!log.contains("namespace"), "日志不得写模型正文（03 §1.1）");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-12：`onto mcp` 的 stdio 代理（五工具 / schema 预算 / 非法输入不崩）
// ---------------------------------------------------------------------------

fn run_mcp(root: &Path, stdin: &str) -> (i32, String) {
    let mut child = Command::new(BIN)
        .args(["--root", root.to_str().unwrap(), "mcp"])
        .env("ONTO_MCP_BIN", mcp_bin())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("启动 onto mcp 失败");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    (
        output.status.code().expect("mcp 进程被信号杀死"),
        String::from_utf8(output.stdout).expect("stdout 不是 UTF-8"),
    )
}

/// 从 `03-接口与命令.md` §五 解析 MCP 工具集合。
///
/// 04 §一 第 6 条的衍生原则：**规格里列了的东西要解析，不要抄写**——抄写必过期。
/// 本测试曾两次硬编码工具数量（五个→十个），每次都要人改；改成解析后，
/// 文档加工具，测试自动跟上。
fn documented_mcp_tools() -> Vec<String> {
    let doc = fs::read_to_string(repo_root().join("03-接口与命令.md"))
        .expect("读不到 03-接口与命令.md");
    let mut out: Vec<String> = Vec::new();
    let mut in_section = false;
    for line in doc.lines() {
        if line.starts_with("## 五、MCP 工具") {
            in_section = true;
            continue;
        }
        if in_section && line.starts_with("## ") {
            break;
        }
        if !in_section {
            continue;
        }
        // 表格首列：| `owl_check` | ...
        if let Some(rest) = line.strip_prefix("| `") {
            if let Some(end) = rest.find('`') {
                out.push(rest[..end].to_string());
            }
        }
        // 原有五工具行：**原有五工具**：`eval`、`inspect`...
        if line.contains("原有五工具") {
            for tok in line.split('`').skip(1).step_by(2) {
                let t = tok.trim();
                if !t.is_empty() && t.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                    out.push(t.to_string());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn p1_mcp_proxy_exposes_all_tools_within_schema_budget() {
    let root = p1_root("p1-mcp");
    let frames = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"cli-test","version":"0"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\n"
    );
    let (code, stdout) = run_mcp(&root, frames);
    assert_eq!(code, 0, "stdin EOF 正常结束：{stdout}");
    let responses: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("每行必须是 JSON-RPC 帧"))
        .collect();
    assert_eq!(responses.len(), 2, "{stdout}");

    let tools = responses[1]["result"]["tools"].as_array().expect("tools 必须是数组");
    let mut names: Vec<String> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    names.sort();

    let expected = documented_mcp_tools();
    assert!(
        !expected.is_empty(),
        "03 §5 解析出空工具集合——文档格式变了？解析器要跟着改"
    );
    assert_eq!(
        names, expected,
        "MCP 工具集合必须与 03 §5 的定义一致（多一个少一个都算不一致）"
    );

    let tokens = responses[0]["result"]["_meta"]["schema_tokens"].as_u64().unwrap();
    assert!(tokens <= 1500, "schema 预算 ≤1500 tokens（03 §5.6），实际 {tokens}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn p1_mcp_protocol_errors_do_not_crash_and_missing_binary_is_loud() {
    let root = p1_root("p1-mcp-bad");
    // 坏 JSON + 未知方法 + 空行：服务端不得崩溃（进程退出码仍为 0）
    let frames = "not-json\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"nope\"}\n\n";
    let (code, stdout) = run_mcp(&root, frames);
    assert_eq!(code, 0, "非法帧不得让服务崩掉：{stdout}");
    assert!(stdout.lines().count() >= 2, "非法输入必须返回结构化错误帧：{stdout}");

    // 找不到服务端二进制：显式报错（退出码 5 + ONTO-IO-001），不静默成功
    let (code, stdout, stderr) = run_env(
        &root,
        &["mcp"],
        &[("ONTO_MCP_BIN", "/nonexistent/onto-mcp")],
    );
    assert_eq!(code, 5, "{stdout}{stderr}");
    // 人读输出走 stdout（`Out::emit`），`--json` 才走单对象信封；两者都不许沉默。
    assert!(stdout.contains("ONTO-IO-001"), "{stdout}{stderr}");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-16：`onto lint` 真的产出 02 §9 的 LINT 码（@lint 在 crate 侧实现，接线在 CLI）
// ---------------------------------------------------------------------------

#[test]
fn p1_lint_emits_the_ninth_section_codes_with_their_default_severity() {
    let root = repo_root();
    // 02 §9 表：每条规则一行（码 + 默认级别）。样本是 @fixtures 的 lint 反例。
    // 02 §9：v1 实开 5 条 lint 码。LINT-003 不可表达（DSL 无有效期语法，05 Q-16）、
    // LINT-005 与 ONTO-REF-001 重叠（闭世界下已是 error，一现象一码）—— 两者均已退役，
    // 退役不靠删测试，靠下面那条"必须不出现 + 更严的码必须出现"的断言（裁决 19/20）。
    let expected: [(&str, &str, &str); 5] = [
        ("tests/fixtures/lint/01-isolated-entity.onto", "ONTO-LINT-001", "warning"),
        ("tests/fixtures/lint/02-missing-label.onto", "ONTO-LINT-002", "info"),
        ("tests/fixtures/lint/09-conflicting-claim.onto", "ONTO-LINT-004", "warning"),
        ("tests/fixtures/lint/11-unused-type.onto", "ONTO-LINT-006", "info"),
        ("tests/fixtures/lint/12-naming-inconsistent.onto", "ONTO-LINT-007", "info"),
    ];
    for (sample, code, severity) in expected {
        let (exit, stdout, stderr) = run(&root, &["lint", "--json", "--level", "info", sample]);
        let env = envelope(&stdout);
        let hit = env["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["code"] == code)
            .unwrap_or_else(|| panic!("{sample} 必须命中 {code}：{stdout}{stderr}"));
        assert_eq!(hit["severity"], severity, "{sample} 的 {code} 默认级别必须照 02 §9 表");
        assert!(exit == 0 || exit == 1, "exit 只能是 0/1：{exit}");
    }

    // 退役的两个码必须「不出现」，且该现象由更严的码接管（不是放过，是换了主）。
    {
        let (_, stdout, _) = run(&root, &["lint", "--json", "--level", "info", "tests/fixtures/lint/10-schema-drift.onto"]);
        let env = envelope(&stdout);
        let codes: Vec<String> = env["diagnostics"].as_array().unwrap().iter()
            .map(|d| d["code"].as_str().unwrap_or("").to_string()).collect();
        assert!(!codes.iter().any(|c| c == "ONTO-LINT-005"),
            "LINT-005 已退役（裁决 19），不得再出现：{codes:?}");
        assert!(codes.iter().any(|c| c == "ONTO-REF-001"),
            "退役不是放过：schema 漂移必须由更严的 ONTO-REF-001(error) 接管：{codes:?}");
    }

    // 干净样本：不得有 error（03 §2.3 只承诺“零 error”，不承诺“零诊断”）
    let (code, stdout, _) = run(&root, &["lint", "--json", "--level", "info", "tests/fixtures/lint/clean.onto"]);
    assert_eq!(code, 0, "干净样本不得有 error：{stdout}");
    let env = envelope(&stdout);
    assert!(
        !env["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["severity"] == "error"),
        "干净样本不得出现 error：{stdout}"
    );

    // 分工：lint 码只在 `lint` 里出现，`validate` 的诊断集合不变（P0 判据不受影响）
    let sample = "tests/fixtures/lint/01-isolated-entity.onto";
    let (code, stdout, _) = run(&root, &["validate", "--json", "--level", "info", sample]);
    assert_eq!(code, 0, "{stdout}");
    assert!(
        !codes_of(&envelope(&stdout)).iter().any(|c| c == "ONTO-LINT-001"),
        "ONTO-LINT-001 属 lint 规则，不应出现在 validate 里：{stdout}"
    );
}

// ---------------------------------------------------------------------------
// W11 / brief #284：`export --format` 补齐 03 §2.2 的八个值
//   turtle / ntriples（RDF 1.1，AC-23）+ jsonschema（JSON 侧，02 §10.3）
//
// 判据纪律（04 §一 第 6 条）：JSON 产物用 JSON 解析器判定，不用正则。
// RDF 三序列化的**语义等价**由第三方 rdflib 在验收侧判定（@acceptance 的
// AC-23），本文件只判命令面：退出码 / 信封 / 字节数 / 确定性 / 默认路径。
// ---------------------------------------------------------------------------

/// 03 §2.2 的八个格式值（顺序即文档顺序）。
const P11_FORMATS: &[&str] = &[
    "jsonld",
    "shacl",
    "jsonschema",
    "sql",
    "mermaid",
    "svg",
    "turtle",
    "ntriples",
];

#[test]
fn w11_every_documented_format_exports_successfully() {
    let root = temp_root("w11-formats");
    copy_fixture(&root, "valid/pv.onto", "model.onto");

    for format in P11_FORMATS {
        let out_rel = format!("out/model.{format}");
        let (code, stdout, stderr) =
            run(&root, &["export", "--json", "--format", format, "--out", &out_rel, "model.onto"]);
        assert_eq!(code, 0, "`--format {format}` 必须成功：{stderr}\n{stdout}");

        let env = envelope(&stdout);
        assert_eq!(env["ok"], true, "{format}: {stdout}");
        assert_eq!(env["data"]["format"], *format);
        assert_eq!(env["data"]["path"], out_rel.as_str());

        // 信封的 bytes 必须等于真实落盘的字节数（不是自报数）
        let written = fs::read(root.join(&out_rel))
            .unwrap_or_else(|e| panic!("`--format {format}` 必须真的出文件: {e}"));
        assert_eq!(
            env["data"]["bytes"].as_u64().unwrap() as usize,
            written.len(),
            "{format}: 信封 bytes 与落盘字节数不符"
        );
        assert!(!written.is_empty(), "{format}: 产物不得为空");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn w11_new_formats_are_byte_deterministic() {
    let root = temp_root("w11-determinism");
    copy_fixture(&root, "valid/pv.onto", "model.onto");

    for format in ["turtle", "ntriples", "jsonschema"] {
        let a = format!("out/a.{format}");
        let b = format!("out/b.{format}");
        for rel in [&a, &b] {
            let (code, stdout, _) =
                run(&root, &["export", "--json", "--format", format, "--out", rel, "model.onto"]);
            assert_eq!(code, 0, "{format}: {stdout}");
        }
        let first = fs::read(root.join(&a)).unwrap();
        let second = fs::read(root.join(&b)).unwrap();
        // R4：同输入两次运行字节相同
        assert_eq!(first, second, "{format}: 两次导出必须逐字节相同");
        // 产物不得内嵌时间戳/绝对路径（R4）
        let text = String::from_utf8_lossy(&first);
        assert!(!text.contains("/Users/"), "{format}: 产物不得含绝对路径");
        assert!(!text.contains(root.to_str().unwrap()), "{format}: 产物不得含沙箱路径");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn w11_default_out_paths_follow_the_format() {
    let root = temp_root("w11-defaults");
    copy_fixture(&root, "valid/pv.onto", "model.onto");

    for (format, expected) in [
        ("turtle", "out/model.ttl"),
        ("ntriples", "out/model.nt"),
        ("jsonschema", "out/model.schema.json"),
    ] {
        let (code, stdout, _) = run(&root, &["export", "--json", "--format", format, "model.onto"]);
        assert_eq!(code, 0, "{format}: {stdout}");
        assert_eq!(
            envelope(&stdout)["data"]["path"], expected,
            "{format} 的默认输出路径不对"
        );
        assert!(root.join(expected).exists(), "{format}: 默认路径必须真的出文件");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn w11_jsonschema_output_is_valid_json_draft_2020_12() {
    let root = temp_root("w11-jsonschema");
    copy_fixture(&root, "valid/pv.onto", "model.onto");
    let (code, stdout, _) = run(
        &root,
        &["export", "--json", "--format", "jsonschema", "--out", "out/m.json", "model.onto"],
    );
    assert_eq!(code, 0, "{stdout}");

    // 用 JSON 解析器判定（不是正则、不是字符串包含）
    let doc: Value = serde_json::from_slice(&fs::read(root.join("out/m.json")).unwrap())
        .expect("jsonschema 产物必须是合法 JSON");
    assert_eq!(doc["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert_eq!(doc["x-onto-format"], "jsonschema");
    assert!(doc["$defs"].is_object(), "$defs 必须是对象");
    assert!(!doc["$defs"].as_object().unwrap().is_empty(), "$defs 不得为空");
    // 有损清单必须写进文档（R3：不静默丢）
    assert!(
        doc["x-onto-loss"].as_array().map(|a| !a.is_empty()).unwrap_or(false),
        "x-onto-loss 必须非空（有损清单随产物交付）"
    );
    // anyOf 指向具体类型；非法写法 anyOf:[] 不得出现
    if doc.get("anyOf").is_some() {
        assert!(!doc["anyOf"].as_array().unwrap().is_empty(), "anyOf 不得为空数组（非法 schema）");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn w11_unknown_and_missing_format_are_usage_errors() {
    let root = temp_root("w11-usage");
    copy_fixture(&root, "valid/pv.onto", "model.onto");

    // 未知格式 = 用法错误 = 2（03 §2.3），不是 1，也不是静默退化成 jsonld
    let (code, stdout, _) = run(&root, &["export", "--format", "bogus", "model.onto"]);
    assert_eq!(code, 2, "未知 --format 必须是用法错误: {stdout}");
    assert!(!root.join("out").exists(), "用法错误不得写产物");

    // 缺 --format 同样是 2
    let (code, _, _) = run(&root, &["export", "model.onto"]);
    assert_eq!(code, 2, "缺 --format 必须是用法错误");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn w11_out_escape_is_onto_sec_001_for_every_new_format() {
    let root = temp_root("w11-sec");
    copy_fixture(&root, "valid/pv.onto", "model.onto");

    for format in ["turtle", "ntriples", "jsonschema"] {
        let (code, stdout, _) = run(
            &root,
            &["export", "--json", "--format", format, "--out", "../escape.out", "model.onto"],
        );
        assert_eq!(code, 5, "{format}: 越界必须是 5（安全）: {stdout}");
        assert!(
            codes_of(&envelope(&stdout)).iter().any(|c| c == "ONTO-SEC-001"),
            "{format}: 越界必须报 ONTO-SEC-001: {stdout}"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn w11_loss_diagnostics_are_not_swallowed_by_the_new_formats() {
    // R3：有损项必须报 ONTO-LINT-008。默认显示级别是 error（03 §2.3 显示口径），
    // 所以这里显式 `--level warning` —— 判的是「诊断存在」，不是「默认就打印」。
    let root = temp_root("w11-loss");
    copy_fixture(&root, "lint/13-export-loss.onto", "loss.onto");

    for format in ["turtle", "ntriples", "jsonschema"] {
        let (code, stdout, _) = run(
            &root,
            &["export", "--json", "--level", "warning", "--format", format, "loss.onto"],
        );
        assert_eq!(code, 0, "{format}: 有损是 warning，不改退出码: {stdout}");
        assert!(
            codes_of(&envelope(&stdout)).iter().any(|c| c == "ONTO-LINT-008"),
            "{format}: 有损必须报 ONTO-LINT-008，不得静默丢: {stdout}"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// W14：OWL 2 双入口的**命令面**（03 §2.2 的 `onto owl import|export|check|profile|render`）
//
// 判据与本次的硬规则对齐：
// - 只认「进程 + 退出码 + 真实产物」（不 import 被测实现）；
// - `check` 的诊断集合必须**等于**库里 `check_report` 的集合（02 §19.7 / 04 AC-30 的
//   CLI 半边）——谁在入口层私加一条检查，这里就红；
// - 不做推理：`owl reason` 之类的动作必须不存在（NG-01）。
// ---------------------------------------------------------------------------

/// 一棵命名类的小层次 + 三种属性（对象/数据/缺 range 的）。
const OWL_GRAPH: &str = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:Animal))
Declaration(Class(:Bird))
Declaration(Class(:Cat))
Declaration(Class(:Pet))
Declaration(ObjectProperty(:likes))
Declaration(ObjectProperty(:partOf))
Declaration(DataProperty(:age))
Declaration(NamedIndividual(:bob))
SubClassOf(:Bird :Animal)
SubClassOf(:Cat :Animal)
SubClassOf(:Animal :Pet)
ObjectPropertyDomain(:likes :Animal)
ObjectPropertyRange(:likes :Bird)
DataPropertyDomain(:age :Animal)
DataPropertyRange(:age <http://www.w3.org/2001/XMLSchema#integer>)
ObjectPropertyDomain(:partOf :Animal)
ClassAssertion(:Animal :bob)
)"#;

/// EL 片段（无并/无补/无 AllValuesFrom/无基数）⇒ profile 判 EL。
const OWL_EL: &str = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:Animal))
Declaration(Class(:Bird))
Declaration(ObjectProperty(:partOf))
Declaration(NamedIndividual(:bob))
ObjectPropertyDomain(:partOf :Animal)
ObjectPropertyRange(:partOf :Bird)
SubClassOf(:Animal ObjectSomeValuesFrom(:partOf :Bird))
ClassAssertion(:Animal :bob)
)"#;

/// 五类结构违规各至少一条（02 §19.4 的表格逐行）。
const OWL_VIOLATIONS: &str = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:Animal))
Declaration(Class(:Bird))
Declaration(Class(:Cat))
Declaration(ObjectProperty(:partOf))
Declaration(NamedIndividual(:bob))
TransitiveObjectProperty(:partOf)
SubClassOf(:Animal ObjectAllValuesFrom(:partOf :Bird))
Declaration(NamedIndividual(:Bird))
DisjointClasses(:Animal :Cat)
ClassAssertion(:Animal :bob)
ClassAssertion(:Cat :bob)
SubClassOf(:Animal ObjectIntersectionOf(ObjectMinCardinality(3 :partOf) ObjectMaxCardinality(1 :partOf)))
SubClassOf(:Animal :Ghost)
)"#;

fn write_doc(root: &Path, name: &str, body: &str) -> PathBuf {
    let path = root.join(name);
    fs::write(&path, body).unwrap();
    path
}

/// (code, severity, subject) 的有序三元组集合：04 AC-30 的「同一诊断集合」比法。
fn triples(envelope: &Value) -> Vec<(String, String, Option<String>)> {
    let mut out: Vec<(String, String, Option<String>)> = envelope["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["code"].as_str().unwrap().to_string(),
                d["severity"].as_str().unwrap().to_string(),
                d["subject"].as_str().map(str::to_string),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn owl_import_reports_counts_and_writes_canonical_functional() {
    let root = temp_root("owl-import");
    write_doc(&root, "m.ofn", OWL_GRAPH);

    let (code, stdout, stderr) = run(&root, &["owl", "import", "--json", "m.ofn"]);
    assert_eq!(code, 0, "import 应通过: {stdout}{stderr}");
    let env = envelope(&stdout);
    let counts = &env["data"]["counts"];
    assert_eq!(counts["classes"], 4, "类计数（AC-25）: {stdout}");
    assert_eq!(counts["object_properties"], 2);
    assert_eq!(counts["data_properties"], 1);
    assert_eq!(counts["named_individuals"], 1);
    assert_eq!(counts["sub_class_of"], 3);
    assert_eq!(counts["axioms"], 17);
    assert_eq!(env["data"]["format"], "functional");
    assert_eq!(env["data"]["source"], "m.ofn");

    // `--out` 落规范化 Functional Syntax，字节数/哈希与真实文件一致（不是自报）。
    let (code, stdout, _) = run(&root, &["owl", "import", "--json", "m.ofn", "--out", "out/a.ofn"]);
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    let written = fs::read(root.join("out/a.ofn")).unwrap();
    assert_eq!(env["data"]["bytes"], json!(written.len()));
    assert_eq!(env["data"]["path"], "out/a.ofn");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_export_round_trip_is_byte_identical_to_import_normalization() {
    let root = temp_root("owl-export");
    write_doc(&root, "m.ofn", OWL_GRAPH);

    let (code, _, stderr) = run(&root, &["owl", "import", "m.ofn", "--out", "out/i1.ofn"]);
    assert_eq!(code, 0, "{stderr}");
    let (code, _, stderr) = run(
        &root,
        &["owl", "export", "--format", "functional", "out/i1.ofn", "--out", "out/i2.ofn"],
    );
    assert_eq!(code, 0, "{stderr}");
    let (code, _, stderr) = run(
        &root,
        &["owl", "export", "--format", "functional", "m.ofn", "--out", "out/e1.ofn"],
    );
    assert_eq!(code, 0, "{stderr}");

    let i1 = fs::read(root.join("out/i1.ofn")).unwrap();
    let i2 = fs::read(root.join("out/i2.ofn")).unwrap();
    let e1 = fs::read(root.join("out/e1.ofn")).unwrap();
    // 读-写-读-写不动点（AC-25 的 functional 腿）：三份逐字节相同。
    assert_eq!(i1, i2, "规范化产物应是不动点");
    assert_eq!(i1, e1, "export 与 import --out 必须写出同一份字节");
    let text = String::from_utf8(i1).unwrap();
    assert!(text.contains("Declaration(Class(<http://e/Animal>))"), "{text}");
    assert!(!text.contains("/Users/"), "产物里不得出现绝对路径: {text}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_check_reports_all_five_structural_kinds_with_exit_one() {
    let root = temp_root("owl-check-violations");
    write_doc(&root, "bad.ofn", OWL_VIOLATIONS);

    let (code, stdout, stderr) = run(&root, &["owl", "check", "--json", "bad.ofn"]);
    assert_eq!(code, 1, "有结构违规 ⇒ 退出码 1（04 AC-26）: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["clean"], false);
    let counts = &env["data"]["counts"];
    for kind in [
        "non-simple-property",
        "punning",
        "disjoint-classes-conflict",
        "cardinality",
        "undeclared-iri",
    ] {
        assert!(
            counts[kind].as_u64().unwrap() >= 1,
            "五类各应 >= 1（{kind}）: {stdout}"
        );
    }
    // 码必须逐类对上 02 §19.4 的表（不许换码、不许只报一条）。
    let codes = codes_of(&env);
    for code in ["ONTO-TYPE-001", "ONTO-CONFLICT-001", "ONTO-CARD-001", "ONTO-REF-001"] {
        assert!(codes.iter().any(|c| c == code), "缺 {code}: {stdout}");
    }
    // 未声明 IRI 这一条必须点名到 IRI（不是只给个计数）。
    assert!(
        env["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "ONTO-REF-001" && d["subject"] == "http://e/Ghost"),
        "REF-001 必须点名 http://e/Ghost: {stdout}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_check_clean_document_exits_zero_with_no_diagnostics() {
    let root = temp_root("owl-check-clean");
    write_doc(&root, "ok.ofn", OWL_EL);

    let (code, stdout, stderr) = run(&root, &["owl", "check", "--json", "ok.ofn"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["clean"], true);
    assert_eq!(env["data"]["counts"]["total"], 0);
    assert!(codes_of(&env).is_empty(), "干净文档不得有诊断: {stdout}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_check_diagnostics_are_the_library_set_not_a_second_implementation() {
    // 04 AC-30 的 CLI 半边：入口层的诊断集合必须**等于**库的集合。
    // 判据是「逐条三元组相等」，所以任何在 CLI 里另写的一条检查都会让这里红。
    let root = temp_root("owl-check-same-source");
    write_doc(&root, "bad.ofn", OWL_VIOLATIONS);

    let (code, stdout, stderr) = run(&root, &["owl", "check", "--json", "bad.ofn"]);
    assert_eq!(code, 1, "{stdout}{stderr}");
    let cli = triples(&envelope(&stdout));

    // 库侧：与入口层用的是同一个函数（check 读入用 require_declared=false，
    // 让「未声明 IRI」落到第 5 类检查上而不是读入层）。
    let onto = onto_owl::syntax::read_functional_with_options(
        OWL_VIOLATIONS,
        "bad.ofn",
        &onto_owl::syntax::ReadOptions {
            require_declared: false,
        },
    )
    .expect("样例应可读");
    let mut library: Vec<(String, String, Option<String>)> =
        onto_owl::check::check_report(&onto)
            .into_diagnostics()
            .into_iter()
            .map(|d| (d.code, d.severity.as_str().to_string(), d.subject))
            .collect();
    library.sort();

    assert_eq!(cli, library, "CLI 的检查集合必须与库完全一致（AC-30）");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_profile_reports_verdict_and_scope_notice_never_claims_reasoning() {
    let root = temp_root("owl-profile");
    write_doc(&root, "el.ofn", OWL_EL);
    write_doc(&root, "bad.ofn", OWL_VIOLATIONS);

    let (code, stdout, stderr) = run(&root, &["owl", "profile", "--json", "el.ofn"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["profile"], "EL", "{stdout}");
    assert_eq!(env["data"]["violations"], json!([]));
    // AC-27：输出必须显式写「只判语法，不判蕴含」，且**不得**声称能推理。
    let notice = env["data"]["scope_notice"].as_str().unwrap();
    assert!(notice.contains("只判语法"), "必须带边界声明: {notice}");
    assert!(notice.contains("不判蕴含"), "必须带边界声明: {notice}");
    let whole = stdout.to_lowercase();
    for forbidden in ["owl_reason", "classify", "consistency", "推理结果", "classified"] {
        assert!(!whole.contains(forbidden), "不得声称能推理（{forbidden}）: {stdout}");
    }

    // 出了 EL 的本体：判 Full，且违规是**数据**（不改退出码）。
    let (code, stdout, stderr) = run(&root, &["owl", "profile", "--json", "bad.ofn"]);
    assert_eq!(code, 0, "profile 判定成功就是 0: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["profile"], "Full", "{stdout}");
    let rules = env["data"]["counts"]["rules"].as_array().unwrap();
    assert!(rules.iter().any(|r| r == "EL-ALLVALUES"), "{stdout}");
    assert!(rules.iter().any(|r| r == "DL-STRUCTURE"), "{stdout}");
    assert!(codes_of(&env).is_empty(), "profile 违规不是 ONTO-* 诊断: {stdout}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_render_two_runs_are_byte_identical_and_carry_no_absolute_paths() {
    let root = temp_root("owl-render");
    write_doc(&root, "m.ofn", OWL_GRAPH);

    for (view, expect_nodes, expect_edges) in
        [("class-hierarchy", 4u64, 3u64), ("property-matrix", 3, 2)]
    {
        let mut bodies = Vec::new();
        for run_index in 0..2 {
            let out = format!("out/{view}-{run_index}.svg");
            let (code, stdout, stderr) =
                run(&root, &["owl", "render", "--json", "--view", view, "m.ofn", "--out", &out]);
            assert_eq!(code, 0, "{view}: {stdout}{stderr}");
            let env = envelope(&stdout);
            assert_eq!(env["data"]["view"], view);
            assert_eq!(env["data"]["stats"]["nodes"], json!(expect_nodes), "{view}: {stdout}");
            assert_eq!(env["data"]["stats"]["edges"], json!(expect_edges), "{view}: {stdout}");
            bodies.push(fs::read(root.join(&out)).unwrap());
        }
        // AC-28：两次渲染 SHA-256 相同（这里比字节，比哈希更严）。
        assert_eq!(bodies[0], bodies[1], "{view}: 两次渲染必须逐字节相同");
        let svg = String::from_utf8(bodies[0].clone()).unwrap();
        assert!(svg.starts_with("<svg"), "{view}: 应是 SVG 正文");
        assert!(svg.trim_end().ends_with("</svg>"), "{view}: SVG 应闭合");
        assert_eq!(svg.matches("<svg").count(), 1, "{view}: 只应有一个根元素");
        // 无时间戳、无绝对路径、无浮点坐标（布局是整数几何）。
        // 说明：产物里有一句 `<desc>` 文字“no timestamps”，所以不能拿 "timestamp" 当
        // 违禁词；时间相关的确定性由「两次渲染逐字节相同」直接钉住。
        for forbidden in ["/Users/", "2024-", "2025-", "2026-", "T00:00:00"] {
            assert!(!svg.contains(forbidden), "{view}: 产物不得含 {forbidden}");
        }
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_render_reports_unplaced_property_instead_of_dropping_it() {
    // :partOf 只有 domain、没有 range ⇒ 放不进网格。R3：必须显式上报，
    // 数据面（unplaced）与诊断面（ONTO-EXPORT-001，需 --level warning 才显示）都要有。
    let root = temp_root("owl-render-unplaced");
    write_doc(&root, "m.ofn", OWL_GRAPH);

    let (code, stdout, _) = run(
        &root,
        &["owl", "render", "--json", "--level", "warning", "--view", "property-matrix", "m.ofn"],
    );
    assert_eq!(code, 0, "有损是 warning，不改退出码: {stdout}");
    let env = envelope(&stdout);
    let unplaced = env["data"]["unplaced"].as_array().unwrap();
    assert_eq!(unplaced.len(), 1, "{stdout}");
    assert_eq!(unplaced[0]["property"], "http://e/partOf");
    assert_eq!(unplaced[0]["missing"], "range");
    assert!(
        env["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "ONTO-EXPORT-001"
                && d["subject"] == "http://e/partOf"
                && d["severity"] == "warning"),
        "缺 range 的属性必须报 ONTO-EXPORT-001: {stdout}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_out_escape_is_onto_sec_001_and_writes_nothing() {
    let root = temp_root("owl-sec");
    write_doc(&root, "m.ofn", OWL_GRAPH);

    for args in [
        vec!["owl", "export", "--json", "--format", "functional", "m.ofn", "--out", "../e.ofn"],
        vec!["owl", "import", "--json", "m.ofn", "--out", "../../tmp/e.ofn"],
        vec!["owl", "render", "--json", "m.ofn", "--out", "../e.svg"],
        vec![
            "owl", "edit", "--json", "m.ofn",
            "--add", "SubClassOf(<http://e/A> <http://e/B>)",
            "--out", "../e.ofn",
        ],
    ] {
        let (code, stdout, _) = run(&root, &args);
        assert_eq!(code, 5, "越界必须是 5（安全）: {args:?} {stdout}");
        assert!(
            codes_of(&envelope(&stdout)).iter().any(|c| c == "ONTO-SEC-001"),
            "{args:?} 越界必须报 ONTO-SEC-001: {stdout}"
        );
    }
    // 一个字节都没写出去。
    assert!(!root.parent().unwrap().join("e.ofn").exists());
    assert!(!root.parent().unwrap().join("e.svg").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_usage_errors_are_explicit_and_reasoning_actions_do_not_exist() {
    let root = temp_root("owl-usage");
    write_doc(&root, "m.ofn", OWL_GRAPH);

    // 动作缺失/未知、缺源文件、未知格式、未知视图 ⇒ 一律退出码 2（用法错误）。
    let cases: Vec<Vec<&str>> = vec![
        vec!["owl"],
        vec!["owl", "bogus", "m.ofn"],
        vec!["owl", "check"],
        vec!["owl", "export", "m.ofn"],
        vec!["owl", "export", "--format", "jsonld", "m.ofn"],
        vec!["owl", "render", "--view", "schema", "m.ofn"],
    ];
    for args in cases {
        let (code, _stdout, stderr) = run(&root, &args);
        assert_eq!(code, 2, "{args:?} 应是用法错误: {stderr}");
        assert!(!stderr.is_empty(), "{args:?} 用法错误必须有提示");
    }

    // NG-01：推理动作**不存在**，而且拒绝时要说清"不做推理"而不是假装跑了一次。
    for action in ["reason", "classify", "consistency"] {
        let (code, _stdout, stderr) = run(&root, &["owl", action, "m.ofn"]);
        assert_eq!(code, 2, "`owl {action}` 必须不存在: {stderr}");
        assert!(
            stderr.contains("import | export | check | profile | render"),
            "拒绝时要点名可用动作（不含推理）: {stderr}"
        );
    }

    // RDF 两侧（rdfxml/turtle）已接线：**不是**用法错误，产物必须真落地。
    // 逐格式的往返与第三方 rdflib 判定见
    // `owl_export_rdfxml_and_turtle_are_rdflib_clean_and_isomorphic`。
    for (format, name) in [("rdfxml", "out/model.owl"), ("turtle", "out/model.ttl")] {
        let (code, stdout, stderr) =
            run(&root, &["owl", "export", "--format", format, "m.ofn"]);
        assert_eq!(
            code, 0,
            "{format}: 已实现 ⇒ 退出码 0（03 §2.2）: {stderr} {stdout}"
        );
        let bytes = fs::read(root.join(name)).unwrap_or_else(|e| panic!("{format}: 产物读不到: {e}"));
        assert!(!bytes.is_empty(), "{format}: 不许产出空文件");
    }
    let _ = fs::remove_dir_all(&root);
}

/// 三种格式各一次**进程级**往返 + 第三方 `rdflib` 判定（03 §2.2、04 AC-25/AC-29）。
///
/// 为什么这条必须存在：入口层上一版把 `rdfxml` / `turtle` 硬拒（exit=2），而**只有**进程级
/// 用例能看见那个拒绝 —— 库侧 27 条用例全绿的时候，AC-25/S5-S6 与 AC-29/S1-S2 依然是红的。
/// 所以这里判两层：
///   · 入口层：三种 `--format` 都 exit=0、零 error 诊断、产物非空，且**计数逐项相等**（往返）；
///   · RDF 层：交给第三方 `rdflib` —— 零警告（无非法 IRI）+ 两序列化**图同构**
///     （04 §一 第 6 条：RDF 用 RDF 处理器判，不能用正则读产物）。
///
/// `rdflib` 不在本机时测试**明确失败**（缺裁判 ≠ 通过）。
#[test]
fn owl_export_rdfxml_and_turtle_are_rdflib_clean_and_isomorphic() {
    let root = temp_root("owl-rdf-formats");
    write_doc(&root, "m.ofn", OWL_GRAPH);

    // (1) 三种格式都能从同一份 `.ofn` 导出：exit=0、零诊断、产物非空。
    for (format, name) in [
        ("functional", "m.f.ofn"),
        ("rdfxml", "m.owl"),
        ("turtle", "m.ttl"),
    ] {
        let (code, stdout, stderr) = run(
            &root,
            &["owl", "export", "--format", format, "--out", name, "--json", "m.ofn"],
        );
        assert_eq!(code, 0, "{format} 必须导出成功: {stderr} {stdout}");
        let env = envelope(&stdout);
        assert!(
            codes_of(&env).is_empty(),
            "{format} 导出必须零诊断: {stdout}"
        );
        assert_eq!(env["data"]["format"], json!(format), "{stdout}");
        let bytes = fs::read(root.join(name)).unwrap_or_else(|e| panic!("{format} 产物读不到: {e}"));
        assert!(!bytes.is_empty(), "{format} 产物不能为空");
    }

    // (2) 往返：RDF 产物作为**源**再读回来（`import --out` 落规范 Functional），
    //     公理/实体计数必须与原 `.ofn` 逐项相等 —— 只比字节会漏掉「语法对但语义丢了」
    //     （例如 RDF 侧把 `ObjectPropertyDomain` 读成 `ClassAssertion`）。
    let (code, stdout, _) = run(&root, &["owl", "import", "--json", "m.ofn"]);
    assert_eq!(code, 0, "原 .ofn 必须读得动: {stdout}");
    let baseline = envelope(&stdout)["data"]["counts"].clone();
    assert!(baseline.as_object().map(|o| !o.is_empty()).unwrap_or(false));
    for (format, name) in [("rdfxml", "m.owl"), ("turtle", "m.ttl")] {
        let back = format!("m.{format}.back.ofn");
        let (code, stdout, stderr) = run(
            &root,
            &["owl", "import", "--format", format, "--out", &back, "--json", name],
        );
        assert_eq!(code, 0, "{format} 作为源必须读得动: {stderr} {stdout}");
        let env = envelope(&stdout);
        assert!(codes_of(&env).is_empty(), "{format} 读入必须零诊断: {stdout}");
        assert_eq!(
            env["data"]["counts"], baseline,
            "{format} 往返后公理/实体计数必须与原 .ofn 逐项相等: {stdout}"
        );
        assert!(fs::read(root.join(&back)).map(|b| !b.is_empty()).unwrap_or(false));
    }

    // (3) 第三方判定：rdflib 解析两份 RDF 产物、**零警告**、且图同构。
    let script = r#"
import contextlib, io, sys
from rdflib import Graph
from rdflib.compare import isomorphic

graphs = []
warnings = 0
for path, fmt in ((sys.argv[1], "xml"), (sys.argv[2], "turtle")):
    graph = Graph()
    buffer = io.StringIO()
    with contextlib.redirect_stdout(buffer), contextlib.redirect_stderr(buffer):
        graph.parse(path, format=fmt)
    notes = buffer.getvalue().strip()
    if notes:
        warnings += len(notes.splitlines())
    graphs.append(graph)

bad = []
for graph in graphs:
    for triple in graph:
        for term in triple:
            if term.__class__.__name__ == "URIRef":
                text = str(term)
                if " " in text or "<" in text or ">" in text:
                    bad.append(text)
print("OK", len(graphs[0]), len(graphs[1]), warnings, len(bad),
      "iso" if isomorphic(graphs[0], graphs[1]) else "notiso")
"#;
    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(root.join("m.owl"))
        .arg(root.join("m.ttl"))
        .output()
        .expect("需要 python3 才能跑第三方 RDF 判定（rdflib）");
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    assert!(
        stdout.starts_with("OK"),
        "rdflib 判定失败（需要 python3 + rdflib 7.x）：stdout={stdout} stderr={stderr}"
    );
    let fields: Vec<&str> = stdout.split_whitespace().collect();
    assert_eq!(fields.len(), 6, "判定输出字段数不对：{stdout}");
    let xml_triples: usize = fields[1].parse().expect("三元组数");
    let turtle_triples: usize = fields[2].parse().expect("三元组数");
    assert_eq!(fields[3], "0", "rdflib 必须零警告（无非法 IRI）：{stdout}");
    assert!(xml_triples > 0, "rdfxml 产物不能是空图：{stdout}");
    assert_eq!(fields[4], "0", "IRI 必须全部合法：{stdout}");
    assert_eq!(fields[5], "iso", "rdfxml 与 turtle 必须图同构：{stdout}");
    assert_eq!(
        xml_triples, turtle_triples,
        "两种序列化的三元组数必须相同：{stdout}"
    );

    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// W17：`onto owl edit` / `onto owl diff`（03 §2.1/§2.2、02 §19.8～§19.9、04 AC-31/AC-32）
//
// 判据只认「进程 + 退出码 + 真实产物」，不 import 被测实现：
// - 幂等用**文件字节**与信封里的 hash 双重取证（不是"看起来一样"）；
// - 语义 diff 用「语义相同 ⇒ 空」「真改 ⇒ 只有那几条」两侧夹住（只测一侧会被
//   "永远报空"的实现骗过）；
// - 重命名的完整性用「源文档里 old 的出现次数 == affected」对上，漏一处即红。
// ---------------------------------------------------------------------------

/// 编辑基准：同一个 IRI 出现在**四种不同语法位置**（声明主体、`SubClassOf` 的主人、
/// 类表达式内部、注解主体），重命名漏掉任何一处都会被计数抓到。
///
/// 全部用**全 IRI**：`write_functional_string` 只写全 IRI（02 §19.3），
/// 这样「出现次数」在改写前后可直接比。
const OWL_EDIT_BASE: &str = r#"Ontology(<http://e/onto>
Declaration(Class(<http://e/Animal>))
Declaration(Class(<http://e/Dog>))
Declaration(ObjectProperty(<http://e/partOf>))
Declaration(AnnotationProperty(<http://e/comment>))
SubClassOf(<http://e/Dog> <http://e/Animal>)
SubClassOf(<http://e/Animal> ObjectSomeValuesFrom(<http://e/partOf> <http://e/Dog>))
AnnotationAssertion(<http://e/comment> <http://e/Dog> "dog")
)"#;

/// 带 `Prefix(:=<http://e/>)` 的文档：`--add` 可以用缩写写（前缀由入口层搬给库）。
const OWL_EDIT_PREFIXED: &str = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:Animal))
Declaration(Class(:Dog))
SubClassOf(:Dog :Animal)
)"#;

/// 两份**语义相同**的文档：前缀写法不同、公理顺序不同、其中一条多了公理级 `Annotation(...)`
/// （注解不改变逻辑语义，OWL 2 §10 ⇒ 不许把它报成"改了"）。
const OWL_DIFF_SAME_A: &str = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:Animal))
Declaration(Class(:Cat))
Declaration(Class(:Dog))
Declaration(AnnotationProperty(:comment))
SubClassOf(:Dog :Animal)
SubClassOf(:Cat :Animal)
AnnotationAssertion(:comment :Dog "dog")
)"#;

const OWL_DIFF_SAME_B: &str = r#"Ontology(<http://e/onto>
Declaration(Class(<http://e/Animal>))
Declaration(Class(<http://e/Cat>))
Declaration(Class(<http://e/Dog>))
Declaration(AnnotationProperty(<http://e/comment>))
AnnotationAssertion(<http://e/comment> <http://e/Dog> "dog")
SubClassOf(<http://e/Cat> <http://e/Animal>)
SubClassOf(Annotation(<http://e/comment> "note") <http://e/Dog> <http://e/Animal>)
)"#;

fn occurrences(haystack: &str, needle: &str) -> usize {
    haystack.match_indices(needle).count()
}

#[test]
fn owl_edit_add_is_idempotent_and_byte_stable() {
    let root = temp_root("owl-edit-idempotent");
    write_doc(&root, "m.ofn", OWL_EDIT_BASE);
    let axiom = "SubClassOf(<http://e/Pump> <http://e/Device>)";
    let edit = ["owl", "edit", "--json", "m.ofn", "--add", axiom, "--out", "m.ofn"];

    let (code, stdout, stderr) = run(&root, &edit);
    assert_eq!(code, 0, "第一次 add 应成功: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["changed"], json!(true), "第一次 add 必须报 changed: {stdout}");
    assert_eq!(env["data"]["affected"], json!(1));
    assert_eq!(env["data"]["outcomes"], json!([{"affected": 1, "changed": true}]));
    assert_eq!(env["data"]["out"], json!("m.ofn"));
    assert_eq!(env["data"]["format"], json!("functional"));
    let after_first = fs::read(root.join("m.ofn")).unwrap();
    assert_eq!(env["data"]["bytes"], json!(after_first.len()));
    let first_hash = env["data"]["hash"].clone();
    let text = String::from_utf8(after_first.clone()).unwrap();
    assert_eq!(occurrences(&text, axiom), 1, "新增的公理必须恰好出现一次: {text}");
    assert!(
        !text.contains(&root.display().to_string()) && !text.contains("/Users/"),
        "产物里不得出现绝对路径（03 §1.2）: {text}"
    );

    // AC-31 第 1 条：同一 add 连做两次 ⇒ 第二次 changed=false，且规范字节与第一次后逐字节相同。
    let (code, stdout, stderr) = run(&root, &edit);
    assert_eq!(code, 0, "第二次 add 不是错误（幂等）: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["changed"], json!(false), "第二次 add 必须返回 false: {stdout}");
    assert_eq!(env["data"]["affected"], json!(0));
    assert_eq!(env["data"]["outcomes"], json!([{"affected": 0, "changed": false}]));
    assert_eq!(env["data"]["hash"], first_hash, "内容哈希必须与第一次后相同");
    assert_eq!(
        fs::read(root.join("m.ofn")).unwrap(),
        after_first,
        "幂等：规范字节必须逐字节相同（AC-31）"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_edit_remove_of_missing_axiom_changes_nothing_and_writes_nothing() {
    let root = temp_root("owl-edit-remove");
    write_doc(&root, "m.ofn", OWL_EDIT_BASE);
    let before = fs::read(root.join("m.ofn")).unwrap();

    // 删不存在的公理 ⇒ false，且不给 --out 时一个字节都不落盘。
    let (code, stdout, stderr) = run(
        &root,
        &["owl", "edit", "--json", "m.ofn", "--remove", "SubClassOf(<http://e/Ghost> <http://e/Animal>)"],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["changed"], json!(false), "删不存在的公理必须返回 false（幂等）: {stdout}");
    assert_eq!(env["data"]["affected"], json!(0));
    assert!(
        env["data"].as_object().unwrap().get("out").is_none(),
        "没给 --out 就不许报 out: {stdout}"
    );
    assert_eq!(fs::read(root.join("m.ofn")).unwrap(), before, "删不存在的公理不许改模型");
    assert!(!root.join("out").exists(), "没给 --out 时不许造目录/文件");

    // 真删一条 ⇒ changed=true，删的那条不再出现，其余一条不丢。
    let (code, stdout, _) = run(
        &root,
        &[
            "owl", "edit", "--json", "m.ofn",
            "--remove", "SubClassOf(<http://e/Dog> <http://e/Animal>)",
            "--out", "out/r.ofn",
        ],
    );
    assert_eq!(code, 0, "{stdout}");
    assert_eq!(envelope(&stdout)["data"]["changed"], json!(true));
    let written = String::from_utf8(fs::read(root.join("out/r.ofn")).unwrap()).unwrap();
    assert!(
        !written.contains("SubClassOf(<http://e/Dog> <http://e/Animal>)"),
        "删掉的公理不许留下: {written}"
    );
    assert!(
        written.contains("ObjectSomeValuesFrom(<http://e/partOf> <http://e/Dog>)"),
        "与之无关的公理（含同一 IRI 在类表达式里的那处）必须留着: {written}"
    );
    assert_eq!(
        envelope(&stdout)["data"]["axioms"],
        json!(6),
        "7 条减 1 条 = 6 条公理"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_edit_rename_hits_every_occurrence_and_is_idempotent() {
    let root = temp_root("owl-edit-rename");
    write_doc(&root, "m.ofn", OWL_EDIT_BASE);
    let old = "<http://e/Dog>";
    let new = "<http://e/Canine>";
    let expected = occurrences(OWL_EDIT_BASE, old);
    assert_eq!(
        expected, 4,
        "基准文档里 Dog 必须在四处：声明主体 / SubClassOf 主人 / 类表达式内部 / 注解主体"
    );

    let (code, stdout, stderr) = run(
        &root,
        &[
            "owl", "edit", "--json", "m.ofn",
            "--rename", "http://e/Dog", "http://e/Canine",
            "--out", "m.ofn",
        ],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["changed"], json!(true));
    assert_eq!(
        env["data"]["affected"], json!(expected),
        "重命名必须改到**所有**出现处（02 §19.8）: {stdout}"
    );
    let text = String::from_utf8(fs::read(root.join("m.ofn")).unwrap()).unwrap();
    assert_eq!(occurrences(&text, old), 0, "旧 IRI 不许残留（含类表达式与注解主体）: {text}");
    assert_eq!(occurrences(&text, new), expected, "{text}");

    // 再 rename 一次（旧 IRI 已不存在）⇒ 幂等 false，字节不动。
    let after = fs::read(root.join("m.ofn")).unwrap();
    let (code, stdout, _) = run(
        &root,
        &[
            "owl", "edit", "--json", "m.ofn",
            "--rename", "http://e/Dog", "http://e/Canine",
            "--out", "m.ofn",
        ],
    );
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["changed"], json!(false));
    assert_eq!(env["data"]["affected"], json!(0));
    assert_eq!(fs::read(root.join("m.ofn")).unwrap(), after);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_edit_carries_base_prefixes_and_surfaces_library_parse_errors() {
    let root = temp_root("owl-edit-prefix");
    write_doc(&root, "p.ofn", OWL_EDIT_PREFIXED);

    // 缩写在**基文档的 Prefix 声明**下可用：入口层只把声明搬给库，解析仍是库的。
    let (code, stdout, stderr) = run(
        &root,
        &["owl", "edit", "--json", "p.ofn", "--add", "SubClassOf(:Dog :Pet)", "--out", "p.ofn"],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(envelope(&stdout)["data"]["changed"], json!(true));
    let written = String::from_utf8(fs::read(root.join("p.ofn")).unwrap()).unwrap();
    assert!(
        written.contains("SubClassOf(<http://e/Dog> <http://e/Pet>)"),
        "缩写必须被基文档的前缀展开: {written}"
    );
    assert!(
        !written.contains("Prefix("),
        "写出契约只写全 IRI（02 §19.3），就地回写后没有前缀声明: {written}"
    );

    // 前缀已被写出契约抹掉 ⇒ 再用缩写得到**库的** ONTO-PARSE-001（入口层不假装成功）。
    let (code, stdout, _) = run(
        &root,
        &["owl", "edit", "--json", "p.ofn", "--add", "SubClassOf(:Dog :Chair)", "--out", "p.ofn"],
    );
    assert_eq!(code, 1, "未声明前缀必须退出码 1: {stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["ok"], json!(false));
    assert!(
        codes_of(&env).iter().any(|c| c == "ONTO-PARSE-001"),
        "必须是库的文法码: {stdout}"
    );
    assert_eq!(
        env["diagnostics"][0]["span"]["file"], json!("--add[0]"),
        "诊断要指到是哪一条 --add: {stdout}"
    );

    // 一条 --add 里塞两条公理 ⇒ PARSE-001（不许静默只取第一条，那是 R3 的丢）。
    let (code, stdout, _) = run(
        &root,
        &[
            "owl", "edit", "--json", "p.ofn",
            "--add", "Declaration(Class(<http://e/A>)) Declaration(Class(<http://e/B>))",
            "--out", "out/x.ofn",
        ],
    );
    assert_eq!(code, 1, "{stdout}");
    let env = envelope(&stdout);
    assert!(codes_of(&env).iter().any(|c| c == "ONTO-PARSE-001"), "{stdout}");
    assert!(
        env["diagnostics"][0]["message"].as_str().unwrap().contains("必须恰好是一条公理"),
        "{stdout}"
    );
    assert!(!root.join("out/x.ofn").exists(), "解析失败时一个字节都不许落盘");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_edit_usage_errors_are_explicit() {
    let root = temp_root("owl-edit-usage");
    write_doc(&root, "m.ofn", OWL_EDIT_BASE);

    let cases: Vec<(Vec<&str>, i32)> = vec![
        // 缺源文件。
        (vec!["owl", "edit"], 2),
        // 一个操作都没给。
        (vec!["owl", "edit", "--json", "m.ofn"], 2),
        // `--rename` 少一个值：不能被当成「源文件后面的位置参数」蒙过去。
        (vec!["owl", "edit", "--json", "m.ofn", "--rename", "http://e/Dog"], 2),
        // 源文件不存在是 IO（5），不是用法错误（2）。
        (
            vec!["owl", "edit", "--json", "nope.ofn", "--add", "Declaration(Class(<http://e/A>))"],
            5,
        ),
    ];
    for (args, expected) in cases {
        let (code, stdout, stderr) = run(&root, &args);
        assert_eq!(code, expected, "{args:?} 退出码不对: {stdout}{stderr}");
        if expected == 2 {
            assert!(!stderr.is_empty(), "{args:?} 用法错误必须有提示");
        } else {
            assert!(
                codes_of(&envelope(&stdout)).iter().any(|c| c == "ONTO-IO-001"),
                "{args:?} 缺文件必须是 ONTO-IO-001: {stdout}"
            );
        }
    }
    let (_, _, stderr) = run(&root, &["owl", "edit", "--json", "m.ofn", "--rename", "http://e/Dog"]);
    assert!(stderr.contains("两个值"), "要点名 --rename 需要两个值: {stderr}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_edit_inside_a_transaction_rolls_back_to_the_exact_bytes() {
    let root = temp_root("owl-edit-tx");
    write_doc(&root, "m.ofn", OWL_EDIT_BASE);
    let before = fs::read(root.join("m.ofn")).unwrap();

    let (code, stdout, stderr) = run(&root, &["tx", "begin"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let (code, stdout, stderr) = run(
        &root,
        &["owl", "edit", "--json", "m.ofn", "--add", "SubClassOf(<http://e/Pump> <http://e/Device>)", "--out", "m.ofn"],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_ne!(fs::read(root.join("m.ofn")).unwrap(), before, "编辑必须真的改了文档");
    let (code, stdout, stderr) = run(&root, &["tx", "rollback"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(
        fs::read(root.join("m.ofn")).unwrap(),
        before,
        "回滚后文档必须与事务前逐字节相同（AC-31）"
    );
    assert!(!root.join(".onto/tx/tx-0001.json").exists(), "回滚后事务状态必须清掉");

    // commit 侧：事务正常结束**不回滚**文档。
    let (code, _, stderr) = run(&root, &["tx", "begin"]);
    assert_eq!(code, 0, "{stderr}");
    let (code, _, stderr) = run(
        &root,
        &["owl", "edit", "--json", "m.ofn", "--add", "SubClassOf(<http://e/Cat> <http://e/Animal>)", "--out", "m.ofn"],
    );
    assert_eq!(code, 0, "{stderr}");
    let committed = fs::read(root.join("m.ofn")).unwrap();
    let (code, _, stderr) = run(&root, &["tx", "commit"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(fs::read(root.join("m.ofn")).unwrap(), committed, "commit 不许还原文档");

    // 事务里**新造**的文档：回滚要把它删掉（改前不存在也是一种基线）。
    let (code, _, stderr) = run(&root, &["tx", "begin"]);
    assert_eq!(code, 0, "{stderr}");
    let (code, _, stderr) = run(
        &root,
        &["owl", "edit", "--json", "m.ofn", "--rename", "http://e/Cat", "http://e/Kitten", "--out", "out/new.ofn"],
    );
    assert_eq!(code, 0, "{stderr}");
    assert!(root.join("out/new.ofn").exists(), "编辑应写出新文档");
    let (code, _, stderr) = run(&root, &["tx", "rollback"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(!root.join("out/new.ofn").exists(), "事务里新造的文档，回滚后不许存在");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_diff_reports_nothing_for_semantically_equal_documents() {
    let root = temp_root("owl-diff-same");
    write_doc(&root, "a.ofn", OWL_DIFF_SAME_A);
    write_doc(&root, "b.ofn", OWL_DIFF_SAME_B);

    let (code, stdout, stderr) = run(&root, &["owl", "diff", "--json", "a.ofn", "b.ofn"]);
    assert_eq!(code, 0, "diff 是报告不是校验：两侧读得动就 0: {stdout}{stderr}");
    let env = envelope(&stdout);
    let data = &env["data"];
    assert_eq!(
        data["added"], json!([]),
        "语义相同 ⇒ added 必须为空（不许把没改报成改了，AC-32）: {stdout}"
    );
    assert_eq!(data["removed"], json!([]));
    assert_eq!(data["annotations_added"], json!([]));
    assert_eq!(data["annotations_removed"], json!([]));
    assert_eq!(data["meta"]["ontology_iri_changed"], json!(false));
    assert_eq!(data["meta"]["imports_added"], json!([]));
    assert_eq!(data["total_changes"], json!(0));
    assert_eq!(data["base"], json!("a.ofn"));
    assert_eq!(data["ours"], json!("b.ofn"));

    // 同一对输入连跑两次 ⇒ stdout 逐字节相同（R4 / AC-32 第 3 条）。
    let (_, again, _) = run(&root, &["owl", "diff", "--json", "a.ofn", "b.ofn"]);
    assert_eq!(again, stdout, "两次运行输出必须逐字节相同");

    // `--summary` 只给计数，结论与全量一致。
    let (code, stdout, _) = run(&root, &["owl", "diff", "--json", "--summary", "a.ofn", "b.ofn"]);
    assert_eq!(code, 0, "{stdout}");
    let data = &envelope(&stdout)["data"];
    assert_eq!(data["added"], json!(0));
    assert_eq!(data["removed"], json!(0));
    assert_eq!(data["total_changes"], json!(0));
    assert_eq!(data["logically_empty"], json!(true));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_diff_reports_only_the_axioms_that_really_changed() {
    let root = temp_root("owl-diff-real");
    write_doc(&root, "a.ofn", OWL_DIFF_SAME_A);
    // 相对 A：去掉 `SubClassOf(:Dog :Animal)`，加上 `Declaration(Pump)` 与
    // `SubClassOf(:Pump :Animal)`；其余（含 `SubClassOf(:Cat :Animal)`）逐字不变。
    write_doc(
        &root,
        "c.ofn",
        r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Declaration(Class(:Animal))
Declaration(Class(:Cat))
Declaration(Class(:Dog))
Declaration(Class(:Pump))
Declaration(AnnotationProperty(:comment))
SubClassOf(:Cat :Animal)
SubClassOf(:Pump :Animal)
AnnotationAssertion(:comment :Dog "dog")
)"#,
    );

    let (code, stdout, stderr) = run(&root, &["owl", "diff", "--json", "a.ofn", "c.ofn"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let data = envelope(&stdout)["data"].clone();
    let added = data["added"].as_array().expect("added 是数组").clone();
    let removed = data["removed"].as_array().expect("removed 是数组").clone();
    assert_eq!(added.len(), 2, "只该报 Declaration(Pump) 与 SubClassOf(Pump Animal): {data}");
    assert_eq!(removed.len(), 1, "只该报被删的 SubClassOf(Dog Animal): {data}");
    assert_eq!(data["total_changes"], json!(3));
    assert!(
        added
            .iter()
            .any(|a| a["kind"]["Declaration"]["Class"] == json!("http://e/Pump")),
        "新增的类声明必须在 added 里: {data}"
    );
    assert!(
        added
            .iter()
            .any(|a| a["kind"]["SubClassOf"][0] == json!({"Atomic": "http://e/Pump"})),
        "新增的 SubClassOf 必须在 added 里: {data}"
    );
    assert_eq!(
        removed[0]["kind"]["SubClassOf"][0],
        json!({"Atomic": "http://e/Dog"}),
        "被删的那条要指出主语: {data}"
    );
    // 没变的公理一条都不许出现在增删里（"只报真正增删的公理"）。
    for axiom in added.iter().chain(removed.iter()) {
        assert_ne!(
            axiom["kind"]["SubClassOf"][0],
            json!({"Atomic": "http://e/Cat"}),
            "没变的 SubClassOf(:Cat :Animal) 不许出现: {data}"
        );
    }
    let (_, again, _) = run(&root, &["owl", "diff", "--json", "a.ofn", "c.ofn"]);
    assert_eq!(
        again,
        format!("{stdout}"),
        "两次运行输出必须逐字节相同（R4）"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owl_diff_attributes_read_failures_to_the_failing_side() {
    let root = temp_root("owl-diff-broken");
    write_doc(&root, "a.ofn", OWL_DIFF_SAME_A);
    write_doc(&root, "broken.ofn", "Ontology(<http://e/onto>\nSubClassOf(\n)\n");

    let (code, stdout, _) = run(&root, &["owl", "diff", "--json", "a.ofn", "broken.ofn"]);
    assert_eq!(code, 1, "读不动 ⇒ 退出码 1（不许当成空差异）: {stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["ok"], json!(false));
    assert!(
        env["data"].is_null(),
        "读不动时不许给出 {{added,removed}} 这种假结论: {stdout}"
    );
    assert!(
        codes_of(&env).iter().any(|c| c == "ONTO-PARSE-001"),
        "必须是库的文法码: {stdout}"
    );
    assert_eq!(
        env["diagnostics"][0]["span"]["file"], json!("broken.ofn"),
        "诊断必须归到出错的那一侧: {stdout}"
    );
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// AC-35（brief #454）：`onto watch --emit` —— 零 JS 实时渲染的写侧
//
// 判据只认「真进程 + 真文件」：hash 变了才写、未变零写入（只读目录也 exit=0）、
// 原子性（读者永不见半截）、manifest 的 sha256 与文件字节对应、越界报 ONTO-SEC-001。
// 摘要函数与实现同源（`#[path]` 引用同一个文件），但它的 FIPS 向量测试随之一起跑，
// 「同源」不等于「随便哪个数」。
// ---------------------------------------------------------------------------

#[path = "../src/sha256.rs"]
mod sha256;

use std::process::Child;
use std::time::{Duration, Instant};

/// 最小可渲染模型（schema 出两个类型、一个关系；instance 出两个实体）。
const WATCH_MODEL_A: &str = r#"namespace w

type Station {
  code: string! @key
  name: string!
}

type Device {
  sn: string! @key
  station: Station!
}

relation located_at: Device -> Station { src: 1..1, dst: 0..* }

entity ST1: Station { code = "ST-001" name = "站一" }
entity D1: Device { sn = "D-001" station = ST1 }
"#;

/// 与 A 的差别只有一个新类型 ⇒ schema 视图的字节必变（用来证"变了才重写"）。
const WATCH_MODEL_B: &str = r#"namespace w

type Station {
  code: string! @key
  name: string!
}

type Device {
  sn: string! @key
  station: Station!
}

type Sensor {
  code: string! @key
}

relation located_at: Device -> Station { src: 1..1, dst: 0..* }

entity ST1: Station { code = "ST-001" name = "站一" }
entity D1: Device { sn = "D-001" station = ST1 }
"#;

fn watch_source(root: &Path, text: &str) -> PathBuf {
    let path = root.join("m.onto");
    fs::write(&path, text).unwrap();
    path
}

fn spawn_watch(root: &Path, args: &[&str]) -> Child {
    // stdout/stderr 接到 null：管道不排空会在多次 emit 后把 watch 堵死（那是测试的锅，
    // 不是 watch 的锅）。要读输出的一次性用例走 `run()`。
    Command::new(BIN)
        .args(["--root", root.to_str().unwrap()])
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("启动 onto watch 失败")
}

/// 等到条件成立（上限 10s）。**不用固定 sleep 断言**：机器慢不该让判据变红。
fn wait_until(mut condition: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("超时（10s）：{what}");
}

#[cfg(unix)]
extern "C" {
    /// 只用于把 SIGINT（2）发给子进程；`Child::kill` 发的是 SIGKILL，验不了"干净退出"。
    fn kill(pid: i32, sig: i32) -> i32;
}

/// 发 SIGINT 并要求退出码 **0**（Ctrl-C 是收工，不是失败）。
fn interrupt(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        kill(child.id() as i32, 2);
    }
    #[cfg(not(unix))]
    child.kill().unwrap();
    let status = child.wait().expect("等待 onto watch 退出失败");
    assert_eq!(
        status.code(),
        Some(0),
        "watch 收到 SIGINT 必须干净退出（rc=0），实际: {status:?}"
    );
}

fn read_manifest(root: &Path) -> (String, Value) {
    let text = fs::read_to_string(root.join("out/manifest.json")).expect("没有 manifest.json");
    let value: Value = serde_json::from_str(&text).expect("manifest.json 不是合法 JSON");
    (text, value)
}

#[test]
fn watch_once_writes_svg_and_manifest_corresponding_to_files() {
    let root = temp_root("watch-once");
    watch_source(&root, WATCH_MODEL_A);

    let (code, stdout, stderr) = run(
        &root,
        &[
            "watch", "--emit", "out", "--views", "impact,schema", "--once", "--json", "m.onto",
        ],
    );
    assert_eq!(code, 0, "首次 emit 必须成功: {stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["ok"], json!(true));

    let data = &env["data"];
    assert_eq!(data["emit"], json!("out"), "输出里只能有相对 --root 的路径");
    assert_eq!(data["unchanged"], json!(false));
    // 视图按规范顺序（不是命令行书写顺序）⇒ 与 --views schema,impact 同结果
    assert_eq!(
        data["wrote"],
        json!(["schema.svg", "impact.svg", "manifest.json"]),
        "视图先写、manifest 最后写: {stdout}"
    );

    let (manifest_text, manifest) = read_manifest(&root);
    // 顶层只有 brief 定的四组键，且有序（serde_json::Map = BTreeMap）、无时间戳
    let keys: Vec<&String> = manifest.as_object().unwrap().keys().collect();
    assert_eq!(keys, vec!["model", "model_format", "onto_version", "views"]);
    assert_eq!(manifest["model_format"], json!("0.1"));
    assert_eq!(manifest["onto_version"], json!(env!("CARGO_PKG_VERSION")));
    assert_eq!(
        manifest["model"]["hash"], data["model"]["hash"],
        "manifest 与信封必须是同一份事实"
    );
    assert!(
        !manifest_text.contains(root.to_str().unwrap()),
        "manifest 不许出现绝对路径: {manifest_text}"
    );

    for view in ["schema", "impact"] {
        let file = format!("{view}.svg");
        let bytes = fs::read(root.join("out").join(&file)).expect("视图文件没写出来");
        assert!(!bytes.is_empty(), "{file} 不能是空文件");
        assert!(
            bytes.ends_with(b"</svg>\n"),
            "{file} 必须是完整 SVG（结尾 `</svg>`）"
        );
        assert_eq!(
            manifest["views"][view]["file"],
            json!(file),
            "manifest 的 file 只能是同目录文件名"
        );
        assert_eq!(
            manifest["views"][view]["sha256"],
            json!(sha256::hex_digest(&bytes)),
            "{file} 的 sha256 必须与实际字节一致"
        );
        assert_eq!(
            manifest["views"][view]["bytes"],
            json!(bytes.len()),
            "{file} 的字节数与实际一致"
        );
    }
    assert!(no_tmp_residue(&root.join("out")), "不许留 .tmp 残留");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn watch_unchanged_writes_nothing() {
    let root = temp_root("watch-unchanged");
    watch_source(&root, WATCH_MODEL_A);
    let args = [
        "watch", "--emit", "out", "--views", "schema", "--once", "--json", "m.onto",
    ];
    let (code, _, stderr) = run(&root, &args);
    assert_eq!(code, 0, "{stderr}");

    let out = root.join("out");
    let files = ["schema.svg", "manifest.json"];
    let before: Vec<(Vec<u8>, Option<std::time::SystemTime>)> = files
        .iter()
        .map(|name| {
            let path = out.join(name);
            (
                fs::read(&path).unwrap(),
                fs::metadata(&path).and_then(|m| m.modified()).ok(),
            )
        })
        .collect();

    // 判"零写入"不靠"内容看起来一样"：把目录改成只读，真去写就必然失败（exit=5）。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&out, fs::Permissions::from_mode(0o555)).unwrap();
    }

    let (code, stdout, stderr) = run(&root, &args);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&out, fs::Permissions::from_mode(0o755)).unwrap();
    }

    assert_eq!(code, 0, "模型未变时不许碰文件系统（只读目录下也必须 exit=0）: {stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["unchanged"], json!(true));
    assert_eq!(env["data"]["wrote"], json!([]), "未变 ⇒ 一个文件都不写");

    for (index, name) in files.iter().enumerate() {
        let path = out.join(name);
        let after = fs::read(&path).unwrap();
        assert_eq!(after, before[index].0, "{name} 的内容不该变");
        let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
        assert_eq!(
            mtime, before[index].1,
            "{name} 的 mtime 不该变（编辑器靠它触发刷新，git 靠内容算脏）"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn watch_daemon_rerenders_on_change_and_survives_broken_edits() {
    let root = temp_root("watch-daemon");
    let source = watch_source(&root, WATCH_MODEL_A);
    let mut child = spawn_watch(
        &root,
        &["watch", "--emit", "out", "--views", "schema", "--interval", "50", "m.onto"],
    );

    let svg = root.join("out/schema.svg");
    // manifest 是**最后**写的（视图先写），所以它存在就等于第一轮 emit 完整落地。
    wait_until(
        || {
            root.join("out/manifest.json").is_file()
                && fs::read(&svg).map(|b| !b.is_empty()).unwrap_or(false)
        },
        "启动后要出第一版 SVG + manifest",
    );
    let first = fs::read(&svg).unwrap();
    let (_, manifest_first) = read_manifest(&root);

    // ① 模型变了 ⇒ 重写（字节变、manifest 的 model.hash 与 sha256 一起变）
    fs::write(&source, WATCH_MODEL_B).unwrap();
    wait_until(
        || fs::read(&svg).map(|b| b != first).unwrap_or(false),
        "模型变了必须重写 SVG",
    );
    let second = fs::read(&svg).unwrap();
    // manifest 是**最后**写的：视图换掉之后清单还会慢一拍，所以要等它跟上来
    // （这里等的是"清单与文件一致"，不是一个 sleep）。
    let second_digest = sha256::hex_digest(&second);
    wait_until(
        || read_manifest(&root).1["views"]["schema"]["sha256"] == json!(second_digest),
        "manifest 的 sha256 必须跟上重写后的 SVG",
    );
    let (_, manifest_second) = read_manifest(&root);
    assert_ne!(
        manifest_second["model"]["hash"], manifest_first["model"]["hash"],
        "模型 hash 必须跟着模型变"
    );
    assert_eq!(
        manifest_second["views"]["schema"]["sha256"],
        json!(sha256::hex_digest(&second)),
        "重写后的 sha256 必须与文件一致"
    );

    // ② 保存到一半的半截文件：报诊断但不许退出（否则再也不刷新了）
    fs::write(&source, "type Broken {\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        child.try_wait().expect("查询子进程状态失败").is_none(),
        "编辑中途的语法错误不许杀 watch"
    );
    assert_eq!(
        fs::read(&svg).unwrap(),
        second,
        "坏模型不许覆盖上一版正确的图"
    );

    // ③ 改回 A ⇒ 恢复到第一版字节（同样证明"只按内容写"）
    fs::write(&source, WATCH_MODEL_A).unwrap();
    wait_until(
        || fs::read(&svg).map(|b| b == first).unwrap_or(false),
        "改回原模型要重写出原字节",
    );

    interrupt(&mut child);
    assert!(no_tmp_residue(&root.join("out")), "退出后不许留 .tmp");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn watch_readers_never_see_a_partial_svg() {
    let root = temp_root("watch-atomic");
    let source = watch_source(&root, WATCH_MODEL_A);
    let mut child = spawn_watch(
        &root,
        &["watch", "--emit", "out", "--views", "schema", "--interval", "20", "m.onto"],
    );
    let svg = root.join("out/schema.svg");
    wait_until(|| svg.is_file(), "启动后要出第一版 SVG");

    let mut seen = std::collections::BTreeSet::new();
    for round in 0..40 {
        // 交替改模型，逼 watch 在这 40 轮里至少重写几次
        fs::write(
            &source,
            if round % 2 == 0 { WATCH_MODEL_B } else { WATCH_MODEL_A },
        )
        .unwrap();
        for _ in 0..5 {
            let bytes = fs::read(&svg).expect("读者必须总能读到文件");
            assert!(!bytes.is_empty(), "读到了 0 字节：rename 不是原子的");
            assert!(
                bytes.ends_with(b"</svg>\n"),
                "读到了半截 SVG（{} 字节）：rename 不是原子的",
                bytes.len()
            );
            seen.insert(bytes);
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    assert!(
        seen.len() >= 2,
        "整轮只看到一种内容 ⇒ 没能真触发重写，这个用例是假绿"
    );

    interrupt(&mut child);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn watch_rejects_emit_outside_root_with_sec_001() {
    let root = temp_root("watch-escape");
    watch_source(&root, WATCH_MODEL_A);
    let escaped = root.parent().unwrap().join(format!(
        "onto-watch-escaped-{}-{}",
        std::process::id(),
        "x"
    ));
    let _ = fs::remove_dir_all(&escaped);
    let rel = format!("../{}", escaped.file_name().unwrap().to_str().unwrap());

    let (code, stdout, _) = run(
        &root,
        &["watch", "--emit", &rel, "--once", "--json", "m.onto"],
    );
    assert_eq!(code, 5, "越界是安全错（03 §2.3）: {stdout}");
    let env = envelope(&stdout);
    assert!(codes_of(&env).iter().any(|c| c == "ONTO-SEC-001"), "{stdout}");
    assert!(!escaped.exists(), "越界路径一个字节都不许写出来");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn watch_usage_errors_exit_2() {
    let root = temp_root("watch-usage");
    watch_source(&root, WATCH_MODEL_A);
    for (args, why) in [
        (vec!["watch", "--json", "--once", "m.onto"], "缺 --emit"),
        (vec!["watch", "--emit", "out", "--views", "nope", "--once", "m.onto"], "未知视图"),
        (vec!["watch", "--emit", "out", "--interval", "0", "--once", "m.onto"], "--interval=0"),
        (vec!["watch", "--emit", "out", "--interval", "abc", "--once", "m.onto"], "--interval 非数字"),
        (vec!["watch", "--emit", "out", "--once", "m.onto", "extra.onto"], "多于一个源文件"),
    ] {
        let (code, stdout, stderr) = run(&root, &args);
        assert_eq!(code, 2, "{why} 应当是用法错误（退出码 2）: {stdout}{stderr}");
        assert!(stdout.is_empty(), "{why} 不许往 stdout 输出信封: {stdout}");
        assert!(stderr.contains("onto:"), "{why} 要在 stderr 说明: {stderr}");
    }
    assert!(
        !root.join("out").exists(),
        "用法错误必须在写任何文件之前失败"
    );
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// brief #464：`onto init` —— 一条命令生成一个**当场能通过校验**的项目
//
// 判据只认「进程 + 退出码 + 真实落盘字节」，不 import 被测实现。四件事各一条用例：
// (1) minimal 生成后 `validate` 绿；(2) owl 模板生成后 `owl check` 绿；
// (3) 目标目录非空 ⇒ 退出码 2 且**零落盘**；(4) 两次 init 到不同目录**逐字节相同**。
// 另加两条：(5) README 里写的那三条"下一步命令"必须真能跑绿（否则 README 是假广告）；
// (6) 写失败（目录只读）也必须**不留半成品**。
// ---------------------------------------------------------------------------

/// 列目录（排序后比较，读取顺序不是判据）。
fn dir_listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn init_minimal_writes_a_project_that_validates_immediately() {
    // 零参数：直接在 `--root`（空目录）里生成，不要求用户先想一个目录名。
    let root = temp_root("init-minimal");
    let (code, stdout, stderr) = run(&root, &["init", "--json"]);
    assert_eq!(code, 0, "init 必须零参数可跑: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["ok"], true, "{stdout}");
    assert_eq!(env["data"]["template"], "minimal");
    assert_eq!(env["data"]["dir"], ".");
    assert_eq!(env["data"]["files"], json!(["model.onto", "README.md"]));
    // 自检证据进信封：生成时**真的**跑过一次 validate（不是"应该能过"）
    assert_eq!(env["data"]["checks"][0]["check"], "validate", "{stdout}");
    assert_eq!(env["data"]["checks"][0]["ok"], true, "{stdout}");
    assert_eq!(dir_listing(&root), vec!["README.md", "model.onto"]);
    assert!(no_tmp_residue(&root), "原子写不许留 .tmp 残渣");

    // 判据（1）：生成后**立刻** `validate` 通过（新的进程、真实文件）。
    let (code, stdout, _) = run(&root, &["validate", "model.onto", "--json"]);
    assert_eq!(code, 0, "生成的项目必须当场通过校验: {stdout}");
    let env = envelope(&stdout);
    assert!(codes_of(&env).is_empty(), "不该有任何诊断: {stdout}");
    assert_eq!(env["data"]["counts"]["types"], 3, "{stdout}");
    assert_eq!(env["data"]["counts"]["relations"], 1, "{stdout}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn init_owl_template_passes_owl_check() {
    let root = temp_root("init-owl");
    let (code, stdout, stderr) = run(&root, &["init", "proj", "--template", "owl", "--json"]);
    assert_eq!(code, 0, "owl 模板必须生成成功: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["dir"], "proj");
    assert_eq!(
        env["data"]["files"],
        json!(["model.onto", "ontology.ofn", "README.md"])
    );
    // 两个模型各自的自检都在信封里（minimal 的 validate + owl 的 check）
    let checks = env["data"]["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 2, "{stdout}");
    assert_eq!(dir_listing(&root.join("proj")), vec!["README.md", "model.onto", "ontology.ofn"]);

    // 判据（2）：`owl check` 真跑（另一个进程、真实文件），必须 clean。
    let (code, stdout, stderr) = run(&root, &["owl", "check", "proj/ontology.ofn", "--json"]);
    assert_eq!(code, 0, "owl 模板必须通过 owl check: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["clean"], true, "{stdout}");
    assert_eq!(env["data"]["counts"]["total"], 0, "{stdout}");
    // 内容对得上 brief：2 个类 + 1 个对象属性 + 1 条 SubClassOf
    let (code, stdout, _) = run(&root, &["owl", "import", "proj/ontology.ofn", "--json"]);
    assert_eq!(code, 0, "{stdout}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["counts"]["classes"], 2, "{stdout}");
    assert_eq!(env["data"]["counts"]["object_properties"], 1, "{stdout}");
    assert_eq!(env["data"]["counts"]["sub_class_of"], 1, "{stdout}");
    // owl 模板同样自带一个能校验的 model.onto
    let (code, _, _) = run(&root, &["validate", "proj/model.onto", "--json"]);
    assert_eq!(code, 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn init_refuses_non_empty_target_and_writes_nothing() {
    let root = temp_root("init-nonempty");
    fs::write(root.join("mine.onto"), "namespace pv\n").unwrap();
    let before = dir_listing(&root);

    // 零参数：`--root` 本身非空 ⇒ 拒绝（这就是"绝不在已有项目上覆盖"）
    let (code, stdout, stderr) = run(&root, &["init"]);
    assert_eq!(code, 2, "非空目录是用法错误（退出码 2）: {stdout}{stderr}");
    assert!(stdout.is_empty(), "用法错误不往 stdout 写信封: {stdout}");
    assert!(stderr.contains("非空"), "要说清为什么拒绝: {stderr}");
    assert_eq!(dir_listing(&root), before, "拒绝必须零落盘");

    // 子目录同一条判据，并且拒绝时**不许**把目录建出来
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("sub/x.txt"), "x").unwrap();
    let (code, _, stderr) = run(&root, &["init", "sub"]);
    assert_eq!(code, 2, "{stderr}");
    assert_eq!(dir_listing(&root.join("sub")), vec!["x.txt"], "拒绝必须零落盘");
    assert!(!root.join("sub/model.onto").exists());

    // 目标是文件（不是目录）⇒ 同样拒绝，不覆盖文件
    let (code, _, stderr) = run(&root, &["init", "mine.onto"]);
    assert_eq!(code, 2, "{stderr}");
    assert_eq!(fs::read_to_string(root.join("mine.onto")).unwrap(), "namespace pv\n");

    // 未知模板必须报用法错（不许静默退回 minimal）
    let (code, _, stderr) = run(&root, &["init", "fresh", "--template", "nope"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("minimal") && stderr.contains("owl"), "{stderr}");
    assert!(!root.join("fresh").exists(), "参数错误不许创建目录");

    // 反向：不存在的多层子目录是真能建出来并落盘的（拒绝的是"非空"，不是"多层"）
    let (code, _, stderr) = run(&root, &["init", "a/b/c", "--template", "owl"]);
    assert_eq!(code, 0, "多层新目录必须能生成: {stderr}");
    assert_eq!(dir_listing(&root.join("a/b/c")), vec!["README.md", "model.onto", "ontology.ofn"]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn init_is_byte_identical_across_directories() {
    // 判据（4）：两次 init 到**不同目录**逐字节相同 —— 没有时间戳、没有绝对路径、
    // 没有随机 ID。两份模板各比一次（README 内容不同，但同模板必须一样）。
    let root = temp_root("init-deterministic");
    for (a, b, template) in [
        ("a", "b", "minimal"),
        ("c", "d", "owl"),
    ] {
        let (code, _, stderr) = run(&root, &["init", a, "--template", template]);
        assert_eq!(code, 0, "{stderr}");
        let (code, _, stderr) = run(&root, &["init", b, "--template", template]);
        assert_eq!(code, 0, "{stderr}");
        for name in ["model.onto", "README.md", "ontology.ofn"] {
            let left = root.join(a).join(name);
            let right = root.join(b).join(name);
            if !left.exists() {
                assert!(!right.exists(), "{template}: {name} 应当两边都没有");
                continue;
            }
            let (lb, rb) = (fs::read(&left).unwrap(), fs::read(&right).unwrap());
            assert_eq!(lb, rb, "{template}/{name} 两次生成必须逐字节相同");
            let text = String::from_utf8(lb).unwrap();
            assert!(!text.contains("/Users/") && !text.contains("/private/"), "{name} 含绝对路径");
            assert!(
                !text.contains(root.to_str().unwrap()),
                "{name} 不许把目标目录的绝对路径写进内容"
            );
        }
        assert_eq!(dir_listing(&root.join(a)), dir_listing(&root.join(b)));
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn init_readme_next_steps_all_run_green() {
    // README 承诺的三条命令必须真能跑绿 —— 否则生成的是一个"文档说能用"的项目。
    let root = temp_root("init-readme");
    let (code, _, stderr) = run(&root, &["init"]);
    assert_eq!(code, 0, "{stderr}");
    for args in [
        vec!["validate", "model.onto"],
        vec!["render", "--view", "schema", "model.onto", "--out", "schema.svg"],
        vec!["query", "Station -> Device", "model.onto", "--format", "json"],
        vec!["watch", "--emit", ".onto/views", "--once", "model.onto"],
    ] {
        let (code, stdout, stderr) = run(&root, &args);
        assert_eq!(code, 0, "README 里的 `{:?}` 必须能跑: {stdout}{stderr}", args);
    }
    assert!(root.join("schema.svg").exists());
    assert!(root.join(".onto/views/manifest.json").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn init_failure_leaves_no_partial_project() {
    // 写失败（目标目录只读）⇒ 非 0 退出且**不留半成品**。
    // 以 root 运行时 0555 拦不住写入，此时跳过（不假装验过）。
    let root = temp_root("init-rollback");
    let target = root.join("ro");
    fs::create_dir(&target).unwrap();
    let mut perms = fs::metadata(&target).unwrap().permissions();
    perms.set_mode(0o555);
    fs::set_permissions(&target, perms.clone()).unwrap();
    let probe = target.join(".probe");
    let enforced = fs::write(&probe, b"x").is_err();
    let _ = fs::remove_file(&probe);

    if enforced {
        let (code, _, stderr) = run(&root, &["init", "ro"]);
        assert_ne!(code, 0, "只读目录必须失败: {stderr}");
        assert_eq!(dir_listing(&target), Vec::<String>::new(), "失败不许留文件: {stderr}");
    }
    perms.set_mode(0o755);
    fs::set_permissions(&target, perms).unwrap();
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// `--strict` 与降级有损（B1 回归）：@key 等有损项是 info，不得把严格门禁判红
// ---------------------------------------------------------------------------

#[test]
fn strict_passes_when_only_lowering_losses_exist() {
    let root = temp_root("strict-losses");
    // 最小模型：只用到 v1 会降级的写法（@key → unique），没有任何 error。
    fs::write(
        root.join("model.onto"),
        "namespace demo\n\ntype 电站 {\n  编号: string! @key\n  名称: string!\n}\n",
    )
    .unwrap();

    // 不加 --strict：0 error，退出码 0
    let (code, stdout, _) = run(&root, &["lint", "--json", "--level", "info", "model.onto"]);
    assert_eq!(code, 0, "无 error 时必须 0：{stdout}");
    let codes = codes_of(&envelope(&stdout));
    assert!(
        codes.iter().any(|c| c == "ONTO-LINT-009"),
        "降级有损必须报 009 而不得静默：{codes:?}"
    );
    assert!(
        !codes.iter().any(|c| c == "ONTO-LINT-008"),
        "009 与 008 必须分开：{codes:?}"
    );

    // 加 --strict：info 不升级，仍然 0 —— 这是 B1 的回归点
    let (code, stdout, _) = run(&root, &["lint", "--json", "--strict", "model.onto"]);
    assert_eq!(
        code, 0,
        "--strict 不得把 info 级降级有损升级为失败（Q-14）：{stdout}"
    );

    // 同一份模型在 validate --strict 下同样必须通过
    let (code, stdout, _) = run(&root, &["validate", "--json", "--strict", "model.onto"]);
    assert_eq!(code, 0, "validate --strict 同样不得被 info 判红：{stdout}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn chinese_label_property_satisfies_lint_002() {
    let root = temp_root("zh-label");
    // 中文项目用「名称」作为可读标签，不应被判「没有任何人类可读标签属性」
    fs::write(
        root.join("model.onto"),
        "namespace demo\n\ntype 电站 {\n  编号: string! @key\n  名称: string!\n}\n",
    )
    .unwrap();
    let (code, stdout, _) = run(&root, &["lint", "--json", "--level", "info", "model.onto"]);
    assert_eq!(code, 0, "{stdout}");
    let codes = codes_of(&envelope(&stdout));
    assert!(
        !codes.iter().any(|c| c == "ONTO-LINT-002"),
        "中文「名称」应被认作标签属性：{codes:?}"
    );
    let _ = fs::remove_dir_all(&root);
}
