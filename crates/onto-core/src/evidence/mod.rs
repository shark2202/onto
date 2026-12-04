//! evidence —— 证据与断言的最小数据模型、证据链查询、缺失证据检查。
//!
//! 依据 02-设计.md §3.1（`Evidence` 字段、`Entity`/`RelationInstance` 的
//! `evidence_refs`）、§5.1（「证据 | 已验证断言必须有证据 | ONTO-EVID-001」）、
//! §9（lint「证据缺失」）、03-接口与命令.md §4（`ONTO-EVID-001` 的两个触发条件：
//! 已验证断言缺少证据、证据引用无效）、04-验收与测试.md AC-05、05 Q-05 / Q-12 / Q-13。
//!
//! 四条硬约定：
//!
//! 1. **证据是断言的属性，不是自由文本备注**（01-需求.md L116、Q-05 断言级）。
//!    v1 不另立 `Assertion` 类型（Q-13）：断言折进 `Entity.status` / `Entity.properties`
//!    加 `evidence_refs`，因此本模块不定义 `Assertion`，只定义 `Evidence` 与证据引用。
//! 2. **丢弃必报诊断**：无法识别的验证状态**不**被静默当作「未验证」，而是产出
//!    `ONTO-TYPE-001`（03 §4「数据类型、枚举、范围、单位不合法」），带 subject 与 hint。
//!    本模块不新增任何错误码。
//! 3. **确定性**：容器一律 `BTreeMap` / `Vec` + 显式排序；摘录哈希是纯函数
//!    （FNV-1a 64，不引入依赖）；不写时间戳、不生成随机 ID、不写绝对路径。
//! 4. **不改别人的目录**：本模块只读消费 [`crate::graph`] 的 `Graph`，不 impl 任何
//!    `api` trait（W2 硬规则 R1），全部对外能力都是自由函数。

use std::collections::BTreeMap;
use std::fmt;

use crate::api::{codes, Diagnostic, SourceSpan};
use crate::graph::{Entity, Graph, RelationInstance};

/// `@status("verified")`：已验证。
pub const STATUS_VERIFIED: &str = "verified";
/// `supported`：有支撑但未复核（05 §六「每条观察一条证据，状态为 supported」）。
pub const STATUS_SUPPORTED: &str = "supported";
/// `unverified`：尚未验证（缺省值）。
pub const STATUS_UNVERIFIED: &str = "unverified";

/// 验证状态（03 §6.3 的 `@status(...)` 取值集合）。
///
/// 取值来源是 02 §3.1 的 `status` 字段与 05 §六 的观察状态；本枚举只为这三个
/// 文档里出现过的取值给出名字，**不**扩张词汇表。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VerificationStatus {
    Unverified,
    Supported,
    Verified,
}

impl VerificationStatus {
    /// DSL / JSON 里的取值。
    pub fn as_str(self) -> &'static str {
        match self {
            VerificationStatus::Unverified => STATUS_UNVERIFIED,
            VerificationStatus::Supported => STATUS_SUPPORTED,
            VerificationStatus::Verified => STATUS_VERIFIED,
        }
    }

    /// 解析取值（接受首尾空白）；未知取值返回 `None`，由调用方产出诊断，
    /// 不允许静默降级为 [`VerificationStatus::Unverified`]。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            STATUS_UNVERIFIED => Some(VerificationStatus::Unverified),
            STATUS_SUPPORTED => Some(VerificationStatus::Supported),
            STATUS_VERIFIED => Some(VerificationStatus::Verified),
            _ => None,
        }
    }

    /// 该状态是否强制要求证据（02 §5.1、§9）。
    pub fn requires_evidence(self) -> bool {
        matches!(self, VerificationStatus::Verified)
    }
}

impl fmt::Display for VerificationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 置信度：十进制定点文本，取值 `0..=1`（02 §3.3：小数用十进制定点，
/// 不用二进制浮点参与比较与序列化）。
///
/// 构造即校验并**规范化**（去前导零、去小数尾部零），所以 `"0.90"`、`"0.9"`、
/// `".9"` 中合法者都落到同一个规范文本，同输入同输出。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Confidence(String);

