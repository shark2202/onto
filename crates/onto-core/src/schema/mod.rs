//! schema —— 类型层：命名空间与类型/关系/属性/约束定义。
//!
//! 字段对齐 02-设计.md §3.1「结构对象」，值类型见 §3.3，约束谓词词汇见 §4.2。
//!
//! 确定性约定（R-02、§3.2）：所有容器用 `BTreeMap` / `Vec`，同输入同输出，
//! 不依赖 `HashMap` 迭代序；本模块不写时间戳、不用随机 ID。

use std::collections::BTreeMap;
use std::fmt;

use crate::api::Severity;

/// 命名空间与 IRI 前缀（02 §3.1 `Namespace`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Namespace {
    /// 命名空间标识。
    pub id: String,
    /// 模型中使用的短前缀（如 `pv`）。
    pub prefix: String,
    /// 导出 IRI 时使用的基础地址。
    pub iri_base: String,
}

impl Namespace {
    /// 构造一个命名空间。
    pub fn new(
        id: impl Into<String>,
        prefix: impl Into<String>,
        iri_base: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            prefix: prefix.into(),
            iri_base: iri_base.into(),
        }
    }
}

/// 类型种类（02 §3.1：实体、关系、事件、状态类型）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TypeKind {
    Entity,
    Relation,
    Event,
    State,
}

impl TypeKind {
    /// 文档中的小写取值。
    pub fn as_str(self) -> &'static str {
        match self {
            TypeKind::Entity => "entity",
            TypeKind::Relation => "relation",
            TypeKind::Event => "event",
            TypeKind::State => "state",
        }
    }

    /// 解析小写取值；未知取值返回 `None`。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "entity" => Some(TypeKind::Entity),
            "relation" => Some(TypeKind::Relation),
            "event" => Some(TypeKind::Event),
            "state" => Some(TypeKind::State),
            _ => None,
        }
    }
}

impl fmt::Display for TypeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 属性的数据类型（02 §3.3）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataType {
    String,
    Int,
    /// 十进制定点；不参与二进制浮点比较。
    Decimal,
    Bool,
    Date,
    DateTime,
    Duration,
    /// 枚举，值为枚举类型名。
    Enum(String),
    /// 引用，值为被引用类型名。
    Ref(String),
    /// `list<T>`。
    List(Box<DataType>),
    Json,
}

impl DataType {
    /// 文档中的类型写法；`Enum`/`Ref` 返回其绑定的类型名。
    pub fn as_str(&self) -> &str {
        match self {
            DataType::String => "string",
            DataType::Int => "int",
            DataType::Decimal => "decimal",
            DataType::Bool => "bool",
            DataType::Date => "date",
            DataType::DateTime => "datetime",
            DataType::Duration => "duration",
            DataType::Enum(name) | DataType::Ref(name) => name,
            DataType::List(_) => "list",
            DataType::Json => "json",
        }
    }
}

impl fmt::Display for DataType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataType::List(inner) => write!(f, "[{inner}]"),
            other => f.write_str(other.as_str()),
        }
    }
}

/// 区间约束的边界（02 §3.1 `PropertyDef.range`）；以文本承载，
/// 避免用二进制浮点表示十进制。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueRange {
    pub min: Option<String>,
    pub max: Option<String>,
}

impl ValueRange {
    /// 构造一个区间；任一端可为开区间。
    pub fn new(min: Option<String>, max: Option<String>) -> Self {
        Self { min, max }
    }
}

/// 类型定义（02 §3.1 `TypeDef`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeDef {
    /// 限定名，如 `pv:Device`。
    pub id: String,
    /// 命名空间内的短名，如 `Device`。
    pub name: String,
    pub kind: TypeKind,
    pub label: Option<String>,
    pub description: Option<String>,
    /// 父类型限定名；无继承为 `None`。
    pub parent: Option<String>,
    /// 是否抽象类型（不可实例化）。
    pub is_abstract: bool,
}

impl TypeDef {
    /// 构造一个具体类型。
    pub fn new(id: impl Into<String>, name: impl Into<String>, kind: TypeKind) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            label: None,
            description: None,
            parent: None,
            is_abstract: false,
        }
    }
}

