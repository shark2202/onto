#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""测试替身（TEST DOUBLE）—— **不是被测实现**。

用途只有一个：证明 tools/acceptance 的判据「会绿也会红」。
它的输出是写死的、按 fixture 文件名分发的罐头 JSON，绝不代表 onto 的真实行为。

护栏：--version 输出里带 ONTO-TEST-DOUBLE，check.py 探测到就把整轮标成 SELFTEST-ONLY：
  · 报告不接受为项目证据；
  · 不写 org/verdicts/**；
  · 检查器退出码为 4（不是 0）。
"""

import hashlib
import json
import os
import sys
import time

MARKER = "ONTO-TEST-DOUBLE"

CODES = ["ONTO-PARSE-001", "ONTO-TYPE-001", "ONTO-CARD-001", "ONTO-REF-001", "ONTO-CYCLE-001",
         "ONTO-KEY-001", "ONTO-TIME-001", "ONTO-EVID-001", "ONTO-CONFLICT-001", "ONTO-QUERY-001",
         "ONTO-EXPORT-001", "ONTO-STORE-001", "ONTO-SEC-001", "ONTO-IO-001", "ONTO-LIMIT-001",
         "ONTO-MCP-001", "ONTO-INTERNAL-001"]


def env(diags, data=None):
    return {"ok": not any(d.get("severity") == "error" for d in diags),
            "data": data or {}, "diagnostics": diags,
            "meta": {"tool": "onto", "version": "0.0.0-test-double", "model_format": "0.1"}}


# ── 罐头五类计数（AC-07 用）
# 替身不是被测实现：它只负责证明「判据在正确输出下会绿、在有损输出下会红」。
STUB_COUNTS = {
    "pv.onto": {"entities": 3, "relations": 2, "types": 3, "properties": 11, "assertions": 0},
    "assertions.onto": {"entities": 2, "relations": 0, "types": 2, "properties": 4, "assertions": 2},
}
DEFAULT_COUNTS = {"entities": 1, "relations": 0, "types": 1, "properties": 1, "assertions": 0}


# ── 罐头 DDL（AC-08 用）
# 一份**正确的** DDL 与两份**错的** DDL，用来证明 sql_ddl_safe 既会绿也会红。
# 正确版的关键：恶意表名里的内部双引号按 SQL 规范双写成 `""`，于是整串被存成一个标识符。
STUB_DDL_SQL = (
    'CREATE TABLE "inj:Order" (\n"id" TEXT PRIMARY KEY,\n"order_no" TEXT,\n"table" TEXT\n);\n'
    'CREATE TABLE "inj:Select" (\n"id" TEXT PRIMARY KEY,\n"from" TEXT,\n"where" TEXT\n);\n'
)
_DL_HEAD = 'CREATE TABLE "injld:Evil""';   # 正确转义的前半段：内部 " 双写为 ""
_DL_TAIL = '" (\n"id" TEXT PRIMARY KEY,\n"col" TEXT\n);\n'
STUB_DDL_LD_OTHER = (
    'CREATE TABLE "injld:Hostile""Q" (\n"id" TEXT PRIMARY KEY,\n"Q""col" TEXT\n);\n'
    'CREATE TABLE "injld:Hostile--C" (\n"id" TEXT PRIMARY KEY,\n"C--col" TEXT\n);\n'
    'CREATE TABLE "injld:Hostile;S" (\n"id" TEXT PRIMARY KEY,\n"S;col" TEXT\n);\n'
    'CREATE TABLE "injld:Hostile\\B" (\n"id" TEXT PRIMARY KEY,\n"B\\col" TEXT\n);\n'
)


def sql_ddl_for(path):
    """按 fixture 名分发罐头 DDL；环境变量切换两种**错**的 DDL：
      · ONTO_STUB_SQL_INJECT=1    ⇒ 引号提前闭合，注入真的被执行（表 pwned 出现）
      · ONTO_STUB_SQL_TRUNCATE=1  ⇒ 恶意名被截断（复现「用正则切标识符」那一类缺陷：
                                    表数对得上、注入表不存在，但整串名字找不回来）
    """
    name = os.path.basename(path or "")
    if "ld-hostile" not in name:
        return STUB_DDL_SQL
    if os.environ.get("ONTO_STUB_SQL_INJECT"):
        # 引号提前闭合：恶意名被截成 injld:Evil，后面的 CREATE TABLE pwned(x) 真的被执行。
        # 两条都是**合法**语句，所以红的是 ③ 注入 / ② 表数量，而不是 ① 语法错误。
        return ('CREATE TABLE "injld:Evil"(x);\nCREATE TABLE pwned(x);\n'
                + STUB_DDL_LD_OTHER)
    if os.environ.get("ONTO_STUB_SQL_TRUNCATE"):
        return ('CREATE TABLE "injld:Evil" (\n"id" TEXT PRIMARY KEY,\n"col" TEXT\n);\n'
                + STUB_DDL_LD_OTHER)
    return _DL_HEAD + '; CREATE TABLE pwned(x); --' + _DL_TAIL + STUB_DDL_LD_OTHER


def counts_for(path):
    """按 fixture 名分发。`.jsonld` = 回读侧：默认与源相同（正确往返）；
    ONTO_STUB_LOSSY=1 时故意让 properties/assertions 归零 —— 复现「导出静默丢属性定义与断言」
    这个真缺陷，用来证明 AC-07 的判据真会红（自证变红，不是被测实现）。"""
    name = os.path.basename(path or "")
    if name.endswith(".jsonld"):
        # 回读侧按去掉 .jsonld 后的源名取基线（AC-07 的导出名就是 `<样例>.jsonld`）
        counts = dict(STUB_COUNTS.get(name[:-len(".jsonld")] + ".onto", DEFAULT_COUNTS))
        if os.environ.get("ONTO_STUB_LOSSY"):
            counts["properties"] = 0
            counts["assertions"] = 0
        # ONTO_STUB_DROP_COUNT_KEY=properties ⇒ 回读侧连这一类计数都不报。
        # 用来证明「缺一项 ≠ 相等」：判据必须红，不许把缺失的类当 0 或直接跳过（brief #174 R6）。
        drop = os.environ.get("ONTO_STUB_DROP_COUNT_KEY")
        if drop:
            counts.pop(drop, None)
        return counts
    return dict(STUB_COUNTS.get(name, DEFAULT_COUNTS))


def snapshot_doc(counts, path):
    """造一份与 counts 自洽的规范快照（长成 eval --out 的样子：format + model）。
    确定性：所有内容只由 counts 与文件名决定，不含时间/随机/UUID。"""
    span = {"file": os.path.basename(path or ""), "line": 1, "column": 1, "len": 6}

    def sp(i):
        d = dict(span)
        d["line"] = i + 1
        return d

    entities = [{"id": "pv:Stub/E-%03d" % i, "key": "E-%03d" % i, "type": "pv:Stub",
                 "properties": {"code": "E-%03d" % i}, "labels": [], "evidence_refs": [],
                 "status": None,
                 "temporal": {"tx_from": None, "tx_to": None,
                              "valid_from": None, "valid_to": None},
                 "span": sp(i)} for i in range(counts.get("entities", 0))]
    n = max(1, counts.get("entities", 0))
    relations = [{"from": "pv:Stub/E-000", "type": "pv:stub_rel",
                  "to": "pv:Stub/E-%03d" % (i % n)} for i in range(counts.get("relations", 0))]
    assertions = [{"subject": "pv:Stub/E-000", "predicate": "code",
                   "value": "E-000", "status": "unverified"}
                  for _ in range(counts.get("assertions", 0))]
    types = [{"id": "pv:T%02d" % i, "name": "T%02d" % i} for i in range(counts.get("types", 0))]
    props = [{"id": "pv:Stub.p%02d" % i, "name": "p%02d" % i, "datatype": "string",
              "required": False, "unique": False, "enum_values": [], "range": None,
              "unit": None, "owner_type": "pv:Stub", "span": sp(i)}
             for i in range(counts.get("properties", 0))]
    return {"format": 1,
            "model": {"schema": {"default_namespace": "pv", "namespaces": [], "types": types,
                                  "properties": props, "relations": [], "constraints": []},
                      "entities": entities, "relations": relations, "assertions": assertions}}


def identity_of(counts):
    m = snapshot_doc(counts, "x")["model"]
    return {"entities": sorted(e["id"] for e in m["entities"]),
            "relations": sorted("%s|%s|%s" % (r["from"], r["type"], r["to"])
                                for r in m["relations"]),
            "types": sorted(t["id"] for t in m["schema"]["types"])}



def d(code, msg, span, subject=None, hint=None, severity="error"):
    out = {"code": code, "severity": severity, "message": msg, "span": span}
    if subject:
        out["subject"] = subject
    if hint:
        out["hint"] = hint
    return out


def _first_line_containing(path, needle):
    """fixture 里第一个含 needle 的行号（1 基）。

    替身**不硬编码行号**：判据要求「span 落到断言行」，而行号随 fixture 演进（@fixtures 一改
    注释就漂）。硬编码会让控制组因为**替身陈旧**变红——那是自证失效，不是判据在起作用。
    """
    try:
        with open(path, encoding="utf-8", errors="replace") as fh:
            for i, line in enumerate(fh, 1):
                if needle in line:
                    return i
    except OSError:
        pass
    return 1


def by_fixture(verb, path):
    name = os.path.basename(path or "")
    span = {"file": name, "line": 17, "column": 1}
    if name == "parse-error.onto":
        return 1, [d("ONTO-PARSE-001", "类型体缺少右括号 }", span)]
    if name == "dangling-ref.onto" and verb == "validate":
        return 1, [d("ONTO-REF-001", "关系 located_at 的目标 Station ST9 不存在",
                     {"file": name, "line": 26, "column": 3}, "pv:Device/D1",
                     "补充 Station ST9，或修正 station 字段")]
    if name == "cardinality.onto" and verb == "validate":
        return 1, [d("ONTO-CARD-001", "关系 serves 的源端基数要求 1..1，实际为 2",
                     {"file": name, "line": 30, "column": 1}, "pv:Device/D1",
                     "删除多余关系，或把 src 基数改为 0..*")]
    if name == "cycle.onto" and verb == "validate":
        path_tail = ("pv:Device/D1 -> pv:Device/D2 -> pv:Device/D3 -> pv:Device/D1")
        # 03 §3.2 机读尾缀。ONTO_STUB_NO_CYCLE_PATH=1 时故意不带，用来证明
        # 检查器对「缺尾缀」会红（自证变红用，不是被测实现）。
        tail = "" if os.environ.get("ONTO_STUB_NO_CYCLE_PATH") else " | path=" + path_tail
        return 1, [d("ONTO-CYCLE-001", "关系 part_of 成环: " + path_tail + tail,
                     {"file": name, "line": 27, "column": 3}, "pv:Device/D1", "打断环")]
    if name == "missing-evidence.onto" and verb == "lint":
        # 判据口径（裁决 18）：subject = 实体稳定标识，span 落到断言行（fixture 里的 `assert A1: …`）。
        # 行号从文件现取，不写死（fixture 改一行注释就会漂）。
        line = _first_line_containing(path, "assert A1:")
        return 1, [d("ONTO-EVID-001", "断言 A1 状态 verified 但缺少证据",
                     {"file": name, "line": line, "column": 1}, "pv:Station/ST-001", "补 @evidence")]
    # ── 约束谓词罐头（AC-19/20/21，brief #266）────────────────────────────────
    # 替身只负责证明判据「会绿也会红」；三个 env 开关各复现一类真缺陷形态：
    #   ONTO_STUB_CONSTRAINT_DROP_ID=1    ⇒ unique 只列**一个**冲突实体（丢了「谁和谁冲突」）
    #   ONTO_STUB_CONSTRAINT_NO_BOUND=1   ⇒ range 只写实际值、不写边界值
    #   ONTO_STUB_CONSTRAINT_DROP_FIELD=1 ⇒ require 只写约束名、不写字段名（靠子串能蒙混过关的那类）
    if name == "require.onto" and verb == "validate":
        field_part = "要求的属性 capacity"
        if os.environ.get("ONTO_STUB_CONSTRAINT_DROP_FIELD"):
            # 陷阱：`capacity` 是约束名 `must_have_capacity` 的子串 —— 用 `in` 判会错判为绿
            field_part = "未满足要求"
        return 1, [d("ONTO-TYPE-001",
                     "实体 req:Device/INV-001 缺少约束 req:must_have_capacity " + field_part,
                     {"file": name, "line": 18, "column": 1}, "req:Device/INV-001",
                     "补上属性 capacity，或移除约束 req:must_have_capacity")]
    if name == "unique.onto" and verb == "validate":
        ids = "uniq:Station/ST-001、uniq:Station/ST-002"
        if os.environ.get("ONTO_STUB_CONSTRAINT_DROP_ID"):
            ids = "uniq:Station/ST-001"
        return 1, [d("ONTO-KEY-001",
                     "约束 uniq:region_unique 要求 region 唯一，但 " + ids + " 取值相同（福建）",
                     {"file": name, "line": 12, "column": 1}, "uniq:Station/ST-001",
                     "给 region 换成不同的取值")]
    if name == "range.onto" and verb == "validate":
        if os.environ.get("ONTO_STUB_CONSTRAINT_NO_BOUND"):
            return 1, [d("ONTO-TYPE-001", "实体 rng:Device/INV-001 的属性 capacity = 150 越界",
                         {"file": name, "line": 14, "column": 1}, "rng:Device/INV-001",
                         "调小取值，或放宽 range 上界")]
        return 1, [
            d("ONTO-TYPE-001", "实体 rng:Device/INV-001 的属性 capacity = 150 大于上界 100",
              {"file": name, "line": 14, "column": 1}, "rng:Device/INV-001",
              "调小取值，或放宽 range 上界"),
            d("ONTO-TYPE-001", "实体 rng:Device/INV-002 的属性 capacity = -5 小于下界 0",
              {"file": name, "line": 15, "column": 1}, "rng:Device/INV-002",
              "调大取值，或放宽 range 下界"),
        ]
    if name == "evidence-ok.onto" and verb == "lint":
        return 0, []
    if name == "multi-code.onto":
        return 1, [d("ONTO-REF-001", "引用不存在的实体 ST9",
                     {"file": name, "line": 20, "column": 1}, "pv:Alarm/A1"),
                   d("ONTO-TYPE-001", "字段 level 声明为 int，实际为 string",
                     {"file": name, "line": 20, "column": 2}, "pv:Alarm/A1")]
    return 0, []


def _spec_toolset():
    """工具面**从 03 §五 反解**（brief #344）：替身也得跟着规格走。

    替身里再抄一份写死的列表，就是「控制组绿」靠的是一份过期的抄写值——规格一改，
    控制组立刻假红。解析不到才回落到下面的内联快照（并让降级可见，别静默）。
    """
    try:
        sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        import check as _acc
        existing, owl, _forbidden = _acc.load_mcp_toolset()
        return list(existing), list(owl)
    except SystemExit as e:
        sys.stderr.write("stub: 规格工具面解析失败（%s），回落到内联快照\n" % e)
        return list(MCP_TOOLS), list(OWL_TOOLS)


# 只在解析失败时当回落快照用（正常路径一律走 03 §五 反解）
MCP_TOOLS = ["eval", "inspect", "tx", "query", "export"]
OWL_TOOLS = ["owl_import", "owl_export", "owl_check", "owl_profile", "owl_render"]
# 格式集合的回落快照（只在 03 §2.1 解析失败时用；正常路径一律反解）
FORMAT_PROP = "format"
FORMAT_TOOLS = ["owl_import", "owl_export"]
OWL_FORMATS = ["functional", "rdfxml", "turtle", "owlxml"]
# 自证开关：
#   ONTO_STUB_NO_OWL=1          ⇒ 不挂 owl_* 工具面（AC-30 未上岗 ⇒ NOT-RUN）
#   ONTO_STUB_MCP_SIX_TOOLS=1   ⇒ 多一个工具（AC-12 必须红）
#   ONTO_STUB_MCP_DROP_TOOL=x   ⇒ 从反解出的工具面里**删掉** x（少一个也必须红）
#   ONTO_STUB_OWL_FMT_DROP=x    ⇒ 从 MCP 的 `format` 枚举里删掉 x（AC-30 格式面必须红）
#   ONTO_STUB_OWL_FMT_CLI_DROP=x ⇒ 只让 CLI 不认 x（测「CLI 集合不等」那一侧）
#   ONTO_STUB_OWL=1             ⇒ 已作废（默认即按规格挂上，保留只为了让旧命令不报错）


def _format_spec():
    """`(属性名, 格式列表, 带该参数的工具名)` 均**从规格反解**（与 check.py 同一口径）。

    替身里抄一份格式清单，就是让控制组靠一份过期抄写值绿着 —— 规格加一个格式
    （如 @cli 加 owlxml）而替身没跟上时，控制组会报「CLI 不认 owlxml」而实现是对的。
    """
    try:
        sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        import check as _acc
        prop, fmts = _acc.load_owl_format_spec()
        return prop, list(fmts), list(_acc.load_owl_format_tools())
    except SystemExit as e:
        sys.stderr.write("stub: 规格格式集解析失败（%s），回落到内联快照\n" % e)
        return FORMAT_PROP, list(OWL_FORMATS), list(FORMAT_TOOLS)


# ── 适配器入口（AC-18，brief #437）
# 自证开关：
#   ONTO_STUB_ADAPTER=1            ⇒ 导出 JSON-LD 换成**合规**罐件（S1 的基准件口径）
#   ONTO_STUB_ADAPTER_EXTRA_DIAG=1 ⇒ **stub 路径**多报一条诊断（适配器改了语义 ⇒ 必须红）
#   ONTO_STUB_ADAPTER_BYTES_DIFF=1 ⇒ **stub 路径**产物字节不同（逐字节比对的判据必须红）
#   ONTO_STUB_ADAPTER_ACCEPT_ANY=1 ⇒ 什么适配器名都认（R3 的用法错判据必须红）
ADAPTER_FLAG = "--adapter"
ADAPTER_VALUES = ["file", "stub"]    # 只在规格解析失败时当回落快照用


def _adapter_spec():
    """`(flag, [取值…])` 均**从规格反解**（`check.load_adapter_spec()`，与判据同一口径）。

    替身里抄一份取值域，就是让控制组靠一份过期抄写值绿着。
    """
    try:
        sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        import check as _acc
        flag, vals, _where = _acc.load_adapter_spec()
        return flag, list(vals)
    except (SystemExit, ImportError) as e:
        sys.stderr.write("stub: 规格适配器取值域解析失败（%s），回落到内联快照\n" % e)
        return ADAPTER_FLAG, list(ADAPTER_VALUES)


# AC-18 的合规罐件：`@context` 必须带 `@version: 1.1`（02 §10.1），所有 @id 走已声明前缀
# （expansion 后是绝对 IRI），且不含占位域名（`example.com` 等）。
ADAPTER_JSONLD = {
    "@context": {"@version": 1.1, "pv": "urn:onto:pv:"},
    "@graph": [
        {"@id": "pv:Station/ST1", "@type": "pv:Station", "pv:code": "ST1"},
        {"@id": "pv:Device/D1", "@type": "pv:Device", "pv:sn": "D1",
         "pv:station": {"@id": "pv:Station/ST1"}},
    ],
}


def adapter_jsonld(adapter):
    """导出的 JSON-LD 罐件。

    默认（`ONTO_STUB_ADAPTER` 未开）保持原有空罐件：其余自证组看不到差异。
    开了以后另加可变异面：**只让 stub 那一侧变**（而不是两侧一起变），否则
    「两端相等」的红是两条噪声撞出来的，证明不了「一条差异就能让它红」。
    """
    if not os.environ.get("ONTO_STUB_ADAPTER"):
        return {"@context": {}, "@graph": []}
    doc = json.loads(json.dumps(ADAPTER_JSONLD))
    if adapter == "stub" and os.environ.get("ONTO_STUB_ADAPTER_BYTES_DIFF"):
        doc["@graph"][1]["pv:sn"] = "D1-mutated"
    return doc



# AC-30 的罐头诊断：样本里故意让**两条违规共用同一个码、subject 不同**。
# 这样「只对 code」与「只数条数」两种弱判据都过不了，只有真比三元组才过。
def _owl_diags(path, mcp=False):
    name = os.path.basename(path or "")
    # 观测侧完整性：路径里的 `{rel}` 必须由检查器展开后才到替身面前。
    # 没展开时故意报一条，让「MCP 参数没走 ctx.expand」在自证里变红（而不是静静读完一个错路径）。
    if "{" in (path or ""):
        return [d("ONTO-PARSE-001", "路径模板未展开：%s" % path,
                  {"file": name, "line": 1, "column": 1}, path, "检查器应先展开 {rel}")]
    if "clean" in name:
        return []
    p = "http://example.org/ac30#p"
    i = "http://example.org/ac30#i"
    if os.environ.get("ONTO_STUB_OWL_MCP_DIVERGES") and mcp:
        # 变红：MCP 侧把 punning 那条的**级别**写错（码与 subject 都对得上，条数也相同）
        # —— 专门用来证明「只比 code / 只比条数」的判据会被这条抓红。
        return [d("ONTO-TYPE-001", "非简单属性 <p> 不得用于 ObjectAllValuesFrom",
                  {"file": name, "line": 9, "column": 1}, p, "移除传递性"),
                d("ONTO-TYPE-001", "IRI <i> 同时用作类与个体",
                  {"file": name, "line": 7, "column": 1}, i, "拆成不同 IRI",
                  severity="warning")]
    return [d("ONTO-TYPE-001", "非简单属性 <p> 不得用于 ObjectAllValuesFrom",
              {"file": name, "line": 9, "column": 1}, p, "移除传递性"),
            d("ONTO-TYPE-001", "IRI <i> 同时用作类与个体",
              {"file": name, "line": 7, "column": 1}, i, "拆成不同 IRI")]


def mcp_loop(fin, fout, root="."):
    """stdio MCP 替身：工具面**按 03 §五 反解**（不抄写）；
    ONTO_STUB_NO_OWL=1 ⇒ 摘掉 owl_*；ONTO_STUB_MCP_SIX_TOOLS=1 ⇒ 多一个（红）。"""
    def under_root(path):
        # 与 CLI 分支同口径：相对路径按 --root 解析（03 §1.1）。
        return path if os.path.isabs(path) else os.path.join(root, path)

    existing, owl = _spec_toolset()
    names = list(existing) + ([] if os.environ.get("ONTO_STUB_NO_OWL") else list(owl))
    if os.environ.get("ONTO_STUB_MCP_SIX_TOOLS"):
        names.append("extra")
    drop = (os.environ.get("ONTO_STUB_MCP_DROP_TOOL") or "").strip()
    if drop:
        names = [n for n in names if n != drop]   # 少一个也必须红（brief #344 的负例）
    if os.environ.get("ONTO_STUB_OWL_EXTRA_REASONING"):
        names.append("owl_reason")   # NG-01 变红：推理工具不得出现
    # 机读参数面：带 `format` 参数的工具必须给出 enum（AC-30 的格式面只能从这里取证）。
    # 替身暴露的值同样**反解自规格**；`ONTO_STUB_OWL_FMT_DROP` 用来证明判据真的会红。
    prop, spec_fmts, fmt_tools = _format_spec()
    drop_fmt = (os.environ.get("ONTO_STUB_OWL_FMT_DROP") or "").strip()
    enum = [f for f in spec_fmts if f != drop_fmt]
    tools = []
    for n in names:
        schema = {"type": "object", "properties": {"x": {"type": "string"}}}
        if n in fmt_tools:
            schema["properties"] = {"path": {"type": "string"},
                                    prop: {"type": "string", "enum": list(enum)}}
        tools.append({"name": n, "description": "stub %s" % n, "inputSchema": schema})
    model_id = "sha256:" + "0" * 16
    for line in fin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except ValueError:
            continue
        mid = req.get("id")
        method = req.get("method")
        if method and str(method).startswith("notifications/"):
            continue          # 通知不需要回应
        if method == "initialize":
            res = {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}},
                   "serverInfo": {"name": "stub-onto", "version": "0.0.0"}}
        elif method == "tools/list":
            res = {"tools": tools}
        elif method == "tools/call":
            params = req.get("params") or {}
            name = params.get("name")
            args = params.get("arguments") or {}
            if name not in names:
                fout.write(json.dumps({"jsonrpc": "2.0", "id": mid,
                                       "error": {"code": -32602, "message": "unknown tool",
                                                 "data": {"code": "ONTO-MCP-001"}}}) + "\n")
                fout.flush()
                continue
            if name == "eval" and not isinstance(args.get("source"), str):
                fout.write(json.dumps({"jsonrpc": "2.0", "id": mid,
                                       "error": {"code": -32602, "message": "bad source",
                                                 "data": {"code": "ONTO-MCP-001"}}}) + "\n")
                fout.flush()
                continue
            if name == "tx" and args.get("action") not in ("begin", "commit", "rollback"):
                fout.write(json.dumps({"jsonrpc": "2.0", "id": mid,
                                       "error": {"code": -32602, "message": "bad action",
                                                 "data": {"code": "ONTO-MCP-001"}}}) + "\n")
                fout.flush()
                continue
            if name in _format_spec()[2]:
                # 能力面探针：schema 里的 enum 是**声明**，这里才是**凭据**。
                # 按反解出的规格集合认；不认就报 ONTO-MCP-001 且**列出可用项**（R3）。
                prop, fmts, _tools = _format_spec()
                fmt = args.get(prop) or fmts[0]
                if fmt not in fmts:
                    res = env([d("ONTO-MCP-001", "未知 %s `%s`" % (prop, fmt), {},
                                 None, "可用格式: %s" % " / ".join(fmts))],
                              {prop: fmt})
                else:
                    if args.get("out"):
                        dst = under_root(args["out"])
                        dd = os.path.dirname(dst)
                        if dd:
                            os.makedirs(dd, exist_ok=True)
                        with open(dst, "w", encoding="utf-8") as f:
                            f.write("stub %s %s\n" % (prop, fmt))
                    res = env([], {prop: fmt, "bytes": 1})
                fout.write(json.dumps({"jsonrpc": "2.0", "id": mid, "result": res}) + "\n")
                fout.flush()
                continue
            if name == "owl_check":
                # 03 §5：信封 + 5 类结构违规；subject 必带（AC-30 的三元组靠它比）
                res = env(_owl_diags(args.get("path"), mcp=True), {"path": args.get("path")})
                fout.write(json.dumps({"jsonrpc": "2.0", "id": mid, "result": res}) + "\n")
                fout.flush()
                continue
            res = {"ok": True, "diagnostics": [], "model_id": model_id}
            if name == "tx":
                res.update({"tx_id": "tx-0001", "status": "open"})
        else:
            fout.write(json.dumps({"jsonrpc": "2.0", "id": mid,
                                   "error": {"code": -32601, "message": "no method"}}) + "\n")
            fout.flush()
            continue
        fout.write(json.dumps({"jsonrpc": "2.0", "id": mid, "result": res}) + "\n")
        fout.flush()
    return 0


WATCH_VIEW_VALUES = ("schema", "instance", "impact")


def _watch_svg(view, digest):
    """确定性 SVG：内容只由 (view, 模型 hash) 决定 —— 无时间戳，所以「同一模型两次 emit」
    逐字节相同，判据才能用 sha256 判「变了/没变」。"""
    return ('<?xml version="1.0" encoding="UTF-8"?>\n'
            '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">\n'
            '  <rect id="%s" x="0" y="0" width="10" height="10" data-model="%s"/>\n'
            '</svg>\n' % (view, digest))


def _watch_write_atomic(path, text):
    """.tmp + rename（brief #454 第 2 条）：读者要么看到旧文件、要么看到新的完整文件。"""
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(tmp, path)


def _watch_write_nonatomic(path, text):
    """**故意的非原子写**（自证用）：先截断（读者会看到 0 字节）再分两段写（读者会看到半截）。"""
    half = len(text) // 2
    with open(path, "w", encoding="utf-8") as f:
        f.write(text[:half])
        f.flush()
        time.sleep(0.05)
        f.write(text[half:])


def watch_main(root, argv, under_root):
    """`onto watch --emit <dir> [--views a,b] [--interval <ms>] [--once] [--json] <src>` 的替身。

    环境开关（每个对应一条 AC-35 的**负例**，用来证明判据会红）：
      ONTO_STUB_WATCH_WRITE_ALWAYS      ⇒ 未变也写（mtime 变）            ⇒ S3 必须红
      ONTO_STUB_WATCH_NONATOMIC         ⇒ 先截断再分两段写（0 字节/半截）  ⇒ S4 必须红
      ONTO_STUB_WATCH_MANIFEST_SHA_BAD  ⇒ manifest 的 sha256 与文件不符    ⇒ S1 必须红
      ONTO_STUB_WATCH_SEC_ACCEPT        ⇒ 越界 `--emit` 也照收            ⇒ S5 必须红
    """
    emit, views, interval_ms, once, src, json_mode = None, list(WATCH_VIEW_VALUES), 300, False, None, False
    i = 0
    while i < len(argv):
        a = argv[i]
        if a == "--emit" and i + 1 < len(argv):
            emit = argv[i + 1]
            i += 2
            continue
        if a == "--views" and i + 1 < len(argv):
            views = [v.strip() for v in argv[i + 1].split(",") if v.strip()]
            i += 2
            continue
        if a == "--interval" and i + 1 < len(argv):
            interval_ms = int(argv[i + 1])
            i += 2
            continue
        if a == "--once":
            once = True
            i += 1
            continue
        if a == "--json":
            json_mode = True
            i += 1
            continue
        if a.startswith("-"):
            print("onto: 未知参数 `%s`（可用: --emit/--views/--interval/--once/--json）" % a,
                  file=sys.stderr)
            return 2
        src = a
        i += 1
    if not emit or not src:
        print("onto: watch 需要 `--emit <dir>` 与源文件", file=sys.stderr)
        return 2
    emit_dir = under_root(emit)
    real_root = os.path.realpath(root)
    real_emit = os.path.realpath(emit_dir)
    inside = (real_emit == real_root) or real_emit.startswith(real_root + os.sep)
    if not inside and not os.environ.get("ONTO_STUB_WATCH_SEC_ACCEPT"):
        diags = [{"code": "ONTO-SEC-001", "severity": "error",
                  "message": "输出路径越界：`%s` 解析后不在 --root 之内（03 §4）" % emit,
                  "hint": "所有路径都必须落在 --root 内；不要用 ../ 或指向沙箱外的绝对路径"}]
        if json_mode:
            print(json.dumps(env(diags), ensure_ascii=False))
        else:
            print("error ONTO-SEC-001: %s" % diags[0]["message"], file=sys.stderr)
        return 5
    src_path = under_root(src)
    os.makedirs(emit_dir, exist_ok=True)

    def model_hash():
        with open(src_path, "rb") as f:
            return hashlib.sha256(f.read()).hexdigest()

    def emit_once(digest):
        for v in views:
            text = _watch_svg(v, digest)
            p = os.path.join(emit_dir, "%s.svg" % v)
            if os.environ.get("ONTO_STUB_WATCH_NONATOMIC"):
                _watch_write_nonatomic(p, text)
            else:
                _watch_write_atomic(p, text)
        man = {"model": {"hash": digest},
               "onto_version": "0.0.0-test-double",
               "model_format": "0.1",
               "views": {}}
        for v in views:
            p = os.path.join(emit_dir, "%s.svg" % v)
            with open(p, "rb") as f:
                raw = f.read()
            h = hashlib.sha256(raw).hexdigest()
            if os.environ.get("ONTO_STUB_WATCH_MANIFEST_SHA_BAD"):
                h = "0" * 64
            man["views"][v] = {"file": "%s.svg" % v, "sha256": h, "bytes": len(raw)}
        _watch_write_atomic(os.path.join(emit_dir, "manifest.json"),
                            json.dumps(man, ensure_ascii=False, sort_keys=True, indent=1) + "\n")
        return man

    last, man = None, None
    try:
        while True:
            digest = model_hash()
            if digest != last or os.environ.get("ONTO_STUB_WATCH_WRITE_ALWAYS"):
                man = emit_once(digest)
                last = digest
            if once:
                break
            time.sleep(interval_ms / 1000.0)
    except KeyboardInterrupt:
        return 0
    if json_mode:
        print(json.dumps(env([], {"model": (man or {}).get("model"),
                                 "views": sorted((man or {}).get("views") or {})}),
                         ensure_ascii=False))
    return 0


def main(argv):
    if "--version" in argv:
        print("onto 0.0.0-test-double (%s)" % MARKER)
        return 0
    if "--help" in argv or not argv:
        print("usage: onto [--root <dir>] <command>\n"
              "commands: eval validate lint spec export query render watch mcp owl")
        return 0
    # 全局参数先剥掉（03 §1.1：--root 是全局参数，所有相对路径以它为准）。
    # 替身要跟被测实现一样按 --root 解析相对路径，否则它证明的是错的东西。
    root = "."
    adapter = None
    rest = []
    i = 0
    while i < len(argv):
        a = argv[i]
        if a == "--root" and i + 1 < len(argv):
            root = argv[i + 1]
            i += 2
            continue
        if a.startswith("--root="):
            root = a.split("=", 1)[1]
            i += 1
            continue
        if a == ADAPTER_FLAG and i + 1 < len(argv):
            adapter = argv[i + 1]
            i += 2
            continue
        if a.startswith(ADAPTER_FLAG + "="):
            adapter = a.split("=", 1)[1]
            i += 1
            continue
        rest.append(a)
        i += 1
    argv = rest
    # 03 §2.3：非法输入必须是**用法错**（exit=2）且报文**列出可用值**（R3）。
    # 静默回退到默认适配器会把「参数没接线」洗成「适配器语义一致」。
    # 取值域**只在真的传了 --adapter 时才去反解**：替身被拷到别处（自证里的 release/debug 形态）
    # 时 `import check` 会失败，那不该让没用到适配器的用例跟着崩。
    if adapter is not None and not os.environ.get("ONTO_STUB_ADAPTER_ACCEPT_ANY"):
        _adapter_flag, _adapter_values = _adapter_spec()
        if adapter not in _adapter_values:
            print("onto: 未知 %s `%s`（可用值: %s）"
                  % (_adapter_flag, adapter, " / ".join(_adapter_values)), file=sys.stderr)
            return 2
    if not argv:
        print("error: missing command", file=sys.stderr)
        return 2

    def under_root(p):
        return p if os.path.isabs(p) else os.path.join(root, p)

    verb = argv[0]
    # AC-14 自证用：让指定动词**真的慢下来**（墙钟由检查器实测，不伪造 benchmark 数字）。
    # 超限路径要能用受控样本证红，但数字仍来自真进程的墙钟，不走后门直接写 ctx.bench。
    _sleep_ms = os.environ.get("ONTO_STUB_SLEEP_MS")
    if _sleep_ms and verb == os.environ.get("ONTO_STUB_SLEEP_VERB", "query"):
        import time as _t
        _t.sleep(float(_sleep_ms) / 1000.0)
    json_mode = "--json" in argv
    path = None
    out = None
    for i, a in enumerate(argv):
        if a == "--out" and i + 1 < len(argv):
            out = argv[i + 1]
        elif not a.startswith("-") and i > 0 and argv[i - 1] not in ("--out", "--format", "--view"):
            path = a
    if verb == "spec":
        print(json.dumps({"codes": CODES}, ensure_ascii=False))
        return 0
    if verb == "export":
        fmt = "jsonld"
        for i, a in enumerate(argv):
            if a == "--format" and i + 1 < len(argv):
                fmt = argv[i + 1]
        if fmt == "sql":
            # AC-08 自证：DDL 是**结构化产物**，替身只负责证明「数据库当裁判」的判据会绿也会红。
            if out:
                dst = under_root(out)
                d = os.path.dirname(dst)
                if d:
                    os.makedirs(d, exist_ok=True)
                with open(dst, "w", encoding="utf-8") as f:
                    f.write(sql_ddl_for(path))
            print(json.dumps(env([]), ensure_ascii=False) if json_mode else "exported")
            return 0
        if out:
            with open(under_root(out), "w", encoding="utf-8") as f:
                json.dump(adapter_jsonld(adapter), f)
        diags = []
        if adapter == "stub" and os.environ.get("ONTO_STUB_ADAPTER_EXTRA_DIAG"):
            # 适配器改了语义的征候：第二条载入路径**多报一条**诊断。
            # 这里不调 `d()`：main 里的局部变量 `d` 会被 `dirname` 占住（UnboundLocalError）。
            diags = [{"code": "ONTO-REF-001", "severity": "error",
                      "message": "stub 适配器路径多报的一条诊断",
                      "span": {"file": os.path.basename(path or ""),
                               "line": 1, "column": 1},
                      "subject": path}]
        print(json.dumps(env(diags), ensure_ascii=False) if json_mode else "exported")
        return 0
    if verb == "query":
        # P1 自证变红用：行形状按 03 §5.4 + rows[*].relations（两段一行 ⇒ 1 跳）。
        rows = [{"Station": "pv:Station/ST1", "Device": "pv:Device/D1",
                 "Alarm": "pv:Alarm/A1", "relations": ["pv:located_at/D1", "pv:raises/D1"]},
                {"Station": "pv:Station/ST2", "Device": "pv:Device/D2",
                 "Alarm": "pv:Alarm/A2", "relations": ["pv:located_at/D2", "pv:raises/D2"]}]
        if os.environ.get("ONTO_STUB_UNSORTED"):
            rows = list(reversed(rows))
        print(json.dumps(env([], {"rows": rows}), ensure_ascii=False) if json_mode else "rows")
        return 0
    if verb == "render":
        view = "schema"
        for i, a in enumerate(argv):
            if a == "--view" and i + 1 < len(argv):
                view = argv[i + 1]
        body = ('<?xml version="1.0" encoding="UTF-8"?>\n'
                '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">\n'
                '  <rect id="%s" x="0" y="0" width="10" height="10"/>\n</svg>\n' % view)
        if os.environ.get("ONTO_STUB_NONDETERMINISTIC"):
            # 只让**两次运行之间**不同（sha_equal 该红），格式上不触发 file_text_clean
            # 的 ISO/UUID/PID/绝对路径禁止集 —— 两条判据各自独立自证，不互相顶替。
            import time as _t
            body = body.replace("</svg>", "<!-- nonce=%r -->\n</svg>" % _t.time())
        if os.environ.get("ONTO_STUB_LEAK_TIMESTAMP"):
            body = body.replace("</svg>", "<!-- generated 2026-01-02T03:04 -->\n</svg>")
        if out:
            dst = under_root(out)
            d = os.path.dirname(dst)
            if d:
                os.makedirs(d, exist_ok=True)
            with open(dst, "w", encoding="utf-8") as f:
                f.write(body)
        data = {"view": view, "stats": {"nodes": 14, "edges": 13, "layers": 3}}
        print(json.dumps(env([], data), ensure_ascii=False) if json_mode else "rendered")
        return 0
    if verb == "watch":
        return watch_main(root, argv, under_root)
    if verb == "mcp":
        return mcp_loop(sys.stdin, sys.stdout, root)
    if verb == "owl":
        sub = argv[1] if len(argv) > 1 else ""
        if sub in ("export", "import"):
            # 03 §2.1：`--format` 的取值域就是「能力面」。替身按**反解出的规格集合**认，
            # 不认就回 exit=2 且**列出可用值**（03 §2.2 / R3：不许静默回退到默认格式）。
            prop, fmts, _tools = _format_spec()
            if os.environ.get("ONTO_STUB_OWL_FMT_CLI_DROP"):
                gone = os.environ["ONTO_STUB_OWL_FMT_CLI_DROP"].strip()
                fmts = [f for f in fmts if f != gone]
            fmt = None
            for i, a in enumerate(argv):
                if a == "--format" and i + 1 < len(argv):
                    fmt = argv[i + 1]
            if fmt is None:
                fmt = fmts[0]
            if fmt not in fmts:
                print("onto: 未知 --format `%s`：%s（03 §2.2）" % (fmt, " | ".join(fmts)),
                      file=sys.stderr)
                return 2
            if out:
                dst = under_root(out)
                d = os.path.dirname(dst)
                if d:
                    os.makedirs(d, exist_ok=True)
                with open(dst, "w", encoding="utf-8") as f:
                    f.write("stub %s %s\n" % (prop, fmt))
            print(json.dumps(env([], {prop: fmt, "bytes": 1}), ensure_ascii=False)
                  if json_mode else "exported")
            return 0
        # 03 §2.1：`onto owl check --json <path>`
        if sub != "check":
            print("error: unknown subcommand '%s'" % sub, file=sys.stderr)
            return 2
        diags = _owl_diags(path)
        data = {"path": path}
        print(json.dumps(env(diags, data), ensure_ascii=False) if json_mode else "checked")
        return 1 if any(x.get("severity") == "error" for x in diags) else 0
    if verb in ("eval", "validate", "lint"):
        # 传 --root 解析后的**真路径**：by_fixture 里的行号要从文件现取（不硬编码）。
        code, diags = by_fixture(verb, under_root(path) if path else path)
        data = {}
        if verb == "eval" and path:
            counts = counts_for(path)
            data = {"counts": counts, "identity": identity_of(counts),
                    "format": "jsonld" if os.path.basename(path).endswith(".jsonld") else "onto"}
        # 失败不落盘：只有成功才写 --out（01 R-10）
        if out and code == 0:
            dst = under_root(out)
            d = os.path.dirname(dst)
            if d:
                os.makedirs(d, exist_ok=True)
            with open(dst, "w", encoding="utf-8") as f:
                json.dump(snapshot_doc(counts_for(path), path) if verb == "eval"
                          else {"format": 1, "model": {}}, f,
                          ensure_ascii=False, sort_keys=True)
        print(json.dumps(env(diags, data), ensure_ascii=False) if json_mode else "done")
        return code
    print("error: unknown command '%s'" % verb, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
