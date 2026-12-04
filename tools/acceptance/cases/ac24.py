# -*- coding: utf-8 -*-
"""AC-24 PROV-O + OWL-Time 映射：证据 → `prov:wasDerivedFrom`；业务时间 → OWL-Time
`time:hasBeginning`/`time:hasEnd`；事务时间 → `onto:txFrom`/`onto:txTo` 且**在文件头声明**；
回读后证据引用与时态字段**一个不丢**。

判据出处（只读规格，不读实现）：
  04 §三 AC-24：带 `@evidence` 与双时态的模型，`onto export --format jsonld`；期望四件事：
               证据映射为 `prov:wasDerivedFrom`；业务时间映射为 `time:hasBeginning`/`time:hasEnd`
               （OWL-Time）；事务时间映射为 `onto:txFrom`/`onto:txTo` 且在文件头声明；
               回读后证据引用与时态字段**一个不丢**。
  02 §10.1：同上四条映射；「事务时间无标准，保留 `onto:txFrom`/`onto:txTo` 并在文件头声明」。
  02 §10.1 第 4 条：保留前缀固定 —— `prov` = `http://www.w3.org/ns/prov#`、
               `time` = `http://www.w3.org/2006/time#`，所以「在文件头声明」的可判定形式就是
               `@context` 里键 `prov`/`time`/`onto` 在场（JSON-LD 的"文件头"就是 `@context`）。
  04 §一 第 6 条：JSON 用 JSON 解析器 —— 本用例读 `@graph` 的节点字典，不 grep 文本。

样本为什么是自己写的 `samples/jsonld/ac24-bitemporal.jsonld`（而不是 `tests/fixtures/temporal/`）：
  · `tests/fixtures/temporal/evidence-temporal.onto`（DSL 面）在自己文件头里写明「双时态**不可表达**」
    （03 §6 没有业务时间/事务时间语法，实体一律 `Bitemporal::new()`）；
  · 同目录的 `evidence-temporal.jsonld` 的 `@context` **没有** `"@version": 1.1`，被本实现的
    importer 按 02 §10.1 第 1 条正确拒绝（`ONTO-EXPORT-001`）—— 它是 AC-07 的样本，不是 AC-24 的。
  `tests/fixtures/**` 归 @fixtures（R1 不越界），所以在自己目录里提供一份**合规**的双时态样本：
  带 `@version: 1.1`、四个时态字段（`time:hasBeginning`/`time:hasEnd`/`onto:txFrom`/`onto:txTo`）
  与一条 `prov:wasDerivedFrom` 证据引用。

「一个不丢」的可判定形式：**导出 → 回读 → 再导出**，第二次导出的字节必须与第一次相同
（`sha_equal`），且节点上的四个时态字段与证据引用第二次仍然逐字段在场（`jsonld_node_field` × 5）。
只比「字段在场」会被「值被换成 null」骗过；只比字节会被「两次都丢」骗过 —— 两个一起判才闭合。
"""

AC = "AC-24"
TITLE = "PROV-O 证据与 OWL-Time 双时态映射"
SPEC = ("04 §三 AC-24；02 §10.1（证据/双时态映射与文件头声明）；02 §10.1 第 4 条（保留前缀固定）；"
        "04 §一 第 6 条（JSON 用解析器）")

SAMPLE = "tools/acceptance/samples/jsonld/ac24-bitemporal.jsonld"
NODE = "pv:Device/D1"
TX_FROM = "2024-01-02T03:04:05Z"
TX_TO = "2025-01-02T03:04:05Z"
VALID_FROM = "2024-01-01T00:00:00Z"
VALID_TO = "2024-12-31T23:59:59Z"


def _mapped(path_tpl):
    """四个时态字段 + 证据引用的映射断言（导出前后同一套，避免只判一侧）。"""
    return [
        ("jsonld_node_field", path_tpl, NODE, "prov:wasDerivedFrom",
         'jeq:["pv:Evidence/E1"]'),
        ("jsonld_node_field", path_tpl, NODE, "time:hasBeginning", "eq:" + VALID_FROM),
        ("jsonld_node_field", path_tpl, NODE, "time:hasEnd", "eq:" + VALID_TO),
        ("jsonld_node_field", path_tpl, NODE, "onto:txFrom", "eq:" + TX_FROM),
        ("jsonld_node_field", path_tpl, NODE, "onto:txTo", "eq:" + TX_TO),
    ]


STEPS = [
    {
        "id": "AC-24/S1 读入双时态样本",
        "spec": "04 AC-24 的前置：带证据与双时态的模型必须能读入且不报 error（读不进来就无从判映射）",
        "fixtures": [SAMPLE],
        "argv": ["eval", "--json", "{rel}/ac24-bitemporal.jsonld"],
        "exit": "eq:0",
        "checks": [("no_error_diagnostics",)],
    },
    {
        "id": "AC-24/S2 导出 JSON-LD：四条映射逐条在场",
        "spec": "04 AC-24 四条期望：prov:wasDerivedFrom / time:hasBeginning / time:hasEnd / "
                "onto:txFrom / onto:txTo；且 @context（= 文件头）声明 prov/time/onto 三个前缀",
        "fixtures": [SAMPLE],
        "argv": ["export", "--format", "jsonld", "--out", "{rel}/mapped.jsonld",
                 "--json", "{rel}/ac24-bitemporal.jsonld"],
        "exit": "eq:0",
        "checks": _mapped("{work}/mapped.jsonld") + [
            ("jsonld_context_declares", "{work}/mapped.jsonld", "prov,time,onto"),
            ("jsonld_expands_absolute", "{work}/mapped.jsonld"),
        ],
    },
    {
        "id": "AC-24/S3 回读再导出：字节与字段都不丢",
        "spec": "04 AC-24 第 4 句「回读后证据引用与时态字段一个不丢」：导出 → 回读（eval）→ 再导出，"
                "第二次导出的字节与第一次**逐字节相同**，且五个字段逐条仍在场",
        "fixtures": [SAMPLE],
        "requires_files": ["{work}/mapped.jsonld"],
        "argv": ["export", "--format", "jsonld", "--out", "{rel}/again.jsonld",
                 "--json", "{rel}/mapped.jsonld"],
        "exit": "eq:0",
        "checks": _mapped("{work}/again.jsonld") + [
            ("sha_equal", "{work}/mapped.jsonld", "{work}/again.jsonld"),
        ],
    },
]
