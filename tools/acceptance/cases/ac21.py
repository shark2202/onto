# -*- coding: utf-8 -*-
"""AC-21 `range` 约束越界 ⇒ ONTO-TYPE-001，message 写明上/下界与实际值。

判据出处：
  04 §三 AC-21：退出码 1；`ONTO-TYPE-001`(error)；message 写明上/下界与实际值。
  02 §5.1：范围类错误码 = `ONTO-TYPE-001`；03 §四 该码默认 error ⇒ 03 §2.3 退出码 1。
  02 §4.2：`range <field> <min> <max>` 是 v1 **实现**的谓词。
  fixtures：`tests/fixtures/invalid/range.onto`（@fixtures #265 交付：`range capacity 0 100`；
  INV-001 capacity=150.0 超上界，INV-002 capacity=-5.0 低于下界）。

机读形状（brief #266 明文要求：AC-21 必须能机检上/下界与实际值）：
  · **每个越界实体一条诊断**，按 `subject` 定位（结构化字段，不从 message 猜）；
  · 该实体的 **实际值** 必须出现在它自己那条 message 里（`150` / `-5`）；
  · 它**相关联的那个边界值**必须出现在同一条 message 里（超上界那条要有 `100`，
    低于下界那条要有 `0`）—— 「上/下界」的**方向**就是这样机检的：
    方向不是从措辞里读，而是由「哪个边界值与该实体的哪一侧越界配对」固定；
  · 数值按数值比较（Decimal）：`150` 与 `150.0` 等价，`-5` 与 `-5.0` 等价。

自陈边界（如实）：
  · 本断言**判不了**「大于/小于」这类措辞方向（那需要 03 §3.2 那样的机读尾缀，目前没有；
    像 AC-04 的 `| path=` 尾缀才能把方向变成结构化事实 —— 这条已作为待补机读形状记录，见 handoff）。
  · 不判 message 是否把**另一侧**的边界也一并写出（写「范围 0..100」是合法实现，多写不算错）。
  · 不判 hint；只约束 error 级码集合。
"""

AC = "AC-21"
TITLE = "range 约束越上下界"
SPEC = "01 §七（约束系统）；02 §4.2/§5.1；03 §2.3/§3.1/§四；04 §三 AC-21；05 Q-18"

# fixture 的两个越界实体：(subject, 实际值, 被越过的那个边界值)
BOUND_CASES = [
    ("rng:Device/INV-001", "150", "100"),   # 超上界
    ("rng:Device/INV-002", "-5", "0"),      # 低于下界
]

STEPS = [
    {
        "id": "AC-21/S1",
        "spec": "validate --json 于一个超上界 + 一个低于下界：exit=1、两条 ONTO-TYPE-001(error)、"
                "每条 subject 各自指向越界实体，且该条 message 含它的实际值与它越过的那个边界值",
        "fixtures": ["tests/fixtures/invalid/range.onto"],
        "argv": ["validate", "--json", "{rel}/range.onto"],
        "exit": "eq:1",
        "checks": [
            ("code_present", "ONTO-TYPE-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_field", "ONTO-TYPE-001", "severity", "eq:error"),
            ("error_codes_subset_of", ["ONTO-TYPE-001"]),
        ] + [
            ("diag_message", {"code": "ONTO-TYPE-001", "subject": subj,
                              "numbers": [actual], "any_numbers": [bound]})
            for subj, actual, bound in BOUND_CASES
        ] + [
            # 两个边界值都被写出（跨该码的所有诊断）——防「只写实际值、不写边界」蒙混过关
            ("diag_message", {"code": "ONTO-TYPE-001",
                              "union_numbers": ["0", "100"]}),
            ("diagnostics_stable",),
        ],
    },
]
