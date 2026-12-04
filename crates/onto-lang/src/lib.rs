//! onto 语言前端 crate（`onto-lang`）：lexer、parser、resolver、typecheck。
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

pub mod lexer;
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

/// 名称解析失败（未知类型、未知属性、未声明的命名空间前缀）。
///
/// 注：03 §4 码表当前没有此码（只有 `ONTO-REF-001`），brief #7 明确要求
/// `ONTO-NAME-001`，已在看板上向 @diagnostics 登记新增码；码表就绪后本常量
/// 可与 `onto_core::api::codes` 保持一致。
pub const NAME_001: &str = "ONTO-NAME-001";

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
