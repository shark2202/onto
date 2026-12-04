# -*- coding: utf-8 -*-
"""AC-04 非法环必须报 ONTO-CYCLE-001，输出完整环路径且顺序稳定。

判据出处：
  01 七、AC-04：报 ONTO-CYCLE-001，输出完整环路径。
  04 三、AC-04：退出码 1；ONTO-CYCLE-001；输出完整环路径，顺序稳定。
  03 §4：ONTO-CYCLE-001 默认 error ⇒ 退出码 1（03 §2.3）。
  03 §3.2：**机读尾缀契约**——message 必须以 ` | path=<id> -> <id> -> ... -> <id>` 结尾，
           首尾同一 id；下游只允许按 `\ \|\ path=(.*)$` 提取后按 ` -> ` 切分，
           **不得解析 message 的自由文本部分**（裁决 15）。
  04 §9.1：同一输入同一版本输出确定（顺序稳定 = 两次运行的 diagnostics 序列一致）。

取证方式（裁决 15）：环路径**只**从机读尾缀取。缺尾缀 = FAIL，不是 NOT-RUN ——
规格已经要求带尾缀，"没带"就是输出不符合规格，不许退化成"没测到"。
"""

AC = "AC-04"
TITLE = "非法环与环路径"
SPEC = "01 §七 AC-04；04 §三 AC-04；04 §9.1 确定性；03 §2.3 退出码；03 §3.2 机读尾缀"

STEPS = [
    {
        "id": "AC-04/S1",
        "spec": "validate --json 于 part_of 成环：exit=1、ONTO-CYCLE-001、message 的机读尾缀给出闭合环路径、"
                "重复运行 diagnostics 序列一致",
        "fixtures": ["tests/fixtures/invalid/cycle.onto"],
        "argv": ["validate", "--json", "{rel}/cycle.onto"],
        "exit": "eq:1",
        "checks": [
            ("code_present", "ONTO-CYCLE-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_field", "ONTO-CYCLE-001", "severity", "eq:error"),
            # 完整环路径：A -> B -> C -> A，首尾同一标识。只认 03 §3.2 的机读尾缀
            # ` | path=...`，不解析 message 的自由文本（裁决 15）。
            ("cycle_path_closed", "ONTO-CYCLE-001"),
            # 顺序稳定：同输入第二次运行 diagnostics 必须一致（04 §9.1）
            ("diagnostics_stable",),
        ],
    },
]
