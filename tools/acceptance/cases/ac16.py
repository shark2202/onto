# -*- coding: utf-8 -*-
"""AC-16 lint 整表 13 行：实开的 11 行逐行判码+级别+退出码；明确不开的 2 行判「不出现」。

判据出处（只读规格，不读实现）：
  04 §三 AC-16：`fixtures/lint/` 含 13 类规则的正例与反例；运行 `onto lint --json`，
               并对干净样本运行一次；每类命中的错误码与默认级别符合 02 第九节 lint 表；
               干净样本无 error；重复运行结果一致。
  02 §9 lint 表：**13 行**（≠13 个 LINT 码——表里 5 行用的是 REF/CARD/CYCLE/KEY/EVID 码）。
               其中 **2 行标 `v1 不开`**（裁决 19/20）：
                 · 第 8 行「过期主张」`ONTO-LINT-003`：DSL 没有有效期语法，源文件写不出该现象（05 Q-16）；
                 · 第 10 行「schema 漂移」`ONTO-LINT-005`：与 `ONTO-REF-001` 重叠，闭世界下已是
                   error（02 §5.3），一现象一码取更严的那个（裁决 19，看板 #218）。
               ⇒ 本用例口径 = **11 行实开 + 2 行明确不开**，加起来仍是 13 行（行数守恒）。
  03 §4 诊断码表：每行的默认级别（error / warning / info）。
  03 §2.3：默认（不带 `--strict`）只有 error 级诊断影响退出码；warning/info 只影响显示，
           且默认不显示（需 `--level`）。所以：
             · error 行 ⇒ exit=1；
             · warning / info 行 ⇒ exit=**0**（这是「默认级别」的可判定形式：
               若某行被误实现成 error，退出码立刻变 1，本用例红）；
          本用例统一传 `--level info`，否则 info 行根本不出现在输出里。

**「明确不开」不是删判据，是更强的判据**：这两行必须证明该码**不出现**（`code_absent`）。
退役规则只有一种合法形态——「永不产出」，不是「探测不到就不报」。所以第 8 行仍去跑那份反例文件，
第 10 行仍去跑那份反例文件（它含真实现象），要求的是「码不在输出里」。

关于计数（与 brief #228 的口径差异，如实写明）：brief 写「12 实开 + 2 明确不开」，但 02 §9 表是
**13 行**（±0），13 − 2 = **11**。12 + 2 = 14 与表长不符，属 brief 的算术笔误（缺陷 #13 同类）。
本用例按**规格原文的行数**判：11 + 2 = 13，一行都不少、一行都不多；没有把任何实开行删掉。

为什么每行都单独一步：13 行必须能单独判红。合并成一步时，「某一行没报」会被其它行的诊断掩盖，
这就是 04 §一「错误转测试」要防的形态。

「整表」的枚举常量 `LINT_TABLE` 是本文件的判据本体：想让它变绿只能改这里（评审看得见）。
状态取值只有两种，含义写死在 `_ROW_STEPS` 里：
  · `"on"`  —— 02 §9 实开：判 `code_present` + `severity` 相等 + 退出码按默认级别；
  · `"off"` —— 02 §9 标 `v1 不开`：判 `code_absent`（码绝不出现）。
"""

AC = "AC-16"
TITLE = "lint 整表 13 行（11 实开 + 2 不开）"
SPEC = ("04 §三 AC-16；02 §9 lint 表（13 行，其中 2 行 v1 不开，裁决 19/20）；"
        "03 §4 默认级别；03 §2.3 退出码与 --level")

# (序号, 02 §9 行名, 期望码, 02 §9 默认级别, 反例文件, 状态)
LINT_TABLE = [
    (1, "孤立实体", "ONTO-LINT-001", "warning", "tests/fixtures/lint/01-isolated-entity.onto", "on"),
    (2, "缺失标签/描述", "ONTO-LINT-002", "info", "tests/fixtures/lint/02-missing-label.onto", "on"),
    (3, "悬空引用", "ONTO-REF-001", "error", "tests/fixtures/lint/03-dangling-ref.onto", "on"),
    (4, "基数冲突", "ONTO-CARD-001", "error", "tests/fixtures/lint/04-cardinality.onto", "on"),
    (5, "非法环", "ONTO-CYCLE-001", "error", "tests/fixtures/lint/05-cycle.onto", "on"),
    (6, "重复键", "ONTO-KEY-001", "error", "tests/fixtures/lint/06-dup-key.onto", "on"),
    (7, "证据缺失", "ONTO-EVID-001", "error", "tests/fixtures/lint/07-missing-evidence.onto", "on"),
    # 裁决 20：DSL 无时间语法 ⇒ v1 不开。
    (8, "过期主张", "ONTO-LINT-003", "warning", "tests/fixtures/lint/08-expired-claim.onto", "off"),
    (9, "冲突主张", "ONTO-LINT-004", "warning", "tests/fixtures/lint/09-conflicting-claim.onto", "on"),
    # 裁决 19：与 ONTO-REF-001 重叠，一现象一码取更严 ⇒ v1 不开。
    (10, "schema 漂移", "ONTO-LINT-005", "warning", "tests/fixtures/lint/10-schema-drift.onto", "off"),
    (11, "未使用类型", "ONTO-LINT-006", "info", "tests/fixtures/lint/11-unused-type.onto", "on"),
    (12, "命名不一致", "ONTO-LINT-007", "info", "tests/fixtures/lint/12-naming-inconsistent.onto", "on"),
    # 反例取 lint 层样本（02 §10 的可机读入口 = 目标格式）；同码的降级层来源见 fixtures README §4 D-1。
    (13, "导出不兼容", "ONTO-LINT-008", "warning", "tests/fixtures/lint/13-export-loss.onto", "on"),
]