/// 属性定义（02 §3.1 `PropertyDef`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyDef {
    /// 限定名，如 `pv:Device.sn`。
    pub id: String,
    /// 所属类型的限定名。
    pub owner_type: String,
    pub name: String,
    pub datatype: DataType,
    pub required: bool,
    pub unique: bool,
    /// `enum` 取值域；空表示未限定。
    pub enum_values: Vec<String>,
    /// 数值/序数区间；`None` 表示未限定。
    pub range: Option<ValueRange>,
    /// 单位，如 `kW`。
    pub unit: Option<String>,
}

impl PropertyDef {
    /// 构造一个可选属性。
    pub fn new(
        id: impl Into<String>,
        owner_type: impl Into<String>,
        name: impl Into<String>,
        datatype: DataType,
    ) -> Self {
        Self {
            id: id.into(),
            owner_type: owner_type.into(),
            name: name.into(),
            datatype,
            required: false,
            unique: false,
            enum_values: Vec::new(),
            range: None,
            unit: None,
        }
    }
}

/// 关系两端的基数，形如 `1..1`、`0..*`（02 §4.2 `card`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cardinality {
    pub min: u32,
    /// `None` 表示上界为 `*`。
    pub max: Option<u32>,
}

impl Cardinality {
    /// 构造一个基数。
    pub fn new(min: u32, max: Option<u32>) -> Self {
        Self { min, max }
    }

    /// 解析 `min..max` / `min..*`；格式非法或 `min > max` 返回 `None`。
    pub fn parse(s: &str) -> Option<Self> {
        let (lo, hi) = s.split_once("..")?;
        let min: u32 = lo.trim().parse().ok()?;
        let max = match hi.trim() {
            "*" => None,
            other => Some(other.parse::<u32>().ok()?),
        };
        if let Some(max) = max {
            if min > max {
                return None;
            }
        }
        Some(Self { min, max })
    }
}

impl fmt::Display for Cardinality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.max {
            Some(max) => write!(f, "{}..{}", self.min, max),
            None => write!(f, "{}..*", self.min),
        }
    }
}

/// 关系定义（02 §3.1 `RelationDef`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationDef {
    /// 限定名，如 `pv:located_at`。
    pub id: String,
    pub name: String,
    /// 源端类型限定名。
    pub from_type: String,
    /// 目标端类型限定名。
    pub to_type: String,
    pub src_card: Cardinality,
    pub dst_card: Cardinality,
    /// 是否声明为无环。
    pub acyclic: bool,
    /// 逆关系名。
    pub inverse: Option<String>,
}

impl RelationDef {
    /// 构造一个关系签名。
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        from_type: impl Into<String>,
        to_type: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            from_type: from_type.into(),
            to_type: to_type.into(),
            src_card: Cardinality::new(0, None),
            dst_card: Cardinality::new(0, None),
            acyclic: false,
            inverse: None,
        }
    }
}

/// 约束谓词词汇（02 §4.2：固定词汇，不允许用户自定义表达式）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConstraintKind {
    Require,
    Unique,
    Range,
    Enum,
    Regex,
    Acyclic,
    Disjoint,
    Cardinality,
    NoOverlap,
}

impl ConstraintKind {
    /// 文档中的谓词名。
    pub fn as_str(self) -> &'static str {
        match self {
            ConstraintKind::Require => "require",
            ConstraintKind::Unique => "unique",
            ConstraintKind::Range => "range",
            ConstraintKind::Enum => "enum",
            ConstraintKind::Regex => "regex",
            ConstraintKind::Acyclic => "acyclic",
            ConstraintKind::Disjoint => "disjoint",
            ConstraintKind::Cardinality => "cardinality",
            ConstraintKind::NoOverlap => "no_overlap",
        }
    }

    /// 解析谓词名；未知谓词返回 `None`。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "require" => Some(ConstraintKind::Require),
            "unique" => Some(ConstraintKind::Unique),
            "range" => Some(ConstraintKind::Range),
            "enum" => Some(ConstraintKind::Enum),
            "regex" => Some(ConstraintKind::Regex),
            "acyclic" => Some(ConstraintKind::Acyclic),
            "disjoint" => Some(ConstraintKind::Disjoint),
            "cardinality" => Some(ConstraintKind::Cardinality),
            "no_overlap" => Some(ConstraintKind::NoOverlap),
            _ => None,
        }
    }
}