impl Confidence {
    /// 解析并规范化；越界（> 1 或 < 0）或格式非法返回 `None`。
    ///
    /// 只接受 `整数[.小数]` 形式：`0`、`1`、`0.5`、`1.0`；`-0.1`、`1.01`、`abc`、
    /// `1.`、`.5`、`1e-3` 一律拒绝——拒绝由调用方报 `ONTO-TYPE-001`。
    pub fn parse(raw: &str) -> Option<Self> {
        let text = raw.trim();
        let (int_part, frac_part) = match text.split_once('.') {
            Some((int_part, frac_part)) => (int_part, Some(frac_part)),
            None => (text, None),
        };

        if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let frac = frac_part.unwrap_or("");
        if !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if frac_part.is_some() && frac.is_empty() {
            return None;
        }

        let int_canonical = int_part.trim_start_matches('0');
        let int_canonical = if int_canonical.is_empty() {
            "0"
        } else {
            int_canonical
        };
        let frac_canonical = frac.trim_end_matches('0');

        // 上界 1：整数部分只能是 0，或 1 且小数部分为零。
        if int_canonical != "0" && (int_canonical != "1" || !frac_canonical.is_empty()) {
            return None;
        }

        let canonical = if frac_canonical.is_empty() {
            int_canonical.to_owned()
        } else {
            format!("{int_canonical}.{frac_canonical}")
        };
        Some(Confidence(canonical))
    }

    /// 规范化后的十进制文本。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Confidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// 摘录哈希的算法前缀。换算法必须换前缀，避免新旧哈希混在一列里无法区分。
pub const EXCERPT_HASH_ALGO: &str = "fnv1a64";

/// 摘录哈希：纯函数，同摘录必然同哈希。
///
/// 用 FNV-1a 64 是因为内核 v1 不引入额外依赖（02 §17 最小依赖），它不是抗碰撞
/// 密码学哈希——用途是「同一段摘录能对得上」，不做防篡改承诺。该项局限已上板登记。
pub fn excerpt_hash(excerpt: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in excerpt.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{EXCERPT_HASH_ALGO}:{hash:016x}")
}

/// 证据（02 §3.1 `Evidence`：id、source_id、locator、excerpt_hash、observed_at、
/// observer、confidence、status）。
///
/// `source_id` 与 `locator` 是必填的（01-需求.md L116「证据至少包含来源 ID 和定位」），
/// 因此在 [`Evidence::new`] 里就要求，构造出来的证据不存在「缺来源」这种非法状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    /// 证据标识，如 `E-001`。
    pub id: String,
    /// 来源标识，如手册编号 `MAN-PV-2024`。
    pub source_id: String,
    /// 定位，如 `§3.2 第 4 段` 或 `p.17 L88`。
    pub locator: String,
    /// 摘录哈希，见 [`excerpt_hash`]。
    pub excerpt_hash: Option<String>,
    /// 观察时间（ISO-8601 文本，原样保存，不在此处解析）。
    pub observed_at: Option<String>,
    /// 观察者。
    pub observer: Option<String>,
    /// 置信度。
    pub confidence: Option<Confidence>,
    /// 验证状态。
    pub status: VerificationStatus,
}

