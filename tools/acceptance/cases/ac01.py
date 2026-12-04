# -*- coding: utf-8 -*-
"""AC-01 解析错误必须带文件名+行号+列号与稳定码。

判据出处（只读规格，不读实现）：
  01 七、AC-01：退出码非 0，诊断含文件名、行号、列号、稳定错误码。
  04 三、AC-01：运行 `onto eval --json`；退出码非 0；诊断含 ONTO-PARSE-001、文件名、行号、列号。
  03 §2.3：退出码 1 = 有 error 级诊断（2 用法错误 / 3 内部 / 4 冲突 / 5 安全IO 均不算本条通过）。
  03 §3.1/§3.2：--json 输出单个信封，诊断在 diagnostics[]，位置在 span.file/line/column。
"""

AC = "AC-01"
TITLE = "解析错误定位"
SPEC = "01 §七 AC-01；04 §三 AC-01；03 §2.3 退出码；03 §3.1/§3.2 信封与诊断对象"

STEPS = [
    {
        "id": "AC-01/S1",
        "spec": "eval --json 于含语法错误的模型：exit 非 0（error 级诊断 ⇒ 03 §2.3 的 1）、"
                "ONTO-PARSE-001、span.file/line/column 均给出",
        "fixtures": ["tests/fixtures/invalid/parse-error.onto"],
        "argv": ["eval", "--json", "tests/fixtures/invalid/parse-error.onto"],
        "exit": "nonzero",
        "checks": [
            ("code_present", "ONTO-PARSE-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_field", "ONTO-PARSE-001", "severity", "eq:error"),
            ("diag_field", "ONTO-PARSE-001", "span.file", "contains:parse-error.onto"),
            ("diag_field", "ONTO-PARSE-001", "span.line", "int_pos"),
            ("diag_field", "ONTO-PARSE-001", "span.column", "int_pos"),
        ],
    },
]
