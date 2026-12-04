//! 语法分析（02 §4.2、03 §6）：token 流 → [`Ast`]。
//!
//! 采用的语法以 03 §6 为准（关键字、字段后缀、注解、约束谓词、§6.5 完整示例），
//! 并兼容 02 §4.2 草案里的 `[T]` 列表写法与 `list<T>` 写法。
//!
//! 命名空间限定名写作 `pv.Device`：词法产 `Ident/Dot/Ident`，parser 用
//! [`Parser::path`] 拼成单个限定名。`.` 不作他用（`..` 是基数分隔符）。

use serde::Serialize;

use onto_core::api::{codes, Diagnostic, SourceSpan};

use crate::lexer::{Token, TokenKind};

// ---------------------------------------------------------------- AST

/// 一份源文件的抽象语法树。字段按下标（声明顺序）保存，保证序列化确定性。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ast {
    /// 源文件路径（03 §1.2：输出中不出现绝对路径）。
    pub file: String,
    pub namespaces: Vec<NamespaceDecl>,
    pub imports: Vec<ImportDecl>,
    pub enums: Vec<EnumDecl>,
    pub types: Vec<TypeDecl>,
    pub relations: Vec<RelationDecl>,
    pub constraints: Vec<ConstraintDecl>,
    pub entities: Vec<EntityDecl>,
    pub assertions: Vec<AssertDecl>,
}

impl Ast {
    pub fn new(file: &str) -> Self {
        Self {
            file: file.to_string(),
            namespaces: Vec::new(),
            imports: Vec::new(),
            enums: Vec::new(),
            types: Vec::new(),
            relations: Vec::new(),
            constraints: Vec::new(),
            entities: Vec::new(),
            assertions: Vec::new(),
        }
    }

    /// 声明总数（测试与统计用）。
    pub fn declaration_count(&self) -> usize {
        self.namespaces.len()
            + self.imports.len()
            + self.enums.len()
            + self.types.len()
            + self.relations.len()
            + self.constraints.len()
            + self.entities.len()
            + self.assertions.len()
    }
}

/// `namespace pv`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NamespaceDecl {
    pub name: String,
    pub span: SourceSpan,
}

/// `import "a.onto" as ops`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ImportDecl {
    pub path: String,
    pub alias: Option<String>,
    pub span: SourceSpan,
}

/// `enum DeviceKind { INVERTER, METER }`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnumDecl {
    pub name: String,
    pub members: Vec<String>,
    pub span: SourceSpan,
    pub annotations: Vec<Annotation>,
}

/// `type Station { ... }`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TypeDecl {
    pub name: String,
    pub parent: Option<String>,
    pub members: Vec<MemberDecl>,
    pub span: SourceSpan,
    pub annotations: Vec<Annotation>,
}

/// `code: string! @key`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MemberDecl {
    pub name: String,
    pub ty: TypeExpr,
    /// `!` 或无后缀为真（03 §6.2：v1 默认必填），`?` 为假。
    pub required: bool,
    pub annotations: Vec<Annotation>,
    pub span: SourceSpan,
}

/// `relation located_at: Device -> Station { src: 1..1, dst: 0..* }`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RelationDecl {
    pub name: String,
    pub from: String,
    pub to: String,
    pub src: Card,
    pub dst: Card,
    pub span: SourceSpan,
    pub annotations: Vec<Annotation>,
}

/// 基数 `1..1` / `0..*`。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Card {
    pub min: u32,
    /// `*` 表示无上界。
    pub max: Option<u32>,
}

/// `constraint station_required on Device { require station }`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConstraintDecl {
    pub name: String,
    pub target: String,
    pub predicate: Predicate,
    pub span: SourceSpan,
    pub annotations: Vec<Annotation>,
}

