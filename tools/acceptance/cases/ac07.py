# -*- coding: utf-8 -*-
"""AC-07 导出 JSON-LD 后回读必须同构（五类计数 + 04 §3.2 的四项）。

判据出处：
  01 七、AC-07：导出为 JSON-LD 再导入，节点数、边数、标识和属性值一致；差异为零。
  04 三 / §12.1 AC-07：`export --format jsonld --out …` → `eval --json …a.jsonld`；导出=0、回读=0、
                      无诊断（成功即空诊断）；回读后节点数、边数、标识集合、属性值与源一致。
  03 §2.1：**输入格式按扩展名/内容自动识别**，`.jsonld` 走 JSON-LD 回读（裁决 12）——
          所以「回读入口」就是 `eval`。03 §2.1 命令表里**没有** `import` / `inspect`
          （`inspect` 只在 03 §5.2 的 MCP 工具面），本条**不得**再依赖它们。
  04 §3.2：同构判定 = 节点集合（按标识）、边集合（按 from,type,to）、每节点类型与属性值、双时态字段。
  04 §八：JSON-LD 回读**允许的损失 = 无** ⇒ 属性定义（properties）与断言（assertions）也在比对里。

五类计数（brief #174）：entities / relations / types / properties / assertions —— 逐项相等，
**一项都不许从比对里删**（`check.py` 的 `RT_COUNT_KEYS` 是唯一定义处）。

两个样本刻意分工，让五类各自都不是 0==0 的空对空（`nonzero` 参数把它钉进判据：
某类的**源侧**计数为 0 即 FAIL，因为那一类根本没被观测到）：
  · valid/pv.onto          → entities 3 / relations 2 / types 3 / properties 11 / assertions 0
  · valid/assertions.onto  → entities 2 / relations 0 / types 2 / properties  4 / assertions 2
分工的必要性来自实测缺陷（@lead 复现）：JSON-LD 导出曾静默丢掉属性定义与断言 ——
pv.onto 的 properties 11→0、assertions.onto 的 assertions 2→0。只用一个样本会漏掉一半。

已知边界（自陈，不掩饰）：本用例**不比** `model.schema` 内部结构（如 `PropertyDef.datatype`），
04 §3.2 只列四项；schema 层的数量损失由五类计数里的 `types` / `properties` 抓住。
"""

import os

AC = "AC-07"
TITLE = "JSON-LD 回读同构"
SPEC = ("01 §七 AC-07；04 §三/§3.2/§12.1；03 §2.1（.jsonld 由 eval 自动识别）；"
        "04 §八（JSON-LD 允许的损失=无）；brief #174（五类计数）")

# (工作名, fixture, 本样本必须真带内容的类别)
SAMPLES = [
    ("pv", "tests/fixtures/valid/pv.onto", "entities,relations,types,properties"),
    ("assertions", "tests/fixtures/valid/assertions.onto", "entities,types,properties,assertions"),
]

STEPS = []
for _key, _fx, _nonzero in SAMPLES:
    _base = os.path.basename(_fx)
    _src = "%s_src" % _key
    _rt = "%s_rt" % _key
    STEPS += [
        {
            "id": "AC-07/%s-S1 导出 JSON-LD" % _key,
            "spec": "export --json --format jsonld --out %s.jsonld 于 %s：exit=0、产出可解析 JSON、"
                    "空诊断。带 --json 才输出信封（03 §1.2）；不带时是自由文本，码表与字段都无从判定"
                    % (_key, _base),
            "fixtures": [_fx],
            "argv": ["export", "--json", "--format", "jsonld",
                     "--out", "{rel}/%s.jsonld" % _key, "{rel}/%s" % _base],
            "exit": "eq:0",
            "checks": [
                ("file_exists", "{work}/%s.jsonld" % _key),
                ("file_json", "{work}/%s.jsonld" % _key),
                ("codes_subset_of", []),
                ("all_codes_known",),
                ("no_internal",),
            ],
        },
        {
            "id": "AC-07/%s-S2 源侧基线（计数 + 标识集合）" % _key,
            "spec": "eval --json --out %s.src.snap 于源 %s：exit=0、空诊断。把源侧的 data.counts"
                    "（五类）与 data.identity（节点/边/类型标识集合）记成基线，顺带落一份规范快照"
                    "供 S3 做 04 §3.2 的逐条同构比对" % (_key, _base),
            "fixtures": [_fx],
            "argv": ["eval", "--json", "--out", "{rel}/%s.src.snap" % _key, "{rel}/%s" % _base],
            "exit": "eq:0",
            "capture_json": {
                "%s_counts" % _src: ["data.counts"],
                "%s_identity" % _src: ["data.identity"],
            },
            "checks": [
                ("file_exists", "{work}/%s.src.snap" % _key),
                ("codes_subset_of", []),
                ("all_codes_known",),
                ("no_internal",),
            ],
        },
        {
            "id": "AC-07/%s-S3 回读 + 同构比对" % _key,
            "spec": "eval --json %s.jsonld 回读（03 §2.1 自动识别 .jsonld，裁决 12；不需要 import/inspect）："
                    "exit=0 且空诊断；与 S2 的源基线比对 —— ①五类计数（entities/relations/types/"
                    "properties/assertions）逐项相等 ②identity 标识集合全等（04 §3.2 前两项）"
                    "③规范快照的 entities/relations/assertions 同构（04 §3.2 属性值与双时态）"
                    % _key,
            "argv": ["eval", "--json", "--out", "{rel}/%s.rt.snap" % _key,
                     "{rel}/%s.jsonld" % _key],
            "exit": "eq:0",
            "capture_json": {
                "%s_counts" % _rt: ["data.counts"],
                "%s_identity" % _rt: ["data.identity"],
            },
            "checks": [
                ("file_exists", "{work}/%s.rt.snap" % _key),
                ("codes_subset_of", []),
                ("all_codes_known",),
                ("no_internal",),
                ("counts_five", "%s_counts" % _src),
                ("counts_five", "%s_counts" % _rt),
                ("counts_equal", "%s_counts" % _src, "%s_counts" % _rt, _nonzero),
                ("identity_equal", "%s_identity" % _src, "%s_identity" % _rt),
                ("snapshots_isomorphic", "{work}/%s.src.snap" % _key,
                 "{work}/%s.rt.snap" % _key),
            ],
        },
    ]
