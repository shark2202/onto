//! 名称解析（02 §4.4）：把 AST 里的名字变成可查的符号表，并报未解析引用。
//!
//! 处理三件事：
//! 1. **命名空间前缀**：`namespace pv` 声明后，`pv.Device` 与裸名 `Device` 等价。
//! 2. **别名**：`import "base.onto" as base` 后，`base.Device` 视为外部可达
//!    （本 crate 不读文件，外部符号不做存在性断言，只校验前缀已声明）。
//! 3. **未解析引用** → `ONTO-REF-001`，带 subject + span + hint。

use serde::Serialize;

use onto_core::api::{Diagnostic, SourceSpan};

use crate::parser::{Ast, Predicate, TypeExpr};
use crate::REF_001;

/// 名字在文件内指向哪一类声明。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameKind {
    Type,
    Enum,
    Entity,
    Relation,
    Constraint,
}

/// 一次名字查找的结论。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// 指向本文件内的声明。
    Local(NameKind),
    /// 指向导入模型（`import ... as alias`），不做存在性断言。
    External,
    /// 本文件没有该名字。
    Unknown,
    /// 命名空间前缀既不是本文件命名空间也不是导入别名。
    UnknownPrefix(String),
}

/// 一个字段（属性）符号。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PropSymbol {
    pub name: String,
    pub ty: TypeExpr,
    pub required: bool,
    pub span: SourceSpan,
}

/// 一个类型符号。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TypeSymbol {
    pub name: String,
    pub parent: Option<String>,
    pub properties: Vec<PropSymbol>,
    pub span: SourceSpan,
}

/// 一个枚举符号。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnumSymbol {
    pub name: String,
    pub members: Vec<String>,
    pub span: SourceSpan,
}

/// 一个实体符号。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EntitySymbol {
    pub name: String,
    pub type_name: String,
    pub span: SourceSpan,
}

/// 一个关系符号。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RelationSymbol {
    pub name: String,
    pub from: String,
    pub to: String,
    pub span: SourceSpan,
}

/// 文件级符号表。全部用 `Vec` 保序，查找为线性扫描（模型规模小、确定性优先）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Symbols {
    /// `namespace` 声明出的默认命名空间（首个）。
    pub namespace: Option<String>,
    /// 本文件声明的全部命名空间前缀（含默认）。
    pub local_prefixes: Vec<String>,
    /// `import ... as alias` 的别名。
    pub import_aliases: Vec<String>,
    pub types: Vec<TypeSymbol>,
    pub enums: Vec<EnumSymbol>,
    pub entities: Vec<EntitySymbol>,
    pub relations: Vec<RelationSymbol>,
    pub constraints: Vec<String>,
}

impl Symbols {
    fn is_local_prefix(&self, prefix: &str) -> bool {
        self.local_prefixes.iter().any(|p| p == prefix)
    }

    fn is_import_alias(&self, prefix: &str) -> bool {
        self.import_aliases.iter().any(|p| p == prefix)
    }

    /// 去掉本文件的命名空间前缀（`pv.Device` → `Device`）；别名前缀不去。
    pub fn unqualify<'p>(&self, path: &'p str) -> &'p str {
        match path.split_once('.') {
            Some((prefix, rest)) if self.is_local_prefix(prefix) => self.unqualify(rest),
            _ => path,
        }
    }

    /// 查名字。
    pub fn lookup(&self, path: &str) -> Resolution {
        if let Some((prefix, rest)) = path.split_once('.') {
            if self.is_import_alias(prefix) {
                return Resolution::External;
            }
            if self.is_local_prefix(prefix) {
                return self.lookup_local(rest);
            }
            return Resolution::UnknownPrefix(prefix.to_string());
        }
        self.lookup_local(path)
    }

    fn lookup_local(&self, name: &str) -> Resolution {
        if let Some((prefix, rest)) = name.split_once('.') {
            if self.is_local_prefix(prefix) {
                return self.lookup_local(rest);
            }
            if self.is_import_alias(prefix) {
                return Resolution::External;
            }
        }
        if self.types.iter().any(|t| t.name == name) {
            return Resolution::Local(NameKind::Type);
        }
        if self.enums.iter().any(|e| e.name == name) {
            return Resolution::Local(NameKind::Enum);
        }
        if self.entities.iter().any(|e| e.name == name) {
            return Resolution::Local(NameKind::Entity);
        }
        if self.relations.iter().any(|r| r.name == name) {
            return Resolution::Local(NameKind::Relation);
        }
        if self.constraints.iter().any(|c| c == name) {
            return Resolution::Local(NameKind::Constraint);
        }
        Resolution::Unknown
    }

    pub fn find_type(&self, name: &str) -> Option<&TypeSymbol> {
        let bare = self.unqualify(name);
        self.types.iter().find(|t| t.name == bare)
    }

    pub fn find_enum(&self, name: &str) -> Option<&EnumSymbol> {
        let bare = self.unqualify(name);
        self.enums.iter().find(|e| e.name == bare)
    }

    pub fn find_entity(&self, name: &str) -> Option<&EntitySymbol> {
        let bare = self.unqualify(name);
        self.entities.iter().find(|e| e.name == bare)
    }

    pub fn find_relation(&self, name: &str) -> Option<&RelationSymbol> {
        let bare = self.unqualify(name);
        self.relations.iter().find(|r| r.name == bare)
    }

    /// 沿 `extends` 链查字段（最多 32 层，防环）。
    pub fn find_property(&self, type_name: &str, property: &str) -> Option<&PropSymbol> {
        let mut current = self.find_type(type_name)?;
        let mut guard = 0;
        loop {
            if let Some(p) = current.properties.iter().find(|p| p.name == property) {
                return Some(p);
            }
            let parent = current.parent.as_ref()?;
            guard += 1;
            if guard > 32 {
                return None;
            }
            current = self.find_type(parent)?;
        }
    }

    /// 从类型起（含自身）的全部字段，按声明顺序。
    pub fn properties_of(&self, type_name: &str) -> Vec<&PropSymbol> {
        let mut out: Vec<&PropSymbol> = Vec::new();
        let mut current = match self.find_type(type_name) {
            Some(t) => t,
            None => return out,
        };
        let mut guard = 0;
        loop {
            for p in &current.properties {
                if !out.iter().any(|q| q.name == p.name) {
                    out.push(p);
                }
            }
            let parent = match current.parent.as_ref() {
                Some(p) => p,
                None => break,
            };
            guard += 1;
            if guard > 32 {
                break;
            }
            current = match self.find_type(parent) {
                Some(t) => t,
                None => break,
            };
        }
        out
    }
}

