//! 适配器入口（03 §1.1 `--adapter <file|stub>`、05 Q-22、04 §三 AC-18）。
//!
//! 判据只认「进程 + 退出码 + 真实产物字节」，不 import 被测实现（04 §十二 的验收纪律）。
//! 覆盖四件事，缺一不可：
//!
//! 1. **产物逐字节相同**：`--adapter stub` 与默认 `file` 对同一输入导出的文件字节相同；
//! 2. **诊断集合相同**：两次运行的 `diagnostics` 数组逐项相同（含 warning 级）；
//! 3. **非法值能红**：`--adapter <坏值>` 退出码 2，且报文里列出可用值；
//! 4. **适配器真的换了承载**：`stub` 不落盘（`.onto/` 不出现），`file` 落盘；
//!    `stub` 只读快照的命令必然报 `ONTO-STORE-001`（进程内存储跨进程为空）。
//!
//! 复跑：`cargo test -p onto-cli --test adapter`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_onto");

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn temp_root(tag: &str) -> PathBuf {
    let mut root = std::env::temp_dir();
    root.push(format!("onto-cli-adapter-it-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn copy_fixture(root: &Path, name: &str, as_name: &str) -> PathBuf {
    let target = root.join(as_name);
    fs::copy(fixture(name), &target).unwrap();
    target
}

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

// ---------------------------------------------------------------------------
// 1) 产物逐字节相同 + 2) 诊断集合相同（AC-18 的核心比对面）
// ---------------------------------------------------------------------------

/// AC-18 的比对面：同一条 `export --format jsonld`，适配器只换字节存取路径。
///
/// 用 `--level info` 把 warning 也显式打开：诊断数组里的每一条（码/severity/message/
/// span/subject/hint）都必须逐项相同，否则「诊断集合一致」只是默认级别过滤出来的假象。
#[test]
fn stub_and_file_export_the_same_bytes_and_the_same_diagnostics() {
    let root = temp_root("export-parity");
    copy_fixture(&root, "valid/pv.onto", "pv.onto");

    let (file_code, file_stdout, file_stderr) = run(
        &root,
        &["export", "--json", "--level", "info", "--format", "jsonld", "--out", "file.jsonld", "pv.onto"],
    );
    let (stub_code, stub_stdout, stub_stderr) = run(
        &root,
        &[
            "--adapter", "stub", "export", "--json", "--level", "info", "--format", "jsonld",
            "--out", "stub.jsonld", "pv.onto",
        ],
    );

    assert_eq!(file_code, 0, "默认 file 适配器必须成功: {file_stderr}");
    assert_eq!(stub_code, file_code, "stub 与 file 的退出码必须相同: {stub_stderr}");

    let file_bytes = fs::read(root.join("file.jsonld")).expect("file 适配器必须落盘");
    let stub_bytes = fs::read(root.join("stub.jsonld")).expect("stub 适配器必须交出同一份产物");
    assert_eq!(stub_bytes, file_bytes, "两条适配器路径的产物必须逐字节相同（AC-18）");

    let file_env = envelope(&file_stdout);
    let stub_env = envelope(&stub_stdout);
    assert_eq!(
        stub_env["diagnostics"], file_env["diagnostics"],
        "诊断集合必须逐项相同（含 warning 级）"
    );
    assert!(
        !file_env["diagnostics"].as_array().unwrap().is_empty(),
        "本用例要能判「诊断相同」，样本必须真的带诊断（否则是空集等于空集）"
    );
    // 产物摘要也必须相同：`bytes`/`hash` 是 AC-18 的机读判据面。
    assert_eq!(stub_env["data"]["bytes"], file_env["data"]["bytes"]);
    assert_eq!(stub_env["data"]["hash"], file_env["data"]["hash"]);
    let _ = fs::remove_dir_all(&root);
}

/// 诊断集合相同的**另一半**：模型本身有 error 时，两条路径都必须拒绝导出，
/// 且交回同一份诊断（适配器检查点在「有 error 就不导出」之后，不许改变这个顺序）。
#[test]
fn stub_and_file_refuse_an_invalid_model_with_the_same_diagnostics() {
    let root = temp_root("export-invalid");
    copy_fixture(&root, "invalid/dangling-ref.onto", "bad.onto");

    let (file_code, file_stdout, _) = run(
        &root,
        &["export", "--json", "--level", "info", "--format", "jsonld", "--out", "file.jsonld", "bad.onto"],
    );
    let (stub_code, stub_stdout, _) = run(
        &root,
        &[
            "--adapter=stub", "export", "--json", "--level", "info", "--format", "jsonld",
            "--out", "stub.jsonld", "bad.onto",
        ],
    );

    assert_eq!(file_code, 1, "有 error 级诊断 ⇒ 退出码 1（03 §2.3）");
    assert_eq!(stub_code, 1);
    assert_eq!(
        envelope(&stub_stdout)["diagnostics"],
        envelope(&file_stdout)["diagnostics"],
        "两条路径交回的诊断必须逐项相同"
    );
    assert!(!root.join("file.jsonld").exists(), "有 error 不得导出");
    assert!(!root.join("stub.jsonld").exists(), "有 error 不得导出");
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 3) 非法值能红（R3：报用法错并列出可用值）
// ---------------------------------------------------------------------------

#[test]
fn unknown_adapter_value_is_a_usage_error_that_lists_the_available_values() {
    let root = temp_root("bad-adapter");
    copy_fixture(&root, "valid/pv.onto", "pv.onto");

    for bad in ["stubb", "", "File", "memory", "postgres"] {
        let (code, stdout, stderr) = run(
            &root,
            &["--adapter", bad, "export", "--json", "--format", "jsonld", "--out", "o.jsonld", "pv.onto"],
        );
        assert_eq!(code, 2, "非法适配器值 `{bad}` 是用法错误（03 §2.3）");
        assert!(stdout.is_empty(), "用法错不写 stdout 信封: {stdout}");
        assert!(stderr.contains("--adapter"), "报文必须点名参数: {stderr}");
        assert!(stderr.contains(&format!("`{bad}`")), "报文必须回显收到的值: {stderr}");
        for available in ["file", "stub"] {
            assert!(
                stderr.contains(available),
                "报文必须列出可用值 `{available}`（R3）: {stderr}"
            );
        }
        assert!(!root.join("o.jsonld").exists(), "用法错一个字节都不写");
    }
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 4) 适配器真的换了承载（否则「两条路径」只是同一个东西的两份代码）
// ---------------------------------------------------------------------------

/// `file` 落盘、`stub` 不落盘，但**规范字节哈希相同**（承载不同、语义相同）。
#[test]
fn stub_keeps_the_snapshot_in_memory_while_file_writes_it() {
    let root = temp_root("carrier");
    copy_fixture(&root, "valid/pv.onto", "pv.onto");

    let (file_code, file_stdout, _) = run(&root, &["eval", "--json", "pv.onto"]);
    assert_eq!(file_code, 0);
    let file_env = envelope(&file_stdout);
    assert_eq!(file_env["data"]["snapshot"], ".onto/snapshot.json");
    let on_disk = root.join(".onto/snapshot.json");
    assert!(on_disk.exists(), "file 适配器必须把快照落盘");
    // 落盘的那份字节就是规范字节：用内核自己的内容指纹判，不手写哈希。
    let file_hash = onto_core::store::content_hash(&fs::read(&on_disk).unwrap());
    fs::remove_dir_all(root.join(".onto")).unwrap();

    let (stub_code, stub_stdout, _) = run(&root, &["--adapter", "stub", "eval", "--json", "pv.onto"]);
    assert_eq!(stub_code, 0);
    let stub_env = envelope(&stub_stdout);
    assert_eq!(
        stub_env["data"]["snapshot"], "<memory>",
        "stub 下快照没有路径，输出一个不存在的路径就是假话（R3）"
    );
    assert!(
        !root.join(".onto").exists(),
        "stub 适配器是进程内存储：不得创建 .onto/"
    );
    assert_eq!(
        stub_env["data"]["snapshot_hash"], file_env["data"]["snapshot_hash"],
        "承载不同但规范字节必须相同（否则适配器改了模型语义）"
    );
    assert_eq!(
        stub_env["data"]["snapshot_hash"], file_hash,
        "stub 报告的哈希必须等于 file 真正落盘的字节哈希（逐字节相同）"
    );
    assert_eq!(stub_env["data"]["identity"], file_env["data"]["identity"]);
    assert_eq!(stub_env["data"]["counts"], file_env["data"]["counts"]);
    let _ = fs::remove_dir_all(&root);
}

/// `stub` 只读快照的命令：进程内存储为空 ⇒ 报 `ONTO-STORE-001`（退出码 5），
/// 不返回空字节、不静默成功（闭世界语义，02 §5.3）。
#[test]
fn stub_reports_missing_snapshot_instead_of_silently_succeeding() {
    let root = temp_root("stub-missing");
    copy_fixture(&root, "valid/pv.onto", "pv.onto");

    let (code, stdout, _) = run(&root, &["--adapter", "stub", "export", "--json", "--format", "jsonld"]);
    assert_eq!(code, 5, "ONTO-STORE-001 ⇒ 退出码 5（03 §2.3）");
    let env = envelope(&stdout);
    assert_eq!(env["ok"], Value::Bool(false));
    assert_eq!(env["diagnostics"][0]["code"], "ONTO-STORE-001");
    // 同一份输入走默认 file 适配器仍能读到快照（证明红的是承载，不是输入）。
    assert_eq!(run(&root, &["eval", "--json", "pv.onto"]).0, 0);
    assert_eq!(run(&root, &["export", "--json", "--format", "jsonld", "--out", "o.jsonld"]).0, 0);
    let _ = fs::remove_dir_all(&root);
}

/// 无法落到 `api::Storage` 的命令（`tx` 要持久提交、`mcp` 把存储交给子进程）
/// 在 `stub` 下**显式拒绝**（用法错，退出码 2），不静默写盘、不静默丢旗标。
#[test]
fn commands_that_cannot_honour_the_memory_adapter_reject_it() {
    let root = temp_root("tx-stub");
    copy_fixture(&root, "valid/pv.onto", "pv.onto");

    for args in [
        vec!["--adapter", "stub", "tx", "begin", "--json"],
        vec!["--adapter", "stub", "mcp"],
    ] {
        let (code, stdout, stderr) = run(&root, &args);
        assert_eq!(code, 2, "{args:?} 必须报用法错（内存适配器没有持久面）: {stderr}");
        assert!(stdout.is_empty(), "用法错不写 stdout 信封: {stdout}");
        assert!(
            stderr.contains("file") && stderr.contains("stub"),
            "{args:?} 报文必须列出可用值（R3）: {stderr}"
        );
    }
    assert!(!root.join(".onto").exists(), "拒绝之后一个字节都不写");
    let _ = fs::remove_dir_all(&root);
}

/// R4：`stub` 路径同输入同输出（连跑两次逐字节相同）。
#[test]
fn stub_export_is_byte_identical_across_runs() {
    let root = temp_root("stub-determinism");
    copy_fixture(&root, "valid/pv.onto", "pv.onto");

    assert_eq!(
        run(&root, &["--adapter", "stub", "export", "--json", "--format", "jsonld", "--out", "a.jsonld", "pv.onto"]).0,
        0
    );
    assert_eq!(
        run(&root, &["--adapter", "stub", "export", "--json", "--format", "jsonld", "--out", "b.jsonld", "pv.onto"]).0,
        0
    );
    assert_eq!(
        fs::read(root.join("a.jsonld")).unwrap(),
        fs::read(root.join("b.jsonld")).unwrap(),
        "同输入两次导出必须逐字节相同"
    );
    let _ = fs::remove_dir_all(&root);
}