/// 03 §6.4 的固定谓词词汇，不允许用户自定义表达式。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Predicate {
    Require(String),
    Unique(String),
    Range {
        field: String,
        min: Value,
        max: Value,
    },
    Enum {
        field: String,
        values: Vec<String>,
    },
    Regex {
        field: String,
        pattern: String,
    },
    Acyclic(String),
    Disjoint(String, String),
    Cardinality {
        relation: String,
        src: Card,
        dst: Card,
    },
    NoOverlap(String),
}

/// `entity ST1: Station { code = "ST-001" }`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EntityDecl {
    pub name: String,
    pub type_name: String,
    pub assignments: Vec<Assignment>,
    pub span: SourceSpan,
    pub annotations: Vec<Annotation>,
}

/// `code = "ST-001"`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Assignment {
    pub name: String,
    pub value: Value,
    pub span: SourceSpan,
}

/// `assert A1: Station.code = "ST-001"`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssertDecl {
    pub name: String,
    /// 断言主体的类型名（`Station` 或 `pv.Station`）。
    pub type_name: String,
    /// 被断言的属性名（`code`）。
    pub property: String,
    pub value: Value,
    pub span: SourceSpan,
    pub annotations: Vec<Annotation>,
}

/// 属性/注解值。数字保留原始文本，避免二进制浮点参与比较与序列化（02 §3.3）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Value {
    Str(String),
    Int(String),
    Decimal(String),
    Bool(bool),
    /// 名字引用：枚举成员或实体（由 resolver/typecheck 判定是哪一种）。
    Ref(String),
    List(Vec<Value>),
}

impl Value {
    pub fn kind_str(&self) -> &'static str {
        match self {
            Value::Str(_) => "string",
            Value::Int(_) => "int",
            Value::Decimal(_) => "decimal",
            Value::Bool(_) => "bool",
            Value::Ref(_) => "ref",
            Value::List(_) => "list",
        }
    }
}

/// 类型表达式：`string` / `Station` / `[Station]`（`list<Station>` 等价）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum TypeExpr {
    Prim(Prim),
    Named(String),
    List(Box<TypeExpr>),
}

/// 02 §3.3 / 03 §6.2 的内建类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Prim {
    String,
    Int,
    Decimal,
    Bool,
    Date,
    Datetime,
    Duration,
    Enum,
    Ref,
    Json,
}

impl Prim {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "string" => Prim::String,
            "int" => Prim::Int,
            "decimal" => Prim::Decimal,
            "bool" => Prim::Bool,
            "date" => Prim::Date,
            "datetime" => Prim::Datetime,
            "duration" => Prim::Duration,
            "enum" => Prim::Enum,
            "ref" => Prim::Ref,
            "json" => Prim::Json,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Prim::String => "string",
            Prim::Int => "int",
            Prim::Decimal => "decimal",
            Prim::Bool => "bool",
            Prim::Date => "date",
            Prim::Datetime => "datetime",
            Prim::Duration => "duration",
            Prim::Enum => "enum",
            Prim::Ref => "ref",
            Prim::Json => "json",
        }
    }
}

/// `@key` / `@unit("kW")` / `@evidence(E-001)`
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Annotation {
    pub name: String,
    pub args: Vec<Value>,
    pub span: SourceSpan,
}

impl Annotation {
    /// 无参注解是否存在。
    pub fn has(annotations: &[Annotation], name: &str) -> bool {
        annotations.iter().any(|a| a.name == name)
    }
}

// ---------------------------------------------------------------- parser

/// 语法入口：由 token 流构造 AST 与语法诊断。
pub fn parse_tokens(tokens: &[Token], file: &str) -> (Ast, Vec<Diagnostic>) {
    let mut p = Parser {
        tokens,
        i: 0,
        file,
        diagnostics: Vec::new(),
    };
    let ast = p.program();
    (ast, p.diagnostics)
}

