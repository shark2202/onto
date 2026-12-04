//! 词法分析（02 §4.2、03 §6.1）。
//!
//! 产出带 1 基 [`SourceSpan`] 的 token 流。词法错误（意外字符、未终止字符串/注释）
//! 记为 `ONTO-PARSE-001` 并跳过该字符继续，尽可能一次报齐。

use onto_core::api::{codes, Diagnostic, SourceSpan};

/// token 种类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenKind {
    // 关键字（03 §6.1）
    KwNamespace,
    KwImport,
    KwAs,
    KwEnum,
    KwType,
    KwExtends,
    KwRelation,
    KwSrc,
    KwDst,
    KwConstraint,
    KwOn,
    KwEntity,
    KwAssert,
    // 字面量与名字
    /// 普通标识符；命名空间限定名由 parser 用 `Dot` 拼接（`pv.Device`）。
    Ident(String),
    Str(String),
    /// 整数原始文本（保留符号与位数，避免浮点参与比较）。
    Int(String),
    /// 小数原始文本（十进制定点，02 §3.3）。
    Decimal(String),
    // 结构符号
    At,
    Colon,
    Comma,
    Arrow,
    DotDot,
    Dot,
    Star,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Lt,
    Gt,
    Bang,
    Question,
    Eq,
    Eof,
}

impl TokenKind {
    /// 用于错误消息的稳定判别符；同时供 parser 做无载荷比较。
    pub fn tag(&self) -> &'static str {
        match self {
            TokenKind::KwNamespace => "namespace",
            TokenKind::KwImport => "import",
            TokenKind::KwAs => "as",
            TokenKind::KwEnum => "enum",
            TokenKind::KwType => "type",
            TokenKind::KwExtends => "extends",
            TokenKind::KwRelation => "relation",
            TokenKind::KwSrc => "src",
            TokenKind::KwDst => "dst",
            TokenKind::KwConstraint => "constraint",
            TokenKind::KwOn => "on",
            TokenKind::KwEntity => "entity",
            TokenKind::KwAssert => "assert",
            TokenKind::Ident(_) => "ident",
            TokenKind::Str(_) => "string",
            TokenKind::Int(_) => "int",
            TokenKind::Decimal(_) => "decimal",
            TokenKind::At => "@",
            TokenKind::Colon => ":",
            TokenKind::Comma => ",",
            TokenKind::Arrow => "->",
            TokenKind::DotDot => "..",
            TokenKind::Dot => ".",
            TokenKind::Star => "*",
            TokenKind::LParen => "(",
            TokenKind::RParen => ")",
            TokenKind::LBrace => "{",
            TokenKind::RBrace => "}",
            TokenKind::LBracket => "[",
            TokenKind::RBracket => "]",
            TokenKind::Lt => "<",
            TokenKind::Gt => ">",
            TokenKind::Bang => "!",
            TokenKind::Question => "?",
            TokenKind::Eq => "=",
            TokenKind::Eof => "<文件结束>",
        }
    }

    /// 面向人的描述（错误消息用）。
    pub fn describe(&self) -> String {
        match self {
            TokenKind::Ident(s) => format!("标识符 `{s}`"),
            TokenKind::Str(s) => format!("字符串 \"{s}\""),
            TokenKind::Int(s) => format!("整数 `{s}`"),
            TokenKind::Decimal(s) => format!("小数 `{s}`"),
            TokenKind::Eof => "文件结束".to_string(),
            other => format!("`{}`", other.tag()),
        }
    }
}

/// 一个 token 及其源位置。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: SourceSpan,
}

/// 词法入口。返回 token 流（末位必为 [`TokenKind::Eof`]）与词法诊断。
pub fn lex(src: &str, file: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    let mut s = Scanner {
        chars: src.chars().collect(),
        i: 0,
        line: 1,
        col: 1,
        file,
        tokens: Vec::new(),
        diagnostics: Vec::new(),
    };
    s.run();
    (s.tokens, s.diagnostics)
}