impl Evidence {
    /// 构造一条未验证证据；来源 ID 与定位必填。
    pub fn new(
        id: impl Into<String>,
        source_id: impl Into<String>,
        locator: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            source_id: source_id.into(),
            locator: locator.into(),
            excerpt_hash: None,
            observed_at: None,
            observer: None,
            confidence: None,
            status: VerificationStatus::Unverified,
        }
    }

    /// 由摘录直接计算哈希。
    pub fn with_excerpt(mut self, excerpt: &str) -> Self {
        self.excerpt_hash = Some(excerpt_hash(excerpt));
        self
    }

    /// 用已有哈希挂上。
    pub fn with_excerpt_hash(mut self, hash: impl Into<String>) -> Self {
        self.excerpt_hash = Some(hash.into());
        self
    }

    /// 观察时间。
    pub fn with_observed_at(mut self, observed_at: impl Into<String>) -> Self {
        self.observed_at = Some(observed_at.into());
        self
    }

    /// 观察者。
    pub fn with_observer(mut self, observer: impl Into<String>) -> Self {
        self.observer = Some(observer.into());
        self
    }

    /// 置信度。
    pub fn with_confidence(mut self, confidence: Confidence) -> Self {
        self.confidence = Some(confidence);
        self
    }

    /// 验证状态。
    pub fn with_status(mut self, status: VerificationStatus) -> Self {
        self.status = status;
        self
    }
}

/// 证据库：证据按 id 的字典序存放（`BTreeMap`，不使用 `HashMap` 迭代序）。
///
/// 图里只存证据**引用**（`evidence_refs`），证据本体在库中，这是 02 §3.1 的字段划分。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvidenceChain {
    by_id: BTreeMap<String, Evidence>,
}

impl EvidenceChain {
    /// 空库。
    pub fn new() -> Self {
        Self::default()
    }

    /// 加入一条证据；同一 id 重复加入返回 `ONTO-KEY-001`，不静默覆盖
    /// （02 §3.2 规则 3「重复键是错误，不静默合并」）。
    pub fn add(&mut self, evidence: Evidence) -> Result<(), Diagnostic> {
        if self.by_id.contains_key(&evidence.id) {
            return Err(Diagnostic::error(
                codes::KEY_001,
                format!("证据 {} 重复：同一标识只能加入一次", evidence.id),
            )
            .with_subject(evidence.id)
            .with_hint("改用新的证据标识（E-xxx 递增），或先删除旧证据"));
        }
        self.by_id.insert(evidence.id.clone(), evidence);
        Ok(())
    }

    /// 按 id 取证据。
    pub fn get(&self, id: &str) -> Option<&Evidence> {
        self.by_id.get(id)
    }

    /// 是否包含该 id。
    pub fn contains(&self, id: &str) -> bool {
        self.by_id.contains_key(id)
    }

    /// 证据数量。
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// 证据 id，按字典序。
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.by_id.keys().map(String::as_str)
    }

    /// 全部证据，按 id 字典序。
    pub fn iter(&self) -> impl Iterator<Item = &Evidence> {
        self.by_id.values()
    }
}

/// 取某主体的证据引用：实体或关系实例，按 id 精确匹配；都不存在返回 `None`。
pub fn evidence_refs_of<'a>(graph: &'a Graph, subject: &str) -> Option<&'a [String]> {
    if let Some(entity) = graph.entity(subject) {
        return Some(&entity.evidence_refs);
    }
    graph
        .relation(subject)
        .map(|relation| relation.evidence_refs.as_slice())
}

/// 证据链查询（02 §8.1 的证据链、03 §2.1 `onto query 'evidence Claim:K-10'`）。
///
/// 返回该主体挂载且能在库中解析到的证据，按证据 id 字典序；解析不到的引用不进结果，
/// 由 [`check_evidence_with_store`] 报 `ONTO-EVID-001`，不在此处静默吞掉。
pub fn chain_of<'a>(
    graph: &Graph,
    chain: &'a EvidenceChain,
    subject: &str,
) -> Vec<&'a Evidence> {
    let mut refs: Vec<&str> = evidence_refs_of(graph, subject)
        .map(|refs| refs.iter().map(String::as_str).collect())
        .unwrap_or_default();
    refs.sort_unstable();
    refs.into_iter().filter_map(|id| chain.get(id)).collect()
}