# 03 §2.3：只有 error 级诊断让退出码变 1。
_EXIT_FOR_LEVEL = {"error": "eq:1", "warning": "eq:0", "info": "eq:0"}


def _on_step(row):
    idx, name, code, level, fixture, _state = row
    return {
        "id": "AC-16/L%02d %s" % (idx, name),
        "spec": "lint --json --level info 于反例：报 %s 且 severity=%s（02 §9 第 %d 行，实开）；"
                "退出码 %s（03 §2.3：只有 error 影响退出码）" % (
                    code, level, idx, "1" if level == "error" else "0"),
        "fixtures": [fixture],
        "argv": ["lint", "--json", "--level", "info", "{rel}/" + fixture.rsplit("/", 1)[-1]],
        "exit": _EXIT_FOR_LEVEL[level],
        "checks": [
            ("code_present", code),
            ("diag_field", code, "severity", "eq:" + level),
            ("all_codes_known",),
            ("no_internal",),
        ],
    }


def _off_step(row):
    idx, name, code, level, fixture, _state = row
    checks = [
        ("code_absent", code),
        ("all_codes_known",),
        ("no_internal",),
    ]
    spec = ("lint --json --level info 于反例 %s：**%s 必须不出现**（02 §9 第 %d 行标 `v1 不开`：%s）"
            % (fixture.rsplit("/", 1)[-1], code, idx, "裁决 20 不可表达" if idx == 8
               else "裁决 19 与 ONTO-REF-001 重叠，一现象一码取更严"))
    if idx == 8:
        # 该样本是合法模型（无可表达的时间端点）⇒ 02 §9 无该 warning、02 §5.x 无 error ⇒ exit=0。
        exit_rule = "eq:0"
        spec += "；退出码 0（合法模型，无 error 级诊断 ⇒ 03 §2.3）"
    else:
        # 现象真的在文件里（实例用了未声明的属性 `colour`）：02 §5.3 闭世界 ⇒ 那是 error，
        # 按 02 §9 注「取更严的那个」由 ONTO-REF-001 独占该现象（它有 span）。
        exit_rule = "eq:1"
        checks.insert(1, ("code_present", "ONTO-REF-001"))
        spec += ("；且该现象由 ONTO-REF-001 独占（02 §9 注 + §5.3）⇒ 造 error，退出码 1（03 §2.3）")
    return {
        "id": "AC-16/L%02d %s（v1 不开）" % (idx, name),
        "spec": spec,
        "fixtures": [fixture],
        "argv": ["lint", "--json", "--level", "info", "{rel}/" + fixture.rsplit("/", 1)[-1]],
        "exit": exit_rule,
        "checks": checks,
    }


STEPS = [(_on_step(row) if row[5] == "on" else _off_step(row)) for row in LINT_TABLE]

STEPS.append({
    "id": "AC-16/L14 干净样本无 error",
    "spec": "lint --json --level info 于 clean.onto：0 条 error（04 AC-16 第 4 句；"
            "03 §2.3 只约束 error，v1 不承诺 0 诊断）",
    "fixtures": ["tests/fixtures/lint/clean.onto"],
    "argv": ["lint", "--json", "--level", "info", "{rel}/clean.onto"],
    "exit": "eq:0",
    "checks": [
        ("no_error_diagnostics",),
        ("all_codes_known",),
        ("no_internal",),
    ],
})

STEPS.append({
    "id": "AC-16/L15 重复运行结果一致",
    "spec": "同一反例（孤立实体，warning 级）连跑两次：diagnostics 序列（含顺序）字节一致"
            "（04 AC-16 第 5 句 / 04 §9.1）",
    "fixtures": ["tests/fixtures/lint/01-isolated-entity.onto"],
    "argv": ["lint", "--json", "--level", "info", "{rel}/01-isolated-entity.onto"],
    "exit": "eq:0",
    "checks": [
        ("diagnostics_stable",),
        ("code_present", "ONTO-LINT-001"),
    ],
})
