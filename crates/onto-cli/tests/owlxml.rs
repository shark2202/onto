//! `onto owl import|export --format owlxml` 的**命令级**判据（brief #416，缺陷 #27 复发点）。
//!
//! 为什么单列一个文件：库侧 `onto_owl::owlxml` 24 条用例已绿，但"库实现了 ≠ 功能存在"
//! ——入口不放行时用户手里 `.owx` 打不开。所以这里的判据全都走**真进程 + 真产物**：
//!
//! 1. `onto owl export --format owlxml`（及别名 `owx`）退出码 0，产物是真的 XML；
//! 2. 产物由**第三方**解析（`python3 -c 'xml.etree...'`），零错误——不 import 被测实现，
//!    也不拿"我们自己能读回来"当合法 XML 的证据（那是自证）；
//! 3. 往返（owlxml → functional）后公理数一致；
//! 4. `.owx` 扩展名自己就能认出格式（不写 `--format` 也要走 OWL/XML，不许当 RDF/XML）；
//! 5. R4 确定性：两次导出逐字节相同。
//!
//! 复跑：`cargo test -p onto-cli --test owlxml`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_onto");

/// 与 `src/owl.rs` 用例同源的样例：命名类层次 + 三种属性 + 一个个体（覆盖 Declaration /
/// SubClassOf / 域值 / 断言，够证明往返不丢公理）。
const DOC: &str = r#"Prefix(:=<http://e/>)
Ontology(<http://e/onto>
Annotation(<http://www.w3.org/2000/01/rdf-schema#label> "样例"@zh)
Declaration(Class(:Animal))
Declaration(Class(:Bird))
Declaration(ObjectProperty(:partOf))
Declaration(DataProperty(:age))
Declaration(NamedIndividual(:bob))
SubClassOf(:Bird :Animal)
SubClassOf(:Animal ObjectSomeValuesFrom(:partOf :Bird))
ObjectPropertyDomain(:partOf :Animal)
ObjectPropertyRange(:partOf :Bird)
DataPropertyRange(:age <http://www.w3.org/2001/XMLSchema#integer>)
ClassAssertion(:Animal :bob)
)"#;

fn temp_root(tag: &str) -> PathBuf {
    let mut root = std::env::temp_dir();
    root.push(format!("onto-owlxml-test-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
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

fn write_doc(root: &Path, name: &str, body: &str) -> PathBuf {
    let path = root.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, body).unwrap();
    path
}

/// 第三方裁判：python 标准库 `xml.etree` 解析一份文件，零错误才算合法 XML。
///
/// 顺带把根元素的**每个**子元素的 OWL 2 名字空间一起查——"能被 XML 解析器读懂"不等于
/// "是 OWL/XML"（一个 `<foo/>` 也是合法 XML）。判据只认退出码，不解析自由文本。
fn xml_etree_parses(path: &Path) -> Result<(), String> {
    let script = r#"
import sys, xml.etree.ElementTree as ET
path = sys.argv[1]
tree = ET.parse(path)
root = tree.getroot()
OWL = '{http://www.w3.org/2002/07/owl#}'
elems = list(root.iter())
if len(elems) < 5:
    sys.exit('元素数过少（%d）：不像是 OWL/XML 产物' % len(elems))
bad = [e.tag for e in elems[1:] if not e.tag.startswith(OWL)]
if bad:
    sys.exit('不在 OWL 2 名字空间的元素：%r' % bad[:3])
print('OK', len(elems))
"#;
    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(path.to_str().unwrap())
        .output()
        .expect("启动 python3 失败（本判据需要 python3 + 标准库 xml.etree）");
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "python3 xml.etree 解析失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[test]
fn owl_export_owlxml_exits_zero_and_is_valid_xml_by_third_party() {
    let root = temp_root("export-owlxml");
    write_doc(&root, "m.ofn", DOC);

    let (code, stdout, stderr) = run(
        &root,
        &["owl", "export", "--format", "owlxml", "--json", "m.ofn", "--out", "out/m.owx"],
    );
    assert_eq!(code, 0, "`owl export --format owlxml` 必须退出码 0: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["format"], "owlxml");

    let written = root.join("out/m.owx");
    assert!(written.exists(), "产物没落地: {stdout}");
    let bytes = fs::read(&written).unwrap();
    assert_eq!(env["data"]["bytes"], bytes.len(), "字节数必须是实测，不是自报");
    xml_etree_parses(&written).expect("产物必须是第三方能零错误解析的 XML");

    // 默认输出路径也按格式命名（`out/model.owx`），不落成 `.ofn`。
    let (code, stdout, stderr) = run(
        &root,
        &["owl", "export", "--format", "owx", "--json", "m.ofn"],
    );
    assert_eq!(code, 0, "别名 `owx` 必须等价于 `owlxml`: {stdout}{stderr}");
    assert_eq!(envelope(&stdout)["data"]["format"], "owlxml");
    assert!(root.join("out/model.owx").exists(), "默认产物应是 out/model.owx");
    xml_etree_parses(&root.join("out/model.owx")).expect("默认产物也必须是合法 XML");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owlxml_round_trip_preserves_axiom_counts() {
    let root = temp_root("owlxml-roundtrip");
    write_doc(&root, "m.ofn", DOC);

    let (code, stdout, _) = run(&root, &["owl", "import", "--json", "m.ofn"]);
    assert_eq!(code, 0, "{stdout}");
    let before = envelope(&stdout)["data"]["counts"].clone();

    let (code, _stdout, stderr) = run(
        &root,
        &["owl", "export", "--format", "owlxml", "m.ofn", "--out", "out/a.owx"],
    );
    assert_eq!(code, 0, "{stderr}");
    // 源侧只靠扩展名 `.owx` 判格式 —— 入口必须认出 OWL/XML 而不是当 RDF/XML 报 PARSE-001。
    let (code, stdout, stderr) = run(&root, &["owl", "import", "--json", "out/a.owx"]);
    assert_eq!(code, 0, "`.owx` 应自动按 OWL/XML 读入: {stdout}{stderr}");
    let env = envelope(&stdout);
    assert_eq!(env["data"]["format"], "owlxml");
    let via_owlxml = env["data"]["counts"].clone();
    assert_eq!(via_owlxml["axioms"], before["axioms"], "owlxml 读回后公理数必须一致");
    assert_eq!(via_owlxml, before, "owlxml 读回后 counts 必须逐项一致");

    // 再走回 Functional：三条路（functional → owlxml → functional）公理数仍一致。
    let (code, _stdout, stderr) = run(
        &root,
        &["owl", "export", "--format", "functional", "out/a.owx", "--out", "out/back.ofn"],
    );
    assert_eq!(code, 0, "{stderr}");
    let (code, stdout, stderr) = run(&root, &["owl", "import", "--json", "out/back.ofn"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let back = envelope(&stdout)["data"]["counts"].clone();
    assert_eq!(back, before, "往返一圈后 counts 必须逐项一致");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn owlxml_export_is_byte_identical_across_runs() {
    let root = temp_root("owlxml-determinism");
    write_doc(&root, "m.ofn", DOC);

    for out in ["out/1.owx", "out/2.owx"] {
        let (code, _stdout, stderr) = run(
            &root,
            &["owl", "export", "--format", "owlxml", "m.ofn", "--out", out],
        );
        assert_eq!(code, 0, "{stderr}");
    }
    let first = fs::read(root.join("out/1.owx")).unwrap();
    let second = fs::read(root.join("out/2.owx")).unwrap();
    assert_eq!(first, second, "R4：两次导出必须逐字节相同");

    let _ = fs::remove_dir_all(&root);
}
