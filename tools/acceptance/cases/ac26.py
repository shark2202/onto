# -*- coding: utf-8 -*-
"""AC-26 DL 结构校验五类：五份结构违规样本，`onto owl check --json` 各报**确定码**、退出码 1。

判据出处（只读规格，不读实现）：
  04 §三 AC-26：OWL 2 结构违规样本各一份 → `onto owl check --json` → 期望
               「5 类各报确定码：non-simple property→`ONTO-TYPE-001`、punning→`ONTO-TYPE-001`、
               `DisjointClasses` 冲突→`ONTO-CONFLICT-001`、基数非法→`ONTO-CARD-001`、
               未声明 IRI→`ONTO-REF-001`；退出码 1」。
  02 §19.4（DL 结构校验，不推理）逐行给出这五类的定义与码：
               第 1 行 non-simple property：传递属性/子属性链不得用于基数或 `AllValuesFrom`；
               第 2 行 punning：同一 IRI 同时作类与个体；
               第 3 行 `DisjointClasses` 冲突：个体同时属于两个互斥类；
               第 4 行 基数合法性：`min > max`、负基数、非整数字面量；
               第 5 行 未声明 IRI：与闭世界一致。
  03 §2.3：有 error 级诊断 ⇒ 退出码 1（不是 2/3/5）。
  03 §四 码表：上面五个码都在表内（运行时从规格解析，不在用例里抄表）。

五份样本在 `samples/owl/ac26-*.ofn`（本目录自产，可审；命名空间用 `urn:`，不用占位域名）：
  · `ac26-nonsimple.ofn`  = `TransitiveObjectProperty(:upstream)` + `ObjectMinCardinality(1 :upstream :Gateway)`
  · `ac26-punning.ofn`    = `Declaration(Class(:Node))` + `Declaration(NamedIndividual(:Node))`
  · `ac26-disjoint.ofn`   = `DisjointClasses(:Device :Gateway)` + 两条 `ClassAssertion` 落到同一 `:x1`
  · `ac26-cardinality.ofn`= 同一处 `ObjectIntersectionOf(ObjectMinCardinality(5 …) ObjectMaxCardinality(2 …))`
  · `ac26-undeclared.ofn` = `SubClassOf(:Device :NeverDeclared)`

**两类共用 `ONTO-TYPE-001` 是规格原文**（02 §19.4 第 1、2 行都是 TYPE），所以判据必须按样本逐条比，
不能只比「码集合」：只比码集合的实现可以把两类的顺序换过来还全绿。本用例每条样本独立一步、
独立期望码，任何一条报错类别都只能由那一步红出来。

**自陈边界**：本用例判「码 + 退出码 + 码在表内（AC-15 同一把尺子）」，不判 `message` 的措辞、
也不判 `data.counts` 的分类键名（03 未规定 `owl check` 的 data 形状；把实现的分组名写进判据
就是把实现当规格）。「五类**都**能报」由五步各自非空诊断保证，不靠总条数。
"""

AC = "AC-26"
TITLE = "DL 结构校验五类（各报确定码）"
SPEC = ("04 §三 AC-26；02 §19.4 第 1–5 行（五类的定义与码）；03 §2.3（error ⇒ exit=1）；"
        "03 §四 码表（运行时解析）")

# (样本, 期望码, 类别说明) —— 类别说明只用于报告，不参与判定
_CASES = [
    ("ac26-nonsimple.ofn", "ONTO-TYPE-001",
     "第 1 类 non-simple property：传递属性出现在基数限制里（02 §19.4 第 1 行）"),
    ("ac26-punning.ofn", "ONTO-TYPE-001",
     "第 2 类 punning：同一 IRI 既作类又作个体（02 §19.4 第 2 行）"),
    ("ac26-disjoint.ofn", "ONTO-CONFLICT-001",
     "第 3 类 DisjointClasses 冲突：个体同时属于互斥的两个类（02 §19.4 第 3 行）"),
    ("ac26-cardinality.ofn", "ONTO-CARD-001",
     "第 4 类 基数非法：同一处 min > max（02 §19.4 第 4 行）"),
    ("ac26-undeclared.ofn", "ONTO-REF-001",
     "第 5 类 未声明 IRI：闭世界下引用未声明实体（02 §19.4 第 5 行）"),
]

STEPS = [
    {
        "id": "AC-26/S%d %s" % (i + 1, name),
        "spec": "%s ⇒ `owl check --json` exit=1 且报 %s(error)，码必须在 03 §四 表内、"
                "不得是 ONTO-INTERNAL-001" % (why, code),
        "fixtures": ["tools/acceptance/samples/owl/" + name],
        "argv": ["owl", "check", "--json", "{rel}/" + name],
        "exit": "eq:1",
        "checks": [
            ("diag_count_at_least", 1),
            ("code_present", code),
            ("diag_field", code, "severity", "eq:error"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    }
    for i, (name, code, why) in enumerate(_CASES)
]