/// 读取实体的验证状态原始文本。
///
/// 载体只看 `Entity.status`（02 §3.1 字段名），**不**读 `properties["status"]`：
/// 属性里的 `status` 可能是业务属性（如 `Device.status = "running"`），把它当验证状态
/// 会产生假诊断。Q-13 把断言折进 properties 时用哪个键名尚未裁决，已上板登记，
/// 不做猜测。
pub fn status_text(entity: &Entity) -> Option<&str> {
    entity.status.as_deref()
}

/// 缺失证据检查（AC-05）：状态为已验证但没有任何证据引用 ⇒ `ONTO-EVID-001`。
///
/// 聚合报告，不遇错即停（02 §5.2）。每条诊断都带 subject 与 hint；实体有 span 时
/// 一并带上，让诊断能指回源文件。无法识别的状态取值 ⇒ `ONTO-TYPE-001`（不静默丢弃）。
pub fn check_evidence(graph: &Graph) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    // `entity_ids()` 是 BTreeMap 的键序，顺序确定。
    for entity_id in graph.entity_ids() {
        let Some(entity) = graph.entity(entity_id) else {
            continue;
        };
        let Some(raw) = status_text(entity) else {
            continue;
        };

        match VerificationStatus::parse(raw) {
            Some(status) if status.requires_evidence() => {
                if entity.evidence_refs.is_empty() {
                    diagnostics.push(evid_diagnostic(
                        entity_id,
                        entity.span.clone(),
                        format!("实体 {entity_id} 状态为 verified 但没有任何证据"),
                        "用 @evidence(E-xxx) 挂上来源与定位，或把状态改为 unverified/supported",
                    ));
                }
            }
            Some(_) => {}
            None => {
                // R3：丢弃必报诊断。未知状态不能被当成「未验证」悄悄放过。
                let message = format!(
                    "实体 {entity_id} 的验证状态 {raw:?} 不是枚举取值 unverified/supported/verified"
                );
                let mut diagnostic = Diagnostic::error(codes::TYPE_001, message)
                    .with_subject(entity_id)
                    .with_hint("把 @status(...) 改成 unverified、supported 或 verified 之一");
                if let Some(span) = &entity.span {
                    diagnostic = diagnostic.with_span(span.clone());
                }
                diagnostics.push(diagnostic);
            }
        }
    }

    diagnostics
}

/// 带证据库的完整证据检查：缺失证据 + 证据引用无效（03 §4 两个触发条件都覆盖）。
///
/// 引用无效包含两种情形：实体/关系引用了库里不存在的证据 id。两条都是 error 级
/// `ONTO-EVID-001`，带 subject（引用方）与 hint（缺失的 id）。
pub fn check_evidence_with_store(graph: &Graph, chain: &EvidenceChain) -> Vec<Diagnostic> {
    let mut diagnostics = check_evidence(graph);

    for entity_id in graph.entity_ids() {
        let Some(entity) = graph.entity(entity_id) else {
            continue;
        };
        diagnostics.extend(broken_refs(
            entity_id,
            &entity.evidence_refs,
            entity.span.as_ref(),
            chain,
        ));
    }

    for relation_id in graph.relation_ids() {
        let Some(relation) = graph.relation(relation_id) else {
            continue;
        };
        let subject = if relation.from.is_empty() {
            relation_id
        } else {
            relation.from.as_str()
        };
        diagnostics.extend(broken_refs(
            subject,
            &relation.evidence_refs,
            relation.span.as_ref(),
            chain,
        ));
    }

    diagnostics
}

/// 给实体挂证据引用；按 id 有序插入，重复挂同一 id 返回 `ONTO-KEY-001`（不静默去重）。
pub fn attach_to_entity(
    entity: &mut Entity,
    evidence_id: impl AsRef<str>,
) -> Result<(), Diagnostic> {
    let evidence_id = evidence_id.as_ref();
    insert_ref(&mut entity.evidence_refs, evidence_id, &entity.id)
}

