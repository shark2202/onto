// 极小的 API 冒烟测试：只验证 W0 冻结层的形状，不验证任何业务逻辑。
//
// 跑法：`cargo test -p onto-core api`

use super::codes;
use super::{
    Diagnostic, Envelope, Exporter, ModelView, OntoError, Renderer, Severity, SourceSpan, Storage,
    View,
};

struct FakeModel;

impl ModelView for FakeModel {}

struct FakeExporter;

impl Exporter for FakeExporter {
    fn export(
        &self,
        _model: &dyn ModelView,
        out: &mut dyn std::io::Write,
    ) -> Result<(), OntoError> {
        out.write_all(b"{}").map_err(OntoError::from)
    }
}

struct FakeRenderer;

impl Renderer for FakeRenderer {
    fn render(&self, _view: View, out: &mut dyn std::io::Write) -> Result<(), OntoError> {
        out.write_all(b"<svg/>").map_err(OntoError::from)
    }
}

struct FakeStorage;

impl Storage for FakeStorage {
    fn load(&self) -> Result<Box<dyn ModelView>, OntoError> {
        Ok(Box::new(FakeModel))
    }

    fn save(&self, _model: &dyn ModelView) -> Result<(), OntoError> {
        Ok(())
    }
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

#[test]
fn api_traits_are_object_safe() {
    // trait object 可构造：这是四个成员并行实现的前提。
    let model: Box<dyn ModelView> = Box::new(FakeModel);
    let storage: Box<dyn Storage> = Box::new(FakeStorage);
    let exporter: Box<dyn Exporter> = Box::new(FakeExporter);
    let renderer: Box<dyn Renderer> = Box::new(FakeRenderer);

    let mut out: Vec<u8> = Vec::new();
    exporter.export(model.as_ref(), &mut out).unwrap();
    renderer.render(View::Schema, &mut out).unwrap();
    assert_eq!(out, b"{}<svg/>");
    assert!(storage.load().is_ok());
    assert!(storage.save(model.as_ref()).is_ok());
}
