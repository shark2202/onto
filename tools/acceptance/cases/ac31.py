# -*- coding: utf-8 -*-
"""AC-31 编辑原语幂等 + 事务回滚：`onto owl edit --add` 连做两次、`remove` 不存在公理、
`rename` 改遍所有出现处；`tx begin → edit → rollback` 后规范字节与事务前完全一致。

判据出处（只读规格，不读实现）：
  04 §三 AC-31：一份 P0 本体 → `onto owl edit --add '…'` 连做两次；再 `tx begin → edit → rollback`；
               期望「第二次 `add` 返回 `false` 且规范字节与第一次后**逐字节相同**（幂等）；
               `remove` 不存在公理返回 `false` 不改模型；`rename` 改到所有出现处（含类表达式内部
               与注解）；回滚后规范字节与事务前**完全一致**」。
  02 §19.8（编辑原语）：`add_axiom` 已存在 ⇒ false（幂等，不报错）；`remove_axiom` 不存在 ⇒ false；
               `rename_iri` 必须改到**所有**出现处（`@id`、类表达式内部、注解主体、证据引用），
               漏一处即静默有损 ⇒ 必须报 `ONTO-EXPORT-001` 而不是放过；「可事务：编辑与
               `onto tx begin/commit/rollback` 打通（AC-31）」。
  02 §19.9（headless 编辑循环）：`onto owl edit --add '…' --out m.owl`（幂等）；
               `onto tx begin && onto owl edit ... && onto tx rollback`（第 6 步）。
  03 §2.2：`owl edit` 的参数是 `--add <axiom>`、`--remove <axiom>`、`--rename <old> <new>`、`--out`。
  03 §2.1：`edit`/`diff` 两个动作在命令表里（04 AC-31/32 的前提），当前 main 上 `owl` 只有
               import/export/check/profile/render ⇒ 本用例整体 **NOT-RUN**（缺入口不是「输出不符」）。

判据为什么这么写：
  · 「返回 false」判 `data.changed`（@lead brief #355 定的输出契约：输出信封含 `changed: bool`，
    幂等时为 false）；**不判退出码非 0** —— `add` 已存在不是错误（02 §19.8「幂等，不报错」），
    判成非 0 就是把幂等判成故障。
  · 「规范字节逐字节相同」判 `sha_equal`：两次的 `--out` 产物必须字节相同。只判 `changed=false`
    会让「说没改但把文件重写了一遍」蒙过去。
  · 「rename 改到所有出现处」判两件事：产物里**旧 IRI 零出现**（`text_lacks`）+ **新 IRI 在场**
    （`text_has`）+ 改完仍是合法本体（`owl check` exit=0）。样本 `ac31-base.ofn` 里 `:Device`
    出现在 4 处（`Declaration(Class(:Device))`、`SubClassOf(:Device …)` 的主语、
    `ClassAssertion(:Device :d1)`、`AnnotationAssertion(rdfs:label :Device …)` 的主体）——
    其中后两处正是「表达式内部」与「注解主体」，漏掉任一处旧 IRI 就还在。
  · 「回滚后规范字节与事务前完全一致」判 `sha_equal(pre, post)`。

**实测可判定**：本用例已在 @cli 的实现上跑通（`w17/cli` 7790b62，`onto owl edit` 已接线）——
S1–S10 全 PASS：两次 add 幂等（`changed` true→false、字节相同）、remove 不存在（false、字节相同）、
rename 后旧 IRI 零出现且 `owl check` 仍 exit=0、事务内编辑后文件 sha 确实变了、rollback 后回到事务前字节。
所以这十条判据既不是天生红，也不是天生绿。

**自陈边界**：S6–S10 的事务段按 02 §19.8/§19.9 的原文写（`tx begin` → 编辑 → `tx rollback`）——
「`owl edit` 在事务里改的是哪一份存储（.ofn 文件还是内核快照）」规格没有写死，本用例判的是
**可观测结果**：回滚后由同一输入导出的规范字节与事务前相同。若实现选择让 `owl edit` 只作用于
传入的文件而事务管的是快照，这一段会红 —— 那时该改的是「事务如何覆盖 owl 编辑」的实现，
不是把判据删掉（04 §三 AC-31 原文要求这一条）。
"""

AC = "AC-31"
TITLE = "编辑原语幂等 + 重命名完整 + 事务回滚"
SPEC = ("04 §三 AC-31；02 §19.8（add/remove 幂等、rename 完整、可与事务打通）；"
        "02 §19.9（headless 编辑循环）；03 §2.2（owl edit 的参数面）")

BASE = "tools/acceptance/samples/owl/ac31-base.ofn"
DEVICE = "urn:onto:ac31#Device"
UNIT = "urn:onto:ac31#Unit"
ADD_AXIOM = "SubClassOf(<urn:onto:ac31#Gateway> <urn:onto:ac31#Device>)"
ABSENT_AXIOM = "SubClassOf(<urn:onto:ac31#Device> <urn:onto:ac31#Gateway>)"

