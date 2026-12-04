//! 跨进程确定性取证（04 AC-09 / AC-17 的"两次运行 SHA-256 相同"）。
//!
//! 用例里的"两次渲染字节相同"是**同一进程内**的相等；AC-09 要求的是**两次运行**
//! （不同进程、不同时刻、可能不同目录）的产物哈希相同。本例子把五个视图 × 两种格式
//! 落到一个目录，由调用方跑两遍再 `shasum -a 256` 比对：
//!
//! ```text
//! cargo run -q -p onto-render --example dump -- target/render-a
//! cargo run -q -p onto-render --example dump -- target/render-b
//! (cd target/render-a && shasum -a 256 * ) > /tmp/a.sha
//! (cd target/render-b && shasum -a 256 * ) > /tmp/b.sha
//! diff /tmp/a.sha /tmp/b.sha   # 空 = 跨进程逐字节一致
//! ```
//!
//! 例子里刻意只用夹具文件名（不写绝对路径），因此产物里也不可能渗出本机路径。

use onto_core::api::View;
use onto_core::graph::Graph;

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

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/render-dump".to_owned());
    std::fs::create_dir_all(&out_dir).expect("创建输出目录失败");

    let views = [
        View::Schema,
        View::Instance,
        View::Evidence,
        View::State,
        View::Impact,
    ];
    for name in ["pv.onto", "assertions.onto", "evidence-ok.onto"] {
        let graph = fixture(name);
        let stem = name.trim_end_matches(".onto");
        for view in views {
            for format in [onto_render::Format::Svg, onto_render::Format::Mermaid] {
                let render = onto_render::render(&graph, view, format)
                    .unwrap_or_else(|d| panic!("渲染失败: {d:?}"));
                let path = format!(
                    "{out_dir}/{stem}.{}.{}",
                    view.as_str(),
                    format.as_str()
                );
                std::fs::write(&path, &render.body)
                    .unwrap_or_else(|e| panic!("写 {path} 失败: {e}"));
                println!(
                    "{path} nodes={} edges={} layers={} diagnostics={}",
                    render.stats.nodes,
                    render.stats.edges,
                    render.stats.layers,
                    render.diagnostics.len()
                );
            }
        }
    }
}