/// 名称解析入口：建符号表 + 校验所有名字位置，返回 `(符号表, 诊断)`。
pub fn resolve(ast: &Ast) -> (Symbols, Vec<Diagnostic>) {
    let mut symbols = Symbols {
        namespace: ast.namespaces.first().map(|n| n.name.clone()),
        ..Symbols::default()
    };
    for ns in &ast.namespaces {
        if !symbols.local_prefixes.iter().any(|p| *p == ns.name) {
            symbols.local_prefixes.push(ns.name.clone());
        }
    }
    for import in &ast.imports {
        if let Some(alias) = &import.alias {
            if !symbols.import_aliases.iter().any(|a| *a == *alias) {
                symbols.import_aliases.push(alias.clone());
            }
        }
    }

    for e in &ast.enums {
        symbols.enums.push(EnumSymbol {
            name: e.name.clone(),
            members: e.members.clone(),
            span: e.span.clone(),
        });
    }
    for t in &ast.types {
        symbols.types.push(TypeSymbol {
            name: t.name.clone(),
            parent: t.parent.clone(),
            properties: t
                .members
                .iter()
                .map(|m| PropSymbol {
                    name: m.name.clone(),
                    ty: m.ty.clone(),
                    required: m.required,
                    span: m.span.clone(),
                })
                .collect(),
            span: t.span.clone(),
        });
    }
    for r in &ast.relations {
        symbols.relations.push(RelationSymbol {
            name: r.name.clone(),
            from: r.from.clone(),
            to: r.to.clone(),
            span: r.span.clone(),
        });
    }
    for ent in &ast.entities {
        symbols.entities.push(EntitySymbol {
            name: ent.name.clone(),
            type_name: ent.type_name.clone(),
            span: ent.span.clone(),
        });
    }
    for c in &ast.constraints {
        symbols.constraints.push(c.name.clone());
    }

    let mut diagnostics = Vec::new();

    // 1) 类型：父类型、字段类型
    for t in &ast.types {
        if let Some(parent) = &t.parent {
            check(&symbols, parent, &t.span, "父类型", &mut diagnostics);
        }
        for m in &t.members {
            if let TypeExpr::Named(name) = &m.ty {
                check(&symbols, name, &m.span, "字段类型", &mut diagnostics);
            }
        }
    }

    // 2) 关系：两端类型
    for r in &ast.relations {
        check(&symbols, &r.from, &r.span, "关系起点类型", &mut diagnostics);
        check(&symbols, &r.to, &r.span, "关系终点类型", &mut diagnostics);
    }

    // 3) 约束：目标类型 + 谓词里引用的关系/类型
    for c in &ast.constraints {
        check(&symbols, &c.target, &c.span, "约束目标类型", &mut diagnostics);
        match &c.predicate {
            Predicate::Acyclic(rel) => {
                check(&symbols, rel, &c.span, "acyclic 的关系", &mut diagnostics);
            }
            Predicate::Cardinality { relation, .. } => {
                check(&symbols, relation, &c.span, "cardinality 的关系", &mut diagnostics);
            }
            Predicate::Disjoint(a, b) => {
                check(&symbols, a, &c.span, "disjoint 的左侧类型", &mut diagnostics);
                check(&symbols, b, &c.span, "disjoint 的右侧类型", &mut diagnostics);
            }
            _ => {}
        }
    }

    // 4) 实体类型与断言主体类型
    for e in &ast.entities {
        check(&symbols, &e.type_name, &e.span, "实体类型", &mut diagnostics);
    }
    for a in &ast.assertions {
        check(&symbols, &a.type_name, &a.span, "断言主体类型", &mut diagnostics);
    }

    (symbols, diagnostics)
}

fn check(symbols: &Symbols, path: &str, span: &SourceSpan, what: &str, out: &mut Vec<Diagnostic>) {
    match symbols.lookup(path) {
        Resolution::Local(_) | Resolution::External => {}
        Resolution::Unknown => out.push(unknown(path, span, what)),
        Resolution::UnknownPrefix(prefix) => out.push(
            Diagnostic::error(
                REF_001,
                format!("{what} `{path}` 使用了未声明的命名空间前缀 `{prefix}`"),
            )
            .with_subject(path)
            .with_span(span.clone())
            .with_hint(
                "未解析的命名空间前缀或别名：先写 `namespace <前缀>`，或用 `import \"<文件>\" as <前缀>` 声明别名",
            ),
        ),
    }
}

fn unknown(path: &str, span: &SourceSpan, what: &str) -> Diagnostic {
    Diagnostic::error(REF_001, format!("{what} `{path}` 未声明"))
        .with_subject(path)
        .with_span(span.clone())
        .with_hint(
            "未解析的命名空间前缀或别名：检查拼写、大小写，或在同一文件/导入里先声明该名字",
        )
}
