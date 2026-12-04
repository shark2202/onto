# -*- coding: utf-8 -*-
"""AC-16 lint 整表 13 行：每类命中的错误码与默认级别符合 02 §9；干净样本无 error；重复运行一致。

判据出处（只读规格，不读实现）：
  04 §三 AC-16：`fixtures/lint/` 含 13 类规则的正例与反例；运行 `onto lint --json`，
               并对干净样本运行一次；每类命中的错误码与默认级别符合 02 第九节 lint 表；
               干净样本无 error；重复运行结果一致。
  02 §9 lint 表：13 行（**13 行 ≠ 13 个 LINT 码**——表里有 5 行用的是
               REF/CARD/CYCLE/KEY/EVID 这些非 LINT 码；本用例按「行」枚举，不按码前缀枚举）。
  03 §4 诊断码表：每行的默认级别（error / warning / info）。
  03 §2.3：默认（不带 `--strict`）只有 error 级诊断影响退出码；warning/info 只影响显示，
           且默认不显示（需 `--level`）。所以：
             · error 行 ⇒ exit=1；
             · warning / info 行 ⇒ exit=**0**（这是「默认级别」的可判定形式：
               若某行被误实现成 error，退出码立刻变 1，本用例红）；
          本用例统一传 `--level info`，否则 info 行根本不出现在输出里。

为什么每行都单独一步：13 行必须能单独判红。合并成一步时，「某一行没报」会被其它行的诊断掩盖，
这就是 04 §一「错误转测试」要防的形态。

「整表」的枚举常量 `LINT_TABLE` 是本文件的判据本体：想让它变绿只能改这里（评审看得见）。
  · 第 3–7 行（REF/CARD/CYCLE/KEY/EVID）与 02 §9 表逐字对应；
  · 第 13 行 LINT-008 的默认级别是 **warning**（02 §9）——若实现报 info 就是红，
    即使「现象出现了」也不算符合默认级别（fixtures/README §4 D-1 已登记该偏差，登记≠通过）。
"""

AC = "AC-16"
TITLE = "lint 整表 13 行"
SPEC = "04 §三 AC-16；02 §9 lint 表（13 行）；03 §4 默认级别；03 §2.3 退出码与 --level"

# (序号, 02 §9 行名, 期望码, 02 §9 默认级别, 反例文件)
LINT_TABLE = [
    (1, "孤立实体", "ONTO-LINT-001", "warning", "tests/fixtures/lint/01-isolated-entity.onto"),
    (2, "缺失标签/描述", "ONTO-LINT-002", "info", "tests/fixtures/lint/02-missing-label.onto"),
    (3, "悬空引用", "ONTO-REF-001", "error", "tests/fixtures/lint/03-dangling-ref.onto"),
    (4, "基数冲突", "ONTO-CARD-001", "error", "tests/fixtures/lint/04-cardinality.onto"),
    (5, "非法环", "ONTO-CYCLE-001", "error", "tests/fixtures/lint/05-cycle.onto"),
    (6, "重复键", "ONTO-KEY-001", "error", "tests/fixtures/lint/06-dup-key.onto"),
    (7, "证据缺失", "ONTO-EVID-001", "error", "tests/fixtures/lint/07-missing-evidence.onto"),
    (8, "过期主张", "ONTO-LINT-003", "warning", "tests/fixtures/lint/08-expired-claim.onto"),
    (9, "冲突主张", "ONTO-LINT-004", "warning", "tests/fixtures/lint/09-conflicting-claim.onto"),
    (10, "schema 漂移", "ONTO-LINT-005", "warning", "tests/fixtures/lint/10-schema-drift.onto"),
    (11, "未使用类型", "ONTO-LINT-006", "info", "tests/fixtures/lint/11-unused-type.onto"),
    (12, "命名不一致", "ONTO-LINT-007", "info", "tests/fixtures/lint/12-naming-inconsistent.onto"),
    (13, "导出不兼容", "ONTO-LINT-008", "warning", "tests/fixtures/lint/13-inexpressible.onto"),
]

# 03 §2.3：只有 error 级诊断让退出码变 1。
_EXIT_FOR_LEVEL = {"error": "eq:1", "warning": "eq:0", "info": "eq:0"}


def _row_step(row):
    idx, name, code, level, fixture = row
    return {
        "id": "AC-16/L%02d %s" % (idx, name),
        "spec": "lint --json --level info 于反例：报 %s 且 severity=%s（02 §9 第 %d 行）；"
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


STEPS = [_row_step(r) for r in LINT_TABLE]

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
