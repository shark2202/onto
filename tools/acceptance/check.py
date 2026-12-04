#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""onto 独立验收检查器（引擎）。

判据来源：只读 03-接口与命令.md / 04-验收与测试.md / 01-需求.md。
本文件不读 crates/** 的实现源码 —— 判据从规格写，不从实现写。

三态：PASS / FAIL / NOT-RUN。NOT-RUN 绝不折算 PASS。
检查器自身退出码：
  0 = 八条 AC 全部 PASS
  1 = 存在至少一条 FAIL
  3 = 无 FAIL 但存在 NOT-RUN（不得当作通过）
  4 = SELFTEST-ONLY 运行（喂的是测试替身，结果一律不可作为项目证据，且不写 verdict 文件）
"""

import json
import hashlib
import os
import re
import shutil
import subprocess
import sys
import traceback

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CASES_DIR = os.path.join(REPO, "tools", "acceptance", "cases")
VERDICTS_DIR = os.path.join(REPO, "org", "verdicts")
# 每条 AC 一个工作根（裁决 14）：**必须落在 --root 之内**，且 --root 显式传入，不依赖 cwd 默认值。
# 之所以不能建在 /var/folders/…（tempfile.mkdtemp）：那样 --out 就在 root 之外，会被沙箱按 AC-13
# 正确地报 ONTO-SEC-001 —— 那是取证路径非法，不是实现有问题。沙箱不放宽，改的是取证方式。
WORK_BASE_REL = os.path.join("target", "acceptance")
SPEC_03 = os.path.join(REPO, "03-接口与命令.md")
SPEC_04 = os.path.join(REPO, "04-验收与测试.md")
CMD_TIMEOUT = 60

PASS, FAIL, NOTRUN = "PASS", "FAIL", "NOT-RUN"


# ─────────────────────────── 基础工具 ───────────────────────────

class NotRun(Exception):
    """该步未观测到结论（缺二进制 / 缺 fixture / 命令不支持）。"""


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def load_spec_codes():
    """从 03 §四 解析诊断码表。解析不到任何码 = 硬错误（不能拿空表当"全部允许"）。"""
    try:
        text = open(SPEC_03, encoding="utf-8").read()
    except OSError as e:
        raise SystemExit("check: 读不到规格 %s: %s" % (SPEC_03, e))
    codes = sorted(set(re.findall(r"^\|\s*`(ONTO-[A-Z]+-\d{3})`\s*\|", text, re.M)))
    if not codes:
        raise SystemExit("check: 03 §四 诊断码表解析为 0 条 —— 规格格式变了，拒绝继续（空表会把任何码都判成已知码）")
    return codes


CODES_ALWAYS_FORBIDDEN = {"ONTO-INTERNAL-001"}  # 03 §4: 未预期错误；已知错误不得伪装成它


def diag_codes(env):
    ds = env.get("diagnostics") if isinstance(env, dict) else None
    if not isinstance(ds, list):
        return []
    out = []
    for d in ds:
        if isinstance(d, dict) and isinstance(d.get("code"), str):
            out.append(d["code"])
    return out


def diag_by_code(env, code):
    for d in (env.get("diagnostics") or []):
        if isinstance(d, dict) and d.get("code") == code:
            return d
    return None


def dig(obj, path):
    cur = obj
    for part in path.split("."):
        if isinstance(cur, dict) and part in cur:
            cur = cur[part]
        else:
            return None
    return cur


UNSUPPORTED_PAT = re.compile(
    r"(unrecogni[sz]ed (subcommand|command|argument)|unknown (sub-)?command|"
    r"invalid subcommand|no such command|不支持的命令)",
    re.I,
)


def looks_unsupported(rec):
    """03 §2.3 退出码 2 = 用法错误。命令面缺失（本轮 onto-cli 未上岗）判 NOT-RUN，不判 FAIL。"""
    blob = (rec.stdout or "") + "\n" + (rec.stderr or "")
    return rec.exit == 2 and rec.envelope is None and bool(UNSUPPORTED_PAT.search(blob))


def parse_envelope(stdout):
    """03 §1.2：--json 只输出一个 JSON 对象。脏输出不崩，归类为解析失败。"""
    s = (stdout or "").strip()
    if not s:
        return None, "stdout 为空"
    try:
        obj = json.loads(s)
        return (obj, None) if isinstance(obj, dict) else (None, "stdout JSON 不是对象")
    except ValueError:
        pass
    lines = [l for l in s.splitlines() if l.strip()]
    for cand in ([lines[-1]] if lines else []) + ([lines[0]] if lines else []):
        try:
            obj = json.loads(cand)
            if isinstance(obj, dict):
                return obj, "stdout 非单个 JSON 对象（取了一行），违反 03 §1.2"
        except ValueError:
            continue
    return None, "stdout 不是可解析的 JSON（03 §1.2 违反）"


class Rec(object):
    def __init__(self, argv, cwd, exit_code, stdout, stderr, timed_out=False):
        self.argv = argv
        self.cwd = cwd
        self.exit = exit_code
        self.stdout = stdout
        self.stderr = stderr
        self.timed_out = timed_out
        self.envelope, self.parse_note = parse_envelope(stdout)

    def cmd_str(self):
        return "onto " + " ".join(self.argv)


def run_cmd(binary, argv, cwd, extra_env=None):
    env = dict(os.environ)
    env.setdefault("NO_COLOR", "1")
    if extra_env:
        env.update(extra_env)
    try:
        p = subprocess.run([binary] + argv, cwd=cwd, capture_output=True,
                           text=True, timeout=CMD_TIMEOUT, env=env)
        return Rec(argv, cwd, p.returncode, p.stdout, p.stderr)
    except subprocess.TimeoutExpired as e:
        return Rec(argv, cwd, None, (e.stdout or ""), (e.stderr or ""), timed_out=True)


# ─────────────────────────── 断言注册表 ───────────────────────────

def chk_code_present(ctx, step, rec, code):
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    codes = diag_codes(rec.envelope)
    if code in codes:
        return True, "出现 %s" % code
    return False, "未出现 %s（实际 codes=%s）" % (code, codes or "[]")


def chk_code_absent(ctx, step, rec, code):
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    codes = diag_codes(rec.envelope)
    if code in codes:
        return False, "出现了必须不出现的 %s" % code
    return True, "未出现 %s" % code


def chk_all_codes_known(ctx, step, rec):
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    codes = diag_codes(rec.envelope)
    unknown = [c for c in codes if c not in ctx.spec_codes]
    if unknown:
        return False, "出现 03 §4 之外/未登记的码: %s" % unknown
    return True, "%d 条诊断全部在 03 §4 码表内" % len(codes)


def chk_no_internal(ctx, step, rec):
    codes = diag_codes(rec.envelope or {})
    bad = [c for c in codes if c in CODES_ALWAYS_FORBIDDEN]
    if bad:
        return False, "已知错误伪装成内部错误: %s（04 AC-15 第三句）" % bad
    return True, "无 ONTO-INTERNAL-001"


def chk_diag_field(ctx, step, rec, code, path, pred):
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    d = diag_by_code(rec.envelope, code)
    if d is None:
        return False, "诊断 %s 未出现，无法检查 %s" % (code, path)
    val = dig(d, path)
    if pred == "str_nonempty":
        ok = isinstance(val, str) and val.strip() != ""
        return ok, "%s.%s = %r%s" % (code, path, val, "" if ok else "（应为非空字符串）")
    if pred == "int_pos":
        ok = isinstance(val, int) and not isinstance(val, bool) and val > 0
        return ok, "%s.%s = %r%s" % (code, path, val, "" if ok else "（应为 >0 整数）")
    if pred == "list_nonempty":
        ok = isinstance(val, list) and len(val) > 0
        return ok, "%s.%s 长度=%s%s" % (code, path, len(val) if isinstance(val, list) else val,
                                        "" if ok else "（应为非空数组）")
    if pred.startswith("eq:"):
        want = pred[3:]
        ok = val == want
        return ok, "%s.%s = %r（期望 %r）" % (code, path, val, want)
    if pred.startswith("contains:"):
        needle = pred[len("contains:"):]
        ok = isinstance(val, str) and needle in val
        return ok, "%s.%s 含 %r → %s" % (code, path, needle, "是" if ok else "否（实际 %r）" % val)
    return False, "未知断言 %r" % pred


def chk_diag_count_at_least(ctx, step, rec, n):
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    ds = rec.envelope.get("diagnostics")
    if not isinstance(ds, list):
        return False, "信封缺 diagnostics 数组（03 §3.1）"
    return len(ds) >= n, "diagnostics 条数=%d（要求 >=%d）" % (len(ds), n)


# 03 §3.2 机读尾缀（裁决 15）：` | path=<id> -> <id> -> ... -> <id>`。
# 下游只允许按 `\ \|\ path=(.*)$` 提取，再按 ` -> ` 切分；**不得解析 message 的自由文本部分**。
CYCLE_PATH_SUFFIX = re.compile(r"\s\|\s*path=(.*)\Z", re.S)


def chk_cycle_path_closed(ctx, step, rec, code):
    """04 AC-04：输出完整环路径（首尾闭合），顺序稳定。

    只认 03 §3.2 的机读尾缀；缺尾缀 = FAIL（不是"没测到"）。绝不解析 message 的自由文本，
    否则话术一改判据就翻车（裁决 15 的原始事故：把"关系 … 但出现环 pv:Device/INV-001"当作路径首段）。
    """
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    d = diag_by_code(rec.envelope, code)
    if d is None:
        return False, "诊断 %s 未出现，无环路径可查" % code
    msg = d.get("message") or ""
    m = CYCLE_PATH_SUFFIX.search(msg)
    if not m:
        return False, ("message 缺 03 §3.2 机读尾缀 ' | path=<id> -> ... -> <id>'"
                       "（不解析自由文本）: %r" % msg)
    seg = (m.group(1) or "").strip()
    parts = [p.strip() for p in seg.split("->")]
    if len(parts) < 3:
        return False, "尾缀路径段数 %d < 3，不是环: %r" % (len(parts), seg)
    if any(not p for p in parts):
        return False, "尾缀路径含空段: %r" % seg
    closed = parts[0] == parts[-1]
    return closed, "尾缀环路径 %d 段，首尾%s: %r" % (len(parts), "闭合" if closed else "不闭合", seg)


def chk_span_line_at_decl(ctx, step, rec, code, marker):
    """03 §3.2：span 指到出问题的位置。这里核 harder 的一层：span.line 那一行，在被测文件原文里
    必须含 marker（如 ac05 的 `assert`）。读的是**数据**（fixture 原文），不是实现源码。
    看板裁决 18：这才是 AC-05 的真实严格度（而不是「subject 含断言名 A1」）。
    """
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    d = diag_by_code(rec.envelope, code)
    if d is None:
        return False, "诊断 %s 未出现" % code
    fx = (step.get("fixtures") or [None])[0]
    if not fx:
        return False, "用例未声明 fixtures，无法核对断言行（拒绝空判）"
    path = os.path.join(REPO, fx)
    try:
        lines = open(path, encoding="utf-8").read().splitlines()
    except OSError as e:
        return False, "读 fixture 失败: %s" % e
    line = (d.get("span") or {}).get("line")
    if not isinstance(line, int) or isinstance(line, bool):
        return False, "span.line 不是整数: %r" % (line,)
    if not 1 <= line <= len(lines):
        return False, "span.line=%d 超出 %s 的行数 %d" % (line, fx, len(lines))
    text = lines[line - 1]
    ok = marker in text
    return ok, "span.line=%d 指向 %r（要求该行含 %r）" % (line, text.strip(), marker)


def chk_cardinality_stated(ctx, step, rec, code):
    """04 AC-03：列出冲突实例与基数要求。基数要求 = 诊断文本里出现 n..m / n..* 形式。"""
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    d = diag_by_code(rec.envelope, code)
    if d is None:
        return False, "诊断 %s 未出现" % code
    blob = json.dumps(d, ensure_ascii=False)
    m = re.search(r"\d+\s*\.\.\s*(?:\d+|\*)", blob)
    if not m:
        return False, "诊断未写明基数要求（未找到 n..m 形式）: %s" % blob
    return True, "基数要求出现: %r" % m.group(0)


def chk_subject_contains(ctx, step, rec, code, needle):
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    d = diag_by_code(rec.envelope, code)
    if d is None:
        return False, "诊断 %s 未出现" % code
    subj = d.get("subject")
    ok = isinstance(subj, str) and needle in subj
    return ok, "%s.subject = %r（要求指向源实体，含 %r）" % (code, subj, needle)


def chk_codes_subset_of(ctx, step, rec, allowed):
    codes = diag_codes(rec.envelope or {})
    extra = [c for c in codes if c not in allowed]
    if extra:
        return False, "出现未预期的码 %s（允许集=%s）" % (extra, list(allowed))
    return True, "codes ⊆ 允许集: %s" % (codes or "[]")


def chk_any_code_in(ctx, step, rec, codes):
    got = diag_codes(rec.envelope or {})
    hit = [c for c in got if c in codes]
    return bool(hit), "命中 %s（期望至少一个来自 %s；实际 %s）" % (hit, list(codes), got)


def chk_diagnostics_stable(ctx, step, rec):
    """04 AC-04「顺序稳定」/§9.1：同输入两次 diagnostics 序列一致（顺序敏感）。"""
    step2 = dict(step)
    step2.pop("rerun_for_determinism", None)
    rec2 = execute_step(ctx, step2, rerun=True)
    if rec2.timed_out:
        return False, "第二次运行超时"
    if rec2.envelope is None:
        return False, "第二次运行输出不可解析：%s" % rec2.parse_note
    a = json.dumps((rec.envelope or {}).get("diagnostics"), ensure_ascii=False, sort_keys=True)
    b = json.dumps((rec2.envelope or {}).get("diagnostics"), ensure_ascii=False, sort_keys=True)
    if a != b:
        return False, "两次运行 diagnostics 不一致（顺序或内容漂移）"
    return True, "两次运行 diagnostics 字节一致"


def chk_file_exists(ctx, step, rec, path_tpl):
    p = ctx.expand(path_tpl)
    ok = os.path.isfile(p) and os.path.getsize(p) > 0
    return ok, "%s %s" % (p, "存在且非空" if ok else "不存在或为空")


def chk_file_json(ctx, step, rec, path_tpl):
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在" % p
    try:
        json.load(open(p, encoding="utf-8"))
        return True, "%s 是可解析 JSON" % p
    except Exception as e:
        return False, "%s 不是可解析 JSON: %s" % (p, e)


def chk_sha_recorded(ctx, step, rec, key):
    p = ctx.expand(step.get("track", ""))
    if not os.path.isfile(p):
        return False, "待跟踪文件不存在: %s" % p
    if key == "baseline":
        ctx.sha[key] = sha256_file(p)
        return True, "基线快照 sha256=%s…" % ctx.sha[key][:16]
    base = ctx.sha.get("baseline")
    if base is None:
        return False, "没有基线哈希（前序步骤未记录）"
    now = sha256_file(p)
    ok = now == base
    return ok, "快照 sha256 %s（基线 %s…）" % ("一致 " + now[:16] + "…" if ok else "变了 " + now[:16] + "…", base[:16])


def chk_no_temp_files(ctx, step, rec):
    # 扫 **--root 全域**（含 work/ 与 CLI 自己建的 .onto/），不是只扫 work/：
    # 只扫 work/ 会漏掉 root/.onto/ 下的锁与事务状态，那是把判据改松。
    junk = []
    for root, _dirs, files in os.walk(ctx.root):
        for f in files:
            if f.endswith((".tmp", ".lock", ".partial", "~")) or f.startswith(".~"):
                junk.append(os.path.join(root, f))
    return (not junk), ("无临时/锁文件残留" if not junk else "残留: %s" % junk)


def chk_spec_contains_codes(ctx, step, rec):
    """03 §8：onto spec --json 是语言与诊断码的机读准绳。"""
    if rec.envelope is None:
        return False, "spec 输出不可解析：%s" % rec.parse_note
    blob = json.dumps(rec.envelope, ensure_ascii=False)
    listed = set(re.findall(r"ONTO-[A-Z]+-\d{3}", blob))
    missing = [c for c in ctx.emitted_codes if c not in listed]
    if missing:
        return False, "onto spec 未列出实现实际报出的码: %s" % missing
    return True, "spec 列出实现实际报出的 %d 个码" % len(set(ctx.emitted_codes))


# ─────────────────── AC-07 同构：五类计数 + 04 §3.2 的四项 ───────────────────
#
# 五类比对面（brief #174 点名）：entities / relations / types / properties / assertions。
# 常量写死在这里，`counts_five` / `counts_equal` 都按它遍历 —— 谁也别想「从比对里删一项」
# 而不改这个常量（改常量会同时改掉两条断言与它们的报错文案，评审看得见）。
RT_COUNT_KEYS = ("entities", "relations", "types", "properties", "assertions")


def _is_int(v):
    return isinstance(v, int) and not isinstance(v, bool)


def _short(s, n=160):
    s = str(s)
    return s if len(s) <= n else s[:n] + "…"


def _counts_of(ctx, cap):
    """从 capture_json 取一份五类计数。缺项/非整数 ⇒ (None, 理由)，绝不当 0 处理。"""
    v = ctx.captures.get(cap)
    if not isinstance(v, dict):
        return None, "未捕获到 %s（应是 eval --json 的 data.counts，实际 %r）" % (cap, v)
    miss = [k for k in RT_COUNT_KEYS if k not in v]
    if miss:
        return None, "%s 缺五类计数中的 %s（实际键=%s）—— 缺项无从判定，不按 0 处理" % (
            cap, miss, sorted(v))
    bad = [k for k in RT_COUNT_KEYS if not _is_int(v[k])]
    if bad:
        return None, "%s 的 %s 不是整数" % (cap, bad)
    return dict((k, v[k]) for k in RT_COUNT_KEYS), None


def chk_counts_five(ctx, step, rec, cap):
    """五类计数必须齐全且为整数（缺一类 = 不可判定 ⇒ 红，不许静默跳过）。"""
    counts, err = _counts_of(ctx, cap)
    if counts is None:
        return False, err
    return True, "五类齐全: " + ", ".join("%s=%d" % (k, counts[k]) for k in RT_COUNT_KEYS)


def chk_counts_equal(ctx, step, rec, cap_a, cap_b, nonzero=""):
    """brief #174：五类计数逐项相等，**一项都不许从比对里删**。

    `nonzero` = 本样本必须真带内容的类别。它挡住 0==0 的假绿：断言样本 `relations=0`、
    属性样本 `assertions=0` 都是合法的 0，但若某类的**源侧**也是 0，那这一类根本没被观测到，
    此时「相等」不构成同构证据。五类里每一类都必须被至少一个样本以非零源计数覆盖。
    """
    a, err = _counts_of(ctx, cap_a)
    if a is None:
        return False, err
    b, err = _counts_of(ctx, cap_b)
    if b is None:
        return False, err
    want = [x.strip() for x in (nonzero or "").split(",") if x.strip()]
    unknown = [k for k in want if k not in RT_COUNT_KEYS]
    if unknown:
        return False, "用例把五类之外的类别写进 nonzero: %s（合法: %s）" % (unknown, list(RT_COUNT_KEYS))
    zero = [k for k in want if a[k] == 0]
    if zero:
        return False, "源侧 %s 计数为 0 —— 该类别未被真正观测，0==0 不算同构" % zero
    if a["entities"] <= 0:
        return False, "源侧 entities=0：空图不构成同构证据（拒绝空对空）"
    diff = ["%s %d→%d" % (k, a[k], b[k]) for k in RT_COUNT_KEYS if a[k] != b[k]]
    if diff:
        return False, "五类计数不等（%d/%d 项）: %s" % (len(diff), len(RT_COUNT_KEYS), "; ".join(diff))
    return True, "五类逐项相等: " + ", ".join("%s=%d" % (k, a[k]) for k in RT_COUNT_KEYS)


def chk_identity_equal(ctx, step, rec, cap_a, cap_b):
    """04 §3.2 第一、二项：节点集合按标识、边集合按 (from,type,to)。

    用 `eval --json` 的 `data.identity`（已由实现排序）做**集合**比较，不比顺序。
    """
    sides = []
    for cap in (cap_a, cap_b):
        v = ctx.captures.get(cap)
        if not isinstance(v, dict):
            return False, "未捕获到 %s（应是 eval --json 的 data.identity）" % cap
        miss = [k for k in ("entities", "relations", "types") if not isinstance(v.get(k), list)]
        if miss:
            return False, "%s 缺 identity 的 %s" % (cap, miss)
        sides.append(v)
    a, b = sides
    if len(a["entities"]) == 0:
        return False, "源侧 identity.entities 为空：空对空不算同构"
    diffs = []
    for k in ("entities", "relations", "types"):
        sa, sb = sorted(a[k]), sorted(b[k])
        if sa != sb:
            diffs.append("%s（源 %d / 回读 %d；源独有 %s；回读独有 %s）" % (
                k, len(sa), len(sb),
                _short([x for x in sa if x not in sb][:3]),
                _short([x for x in sb if x not in sa][:3])))
    if diffs:
        return False, "04 §3.2 标识集合不一致: " + "; ".join(diffs)
    return True, "identity 全等: entities=%d relations=%d types=%d" % (
        len(a["entities"]), len(a["relations"]), len(a["types"]))


SPAN_KEY = "span"


def _strip_span(obj):
    """比对前去掉源位置 `span`。

    04 §3.2 的同构判定项只有四项：节点集合（按标识）、边集合（按 from,type,to）、每节点类型与
    **属性值**、双时态字段。源位置不在其中：把 `span` 留在比对里，等于要求回读后行号列号也一模一样，
    那是**过严**（会把合法的重新编号判成有损），不是更严。属性值、类型、双时态全部保留。
    """
    if isinstance(obj, dict):
        return dict((k, _strip_span(v)) for k, v in obj.items() if k != SPAN_KEY)
    if isinstance(obj, list):
        return [_strip_span(x) for x in obj]
    return obj


def _snapshot_model(path):
    try:
        with open(path, encoding="utf-8") as f:
            obj = json.load(f)
    except OSError as e:
        return None, "读不到 %s: %s" % (path, e)
    except ValueError as e:
        return None, "%s 不是可解析 JSON: %s" % (path, e)
    m = obj.get("model") if isinstance(obj, dict) else None
    if not isinstance(m, dict):
        return None, "%s 缺 model 段（应是 eval --out 的规范快照）" % path
    return m, None


def _canon_list(xs):
    """把一条列表规范化成**与顺序无关**的字符串集合（04 §3.2：属性顺序不影响判定）。"""
    return sorted(json.dumps(_strip_span(x), ensure_ascii=False, sort_keys=True) for x in xs)


def chk_snapshots_isomorphic(ctx, step, rec, path_a, path_b):
    """04 §3.2 第三、四项的机读取证：两份规范快照的 `model` 里 entities / relations / assertions
    逐条内容一致（节点类型、属性值、双时态都在实体里，去掉 span 后整条比）。

    这条补的是「计数相等但内容漂移」的缝：节点数一样、属性值被改掉，计数比对看不出来。
    已知边界（自陈）：**不做** `model.schema` 的内部结构比对（如 PropertyDef.datatype），
    04 §3.2 只列四项；schema 层的**数量**损失由五类计数里的 types/properties 抓住。
    """
    pa, pb = ctx.expand(path_a), ctx.expand(path_b)
    ma, ea = _snapshot_model(pa)
    if ma is None:
        return False, ea
    mb, eb = _snapshot_model(pb)
    if mb is None:
        return False, eb
    for m, nm in ((ma, "源"), (mb, "回读")):
        for seg in ("entities", "relations", "assertions"):
            if not isinstance(m.get(seg), list):
                return False, "%s快照的 model.%s 不是数组（无从比对 04 §3.2）" % (nm, seg)
    if len(ma["entities"]) == 0:
        return False, "源快照 model.entities 为空：空对空不算同构"
    diffs = []
    for seg in ("entities", "relations", "assertions"):
        ca, cb = _canon_list(ma[seg]), _canon_list(mb[seg])
        if ca != cb:
            diffs.append("%s（源 %d 条 / 回读 %d 条；源独有 %s；回读独有 %s）" % (
                seg, len(ca), len(cb),
                _short([x for x in ca if x not in cb][:2]),
                _short([x for x in cb if x not in ca][:2])))
    if diffs:
        return False, "04 §3.2 图不同构（去掉 span 后仍不一致）: " + "; ".join(diffs)
    return True, ("entities/relations/assertions 同构（去 span 后逐条一致）: %d 节点 / %d 边 / %d 断言"
                  % (len(ma["entities"]), len(ma["relations"]), len(ma["assertions"])))


CHECKS = {
    "code_present": chk_code_present,
    "code_absent": chk_code_absent,
    "all_codes_known": chk_all_codes_known,
    "no_internal": chk_no_internal,
    "diag_field": chk_diag_field,
    "diag_count_at_least": chk_diag_count_at_least,
    "cycle_path_closed": chk_cycle_path_closed,
    "span_line_at_decl": chk_span_line_at_decl,
    "cardinality_stated": chk_cardinality_stated,
    "subject_contains": chk_subject_contains,
    "codes_subset_of": chk_codes_subset_of,
    "any_code_in": chk_any_code_in,
    "diagnostics_stable": chk_diagnostics_stable,
    "file_exists": chk_file_exists,
    "file_json": chk_file_json,
    "sha_recorded": chk_sha_recorded,
    "no_temp_files": chk_no_temp_files,
    "spec_contains_codes": chk_spec_contains_codes,
    "counts_five": chk_counts_five,
    "counts_equal": chk_counts_equal,
    "identity_equal": chk_identity_equal,
    "snapshots_isomorphic": chk_snapshots_isomorphic,
}


# ─────────────────────────── 上下文与引擎 ───────────────────────────

class Ctx(object):
    def __init__(self, binary, spec_codes, selftest):
        self.binary = binary
        self.spec_codes = spec_codes
        self.selftest = selftest
        self.root = None       # 绝对：<REPO>/target/acceptance/<ac>（--root 的目标）
        self.root_rel = None   # 相对 REPO：target/acceptance/<ac>（argv 里显式传 --root 用）
        self.work = None       # 绝对：<root>/work（fixture 副本与输出都住这里）
        self.work_rel = None   # 相对 root：work（argv 里可移植的相对路径前缀）
        self.captures = {}
        self.sha = {}
        self.emitted_codes = []
        self.records = []

    def expand(self, s):
        if not isinstance(s, str):
            return s
        out = (s.replace("{work}", self.work or "")
                .replace("{rel}", self.work_rel or "")
                .replace("{root}", self.root or "")
                .replace("{repo}", REPO))
        for k, v in self.captures.items():
            # 只展字符串捕获：capture_json 存的是结构化值（counts/identity），它只供断言读取，
            # 不参与 argv 拼接（当字符串插进命令行只会把判据弄成不可读）
            if isinstance(v, str):
                out = out.replace("{%s}" % k, v)
        return out


def resolve_argv(ctx, step):
    argv = []
    for item in step.get("argv", []):
        if isinstance(item, dict):
            if ctx.captures.get(item.get("pair_if")):
                argv.extend([ctx.expand(x) for x in item.get("then", [])])
            else:
                argv.extend([ctx.expand(x) for x in item.get("else", [])])
            continue
        v = ctx.expand(item)
        if v == "":
            continue
        argv.append(v)
    return argv


def execute_step(ctx, step, rerun=False):
    if not ctx.binary:
        raise NotRun("ontology 二进制不存在（ONTO_BIN 未设置、PATH 无 onto、target/{debug,release}/onto 均缺失）")
    for fx in step.get("fixtures", []):
        p = os.path.join(REPO, fx)
        if not os.path.isfile(p):
            raise NotRun("fixture 缺失: %s（tests/fixtures/** 属 @fixtures，不归检查器）" % fx)
    if step.get("needs_cmd") and not ctx.cmd_available(step["needs_cmd"]):
        raise NotRun("命令面不支持：%s（03 §2.1 未见入口）" % step["needs_cmd"])
    # 裁决 14：--root 显式传入（03 §1.1 全局参数），绝不让"cwd 默认值"参与判定。
    # 用相对 REPO 的形式传，verdict 里就不会出现本机绝对路径（R4 跨机器可比）。
    argv = ["--root", ctx.root_rel] + resolve_argv(ctx, step)
    cwd = ctx.work if step.get("cwd") == "work" else os.path.join(REPO, step.get("cwd") or ".")
    rec = run_cmd(ctx.binary, argv, cwd)
    if looks_unsupported(rec):
        raise NotRun("命令不支持：onto %s 返回用法错误（exit=2）" % " ".join(argv))
    if not rerun:
        ctx.records.append(rec)
        ctx.emitted_codes.extend(diag_codes(rec.envelope or {}))
    return rec


def check_exit(step, rec):
    rule = step.get("exit", "eq:1")
    if rec.timed_out:
        return False, "超时 %ds 无结论（既不是『通过』，也不是『没跑』）" % CMD_TIMEOUT
    if rule == "any":
        return True, "exit=%s（本步规格不约束退出码）" % rec.exit
    if rule.startswith("eq:"):
        want = int(rule[3:])
        return rec.exit == want, "exit=%s（期望 %s）" % (rec.exit, want)
    if rule == "nonzero":
        if rec.exit == 0:
            return False, "exit=0（期望非 0）"
        if rec.exit in (2, 4, 5):
            return False, ("exit=%s —— 语义不符：03 §2.3 中 2=用法错误/4=版本冲突/5=安全IO，"
                           "本条是 error 级诊断，应为 1" % rec.exit)
        if rec.exit == 3:
            return False, "exit=3（内部错误，不是可判定的校验失败）"
        return True, "exit=%s（非 0 且属于校验失败语义）" % rec.exit
    return False, "未知 exit 规则 %r" % rule


def run_case(mod, ctx):
    ac = mod.AC
    result = {"ac": ac, "title": getattr(mod, "TITLE", ""), "spec": getattr(mod, "SPEC", ""),
              "fixtures": [], "steps": [], "verdict": PASS}
    # 工作根建在 --root 之内：target/acceptance/<ac>/，下分 work/ 存 fixture 副本与输出。
    # 命令的 cwd 固定为 REPO，路径一律相对 --root 解析（03 §1.1「所有相对路径以此为基准」）。
    ctx.root_rel = os.path.join(WORK_BASE_REL, ac.lower())
    ctx.root = os.path.join(REPO, ctx.root_rel)
    ctx.work_rel = "work"
    ctx.work = os.path.join(ctx.root, ctx.work_rel)
    shutil.rmtree(ctx.root, ignore_errors=True)
    os.makedirs(ctx.work)
    verdicts = []
    try:
        for step in mod.STEPS:
            sres = {"id": step["id"], "spec": step.get("spec", ""), "cmd": None,
                    "exit": None, "status": PASS, "items": []}
            try:
                for fx in step.get("fixtures", []):
                    sres["fixtures"] = step.get("fixtures", [])
                    if not os.path.isfile(os.path.join(REPO, fx)):
                        raise NotRun("fixture 缺失: %s" % fx)
                for src in step.get("fixtures", []) + step.get("stage", []):
                    # fixture 副本落进 work/：argv 只写 work/<名>（相对 --root），不写仓库内路径，
                    # 这样 CLI 的写入全部落在 work/ 里（含 .onto/），跑完随 root 一起删掉。
                    dst = os.path.join(ctx.work, os.path.basename(src))
                    if not os.path.exists(dst):
                        shutil.copy(os.path.join(REPO, src), dst)
                rec = execute_step(ctx, step)
                sres["cmd"] = rec.cmd_str()
                sres["exit"] = rec.exit
                ok, detail = check_exit(step, rec)
                sres["items"].append({"what": "exit", "ok": ok, "detail": detail})
                for cap, paths in (step.get("capture") or {}).items():
                    val = None
                    for p in paths:
                        val = dig(rec.envelope or {}, p)
                        if isinstance(val, str) and val:
                            break
                        val = None
                    if val:
                        ctx.captures[cap] = val
                # capture_json：结构化捕获（dict/list）。**不参与 argv 展开**（argv 只认字符串 capture），
                # 只供断言读取。五类计数/identity 是对象，用 capture 会被静默丢掉 ⇒ 单独开一个字段，
                # 不动既有 capture 的字符串语义（AC-11 的 tx_id、AC-15 的码表都还按老规则工作）。
                for cap, paths in (step.get("capture_json") or {}).items():
                    val = None
                    for p in paths:
                        val = dig(rec.envelope or {}, p)
                        if isinstance(val, (dict, list)):
                            break
                        val = None
                    if val is not None:
                        ctx.captures[cap] = val
                for chk in step.get("checks", []):
                    name, args = chk[0], chk[1:]
                    fn = CHECKS.get(name)
                    if fn is None:
                        sres["items"].append({"what": name, "ok": False, "detail": "未知断言 %r" % name})
                        continue
                    try:
                        ok, detail = fn(ctx, step, rec, *args)
                    except NotRun:
                        raise
                    except Exception as e:  # 脏输入不崩：归类为失败
                        ok, detail = False, "断言异常（输入不合法？）: %s: %s" % (type(e).__name__, e)
                    sres["items"].append({"what": "%s(%s)" % (name, ", ".join(map(str, args))),
                                          "ok": ok, "detail": detail})
                if any(not i["ok"] for i in sres["items"]):
                    sres["status"] = FAIL
            except NotRun as e:
                sres["status"] = NOTRUN
                sres["items"].append({"what": "run", "ok": False, "detail": str(e)})
            verdicts.append(sres["status"])
            result["steps"].append(sres)
    finally:
        if not os.environ.get("ACCEPTANCE_KEEP_WORK"):
            shutil.rmtree(ctx.root, ignore_errors=True)
    if FAIL in verdicts:
        result["verdict"] = FAIL
    elif NOTRUN in verdicts:
        result["verdict"] = NOTRUN
    return result


# ─────────────────────────── 二进制与命令面探测 ───────────────────────────

STUB_MARKER = "ONTO-TEST-DOUBLE"


def find_binary():
    cands = []
    if os.environ.get("ONTO_BIN"):
        cands.append(os.environ["ONTO_BIN"])
    w = shutil.which("onto")
    if w:
        cands.append(w)
    for rel in ("target/release/onto", "target/debug/onto"):
        cands.append(os.path.join(REPO, rel))
    for c in cands:
        if c and os.path.isfile(c) and os.access(c, os.X_OK):
            return os.path.abspath(c)
    return None


def probe_selftest(binary):
    """喂的是测试替身就必须自曝身分：替身结果永不写成项目证据。"""
    if not binary:
        return False
    try:
        p = subprocess.run([binary, "--version"], capture_output=True, text=True, timeout=20)
        return STUB_MARKER in ((p.stdout or "") + (p.stderr or ""))
    except Exception:
        return False


def probe_commands(binary):
    """只用于探测命令面是否存在（不用于判定语义）。"""
    avail = set()
    if not binary:
        return avail
    try:
        p = subprocess.run([binary, "--help"], capture_output=True, text=True, timeout=20)
        blob = (p.stdout or "") + (p.stderr or "")
        for m in re.findall(r"\b(eval|validate|lint|query|diff|merge|export|render|tx|mcp|spec|init|import)\b", blob):
            avail.add(m)
    except Exception:
        pass
    return avail


Ctx.cmd_available = lambda self, name: name in (self.available_cmds or set())


# ─────────────────────────── 报告 ───────────────────────────

def load_cases(only=None):
    mods = []
    if not os.path.isdir(CASES_DIR):
        raise SystemExit("check: 用例目录不存在: %s" % CASES_DIR)
    sys.path.insert(0, CASES_DIR)
    for fn in sorted(os.listdir(CASES_DIR)):
        if not fn.endswith(".py") or fn.startswith("_"):
            continue
        mod = __import__(fn[:-3])
        if only and mod.AC not in only:
            continue
        mods.append(mod)
    return mods


def apply_mutation(mods, mut):
    """自证变红用：把某条 AC 的判据改错，检查器必须报 FAIL。"""
    if not mut:
        return None
    m = re.match(r"^(AC-\d+):(\w+)=(.*)$", mut)
    if not m:
        raise SystemExit("--mutate 格式应为 'AC-01:exit=eq:0' 或 'AC-01:codes_present=ONTO-NOPE-999'")
    ac, key, val = m.group(1), m.group(2), m.group(3)
    hit = 0
    for mod in mods:
        if mod.AC != ac:
            continue
        for step in mod.STEPS:
            if key == "exit":
                step["exit"] = val
                hit += 1
            elif key in ("codes_present", "codes_absent"):
                step.setdefault("checks", [])
                for i, chk in enumerate(step["checks"]):
                    if chk[0] == "code_present" and key == "codes_present":
                        step["checks"][i] = ("code_present", val)
                        hit += 1
                for i, chk in enumerate(step["checks"]):
                    if chk[0] == "code_absent" and key == "codes_absent":
                        step["checks"][i] = ("code_absent", val)
                        hit += 1
            else:
                raise SystemExit("--mutate 不支持的字段: %s" % key)
    if hit == 0:
        raise SystemExit("--mutate %s 未命中任何判据（拒绝空变更假装自证）" % mut)
    return "%s → %s 的判据被改为 %r（%d 处）" % (ac, key, val, hit)


def main(argv):
    only, mut, json_out, force_no_binary = set(), None, False, False
    args = argv[1:]
    i = 0
    while i < len(args):
        a = args[i]
        if a == "--case":
            i += 1
            only.add(args[i])
        elif a == "--mutate":
            i += 1
            mut = args[i]
        elif a == "--json":
            json_out = True
        elif a == "--no-binary":
            # 仅自测用：证明「二进制缺失 ⇒ NOT-RUN」不会被折算成 PASS
            force_no_binary = True
        elif a in ("-h", "--help"):
            print(__doc__)
            print("用法: bash tools/acceptance/run.sh [--case AC-01 ...] [--mutate 'AC-01:exit=eq:0'] [--json]")
            return 0
        else:
            raise SystemExit("未知参数: %s" % a)
        i += 1

    spec_codes = load_spec_codes()
    binary = None if force_no_binary else find_binary()
    selftest = probe_selftest(binary)
    ctx = Ctx(binary, spec_codes, selftest)
    ctx.available_cmds = probe_commands(binary)
    mods = load_cases(only)
    if not mods:
        raise SystemExit("check: 没有匹配的用例（--case %s）" % ",".join(sorted(only)))
    mutation_note = apply_mutation(mods, mut)

    results = []
    for mod in mods:
        ctx.captures, ctx.sha, ctx.work, ctx.emitted_codes = {}, {}, None, []
        try:
            results.append(run_case(mod, ctx))
        except Exception:
            results.append({"ac": mod.AC, "title": getattr(mod, "TITLE", ""),
                            "spec": getattr(mod, "SPEC", ""), "steps": [],
                            "verdict": FAIL,
                            "steps_err": traceback.format_exc()})

    counts = {PASS: 0, FAIL: 0, NOTRUN: 0}
    for r in results:
        counts[r["verdict"]] += 1

    if json_out:
        print(json.dumps({"binary": binary, "selftest": selftest, "mutation": mutation_note,
                          "counts": {PASS: counts[PASS], FAIL: counts[FAIL], "NOT-RUN": counts[NOTRUN]},
                          "results": [{"ac": r["ac"], "verdict": r["verdict"], "steps": r["steps"]}
                                      for r in results]},
                         ensure_ascii=False, indent=2))
    else:
        print_report(ctx, results, counts, mutation_note)

    if not selftest:
        write_verdicts(results, binary)
    else:
        print("\n[SELFTEST-ONLY] 本次喂的是测试替身（%s）：上面的 PASS/FAIL 只用于证明判据会红/会绿，"
              "\n                  一律不可作为项目证据，verdict 文件未写入。" % STUB_MARKER)

    if counts[FAIL]:
        return 1
    if counts[NOTRUN]:
        return 4 if selftest else 3
    return 4 if selftest else 0


def print_report(ctx, results, counts, mutation_note):
    print("onto 独立验收检查器 · repo=%s" % REPO)
    print("binary : %s" % (ctx.binary or "（缺失 —— 本轮 onto-cli 未上岗）"))
    print("命令面 : %s" % (", ".join(sorted(ctx.available_cmds)) or "（探测不到 --help）"))
    print("码表   : %d 条，解析自 03-接口与命令.md §四" % len(ctx.spec_codes))
    if mutation_note:
        print("突变   : %s" % mutation_note)
    print("")
    for r in results:
        print("── %s %s %s" % (r["ac"], r.get("title", ""), "─" * max(4, 46 - len(r["ac"]) - len(r.get("title", "")))))
        if r.get("spec"):
            print("   判据出处: %s" % r["spec"])
        if r.get("steps_err"):
            print("   引擎异常（判 FAIL，不掩盖）:\n%s" % r["steps_err"])
        for s in r["steps"]:
            print("   [%s] %s" % (s["status"], s["id"]))
            if s.get("cmd"):
                print("      cmd : %s" % s["cmd"])
                print("      exit: %s" % s["exit"])
            if s.get("spec"):
                print("      spec: %s" % s["spec"])
            for it in s["items"]:
                mark = "ok  " if it["ok"] else ("--  " if s["status"] == NOTRUN else "红  ")
                print("      %s %s: %s" % (mark, it["what"], it["detail"]))
        print("   => %s" % r["verdict"])
        print("")
    print("── 汇总 " + "─" * 40)
    print("PASS=%d  FAIL=%d  NOT-RUN=%d" % (counts[PASS], counts[FAIL], counts[NOTRUN]))
    print("NOT-RUN 不计入 PASS。存在 NOT-RUN 时检查器以退出码 3 结束，不当通过。")
    if counts[FAIL]:
        print("结论: 存在 FAIL —— 不得通过。")
    elif counts[NOTRUN]:
        print("结论: 无 FAIL，但 %d 条未观测到（未触发 ≠ 通过）。" % counts[NOTRUN])
    else:
        print("结论: 八条 P0 AC 全部 PASS（仍需 04 §十一 独立验收流程复跑）。")


def write_verdicts(results, binary):
    os.makedirs(VERDICTS_DIR, exist_ok=True)
    for r in results:
        payload = {
            "ac": r["ac"], "verdict": r["verdict"], "title": r.get("title", ""),
            "spec": r.get("spec", ""), "binary": binary,
            "steps": [{"id": s["id"], "cmd": s["cmd"], "exit": s["exit"], "status": s["status"],
                       "spec": s.get("spec", ""),
                       "evidence": [i for i in s["items"]]} for s in r["steps"]],
            "note": "NOT-RUN 绝不折算 PASS；判据只认命令+退出码+输出（04 一、验收原则）。",
        }
        path = os.path.join(VERDICTS_DIR, "%s.json" % r["ac"])
        with open(path, "w", encoding="utf-8") as f:
            json.dump(payload, f, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