STEPS = [
    {
        "id": "AC-31/S1 第一次 add：changed=true 且产物在场",
        "spec": "04 AC-31：`owl edit --add` 第一次 ⇒ exit=0、`changed`=true、产物非空",
        "fixtures": [BASE],
        "argv": ["owl", "edit", "--add", ADD_AXIOM, "--out", "{rel}/e1.ofn",
                 "--json", "{rel}/ac31-base.ofn"],
        "exit": "eq:0",
        "checks": [
            ("data_field", "changed", "bool_true"),
            ("file_exists", "{work}/e1.ofn"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-31/S2 第二次同一个 add：changed=false 且字节逐字节相同（幂等）",
        "spec": "04 AC-31 第 1 条 + 02 §19.8：同一 `add_axiom` 连做两次，第二次返回 false（幂等，"
                "**不是错误**，exit 仍 0）且规范字节与第一次后**逐字节相同**",
        "fixtures": [BASE],
        "requires_files": ["{work}/e1.ofn"],
        "argv": ["owl", "edit", "--add", ADD_AXIOM, "--out", "{rel}/e2.ofn",
                 "--json", "{rel}/e1.ofn"],
        "exit": "eq:0",
        "checks": [
            ("data_field", "changed", "bool_false"),
            ("sha_equal", "{work}/e1.ofn", "{work}/e2.ofn"),
        ],
    },
    {
        "id": "AC-31/S3 remove 不存在的公理：changed=false 且不改模型",
        "spec": "04 AC-31 第 2 条 + 02 §19.8：`remove_axiom` 对不存在的公理返回 false，模型一个字节不变",
        "fixtures": [BASE],
        "requires_files": ["{work}/e1.ofn"],
        "argv": ["owl", "edit", "--remove", ABSENT_AXIOM, "--out", "{rel}/e3.ofn",
                 "--json", "{rel}/e1.ofn"],
        "exit": "eq:0",
        "checks": [
            ("data_field", "changed", "bool_false"),
            ("sha_equal", "{work}/e1.ofn", "{work}/e3.ofn"),
        ],
    },
    {
        "id": "AC-31/S4 rename 改遍所有出现处（表达式内部与注解主体）",
        "spec": "04 AC-31 第 3 条 + 02 §19.8：`rename_iri` 后旧 IRI **零出现**、新 IRI 在场；"
                "样本里 :Device 出现在 4 处（声明/表达式主语/类断言/注解主体），漏一处就红",
        "fixtures": [BASE],
        "argv": ["owl", "edit", "--rename", DEVICE, UNIT, "--out", "{rel}/e4.ofn",
                 "--json", "{rel}/ac31-base.ofn"],
        "exit": "eq:0",
        "checks": [
            ("data_field", "changed", "bool_true"),
            ("text_lacks", "{work}/e4.ofn", DEVICE),
            ("text_has", "{work}/e4.ofn", UNIT),
        ],
    },
    {
        "id": "AC-31/S5 rename 后仍是合法本体",
        "spec": "02 §19.8：漏改一处即静默有损 ⇒ 必须报 ONTO-EXPORT-001 而不是放过；"
                "反过来说：改完整之后 `owl check` 必须 exit=0（没有悬空引用）",
        "fixtures": [BASE],
        "requires_files": ["{work}/e4.ofn"],
        "argv": ["owl", "check", "--json", "{rel}/e4.ofn"],
        "exit": "eq:0",
        "checks": [
            ("no_error_diagnostics",),
            ("all_codes_known",),
        ],
    },
    {
        "id": "AC-31/S6 事务前的规范字节（基线件）",
        "spec": "04 AC-31 第 4 条的前置：事务开始前先导出一份规范形式，作为「事务前」的比对件",
        "fixtures": [BASE],
        "argv": ["owl", "export", "--format", "functional", "--out", "{rel}/pre.ofn",
                 "--json", "{rel}/ac31-base.ofn"],
        "exit": "eq:0",
        "track": "{work}/ac31-base.ofn",
        "checks": [("file_exists", "{work}/pre.ofn"),
                   ("sha_recorded", "baseline")],
    },
    {
        "id": "AC-31/S7 tx begin",
        "spec": "03 §2.2 / 02 §19.8：开启事务（exit=0）",
        "argv": ["tx", "begin", "--json"],
        "exit": "eq:0",
        "capture": {"tx_id": ["data.tx_id", "data.id", "tx_id"]},
        "checks": [("all_codes_known",)],
    },
    {
        "id": "AC-31/S8 事务中编辑（就地写回）",
        "spec": "02 §19.9 第 6 步：`tx begin && onto owl edit ... --out <同文件>` —— 编辑落在事务里",
        "fixtures": [BASE],
        "argv": ["owl", "edit", "--add", ADD_AXIOM, "--out", "{rel}/ac31-base.ofn",
                 "--json", "{rel}/ac31-base.ofn"],
        "exit": "eq:0",
        "track": "{work}/ac31-base.ofn",
        "checks": [("data_field", "changed", "bool_true"),
                   ("sha_recorded", "changed")],
    },
    {
        "id": "AC-31/S9 tx rollback",
        "spec": "02 §19.9 第 6 步：回滚（exit=0）",
        "argv": ["tx", "rollback", "--json",
                 {"pair_if": "tx_id", "then": ["--id", "{tx_id}"], "else": []}],
        "exit": "eq:0",
        "checks": [("all_codes_known",)],
    },
    {
        "id": "AC-31/S10 回滚后规范字节与事务前完全一致",
        "spec": "04 AC-31 第 4 条：回滚后由同一输入导出的规范形式必须与 S6 的基线件**逐字节相同**",
        "fixtures": [BASE],
        "requires_files": ["{work}/pre.ofn"],
        "requires_flags": ["change_observed"],
        "argv": ["owl", "export", "--format", "functional", "--out", "{rel}/post.ofn",
                 "--json", "{rel}/ac31-base.ofn"],
        "exit": "eq:0",
        "track": "{work}/ac31-base.ofn",
        "checks": [("sha_equal", "{work}/pre.ofn", "{work}/post.ofn"),
                   ("sha_recorded", "unchanged")],
    },
]