/// 给关系实例挂证据引用；规则同 [`attach_to_entity`]。
pub fn attach_to_relation(
    relation: &mut RelationInstance,
    evidence_id: impl AsRef<str>,
) -> Result<(), Diagnostic> {
    let evidence_id = evidence_id.as_ref();
    insert_ref(&mut relation.evidence_refs, evidence_id, &relation.id)
}

fn insert_ref(
    refs: &mut Vec<String>,
    evidence_id: &str,
    subject: &str,
) -> Result<(), Diagnostic> {
    match refs.binary_search_by(|existing| existing.as_str().cmp(evidence_id)) {
        Ok(_) => Err(Diagnostic::error(
            codes::KEY_001,
            format!("{subject} 已挂过证据 {evidence_id}，不重复挂载"),
        )
        .with_subject(subject)
        .with_hint("去掉重复的 @evidence(...)，或改用另一条证据")),
        Err(index) => {
            refs.insert(index, evidence_id.to_owned());
            Ok(())
        }
    }
}

fn broken_refs(
    subject: &str,
    refs: &[String],
    span: Option<&SourceSpan>,
    chain: &EvidenceChain,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut sorted: Vec<&str> = refs.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    for evidence_id in sorted {
        if chain.contains(evidence_id) {
            continue;
        }
        diagnostics.push(evid_diagnostic(
            subject,
            span.cloned(),
            format!("{subject} 引用的证据 {evidence_id} 不存在（证据引用无效）"),
            format!("在证据库里补上 {evidence_id}，或改用已存在的证据 id"),
        ));
    }
    diagnostics
}

