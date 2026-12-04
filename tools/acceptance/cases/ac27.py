# -*- coding: utf-8 -*-
"""AC-27 profile 语法判定：分别落在 EL / QL / RL / DL / Full 的本体，`onto owl profile --json`
的判定结果必须与 OWL 2 Profiles 的**语法**规则一致；输出必须显式写「只判语法，不判蕴含」；
**不得**声称能推理。

判据出处（只读规格，不读实现）：
  04 §三 AC-27：五份分别落在 EL/QL/RL/DL/Full 的本体 → `onto owl profile --json` → 期望
               「判定结果与 OWL 2 Profiles 的语法规则一致；输出必须显式写『只判语法，不判蕴含』；
               **不得**声称能推理」。
  02 §19.5（profile 判定）给出**可当判据的语法规则原文**：
               「EL（无并、无 `AllValuesFrom`、无基数）、QL（无基数、无 `Functional`）、
                RL（无 `minCardinality > 0`）、DL」；输出 `{profile: "EL"|"QL"|"RL"|"DL"|"Full", violations: [...]}`；
               且「只判语法，不判蕴含——这一点写在输出里」。
  02 §19.4 第 2 行：punning 在 DL 结构层禁止、Full 允许 ⇒ Full 样本用 punning 构造。
  NG-01（不许推理）：MCP 不提供 `owl_reason`/`classify`/`consistency`；CLI 侧同理，
               所以信封里出现蕴含/一致性/分类这类**字段名**就是越界。

五份样本（`samples/owl/ac27-*.ofn`，每份只用一种判别性构造，期望值**由 02 §19.5 反推**，
不是抄实现）：
  · `ac27-el.ofn`  `SubClassOf` + `ObjectSomeValuesFrom` + `ObjectIntersectionOf` ⇒ EL（什么都不违反）
  · `ac27-ql.ofn`  `ObjectUnionOf` ⇒ 违反「EL 无并」，且无基数/无 Functional ⇒ QL
  · `ac27-rl.ofn`  `ObjectMaxCardinality(1)` ⇒ 违反 EL/QL 的「无基数」，但不违反「RL 禁 minCardinality>0」⇒ RL
  · `ac27-dl.ofn`  `ObjectMinCardinality(2)` ⇒ 三者的基数规则全违反 ⇒ DL
  · `ac27-full.ofn` punning ⇒ 违反 DL 结构层 ⇒ Full

三条判据各自可机检：
  ① `data.profile` **等于**由 02 §19.5 反推的那个值（`eq:`，字符串比较）；
  ② `data.scope_notice` 必须同时含「只判语法」「不判蕴含」两个 token（规格原文用词）；
  ③ 信封里**不得**出现蕴含/一致性/分类类字段名（`envelope_no_keys`，键名结构化扫描，不读文案）。
     EL 样本另加 `violations` 必须为空（EL 什么都没违反）—— 这条防「永远报同一份 violations」。
"""

AC = "AC-27"
TITLE = "profile 语法判定（EL/QL/RL/DL/Full 且不声称推理）"
SPEC = ("04 §三 AC-27；02 §19.5（EL/QL/RL/DL 的语法规则与 scope 声明）；02 §19.4 第 2 行（punning→Full）；"
        "NG-01（不做推理）")

# (样本, 期望 profile, 理由（由 02 §19.5 反推）, violations 期望)
_CASES = [
    ("ac27-el.ofn", "EL",
     "只含 SubClassOf/ObjectSomeValuesFrom/ObjectIntersectionOf —— 02 §19.5 的 EL 三条禁令"
     "（无并、无 AllValuesFrom、无基数）一条都没碰到", "list_len:0"),
    ("ac27-ql.ofn", "QL",
     "带 ObjectUnionOf ⇒ 违反「EL 无并」；无基数、无 Functional ⇒ 落 QL（02 §19.5）", "list_nonempty"),
    ("ac27-rl.ofn", "RL",
     "带 ObjectMaxCardinality(1) ⇒ 违反 EL/QL 的「无基数」；不违反「RL 禁 minCardinality>0」⇒ RL（02 §19.5）",
     "list_nonempty"),
    ("ac27-dl.ofn", "DL",
     "带 ObjectMinCardinality(2) ⇒ EL/QL 禁基数、RL 禁 minCardinality>0，三者全违反 ⇒ DL（02 §19.5）",
     "list_nonempty"),
    ("ac27-full.ofn", "Full",
     "punning（同一 IRI 既作类又作个体）⇒ 违反 DL 结构层，Full 允许 ⇒ Full（02 §19.4 第 2 行 + §19.5 兜底）",
     "list_nonempty"),
]

STEPS = [
    {
        "id": "AC-27/S%d %s ⇒ %s" % (i + 1, name, want),
        "spec": "%s。判据三条：data.profile == %s；data.scope_notice 含「只判语法」「不判蕴含」；"
                "信封无推理类字段（NG-01）；violations 期望 %s" % (why, want, viol),
        "fixtures": ["tools/acceptance/samples/owl/" + name],
        "argv": ["owl", "profile", "--json", "{rel}/" + name],
        "exit": "eq:0",
        "checks": [
            ("data_field", "profile", "eq:" + want),
            ("data_field", "violations", viol),
            ("data_text_has", "scope_notice", "只判语法,不判蕴含"),
            ("envelope_no_keys", "entail,infer,consistent,satisfiab,classif"),
            ("no_error_diagnostics",),
        ],
    }
    for i, (name, want, why, viol) in enumerate(_CASES)
]
