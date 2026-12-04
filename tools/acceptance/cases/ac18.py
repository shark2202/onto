# -*- coding: utf-8 -*-
"""AC-18 适配器契约：内置适配器与测试用 stub 适配器加载同一模型，诊断集合与规范化
JSON-LD 输出一致，且核心无需修改。

判据出处（只读规格，不读实现）：
  04 §三 AC-18：前置「内置适配器与测试用 stub 适配器」；操作「通过两者加载同一模型并导出
               JSON-LD」；期望证据「校验诊断集合一致；规范化 JSON-LD 输出一致；核心无需修改」。
  01 R-16（P2）：「存储、导出、渲染通过接口扩展；v1 内置快照存储，后续可接 PostgreSQL/Neo4j；
                **不执行第三方任意代码**」。
  02 §一：适配器「通过接口注册，不修改内核」。
  02 §10.1：JSON-LD 是主格式；`@context` 必须含 `"@version": 1.1`、每个 `namespace` 前缀映射到
               自己的 IRI、禁止占位域名、未声明前缀不得出现（第 3/5 条）。
  04 §一 第 6 条：合规由**真正的 JSON-LD 处理器**判定（expansion），不得用正则解析文本。

这条 AC 的可判定形状（三件事，缺一不可）：
  ① 内置适配器（v1 的快照存储）能加载同一模型并导出 JSON-LD —— 现在可观测；
  ② **第二条载入路径**（stub 适配器）走同一内核、给出同一诊断集合与同一份规范化 JSON-LD；
  ③ 「核心无需修改」= 两条路径的产物逐字节相同（适配器只换存储/导出实现，不改内核语义）。

②③ 只能通过**规格定义过的入口**观测。03 §2.1 的命令表里有 `eval/validate/lint/query/diff/
merge/export/render/tx/mcp/spec/owl`，**没有适配器/插件入口**；02 §一 说适配器「通过接口注册」，
但 03 没有给出任何注册面（没有 `--adapter`、没有 `ONTO_ADAPTER`、没有 `onto adapter` 子命令）。
所以本用例不发明入口：S2 用 `needs_cmd: {"name": "adapter"}` 记 **NOT-RUN** 并写明理由，
入口一旦在 03 里定义，把 S2 的 argv 换成规格定义的形态即可，判据不用重写。

**我们不自造一个"第二条路径"来凑绿**：拿 DSL 前端与 JSON-LD 前端当两条"适配器"是 AC-07 的判据面
（那是「同一模型往返」），拿两种导出格式当两个适配器更是拿判据本身当实现。适配器是**存储/导出实现**
的替换点（R-16 原文），不是输入格式的替换点。

因此本用例的三态是 **NOT-RUN**（S1 PASS / S2 NOT-RUN）——「缺载入面」不等于「适配器契约已满足」。
"""

AC = "AC-18"
TITLE = "适配器契约（内置与 stub 适配器同语义）"
SPEC = ("04 §三 AC-18；01 R-16（P2 适配器通过接口扩展、不执行第三方任意代码）；"
        "02 §一 适配器注册不改内核；02 §10.1 @context 规范；04 §一 第 6 条 JSON-LD 由真处理器判定")

_MODEL = "tests/fixtures/valid/pv.onto"

STEPS = [
    {
        "id": "AC-18/S1 内置适配器加载同一模型并导出 JSON-LD",
        "spec": "内置快照存储（R-16 的 v1 内置适配器）加载 pv.onto ⇒ exit=0、零 error；"
                "导出的 JSON-LD 必须过 02 §10.1 的 @context 规范（@version 1.1、无占位域名、"
                "expansion 后全是绝对 IRI）——这是两侧比对的基准件",
        "fixtures": [_MODEL],
        "argv": ["export", "--format", "jsonld", "--out", "{rel}/builtin.jsonld",
                 "--json", "{rel}/pv.onto"],
        "exit": "eq:0",
        "capture_json": {"builtin_env": ["$"]},
        "checks": [
            ("no_error_diagnostics",),
            ("file_exists", "{work}/builtin.jsonld"),
            ("json_at", "{work}/builtin.jsonld", "@context.@version", "jeq:1.1"),
            ("jsonld_expands_absolute", "{work}/builtin.jsonld"),
            ("text_lacks", "{work}/builtin.jsonld", "example.com,example.org,onto.example"),
        ],
    },
    {
        "id": "AC-18/S2 stub 适配器加载同一模型（需规格定义的适配器入口）",
        "spec": "04 AC-18 的核心比对面：**第二条载入路径**（测试用 stub 适配器）必须给出与 S1 "
                "相同的诊断集合与相同的规范化 JSON-LD。观测前提是规格里有适配器入口。",
        # 03 §2.1 的命令表里没有适配器/插件入口 ⇒ 这条比对面**不可观测**。
        # 归 NOT-RUN（缺入口不是「输出不符」），且绝不折算 PASS。
        "needs_cmd": {"name": "adapter",
                      "why": "03 §2.1 的命令表未定义适配器入口（`onto adapter` / `--adapter` / "
                             "`ONTO_ADAPTER` 均不在规格里），R-16 的 P2 适配器尚无命令行面；"
                             "没有第二条载入路径就没有「两者一致」可判"},
        "fixtures": [_MODEL],
        "argv": ["eval", "--json", "{rel}/pv.onto"],
        "exit": "eq:0",
        "checks": [("no_error_diagnostics",)],
    },
]
