# -*- coding: utf-8 -*-
"""AC-02 悬空引用必须报 ONTO-REF-001，并指出源实体、缺失目标与源位置。

判据出处：
  01 七、AC-02：报 ONTO-REF-001，指出源实体、缺失目标和源位置。
  04 三、AC-02：退出码 1；ONTO-REF-001；subject 为源实体；诊断含缺失目标标识与 span（源位置）；
               hint 指出修复方向。
  03 §4：ONTO-REF-001 默认级别 error ⇒ 退出码 1（03 §2.3）。
  03 §3.2：诊断对象字段 code/severity/message/span/subject/hint。
"""

AC = "AC-02"
TITLE = "悬空引用"
SPEC = "01 §七 AC-02；04 §三 AC-02；03 §2.3；03 §3.2"

STEPS = [
    {
        "id": "AC-02/S1",
        "spec": "validate --json 于 D1 指向不存在的 ST9：exit=1、ONTO-REF-001、"
                "subject 指向源实体 D1、span 指向源位置、hint 给出修复方向、message 含缺失目标 ST9",
        "fixtures": ["tests/fixtures/invalid/dangling-ref.onto"],
        "argv": ["validate", "--json", "tests/fixtures/invalid/dangling-ref.onto"],
        "exit": "eq:1",
        "checks": [
            ("code_present", "ONTO-REF-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_field", "ONTO-REF-001", "severity", "eq:error"),
            # 04：subject 为源实体。不断言 ID 的具体格式（pv:Device/D1 与 D1.station 都合规），只要求指到 D1。
            ("subject_contains", "ONTO-REF-001", "D1"),
            ("diag_field", "ONTO-REF-001", "span.file", "contains:dangling-ref.onto"),
            ("diag_field", "ONTO-REF-001", "span.line", "int_pos"),
            ("diag_field", "ONTO-REF-001", "span.column", "int_pos"),
            ("diag_field", "ONTO-REF-001", "hint", "str_nonempty"),
            # 04：诊断含缺失目标标识；该 fixture 缺失的目标是 ST9。
            ("diag_field", "ONTO-REF-001", "message", "contains:ST9"),
        ],
    },
]