struct Scanner<'a> {
    chars: Vec<char>,
    i: usize,
    line: u32,
    col: u32,
    file: &'a str,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl<'a> Scanner<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.i + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.i).copied()?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn here(&self) -> SourceSpan {
        SourceSpan::new(self.file, self.line, self.col)
    }

    fn error(&mut self, span: SourceSpan, message: impl Into<String>, hint: &str) {
        self.diagnostics.push(
            Diagnostic::error(codes::PARSE_001, message)
                .with_span(span)
                .with_hint(hint),
        );
    }

    fn push(&mut self, kind: TokenKind, start: SourceSpan) {
        let len = match (&kind, start.line == self.line) {
            (TokenKind::Eof, _) => 0,
            (_, true) => self.col.saturating_sub(start.col),
            // 跨行 token（多行字符串/注释外的字符串不可能，但保持安全）
            (_, false) => 0,
        };
        let span = if len == 0 {
            start
        } else {
            start.with_len(len)
        };
        self.tokens.push(Token { kind, span });
    }

    fn run(&mut self) {
        loop {
            self.skip_trivia();
            let start = self.here();
            let Some(c) = self.peek() else {
                self.tokens.push(Token {
                    kind: TokenKind::Eof,
                    span: start,
                });
                return;
            };
            if is_ident_start(c) {
                let text = self.scan_ident();
                let kind = keyword(&text).unwrap_or(TokenKind::Ident(text));
                self.push(kind, start);
            } else if c.is_ascii_digit() {
                self.scan_number(start, false);
            } else if c == '-' && self.peek_at(1).map(|n| n.is_ascii_digit()) == Some(true) {
                self.bump();
                self.scan_number(start, true);
            } else if c == '"' {
                self.scan_string(start);
            } else {
                self.scan_symbol(start, c);
            }
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('/') if self.peek_at(1) == Some('/') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some('#') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some('/') if self.peek_at(1) == Some('*') => {
                    let start = self.here();
                    self.bump();
                    self.bump();
                    let mut closed = false;
                    while let Some(c) = self.bump() {
                        if c == '*' && self.peek() == Some('/') {
                            self.bump();
                            closed = true;
                            break;
                        }
                    }
                    if !closed {
                        self.error(start, "块注释未闭合", "补上 `*/`");
                    }
                }
                _ => return,
            }
        }
    }

    fn scan_ident(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                out.push(c);
                self.bump();
            } else {
                break;
            }
        }
        out
    }

    /// 数字：`-`? digits ( `.` digits )? ( [eE] [+-]? digits )?
    fn scan_number(&mut self, start: SourceSpan, negative: bool) {
        let mut raw = String::new();
        if negative {
            raw.push('-');
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                raw.push(c);
                self.bump();
            } else {
                break;
            }
        }
        let mut decimal = false;
        if self.peek() == Some('.')
            && self.peek_at(1) != Some('.')
            && self.peek_at(1).map(|c| c.is_ascii_digit()) == Some(true)
        {
            decimal = true;
            raw.push('.');
            self.bump();
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    raw.push(c);
                    self.bump();
                } else {
                    break;
                }
            }
        }
        if matches!(self.peek(), Some('e') | Some('E')) {
            let next = self.peek_at(1);
            let digit_next = next.map(|c| c.is_ascii_digit()) == Some(true);
            let signed_digit_next = matches!(next, Some('+') | Some('-'))
                && self.peek_at(2).map(|c| c.is_ascii_digit()) == Some(true);
            if digit_next || signed_digit_next {
                decimal = true;
                raw.push('e');
                self.bump();
                if let Some(sign @ ('+' | '-')) = self.peek() {
                    raw.push(sign);
                    self.bump();
                }
                while let Some(c) = self.peek() {
                    if c.is_ascii_digit() {
                        raw.push(c);
                        self.bump();
                    } else {
                        break;
                    }
                }
            }
        }
        let kind = if decimal {
            TokenKind::Decimal(raw)
        } else {
            TokenKind::Int(raw)
        };
        self.push(kind, start);
    }

    fn scan_string(&mut self, start: SourceSpan) {
        self.bump(); // 开引号
        let mut out = String::new();
        loop {
            match self.bump() {
                None => {
                    self.error(start.clone(), "字符串未闭合", "补上结尾的 `\"`");
                    break;
                }
                Some('"') => break,
                Some('\\') => match self.bump() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push(other);
                    }
                    None => {
                        self.error(start.clone(), "字符串未闭合", "补上结尾的 `\"`");
                        break;
                    }
                },
                Some('\n') => {
                    self.error(
                        self.here(),
                        "字符串中出现未转义的换行",
                        "用 `\\n` 表示换行，或闭合字符串",
                    );
                    out.push('\n');
                }
                Some(c) => out.push(c),
            }
        }
        self.push(TokenKind::Str(out), start);
    }

    fn scan_symbol(&mut self, start: SourceSpan, c: char) {
        let two: Option<(char, char)> = Some((c, self.peek_at(1).unwrap_or('\0')));
        let kind = match two {
            Some(('-', '>')) => {
                self.bump();
                self.bump();
                TokenKind::Arrow
            }
            Some(('.', '.')) => {
                self.bump();
                self.bump();
                TokenKind::DotDot
            }
            _ => {
                let single = match c {
                    '@' => Some(TokenKind::At),
                    ':' => Some(TokenKind::Colon),
                    ',' => Some(TokenKind::Comma),
                    '.' => Some(TokenKind::Dot),
                    '*' => Some(TokenKind::Star),
                    '(' => Some(TokenKind::LParen),
                    ')' => Some(TokenKind::RParen),
                    '{' => Some(TokenKind::LBrace),
                    '}' => Some(TokenKind::RBrace),
                    '[' => Some(TokenKind::LBracket),
                    ']' => Some(TokenKind::RBracket),
                    '<' => Some(TokenKind::Lt),
                    '>' => Some(TokenKind::Gt),
                    '!' => Some(TokenKind::Bang),
                    '?' => Some(TokenKind::Question),
                    '=' => Some(TokenKind::Eq),
                    _ => None,
                };
                match single {
                    Some(k) => {
                        self.bump();
                        k
                    }
                    None => {
                        self.bump();
                        self.error(
                            start,
                            format!("意外字符 `{c}`"),
                            "该字符不属于 onto 语法；检查是否用了中文标点",
                        );
                        return;
                    }
                }
            }
        };
        self.push(kind, start);
    }
}

fn keyword(text: &str) -> Option<TokenKind> {
    Some(match text {
        "namespace" => TokenKind::KwNamespace,
        "import" => TokenKind::KwImport,
        "as" => TokenKind::KwAs,
        "enum" => TokenKind::KwEnum,
        "type" => TokenKind::KwType,
        "extends" => TokenKind::KwExtends,
        "relation" => TokenKind::KwRelation,
        "src" => TokenKind::KwSrc,
        "dst" => TokenKind::KwDst,
        "constraint" => TokenKind::KwConstraint,
        "on" => TokenKind::KwOn,
        "entity" => TokenKind::KwEntity,
        "assert" => TokenKind::KwAssert,
        _ => return None,
    })
}
