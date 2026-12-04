//! schema —— 类型层：命名空间与类型/关系/属性/约束定义。
//!
//! 字段对齐 02-设计.md §3.1「结构对象」，值类型见 §3.3，约束谓词词汇见 §4.2。
//!
//! 确定性约定（R-02、§3.2）：所有容器用 `BTreeMap` / `Vec`，同输入同输出，
//! 不依赖 `HashMap` 迭代序；本模块不写时间戳、不用随机 ID。

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{json, Value};

use crate::api::{OntoError, Severity, SourceSpan};

// ---------------------------------------------------------------------------
// 规范字节（02 §6.1）用的小工具：把「字节里读 JSON」这一步的错误统一收敛成
// `ONTO-STORE-001`（不新增诊断码，R2）。
// ---------------------------------------------------------------------------

/// 字节形态不合法（`ONTO-STORE-001`）。
///
/// 快照是派生结果，坏字节的唯一正确处置是「拒绝 + 提示从源重建」，与
/// [`store::snapshot::SnapshotModel::from_bytes`](crate::store::snapshot) 同一口径。
pub(crate) fn bad_bytes(message: impl Into<String>) -> OntoError {
    OntoError::store(message)
        .with_hint("快照是派生结果，请从源重建：onto eval <file>.onto（02 §6.1）")
}

/// 必填字符串字段。
pub(crate) fn json_str<'a>(obj: &'a Value, key: &str) -> Result<&'a str, OntoError> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| bad_bytes(format!("缺少字符串字段 `{key}`")))
}

/// 可选字符串字段；缺省/`null` 均为 `None`，类型不对则报错（不静默当缺省）。
pub(crate) fn json_opt_str(obj: &Value, key: &str) -> Result<Option<String>, OntoError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(bad_bytes(format!("字段 `{key}` 必须是字符串"))),
    }
}

/// 可选布尔字段；缺省视为 `false`。
pub(crate) fn json_bool(obj: &Value, key: &str) -> Result<bool, OntoError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(bad_bytes(format!("字段 `{key}` 必须是布尔值"))),
    }
}

/// 可选字符串数组；缺省视为空数组。
pub(crate) fn json_str_array(obj: &Value, key: &str) -> Result<Vec<String>, OntoError> {
    let items = json_array(obj, key)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let s = item
            .as_str()
            .ok_or_else(|| bad_bytes(format!("字段 `{key}` 的元素必须是字符串")))?;
        out.push(s.to_owned());
    }
    Ok(out)
}

/// 可选数组字段；缺省/`null` 视为空数组。
pub(crate) fn json_array<'a>(obj: &'a Value, key: &str) -> Result<&'a [Value], OntoError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(bad_bytes(format!("字段 `{key}` 必须是数组"))),
    }
}

/// 可选对象字段；缺省/`null` 视为空对象。
pub(crate) fn json_object<'a>(
    obj: &'a Value,
    key: &str,
) -> Result<&'a serde_json::Map<String, Value>, OntoError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(empty_object()),
        Some(Value::Object(map)) => Ok(map),
        Some(_) => Err(bad_bytes(format!("字段 `{key}` 必须是对象"))),
    }
}

fn empty_object() -> &'static serde_json::Map<String, Value> {
    static EMPTY: std::sync::OnceLock<serde_json::Map<String, Value>> = std::sync::OnceLock::new();
    EMPTY.get_or_init(serde_json::Map::new)
}

/// 可选源位置：`null`/缺省 → `None`；对象 → [`SourceSpan`]（其反序列化校验 file/line/column）。
pub(crate) fn json_opt_span(obj: &Value, key: &str) -> Result<Option<SourceSpan>, OntoError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value @ Value::Object(_)) => serde_json::from_value(value.clone())
            .map(Some)
            .map_err(|e| bad_bytes(format!("字段 `{key}` 不是合法 span: {e}"))),
        Some(_) => Err(bad_bytes(format!("字段 `{key}` 必须是 span 对象或 null"))),
    }
}

