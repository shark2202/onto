# -*- coding: utf-8 -*-
"""AC-14 基准记录：1 万节点/5 万边的校验、查询、渲染，记录耗时并同 N-01 初定目标比较。

判据出处（只读规格，不读实现）：
  04 §三 AC-14：基准场景；1 万节点/5 万边校验、查询、渲染；记录耗时、内存、退出码；
               与 N-01 初定目标比较；超限在报告中说明。
  01 N-01：参考机器上 1 万节点/5 万边校验 ≤2 秒、路径查询 ≤500 毫秒、SVG 渲染 ≤3 秒；
           10 万节点可加载。**初定目标**。
  04 §9.2：记录 p50、p95 与最大值；超限**不是自动失败**，但必须在验收报告中说明原因、
           影响和后续处理；**不得静默修改目标**。
  04 §9.2 规模表：渲染场景是 2000 节点/5000 边，与「1 万/5 万」不同 —— 两条都在文档里，
           本用例按 §9.2 的更具体规模跑渲染（10 万/2 万级渲染另有硬上限，见 03 §4 LIMIT-001）。

三处如实交代（不掩盖）：
  ① **渲染规模**用 2000 节点/5000 边（04 §9.2 明写），不是 1 万/5 万。理由：04 §三 与 §9.2 对渲染
     规模不一致，取更具体的一处；差异已上板（@packaging #208 第 4 条同样登记过）。
  ② **内存**只在能取到时记录（`/usr/bin/time -l` 的 maxrss）；取不到就是「未记录」，
     不编一个数字。本用例把耗时与退出码当硬证据，内存当**必须出现或明确缺席**的记录项。
  ③ **N-01 只在 release 构建上比对**（01 N-01 是「参考机器」上的目标；debug 构建不是同一把尺子）。
     debug 二进制下只记录、不比对，且这句会打印在证据里 —— 不是静默跳过。
     release 下超限**不直接红**，但必须**已被声明**：检查器去 BENCH.md 对应组那一行机检
     「超限/未达成 + 原因归因（+ 影响、后续处理）」。
        · 声明了  ⇒ PASS **并必须打印一行醒目 WARN**（实测 / 目标 / 倍数）；
        · 没声明  ⇒ FAIL（04 §9.2 末句的反向门：不许靠沉默过关，也不许静默改目标）。
     声明写在 **BENCH.md**（04 §9.2 要求的「验收报告」）里，不写在这个文件里 —— 报告只有一处，
     免得判据与报告各说一套（brief #261 的矛盾就是这么来的）。

样本由检查器**确定性生成**（`_gen_layered_dsl`，写在 check.py 里），不入仓库、不入 fixtures：
1 万节点/5 万边的 DSL 文本有几十万行，进 git 只会让每次 clone 付代价，且它就是参数生成的。
"""

AC = "AC-14"
TITLE = "基准记录"
SPEC = "04 §三 AC-14；01 N-01；04 §9.2 确定性/性能；04 §八 跨格式"

# 04 §9.2：超限不是自动失败，但必须说明。声明的**唯一位置**是 BENCH.md（验收报告），
# 这里只声明「本步的量对应报告里的哪一组」—— 组号是判据的一部分，写错了就查不到行，直接红。
# 机检内容见 check.py `bench_md_declaration`：超限标记 + 原因/归因 + 影响 + 后续处理。
BENCH_MD_GROUPS = {
    "AC-14/S2": 1,   # BENCH.md §二 组 1「校验 validate」              → N-01 ≤ 2000 ms
    "AC-14/S3": 3,   # BENCH.md §二 组 3「路径查询 query（三跳）」     → N-01 ≤ 500 ms
    "AC-14/S5": 4,   # BENCH.md §二 组 4「渲染 render --view instance」→ N-01 ≤ 3000 ms
}

STEPS = [
    {
        "id": "AC-14/S1 生成 1 万节点/5 万边样本",
        "spec": "确定性生成规模样本（1000 Station + 3000 Device + 6000 Alarm = 10000 节点；"
                "located_at 3000 + raises 47000 = 50000 边），落在 --root 之内",
        "generate": {"kind": "scale-10k50k", "path": "{work}/scale-10k50k.onto"},
        "exit": "eq:0",
        "checks": [
            ("data_field", "nodes", "int_eq:10000"),
            ("data_field", "edges", "int_eq:50000"),
            ("data_field", "bytes", "int_pos"),
        ],
    },
    {
        "id": "AC-14/S2 校验 1 万节点/5 万边",
        "spec": "validate --json：exit=0（规模合法）；耗时与 N-01 的 2000 ms 比较并记录",
        "bench": "AC-14/S2",
        "argv": ["validate", "--json", "{rel}/scale-10k50k.onto"],
        "exit": "eq:0",
        "checks": [
            ("bench_under", "AC-14/S2", 2000),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-14/S3 三跳路径查询 1 万节点/5 万边",
        "spec": "query 'Station -> Device -> Alarm' --format json：exit=0、结果行非空；"
                "耗时与 N-01 的 500 ms 比较并记录（行数即 04 §9.2 的「结果行数」）",
        "bench": "AC-14/S3",
        "argv": ["query", "Station -> Device -> Alarm", "--format", "json",
                 "--limit", "200000", "--json", "{rel}/scale-10k50k.onto"],
        "exit": "eq:0",
        "checks": [
            ("bench_under", "AC-14/S3", 500),
            ("data_field", "rows", "list_nonempty"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-14/S4 生成渲染规模样本（2000 节点/5000 边）",
        "spec": "确定性生成 200 + 600 + 1200 = 2000 节点、600 + 4400 = 5000 边（04 §9.2 渲染场景）",
        "generate": {"kind": "scale-2k5k", "path": "{work}/scale-2k5k.onto"},
        "exit": "eq:0",
        "checks": [
            ("data_field", "nodes", "int_eq:2000"),
            ("data_field", "edges", "int_eq:5000"),
        ],
    },
    {
        "id": "AC-14/S5 渲染 2000 节点/5000 边",
        "spec": "render --view instance：exit=0、产物非空；耗时与 N-01 的 3000 ms 比较并记录",
        "bench": "AC-14/S5",
        "argv": ["render", "--view", "instance", "--out", "{rel}/big.svg", "--json",
                 "{rel}/scale-2k5k.onto"],
        "exit": "eq:0",
        "checks": [
            ("bench_under", "AC-14/S5", 3000),
            ("file_exists", "{work}/big.svg"),
            ("xml_parses", "{work}/big.svg"),
            ("data_field", "stats.nodes", "int_pos"),
        ],
    },
]
