# -*- coding: utf-8 -*-
"""AC-30 双入口同源：同一份 OWL 2 本体经 CLI 与 MCP 必须得到**同一诊断集合**。

判据出处（只读规格，不读实现）：
  04 §三 AC-30：同一份 OWL 2 本体，分别经 CLI（`onto owl check --json`）与
               MCP（`owl_check`）跑；两端**诊断集合完全一致**（码/severity/subject
               三元组的有序集合相等）；信封结构一致；MCP 五工具都在且都不含推理工具
               （`owl_reason`/`classify`/`consistency` 必须不存在）。
  02 §19.7（双入口）：每个 OWL 能力同时在 CLI 与 MCP 暴露且**同源**——两端调同一个库函数、
               产出同一个 03 §3.1 信封、给出同一诊断集合；禁止「CLI 做了 MCP 没做」
               或「MCP 多做了 CLI 没有的检查」（那是两套判据，迟早分叉）。
  03 §5：`owl_import` / `owl_export` / `owl_check` / `owl_profile` / `owl_render` 五个工具，
               参数 `path`/`format`/`view`/`out`；**不做**推理工具（NG-01 仍然有效）。
  04 §三 AC-26：结构违规样本的 `onto owl check --json` 退出码 1（本用例复用这条口径）。

「同一诊断集合」的可判定形式 = **三元组多重集**（排序后逐条相等）：
  · 比 `message` 会把「两套话术」判红，比条数会让「换了个实体」判绿；
  · 只比 `code` 会让「点错了实体/级别写错」判绿 —— 所以 severity 与 subject 必须一起比；
  · 排序后逐条比（而不是 set）：重复条数不同也是不同集合。
本用例的样本刻意让**两条违规共用同一个码（ONTO-TYPE-001）但 subject 不同**（非简单属性
`ac30#p` 与 punning `ac30#i`），这样「只对 code」「只数条数」的弱判据都过不了。

**空集侧也要判**（干净样本）：两端都必须报 0 条。只判违规侧的话，一个「永远返回同一份
诊断」的实现也能过；只判空集侧则等于什么都没判。两侧都判，且违规侧要求 >=1 条
（拒绝空对空）。

**未上岗就 NOT-RUN，不折算 PASS**：
  · CLI 侧 `needs_cmd: owl` —— 03 §2.1 的命令表里有 `onto owl`，`--help` 里没有 ⇒ 命令面没接完；
  · MCP 侧 `require_tools` —— `tools/list` 里没有 `owl_check` ⇒ 工具面没接完。
两者都按 @lead 既有口径归 NOT-RUN（「缺入口」不是「输出不符」），
入口合入后同一条用例自动变成可判定，判据一个字不用改。

样本为什么放在 tools/acceptance/samples/**：本用例需要「一份真能报出结构违规的 OWL 2 文档」，
而 `tests/fixtures/**` 归 @fixtures（R1 不越界），且该样本此前并不存在（04 AC-26/30 无样本）。
文件是**判据的取材**，不是产品产物；两段内容确定性写出，不带时间/随机/绝对路径。
建议 @fixtures 后续把它挪进 `tests/fixtures/owl/` 并在 README 登记，届时改这两行 fixtures 即可。
"""

AC = "AC-30"
TITLE = "CLI/MCP 双入口同源"
SPEC = ("04 §三 AC-30（诊断三元组有序集合相等 + 信封结构一致 + OWL 工具面与 03 §五 集合相等"
        "且无推理工具）；02 §19.7 双入口同源；03 §五 OWL 工具表（反解，不抄写）；"
        "NG-01（不提供推理入口）")

VIOLATIONS = "tools/acceptance/samples/owl/ac30-violations.ofn"
CLEAN = "tools/acceptance/samples/owl/ac30-clean.ofn"

# `@spec` = 期望集合与禁用集合都从 03 §五 反解（brief #344）。写死清单的代价已经实测：
# §五 从「OWL 五工具」改成七工具后，写死五个的这条会报「多出 owl_edit/owl_diff」——假红，
# 而实现是对的。
OWL_TOOLS = "@spec"
REASONING_TOOLS = "@spec"

STEPS = [
    {
        "id": "AC-30/S1 CLI owl check 结构违规样本",
        "spec": "04 AC-30 + AC-26：`onto owl check --json` 对含 2 条结构违规的 OWL 2 文档 exit=1，"
                "诊断非空且每条都带码/severity/subject（这是「同一诊断集合」的 CLI 侧基准）",
        "needs_cmd": "owl",
        "fixtures": [VIOLATIONS],
        "argv": ["owl", "check", "--json", "{rel}/ac30-violations.ofn"],
        "exit": "eq:1",
        "capture_json": {"cli_violations": ["diagnostics"], "cli_violations_env": ["$"]},
        "checks": [
            ("diag_count_at_least", 1),
            ("all_codes_known",),
            ("no_internal",),
            ("diag_subjects_nonempty", "cli:cli_violations"),
        ],
    },
    {
        "id": "AC-30/S2 MCP owl_check 同一本体 ⇒ 诊断集合必须与 CLI 相同",
        "spec": "04 AC-30 的核心判据：两端（码/severity/subject）有序集合相等；信封字段集一致；"
                "MCP 的 OWL 工具面恰为 03 §五 表里那几个（反解），且不含 NG-01 的推理工具",
        "needs_cmd": "mcp",
        "fixtures": [VIOLATIONS],
        "mcp": {
            "require_tools": ["owl_import", "owl_export", "owl_check",
                              "owl_profile", "owl_render"],
            "calls": [{"tool": "owl_check", "args": {"path": "{rel}/ac30-violations.ofn"}}],
        },
        "exit": "eq:0",
        "checks": [
            ("mcp_owl_toolset", OWL_TOOLS, REASONING_TOOLS),
            ("mcp_envelopes", 1),
            ("mcp_alive",),
            ("diag_triples_equal", "cli_violations", 0),
            ("envelope_keys_equal", "cli_violations_env", 0),
        ],
    },
    {
        "id": "AC-30/S3 CLI owl check 干净样本",
        "spec": "空集侧：干净 OWL 2 文档 CLI 侧 exit=0 且**零**诊断（拒绝「永远报同一份诊断」的实现）",
        "needs_cmd": "owl",
        "fixtures": [CLEAN],
        "argv": ["owl", "check", "--json", "{rel}/ac30-clean.ofn"],
        "exit": "eq:0",
        "capture_json": {"cli_clean": ["diagnostics"]},
        "checks": [
            ("diag_count_eq", 0),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-30/S4 MCP owl_check 同一干净样本 ⇒ 两端都必须是 0 条",
        "spec": "空集侧的同一性：MCP 侧也必须是 0 条（两端「无诊断」也算同一诊断集合）",
        "needs_cmd": "mcp",
        "fixtures": [CLEAN],
        "mcp": {
            "require_tools": ["owl_check"],
            "calls": [{"tool": "owl_check", "args": {"path": "{rel}/ac30-clean.ofn"}}],
        },
        "exit": "eq:0",
        "checks": [
            ("mcp_envelopes", 1),
            ("diag_triples_equal", "cli_clean", 0),
        ],
    },
]