/// 源位置 → JSON；`None` → `null`。
pub(crate) fn span_json(span: &Option<SourceSpan>) -> Value {
    match span {
        Some(span) => serde_json::to_value(span).unwrap_or(Value::Null),
        None => Value::Null,
    }
}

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
    /// 规范字节（02 §6.1）形态。
    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "prefix": self.prefix, "iri_base": self.iri_base })
    }

    /// 从规范字节形态重建。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        Ok(Self::new(
            json_str(value, "id")?,
            json_str(value, "prefix")?,
            json_str(value, "iri_base")?,
        ))
    }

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

impl DataType {
    /// 规范字节（02 §6.1）形态：标量是字符串，带类型名的三种用单键对象，
    /// 否则 `enum`/`ref` 的绑定名与 `list` 的内层类型会在字节里整体丢失（静默有损，R3）。
    ///
    /// ```text
    /// "string" | "int" | "decimal" | "bool" | "date" | "datetime" | "duration" | "json"
    /// {"enum":"pv:DeviceKind"} | {"ref":"pv:Station"} | {"list":{...递归...}}
    /// ```
    pub fn to_json(&self) -> Value {
        match self {
            DataType::Enum(name) => json!({ "enum": name }),
            DataType::Ref(name) => json!({ "ref": name }),
            DataType::List(inner) => json!({ "list": inner.to_json() }),
            other => Value::String(other.as_str().to_owned()),
        }
    }

    /// 从规范字节形态重建；形态不认识即报错（不猜）。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        match value {
            Value::String(s) => match s.as_str() {
                "string" => Ok(DataType::String),
                "int" => Ok(DataType::Int),
                "decimal" => Ok(DataType::Decimal),
                "bool" => Ok(DataType::Bool),
                "date" => Ok(DataType::Date),
                "datetime" => Ok(DataType::DateTime),
                "duration" => Ok(DataType::Duration),
                "json" => Ok(DataType::Json),
                other => Err(bad_bytes(format!(
                    "未知标量数据类型 `{other}`：enum/ref/list 必须写成单键对象"
                ))),
            },
            Value::Object(map) if map.len() == 1 => {
                let (key, inner) = map.iter().next().expect("len == 1");
                match key.as_str() {
                    "list" => Ok(DataType::List(Box::new(DataType::from_json(inner)?))),
                    "enum" | "ref" => {
                        let name = inner.as_str().ok_or_else(|| {
                            bad_bytes(format!("`{key}` 的值必须是字符串"))
                        })?;
                        if key == "enum" {
                            Ok(DataType::Enum(name.to_owned()))
                        } else {
                            Ok(DataType::Ref(name.to_owned()))
                        }
                    }
                    other => Err(bad_bytes(format!("未知数据类型键 `{other}`"))),
                }
            }
            _ => Err(bad_bytes("数据类型必须是字符串或单键对象 {enum|ref|list}")),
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

    /// 规范字节形态：`{"min":..,"max":..}`，未限定的一端为 `null`。
    pub fn to_json(&self) -> Value {
        json!({ "min": self.min, "max": self.max })
    }

    /// 从规范字节形态重建。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        Ok(Self {
            min: json_opt_str(value, "min")?,
            max: json_opt_str(value, "max")?,
        })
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
    /// 声明处的源位置；`None` = 未经解析器产生（手写/降级时未知）。
    /// 诊断要指回行列，靠它（05 W2c 裁决）。
    pub span: Option<SourceSpan>,
}

