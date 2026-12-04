# -*- coding: utf-8 -*-
"""AC-12 MCP：工具面与规格集合相等；工具均返回结构化信封；非法输入不崩溃；schema 总量 ≤1500 tokens。

判据出处（只读规格，不读实现）：
  04 §三 AC-12：MCP 客户端；调用 eval、inspect、tx、query、export；
               五个工具均返回结构化信封；非法输入不崩溃；工具 schema 总量不超过 1500 tokens。
  03 §五：**工具面 = 原有五工具（eval/inspect/tx/query/export）+ OWL 2 七工具 = 12**。
          本用例**不抄写**这两个清单：`load_mcp_toolset()` 从 §五 的「原有…工具」行与
          OWL 工具表反解，并用规格自己的等式「原有 N + OWL M = **T**」校验（brief #344）。
          完整 JSON Schema 由 `onto spec --json` 输出。
  03 §5.6：工具的描述总量目标不超过 1500 tokens（04 AC-12 的口径是「工具 schema 总量不超过
          1500 tokens」——按 AC 判，**不按工具个数折算**：个数一变预算就变松，那是改松）；
          所有错误返回 `diagnostics`，**不抛裸异常**；
          单次调用输入/输出有上限，超限报 `ONTO-LIMIT-001`；参数不合法报 `ONTO-MCP-001`。
  03 §4：`ONTO-MCP-001`（MCP 错误，工具参数不合法或协议错误）。
  03 §2.1：`onto mcp` 启动 stdio MCP 服务。

为什么检查器要起一个会话（而不是跑一条命令）：
  MCP 是长连接 stdio 协议，没有「一条命令一个退出码」的形态。检查器发 JSON-RPC 请求、
  读响应，再把**结构化结果**汇总成与 03 §3.1 同形的合成信封，交给同一套断言。
  合成信封是**本检查器的观测记录**（meta.harness = acceptance-mcp-probe），不是被测实现的输出。

两处口径需要 03 补写（已在看板 note 请 @lead 裁决）：
  ① 「工具 schema 总量」的**计量方式**。03 §5.6 只给了 1500 的阈值，没说怎么数 token。
     本用例用 `ceil(utf8_bytes / 3)`：对中文（3 字节≈1 token）等值，对英文是**上界**，
     所以它是偏严的一侧（不会把超限洗成合规）。换口径需要 03 写明，且不得比它更松。
  ② 「结构化信封」的判据 = 每个 `tools/call` 的 `result` 里 `ok` 与 `diagnostics` 两个字段都在
     （03 §5.6 第一句），或它们出现在 `result.structuredContent` 里（MCP 2024-11-05 的推荐位）。
     不接受「只要没抛异常就算结构化」。

非法输入的载荷**内联在用例里**（不落 fixture）：它们是 JSON 字面量，不是模型文件；
「非法」必须由构造保证（类型错、未知工具名、非法 action），从磁盘读反而多一层可能失效的依赖。
"""

import json

AC = "AC-12"
TITLE = "MCP 工具面与预算"
SPEC = ("04 §三 AC-12；03 §五（工具面 = 原有五 + OWL 七，5.1–5.6）；03 §4 ONTO-MCP-001；"
        "03 §2.1 mcp｜待 03 补写：token 计量口径与「结构化信封」的字段判据")

# 工具面**不写死**：`@spec` = 从 03 §五 的两张表反解期望集合（brief #344 / 04 §一 第 6 条衍生）。
# 抄一份「恰为五个」进判据的后果已经实测过：03 §五 从五改到十二之后，AC-12 红的是
# 一条已经升级的契约（假红），而 red 的文案会让人去改**正确的实现**。
_SPEC = "@spec"

# 一份最小合法模型（内联给 eval 的 source）：两个类型、一个实体，无时间/随机/绝对路径。
_SRC = "\n".join([
    "namespace pv",
    "",
    "type Station {",
    "  code: string! @key",
    "}",
    "",
    "type Device {",
    "  sn: string! @key",
    "  station: Station!",
    "}",
    "",
    "relation located_at: Device -> Station { src: 1..1, dst: 0..* }",
    "",
    'entity ST1: Station { code = "S-1" }',
    'entity D1: Device { sn = "D-1" station = ST1 }',
    "",
])

STEPS = [
    {
        "id": "AC-12/S1 工具面与 schema 预算",
        "spec": "initialize + tools/list：工具面**恰为** 03 §五 定义的工具集合"
                "（原有五 + OWL 七；集合相等，多一个少一个都红）；全部工具 schema 总量 "
                "≤1500 tokens（03 §5.6，口径见文件头 ①）",
        "mcp": {"calls": []},
        "exit": "eq:0",
        "checks": [
            ("mcp_tools", _SPEC),
            ("mcp_budget", 1500),
            ("data_field", "schema_bytes", "int_pos"),
            ("data_field", "schema_tokens", "int_pos"),
            ("all_codes_known",),
        ],
    },
    {
        "id": "AC-12/S2 原有五工具各调一次都返回结构化信封",
        "spec": "依次调用 eval / inspect / tx / query / export（inspect·query·export 用 eval 返回的 "
                "model_id）：5/5 次 result 含 ok 与 diagnostics；连接在最后仍可用"
                "（04 AC-12 点名的五个调用；工具面是否包含 OWL 七由 S1 判，不在这里重复）",
        "mcp": {"calls": [
            {"tool": "eval", "args": {"source": _SRC}},
            {"tool": "inspect", "args": {"model_id": "$model_id", "lint": True}},
            {"tool": "tx", "args": {"action": "begin"}},
            {"tool": "query", "args": {"model_id": "$model_id",
                                       "query": "Station -> Device", "format": "json",
                                       "limit": 100}},
            {"tool": "export", "args": {"model_id": "$model_id", "format": "jsonld",
                                        "path": "work/mcp-out.jsonld"}},
        ]},
        "exit": "eq:0",
        "checks": [
            ("mcp_envelopes", 5),
            ("mcp_alive",),
            ("all_codes_known",),
        ],
    },
    {
        "id": "AC-12/S3 非法输入不崩溃（报 ONTO-MCP-001）",
        "spec": "三次非法调用（source 类型错 / 未知工具名 / 非法 tx action）必须各报 "
                "ONTO-MCP-001（03 §4/§5.6）；且之后 tools/list 仍可用（不抛裸异常、连接不崩）",
        "mcp": {"calls": [
            {"tool": "eval", "args": {"source": 123}},
            {"tool": "__no_such_tool__", "args": {}},
            {"tool": "tx", "args": {"action": "bogus"}},
        ]},
        "exit": "eq:0",
        "checks": [
            ("code_present", "ONTO-MCP-001"),
            ("all_codes_known",),
            ("no_internal",),
            ("mcp_alive",),
            ("data_field", "calls_ok", "int_nonneg"),
        ],
    },
]
