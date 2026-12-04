# -*- coding: utf-8 -*-
"""AC-15 同一类错误在不同命令中报同一码；错误码表与实现一致；未知错误不伪装成已知码。

判据出处：
  01 七、AC-15：同一类错误在不同命令中返回同一错误码；错误码表与实现一致，未知错误不得伪装成已知码。
  04 三、AC-15：同一类错误在不同命令中触发；错误码一致；错误码表与实现一致；未知错误不伪装成已知码。
  03 §4：错误码只增不改；表内 24 个码是唯一合法集合（本检查器运行时从 03 §四 解析，不手抄）。
  03 §8：`onto spec --json` 是语言与诊断码的机器可读来源 —— "码表与实现一致"的机读准绳。
  03 §2.3：两个族都是 error 级 ⇒ 三条命令退出码均为 1。

样本 tests/fixtures/invalid/multi-code.onto 的契约（tests/fixtures/README.md）：
  同时含 ONTO-REF-001（悬空引用）与 ONTO-TYPE-001（类型不符），两族都不影响解析。
  因此三条命令都必须报出这两个码 —— 这就是"同一类错误在不同命令中码一致"的可判定形式。
"""

AC = "AC-15"
TITLE = "诊断码跨命令一致"
SPEC = "01 §七 AC-15；04 §三 AC-15；03 §4 码表；03 §8 spec --json；03 §2.3"

_CORE = [
    ("code_present", "ONTO-REF-001"),
    ("code_present", "ONTO-TYPE-001"),
    ("all_codes_known",),      # 任何码必须在 03 §4 表内 ⇒ 未知错误未伪装成已知码
    ("no_internal",),          # 已知错误不得落到 ONTO-INTERNAL-001
]

STEPS = [
    {
        "id": "AC-15/S1 eval",
        "spec": "eval --json 于 multi-code.onto：exit=1，同时报 REF-001 与 TYPE-001，无 PARSE 级联、无未知码",
        "fixtures": ["tests/fixtures/invalid/multi-code.onto"],
        "argv": ["eval", "--json", "tests/fixtures/invalid/multi-code.onto"],
        "exit": "eq:1",
        "checks": list(_CORE),
    },
    {
        "id": "AC-15/S2 validate",
        "spec": "validate --json 于同一文件：exit=1，报出**同一组**核心码（跨命令一致）",
        "fixtures": ["tests/fixtures/invalid/multi-code.onto"],
        "argv": ["validate", "--json", "tests/fixtures/invalid/multi-code.onto"],
        "exit": "eq:1",
        "checks": list(_CORE),
    },
    {
        "id": "AC-15/S3 lint",
        "spec": "lint --json 于同一文件：exit=1，报出**同一组**核心码（跨命令一致）",
        "fixtures": ["tests/fixtures/invalid/multi-code.onto"],
        "argv": ["lint", "--json", "tests/fixtures/invalid/multi-code.onto"],
        "exit": "eq:1",
        "checks": list(_CORE),
    },
    {
        "id": "AC-15/S4 码表一致",
        "spec": "onto spec --json：exit=0，且必须列出前面三条命令**实际报出**的每一个码"
                "（03 §8：spec 是机读准绳 ⇒ 码表与实现一致）",
        "argv": ["spec", "--json"],
        "exit": "eq:0",
        "checks": [
            ("spec_contains_codes",),
            ("all_codes_known",),
        ],
    },
]