impl TypeDef {
    /// 构造一个具体类型（`span` 缺省为 `None`，R5：新增字段一律可选）。
    pub fn new(id: impl Into<String>, name: impl Into<String>, kind: TypeKind) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            label: None,
            description: None,
            parent: None,
            is_abstract: false,
            span: None,
        }
    }

    /// 规范字节形态。
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "kind": self.kind.as_str(),
            "label": self.label,
            "description": self.description,
            "parent": self.parent,
            "is_abstract": self.is_abstract,
            "span": span_json(&self.span),
        })
    }

    /// 从规范字节形态重建。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        let kind_text = json_str(value, "kind")?;
        let kind = TypeKind::parse(kind_text)
            .ok_or_else(|| bad_bytes(format!("未知类型种类 `{kind_text}`")))?;
        Ok(Self {
            id: json_str(value, "id")?.to_owned(),
            name: json_str(value, "name")?.to_owned(),
            kind,
            label: json_opt_str(value, "label")?,
            description: json_opt_str(value, "description")?,
            parent: json_opt_str(value, "parent")?,
            is_abstract: json_bool(value, "is_abstract")?,
            span: json_opt_span(value, "span")?,
        })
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
    /// 声明处的源位置；`None` = 未知（R5：可选）。
    pub span: Option<SourceSpan>,
}

impl PropertyDef {
    /// 构造一个可选属性（`span` 缺省为 `None`）。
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
            span: None,
        }
    }

    /// 规范字节形态。
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "owner_type": self.owner_type,
            "name": self.name,
            "datatype": self.datatype.to_json(),
            "required": self.required,
            "unique": self.unique,
            "enum_values": self.enum_values,
            "range": self.range.as_ref().map(ValueRange::to_json),
            "unit": self.unit,
            "span": span_json(&self.span),
        })
    }

    /// 从规范字节形态重建。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        let datatype = DataType::from_json(
            value
                .get("datatype")
                .ok_or_else(|| bad_bytes("属性缺少 `datatype`"))?,
        )?;
        let range = match value.get("range") {
            None | Some(Value::Null) => None,
            Some(range) => Some(ValueRange::from_json(range)?),
        };
        Ok(Self {
            id: json_str(value, "id")?.to_owned(),
            owner_type: json_str(value, "owner_type")?.to_owned(),
            name: json_str(value, "name")?.to_owned(),
            datatype,
            required: json_bool(value, "required")?,
            unique: json_bool(value, "unique")?,
            enum_values: json_str_array(value, "enum_values")?,
            range,
            unit: json_opt_str(value, "unit")?,
            span: json_opt_span(value, "span")?,
        })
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

    /// 规范字节形态。
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "from": self.from_type,
            "to": self.to_type,
            "src_card": self.src_card.to_string(),
            "dst_card": self.dst_card.to_string(),
            "acyclic": self.acyclic,
            "inverse": self.inverse,
        })
    }

    /// 从规范字节形态重建。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        let card = |key: &str| -> Result<Cardinality, OntoError> {
            let text = json_str(value, key)?;
            Cardinality::parse(text)
                .ok_or_else(|| bad_bytes(format!("字段 `{key}` 不是合法基数: `{text}`")))
        };
        Ok(Self {
            id: json_str(value, "id")?.to_owned(),
            name: json_str(value, "name")?.to_owned(),
            from_type: json_str(value, "from")?.to_owned(),
            to_type: json_str(value, "to")?.to_owned(),
            src_card: card("src_card")?,
            dst_card: card("dst_card")?,
            acyclic: json_bool(value, "acyclic")?,
            inverse: json_opt_str(value, "inverse")?,
        })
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

    /// 规范字节形态。
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind.as_str(),
            "target": self.target,
            "params": self.params,
            "severity": self.severity.as_str(),
            "message": self.message,
        })
    }

    /// 从规范字节形态重建。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        let kind_text = json_str(value, "kind")?;
        let kind = ConstraintKind::parse(kind_text)
            .ok_or_else(|| bad_bytes(format!("未知约束谓词 `{kind_text}`")))?;
        let severity_text = json_str(value, "severity")?;
        let severity = Severity::parse(severity_text)
            .ok_or_else(|| bad_bytes(format!("未知严重级 `{severity_text}`")))?;
        Ok(Self {
            id: json_str(value, "id")?.to_owned(),
            kind,
            target: json_str(value, "target")?.to_owned(),
            params: json_str_array(value, "params")?,
            severity,
            message: json_opt_str(value, "message")?.unwrap_or_default(),
        })
    }
}

