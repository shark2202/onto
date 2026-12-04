# -*- coding: utf-8 -*-
"""AC-19 `require` 约束缺字段 ⇒ ONTO-TYPE-001，subject 指该实体，message 含约束名与字段名。

判据出处：
  04 §三 AC-19：退出码 1；`ONTO-TYPE-001`(error)；`subject` 指该实体；message 含约束名与字段名。
  02 §4.2：`require <field>` 是 v1 **实现**的谓词（不是「v1 不开」的那四个）。
  02 §5.1：存在性/类型类错误码 = `ONTO-TYPE-001`；03 §四 该码默认 error ⇒ 03 §2.3 退出码 1。
  fixtures：`tests/fixtures/invalid/require.onto`（@fixtures #265 交付，实体 D1 缺 `capacity`）。

机读形状（brief #266：「三条用例的机读形状要齐」）：
  · `subject` —— 结构化字段（03 §3.1），等值比较，不从 message 猜。
  · message —— 只认**稳定 token**：约束名 `must_have_capacity` 与字段名 `capacity`，
    两者都必须出现，且按标识符边界匹配（见 check.py 的 `chk_diag_message`）。
    边界是为了堵空对空：`capacity` 是 `must_have_capacity` 的子串，用 `in` 会把
    「只报约束名、没报字段名」判成绿。

自陈边界（如实）：
  · 不判 message 的措辞/语序（04 只说「含」，那是 token 级事实）。
  · 不判 `hint` 内容 —— 03 §3.2 只说 hint 给修复方向，04 §三 AC-19 没有这一项；判了就是自造判据。
  · 只约束 **error 级**码集合（03 §2.3：退出码 1 由 error 决定）；warning/info 不多判。
"""

AC = "AC-19"
TITLE = "require 约束缺失字段"
SPEC = "01 §七（约束系统）；02 §4.2/§5.1；03 §2.3/§3.1/§四；04 §三 AC-19；05 Q-18"

STEPS = [
    {
        "id": "AC-19/S1",
        "spec": "validate --json 于缺 require 声明字段的实体：exit=1、ONTO-TYPE-001(error)、"
                "subject 指该实体、message 同时写出约束名与字段名",
        "fixtures": ["tests/fixtures/invalid/require.onto"],
        "argv": ["validate", "--json", "{rel}/require.onto"],
        "exit": "eq:1",
        "checks": [
            ("code_present", "ONTO-TYPE-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_field", "ONTO-TYPE-001", "severity", "eq:error"),
            ("diag_field", "ONTO-TYPE-001", "subject", "eq:req:Device/INV-001"),
            ("error_codes_subset_of", ["ONTO-TYPE-001"]),
            # 稳定 token：约束名 + 字段名（边界匹配，字段名不得靠约束名的子串蒙混过关）
            ("diag_message", {"code": "ONTO-TYPE-001",
                              "subject": "req:Device/INV-001",
                              "ids": ["must_have_capacity", "capacity"]}),
            ("diagnostics_stable",),
        ],
    },
]
