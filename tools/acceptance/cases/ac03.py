# -*- coding: utf-8 -*-
"""AC-03 基数冲突必须报 ONTO-CARD-001，并列出冲突实例与基数要求。

判据出处：
  01 七、AC-03：报 ONTO-CARD-001，列出冲突实例。
  04 三、AC-03：退出码 1；ONTO-CARD-001；列出冲突实例与基数要求。
  03 §4：ONTO-CARD-001 默认 error ⇒ 退出码 1（03 §2.3）。
  03 §3.2 示例即 CARD-001：message 写"基数要求 1..1，实际为 2"、subject 指向冲突实例、hint 给修法。
"""

AC = "AC-03"
TITLE = "基数冲突"
SPEC = "01 §七 AC-03；04 §三 AC-03；03 §2.3；03 §3.2（CARD-001 示例）"

STEPS = [
    {
        "id": "AC-03/S1",
        "spec": "validate --json 于一对一关系出现两个目标/两个源：exit=1、ONTO-CARD-001、"
                "subject 指向冲突实例、诊断写明基数要求（n..m）",
        "fixtures": ["tests/fixtures/invalid/cardinality.onto"],
        "argv": ["validate", "--json", "tests/fixtures/invalid/cardinality.onto"],
        "exit": "eq:1",
        "checks": [
            ("code_present", "ONTO-CARD-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_field", "ONTO-CARD-001", "severity", "eq:error"),
            ("diag_field", "ONTO-CARD-001", "subject", "str_nonempty"),
            ("cardinality_stated", "ONTO-CARD-001"),
        ],
    },
]