/// 模型的结构声明集合：命名空间 + 类型 + **属性** + 关系 + 约束。
///
/// 所有索引均为 `BTreeMap`/`Vec`，遍历顺序即字典序，保证确定性。
///
/// `properties` 是 05 W2c 裁决 4（#73）新增的属性注册表：没有它，
/// `datatype`/`required`/`unique`/`enum_values`/`range`/`unit` 无处存放，
/// 必填/类型/枚举/区间检查全部无法全量生效（#57）。
#[derive(Clone, Debug, PartialEq)]
pub struct Schema {
    /// 未写命名空间前缀时的默认命名空间（02 §3.2 规则 1）。
    default_namespace: String,
    namespaces: BTreeMap<String, Namespace>,
    types: BTreeMap<String, TypeDef>,
    /// 属性定义，键 = 限定名（如 `pv:Device.sn`）。
    properties: BTreeMap<String, PropertyDef>,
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
            properties: BTreeMap::new(),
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

    // -----------------------------------------------------------------------
    // 属性注册表（05 W2c 裁决 4）
    // -----------------------------------------------------------------------

    /// 注册属性定义，按限定名索引。同 id 重复注册是错误，由调用方判重（与 `add_type` 同口径）。
    pub fn add_property(&mut self, def: PropertyDef) {
        self.properties.insert(def.id.clone(), def);
    }

    /// 按限定名（或短名，按默认命名空间解析）查属性定义。
    pub fn property(&self, name: &str) -> Option<&PropertyDef> {
        self.properties.get(&self.qualify(name))
    }

    /// 属性定义，按限定名字典序。
    pub fn properties(&self) -> impl Iterator<Item = &PropertyDef> {
        self.properties.values()
    }