struct Parser<'a> {
    tokens: &'a [Token],
    i: usize,
    file: &'a str,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &TokenKind {
        match self.tokens.get(self.i) {
            Some(t) => &t.kind,
            None => &TokenKind::Eof,
        }
    }

    fn span(&self) -> SourceSpan {
        match self.tokens.get(self.i) {
            Some(t) => t.span.clone(),
            None => match self.tokens.last() {
                Some(t) => t.span.clone(),
                None => SourceSpan::new(self.file, 1, 1),
            },
        }
    }

    fn bump(&mut self) -> Token {
        match self.tokens.get(self.i) {
            Some(t) => {
                self.i += 1;
                t.clone()
            }
            None => Token {
                kind: TokenKind::Eof,
                span: self.span(),
            },
        }
    }

    fn at(&self, tag: &str) -> bool {
        self.peek().tag() == tag
    }

    fn eat(&mut self, tag: &str) -> bool {
        if self.at(tag) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn error(&mut self, span: SourceSpan, message: impl Into<String>, hint: &str) {
        self.diagnostics.push(
            Diagnostic::error(codes::PARSE_001, message)
                .with_span(span)
                .with_hint(hint),
        );
    }

    /// 期待某种结构符号；失败时报错并返回 `false`（调用方决定是否放弃该声明）。
    fn expect(&mut self, tag: &str, hint: &str) -> Option<Token> {
        if self.at(tag) {
            Some(self.bump())
        } else {
            let span = self.span();
            let found = self.peek().describe();
            self.error(
                span,
                format!("期待 `{tag}`，实际是 {found}"),
                hint,
            );
            None
        }
    }

    /// 期待闭合 `}`；失败时把诊断指回**开括号**所在的行列（看板 #65(5)）。
    ///
    /// 为什么不用普通的 [`Parser::expect`]：文件尾缺 `}` 时 `expect` 的 span 落在
    /// EOF（最后一行之后），而真正可修的位置是开括号——从那里往下的结构都没闭合。
    /// 消息里同时给出「开括号在哪」与「解析停在哪」，两处信息都不丢。
    fn expect_close(&mut self, open: &Token, what: &str) -> bool {
        if self.at("}") {
            self.bump();
            return true;
        }
        let stop = self.span();
        let found = self.peek().describe();
        let (open_line, open_col) = (open.span.line, open.span.col);
        self.diagnostics.push(
            Diagnostic::error(
                codes::PARSE_001,
                format!(
                    "{what}的 `{{` 没有闭合（开括号在 {open_line}:{open_col}），\
                     解析在 {}:{} 处遇到 {found} 而结束",
                    stop.line, stop.col
                ),
            )
            .with_span(open.span.clone())
            .with_hint(format!(
                "在 {what}末尾补上 `}}` 闭合；诊断位置指回开括号行 {open_line}（#65(5)：\
                 落在文件尾不利于定位）"
            )),
        );
        false
    }

    /// 期待一个标识符（关键字不可作名字）。
    fn ident(&mut self, ctx: &str) -> Option<(String, SourceSpan)> {
        match self.peek().clone() {
            TokenKind::Ident(name) => {
                let tok = self.bump();
                Some((name, tok.span))
            }
            other => {
                let span = self.span();
                self.error(
                    span,
                    format!("{ctx} 需要一个标识符，实际是 {}", other.describe()),
                    "标识符由字母/下划线开头，后续可含字母、数字、下划线",
                );
                None
            }
        }
    }

    /// 限定名 `pv.Device`（也可与文件内默认命名空间同名的裸名）。
    fn path(&mut self, ctx: &str) -> Option<String> {
        let (first, _) = self.ident(ctx)?;
        let mut out = first;
        while self.at(".") {
            // 只接受 `.` 紧跟标识符；`..` 是基数符号，不在此消费。
            self.bump();
            let (seg, _) = self.ident(ctx)?;
            out.push('.');
            out.push_str(&seg);
        }
        Some(out)
    }

    // ------------------------------------------------------------ program

    fn program(&mut self) -> Ast {
        let mut ast = Ast::new(self.file);
        loop {
            if self.at("<文件结束>") {
                break;
            }
            match self.peek().clone() {
                TokenKind::KwNamespace => {
                    if let Some(d) = self.namespace() {
                        ast.namespaces.push(d);
                    }
                }
                TokenKind::KwImport => {
                    if let Some(d) = self.import() {
                        ast.imports.push(d);
                    }
                }
                TokenKind::KwEnum => {
                    if let Some(d) = self.enum_decl() {
                        ast.enums.push(d);
                    }
                }
                TokenKind::KwType => {
                    if let Some(d) = self.type_decl() {
                        ast.types.push(d);
                    }
                }
                TokenKind::KwRelation => {
                    if let Some(d) = self.relation() {
                        ast.relations.push(d);
                    }
                }
                TokenKind::KwConstraint => {
                    if let Some(d) = self.constraint() {
                        ast.constraints.push(d);
                    }
                }
                TokenKind::KwEntity => {
                    if let Some(d) = self.entity() {
                        ast.entities.push(d);
                    }
                }
                TokenKind::KwAssert => {
                    if let Some(d) = self.assert() {
                        ast.assertions.push(d);
                    }
                }
                other => {
                    let span = self.span();
                    self.error(
                        span,
                        format!("无法识别的声明起始：{}", other.describe()),
                        "声明只能以 namespace/import/enum/type/relation/constraint/entity/assert 开头",
                    );
                    self.bump();
                    self.skip_to_decl();
                }
            }
        }
        ast
    }

    /// 出错后跳到下一个顶层声明关键字（括号深度归零后再停）。
    fn skip_to_decl(&mut self) {
        let mut depth = 0i32;
        loop {
            match self.peek() {
                TokenKind::Eof => return,
                TokenKind::LBrace => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::RBrace => {
                    depth -= 1;
                    self.bump();
                    if depth <= 0 {
                        return;
                    }
                }
                TokenKind::KwNamespace
                | TokenKind::KwImport
                | TokenKind::KwEnum
                | TokenKind::KwType
                | TokenKind::KwRelation
                | TokenKind::KwConstraint
                | TokenKind::KwEntity
                | TokenKind::KwAssert
                    if depth <= 0 =>
                {
                    return;
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn annotations(&mut self) -> Vec<Annotation> {
        let mut out = Vec::new();
        while self.at("@") {
            let start = self.bump().span;
            let Some((name, _)) = self.ident("注解名") else {
                break;
            };
            let mut args = Vec::new();
            if self.eat("(") {
                if !self.at(")") {
                    loop {
                        match self.value() {
                            Some(v) => args.push(v),
                            None => break,
                        }
                        if !self.eat(",") {
                            break;
                        }
                    }
                }
                if self.expect(")", "注解参数列表需要用 `)` 闭合").is_none() {
                    break;
                }
            }
            out.push(Annotation { name, args, span: start });
        }
        out
    }

    // ------------------------------------------------------------ 逐条声明

    fn namespace(&mut self) -> Option<NamespaceDecl> {
        let span = self.bump().span;
        let (name, _) = self.ident("namespace 名称")?;
        Some(NamespaceDecl { name, span })
    }

    fn import(&mut self) -> Option<ImportDecl> {
        let span = self.bump().span;
        let path = match self.peek().clone() {
            TokenKind::Str(s) => {
                self.bump();
                s
            }
            other => {
                let sp = self.span();
                self.error(
                    sp,
                    format!("import 需要一个字符串路径，实际是 {}", other.describe()),
                    "写作 import \"other.onto\" as ops",
                );
                return None;
            }
        };
        let alias = if self.eat("as") {
            self.ident("import 别名")?.0.into()
        } else {
            None
        };
        Some(ImportDecl { path, alias, span })
    }

    fn enum_decl(&mut self) -> Option<EnumDecl> {
        let span = self.bump().span;
        let (name, _) = self.ident("enum 名称")?;
        let body_open = self.expect("{", "枚举体写在 `{ ... }` 中")?;
        let mut members = Vec::new();
        while !self.at("}") && !self.at("<文件结束>") {
            let (m, _) = self.ident("枚举成员")?;
            members.push(m);
            if !self.eat(",") {
                break;
            }
        }
        self.expect_close(&body_open, "枚举体");
        let annotations = self.annotations();
        Some(EnumDecl { name, members, span, annotations })
    }

    fn type_decl(&mut self) -> Option<TypeDecl> {
        let span = self.bump().span;
        let (name, _) = self.ident("type 名称")?;
        let parent = if self.eat("extends") {
            Some(self.path("extends 的父类型")?)
        } else {
            None
        };
        let body_open = self.expect("{", "类型体写在 `{ ... }` 中")?;
        let mut members = Vec::new();
        while !self.at("}") && !self.at("<文件结束>") {
            match self.member() {
                Some(m) => members.push(m),
                None => {
                    self.bump();
                }
            }
        }
        self.expect_close(&body_open, "类型体");
        let annotations = self.annotations();
        Some(TypeDecl { name, parent, members, span, annotations })
    }

    fn member(&mut self) -> Option<MemberDecl> {
        let (name, span) = self.ident("字段名")?;
        self.expect(":", "字段写作 `name: type!`")?;
        let ty = self.type_expr()?;
        let required = if self.eat("!") {
            true
        } else if self.eat("?") {
            false
        } else {
            true
        };
        let annotations = self.annotations();
        Some(MemberDecl { name, ty, required, annotations, span })
    }

    fn type_expr(&mut self) -> Option<TypeExpr> {
        if self.eat("[") {
            let inner = self.type_expr()?;
            self.expect("]", "列表类型写作 `[T]` 或 `list<T>`")?;
            return Some(TypeExpr::List(Box::new(inner)));
        }
        let (name, _) = self.ident("类型名")?;
        if name == "list" && self.at("<") {
            self.bump();
            let inner = self.type_expr()?;
            self.expect(">", "列表类型写作 `list<T>`，需要 `>` 闭合")?;
            return Some(TypeExpr::List(Box::new(inner)));
        }
        Some(match Prim::parse(&name) {
            Some(p) => TypeExpr::Prim(p),
            None => TypeExpr::Named(name),
        })
    }

    fn card(&mut self) -> Option<Card> {
        let min_tok = self.bump();
        let min = match &min_tok.kind {
            TokenKind::Int(raw) => match raw.parse::<u32>() {
                Ok(v) => v,
                Err(_) => {
                    self.error(
                        min_tok.span.clone(),
                        format!("基数下界 `{raw}` 不是非负整数"),
                        "基数写作 `1..1`、`0..*`",
                    );
                    return None;
                }
            },
            other => {
                let msg = format!("基数下界需要整数，实际是 {}", other.describe());
                self.error(min_tok.span.clone(), msg, "基数写作 `1..1`、`0..*`");
                return None;
            }
        };
        self.expect("..", "基数写作 `1..1`、`0..*`")?;
        let max = if self.at("*") {
            self.bump();
            None
        } else {
            let tok = self.bump();
            match &tok.kind {
                TokenKind::Int(raw) => match raw.parse::<u32>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        self.error(
                            tok.span.clone(),
                            format!("基数上界 `{raw}` 不是非负整数"),
                            "基数写作 `1..1`、`0..*`",
                        );
                        return None;
                    }
                },
                other => {
                    let msg = format!("基数上界需要整数或 `*`，实际是 {}", other.describe());
                    self.error(tok.span.clone(), msg, "基数写作 `1..1`、`0..*`");
                    return None;
                }
            }
        };
        if let Some(max) = max {
            if max < min {
                self.error(
                    min_tok.span.clone(),
                    format!("基数上界 {max} 小于下界 {min}"),
                    "写成 `min..max`，且 max 不小于 min",
                );
            }
        }
        Some(Card { min, max })
    }

    fn relation(&mut self) -> Option<RelationDecl> {
        let span = self.bump().span;
        let (name, _) = self.ident("relation 名称")?;
        self.expect(":", "关系写作 `relation name: A -> B { src: 1..1, dst: 0..* }`")?;
        let from = self.path("关系起点类型")?;
        self.expect("->", "关系两端用 `->` 连接")?;
        let to = self.path("关系终点类型")?;
        let body_open = self.expect("{", "关系体写在 `{ src: ..., dst: ... }` 中")?;
        let mut src = None;
        let mut dst = None;
        while !self.at("}") && !self.at("<文件结束>") {
            let tag = self.peek().tag();
            match tag {
                "src" => {
                    self.bump();
                    self.expect(":", "写作 `src: 1..1`")?;
                    src = self.card();
                }
                "dst" => {
                    self.bump();
                    self.expect(":", "写作 `dst: 0..*`")?;
                    dst = self.card();
                }
                other => {
                    let sp = self.span();
                    self.error(
                        sp,
                        format!("关系体只允许 `src` 与 `dst`，实际是 `{other}`"),
                        "写作 `{ src: 1..1, dst: 0..* }`",
                    );
                    self.bump();
                }
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect_close(&body_open, "关系体");
        let missing = |this: &mut Self, what: &str| {
            let sp = this.span();
            this.error(
                sp,
                format!("关系 `{name}` 缺少 `{what}` 基数"),
                "两端基数都必须写明，例如 `{ src: 1..1, dst: 0..* }`",
            );
        };
        let src = match src {
            Some(c) => c,
            None => {
                missing(self, "src");
                Card { min: 0, max: None }
            }
        };
        let dst = match dst {
            Some(c) => c,
            None => {
                missing(self, "dst");
                Card { min: 0, max: None }
            }
        };
        let annotations = self.annotations();
        Some(RelationDecl { name, from, to, src, dst, span, annotations })
    }

    fn constraint(&mut self) -> Option<ConstraintDecl> {
        let span = self.bump().span;
        let (name, _) = self.ident("constraint 名称")?;
        self.expect("on", "约束写作 `constraint name on Type { predicate }`")?;
        let target = self.path("约束目标类型")?;
        let body_open = self.expect("{", "约束体用 `{ ... }` 包住一个谓词")?;
        let predicate = self.predicate()?;
        self.expect_close(&body_open, "约束体");
        let annotations = self.annotations();
        Some(ConstraintDecl { name, target, predicate, span, annotations })
    }

    fn predicate(&mut self) -> Option<Predicate> {
        let span = self.span();
        let (name, _) = self.ident("约束谓词")?;
        Some(match name.as_str() {
            "require" => Predicate::Require(self.path("require 的字段名")?),
            "unique" => Predicate::Unique(self.path("unique 的字段名")?),
            "range" => {
                let field = self.path("range 的字段名")?;
                let min = self.value()?;
                let max = self.value()?;
                Predicate::Range { field, min, max }
            }
            "enum" => {
                let field = self.path("enum 的字段名")?;
                let set_open = self.expect("{", "写作 `enum kind { A, B }`")?;
                let mut values = Vec::new();
                while !self.at("}") && !self.at("<文件结束>") {
                    values.push(self.ident("枚举值")?.0);
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect_close(&set_open, "枚举值集合");
                Predicate::Enum { field, values }
            }
            "regex" => {
                let field = self.path("regex 的字段名")?;
                let pattern = match self.peek().clone() {
                    TokenKind::Str(s) => {
                        self.bump();
                        s
                    }
                    other => {
                        let sp = self.span();
                        self.error(
                            sp,
                            format!("regex 需要字符串模式，实际是 {}", other.describe()),
                            "写作 `regex code \"^[A-Z]{2}-[0-9]{3}$\"`",
                        );
                        return None;
                    }
                };
                Predicate::Regex { field, pattern }
            }
            "acyclic" => Predicate::Acyclic(self.path("acyclic 的关系名")?),
            "disjoint" => {
                let a = self.path("disjoint 的左侧类型")?;
                let b = self.path("disjoint 的右侧类型")?;
                Predicate::Disjoint(a, b)
            }
            "cardinality" => {
                let relation = self.path("cardinality 的关系名")?;
                let src = self.card()?;
                let dst = self.card()?;
                Predicate::Cardinality { relation, src, dst }
            }
            "no_overlap" => Predicate::NoOverlap(self.path("no_overlap 的字段名")?),
            other => {
                self.error(
                    span,
                    format!("未知约束谓词 `{other}`"),
                    "可用谓词：require/unique/range/enum/regex/acyclic/disjoint/cardinality/no_overlap",
                );
                return None;
            }
        })
    }

    fn entity(&mut self) -> Option<EntityDecl> {
        let span = self.bump().span;
        let (name, _) = self.ident("entity 名称")?;
        self.expect(":", "实体写作 `entity ID: Type { key = value }`")?;
        let type_name = self.path("实体类型名")?;
        let body_open = self.expect("{", "实体体用 `{ ... }` 包住属性赋值")?;
        let mut assignments = Vec::new();
        while !self.at("}") && !self.at("<文件结束>") {
            let (field, fspan) = match self.ident("属性名") {
                Some(v) => v,
                None => {
                    self.bump();
                    continue;
                }
            };
            if self.expect("=", "属性赋值写作 `name = value`").is_none() {
                self.bump();
                continue;
            }
            let Some(value) = self.value() else {
                self.bump();
                continue;
            };
            assignments.push(Assignment { name: field, value, span: fspan });
        }
        self.expect_close(&body_open, "实体体");
        let annotations = self.annotations();
        Some(EntityDecl { name, type_name, assignments, span, annotations })
    }

    fn assert(&mut self) -> Option<AssertDecl> {
        let span = self.bump().span;
        let (name, _) = self.ident("断言名称")?;
        self.expect(":", "断言写作 `assert ID: Type.field = value`")?;
        let target = self.path("断言的主体类型")?;
        let (type_name, property) = match target.rsplit_once('.') {
            Some((t, p)) => (t.to_string(), p.to_string()),
            None => {
                let sp = self.span();
                self.error(
                    sp,
                    format!("断言目标 `{target}` 缺少 `.属性` 部分"),
                    "写作 `assert A1: Station.code = \"ST-001\"`",
                );
                return None;
            }
        };
        self.expect("=", "断言写作 `assert ID: Type.field = value`")?;
        let value = self.value()?;
        let annotations = self.annotations();
        Some(AssertDecl { name, type_name, property, value, span, annotations })
    }

    fn value(&mut self) -> Option<Value> {
        match self.peek().clone() {
            TokenKind::Str(s) => {
                self.bump();
                Some(Value::Str(s))
            }
            TokenKind::Int(raw) => {
                self.bump();
                Some(Value::Int(raw))
            }
            TokenKind::Decimal(raw) => {
                self.bump();
                Some(Value::Decimal(raw))
            }
            TokenKind::Ident(name) if name == "true" || name == "false" => {
                self.bump();
                Some(Value::Bool(name == "true"))
            }
            TokenKind::Ident(_) => Some(Value::Ref(self.path("引用名")?)),
            TokenKind::LBracket => {
                self.bump();
                let mut items = Vec::new();
                if !self.at("]") {
                    loop {
                        match self.value() {
                            Some(v) => items.push(v),
                            None => break,
                        }
                        if !self.eat(",") {
                            break;
                        }
                    }
                }
                self.expect("]", "列表值需要 `]` 闭合")?;
                Some(Value::List(items))
            }
            other => {
                let sp = self.span();
                self.error(
                    sp,
                    format!("需要一个值，实际是 {}", other.describe()),
                    "值可以是字符串、数字、true/false、引用名或 `[...]` 列表",
                );
                None
            }
        }
    }
}
