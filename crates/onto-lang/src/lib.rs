//! onto 语言前端 crate（`onto-lang`）：lexer、parser、resolver、typecheck、lower。
//!
//! 依据：
//! - 语法草案与解析四步：02-设计.md §4.2、§4.4
//! - 语言速览（关键字/类型/注解/约束谓词/完整示例）：03-接口与命令.md §6
//! - 诊断码：03-接口与命令.md §4
//!
//! 边界（02 §4.1）：本 crate 只做**纯内存**的文本→AST 转换与静态检查，不读文件、不读网络、
//! 不执行脚本；诊断对象复用 [`onto_core::api`] 的类型，不复制结构。
//!
//! 确定性：AST 全部由 `Vec` + 有序结构组成，不含 `HashMap`、时间戳或随机 ID，
//! 因此同一输入两次解析的 `serde_json` 字节完全相同。
//!
//! [`lower`] 把 AST 降级成 `onto_core::schema::Schema` 与 `onto_core::graph::Graph`；
//! 每一处丢弃或压扁都产出诊断（05 Q-12 的已知有损项逐条对照），不静默。

pub mod lexer;
pub mod lower;
pub mod parser;
pub mod resolver;
pub mod typecheck;

pub use lexer::{lex, Token, TokenKind};
pub use parser::{
    Annotation, AssertDecl, Assignment, Ast, Card, ConstraintDecl, EntityDecl, EnumDecl, ImportDecl,
    MemberDecl, NamespaceDecl, Predicate, Prim, RelationDecl, TypeDecl, TypeExpr, Value,
};
pub use resolver::{resolve, NameKind, Resolution, Symbols};
pub use typecheck::check;

/// lowering 层（AST → onto-core `Schema`/`Graph`）：看板 #33 提案、#37 裁决、05 Q-12。
pub use lower::{
    loss, loss_tag, loss_tags, params_of, to_graph, to_properties, to_schema, Loss, LOSS_CODE,
    LOSS_SEVERITY,
};

/// 引用不存在的实体或类型（含未解析的命名空间前缀 / 未定义别名）码（03 §4）。
///
/// 本 crate 把「未知类型 / 未知字段 / 未声明的命名空间前缀 / 未定义别名」都归到
/// 这个码上：它们共同语义是「引用了一个不存在的实体或类型」。02 §14.1 固定区域为
/// 18 个值、没有 NAME 族，故不新增 NAME 系码（brief 缺陷裁决见看板 #29）。
pub use onto_core::api::codes::REF_001;

/// 词法或语法错误码（03 §4）。
pub use onto_core::api::codes::PARSE_001;
/// 数据类型不合法码（03 §4）。
pub use onto_core::api::codes::TYPE_001;

/// 语言前端入口：词法 → 语法 → 名称解析 → 类型检查。
///
/// 返回**部分** AST（语法出错时保留已成功解析的声明）和全部诊断，诊断按阶段与源序排列。
/// 语法阶段有 error 时不再跑名称解析与类型检查，避免级联噪声。
pub fn parse(src: &str, file: &str) -> (Ast, Vec<onto_core::api::Diagnostic>) {
    let (tokens, mut diagnostics) = lexer::lex(src, file);
    let (ast, parse_diagnostics) = parser::parse_tokens(&tokens, file);
    let syntax_failed = parse_diagnostics.iter().any(|d| d.code == PARSE_001);
    diagnostics.extend(parse_diagnostics);
    if syntax_failed {
        return (ast, diagnostics);
    }

    let (symbols, resolve_diagnostics) = resolver::resolve(&ast);
    diagnostics.extend(resolve_diagnostics);
    diagnostics.extend(typecheck::check(&ast, &symbols));
    (ast, diagnostics)
}

#[cfg(test)]
mod tests;