fn evid_diagnostic(
    subject: &str,
    span: Option<SourceSpan>,
    message: String,
    hint: impl Into<String>,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::error(codes::EVID_001, message)
        .with_subject(subject)
        .with_hint(hint);
    if let Some(span) = span {
        diagnostic = diagnostic.with_span(span);
    }
    diagnostic
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::SourceSpan;
    use crate::graph::{stable_id, Entity, RelationInstance};
    use crate::schema::{Namespace, RelationDef, Schema, TypeDef, TypeKind};

    fn demo_schema() -> Schema {
        let mut schema = Schema::new("pv");
        schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
        schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
        schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
        schema.add_relation(RelationDef::new(
            "pv:located_at",
            "located_at",
            "pv:Device",
            "pv:Station",
        ));
        schema
    }

    fn entity(key: &str) -> Entity {
        Entity::with_key("pv", "Device", key)
    }

    fn sample_evidence(id: &str) -> Evidence {
        Evidence::new(id, "MAN-PV-2024", "§3.2 第 4 段")
            .with_excerpt("Device 必须安装在 Station 之下。")
            .with_observed_at("2024-05-01T08:00:00Z")
            .with_observer("zhang")
            .with_confidence(Confidence::parse("0.92").unwrap())
    }

    // 用例 1：证据挂载 + 证据链查询（实体与关系两类主体都覆盖，结果按 id 字典序）。
    #[test]
    fn evidence_attach_and_chain_query() {
        let mut graph = Graph::new(demo_schema());
        let mut d1 = entity("D1");
        d1.span = Some(SourceSpan::new("model.onto", 7, 1));
        attach_to_entity(&mut d1, "E-002").unwrap();
        attach_to_entity(&mut d1, "E-001").unwrap();
        graph.add_entity(d1).unwrap();
        graph.add_entity(entity("ST1")).unwrap();

        let mut relation =
            RelationInstance::new("pv:located_at/1", "located_at", "pv:Device/D1", "pv:Station/ST1");
        attach_to_relation(&mut relation, "E-003").unwrap();
        graph.add_relation(relation).unwrap();

        // 挂载后引用按字典序，与挂载顺序无关（确定性）。
        assert_eq!(
            evidence_refs_of(&graph, "pv:Device/D1").unwrap(),
            ["E-001".to_owned(), "E-002".to_owned()]
        );
        assert!(evidence_refs_of(&graph, "pv:Device/GHOST").is_none());

        let mut chain = EvidenceChain::new();
        for id in ["E-003", "E-001", "E-002"] {
            chain.add(sample_evidence(id)).unwrap();
        }

        let device_chain = chain_of(&graph, &chain, "pv:Device/D1");
        let ids: Vec<&str> = device_chain.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["E-001", "E-002"]);
        // 证据本体字段随查询返回：来源、定位、摘录哈希、观察者、置信度、状态。
        assert_eq!(device_chain[0].source_id, "MAN-PV-2024");
        assert_eq!(device_chain[0].locator, "§3.2 第 4 段");
        assert!(device_chain[0].excerpt_hash.is_some());
        assert_eq!(device_chain[0].observer.as_deref(), Some("zhang"));
        assert_eq!(
            device_chain[0].confidence.as_ref().map(Confidence::as_str),
            Some("0.92")
        );
        assert_eq!(device_chain[0].status, VerificationStatus::Unverified);

        assert_eq!(chain_of(&graph, &chain, "pv:located_at/1").len(), 1);
        assert!(chain_of(&graph, &chain, "pv:Device/GHOST").is_empty());

        // 库内遍历顺序确定（BTreeMap 键序）。
        let all: Vec<&str> = chain.ids().collect();
        assert_eq!(all, vec!["E-001", "E-002", "E-003"]);
        assert_eq!(chain.len(), 3);
        assert!(!chain.is_empty());
    }

    // 用例 2：摘录哈希是纯函数——同摘录同哈希（跨调用/跨实例），改一个字即变。
    #[test]
    fn evidence_excerpt_hash_is_deterministic() {
        let text = "Device 必须安装在 Station 之下。";
        let first = excerpt_hash(text);
        let second = excerpt_hash(text);
        assert_eq!(first, second);
        assert!(first.starts_with(EXCERPT_HASH_ALGO));

        // 固定向量：钉住算法，改了实现这里必须红。
        assert_eq!(excerpt_hash(""), "fnv1a64:cbf29ce484222325");
        assert_ne!(first, excerpt_hash("Device 可以安装在 Station 之下。"));

        // 结构化地算进 Evidence 也一致。
        let a = Evidence::new("E-001", "S", "p.1").with_excerpt(text);
        let b = Evidence::new("E-001", "S", "p.1").with_excerpt(text);
        assert_eq!(a, b);
    }

    // 用例 3：置信度——十进制定点、规范化、越界与非法格式被拒（拒绝由调用方报码）。
    #[test]
    fn evidence_confidence_normalizes_and_rejects_out_of_range() {
        let cases = [
            ("0.92", "0.92"),
            ("0.90", "0.9"),
            ("0.920", "0.92"),
            ("00.5", "0.5"),
            (" 1 ", "1"),
            ("1.0", "1"),
            ("1.000", "1"),
            ("0", "0"),
            ("0.0", "0"),
        ];
        for (raw, expected) in cases {
            let confidence = Confidence::parse(raw).unwrap_or_else(|| panic!("{raw} 应可解析"));
            assert_eq!(confidence.as_str(), expected, "raw={raw}");
            assert_eq!(Confidence::parse(raw).unwrap(), confidence, "raw={raw}");
        }

        for raw in ["1.01", "2", "-0.1", "abc", "1.", ".5", "1e-3", "", " ", "0.1.2"] {
            assert!(Confidence::parse(raw).is_none(), "{raw} 不该被接受");
        }
    }

    // 用例 4（核心）：ONTO-EVID-001 能被证红 -> 补证据 -> 绿。AC-05 的红绿实证。
    #[test]
    fn evidence_evid_001_red_then_green_after_attach() {
        let mut graph = Graph::new(demo_schema());

        // 红：状态 verified 但没有任何证据。
        let mut d1 = entity("D1");
        d1.status = Some(STATUS_VERIFIED.to_owned());
        d1.span = Some(SourceSpan::new("missing-evidence.onto", 12, 3));
        graph.add_entity(d1).unwrap();

        let red = check_evidence(&graph);
        assert_eq!(red.len(), 1, "{red:?}");
        let diagnostic = &red[0];
        assert_eq!(diagnostic.code, codes::EVID_001);
        assert!(diagnostic.is_error());
        assert_eq!(diagnostic.subject.as_deref(), Some("pv:Device/D1"));
        assert_eq!(
            diagnostic.span,
            Some(SourceSpan::new("missing-evidence.onto", 12, 3))
        );
        assert!(diagnostic.hint.is_some());
        assert!(diagnostic.message.contains("verified"));

        // 中间态：挂上证据引用仍红——引用没进库，属「证据引用无效」，红的原因变了。
        let mut with_ref = graph.entity("pv:Device/D1").unwrap().clone();
        attach_to_entity(&mut with_ref, "E-101").unwrap();
        let mut graph2 = Graph::new(demo_schema());
        graph2.add_entity(with_ref).unwrap();
        let mut empty_chain = EvidenceChain::new();
        assert!(check_evidence(&graph2).is_empty(), "有引用即不再是「缺少证据」");
        let broken = check_evidence_with_store(&graph2, &empty_chain);
        assert_eq!(broken.len(), 1, "{broken:?}");
        assert_eq!(broken[0].code, codes::EVID_001);
        assert!(broken[0].message.contains("E-101"));

        // 绿：证据进库后彻底不报。
        empty_chain.add(sample_evidence("E-101")).unwrap();
        assert!(check_evidence(&graph2).is_empty());
        assert!(check_evidence_with_store(&graph2, &empty_chain).is_empty());

        // 再确认原来那张图仍然红（没有副作用、两次调结果一致）。
        assert_eq!(check_evidence(&graph).len(), 1);
    }

    // 用例 5：证据引用指向不存在的证据 ⇒ ONTO-EVID-001，带 subject 与缺失 id。
    #[test]
    fn evidence_broken_ref_is_evid_001() {
        let mut graph = Graph::new(demo_schema());
        let mut d1 = entity("D1");
        d1.span = Some(SourceSpan::new("model.onto", 3, 1));
        attach_to_entity(&mut d1, "E-404").unwrap();
        graph.add_entity(d1).unwrap();

        let mut relation =
            RelationInstance::new("pv:located_at/1", "located_at", "pv:Device/D1", "pv:Station/ST1");
        attach_to_relation(&mut relation, "E-405").unwrap();
        graph.add_relation(relation).unwrap();

        let chain = EvidenceChain::new();
        let diagnostics = check_evidence_with_store(&graph, &chain);
        assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
        for diagnostic in &diagnostics {
            assert_eq!(diagnostic.code, codes::EVID_001);
            assert!(diagnostic.hint.is_some());
        }
        // 实体那条：subject=实体 id；关系那条：subject 退回关系源实体（与 graph::validate_refs 口径一致）。
        assert_eq!(diagnostics[0].subject.as_deref(), Some("pv:Device/D1"));
        assert_eq!(diagnostics[1].subject.as_deref(), Some("pv:Device/D1"));
        assert!(diagnostics[1].message.contains("E-405"));

        // 补一条后只剩一条。
        let mut chain = chain;
        chain.add(sample_evidence("E-405")).unwrap();
        let remaining = check_evidence_with_store(&graph, &chain);
        assert_eq!(remaining.len(), 1, "{remaining:?}");
        assert!(remaining[0].message.contains("E-404"));
    }

    // 用例 6：未知状态取值不被静默丢弃（R3）——报 ONTO-TYPE-001，带 subject 与 hint。
    #[test]
    fn evidence_unknown_status_is_not_silently_dropped() {
        let mut graph = Graph::new(demo_schema());
        let mut d1 = entity("D1");
        d1.status = Some("Verfied".to_owned()); // 拼错
        d1.span = Some(SourceSpan::new("model.onto", 5, 1));
        graph.add_entity(d1).unwrap();

        // supported / unverified 是合法取值，不报。
        let mut d2 = entity("D2");
        d2.status = Some(STATUS_SUPPORTED.to_owned());
        graph.add_entity(d2).unwrap();
        let mut d3 = entity("D3");
        d3.status = Some(STATUS_UNVERIFIED.to_owned());
        graph.add_entity(d3).unwrap();

        let diagnostics = check_evidence(&graph);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic.code, codes::TYPE_001);
        assert_eq!(diagnostic.subject.as_deref(), Some("pv:Device/D1"));
        assert!(diagnostic.message.contains("Verfied"));
        assert!(diagnostic.hint.is_some());
        assert_eq!(diagnostic.span, Some(SourceSpan::new("model.onto", 5, 1)));

        // 状态载体只认 Entity.status：properties 里的 status 是业务属性，不当验证状态。
        let mut d4 = entity("D4");
        d4.properties
            .insert("status".to_owned(), serde_json::json!("running"));
        assert!(status_text(&d4).is_none());
        let mut graph2 = Graph::new(demo_schema());
        graph2.add_entity(d4).unwrap();
        assert!(check_evidence(&graph2).is_empty());
    }

    // 用例 7：确定性——两次运行诊断字节相同；插入顺序不同的同内容图结果也相同。
    #[test]
    fn evidence_check_is_deterministic() {
        let mut forward = Graph::new(demo_schema());
        for (key, status) in [("D1", Some(STATUS_VERIFIED)), ("D2", None), ("D3", Some("bogus"))] {
            let mut e = entity(key);
            e.status = status.map(str::to_owned);
            forward.add_entity(e).unwrap();
        }
        let mut backward = Graph::new(demo_schema());
        for (key, status) in [("D3", Some("bogus")), ("D2", None), ("D1", Some(STATUS_VERIFIED))] {
            let mut e = entity(key);
            e.status = status.map(str::to_owned);
            backward.add_entity(e).unwrap();
        }

        let render = |graph: &Graph| {
            let diagnostics = check_evidence(graph);
            serde_json::to_string(
                &diagnostics
                    .iter()
                    .map(Diagnostic::to_json)
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        };

        let first = render(&forward);
        let second = render(&forward);
        assert_eq!(first, second, "同输入两次运行必须字节相同");
        assert_eq!(first, render(&backward), "插入顺序不影响结果");
        assert!(first.contains(codes::EVID_001));
        assert!(first.contains(codes::TYPE_001));
        // 确定性：不落绝对路径、不落时间戳（体现为诊断不含测试机器上的路径）。
        assert!(!first.contains("/Users/"));
        assert!(!first.contains("\\Users\\"));
    }

    // 用例 8：重复挂载与重复入库都报 ONTO-KEY-001，不静默合并。
    #[test]
    fn evidence_duplicate_attach_and_insert_are_key_errors() {
        let mut d1 = entity("D1");
        attach_to_entity(&mut d1, "E-001").unwrap();
        let err = attach_to_entity(&mut d1, "E-001").unwrap_err();
        assert_eq!(err.code, codes::KEY_001);
        assert_eq!(
            err.subject.as_deref(),
            Some(stable_id("pv", "Device", "D1").as_str())
        );
        assert_eq!(d1.evidence_refs.len(), 1);

        let mut relation = RelationInstance::new("pv:r/1", "located_at", "a", "b");
        attach_to_relation(&mut relation, "E-001").unwrap();
        let err = attach_to_relation(&mut relation, "E-001").unwrap_err();
        assert_eq!(err.code, codes::KEY_001);

        let mut chain = EvidenceChain::new();
        chain.add(sample_evidence("E-001")).unwrap();
        let err = chain.add(sample_evidence("E-001")).unwrap_err();
        assert_eq!(err.code, codes::KEY_001);
        assert_eq!(err.subject.as_deref(), Some("E-001"));
        assert_eq!(chain.len(), 1, "重复入库不覆盖既有证据");
    }
}
