// 极小的 API 冒烟测试：只验证对外冻结层的形状与 W2 签名收口（05 Q-11），
// 不验证任何业务逻辑。
//
// 跑法：`cargo test -p onto-core api`

use std::cell::RefCell;

use super::codes;
use super::{
    Diagnostic, Envelope, Exporter, ModelView, OntoError, Renderer, Severity, SourceSpan, Storage,
    View,
};
use crate::graph::{Entity, Graph};
use crate::schema::{Schema, TypeDef, TypeKind};

/// 最小的只读模型：规范字节固定，只用于证签名可用。
struct FakeModel;

impl ModelView for FakeModel {
    fn to_canonical_bytes(&self) -> Result<Vec<u8>, OntoError> {
        Ok(b"{\"format\":1,\"model\":{}}\n".to_vec())
    }
}

/// 内存存储：证明字节级接缝「原样存、原样取」，不含任何解释。
#[derive(Default)]
struct MemoryStorage {
    snapshot: RefCell<Option<Vec<u8>>>,
}

impl Storage for MemoryStorage {
    fn load_bytes(&self) -> Result<Vec<u8>, OntoError> {
        self.snapshot.borrow().clone().ok_or_else(|| {
            OntoError::store("快照不存在").with_hint("先编译一次源文件：onto eval model.onto")
        })
    }

    fn save_bytes(&self, bytes: &[u8]) -> Result<(), OntoError> {
        *self.snapshot.borrow_mut() = Some(bytes.to_vec());
        Ok(())
    }
}

/// 导出器：把实体标识按 id 序写出——既证签名收 `&Graph`，也证它真读到了模型。
struct FakeExporter;

impl Exporter for FakeExporter {
    fn export(&self, graph: &Graph, out: &mut dyn std::io::Write) -> Result<(), OntoError> {
        for id in graph.entity_ids() {
            out.write_all(id.as_bytes())?;
            out.write_all(b"\n")?;
        }
        Ok(())
    }
}

struct FakeRenderer;

impl Renderer for FakeRenderer {
    fn render(
        &self,
        graph: &Graph,
        view: View,
        out: &mut dyn std::io::Write,
    ) -> Result<(), OntoError> {
        // 确定性：只由 graph + view 决定，不写时间戳/随机 ID。
        writeln!(
            out,
            "<svg view=\"{}\" entities=\"{}\"/>",
            view,
            graph.entity_count()
        )?;
        Ok(())
    }
}

fn demo_graph() -> Graph {
    let mut schema = Schema::new("pv");
    schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
    let mut graph = Graph::new(schema);
    // 反序插入：字节/输出顺序仍必须由 id 字典序决定。
    graph
        .add_entity(Entity::with_key("pv", "Device", "D2"))
        .unwrap();
    graph
        .add_entity(Entity::with_key("pv", "Device", "D1"))
        .unwrap();
    graph
}

#[test]
fn api_diagnostic_and_envelope_roundtrip() {
    let span = SourceSpan::new("model.onto", 88, 5);
    let diag = Diagnostic::error(codes::CARD_001, "关系 located_at 的源端基数要求 1..1，实际为 2")
        .with_span(span.clone())
        .with_subject("pv:Device/D1")
        .with_hint("删除多余关系，或把 src 基数改为 0..*");

    // §3.2 诊断对象：键名与文档一致（col → column）。
    let json = diag.to_json();
    assert_eq!(json["code"], "ONTO-CARD-001");
    assert_eq!(json["severity"], "error");
    assert_eq!(json["span"]["file"], "model.onto");
    assert_eq!(json["span"]["line"], 88);
    assert_eq!(json["span"]["column"], 5);
    assert_eq!(json["subject"], "pv:Device/D1");

    // 信封：ok 由 error 级诊断决定；data 省略。
    let env = Envelope::error(diag.clone());
    assert!(!env.ok);
    assert_eq!(env.diagnostics.len(), 1);
    let text = env.to_json_string();
    let back: Envelope = serde_json::from_str(&text).expect("信封可反序列化");
    assert_eq!(back, env);

    // 往返后诊断仍等价。
    assert_eq!(back.diagnostics[0], diag);
    assert_eq!(back.diagnostics[0].span.as_ref().unwrap().col, 5);

    // 成功信封：空 diagnostics、ok = true，且 data 保留。
    let ok_env = Envelope::success(Some(serde_json::json!({ "types": 12 })));
    assert!(ok_env.ok);
    assert_eq!(ok_env.to_json()["data"]["types"], 12);
    let ok_back: Envelope = serde_json::from_str(&ok_env.to_json_string()).unwrap();
    assert_eq!(ok_back, ok_env);

    // severity 与 view 的字符串解析与文档一致。
    assert_eq!(Severity::parse("warning"), Some(Severity::Warning));
    assert_eq!(View::parse("impact"), Some(View::Impact));
    assert_eq!(View::Schema.as_str(), "schema");
}

// Q-11 裁决 1：ModelView 仍 object-safe，且规范字节可从 dyn 视图取出。
#[test]
fn api_model_view_is_object_safe_and_has_canonical_bytes() {
    let model: Box<dyn ModelView> = Box::new(FakeModel);
    let bytes = model.to_canonical_bytes().unwrap();
    assert_eq!(bytes, b"{\"format\":1,\"model\":{}}\n");
    // 确定性：两次调用字节一致。
    assert_eq!(model.to_canonical_bytes().unwrap(), bytes);
}

// Q-11 裁决 2：Storage 改字节级——原样存、原样取；没有快照时必须是错误而不是空字节。
#[test]
fn api_storage_is_byte_level_and_distinguishes_absent_snapshot() {
    let storage: Box<dyn Storage> = Box::new(MemoryStorage::default());

    let missing = storage.load_bytes().unwrap_err();
    assert_eq!(missing.code, codes::STORE_001);
    assert!(missing.hint.unwrap().contains("onto eval"));

    // 任意字节（含不是 UTF-8 的字节）都不许被改写。
    let payload: Vec<u8> = vec![0x7b, 0x00, 0xff, 0x0a];
    storage.save_bytes(&payload).unwrap();
    assert_eq!(storage.load_bytes().unwrap(), payload);
}

// Q-11 裁决 3：Exporter / Renderer 收具体类型 &Graph，且真的能读到模型内容。
#[test]
fn api_exporter_and_renderer_take_concrete_graph() {
    let graph = demo_graph();

    let exporter: Box<dyn Exporter> = Box::new(FakeExporter);
    let mut out: Vec<u8> = Vec::new();
    exporter.export(&graph, &mut out).unwrap();
    // 导出顺序只由稳定 id 决定（与插入顺序无关）。
    assert_eq!(out, b"pv:Device/D1\npv:Device/D2\n".to_vec());
    let again = {
        let mut out: Vec<u8> = Vec::new();
        exporter.export(&graph, &mut out).unwrap();
        out
    };
    assert_eq!(out, again, "同一图两次导出字节必须一致");

    let renderer: Box<dyn Renderer> = Box::new(FakeRenderer);
    let mut svg: Vec<u8> = Vec::new();
    renderer.render(&graph, View::Schema, &mut svg).unwrap();
    assert_eq!(
        String::from_utf8(svg).unwrap(),
        "<svg view=\"schema\" entities=\"2\"/>\n"
    );

    // 具体类型路径同样可用（v1 不做 dyn 多态）。
    let mut direct: Vec<u8> = Vec::new();
    FakeRenderer
        .render(&graph, View::Instance, &mut direct)
        .unwrap();
    assert!(String::from_utf8(direct).unwrap().contains("view=\"instance\""));
}
