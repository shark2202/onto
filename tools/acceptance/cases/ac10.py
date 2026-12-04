# -*- coding: utf-8 -*-
"""AC-10 diff 与三方合并：增删改按稳定 ID 列出、冲突类型与三方值明确、无静默覆盖。

判据出处（只读规格，不读实现）：
  04 §三 AC-10：`fixtures/merge/{base,ours,theirs}`；运行 `onto diff` 与 `onto merge`；
               增删改按稳定 ID 列出；冲突类型与三方值明确；无静默覆盖。
  03 §2.1/§2.2：`diff`（`--json`/`--summary`）、`merge base ours theirs`（`--out`/`--json`）。
  03 §2.3：4 = 版本或合并冲突（三方合并冲突）；**不是** 1、也不是 0。
  03 §3.1：诊断进 `diagnostics`；`ok` 只在没有 error 级诊断时为 true。
  03 §4：`ONTO-CONFLICT-001`（error，合并或语义冲突未解决）。

两处机读形状需要 03 补写（已在看板 note 请 @lead 裁决，本文件按下列形态判）：
  ① 「增删改按稳定 ID 列出」需要 `data.changes[]`：每项 = `{kind, id}`，
     `kind ∈ {added, removed, modified}`，`id` 是稳定标识（非空字符串）。
     03 §2.2 只写了 `--json`／`--summary`，没写字段；形态按 @query 在看板 #202 公开的 diff 模型。
  ② 「三方值明确」需要 `data.conflicts[]`：每项 = `{path, base, ours, theirs}` 四个非空字符串。
     若换成别的字段名，只改下面的常量（**不放宽成**「诊断 message 里出现三个值就行」——
     那就变成解析自由文本，正是裁决 15 禁止的做法）。

「无静默覆盖」的可判定形式（两条，互不替代）：
  · 有冲突时退出码必须是 4，不能 0（不能悄悄挑一个赢家）；
  · 用户给了 `--out` 也不能写出合并结果文件（不许把「选择了一侧」的结果落盘）。
    这一条用 `file_absent` 判：文件存在即红，而不是比对内容是否「像」某一侧。
"""

AC = "AC-10"
TITLE = "diff 与三方合并"
SPEC = ("04 §三 AC-10；03 §2.1/§2.2 diff·merge；03 §2.3 退出码 4；03 §3.1；03 §4 CONFLICT-001"
        "｜待 03 补写：data.changes[*].{kind,id} 与 data.conflicts[*].{path,base,ours,theirs}")

CHANGE_KINDS = "added,removed,modified"

STEPS = [
    {
        "id": "AC-10/S1 diff 按稳定 ID 列增删改",
        "spec": "diff base ours --json：exit=0；data.changes 非空；每项带 kind（∈ added/removed/"
                "modified）与 id（稳定标识）",
        "fixtures": ["tests/fixtures/merge/base.onto", "tests/fixtures/merge/ours.onto"],
        "argv": ["diff", "{rel}/base.onto", "{rel}/ours.onto", "--json"],
        "exit": "eq:0",
        "checks": [
            ("list_objects_have_fields", "changes", "kind,id"),
            ("list_objects_field_in", "changes", "kind", CHANGE_KINDS),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-10/S2 三方合并冲突：退出码 4 + CONFLICT-001 + 三方值",
        "spec": "merge base ours theirs --out merged.onto --json：exit=4（03 §2.3）；"
                "报 ONTO-CONFLICT-001(error)；data.conflicts 每项带 path/base/ours/theirs",
        "fixtures": ["tests/fixtures/merge/base.onto", "tests/fixtures/merge/ours.onto",
                     "tests/fixtures/merge/theirs.onto"],
        "argv": ["merge", "{rel}/base.onto", "{rel}/ours.onto", "{rel}/theirs.onto",
                 "--out", "{rel}/merged.onto", "--json"],
        "exit": "eq:4",
        "checks": [
            ("code_present", "ONTO-CONFLICT-001"),
            ("diag_field", "ONTO-CONFLICT-001", "severity", "eq:error"),
            ("all_codes_known",),
            ("no_internal",),
            ("list_objects_have_fields", "conflicts", "path,base,ours,theirs"),
            # 无静默覆盖：冲突未解决时不得把「挑了一侧」的结果落盘
            ("file_absent", "{work}/merged.onto"),
        ],
    },
]
