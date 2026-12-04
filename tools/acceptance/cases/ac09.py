# -*- coding: utf-8 -*-
"""AC-09 SVG 确定性：同一模型连续渲染两次，两个文件 SHA-256 相同；文件内无时间戳、随机 ID、绝对路径。

判据出处（只读规格，不读实现）：
  04 §三 AC-09：同一模型；连续渲染两次 SVG；两个文件 SHA-256 相同；
               文件内无时间戳、随机 ID、绝对路径。
  04 §3.1：字节一致判定用 `onto render --view schema --out a.svg …` 两次再比哈希。
  04 §9.1：输出中不得出现当前时间、随机 UUID、进程 ID、绝对路径、哈希表中的非稳定顺序。
  04 §八 SVG 行：可被标准解析器读取。
  03 §2.1/§2.2：`render --view <…> --out <path>`。

「两次 SHA 相同」为什么不复用 `sha_recorded`：
  `sha_recorded` 比的是**同一路径**跨步骤（事务回滚场景）。AC-09 是**两个不同文件**的字节相等，
  语义不同（同路径不重写也可能恒等）。这里单摆成 `sha_equal`：两侧都必须存在且非空，
  再比 sha256；任一不存在先红（拒绝「两个都不存在所以相等」的假绿）。

「随机 ID」怎么判：随机 ID 会让两次渲染不同 ⇒ 已被 sha_equal 覆盖；
  额外再查 UUID 形状（04 §9.1 明列）与带时刻的当前时间、pid、家目录/临时目录绝对路径。
  业务日期（如 valid_from）**不在**禁止集内——那是数据，不是不确定性。
"""

AC = "AC-09"
TITLE = "SVG 确定性"
SPEC = "04 §三 AC-09；04 §3.1 字节一致；04 §9.1 确定性输出；04 §八 SVG；03 §2.1/§2.2 render"

STEPS = [
    {
        "id": "AC-09/S1 第一次渲染",
        "spec": "render --view schema --out a.svg：exit=0；产物存在、可被 XML 解析器读取、"
                "不含时间戳/UUID/PID/绝对路径",
        "fixtures": ["tests/fixtures/valid/pv.onto"],
        "argv": ["render", "--view", "schema", "--out", "{rel}/a.svg", "--json",
                 "{rel}/pv.onto"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/a.svg"),
            ("xml_parses", "{work}/a.svg"),
            ("file_text_clean", "{work}/a.svg", "deterministic-output"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-09/S2 第二次渲染并比 SHA-256",
        "spec": "render --view schema --out b.svg：exit=0；a.svg 与 b.svg 逐字节相同（04 §3.1）",
        "fixtures": ["tests/fixtures/valid/pv.onto"],
        "argv": ["render", "--view", "schema", "--out", "{rel}/b.svg", "--json",
                 "{rel}/pv.onto"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/b.svg"),
            ("sha_equal", "{work}/a.svg", "{work}/b.svg"),
            ("xml_parses", "{work}/b.svg"),
            ("file_text_clean", "{work}/b.svg", "deterministic-output"),
        ],
    },
]