    /// 某类型直接声明的属性，按限定名字典序。
    pub fn properties_of<'a>(&'a self, owner_type: &'a str) -> impl Iterator<Item = &'a PropertyDef> + 'a {
        let owner = self.qualify(owner_type);
        self.properties
            .values()
            .filter(move |def| def.owner_type == owner)
    }

    /// 属性定义数量。
    pub fn property_count(&self) -> usize {
        self.properties.len()
    }

    // -----------------------------------------------------------------------
    // 规范字节（02 §6.1）
    // -----------------------------------------------------------------------

    /// schema 的规范字节形态（不包 `{"format":..,"model":..}` 信封，那是 `SnapshotModel` 的事）。
    ///
    /// 确定性：所有数组由 `BTreeMap` 迭代产出（键序即字典序），不写时间戳。
    /// 无损：类型/属性/关系/约束的全字段入字节，`span` 为 `null` 时明写 `null`
    /// （而不是缺键），这样往返不会把「未知」与「未出现在字节里」混为一谈。
    pub fn to_json(&self) -> Value {
        let namespaces: Vec<Value> = self.namespaces.values().map(Namespace::to_json).collect();
        let types: Vec<Value> = self.types.values().map(TypeDef::to_json).collect();
        let properties: Vec<Value> = self
            .properties
            .values()
            .map(PropertyDef::to_json)
            .collect();
        let relations: Vec<Value> = self
            .relations
            .values()
            .map(RelationDef::to_json)
            .collect();
        let constraints: Vec<Value> = self
            .constraints
            .iter()
            .map(ConstraintDef::to_json)
            .collect();

        json!({
            "default_namespace": self.default_namespace,
            "namespaces": namespaces,
            "types": types,
            "properties": properties,
            "relations": relations,
            "constraints": constraints,
        })
    }

    /// 从规范字节形态重建 schema。
    ///
    /// 缺省的数组键视为空（向旧快照兼容：W2c 之前的字节没有 `properties`）。
    pub fn from_json(value: &Value) -> Result<Self, OntoError> {
        if !value.is_object() {
            return Err(bad_bytes("schema 必须是 JSON 对象"));
        }
        let mut schema = Schema::new(json_str(value, "default_namespace")?);
        for item in json_array(value, "namespaces")? {
            schema.add_namespace(Namespace::from_json(item)?);
        }
        for item in json_array(value, "types")? {
            schema.add_type(TypeDef::from_json(item)?);
        }
        for item in json_array(value, "properties")? {
            schema.add_property(PropertyDef::from_json(item)?);
        }
        for item in json_array(value, "relations")? {
            schema.add_relation(RelationDef::from_json(item)?);
        }
        for item in json_array(value, "constraints")? {
            schema.add_constraint(ConstraintDef::from_json(item)?);
        }
        Ok(schema)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::codes;

    // 用例 1：属性注册表按限定名索引；短名按默认命名空间补全（`Type.prop` 形式）；
    // 遍历顺序 = 限定名字典序（确定性，R4）。
    #[test]
    fn schema_properties_registry_indexes_by_qualified_id() {
        let mut schema = Schema::new("pv");
        schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
        schema.add_property(PropertyDef::new(
            "pv:Device.sn",
            "pv:Device",
            "sn",
            DataType::String,
        ));
        let mut capacity =
            PropertyDef::new("pv:Device.capacity", "pv:Device", "capacity", DataType::Decimal);
        capacity.required = true;
        capacity.unit = Some("kW".into());
        capacity.range = Some(ValueRange::new(Some("0".into()), Some("100".into())));
        schema.add_property(capacity);
        schema.add_property(PropertyDef::new(
            "pv:Station.name",
            "pv:Station",
            "name",
            DataType::String,
        ));

        assert_eq!(schema.property_count(), 3);
        assert_eq!(
            schema.property("Device.sn").map(|p| p.id.as_str()),
            Some("pv:Device.sn")
        );
        assert_eq!(
            schema.property("pv:Device.capacity").and_then(|p| p.unit.as_deref()),
            Some("kW")
        );
        assert!(schema.property("Device.nope").is_none());

        let ids: Vec<&str> = schema.properties().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["pv:Device.capacity", "pv:Device.sn", "pv:Station.name"]
        );
        let owned: Vec<&str> = schema
            .properties_of("Device")
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(owned, vec!["capacity", "sn"]);
    }

    // 用例 2：TypeDef / PropertyDef 的 span 可选（R5：新增字段不打断别人分支），
    // 且缺省时在字节里**明写 null**——把「未知」与「不在字节里」区分开。
    #[test]
    fn schema_declaration_span_is_optional_and_roundtrips() {
        let mut def = TypeDef::new("pv:Device", "Device", TypeKind::Entity);
        assert_eq!(def.span, None);
        assert_eq!(def.to_json()["span"], Value::Null);
        def.span = Some(SourceSpan::new("model.onto", 5, 1));
        let json = def.to_json();
        assert_eq!(
            json["span"],
            json!({"file": "model.onto", "line": 5, "column": 1})
        );
        assert_eq!(TypeDef::from_json(&json).unwrap(), def);

        let mut prop = PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String);
        assert_eq!(prop.span, None);
        prop.span = Some(SourceSpan::new("model.onto", 6, 3).with_len(2));
        let json = prop.to_json();
        assert_eq!(json["span"]["len"], json!(2));
        assert_eq!(PropertyDef::from_json(&json).unwrap(), prop);
    }

    // 用例 3：数据类型字节形态覆盖全部变体（含嵌套 list），未知形态一律拒绝，不猜。
    #[test]
    fn schema_datatype_json_covers_every_variant() {
        let variants = [
            DataType::String,
            DataType::Int,
            DataType::Decimal,
            DataType::Bool,
            DataType::Date,
            DataType::DateTime,
            DataType::Duration,
            DataType::Json,
            DataType::Enum("pv:DeviceKind".into()),
            DataType::Ref("pv:Station".into()),
            DataType::List(Box::new(DataType::Ref("pv:Station".into()))),
            DataType::List(Box::new(DataType::List(Box::new(DataType::Int)))),
        ];
        for datatype in variants {
            let json = datatype.to_json();
            assert_eq!(
                DataType::from_json(&json).unwrap(),
                datatype,
                "往返丢失: {json}"
            );
        }
        // 带类型名的三种必须带名字，不能压扁成 "enum"/"ref"/"list"。
        assert_eq!(
            DataType::Enum("pv:E".into()).to_json(),
            json!({"enum": "pv:E"})
        );
        assert_eq!(
            DataType::List(Box::new(DataType::Int)).to_json(),
            json!({"list": "int"})
        );
        // 歧义/未知形态拒绝。
        for bad in [json!("list"), json!("DeviceKind"), json!({"enum": "a", "ref": "b"}), json!(7)] {
            assert_eq!(
                DataType::from_json(&bad).unwrap_err().code,
                codes::STORE_001,
                "{bad}"
            );
        }
    }

    // 用例 4：schema 全字段往返无损 + 同一 schema 两次序列化字节相同（R4）；
    // 旧字节（没有 properties 键）视为空属性表，不报错。
    #[test]
    fn schema_json_roundtrip_is_lossless_and_deterministic() {
        let mut schema = Schema::new("pv");
        schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
        let mut device = TypeDef::new("pv:Device", "Device", TypeKind::Entity);
        device.label = Some("设备".into());
        device.parent = Some("pv:Asset".into());
        device.is_abstract = true;
        device.span = Some(SourceSpan::new("model.onto", 3, 1));
        schema.add_type(device);

        let mut sn = PropertyDef::new("pv:Device.sn", "pv:Device", "sn", DataType::String);
        sn.required = true;
        sn.unique = true;
        sn.span = Some(SourceSpan::new("model.onto", 4, 3));
        schema.add_property(sn);
        let mut kind = PropertyDef::new(
            "pv:Device.kind",
            "pv:Device",
            "kind",
            DataType::Enum("pv:DeviceKind".into()),
        );
        kind.enum_values = vec!["pv:DeviceKind/A".into(), "pv:DeviceKind/B".into()];
        schema.add_property(kind);

        let mut relation =
            RelationDef::new("pv:located_at", "located_at", "pv:Device", "pv:Station");
        relation.src_card = Cardinality::parse("1..1").unwrap();
        relation.dst_card = Cardinality::parse("0..*").unwrap();
        relation.acyclic = true;
        relation.inverse = Some("pv:hosts".into());
        schema.add_relation(relation);

        let mut constraint = ConstraintDef::new("pv:unique_sn", ConstraintKind::Unique, "pv:Device");
        constraint.params = vec!["sn".into()];
        constraint.severity = Severity::Warning;
        constraint.message = "序列号唯一".into();
        schema.add_constraint(constraint);

        let first = serde_json::to_vec(&schema.to_json()).unwrap();
        let second = serde_json::to_vec(&schema.to_json()).unwrap();
        assert_eq!(first, second, "两次序列化必须逐字节相同（R4）");

        let restored = Schema::from_json(&schema.to_json()).unwrap();
        assert_eq!(restored, schema, "schema 往返必须有损为 0");
        assert_eq!(serde_json::to_vec(&restored.to_json()).unwrap(), first);

        // 旧字节（W2c 之前没有 properties 键）→ 空属性表，不报错。
        let mut legacy = schema.to_json();
        legacy.as_object_mut().unwrap().remove("properties");
        let legacy_schema = Schema::from_json(&legacy).unwrap();
        assert_eq!(legacy_schema.property_count(), 0);

        // 形态不对一律 ONTO-STORE-001（不新增诊断码）。
        assert_eq!(
            Schema::from_json(&json!([])).unwrap_err().code,
            codes::STORE_001
        );
        assert_eq!(
            Schema::from_json(&json!({"default_namespace": "pv", "types": 3}))
                .unwrap_err()
                .code,
            codes::STORE_001
        );
    }
}
