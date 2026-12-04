//! profile —— OWL 2 profile 的**语法片段**判定（`02-设计.md` §19.5，`04 AC-27`）。
//!
//! # 边界（先读这段）
//!
//! **只判语法，不判蕴含。** 本模块不看任何逻辑后果：不做 tableau 分类、不做一致性求解、
//! 不做自动实例化（NG-01）。因此"这份本体属于 EL"只意味着**它的语法片段是 EL 的**，
//! **不**意味着"它能被 EL 推理机安全地分类"——后者的反例是"语法在 EL 内但语义不一致"。
//! 这句话必须出现在输出里（[`ProfileReport::scope_notice`]，`04 AC-27` 的硬要求），
//! 不是文档礼貌用语。
//!
//! # 规则集（§19.5 逐条，不自行扩张）
//!
//! | profile | 本模块判定的禁令 | 规则 id |
//! |---|---|---|
//! | EL | 并（`ObjectUnionOf`） | `EL-UNION` |
//! | EL | 补（`ObjectComplementOf`） | `EL-COMPLEMENT` |
//! | EL | 全称限制（`ObjectAllValuesFrom`/`DataAllValuesFrom`） | `EL-ALLVALUES` |
//! | EL | 任何基数（6 个 `*Cardinality`） | `EL-CARDINALITY` |
//! | QL | 任何基数 | `QL-CARDINALITY` |
//! | QL | 函数性（`FunctionalObjectProperty`/`FunctionalDataProperty`） | `QL-FUNCTIONAL` |
//! | RL | `minCardinality > 0`（对象与数据） | `RL-MIN-CARDINALITY` |
//! | DL | 四类 DL 结构违规（non-simple/punning/互斥冲突/基数矛盾，来自 [`crate::check`]） | `DL-STRUCTURE` |
//!
//! 判定顺序 EL → QL → RL → DL → Full：命中更严格 profile 的禁令就降级。
//! 未声明 IRI（`ONTO-REF-001`）是**闭世界策略**，不是表达式能力问题，所以**不**把本体推出 DL
//! （口径见 [`crate::check::CheckKind::is_dl_structural`]）——否则一份没写 `Declaration` 的
//! EL 本体会被判成 Full，那是把两件事混成一件。
//!
//! # 明确未覆盖（自陈边界，别把本模块当成完整实现）
//!
//! OWL 2 Profiles 的原规范还有**方向相关**的规则（同一个构造在 sub/super 位置一个允许一个禁止，
//! 例如 QL 允许 `ObjectUnionOf` 出现在 `SubClassOf` 右侧）、`DataRange` 内部的精细限制、
//! `ObjectHasSelf`、`DisjointUnion` 的成员个数等。§19.5 把判定钉在上面这张表上，
//! 本模块**只实现这张表**，不假装覆盖全表；超出表的构造既不报违规也不声称合规。
//!
//! # profile 违规不是诊断（R2）
//!
//! [`ProfileViolation::rule`] 是规则 id（`EL-UNION` 这种），**不是** `ONTO-<族>-<序号>` 诊断码。
//! "属于 QL"不是错误，没有退出码；只有 `ONTO-*` 诊断才影响退出码（03 §2.3）。
//!
//! # 确定性（R4）
//!
//! 违规按 `(规则声明序, subject, feature, 说明)` 排序去重，遍历只用有序集合；
//! 同一本体两次判定**逐字段相同**。

use serde::{Deserialize, Serialize};

use crate::check::{check_report, walk_axiom_class_expressions};
use crate::model::{AxiomKind, ClassExpression, Ontology};

/// 输出里必须带的边界声明（`04 AC-27`：不得让"属于 EL"被读成"能推理"）。
pub const SCOPE_NOTICE: &str =
    "只判语法片段，不判蕴含：未做 tableau 分类、一致性求解、自动实例化（NG-01）；\
     「属于某 profile」不等于「该 profile 的推理机可安全使用」";

// ---------------------------------------------------------------------------
// profile
// ---------------------------------------------------------------------------

