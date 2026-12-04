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


def env(diags):
    return {"ok": not any(d.get("severity") == "error" for d in diags),
            "data": {}, "diagnostics": diags,
            "meta": {"tool": "onto", "version": "0.0.0-test-double", "model_format": "0.1"}}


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
        # 失败不落盘：只有成功才写 --out（01 R-10）
        if out and code == 0:
            dst = under_root(out)
            d = os.path.dirname(dst)
            if d:
                os.makedirs(d, exist_ok=True)
            with open(dst, "w", encoding="utf-8") as f:
                f.write('{"format":1,"model":{}}')
        print(json.dumps(env(diags), ensure_ascii=False) if json_mode else "done")
        return code
    print("error: unknown command '%s'" % verb, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