impl fmt::Display for ConstraintKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 约束定义（02 §3.1 `ConstraintDef`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstraintDef {
    /// 限定名，如 `pv:unique_sn`。
    pub id: String,
    pub kind: ConstraintKind,
    /// 约束作用的目标（类型名或关系名）。
    pub target: String,
    /// 谓词参数，按声明顺序保存。
    pub params: Vec<String>,
    pub severity: Severity,
    pub message: String,
}

impl ConstraintDef {
    /// 构造一条 error 级约束。
    pub fn new(
        id: impl Into<String>,
        kind: ConstraintKind,
        target: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            target: target.into(),
            params: Vec::new(),
            severity: Severity::Error,
            message: String::new(),
        }
    }
}

/// 模型的结构声明集合：命名空间 + 类型 + 关系 + 约束。
///
/// 所有索引均为 `BTreeMap`/`Vec`，遍历顺序即字典序，保证确定性。
#[derive(Clone, Debug, PartialEq)]
pub struct Schema {
    /// 未写命名空间前缀时的默认命名空间（02 §3.2 规则 1）。
    default_namespace: String,
    namespaces: BTreeMap<String, Namespace>,
    types: BTreeMap<String, TypeDef>,
    relations: BTreeMap<String, RelationDef>,
    constraints: Vec<ConstraintDef>,
}

impl Schema {
    /// 用默认命名空间构造空 schema。
    pub fn new(default_namespace: impl Into<String>) -> Self {
        Self {
            default_namespace: default_namespace.into(),
            namespaces: BTreeMap::new(),
            types: BTreeMap::new(),
            relations: BTreeMap::new(),
            constraints: Vec::new(),
        }
    }

    /// 默认命名空间。
    pub fn default_namespace(&self) -> &str {
        &self.default_namespace
    }

    /// 注册命名空间（按前缀索引）。
    pub fn add_namespace(&mut self, namespace: Namespace) {
        self.namespaces
            .insert(namespace.prefix.clone(), namespace);
    }

    /// 按前缀查命名空间。
    pub fn namespace(&self, prefix: &str) -> Option<&Namespace> {
        self.namespaces.get(prefix)
    }

    /// 命名空间按前缀字典序。
    pub fn namespaces(&self) -> impl Iterator<Item = &Namespace> {
        self.namespaces.values()
    }

    /// 注册类型；同 id 重复注册是错误，由调用方判重。
    pub fn add_type(&mut self, def: TypeDef) {
        self.types.insert(def.id.clone(), def);
    }

    /// 注册关系。
    pub fn add_relation(&mut self, def: RelationDef) {
        self.relations.insert(def.id.clone(), def);
    }

    /// 注册约束。
    pub fn add_constraint(&mut self, def: ConstraintDef) {
        self.constraints.push(def);
    }

    /// 把短名补成限定名：已含 `:` 的原样返回，否则套默认命名空间。
    pub fn qualify(&self, name: &str) -> String {
        if name.contains(':') {
            name.to_owned()
        } else {
            format!("{}:{}", self.default_namespace, name)
        }
    }

    /// 解析类型名（短名按默认命名空间解析）。
    pub fn resolve_type(&self, name: &str) -> Option<&TypeDef> {
        self.types.get(&self.qualify(name))
    }

    /// 解析关系名（短名按默认命名空间解析）。
    pub fn resolve_relation(&self, name: &str) -> Option<&RelationDef> {
        self.relations.get(&self.qualify(name))
    }

    /// 类型按限定名字典序。
    pub fn types(&self) -> impl Iterator<Item = &TypeDef> {
        self.types.values()
    }

    /// 关系按限定名字典序。
    pub fn relations(&self) -> impl Iterator<Item = &RelationDef> {
        self.relations.values()
    }

    /// 约束按声明顺序。
    pub fn constraints(&self) -> &[ConstraintDef] {
        &self.constraints
    }
}
