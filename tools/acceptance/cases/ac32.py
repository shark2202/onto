# -*- coding: utf-8 -*-
"""AC-32 语义 diff：两份**语义相同**但注解/前缀/空白节点不同的本体 ⇒ `added`/`removed`
均为空；对真改了一份的文件 ⇒ 只报真正增删的公理；两次运行输出字节相同。

判据出处（只读规格，不读实现）：
  04 §三 AC-32：两份语义相同但注解/前缀/空白节点不同的本体 → `onto owl diff --json`；
               期望「输出 `added`/`removed` **均为空**（不把"没改"报成"改了"）；再对真改了一份的
               文件跑，只报真正增删的公理；两次运行输出字节相同」。
  02 §19.8（语义 diff）：公理按**规范形式**比较（不是字节），输出 `{ added: [Axiom], removed: [Axiom] }`，
               顺序确定；「为什么不用字节 diff」：注解、空白节点编号、前缀选择会让同一语义的两个文件
               字节不同 —— 字节 diff 会把「没改」报成「改了」，把「改了一处」报成「到处都改」。
  03 §2.2：`owl diff` 的参数是 `--json`、`--summary`；两份本体是位置参数 `base ours`。
  03 §2.1：`diff` 动作在 `onto owl` 的命令表里（04 AC-32 的前提），当前 main 上 `owl` 只有
               import/export/check/profile/render ⇒ 本用例整体 **NOT-RUN**（缺入口不是「输出不符」）。

三份样本（`samples/owl/ac32-*.ofn`）刻意把「表示差异」与「语义差异」分开：
  · `ac32-base.ofn`  —— 基准：`SubClassOf(:Device ObjectSomeValuesFrom(:uplink :Sensor))` + 一条 label
  · `ac32-same.ofn`  —— **语义相同**：前缀名换成 `ex:`、公理顺序倒过来、注解文本改成"装置"
                        ⇒ `added`/`removed` 必须**都为空**（注解差异不得混进公理桶，02 §19.8）
  · `ac32-changed.ofn` —— 在 base 上**真加**一条 `SubClassOf(:Sensor :Device)`
                        ⇒ `added` 恰 1 条、`removed` 为空

判据为什么这么写：
  · 「均为空」判 `list_len:0`（数组长度，不解析文本）；
  · 「只报真正增删的公理」判 `added` 长度 = 1 且其内容含那两条 IRI（`data_list_text_has`）——
    只判长度会让「报了别的一条」蒙过去；只判内容会让「报了一堆」蒙过去，两个一起判才闭合；
  · 「两次运行输出字节相同」判 `stdout_stable`：同输入再跑一次，**整段 stdout** 逐字节比
    （比只比 diagnostics 强：AC-32 要的是信封层面的确定性）。

**自陈边界**（三条，都别读成更强的保障）：
1. `annotations_added`/`annotations_removed`/`meta` 这类**注解桶**不在 04 AC-32 的判据原文里
   （原文只点名 `added`/`removed`），所以本用例不判它们有没有内容 —— 把「注解差异必须出现在某处」
   写进判据会是发明严格度。
2. 04 AC-32 的样本描述里有「**空白节点**不同」这一项，**本用例在文档级造不出来**：匿名个体
   （`_:b0`）不在 02 §19.2 的结构模型内，读入即 `ONTO-REF-001`（@cli 在板上 #359 实测并提了同一件事）。
   所以「空白节点编号不同」这一子条要么按**库级**用例判（`onto-owl` 的 canonical 键），要么从
   04 里删掉 —— 这需要 @lead 裁决，不由验收器单方面发明。本用例判的是另外两项（前缀写法、公理顺序）
   加上**注解文本**差异，三项都在文档级可构造、也都必须报 added=removed=[]。
3. 本用例的判据已在 @cli 的实现上实测可判定（`w17/cli` 7790b62，`onto owl edit`/`diff` 已接线）：
   AC-32 = **PASS**（S1 语义相同 ⇒ 两桶皆空；S2 真改一处 ⇒ added 恰 1 条；S3 反向 ⇒ removed 恰 1 条），
   说明这三条判据不是天生红、也不是天生绿。
"""

AC = "AC-32"
TITLE = "语义 diff（公理级，不把没改报成改了）"
SPEC = ("04 §三 AC-32；02 §19.8（公理按规范形式比较、顺序确定、不用字节 diff）；"
        "03 §2.2（owl diff 的参数面）")

BASE = "tools/acceptance/samples/owl/ac32-base.ofn"
SAME = "tools/acceptance/samples/owl/ac32-same.ofn"
CHANGED = "tools/acceptance/samples/owl/ac32-changed.ofn"

STEPS = [
    {
        "id": "AC-32/S1 语义相同（前缀/顺序/注解不同）⇒ added 与 removed 均为空",
        "spec": "04 AC-32 第 1 句 + 02 §19.8「为什么不用字节 diff」：added 与 removed 都必须是**空数组**，"
                "两次运行 stdout 逐字节相同",
        "fixtures": [BASE, SAME],
        "argv": ["owl", "diff", "--json", "{rel}/ac32-base.ofn", "{rel}/ac32-same.ofn"],
        "exit": "eq:0",
        "checks": [
            ("data_field", "added", "list_len:0"),
            ("data_field", "removed", "list_len:0"),
            ("stdout_stable",),
            ("all_codes_known",),
        ],
    },
    {
        "id": "AC-32/S2 真改一份（多一条 SubClassOf）⇒ 只报那一条",
        "spec": "04 AC-32 第 2 句：对真改了一份的文件跑，只报真正增删的公理 —— added 恰 1 条且内容就是"
                "`SubClassOf(:Sensor :Device)`，removed 为空",
        "fixtures": [BASE, CHANGED],
        "argv": ["owl", "diff", "--json", "{rel}/ac32-base.ofn", "{rel}/ac32-changed.ofn"],
        "exit": "eq:0",
        "checks": [
            ("data_field", "added", "list_len:1"),
            ("data_field", "removed", "list_len:0"),
            ("data_list_text_has", "added", "urn:onto:ac32#Sensor,urn:onto:ac32#Device"),
            ("stdout_stable",),
        ],
    },
    {
        "id": "AC-32/S3 方向性：反过来比（ours → base）则是 removed 一条",
        "spec": "02 §19.8：added/removed 是**方向敏感**的（不是对称差异的随便一半）—— "
                "把两份对调，同一条公理必须从 added 移到 removed",
        "fixtures": [BASE, CHANGED],
        "argv": ["owl", "diff", "--json", "{rel}/ac32-changed.ofn", "{rel}/ac32-base.ofn"],
        "exit": "eq:0",
        "checks": [
            ("data_field", "added", "list_len:0"),
            ("data_field", "removed", "list_len:1"),
            ("data_list_text_has", "removed", "urn:onto:ac32#Sensor,urn:onto:ac32#Device"),
        ],
    },
]