/// OWL 2 profile（`02 §19.5` 的取值域）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Profile {
    #[serde(rename = "EL")]
    El,
    #[serde(rename = "QL")]
    Ql,
    #[serde(rename = "RL")]
    Rl,
    #[serde(rename = "DL")]
    Dl,
    #[serde(rename = "Full")]
    Full,
}

impl Profile {
    /// 全部取值（由严到宽；判定顺序见模块文档）。
    pub const ALL: [Profile; 5] = [
        Profile::El,
        Profile::Ql,
        Profile::Rl,
        Profile::Dl,
        Profile::Full,
    ];

    /// 稳定名（`--json` 的 `profile` 值）。
    pub fn as_str(self) -> &'static str {
        match self {
            Profile::El => "EL",
            Profile::Ql => "QL",
            Profile::Rl => "RL",
            Profile::Dl => "DL",
            Profile::Full => "Full",
        }
    }

    /// 解析（大小写不敏感；CLI 的 `--profile` 参数用）。
    pub fn parse(value: &str) -> Option<Profile> {
        match value.trim().to_ascii_lowercase().as_str() {
            "el" => Some(Profile::El),
            "ql" => Some(Profile::Ql),
            "rl" => Some(Profile::Rl),
            "dl" => Some(Profile::Dl),
            "full" => Some(Profile::Full),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// 规则
// ---------------------------------------------------------------------------

/// 违规规则 id（**不是**诊断码，见模块文档）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Rule {
    #[serde(rename = "EL-UNION")]
    ElUnion,
    #[serde(rename = "EL-COMPLEMENT")]
    ElComplement,
    #[serde(rename = "EL-ALLVALUES")]
    ElAllValues,
    #[serde(rename = "EL-CARDINALITY")]
    ElCardinality,
    #[serde(rename = "QL-CARDINALITY")]
    QlCardinality,
    #[serde(rename = "QL-FUNCTIONAL")]
    QlFunctional,
    #[serde(rename = "RL-MIN-CARDINALITY")]
    RlMinCardinality,
    #[serde(rename = "DL-STRUCTURE")]
    DlStructure,
}

impl Rule {
    /// 稳定 id。
    pub fn as_str(self) -> &'static str {
        match self {
            Rule::ElUnion => "EL-UNION",
            Rule::ElComplement => "EL-COMPLEMENT",
            Rule::ElAllValues => "EL-ALLVALUES",
            Rule::ElCardinality => "EL-CARDINALITY",
            Rule::QlCardinality => "QL-CARDINALITY",
            Rule::QlFunctional => "QL-FUNCTIONAL",
            Rule::RlMinCardinality => "RL-MIN-CARDINALITY",
            Rule::DlStructure => "DL-STRUCTURE",
        }
    }

    /// 该规则禁止的是哪个 profile 的语法。
    pub fn profile(self) -> Profile {
        match self {
            Rule::ElUnion | Rule::ElComplement | Rule::ElAllValues | Rule::ElCardinality => {
                Profile::El
            }
            Rule::QlCardinality | Rule::QlFunctional => Profile::Ql,
            Rule::RlMinCardinality => Profile::Rl,
            Rule::DlStructure => Profile::Dl,
        }
    }
}

/// 一条 profile 违规（是**分类结论的数据**，不是诊断）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileViolation {
    /// 规则 id（如 `EL-UNION`）；不是 `ONTO-*` 诊断码。
    pub rule: Rule,
    /// 该规则所属 profile。
    pub profile: Profile,
    /// 被禁止的语法特征（Functional Syntax 关键字或检查类别名）。
    pub feature: String,
    /// 人读说明。
    pub message: String,
    /// 涉及的主体 IRI（能点名时点名）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

// ---------------------------------------------------------------------------
// 报告
// ---------------------------------------------------------------------------

/// profile 判定报告 = `{profile, violations, scope_notice}`（§19.5 的输出形状）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileReport {
    /// 判定结果（由严到宽取第一个不命中的 profile）。
    pub profile: Profile,
    /// 全部命中的禁令，按 `(规则声明序, subject, feature, 说明)` 排序去重。
    pub violations: Vec<ProfileViolation>,
    /// 边界声明：**只判语法，不判蕴含**（AC-27 要求出现在输出里）。
    pub scope_notice: String,
}

