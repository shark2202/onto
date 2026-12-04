# -*- coding: utf-8 -*-
"""AC-06 路径查询：每行含三类实体标识、关系可回溯、结果按 ID 排序。

判据出处（只读规格，不读实现）：
  04 §三 AC-06：`fixtures/valid/pv.onto` 含 Station、Device、Alarm；
                运行 `onto query 'Station -> Device -> Alarm' --format json`；
                每行包含三类实体标识；关系可回溯；结果按 ID 排序。
  03 §2.1/§2.2：`query` 子命令、`--format json`、`--limit`。
  03 §1.1/§1.2：`--json` 是全局开关（输出单个信封）；行数据在 `data` 段。
  03 §5.4：行形状 = `{ "<段名>": "<稳定标识>", ... }`（MCP query 的 rows 与此同形）。
  03 §2.3：查询成功 = 无 error 级诊断 ⇒ 退出码 0。

两处机读形状需要 03 补写（已在看板 note 请 @lead 裁决，本文件按下列形态判）：
  ① 第 2 句「关系可回溯」在 03 §5.4 里没有字段。本用例认 `rows[*].relations`：
     n 段路径对应 n-1 跳关系标识的非空字符串数组（与 @query 在看板 #202 公开的形状一致）。
     字段名若被裁定成别的，改这一处常量即可（不放宽成「解析 message 找关系名」）。
  ② 排序键 = 按段序取(row[段名]) 组成的元组升序。这一条由「结果按 ID 排序」直接推出，
     不需要新字段。

为什么还要求 `tests/fixtures/query/path-3hop.onto`（brief #214 的交付物）：
  pv.onto 只有 1 个 Station，`Station -> Device -> Alarm` 只能查出 1 行，
  「按 ID 排序」在单行上是恒真的空判据。多行样本是这条判据的必要前提，不是额外需求。
"""

AC = "AC-06"
TITLE = "路径查询"
SPEC = ("04 §三 AC-06；03 §2.1/§2.2 query；03 §1.1/§1.2 信封；03 §5.4 行形状；03 §2.3 退出码"
        "｜待 03 补写：rows[*].relations（见文件头 ①）")

_SEGS = ("Station", "Device", "Alarm")


def _query_step(sid, fixture, note):
    return {
        "id": sid,
        "spec": "query 'Station -> Device -> Alarm' --format json：exit=0；行非空且每行含三类实体标识；"
                "每行 relations 为 2 跳关系标识（关系可回溯）；行序 = 按 ID 升序。" + note,
        "fixtures": [fixture],
        "argv": ["query", "Station -> Device -> Alarm",
                 "--format", "json", "--limit", "1000", "--json",
                 "{rel}/" + fixture.rsplit("/", 1)[-1]],
        "exit": "eq:0",
        "checks": [
            ("all_codes_known",),
            ("no_internal",),
            ("rows_segments",) + _SEGS,
            ("rows_relations", 2),
            ("rows_sorted",) + _SEGS,
        ],
    }


STEPS = [
    _query_step("AC-06/S1 pv.onto 单行", "tests/fixtures/valid/pv.onto",
                "（04 §三 点名的样本；单行只能覆盖前两句）"),
    _query_step("AC-06/S2 多行样本排序", "tests/fixtures/query/path-3hop.onto",
                "（多行才使「按 ID 排序」可判定；样本归 @fixtures #214）"),
]
