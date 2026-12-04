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

import json
import os
import sys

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
        # 判据口径（裁决 18）：subject = 实体稳定标识，span 落到断言行（fixture 第 19 行 `assert A1: …`）。
        return 1, [d("ONTO-EVID-001", "断言 A1 状态 verified 但缺少证据",
                     {"file": name, "line": 19, "column": 1}, "pv:Station/ST-001", "补 @evidence")]
    if name == "evidence-ok.onto" and verb == "lint":
        return 0, []
    if name == "multi-code.onto":
        return 1, [d("ONTO-REF-001", "引用不存在的实体 ST9",
                     {"file": name, "line": 20, "column": 1}, "pv:Alarm/A1"),
                   d("ONTO-TYPE-001", "字段 level 声明为 int，实际为 string",
                     {"file": name, "line": 20, "column": 2}, "pv:Alarm/A1")]
    return 0, []


def main(argv):
    if "--version" in argv:
        print("onto 0.0.0-test-double (%s)" % MARKER)
        return 0
    if "--help" in argv or not argv:
        print("usage: onto [--root <dir>] <command>\ncommands: eval validate lint spec export")
        return 0
    # 全局参数先剥掉（03 §1.1：--root 是全局参数，所有相对路径以它为准）。
    # 替身要跟被测实现一样按 --root 解析相对路径，否则它证明的是错的东西。
    root = "."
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
        rest.append(a)
        i += 1
    argv = rest
    if not argv:
        print("error: missing command", file=sys.stderr)
        return 2

    def under_root(p):
        return p if os.path.isabs(p) else os.path.join(root, p)

    verb = argv[0]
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
        if out:
            with open(under_root(out), "w", encoding="utf-8") as f:
                json.dump({"@context": {}, "@graph": []}, f)
        print(json.dumps(env([]), ensure_ascii=False) if json_mode else "exported")
        return 0
    if verb in ("eval", "validate", "lint"):
        code, diags = by_fixture(verb, path)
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