impl ProfileReport {
    /// 是否满足某个 profile 的语法片段。
    ///
    /// `EL`/`QL`/`RL` 都要求**同时**没有 DL 结构违规（DL 是它们的外延）；
    /// `DL` 只看 `DL-STRUCTURE`；`Full` 永远为真（Full 就是"其余全部"）。
    pub fn compliant_with(&self, profile: Profile) -> bool {
        let dl_structure = self.violations.iter().any(|v| v.profile == Profile::Dl);
        match profile {
            Profile::Full => true,
            Profile::Dl => !dl_structure,
            other => !dl_structure && !self.violations.iter().any(|v| v.profile == other),
        }
    }

    /// 某 profile 的全部违规。
    pub fn violations_for(&self, profile: Profile) -> Vec<&ProfileViolation> {
        self.violations
            .iter()
            .filter(|v| v.profile == profile)
            .collect()
    }

    /// 某规则是否命中。
    pub fn has_rule(&self, rule: Rule) -> bool {
        self.violations.iter().any(|v| v.rule == rule)
    }

    /// 命中的规则 id（有序）。
    pub fn rules(&self) -> Vec<Rule> {
        let mut rules: Vec<Rule> = self.violations.iter().map(|v| v.rule).collect();
        rules.sort();
        rules.dedup();
        rules
    }
}

// ---------------------------------------------------------------------------
// 主入口
// ---------------------------------------------------------------------------

/// 判定 profile（完整报告）。
pub fn profile(onto: &Ontology) -> ProfileReport {
    let mut violations: Vec<ProfileViolation> = Vec::new();

    for axiom in &onto.axioms {
        // 公理级的语法特征。
        match &axiom.kind {
            AxiomKind::FunctionalObjectProperty(property) => violations.push(ProfileViolation {
                rule: Rule::QlFunctional,
                profile: Profile::Ql,
                feature: "FunctionalObjectProperty".to_string(),
                message: "QL 不允许函数性对象属性".to_string(),
                subject: Some(property.iri().to_string()),
            }),
            AxiomKind::FunctionalDataProperty(property) => violations.push(ProfileViolation {
                rule: Rule::QlFunctional,
                profile: Profile::Ql,
                feature: "FunctionalDataProperty".to_string(),
                message: "QL 不允许函数性数据属性".to_string(),
                subject: Some(property.clone()),
            }),
            _ => {}
        }

        // 类表达式里的语法特征（含嵌套）。
        walk_axiom_class_expressions(axiom, &mut |expr| {
            for (rule, feature, message) in class_expression_rules(expr) {
                violations.push(ProfileViolation {
                    rule,
                    profile: rule.profile(),
                    feature: feature.to_string(),
                    message: message.to_string(),
                    subject: None,
                });
            }
        });
    }

    // DL 结构违规（来自 check，只取"表达式能力"那四类，不含闭世界的未声明 IRI）。
    for violation in check_report(onto)
        .violations
        .iter()
        .filter(|v| v.kind.is_dl_structural())
    {
        violations.push(ProfileViolation {
            rule: Rule::DlStructure,
            profile: Profile::Dl,
            feature: violation.kind.as_str().to_string(),
            message: violation.diagnostic.message.clone(),
            subject: violation.diagnostic.subject.clone(),
        });
    }

    violations.sort_by(|a, b| {
        (a.rule, &a.subject, &a.feature, &a.message).cmp(&(
            b.rule,
            &b.subject,
            &b.feature,
            &b.message,
        ))
    });
    violations.dedup();

    // 由严到宽：取第一个"语法片段成立"的 profile。
    // DL 结构违规会把本体排除在 EL/QL/RL 之外（DL 是它们的外延），所以先算这一个开关。
    let dl_structure = violations.iter().any(|v| v.profile == Profile::Dl);
    let clear = |target: Profile| {
        !dl_structure && !violations.iter().any(|v| v.profile == target)
    };
    let verdict = if clear(Profile::El) {
        Profile::El
    } else if clear(Profile::Ql) {
        Profile::Ql
    } else if clear(Profile::Rl) {
        Profile::Rl
    } else if !dl_structure {
        Profile::Dl
    } else {
        Profile::Full
    };

    ProfileReport {
        profile: verdict,
        violations,
        scope_notice: SCOPE_NOTICE.to_string(),
    }
}

