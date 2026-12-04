# -*- coding: utf-8 -*-
"""AC-07 导出 JSON-LD 后回读必须同构（节点/边/标识/属性/双时态一致）。

判据出处：
  01 七、AC-07：导出为 JSON-LD 再导入，节点数、边数、标识和属性值一致；差异为零。
  04 三、AC-07：导出 JSON-LD 再导入；节点数、边数、标识、属性值一致；差异报告为空。
  04 §3.2：同构判定 = 节点集合（按标识）、边集合（按 from,type,to）、每节点类型与属性值、双时态字段。
  03 §2.2：export --format jsonld --out <path>。

已知缺口（本轮即判 NOT-RUN 的原因，写死在这里而不是靠猜）：
  03 §2.1 命令表**没有** import / 回读入口；`inspect`（能给出 counts 与图内容）只在 MCP 里（03 §5.2）。
  因此 CLI 级没有"把 JSON-LD 读回图"的命令，也没有可读的节点/边计数 → 04 §3.2 的逐项比对无从取证。
  缺的两样：①「JSON-LD → 图」的 CLI 入口；②一个可读节点/边/属性计数的命令面。
  不为凑 PASS 而替换成"导出两次字节一致"（那是 AC-09 确定性，不是同构）。
"""

AC = "AC-07"
TITLE = "JSON-LD 回读同构"
SPEC = "01 §七 AC-07；04 §三 AC-07；04 §3.2 同构判定；03 §2.2 export；缺 import 入口见 03 §2.1"

STEPS = [
    {
        "id": "AC-07/S1 导出",
        "spec": "export --json --format jsonld --out 于 valid/pv.onto：exit=0、产出文件存在且是可解析 JSON；"
                "--json 才输出信封（03 §1.1/§1.2），不带 --json 时是自由文本、无从判码表",
        "fixtures": ["tests/fixtures/valid/pv.onto"],
        "argv": ["export", "--json", "--format", "jsonld", "--out", "{rel}/a.jsonld",
                 "{rel}/pv.onto"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/a.jsonld"),
            ("file_json", "{work}/a.jsonld"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-07/S2 回读+计数",
        "spec": "同构判定的前置：需要一个 CLI 回读入口与可读的节点/边计数（04 §3.2）。"
                "03 §2.1 未见该命令 → 本条 NOT-RUN，缺口见文件头注释",
        "needs_cmd": "import",
        "argv": ["import", "--json", "{rel}/a.jsonld"],
        "exit": "eq:0",
        "capture": {"model_id_imported": ["data.model_id"]},
        "checks": [
            ("diag_count_at_least", 0),
        ],
    },
    {
        "id": "AC-07/S3 同构比对",
        "spec": "把回读得到的图与原图逐项比对（04 §3.2）。缺 CLI 图读取面时无从比对 → NOT-RUN",
        "needs_cmd": "inspect",
        "argv": ["inspect", "--json", "{rel}/a.jsonld"],
        "exit": "eq:0",
        "checks": [
            ("all_codes_known",),
        ],
    },
]
