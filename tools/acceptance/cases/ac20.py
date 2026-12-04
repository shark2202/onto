# -*- coding: utf-8 -*-
"""AC-20 `unique` 约束两实体同值 ⇒ ONTO-KEY-001，message 列出**两个**冲突实体标识与相同取值。

判据出处：
  04 §三 AC-20：退出码 1；`ONTO-KEY-001`(error)；message 列出**两个**冲突实体标识与相同取值。
  02 §5.1：唯一性类错误码 = `ONTO-KEY-001`；03 §四 该码默认 error ⇒ 03 §2.3 退出码 1。
  02 §4.2：`unique <field>` 是 v1 **实现**的谓词。
  fixtures：`tests/fixtures/invalid/unique.onto`（@fixtures #265 交付：ST-001 与 ST-002 的 region 同为「福建」）。

机读形状（brief #266 明文要求：AC-20 必须能机检**两个**冲突实体标识与相同取值）：
  · message 必须**同时**含两个实体标识（`ST-001`、`ST-002`）与相同取值（`福建`），
    且三者出现在**同一条** message 里 —— 「两条各报一个」不算「列出两个冲突实体」（那是把
    「谁和谁冲突」这一事实丢掉了，读诊断的人得自己拼）。
  · `subject` 指向**某一个**冲突实体即可（04 §三只要求列出两个标识，没规定 subject 取首/末个），
    故限定在 {ST-001, ST-002} 两个合法值上，而不是写死第一个。

自陈边界（如实）：
  · 不判 message 措辞（「取值相同」「冲突」这类话术属自由文本）。
  · 不判 hint。
  · 只约束 error 级码集合。
  · 不判「哪一对」之外的多冲突聚合行为：fixture 只有一个冲突对，判不到多个冲突对的合并策略。
"""

AC = "AC-20"
TITLE = "unique 约束两实体同值"
SPEC = "01 §七（约束系统）；02 §4.2/§5.1；03 §2.3/§3.1/§四；04 §三 AC-20；05 Q-18"

CONFLICT_IDS = ["uniq:Station/ST-001", "uniq:Station/ST-002"]
SHARED_VALUE = "福建"

STEPS = [
    {
        "id": "AC-20/S1",
        "spec": "validate --json 于两实体 unique 字段同值：exit=1、ONTO-KEY-001(error)、"
                "subject 指向冲突实体之一、同一条 message 列出两个实体标识与相同取值",
        "fixtures": ["tests/fixtures/invalid/unique.onto"],
        "argv": ["validate", "--json", "{rel}/unique.onto"],
        "exit": "eq:1",
        "checks": [
            ("code_present", "ONTO-KEY-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_field", "ONTO-KEY-001", "severity", "eq:error"),
            ("error_codes_subset_of", ["ONTO-KEY-001"]),
            # 两个冲突实体标识 + 相同取值，同一条 message（这是本 AC 的核心机读形状）
            ("diag_message", {"code": "ONTO-KEY-001",
                              "subject": CONFLICT_IDS,
                              "ids": ["ST-001", "ST-002", SHARED_VALUE]}),
            ("diagnostics_stable",),
        ],
    },
]