/// 只取判定结果（`onto owl profile` 的人类可读输出用）。
pub fn profile_of(onto: &Ontology) -> Profile {
    profile(onto).profile
}

/// 一个类表达式节点上命中的规则 `(规则, 特征, 说明)`。
fn class_expression_rules(expr: &ClassExpression) -> Vec<(Rule, &'static str, &'static str)> {
    match expr {
        ClassExpression::ObjectUnionOf(_) => {
            vec![(Rule::ElUnion, "ObjectUnionOf", "EL 不允许并（ObjectUnionOf）")]
        }
        ClassExpression::ObjectComplementOf(_) => vec![(
            Rule::ElComplement,
            "ObjectComplementOf",
            "EL 不允许补（ObjectComplementOf）",
        )],
        ClassExpression::ObjectAllValuesFrom(..) => vec![(
            Rule::ElAllValues,
            "ObjectAllValuesFrom",
            "EL 不允许全称限制（ObjectAllValuesFrom）",
        )],
        ClassExpression::DataAllValuesFrom(..) => vec![(
            Rule::ElAllValues,
            "DataAllValuesFrom",
            "EL 不允许数据全称限制（DataAllValuesFrom）",
        )],
        // 基数：EL 与 QL 都禁；RL 只禁 minCardinality > 0。
        ClassExpression::ObjectMinCardinality { n, .. } => {
            let mut rules = vec![
                (
                    Rule::ElCardinality,
                    "ObjectMinCardinality",
                    "EL 不允许基数限制（ObjectMinCardinality）",
                ),
                (
                    Rule::QlCardinality,
                    "ObjectMinCardinality",
                    "QL 不允许基数限制（ObjectMinCardinality）",
                ),
            ];
            if *n > 0 {
                rules.push((
                    Rule::RlMinCardinality,
                    "ObjectMinCardinality",
                    "RL 不允许 minCardinality > 0（ObjectMinCardinality）",
                ));
            }
            rules
        }
        ClassExpression::DataMinCardinality { n, .. } => {
            let mut rules = vec![
                (
                    Rule::ElCardinality,
                    "DataMinCardinality",
                    "EL 不允许基数限制（DataMinCardinality）",
                ),
                (
                    Rule::QlCardinality,
                    "DataMinCardinality",
                    "QL 不允许基数限制（DataMinCardinality）",
                ),
            ];
            if *n > 0 {
                rules.push((
                    Rule::RlMinCardinality,
                    "DataMinCardinality",
                    "RL 不允许 minCardinality > 0（DataMinCardinality）",
                ));
            }
            rules
        }
        ClassExpression::ObjectMaxCardinality { .. } => vec![
            (
                Rule::ElCardinality,
                "ObjectMaxCardinality",
                "EL 不允许基数限制（ObjectMaxCardinality）",
            ),
            (
                Rule::QlCardinality,
                "ObjectMaxCardinality",
                "QL 不允许基数限制（ObjectMaxCardinality）",
            ),
        ],
        ClassExpression::ObjectExactCardinality { .. } => vec![
            (
                Rule::ElCardinality,
                "ObjectExactCardinality",
                "EL 不允许基数限制（ObjectExactCardinality）",
            ),
            (
                Rule::QlCardinality,
                "ObjectExactCardinality",
                "QL 不允许基数限制（ObjectExactCardinality）",
            ),
        ],
        ClassExpression::DataMaxCardinality { .. } => vec![
            (
                Rule::ElCardinality,
                "DataMaxCardinality",
                "EL 不允许基数限制（DataMaxCardinality）",
            ),
            (
                Rule::QlCardinality,
                "DataMaxCardinality",
                "QL 不允许基数限制（DataMaxCardinality）",
            ),
        ],
        ClassExpression::DataExactCardinality { .. } => vec![
            (
                Rule::ElCardinality,
                "DataExactCardinality",
                "EL 不允许基数限制（DataExactCardinality）",
            ),
            (
                Rule::QlCardinality,
                "DataExactCardinality",
                "QL 不允许基数限制（DataExactCardinality）",
            ),
        ],
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::CheckKind;
    use crate::model::{
        Axiom, AxiomKind, ClassExpression, Entity, EntityKind, Ontology, PropertyExpression,
    };

    const A: &str = "http://e/A";
    const B: &str = "http://e/B";
    const C: &str = "http://e/C";
    const I: &str = "http://e/i";
    const P: &str = "http://e/p";

    fn class(iri: &str) -> ClassExpression {
        ClassExpression::atomic(iri)
    }

    fn prop(iri: &str) -> PropertyExpression {
        PropertyExpression::ObjectProperty(iri.to_string())
    }

    fn onto(axioms: Vec<AxiomKind>) -> Ontology {
        let mut ontology = Ontology::new("http://e/onto");
        ontology.axioms = axioms.into_iter().map(Axiom::new).collect();
        ontology
    }

    fn declaration(iri: &str, kind: EntityKind) -> AxiomKind {
        AxiomKind::Declaration(match kind {
            EntityKind::Class => Entity::Class(iri.to_string()),
            EntityKind::ObjectProperty => Entity::ObjectProperty(iri.to_string()),
            EntityKind::DataProperty => Entity::DataProperty(iri.to_string()),
            EntityKind::AnnotationProperty => Entity::AnnotationProperty(iri.to_string()),
            EntityKind::NamedIndividual => Entity::NamedIndividual(iri.to_string()),
            EntityKind::Datatype => Entity::Datatype(iri.to_string()),
        })
    }

    #[test]
    fn el_ontology_is_el() {
        let model = onto(vec![
            declaration(A, EntityKind::Class),
            declaration(B, EntityKind::Class),
            declaration(P, EntityKind::ObjectProperty),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectSomeValuesFrom(prop(P), Box::new(class(B))),
            ),
        ]);
        let report = profile(&model);
        assert_eq!(report.profile, Profile::El);
        assert!(report.violations.is_empty(), "{report:?}");
        assert!(report.compliant_with(Profile::El));
    }

    #[test]
    fn union_makes_it_ql_but_not_el() {
        let model = onto(vec![
            declaration(A, EntityKind::Class),
            declaration(B, EntityKind::Class),
            declaration(C, EntityKind::Class),
            AxiomKind::SubClassOf(class(A), ClassExpression::ObjectUnionOf(vec![class(B), class(C)])),
        ]);
        let report = profile(&model);
        assert_eq!(report.profile, Profile::Ql);
        assert!(report.has_rule(Rule::ElUnion));
        assert!(!report.compliant_with(Profile::El));
        assert!(report.compliant_with(Profile::Ql));
        assert_eq!(report.violations_for(Profile::El).len(), 1);
    }

    #[test]
    fn functional_property_with_zero_min_cardinality_is_rl() {
        // EL: 有基数 → 红；QL: 有基数 + 函数性 → 红；RL: min 0 不算 > 0 → 绿。
        let model = onto(vec![
            declaration(A, EntityKind::Class),
            declaration(P, EntityKind::ObjectProperty),
            AxiomKind::FunctionalObjectProperty(prop(P)),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectMinCardinality {
                    n: 0,
                    property: prop(P),
                    filler: None,
                },
            ),
        ]);
        let report = profile(&model);
        assert_eq!(report.profile, Profile::Rl, "{report:?}");
        assert!(report.has_rule(Rule::QlFunctional));
        assert!(report.has_rule(Rule::QlCardinality));
        assert!(!report.has_rule(Rule::RlMinCardinality), "min=0 不在 RL 禁令内");
    }

    #[test]
    fn union_plus_cardinality_without_structural_violation_is_dl() {
        let model = onto(vec![
            declaration(A, EntityKind::Class),
            declaration(B, EntityKind::Class),
            declaration(C, EntityKind::Class),
            declaration(P, EntityKind::ObjectProperty),
            AxiomKind::SubClassOf(class(A), ClassExpression::ObjectUnionOf(vec![class(B), class(C)])),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectMinCardinality {
                    n: 1,
                    property: prop(P),
                    filler: None,
                },
            ),
        ]);
        let report = profile(&model);
        assert_eq!(report.profile, Profile::Dl, "{report:?}");
        assert!(!report.has_rule(Rule::DlStructure));
        assert!(report.compliant_with(Profile::Dl));
    }

    #[test]
    fn punning_puts_it_outside_dl() {
        let model = onto(vec![
            declaration(A, EntityKind::Class),
            declaration(A, EntityKind::NamedIndividual),
            AxiomKind::ClassAssertion(class(A), I.to_string()),
        ]);
        let report = profile(&model);
        assert_eq!(report.profile, Profile::Full, "{report:?}");
        assert!(report.has_rule(Rule::DlStructure));
        assert!(report
            .violations_for(Profile::Dl)
            .iter()
            .any(|v| v.feature == CheckKind::Punning.as_str()));
    }

    #[test]
    fn undeclared_iri_alone_never_changes_the_profile() {
        // 闭世界策略不是表达力问题：缺 Declaration 不许把任何本体推到 Full。
        let model = onto(vec![
            declaration(A, EntityKind::Class),
            AxiomKind::SubClassOf(class(A), class("http://e/Ghost")),
        ]);
        let report = profile(&model);
        assert_eq!(report.profile, Profile::El, "{report:?}");
        assert!(!report.has_rule(Rule::DlStructure));
        assert!(!report.violations_for(Profile::Dl).iter().any(|v| v.feature == "undeclared-iri"));
    }

    #[test]
    fn every_report_carries_the_no_entailment_notice() {
        let model = onto(vec![declaration(A, EntityKind::Class)]);
        let report = profile(&model);
        assert!(report.scope_notice.contains("只判语法"));
        assert!(report.scope_notice.contains("不判蕴含"));
        assert!(report.scope_notice.contains("NG-01"));

        let json = serde_json::to_string(&report).expect("可序列化");
        assert!(json.contains("\"scope_notice\""), "{json}");
        assert!(json.contains("不判蕴含"), "{json}");
        assert!(json.contains("\"profile\":\"EL\""), "{json}");
        // 不许出现"能推理"这类越界措辞。
        assert!(!json.contains("可推理"), "{json}");
    }

    #[test]
    fn profile_is_deterministic() {
        let model = onto(vec![
            declaration(A, EntityKind::Class),
            declaration(B, EntityKind::Class),
            declaration(C, EntityKind::Class),
            declaration(P, EntityKind::ObjectProperty),
            AxiomKind::FunctionalObjectProperty(prop(P)),
            AxiomKind::SubClassOf(class(A), ClassExpression::ObjectUnionOf(vec![class(B), class(C)])),
            AxiomKind::SubClassOf(
                class(A),
                ClassExpression::ObjectMinCardinality {
                    n: 2,
                    property: prop(P),
                    filler: None,
                },
            ),
        ]);
        assert_eq!(profile(&model), profile(&model), "两次判定必须相同（R4）");
    }

    #[test]
    fn profile_names_roundtrip_and_serialize_as_contract_strings() {
        for (value, expected) in [
            ("EL", Profile::El),
            ("ql", Profile::Ql),
            ("RL", Profile::Rl),
            ("Dl", Profile::Dl),
            ("Full", Profile::Full),
        ] {
            assert_eq!(Profile::parse(value), Some(expected));
            assert_eq!(serde_json::to_string(&expected).unwrap(), format!("\"{}\"", expected.as_str()));
        }
        assert_eq!(Profile::parse("OWL"), None);
        assert_eq!(Profile::ALL.len(), 5);
    }
}
