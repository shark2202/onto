# -*- coding: utf-8 -*-
"""AC-05 已验证但无证据的断言必须报 ONTO-EVID-001；补上证据后不再报。

判据出处：
  01 七、AC-05：报 ONTO-EVID-001；补上证据后不再报。
  04 三、AC-05：运行 `onto lint --json`；ONTO-EVID-001；补上证据后同一命令不再报该码。
  03 §4：ONTO-EVID-001 默认 error ⇒ 红样本退出码 1（03 §2.3）。
  03 §3.2：subject 指向主体（此处断言 A1）。
  绿样本只约束"该码不出现"，不约束退出码 —— 规格没有说绿样本必须 exit=0
  （fixture 注释亦标明可能有信息类诊断）。
"""

AC = "AC-05"
TITLE = "证据缺失（红/绿对照）"
SPEC = "01 §七 AC-05；04 §三 AC-05；03 §4；03 §2.3；03 §3.2"

STEPS = [
    {
        "id": "AC-05/S1 红",
        "spec": "lint --json 于 verified 但无 @evidence 的断言：exit=1、ONTO-EVID-001、subject 指向 A1",
        "fixtures": ["tests/fixtures/invalid/missing-evidence.onto"],
        "argv": ["lint", "--json", "tests/fixtures/invalid/missing-evidence.onto"],
        "exit": "eq:1",
        "checks": [
            ("code_present", "ONTO-EVID-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_field", "ONTO-EVID-001", "severity", "eq:error"),
            ("subject_contains", "ONTO-EVID-001", "A1"),
        ],
    },
    {
        "id": "AC-05/S2 绿",
        "spec": "同一命令跑补上 @evidence 的样本：ONTO-EVID-001 必须不出现（退出码不约束）",
        "fixtures": ["tests/fixtures/valid/evidence-ok.onto"],
        "argv": ["lint", "--json", "tests/fixtures/valid/evidence-ok.onto"],
        "exit": "any",
        "checks": [
            ("code_absent", "ONTO-EVID-001"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
]
