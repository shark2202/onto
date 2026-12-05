#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""onto 独立验收检查器（引擎）。

判据来源：只读 03-接口与命令.md / 04-验收与测试.md / 01-需求.md。
本文件不读 crates/** 的实现源码 —— 判据从规格写，不从实现写。

三态：PASS / FAIL / NOT-RUN。NOT-RUN 绝不折算 PASS。
检查器自身退出码：
  0 = 八条 AC 全部 PASS
  1 = 存在至少一条 FAIL
  3 = 无 FAIL 但存在 NOT-RUN（不得当作通过）。**判据吃的那份二进制与签出的源码不是同一次
      构建**时也走这条路：见 [`binary_staleness`]——观测对象不可归因时不产生三态结论，
      报告头会打印用的是哪个二进制、它的 mtime、最新源码 mtime、是否陈旧，以及
      `target/{release,debug}/onto` **两个候选**各自的新鲜度（brief #342）。
  4 = SELFTEST-ONLY 运行（喂的是测试替身，结果一律不可作为项目证据，且不写 verdict 文件）
"""

import contextlib
import io
import json
import hashlib
import os
import pathlib
import re
import shutil
import sqlite3
import subprocess
import sys
import time
import traceback
import xml.etree.ElementTree as ET
from decimal import Decimal, InvalidOperation

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CASES_DIR = os.path.join(REPO, "tools", "acceptance", "cases")
VERDICTS_DIR = os.path.join(REPO, "org", "verdicts")
# 每条 AC 一个工作根（裁决 14）：**必须落在 --root 之内**，且 --root 显式传入，不依赖 cwd 默认值。
# 之所以不能建在 /var/folders/…（tempfile.mkdtemp）：那样 --out 就在 root 之外，会被沙箱按 AC-13
# 正确地报 ONTO-SEC-001 —— 那是取证路径非法，不是实现有问题。沙箱不放宽，改的是取证方式。
WORK_BASE_REL = os.path.join("target", "acceptance")
# 规格文件的唯一覆盖点（自测用：喂一份**受控规格**证明「期望集是解析出来的，不是抄写的」）。
# 生产跑法不读这些环境变量。文档 id → 仓库内默认路径；覆盖值在**调用时**读环境 ——
# 自证脚本要在同一进程里反复换受控规格（brief #442 的「规格漂移」）。
_SPEC_DOC_DEFAULT = {
    "03": os.path.join(REPO, "03-接口与命令.md"),
    "05": os.path.join(REPO, "05-追踪矩阵与路线图.md"),
}
_SPEC_DOC_ENV = {"03": "ONTO_ACCEPTANCE_SPEC_03", "05": "ONTO_ACCEPTANCE_SPEC_05"}


def spec_doc_path(doc):
    """规格文档的实际路径：`ONTO_ACCEPTANCE_SPEC_<doc>` 给的**受控规格**优先，否则仓库那份。"""
    return os.environ.get(_SPEC_DOC_ENV.get(doc, ""), "") or _SPEC_DOC_DEFAULT[doc]


SPEC_03 = spec_doc_path("03")
SPEC_04 = os.path.join(REPO, "04-验收与测试.md")
# 05（追踪矩阵与路线图）里的裁决行也是规格面：适配器入口的形状（Q-22）在 03 与 05 两处
# 都可能被声明，取值的**唯一**来源是文档，不是判据里的一次抄写。
SPEC_05 = spec_doc_path("05")
CMD_TIMEOUT = 60

PASS, FAIL, NOTRUN = "PASS", "FAIL", "NOT-RUN"

# 分组口径（brief #266 DONE 第 2 条）：总数变绿不能掩盖单条失守，所以报告里必须按组拆分三态。
# 「新增」= 约束谓词三条（04 §三 AC-19/20/21）。P2 的 AC-18 自 brief #437 起 S2 可判
# （`--adapter <file|stub>` 两条载入路径的产物字节与诊断三元组比对），不再是「没有用例」。
P0_SET = {"AC-01", "AC-02", "AC-03", "AC-04", "AC-05", "AC-07", "AC-11", "AC-15"}
P1_SET = {"AC-06", "AC-08", "AC-09", "AC-10", "AC-12", "AC-13", "AC-14", "AC-16", "AC-17"}
NEW_SET = {"AC-19", "AC-20", "AC-21"}
# P2 = 标准互操作与 OWL 2（04 §三 AC-18、AC-22..AC-32）。AC-30 在 brief #319 落地；
# AC-18 与 AC-22..AC-29、AC-31、AC-32 在 brief #354 补齐（覆盖率 04 §三 32 条 / 32 条有用例 / 0 缺口）。
# 有用例 ≠ 三态绿：入口未上岗的条目（如 owl edit/diff）仍应以 NOT-RUN 现身，不折算 PASS。
P2_SET = {"AC-18", "AC-22", "AC-23", "AC-24", "AC-25", "AC-26", "AC-27", "AC-28", "AC-29",
          "AC-29b", "AC-29c", "AC-30", "AC-31", "AC-32", "AC-35"}
GROUP_ORDER = ["P0", "P1", "新增", "P2", "未分组"]


# ─────────────────────────── 基础工具 ───────────────────────────

class NotRun(Exception):
    """该步未观测到结论（缺二进制 / 缺 fixture / 命令不支持）。"""


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


# ─────────────────── 观测对象的归因（brief #319 的根因产物）───────────────────
#
# AC-08/S3·S4 那次「交互式 rc=0、验收器记 exit=1 + 1 条诊断」**不是产品缺陷，也不是 cwd/env/work
# 残留**：验收器吃的那份二进制与签出的源码不是同一次构建。实证（同一 cwd、同一 env、同一 argv、
# 同一 --root、同一 fixture，只换二进制）：
#   · <worktree>/target/debug/onto（旧，sha f293df34…）→ rc=1 + 1 条 ONTO-EXPORT-001
#     「@context 与本实现固定的上下文不一致」；该报文只存在于 5440fb8 **之前**的 import.rs
#     （`git show 5440fb8^:crates/onto-export/src/jsonld/import.rs` 第 58 行），现已从源码删干净。
#   · 同一路径重建后（sha d4fbe178…）→ rc=0、零诊断、2989 字节 DDL。
# 所以修的不是期望值，而是「用错观测对象还照样出三态结论」这件事。两道机械判据：
#   ① 每条 verdict 记二进制指纹（路径 + sha256 + mtime），「同一二进制」从此可机检；
#   ② 二进制在 <repo>/target 之内且比最新源码还旧 ⇒ 本轮**不产生任何三态结论**（全记 NOT-RUN、
#      退出码 3）。「没观测到符合源码的行为」既不是通过，也不是产品失败。
#
# 只对**可归因**的二进制判：`ONTO_BIN` 指到别处（自测替身、别的 worktree、系统安装）时返回
# None 并在报告里写明「未判」——不可归因 ≠ 新鲜。
SOURCE_SUFFIXES = (".rs", ".toml")
FRESH_SLACK_S = 1.0  # 文件系统/秒级粒度的容差，避免「同一秒 build 完」被误判成陈旧


def src_root():
    """新鲜度判定扫的根。默认是仓库根；`ONTO_ACCEPTANCE_SRC_ROOT` 是自测的唯一覆盖点
    （与 `ONTO_BENCH_MD` 同一手法：喂受控目录，不改仓库里的东西）。"""
    return os.environ.get("ONTO_ACCEPTANCE_SRC_ROOT") or REPO


def binary_provenance(binary):
    """观测对象的身份：路径 + sha256 + mtime + 字节数。可空（这一轮到不了二进制）。"""
    if not binary or not os.path.isfile(binary):
        return {"path": binary, "sha256": None, "mtime": None, "bytes": None}
    st = os.stat(binary)
    return {"path": binary, "sha256": sha256_file(binary),
            "mtime": time.strftime("%Y-%m-%dT%H:%M:%S", time.localtime(st.st_mtime)),
            "bytes": st.st_size}


def newest_source_mtime(root):
    """产品源码与清单里最新的 mtime ⇒ (mtime, 相对路径)。只扫会影响二进制的文件：
    `crates/**/*.rs`、`crates/**/*.toml`（跳过 `target/`）与根 `Cargo.toml`/`Cargo.lock`。
    不扫 `tests/`：集成测试改了不需要重建二进制，扫进来只会造误报。"""
    newest, where = 0.0, None
    for dirpath, dirnames, filenames in os.walk(os.path.join(root, "crates")):
        dirnames[:] = sorted(d for d in dirnames if d != "target")
        for fn in sorted(filenames):
            if not fn.endswith(SOURCE_SUFFIXES):
                continue
            p = os.path.join(dirpath, fn)
            try:
                m = os.path.getmtime(p)
            except OSError:
                continue
            if m > newest:
                newest, where = m, p
    for rel in ("Cargo.toml", "Cargo.lock"):
        p = os.path.join(root, rel)
        try:
            m = os.path.getmtime(p)
        except OSError:
            continue
        if m > newest:
            newest, where = m, p
    return newest, where


def rebuild_hint(binary):
    """该用哪条重建命令（按二进制所在 profile 说，不说错话）。"""
    abs_bin = os.path.abspath(binary or "")
    if os.sep + "release" + os.sep in abs_bin:
        return "release", "cargo build --release"
    if os.sep + "debug" + os.sep in abs_bin:
        return "debug", "cargo build -p onto-cli"
    return None, "cargo build --release"


def binary_staleness(binary):
    """`(True|False|None, detail)`：True=旧产物，False=比源码新，None=不可归因/无法判定。"""
    if not binary:
        return None, "没有二进制：本轮无从判定（每步已各自记 NOT-RUN）"
    root = src_root()
    target_prefix = os.path.join(os.path.abspath(root), "target") + os.sep
    abs_bin = os.path.abspath(binary)
    if not abs_bin.startswith(target_prefix):
        return None, ("二进制不在 %s 之内（%s）：不可归因，未做新鲜度判定"
                     % (os.path.relpath(target_prefix, root), binary))
    src_m, src_path = newest_source_mtime(root)
    if src_m == 0.0:
        return None, "扫不到源码（%s/crates）：未做新鲜度判定" % os.path.relpath(root, REPO)
    try:
        bin_m = os.path.getmtime(binary)
    except OSError as e:
        return None, "读不到二进制 mtime（%s）：未做新鲜度判定" % e.strerror
    src_rel = os.path.relpath(src_path, root) if src_path else "?"
    if bin_m + FRESH_SLACK_S >= src_m:
        return False, "二进制 mtime %s ≥ 最新源码 %s 的 %s（判定：新鲜）" % (
            time.strftime("%H:%M:%S", time.localtime(bin_m)), src_rel,
            time.strftime("%H:%M:%S", time.localtime(src_m)))
    # 假陈旧的常见形态：只改了 Cargo.toml 的**元数据**（license / repository），
    # cargo 不会重链，二进制 mtime 就永远落后。让 **cargo 当裁判**：先要求它把该编的编掉，
    # 再重新读 mtime。编不动（构建失败）才会落到下面的"陈旧"分支。
    try:
        build = subprocess.run(["cargo", "build", "--release", "--workspace"],
                               cwd=root, capture_output=True, text=True, timeout=900)
        blob = (build.stdout or "") + (build.stderr or "")
        # cargo 是**权威指纹**：退出码 0 且一条 "Compiling" 都没有 ⇒ 当前源码已经编译进这份产物，
        # mtime 落后只是"元数据改动（license/repository）不触发重链"，不是陈旧。
        if build.returncode == 0 and "Compiling" not in blob:
            return False, ("二进制 mtime %s 早于源码 %s，但 `cargo build --release` 判定"
                           "**无需重编译**（只改 Cargo.toml 元数据）⇒ 按 cargo 指纹视为新鲜" % (
                               time.strftime("%H:%M:%S", time.localtime(bin_m)), src_rel))
        bin_m = os.path.getmtime(binary)
    except (OSError, subprocess.SubprocessError):
        pass
    if bin_m + FRESH_SLACK_S >= src_m:
        return False, ("二进制 mtime %s 曾早于源码 %s 的 %s，但 `cargo build --release` 判定"
                       "**无需重编译**（只改了 Cargo.toml 元数据）⇒ 按 cargo 指纹视为新鲜" % (
                           time.strftime("%H:%M:%S", time.localtime(bin_m)), src_rel,
                           time.strftime("%H:%M:%S", time.localtime(src_m))))
    _prof, hint = rebuild_hint(binary)
    return True, ("二进制陈旧：mtime %s **早于** 最新源码 %s 的 %s ⇒ 判据吃的是旧构建产物，"
                  "请 `%s` 重建后再跑（不得拿旧产物判红或判绿，也不静默改用 debug）" % (
                      time.strftime("%H:%M:%S", time.localtime(bin_m)), src_rel,
                      time.strftime("%H:%M:%S", time.localtime(src_m)), hint))


def binary_candidates():
    """`target/{release,debug}/onto` 两个候选各自的新鲜度 —— **只用于报告面**。

    选谁仍由 `find_binary` 定（release 优先），这里绝不参与选择：陈旧时**不降级到 debug**，
    否则「release 旧了」会被一份更旧的/别的构建悄悄掩掉。把两者一起打出来，是为了让
    「为什么本轮是 NOT-RUN」一眼可查（另一个候选新鲜 ≠ 我用于观测的那份新鲜）。
    """
    out = []
    for prof in ("release", "debug"):
        p = os.path.join(src_root(), "target", prof, "onto")
        if not os.path.isfile(p):
            out.append({"profile": prof, "path": p, "mtime": None,
                        "stale": None, "detail": "缺失（该 profile 未构建）"})
            continue
        stale, detail = binary_staleness(p)
        out.append({"profile": prof, "path": p,
                    "mtime": time.strftime("%Y-%m-%dT%H:%M:%S",
                                           time.localtime(os.path.getmtime(p))),
                    "stale": stale, "detail": detail})
    return out


def apply_stale_gate(results, stale, detail):
    """陈旧二进制 ⇒ 把每条用例的三态降为 NOT-RUN，并把降级前状态原样留在 verdict 里。

    为什么不直接判 FAIL：FAIL 的语义是「输出与规格不符」，而这里根本没观测到那份源码的行为。
    为什么不保持原判：旧产物可能把本该红的判绿（假绿），也可能把绿的判红（本次 AC-08）——
    两种都不能进账。守的是「证据必须来自对应源码」这条，不是把判据改松。"""
    if not stale:
        return results
    for r in results:
        r["original_verdict"] = r["verdict"]
        r["verdict"] = NOTRUN
        r["stale_binary"] = detail
        r["steps"].insert(0, {
            "id": "OBSERVE 观测对象归因",
            "spec": "04 §一 第 6 条（判据只认命令+退出码+输出）与 §十一 独立验收流程",
            "cmd": None, "exit": None, "status": NOTRUN,
            "items": [{"what": "binary_fresh", "ok": False,
                       "detail": "降级前=%s；%s" % (r["original_verdict"], detail)}],
        })
    return results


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


# ─────────── MCP 工具集合：从 03 §五 **反解**（brief #344 / 04 §一 第 6 条衍生）───────────
#
# 判据里不许再写「恰为五个」或「恰为十个」这种抄写值：规格里列出了哪些工具，就应该**解析**
# 规格得到。抄一份进判据，改了规格而忘了改判据时，红的是一条已经升级的契约（假红），
# 绿的是一条已经不存在的约束（假绿）—— 两边都在说谎。
#
# 解析三处，缺一即硬错（拿空表/残表当"全部允许"会把任何工具面都判成合规）：
#   ① 「**原有N工具**：`a`、`b`…」行 → 原有工具
#   ② 「**OWL 2 M工具**…」后紧跟的表格 → OWL 工具（首列工具名）
#   ③ 「MCP 工具总数 = 原有 N + OWL M = **T**」→ 用规格自己的算术校验 ①②（数目对不上就是
#      规格自相矛盾，必须坏掉而不是猜一个）
# 另：NG-01 的禁用推理工具也从「**不做**：`x` / `y`…」反解。
MCP_SECTION_HEAD = "## 五、MCP 工具"


def _mcp_section():
    try:
        text = open(SPEC_03, encoding="utf-8").read()
    except OSError as e:
        raise SystemExit("check: 读不到规格 %s: %s" % (SPEC_03, e))
    i = text.find(MCP_SECTION_HEAD)
    j = text.find("\n## ", i + len(MCP_SECTION_HEAD)) if i >= 0 else -1
    if i < 0 or j < 0:
        raise SystemExit("check: 03 找不到「%s」区段 —— 规格结构变了，拒绝用残表判工具面"
                         % MCP_SECTION_HEAD)
    return text[i:j]


def load_mcp_toolset():
    """返回 `(existing, owl, forbidden)` 三个有序列表，全部**解析自** 03 §五。"""
    sec = _mcp_section()
    m = re.search(r"\*\*原有[^*]*工具\*\*[:：]([^\n]*)", sec)
    if not m:
        raise SystemExit("check: 03 §五 解析不到「原有…工具」行")
    existing = re.findall(r"`([A-Za-z_][A-Za-z0-9_]*)`", m.group(1))

    k = sec.find("OWL 2")
    if k < 0:
        raise SystemExit("check: 03 §五 解析不到「OWL 2 …工具」段")
    end = sec.find("**同源要求**", k)
    block = sec[k:end if end > 0 else len(sec)]
    owl = re.findall(r"^\|\s*`([A-Za-z_][A-Za-z0-9_]*)`\s*\|", block, re.M)

    m = re.search(r"MCP 工具总数\s*=\s*原有\s*(\d+)\s*\+\s*OWL\s*(\d+)\s*=\s*\*\*(\d+)\*\*", sec)
    if not m:
        raise SystemExit("check: 03 §五 解析不到「MCP 工具总数 = 原有 N + OWL M = **T**」"
                         "（没有这个等式就无法校验表是否同步改过）")
    n_old, n_owl, n_total = (int(x) for x in m.groups())

    forbidden = []
    m = re.search(r"\*\*不做\*\*[:：]([^\n]*)", sec)
    if m:
        forbidden = re.findall(r"`([A-Za-z_][A-Za-z0-9_]*)`", m.group(1))

    # 规格自洽性（这三条不是判据，是解析器的断言：规格自己都算不平就别拿来判人）
    if len(existing) != n_old:
        raise SystemExit("check: 03 §五 原有工具解析到 %d 个，但规格等式说 %d 个：%s"
                         % (len(existing), n_old, existing))
    if len(owl) != n_owl:
        raise SystemExit("check: 03 §五 OWL 工具表解析到 %d 个，但规格等式说 %d 个：%s"
                         % (len(owl), n_owl, owl))
    union = list(existing) + [x for x in owl if x not in existing]
    if len(union) != n_total:
        raise SystemExit("check: 03 §五 工具集合解出 %d 个（%s），但规格等式说总数 %d 个"
                         % (len(union), union, n_total))
    return existing, owl, forbidden


def mcp_toolset_from_spec():
    existing, owl, _forbidden = load_mcp_toolset()
    return sorted(set(existing) | set(owl))


# ─────────── OWL 格式集合：从 03 §2.1 的 `owl import` / `owl export` 行**反解** ───────────
#
# 「双入口同源」不只是「诊断集合相同」：**能力面**（认哪些格式）也必须同源。
# AC-30 原先只比 `owl_check` 的诊断三元组，于是 MCP 只支持一种格式时它照样绿 ——
# 因为「MCP 少一个格式」在诊断集合里**看不出来**（不存在的格式根本没人调它）。
#
# 格式集合的唯一可机读声明是 03 §2.1 这两行的 `--format a/b/c`（04 §一 第 6 条：规格要解析
# 不要抄写）。抄一份进判据的代价是双向的：规格加格式而判据没跟上 ⇒ 假红（判据在挡一条
# 已经不存在的约束）；判据多一个实现没有的格式 ⇒ 假绿（规格承诺了，用户用不到）。
FORMAT_ROWS = ("owl import", "owl export")


def load_owl_format_spec():
    """返回 `(属性名, 格式列表)`，两者都**解析自** 03 §2.1（缺一即硬错）。

    `.owl`/`.ttl` 这类**扩展名**映射不参与本判据：格式集合是能力面，扩展名是路径识别，
    两者混在一起会把「按扩展名猜格式」的缺口洗成「格式不支持」。
    """
    try:
        text = open(SPEC_03, encoding="utf-8").read()
    except OSError as e:
        raise SystemExit("check: 读不到规格 %s: %s" % (SPEC_03, e))
    parsed = {}
    prop = None
    for name in FORMAT_ROWS:
        m = re.search(r"^\|\s*`%s`\s*\|([^\n]*)$" % re.escape(name), text, re.M)
        if not m:
            raise SystemExit("check: 03 §2.1 找不到 `%s` 行 —— 格式集合无从反解（不许猜）" % name)
        row = m.group(1)
        fm = re.search(r"`(--[a-z][a-z0-9-]*)\s+([^`]+)`", row)
        if not fm:
            raise SystemExit("check: 03 §2.1 `%s` 行没有 `--format a/b/c` 取值域：%s"
                             % (name, _short(row, 120)))
        this_prop = fm.group(1).lstrip("-")
        vals = [v.strip() for v in fm.group(2).split("/") if v.strip()]
        if not vals:
            raise SystemExit("check: 03 §2.1 `%s` 行的 %s 取值域解析为空" % (name, fm.group(1)))
        if prop is None:
            prop = this_prop
        elif this_prop != prop:
            raise SystemExit("check: 03 §2.1 `%s` 与 `%s` 的参数名不同（%s vs %s）—— 规格自相矛盾"
                             % (FORMAT_ROWS[0], name, prop, this_prop))
        parsed[name] = vals
    a, b = parsed[FORMAT_ROWS[0]], parsed[FORMAT_ROWS[1]]
    if sorted(set(a)) != sorted(set(b)):
        raise SystemExit("check: 03 §2.1 里 `owl import` 与 `owl export` 的格式集合不一致"
                         "（%s vs %s）—— 规格自相矛盾，拒绝拿它判人" % (a, b))
    return prop, sorted(set(a))


def load_owl_formats_from_spec():
    return load_owl_format_spec()[1]


def load_owl_format_tools():
    """03 §五 表里**参数含 `format`** 的 OWL 工具（反解，不写死 `owl_import`/`owl_export`）。

    能力面同源要问的是「哪些工具声明了格式取值域」，不是「我记得有两个工具」。
    """
    prop = load_owl_format_spec()[0]
    sec = _mcp_section()
    k = sec.find("OWL 2")
    if k < 0:
        raise SystemExit("check: 03 §五 解析不到「OWL 2 …工具」段 —— 无从找出带 %s 的工具" % prop)
    end = sec.find("**同源要求**", k)
    block = sec[k:end if end > 0 else len(sec)]
    tools = []
    for name, params in re.findall(r"^\|\s*`([A-Za-z_][A-Za-z0-9_]*)`\s*\|([^|]*)\|", block, re.M):
        if re.search(r"`%s`" % re.escape(prop), params):
            tools.append(name)
    if not tools:
        raise SystemExit("check: 03 §五 里没有任何 OWL 工具带 `%s` 参数 —— "
                         "「格式面同源」会变成空对空，拒绝继续" % prop)
    return sorted(tools)


# ────────────── 适配器入口（03 §1.1 全局参数 / 05 Q-22 裁决）──────────────
#
# AC-18 要的不是「适配器存在」，而是「第二条载入路径（stub 适配器）换掉存储实现之后，
# **模型语义不变**」—— 可观测形态是：同一条 `export --format jsonld` 的产物逐字节相同、
# 诊断集合（码/severity/subject）相同。
#
# 取值的唯一来源是**规格**：05 Q-22 的裁决行写着 `--adapter <file|stub>`，03 §1.1/§2.1
# 若同步了就也在那儿。判据里抄一份 `("file", "stub")` 的代价是双向的：规格加一个适配器而
# 判据没跟上 ⇒ 假红；判据多一个规格里没有的 ⇒ 假绿（答应了一条用户用不到的能力）。
ADAPTER_FLAG = "--adapter"
_ADAPTER_DECL_RE = re.compile(r"--adapter\s*<\s*([^>]+?)\s*>")

# 取值域的**来源表**默认值（用例可在 `probe_adapters["spec_sources"]` 里给一份，ac18.py 就给了）。
# 顺序 = 优先级；`authority` 的文档才是取值域来源，其余只做**对照展示**（detail 里的 `文档03=…`）。
DEFAULT_ADAPTER_SPEC_SOURCES = (
    {"doc": "05", "label": "文档05", "authority": True},
    {"doc": "03", "label": "文档03", "authority": False},
)


def _adapter_decls_in(path):
    """一篇规格里 `--adapter <a|b>` 声明的取值元组集合（markdown 的 `\\|` 转义照收）。"""
    text = open(path, encoding="utf-8").read()
    found = set()
    for m in _ADAPTER_DECL_RE.finditer(text):
        vals = tuple(sorted({v.strip() for v in re.split(r"\\?\|", m.group(1)) if v.strip()}))
        if vals:
            found.add(vals)
    return found


def load_adapter_spec(sources=None):
    """返回 `(flag, [取值…], {展示名: [取值…]})`，取值域**解析自**规格文档。

    `sources` 是用例声明的来源表（`probe_adapters["spec_sources"]`），缺省
    `DEFAULT_ADAPTER_SPEC_SOURCES`（05 主、03 对照）。每个来源的路径可被
    `ONTO_ACCEPTANCE_SPEC_<doc>` **受控覆盖**；没设就是仓库里那份。

    规则（缺一不可审）：
      · 单个文档里多处**互相矛盾**的声明 ⇒ 拒绝判人（同一份规格自己打架）；
      · **受控**文档（被 env 覆盖过的）构成权威面：它们之间必须一致，不一致 ⇒ 拒绝判人；
        取值域取其中**优先级最高**的那个 —— 受控规格就是这一跑的规格（brief #442）；
        其余文档只做对照，不同步时在 detail 里明示，不静默也不改红/绿；
      · 生产跑法（没有任何受控覆盖）行为不变：**所有**声明了的文档必须一致，不一致 ⇒ 拒绝判人；
      · 权威面一个声明都没有 ⇒ 回落到任意声明了的文档；全都没声明 ⇒ 硬错
        （不拿空集当「全部接受」，也不凭空发明取值）。
    """
    sources = list(sources or DEFAULT_ADAPTER_SPEC_SOURCES)
    per = []
    for s in sources:
        doc = str(s["doc"])
        label = str(s.get("label") or ("文档" + doc))
        env = s.get("env") or _SPEC_DOC_ENV.get(doc) or ("ONTO_ACCEPTANCE_SPEC_%s" % doc)
        override = os.environ.get(env) or ""
        path = override or _SPEC_DOC_DEFAULT.get(doc) or ""
        if not path:
            raise SystemExit("check: 规格来源 %s 无默认路径且未给 env（doc=%r）—— 来源表写错了"
                             % (label, doc))
        try:
            found = _adapter_decls_in(path)
        except OSError as e:
            if override:
                raise SystemExit("check: 读不到受控规格 %s（%s=%s）: %s" % (label, env, path, e))
            found = set()
        if len(found) > 1:
            raise SystemExit(
                "check: %s（%s）里 `--adapter` 有多处互相矛盾的声明（%s）—— 拒绝拿它判人"
                % (label, path, "; ".join(",".join(v) for v in sorted(found))))
        per.append({"label": label, "path": path, "override": bool(override),
                    "authority": bool(s.get("authority", True)),
                    "values": sorted(next(iter(found))) if found else []})

    declared = [p for p in per if p["values"]]
    if not declared:
        raise SystemExit(
            "check: 规格里都找不到 `--adapter <…>` 取值域（看过 %s）—— 适配器入口无从反解（不许猜）"
            % ", ".join("%s:%s" % (p["label"], p["path"]) for p in per))
    # 受控覆盖点优先：它们就是这一跑的规格，必须彼此一致；其余文档只做对照。
    controlled = [p for p in declared if p["override"]]
    authorities = controlled or declared
    if len({tuple(p["values"]) for p in authorities}) > 1:
        raise SystemExit(
            "check: 规格里 `--adapter` 的取值域声明不一致（%s）—— 规格自相矛盾，拒绝继续"
            % "; ".join("%s: %s" % (p["label"], p["values"]) for p in authorities))
    auth = [p for p in authorities if p["authority"]] or authorities
    domain = auth[0]
    declared_in = dict((p["label"], p["values"]) for p in per)
    return ADAPTER_FLAG, list(domain["values"]), declared_in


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
    r"invalid subcommand|no such command|不支持的命令|未知命令|未知子命令|未实现的命令|"
    # 二级动作（如 `onto owl diff`）：03 §2.2 把 `onto owl` 的动作用表定义，动作缺失与子命令缺失同类。
    # 必须 exit=2 + envelope 为空 + 点名动作（与子命令同一道门，不把「用法错误」洗成「没跑」）。
    r"未知[^\n：:]{0,16}动作|unknown [\w ]{0,16} action)",
    re.I,
)

# 参数级缺口（P1 起需要）：子命令在、某个**开关**还没接线时 CLI 的现症是
# `exit=2` + `未知参数 --view`（@packaging 在 #206 实测、@render 在 #199 复现）。
# 它和「子命令不存在」是同一类事实：**命令面没接完**，不是「输出与规格不符」。
# 判据因此只放开到「用法错误 + 报文点名了我们传的那个开关」，并且要求 envelope 为空：
# 输出能解析成信封却报 exit=2 仍判 FAIL（那是实现把用法错误当成了正常退出）。
UNIMPLEMENTED_OPT_PAT = re.compile(
    r"(unrecogni[sz]ed (argument|option|flag)|unknown (argument|option|flag)|"
    r"invalid (argument|option)|unsupported (argument|option|flag)|"
    r"未知参数|未知选项|不支持的参数)",
    re.I,
)


def _flags_of(argv):
    """取 argv 里**我们传进去的**长开关（`--x` / `--x=y`），用于和报文反查。"""
    out = set()
    for a in argv or []:
        if isinstance(a, str) and a.startswith("--"):
            out.add(a.split("=", 1)[0])
    return out


def looks_unsupported(rec, argv=None):
    """03 §2.3 退出码 2 = 用法错误。命令面缺失判 NOT-RUN，不判 FAIL。

    两种形态，都必须 `exit=2` 且 `envelope is None`：
      ① 子命令不存在（unknown/unrecognized subcommand）；
      ② 子命令在、但某个开关没接线 —— 报文必须**点名我们传过的那个开关**，
         否则不认（避免把任何「用法错误」都洗成「没跑」）。
    """
    if rec.exit != 2 or rec.envelope is not None:
        return False
    blob = (rec.stdout or "") + "\n" + (rec.stderr or "")
    if UNSUPPORTED_PAT.search(blob):
        return True
    if not UNIMPLEMENTED_OPT_PAT.search(blob):
        return False
    passed = _flags_of(argv)
    return any(f in blob for f in passed)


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
        self.wall_ms = None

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


def chk_diag_count_eq(ctx, step, rec, n):
    """干净样本必须**零**诊断（AC-30 的空集侧）：`>=0` 对空集是空对空，不算判据。"""
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    ds = rec.envelope.get("diagnostics")
    if not isinstance(ds, list):
        return False, "信封缺 diagnostics 数组（03 §3.1）"
    return len(ds) == int(n), "diagnostics 条数=%d（要求 ==%s）%s" % (
        len(ds), n, "" if len(ds) == int(n) else "：%s" % _short(ds, 200))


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


# ─── 04 §三 AC-19/20/21 的机读形状：message 里的**稳定 token** ───
#
# 口径（写在这里是为了让评审能直接反驳）：
#   · 只认稳定 token —— 标识符（`must_have_capacity`、`ST-001`）与数值字面量（`150`、`-5`、`0`）。
#     不解析措辞、不判语序、不判「大于/小于」这类自由文本（03 §3.2 裁决 15 的同一个理由）。
#   · 标识符按**边界**匹配：前后不得紧邻 [A-Za-z0-9_]。若用 `needle in message`，
#     「只报了约束名 `must_have_capacity`、没报字段名 `capacity`」会被判成绿 —— 那是空对空（假绿）。
#   · 数值按**数值**比较（Decimal）⇒ `150` 与 `150.0` 等价；粘在标识符里的数字
#     （`INV-001` 的 `001`、`must_have_2` 的 `2`）不算数值 token。
#   · subject 取结构化字段（03 §3.1），不从 message 里猜。
# 自陈边界：本断言**判不了**「上界/下界」的措辞方向（除非实现给出机读尾缀，像 CYCLE-001 那样）；
# 它判的是「该违规实体那条诊断里，它的实际值与**相关联的那个边界值**都在」——
# 方向由 fixture（一个超上界、一个低于下界）与 subject 的对应关系固定下来。

_ID_EDGE = "A-Za-z0-9_"
_NUM_RE = re.compile(r"-?\d+(?:\.\d+)?")


def _id_token_hit(text, tok):
    if not isinstance(text, str) or not tok:
        return False
    return re.search(r"(?<![%s])%s(?![%s])" % (_ID_EDGE, re.escape(str(tok)), _ID_EDGE), text) is not None


def _numbers_in(text):
    """忠实于「数值 token」的抽取：粘在标识符里的数字不算，其余按 Decimal 归并。"""
    out = set()
    if not isinstance(text, str):
        return out
    for m in _NUM_RE.finditer(text):
        s, e = m.start(), m.end()
        prev = text[s - 1] if s > 0 else " "
        nxt = text[e] if e < len(text) else " "
        if re.match(r"[%s]" % _ID_EDGE, prev) or re.match(r"[%s]" % _ID_EDGE, nxt):
            continue                      # INV-001 的 001
        if prev == "-" and s >= 2 and re.match(r"[%s]" % _ID_EDGE, text[s - 2]):
            continue                      # INV-001 的第二段（连字符 + 标识符之后）
        try:
            out.add(Decimal(m.group(0)))
        except InvalidOperation:
            continue
    return out


def _dec(tok):
    try:
        return Decimal(str(tok))
    except InvalidOperation:
        raise ValueError("token 不是可比较的数值：%r" % (tok,))


def chk_diag_message(ctx, step, rec, spec):
    """04 §三 AC-19/20/21：message 必须写出声明的稳定 token（04 原文只要求 message 内容，无结构化字段）。

    spec 键（缺哪一条就必须在用例 docstring 里说明为何不判）：
      code          诊断码（必填；缺则判红，不允许空判据）
      subject       限定 subject（字符串或列表）
      ids           每个标识符都必须出现在**同一条** message
      numbers       每个数值都必须出现在**同一条** message
      any_numbers   至少一个数值出现在**同一条** message
      union_ids / union_numbers   跨该码的**所有**诊断：每个 token 至少出现一次
    """
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    if not isinstance(spec, dict) or not spec.get("code"):
        return False, "判据缺 code（拒绝空判据当绿）"
    code = spec["code"]
    all_ds = [d for d in (rec.envelope.get("diagnostics") or [])
              if isinstance(d, dict) and d.get("code") == code]
    if not all_ds:
        return False, "诊断 %s 未出现，无法检查 message" % code
    ds = all_ds
    subj = spec.get("subject")
    if subj is not None:
        want = [subj] if isinstance(subj, str) else list(subj)
        ds = [d for d in all_ds if d.get("subject") in want]
        if not ds:
            return False, "%s 的 subject 未指向 %s（实际：%s）" % (
                code, want, [d.get("subject") for d in all_ds])
    msgs = [d.get("message") if isinstance(d.get("message"), str) else "" for d in ds]

    def missing(m):
        for tok in spec.get("ids") or []:
            if not _id_token_hit(m, tok):
                return "标识符 %r 不在 message 里" % tok
        nums = _numbers_in(m)
        for tok in spec.get("numbers") or []:
            if _dec(tok) not in nums:
                return "数值 %s 不在 message 里（message 里的数值：%s）" % (tok, sorted(nums))
        anyn = spec.get("any_numbers") or []
        if anyn:
            want_nums = set(_dec(t) for t in anyn)
            if not (nums & want_nums):
                return "message 里没有 %s 中任何一个数值（实际：%s）" % (list(anyn), sorted(nums))
        return None

    if spec.get("ids") or spec.get("numbers") or spec.get("any_numbers"):
        errs = []
        hit = False
        for m in msgs:
            e = missing(m)
            if e is None:
                hit = True
                break
            errs.append(e)
        if not hit:
            return False, "；".join(sorted(set(errs)))
    for tok in spec.get("union_ids") or []:
        if not any(_id_token_hit(m, tok) for m in msgs):
            return False, "标识符 %r 在 %s 的所有 message 里都没出现" % (tok, code)
    union_nums = set()
    for m in msgs:
        union_nums |= _numbers_in(m)
    for tok in spec.get("union_numbers") or []:
        if _dec(tok) not in union_nums:
            return False, "数值 %s 在 %s 的所有 message 里都没出现（实际：%s）" % (
                tok, code, sorted(union_nums))
    return True, "message token 齐（%s）: %s" % (
        code, json.dumps({k: v for k, v in spec.items() if k != "code"}, ensure_ascii=False))


def chk_error_codes_subset_of(ctx, step, rec, allowed):
    """04 AC-19/20/21：只约束 **error 级**诊断码集合。

    为什么只卡 error：03 §2.3 的退出码 1 由 error 决定；warning/info 不在三条 AC 的判据内，
    用「多一条 info」判人红是过严（也不许反过来因此判绿 —— `code_present` 另行要求目标码出现）。
    """
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    ds = [d for d in (rec.envelope.get("diagnostics") or []) if isinstance(d, dict)]
    errs = [d.get("code") for d in ds if d.get("severity") == "error"]
    extra = [c for c in errs if c not in allowed]
    if extra:
        return False, "出现未预期的 error 码 %s（允许集=%s）" % (extra, list(allowed))
    return True, "error 级码 ⊆ 允许集: %s" % errs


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
    if key == "changed":
        # AC-31 的「回滚才有意义」前提：事务中的编辑**必须**真的改了模型。
        # 没有这一步，「回滚后与事务前相同」会在一件事都没发生时也绿（空对空）。
        ok = now != base
        if ok:
            ctx.flags.add("change_observed")
        return ok, ("文件 sha256 %s（基线 %s…；本步要求**不同**——编辑必须真的落盘）"
                    % (now[:16] + "…", base[:16]))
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


# ══════════════════ P1 判据所需的机读形状（brief #213） ══════════════════
#
# 自陈边界：本段的每个 check 只读**结构化字段**（信封 data / diagnostics / 文件字节），
# 绝不解析 message 或人类可读文本。凡是 03 里还没有的字段，已在看板 note 请 @lead 写进 03；
# 用例文件的 SPEC 字段里写明出处与「待 03 补写」，谁都能顺着查。

# 04 §9.1：输出中不得出现当前时间、随机 UUID、进程 ID、绝对路径。
# 只列**可机检且不误伤**的形态：模型自身的业务日期不动（那可能是数据，不是不确定性），
# 禁止的是「带时刻的当前时间」「UUID 形状」「pid=NNN」「用户家目录/临时目录绝对路径」。
FORBIDDEN_OUTPUT = (
    ("iso_datetime", re.compile(r"\b\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}")),
    ("uuid", re.compile(r"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-"
                         r"[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b")),
    ("pid", re.compile(r"\b(pid|PID)\s*[=:]\s*\d+")),
    ("abs_home", re.compile(r"/(Users|home)/[^\s\"']+")),
    ("abs_tmp", re.compile(r"/(private/)?var/folders/")),
)


def _apply_pred(val, pred):
    """通用谓词（data 与 diagnostics 共用一套语法，不另造一套）。"""
    if pred == "str_nonempty":
        return (isinstance(val, str) and val.strip() != ""), "（应为非空字符串）"
    if pred == "int_pos":
        ok = _is_int(val) and val > 0
        return ok, "（应为 >0 整数）"
    if pred == "int_nonneg":
        return (_is_int(val) and val >= 0), "（应为 >=0 整数）"
    if pred == "bool_true":
        return (val is True), "（应为 true）"
    if pred == "bool_false":
        # AC-31 幂等：`add` 已存在 / `remove` 不存在时 `changed` 必须是 **false**（02 §19.8），
        # 而且要判 `is False`，不能判「falsy」——`null`/`0`/缺键都不是「明确地返回了 false」。
        return (val is False), "（应为 false；null/缺键不算）"
    if pred == "list_nonempty":
        return (isinstance(val, list) and len(val) > 0), "（应为非空数组）"
    if pred.startswith("int_eq:"):
        want = int(pred[len("int_eq:"):])
        return (_is_int(val) and val == want), "（应等于 %d）" % want
    if pred.startswith("int_le:"):
        want = int(pred[len("int_le:"):])
        return (_is_int(val) and val <= want), "（应 <= %d）" % want
    if pred.startswith("list_len:"):
        want = int(pred[len("list_len:"):])
        return (isinstance(val, list) and len(val) == want), "（应为长度 %d 的数组）" % want
    if pred.startswith("int_ge:"):
        want = int(pred[len("int_ge:"):])
        return (_is_int(val) and val >= want), "（应 >= %d）" % want
    if pred.startswith("jeq:"):
        # JSON 字面量相等（数值 1.1、数组 ["a"]、布尔都按 JSON 类型比，不靠字符串拼）
        try:
            want = json.loads(pred[4:])
        except ValueError:
            return False, "（断言本身不是合法 JSON：%r）" % pred[4:]
        return (val == want), "（期望 JSON %s）" % json.dumps(want, ensure_ascii=False)
    if pred.startswith("eq:"):
        want = pred[3:]
        return (val == want), "（期望 %r）" % want
    if pred.startswith("contains:"):
        needle = pred[len("contains:"):]
        return (isinstance(val, str) and needle in val), "（要求含 %r）" % needle
    if pred == "list_of_str":
        ok = isinstance(val, list) and all(isinstance(x, str) and x.strip() for x in val)
        return ok, "（应为非空字符串数组）"
    if pred == "list_sorted":
        ok = isinstance(val, list) and val == sorted(val)
        return ok, "（应为已排序数组）"
    return False, "（未知断言 %r）" % pred


def chk_data_field(ctx, step, rec, path, pred):
    """信封 data 段的结构断言（只认结构化字段，不解析自由文本）。"""
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    val = dig(rec.envelope.get("data") or {}, path)
    ok, why = _apply_pred(val, pred)
    return ok, "data.%s = %s%s" % (path, _short(val, 120), why)


def chk_no_error_diagnostics(ctx, step, rec):
    """04 AC-16：干净样本无 error（只约束 error；warning/info 不在判据内，03 §2.3）。"""
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    ds = rec.envelope.get("diagnostics")
    if not isinstance(ds, list):
        return False, "信封缺 diagnostics 数组（03 §3.1）"
    bad = [(d.get("code") if isinstance(d, dict) else d) for d in ds
           if isinstance(d, dict) and d.get("severity") == "error"]
    if bad:
        return False, "干净样本仍有 error 级诊断: %s" % bad
    lv = sorted(set(d.get("severity") for d in ds if isinstance(d, dict)))
    return True, "0 条 error（其余级别=%s，共 %d 条，03 §2.3 只约束 error）" % (lv or "[]", len(ds))


def chk_file_absent(ctx, step, rec, path_tpl):
    """AC-10「无静默覆盖」/ AC-13「被拒不写文件」：声明为不该产出时，文件必须不存在。"""
    p = ctx.expand(path_tpl)
    if os.path.exists(p):
        return False, "%s 竟然存在（本步判据要求不产出/不覆盖）" % p
    return True, "%s 未产出（符合）" % p


def chk_sha_equal(ctx, step, rec, a_tpl, b_tpl):
    """AC-09/AC-17：同一视图两次渲染的文件必须**逐字节**相同（不是大小相同）。"""
    a, b = ctx.expand(a_tpl), ctx.expand(b_tpl)
    for p in (a, b):
        if not os.path.isfile(p) or os.path.getsize(p) == 0:
            return False, "%s 不存在或为空" % p
    ha, hb = sha256_file(a), sha256_file(b)
    if ha != hb:
        return False, ("两次产物 SHA-256 不同: %s=%s… %s=%s…（大小 %d/%d）"
                       % (os.path.basename(a), ha[:16], os.path.basename(b), hb[:16],
                          os.path.getsize(a), os.path.getsize(b)))
    return True, "两次产物逐字节相同 sha256=%s…（%d B）" % (ha[:16], os.path.getsize(a))


def chk_xml_parses(ctx, step, rec, path_tpl):
    """04 §八 SVG 行：可被标准解析器读取。用 stdlib XML 解析器，不引第三方。"""
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在" % p
    try:
        tree = ET.parse(p)
    except Exception as e:
        return False, "%s 不是可解析 XML: %s: %s" % (p, type(e).__name__, e)
    root = tree.getroot()
    tag = root.tag.split("}")[-1]
    n = sum(1 for _ in root.iter())
    if tag != "svg":
        return False, "根元素是 <%s>，不是 <svg>" % tag
    if n < 2:
        return False, "<svg> 里只有根元素（空产物不算渲染）"
    return True, "XML 解析通过：根=<svg> 元素数=%d" % n


def chk_file_text_clean(ctx, step, rec, path_tpl, profile):
    """04 §9.1：产物里不得出现当前时间/UUID/PID/绝对路径（profile 名即口径，可查）。"""
    if profile != "deterministic-output":
        return False, "未知 profile %r（目前只有 deterministic-output）" % profile
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在" % p
    text = open(p, encoding="utf-8", errors="replace").read()
    hits = ["%s=%r" % (nm, m.group(0)) for nm, pat in FORBIDDEN_OUTPUT
            for m in [pat.search(text)] if m]
    if REPO in text:
        hits.append("含仓库绝对路径 %s" % REPO)
    return (not hits), ("无时间戳/UUID/PID/绝对路径" if not hits else "命中 %s" % _short(hits))


def chk_file_matches(ctx, step, rec, path_tpl, pattern, min_count):
    """按正则数命中次数（只用于**结构性**事实，如「每张表都用双引号定界」）。"""
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在" % p
    text = open(p, encoding="utf-8", errors="replace").read()
    n = len(re.findall(pattern, text))
    return n >= int(min_count), "%r 命中 %d 次（要求 >=%s）" % (pattern, n, min_count)


# ── AC-06 路径查询：每行三类标识 / 关系可回溯 / 按 ID 排序 ──

def _rows_of(rec):
    if rec.envelope is None:
        return None, "无法判定：%s" % rec.parse_note
    rows = dig(rec.envelope.get("data") or {}, "rows")
    if not isinstance(rows, list):
        return None, "data.rows 不是数组（03 §5.4 的行形状）"
    return rows, None


def chk_rows_segments(ctx, step, rec, *segs):
    """04 AC-06 第 1 句：每行包含三类实体标识（段名 → 稳定标识）。拒绝空对空。"""
    rows, err = _rows_of(rec)
    if rows is None:
        return False, err
    if not rows:
        return False, "data.rows 为空：这条路径一行都没查到（空对空不算证据）"
    bad = []
    for i, r in enumerate(rows):
        if not isinstance(r, dict):
            bad.append("第%d行不是对象" % i)
            continue
        miss = [s for s in segs if not (isinstance(r.get(s), str) and r[s].strip())]
        if miss:
            bad.append("第%d行缺/空段 %s" % (i, miss))
    if bad:
        return False, "%d/%d 行不合格: %s" % (len(bad), len(rows), _short(bad))
    return True, "%d 行，每行都含 %s；首行=%s" % (len(rows), list(segs), _short(rows[0], 200))


def chk_rows_relations(ctx, step, rec, n_hop):
    """04 AC-06 第 2 句「关系可回溯」的机读形态：每行的 `relations` 是 n 段路径的 n-1 跳关系标识。

    出处待 03 §5.4 补写（看板 note 已请 @lead 裁）；字段名就是 @query 已公开的形状。
    """
    rows, err = _rows_of(rec)
    if rows is None:
        return False, err
    if not rows:
        return False, "data.rows 为空"
    n_hop = int(n_hop)
    bad = []
    for i, r in enumerate(rows):
        rel = r.get("relations") if isinstance(r, dict) else None
        if not isinstance(rel, list):
            bad.append("第%d行缺 relations 数组" % i)
        elif len(rel) != n_hop:
            bad.append("第%d行 relations 长度 %d ≠ %d" % (i, len(rel), n_hop))
        elif not all(isinstance(x, str) and x.strip() for x in rel):
            bad.append("第%d行 relations 有空项" % i)
    if bad:
        return False, "%d/%d 行不可回溯: %s" % (len(bad), len(rows), _short(bad))
    return True, "%d 行的 relations 均为 %d 跳关系标识；首行=%s" % (
        len(rows), n_hop, _short(rows[0].get("relations"), 160))


def chk_rows_sorted(ctx, step, rec, *segs):
    """04 AC-06 第 3 句「结果按 ID 排序」：按段序取值组成键，行序必须等于排序后的行序。"""
    rows, err = _rows_of(rec)
    if rows is None:
        return False, err
    if not rows:
        return False, "data.rows 为空"
    try:
        keys = [tuple(r.get(s) for s in segs) for r in rows]
    except Exception as e:
        return False, "取排序键失败: %s: %s" % (type(e).__name__, e)
    if any(not isinstance(k, tuple) or any(not isinstance(x, str) for x in k) for k in keys):
        return False, "排序键里有非字符串（行形状不符 03 §5.4）"
    if keys != sorted(keys):
        wrong = [(i, keys[i]) for i in range(1, len(keys)) if keys[i] < keys[i - 1]][:3]
        return False, "行序不是按 ID 升序；首个逆序位=%s" % _short(wrong)
    return True, "%d 行按 %s 升序（首 %s … 末 %s）" % (
        len(rows), list(segs), _short(keys[0], 80), _short(keys[-1], 80))


def chk_list_objects_have_fields(ctx, step, rec, path, fields_csv):
    """`data.<path>` 必须是数组，且每个元素都带指定字段（值必须非空字符串）。

    用于 AC-10：`changes[*].{kind,id}` 与 `conflicts[*].{path,base,ours,theirs}` ——
    只认字段，不解析 message。字段名待 03 补写（看板 note 已请 @lead 裁）。
    """
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    arr = dig(rec.envelope.get("data") or {}, path)
    if not isinstance(arr, list):
        return False, "data.%s 不是数组" % path
    if not arr:
        return False, "data.%s 为空：本步要判的三方/增删改一条都没给（拒绝空对空）" % path
    want = [x.strip() for x in fields_csv.split(",") if x.strip()]
    bad = []
    for i, el in enumerate(arr):
        if not isinstance(el, dict):
            bad.append("第%d项不是对象" % i)
            continue
        miss = [k for k in want if not (isinstance(el.get(k), str) and el[k].strip())]
        if miss:
            bad.append("第%d项缺/空 %s" % (i, miss))
    if bad:
        return False, "%d/%d 项不合格: %s" % (len(bad), len(arr), _short(bad))
    return True, "%d 项均带 %s；首项=%s" % (len(arr), want, _short(arr[0], 200))


def chk_list_objects_field_in(ctx, step, rec, path, field, allowed_csv):
    """`data.<path>[*].<field>` 的取值必须落在给定的封闭集里（如 kind ∈ added/removed/modified）。"""
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    arr = dig(rec.envelope.get("data") or {}, path)
    if not isinstance(arr, list) or not arr:
        return False, "data.%s 不是非空数组" % path
    allowed = set(x.strip() for x in allowed_csv.split(",") if x.strip())
    got = sorted(set(el.get(field) for el in arr if isinstance(el, dict)))
    bad = [v for v in got if v not in allowed]
    if bad:
        return False, "%s 出现封闭集之外的取值 %s（允许 %s；实际 %s）" % (field, bad, sorted(allowed), got)
    return True, "%s 取值均在 %s 内（实际 %s）" % (field, sorted(allowed), got)


# ── AC-17 渲染不得比模型本身少 ──

def chk_render_covers(ctx, step, rec, cap, kind):
    """04 AC-17「节点/边数量符合预期」的可推导形式：渲染产物不得比 `eval --json` 报的图更小。

    为何不写死具体数字：03 没有规定投影语义（哪些节点进哪个视图），把实现里的 14/13 抄进判据
    就是「从实现写判据」。这里用 spec 可推导的下界：节点数不得少于 `eval --json` 报的实体数、
    边数不得少于关系实例数 —— 丢节点/丢边必红，投影多给一点不算错。实际数值照样写进证据。
    """
    c = ctx.captures.get(cap)
    if not isinstance(c, dict):
        return False, "未捕获 %s（应是 eval --json 的 data.counts）" % cap
    stats = dig(rec.envelope or {}, "data.stats")
    if not isinstance(stats, dict):
        return False, "信封缺 data.stats{nodes,edges,layers}（AC-17 要求可核节点/边数量）"
    key = {"entities": "nodes", "relations": "edges"}.get(kind)
    if key is None:
        return False, "未知 kind %r（只有 entities / relations）" % kind
    want, got = c.get(kind), stats.get(key)
    if not _is_int(want) or not _is_int(got):
        return False, "%s=%r / stats.%s=%r 不是整数" % (kind, want, key, got)
    ok = got >= want
    return ok, "stats.%s=%d ≥ 模型 %s=%d；stats=%s" % (key, got, kind, want, _short(stats, 120))


# ── AC-08 SQL 转义：目标数据库解析 + 注入不执行 ──

def chk_sql_ddl_safe(ctx, step, rec, path_tpl, expected_idents, forbidden_csv):
    """04 §一 第 6 条 + §八 SQL DDL 行 + §十 SQL 注入行：**用目标数据库当裁判**。

    硬规则（04 §一 第 6 条）：**判据不得用正则解析结构化产物**。DDL 是结构化产物，
    用正则去啃被引号包住的标识符，会在引号内的空格处截断，把「正确转义」判成「未定界」
    （AC-08/S4 就是这么误判的：`CREATE TABLE "injld:Evil""; CREATE TABLE pwned(x); --"`
    内层引号已按 SQL 规范双写成 `""`，正则只切出 `"injld:Evil"";`）。

    做法：把整份 DDL 交给 python stdlib 的 sqlite3（无第三方依赖，引擎版本写进证据）
    在内存库执行，然后只问 `sqlite_master` —— 四条判据，一条都不少：
      ① 解析建表成功（rc=0）：否则「转义正确」只是文本观感；
      ② 表数量 == 预期条数（`expected_idents` 的长度）：多了 = 有语句被注入执行，
         少了 = 语句被吞；
      ③ 注入目标表（forbidden_csv，用例把 payload 的**后果**写死）计数必须为 0：
         用 SQL 精确取 `sqlite_master` 再按名**整串**比对，不用字符串包含匹配
         （合法表名本身就含 `CREATE TABLE pwned(x)`，包含匹配会假红）；
      ④ 每个预期标识符都作为**单个**标识符存在于 `sqlite_master.name`（逐条 `==` 整串）：
         这是「标识符被引用与转义」的机器证据——带 `"` `;` `\\` `--` 的名字能被完整存回，
         只能是内部引号被双写的正确转义，且它没有被拆成两个标识符（被拆就必然多表 ⇒ ②红）。
    另加一条防空判的自证：预期标识符里至少要有一个**不是**裸标识符（含 `:` `"` `;` `\\` `-` 等），
    否则这条判据对「引号/转义」是空对空。
    """
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p) or os.path.getsize(p) == 0:
        return False, "%s 不存在或为空（导出没产物就无从判转义）" % p
    if isinstance(expected_idents, str):
        expected = [expected_idents]
    else:
        expected = [str(x) for x in (expected_idents or [])]
    if not expected:
        return False, "用例没声明预期标识符（拒绝空判：表数量与整串名都比不了）"
    safe_chars = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_")
    if all(set(n) <= safe_chars for n in expected):
        return False, ("预期标识符全是裸标识符 %s —— 对「引号/转义」是空对空"
                       "（AC-08 要求类型名含引号/分号/反斜杠/SQL 关键字）" % _short(expected, 200))
    text = open(p, encoding="utf-8", errors="replace").read()
    con = sqlite3.connect(":memory:")
    try:
        con.executescript(text)
    except sqlite3.Error as e:
        con.close()
        return False, ("① 目标数据库解析失败（sqlite3 %s）: %s ⇒ 转义没有把 DDL 弄坏这件事不成立"
                       % (sqlite3.sqlite_version, e))
    try:
        tabs = [r[0] for r in con.execute(
            "select name from sqlite_master where type='table' and name not like 'sqlite_%' "
            "order by name")]
        forbidden = [x.strip() for x in (forbidden_csv or "").split(",") if x.strip()]
        hit = []
        if forbidden:
            # ③ 用 SQL 精确查询（不是 grep 文本）：名字整串大小写无关比对
            q = ("select name from sqlite_master where type='table' and lower(name) in (%s) "
                 "order by name" % ",".join("?" * len(forbidden)))
            hit = [r[0] for r in con.execute(q, [f.lower() for f in forbidden])]
    finally:
        con.close()
    # ④ 逐条整串精确匹配（不是包含匹配）：每个预期名必须**恰好**是一张表的名字
    missing = [n for n in expected if n not in tabs]
    extra = [t for t in tabs if t not in expected]
    items = [
        ("① 建表", True, "sqlite3 %s 执行整份 DDL 成功" % sqlite3.sqlite_version),
        ("② 表数量", len(tabs) == len(expected),
         "建出 %d 张 / 预期 %d 张%s" % (len(tabs), len(expected),
                                    "（多出 %s）" % _short(extra, 120) if extra else "")),
        ("③ 注入", not hit,
         "注入目标 %s 命中 %s 张%s" % (forbidden, len(hit),
                                 "（注入被执行：%s）" % _short(hit, 120) if hit else "")),
        ("④ 整串标识符", not missing,
         "%d/%d 个预期名作为单个标识符存在%s" % (
             len(expected) - len(missing), len(expected),
             "（缺 %s）" % _short(missing, 200) if missing else "")),
    ]
    ok = all(i[1] for i in items)
    return ok, "%s | 建出的表=%s" % (
        "；".join("%s %s %s" % (lab, "ok" if good else "红", det) for lab, good, det in items),
        _short(tabs, 300))


# ── AC-14 基准记录：与 N-01 初定目标比较；超限必须被**声明** ──
#
# 两处规格要同时满足（brief #261 的矛盾就在这里）：
#   · 04 §十二：可用 = AC 全过；
#   · 04 §9.2：超限**不是自动失败**，但必须在验收报告里说明原因、影响和后续处理。
# 唯一自洽解：**超限必须被声明才算过，过的时候必须显式告警**（不许静默绿）。
#
#   · 未超限                 ⇒ PASS
#   · 超限 + BENCH.md 已声明  ⇒ PASS **并打印醒目 WARN**（实测/目标/倍数）
#   · 超限 + 未声明           ⇒ FAIL（不许靠沉默过关）
#   · 非 release 构建         ⇒ 只记录、不比对（01 N-01 是参考机器 + release 上的目标）
#
# 「已声明」的机检口径 = BENCH.md（04 §9.2 要求的验收报告）里**对应组那一行**必须同时有：
#   ① 超限标记：「超限」或「未达成」
#   ② 原因/归因：该行本身，或该行指向的 §小节
#   ③ 影响、后续处理：同上范围（04 §9.2 明写三项）
# 行找不到 / 不唯一 / 标记不全 ⇒ FAIL —— 「没查到」绝不等于「合规」。

BENCH_MD_DEFAULT = os.path.join(REPO, "BENCH.md")
BENCH_OVER_MARKERS = ("超限", "未达成")
BENCH_REASON_MARKERS = ("原因", "归因", "主因", "理由", "由于", "因为")
BENCH_IMPACT_MARKERS = ("影响",)
BENCH_FOLLOWUP_MARKERS = ("后续",)
_CN_NUM = "一二三四五六七八九十"


def bench_md_path():
    """自测的唯一覆盖点：让 selftest 喂一份**受控的** BENCH.md（不改仓库里那份）。"""
    return os.environ.get("ONTO_BENCH_MD") or BENCH_MD_DEFAULT


def _md_sections(text):
    """按二级标题切片：{'二': '…正文…'}。只认 ``## <中文序号>、…`` 这一种形态。"""
    secs, cur, buf = {}, None, []
    for line in text.splitlines():
        m = re.match(r"^##\s+([%s]+)、" % _CN_NUM, line)
        if m:
            if cur is not None:
                secs[cur] = "\n".join(buf)
            cur, buf = m.group(1), [line]
        elif cur is not None:
            buf.append(line)
    if cur is not None:
        secs[cur] = "\n".join(buf)
    return secs


def _bench_md_row(text, group):
    """§二 六组表里按组号取行：'| 3 |' 与 '| 3′ |' 不是同一行（按整格相等判，不用包含匹配）。"""
    body = _md_sections(text).get("二")
    if body is None:
        return None, "BENCH.md 缺 §二 六组场景"
    hits = []
    for line in body.splitlines():
        if not line.lstrip().startswith("|"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if cells and cells[0] == str(group):
            hits.append((line, cells))
    if not hits:
        return None, "BENCH.md §二 找不到第 %s 组那一行" % group
    if len(hits) > 1:
        return None, "BENCH.md §二 第 %s 组出现 %d 行（声明位置不唯一）" % (group, len(hits))
    return hits[0], None


def bench_md_declaration(group, label):
    """机检「超限已被声明」。返回 (ok, detail)；detail **不含计时数字**（报告确定性）。"""
    path = bench_md_path()
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read()
    except OSError as e:
        return False, "BENCH.md 不可读（%s: %s）⇒ 超限无法机检" % (path, e.strerror or e)
    row, why_not = _bench_md_row(text, group)
    if row is None:
        return False, why_not + " ⇒ 超限没有声明位置"
    line, _cells = row
    secs = _md_sections(text)
    # 该行可以只说「原因见 §五」——把指向的小节一起纳入检索范围（不扩大严格度，指的就是报告本身）
    scope = [line]
    refs = re.findall(r"§\s*([%s]+)" % _CN_NUM, line)
    for r in refs:
        if r in secs:
            scope.append(secs[r])
    blob = "\n".join(scope)
    missing = []
    if not any(m in line for m in BENCH_OVER_MARKERS):
        missing.append("超限标记（超限/未达成）")
    if not any(m in blob for m in BENCH_REASON_MARKERS):
        missing.append("原因/归因")
    if not any(m in blob for m in BENCH_IMPACT_MARKERS):
        missing.append("影响")
    if not any(m in blob for m in BENCH_FOLLOWUP_MARKERS):
        missing.append("后续处理")
    where = "BENCH.md §二 第 %s 组%s" % (group, "" if not refs else "（含 §%s）" % "/§".join(refs))
    if missing:
        return False, "%s 声明不全，缺 %s" % (where, "、".join(missing))
    return True, where


def bench_over_warn(label, ms, target, where):
    """超限被声明 ⇒ 判 PASS，但**必须**有一行醒目告警（实测/目标/倍数），不许静默绿。"""
    return ("WARN ⚠ 超限但已按 04 §9.2 声明，判 PASS（目标未改）: %s 实测 %.1f ms / 目标 %.0f ms = %.2f×"
            " —— 声明位置 %s" % (label, ms, target, ms / target, where))


def chk_bench_under(ctx, step, rec, label, target_ms):
    """04 §9.2 + 01 N-01 + 04 §十二：超限不自动失败，但**必须被声明**，且过的时候必须告警。"""
    b = ctx.bench.get(label)
    if not isinstance(b, dict) or b.get("wall_ms") is None:
        return False, "没有 %r 的计时记录（上一步真跑过才有数）" % label
    ms = b["wall_ms"]
    target = float(target_ms)
    # 毫秒数只写进 org/verdicts/<AC>.bench.json（以及超限时那一行 WARN）：verdict 必须两次运行
    # 逐字节相同（R4），而计时天然逐次不同，所以判据文本与数字分家。
    where = "%s 对 N-01 目标 %.0f ms（数字见 %s.bench.json）" % (label, target, ctx.case_mod.AC)
    if b.get("exit") not in (0,):
        return False, "%s（该步 exit=%s，不是有效样本）" % (where, b.get("exit"))
    if ms <= target:
        return True, where + "（未超限）"
    # N-01 是「参考机器 + release 构建」上的目标（01 N-01）。debug 构建的数字不是同一把尺子，
    # 只记录不比对（**写在证据里**，不是静默跳过）。
    if "/release/" not in (ctx.binary or ""):
        return True, where + "（非 release 构建：仅记录，不参与 N-01 比对；复跑用 target/release/onto）"
    group = (getattr(ctx.case_mod, "BENCH_MD_GROUPS", {}) or {}).get(label)
    if group is None:
        return False, where + "（超限但用例没写这一步对应 BENCH.md 哪一组 ⇒ 声明无法机检）"
    ok, detail = bench_md_declaration(group, label)
    if not ok:
        return False, where + "（超限且未按 04 §9.2 声明 ⇒ FAIL: %s）" % detail
    ctx.warnings.append(bench_over_warn(label, ms, target, detail))
    return True, where + "（超限已声明，判 PASS 并告警；%s）" % detail


# ── AC-12 MCP：stdio 会话的机读汇总 ──
#
# MCP 是长连接的 stdio 协议，没有「一条命令一个退出码」的形态，所以这里起一个会话、
# 把**结构化结果**汇总成一个合成信封（与 03 §3.1 同形），再交给同一套断言。
# 合成信封不是被测实现的输出，是本检查器的观测记录 —— 报告里会标出来。

# ── 诊断三元组（AC-30 的比对面）──
#
# 04 AC-30 的相等单位是**码/severity/subject 三元组的有序集合**，不是 message、不是条数。
# 比 message 会把「两套话术」也算红；比条数会让「换了三条」也算绿。
# subject 为 None 归一成空串（两端一致才能对上；「两端都丢 subject」另由 diag_subjects_nonempty 拦）。

def _mcp_body(res):
    """MCP 的直答体：优先 `structuredContent`（= 03 §3.1 信封），否则结果本身。"""
    if not isinstance(res, dict):
        return {}
    sc = res.get("structuredContent")
    if isinstance(sc, dict):
        return sc
    return res


def _triple(d):
    if not isinstance(d, dict):
        return None
    subj = d.get("subject")
    return [str(d.get("code") or ""), str(d.get("severity") or ""),
            "" if subj is None else str(subj)]


def _diag_triples(body):
    """`None` = 没有按 03 §3.1 给出 diagnostics 数组（观测不到 ≠ 0 条）。"""
    ds = body.get("diagnostics") if isinstance(body, dict) else None
    if not isinstance(ds, list):
        return None
    return [t for t in (_triple(d) for d in ds) if t]


def _sorted_triples(xs):
    return sorted(xs)   # 有序集合 = 排序后的列表（多重集也严：重复条数不同也红）


def _schema_enums(schema_items):
    """工具面的**机读参数面**：`inputSchema.properties.<prop>.enum` 的取值域。

    为什么要单独抽出来：格式面（能力面）在 CLI 侧只能靠逐格式跑退出码取证，在 MCP 侧
    只能靠 schema 里的枚举取证。不解析 schema 就等于**只测了诊断集合** —— 那正是
    「MCP 只支持一种格式而 AC-30 绿着」的原因。

    返回 `{tool: {prop: [取值…]}}`；工具名与属性名都排序，保证 R4 同输入同输出。
    `enum` 里非字符串项丢弃（它们不可能是可选的格式名，但也不该让判据崩）。
    """
    out = {}
    for t in schema_items or []:
        if not isinstance(t, dict) or not isinstance(t.get("name"), str):
            continue
        props = ((t.get("inputSchema") or {}).get("properties") or {})
        if not isinstance(props, dict):
            continue
        got = {}
        for pname in sorted(props):
            pv = props[pname]
            if isinstance(pv, dict) and isinstance(pv.get("enum"), list):
                got[pname] = [v for v in pv["enum"] if isinstance(v, str)]
        if got:
            out[t["name"]] = got
    return dict(sorted(out.items()))


def mcp_session(ctx, step):
    if not ctx.cmd_available("mcp"):
        # 子命令都没接：先在**起进程之前**判 NOT-RUN（起进程只会得到 BrokenPipe 噪声）。
        raise NotRun("命令面不支持：mcp（03 §2.1 未见入口）")
    root_rel = step.get("mcp_root") or ctx.root_rel
    argv = [ctx.binary, "--root", root_rel, "mcp"]
    proc = subprocess.Popen(argv, cwd=REPO, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, text=True, bufsize=1)
    calls, errors, notes = [], [], []
    fmt_calls = []
    model_id = None
    rid = 0
    deadline = time.time() + CMD_TIMEOUT

    def send(obj):
        proc.stdin.write(json.dumps(obj, ensure_ascii=False) + "\n")
        proc.stdin.flush()

    def recv():
        while time.time() < deadline:
            try:
                line = proc.stdout.readline()
            except (ValueError, OSError):
                return None
            if not line:
                return None
            line = line.strip()
            if not line:
                continue
            try:
                return json.loads(line)
            except ValueError:
                notes.append("非 JSON 行: %r" % line[:80])   # 脏输出不崩，只记
        return None

    def request(payload, tag):
        nonlocal rid
        rid += 1
        body = {"jsonrpc": "2.0", "id": rid}
        body.update(payload)
        try:
            send(body)
        except (BrokenPipeError, OSError):
            return None
        return recv()

    def _died_no_support():
        """子进程在我发请求之前就死了：如果它的 stderr 是用法错误，那是命令面缺口（NOT-RUN）。
        否则就是真异常（交给调用方的 FAIL 路径）。"""
        try:
            err = proc.stderr.read() or ""
        except Exception:
            err = ""
        blob = err + "\n" + " ".join(notes)
        if UNSUPPORTED_PAT.search(blob) or UNIMPLEMENTED_OPT_PAT.search(blob):
            return True
        return False

    schema_items, tool_names, alive_after_errors = [], [], False
    try:
        init = request({"method": "initialize",
                        "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                                   "clientInfo": {"name": "onto-acceptance", "version": "1"}}},
                       "init")
        if init is None:
            if _died_no_support():
                raise NotRun("命令面不支持：mcp（子进程以用法错误退出）")
            raise NotRun("MCP 会话没有回应 initialize（子进程无声退出）")
        try:
            send({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}})
        except (BrokenPipeError, OSError):
            pass
        resp = request({"method": "tools/list", "params": {}}, "list")
        tools = ((resp or {}).get("result") or {}).get("tools")
        if not isinstance(tools, list):
            # 命令面在、但协议不对答 ⇒ 这是**真异常**（FAIL），不是「没跑」。
            # 只有子进程以用法错误退出才算命令面缺口（_died_no_support）。
            if _died_no_support():
                raise NotRun("命令面不支持：mcp（子进程以用法错误退出）")
            notes.append("tools/list 未返回 tools 数组: %s" % _short(resp, 200))
            errors.append({"code": (dig(resp or {}, "error.data.code")
                                     or "ONTO-MCP-NOPROTOCOL"),
                           "tool": "tools/list", "message": _short(resp, 160)})
            tools = []
        tool_names = sorted(t.get("name") for t in tools if isinstance(t, dict))
        schema_items = tools
        by_name = dict((t.get("name"), t) for t in tools if isinstance(t, dict))
        # 工具面没接完 ⇒ NOT-RUN（与 CLI「未知命令」同一分类：缺入口不是输出不符）。
        # 只对步骤显式要求的工具判；要求本身来自规格表（03 §5 / 02 §19.7）。
        want_tools = [t for t in (step["mcp"].get("require_tools") or [])]
        missing_tools = [t for t in want_tools if t not in tool_names]
        if missing_tools:
            raise NotRun("MCP 工具面没接完：缺 %s（现有 %s）" % (missing_tools, tool_names or "[]"))
        for want in step["mcp"].get("calls", []):
            tool = want["tool"]
            # 参数里的 {rel}/{work}/{cap} 与 CLI argv 同一套展开（不展开就只能写死绝对路径）
            args = dict((k, ctx.expand(v) if isinstance(v, str) else v)
                        for k, v in (want.get("args") or {}).items())
            for k, v in list(args.items()):
                if v == "$model_id" and model_id:
                    args[k] = model_id
            resp = request({"method": "tools/call",
                            "params": {"name": tool, "arguments": args}}, tool)
            res = (resp or {}).get("result")
            err = (resp or {}).get("error")
            body = _mcp_body(res)
            c = {"tool": tool, "has_result": isinstance(res, dict), "ok": False,
                 # 观测记录：该次调用真正回的信封体（03 §3.1）里的诊断三元组与字段集，
                 # 供 AC-30 与 CLI 侧逐条比对。这是本检查器的观测记录，不是被测实现的新输出。
                 "body_keys": sorted(body.keys()) if isinstance(body, dict) else None,
                 "diag_triples": _diag_triples(body)}
            if isinstance(res, dict):
                c["ok"] = True
                c["has_ok"] = "ok" in res or isinstance(res.get("structuredContent"), dict)
                c["has_diagnostics"] = ("diagnostics" in res) or (
                    isinstance(res.get("structuredContent"), dict)
                    and "diagnostics" in res["structuredContent"])
                mid = res.get("model_id") or (res.get("structuredContent") or {}).get("model_id")
                if isinstance(mid, str) and mid:
                    model_id = mid
                task = res.get("isError")
                if task is True:
                    c["ok"] = False
            if isinstance(err, dict):
                ecode = ((err.get("data") or {}).get("code")) or err.get("code")
                errors.append({"code": ecode or "ONTO-MCP-NOCODE", "tool": tool,
                               "message": _short(err.get("message"), 120)})
                c["ok"] = False
            calls.append(c)
        # 逐格式能力探针（AC-30 格式面）：schema 里的 `enum` 是**声明**，调一次才是**凭据**。
        # 只读枚举，一个「声明四种、实现一种」的实现照样绿着 —— 那正是缺陷 #27 的形态。
        fc = step["mcp"].get("format_calls")
        if fc:
            fprop, fdoc = load_owl_format_spec()
            want = fdoc if (fc.get("formats") or "@spec").strip() == "@spec" else [
                s.strip() for s in str(fc["formats"]).split(",") if s.strip()]
            for f in list(want) + [str(x) for x in (fc.get("extra") or [])]:
                fargs = {}
                for key, val in (fc.get("args") or {}).items():
                    fargs[key] = (ctx.expand(str(val).replace("{f}", f))
                                  if isinstance(val, str) else val)
                fargs[fprop] = f
                resp = request({"method": "tools/call",
                                "params": {"name": fc["tool"], "arguments": fargs}}, fc["tool"])
                res, err = (resp or {}).get("result"), (resp or {}).get("error")
                body = _mcp_body(res)
                texts = [str((err or {}).get("message") or "")]
                if isinstance(body, dict):
                    for dg in (body.get("diagnostics") or []):
                        if isinstance(dg, dict):
                            texts.append(str(dg.get("message") or ""))
                            texts.append(str(dg.get("hint") or ""))
                # `ok` = 「这次调用真的成功了」：JSON-RPC 没有错、且信封没有 `ok: false`
                # 或 error 级诊断。只看 `isError` 会把「信封里报错但协议正常」当成成功。
                body_ok = not (isinstance(body, dict) and body.get("ok") is False)
                fmt_calls.append({
                    "format": f, "documented": f in fdoc,
                    "ok": (isinstance(res, dict) and res.get("isError") is not True
                           and body_ok),
                    "error_code": (((err or {}).get("data") or {}).get("code")
                                    or (err or {}).get("code")),
                    "diag_codes": diag_codes(body) if isinstance(body, dict) else [],
                    "note": _short(" ".join(t for t in texts if t), 300)})
        # 非法输入之后连接必须还活着（03 §5.6：不抛裸异常）
        resp = request({"method": "tools/list", "params": {}}, "alive")
        alive_after_errors = isinstance(((resp or {}).get("result") or {}).get("tools"), list)
    finally:
        try:
            proc.stdin.close()
        except Exception:
            pass
        try:
            proc.wait(timeout=10)
        except Exception:
            proc.kill()
    sbytes = len(json.dumps(schema_items, ensure_ascii=False).encode("utf-8")) if schema_items else 0
    env = {"ok": not errors,
           "data": {"tool_names": tool_names, "tool_count": len(tool_names),
                    "schema_bytes": sbytes,
                    # 机读参数面（`inputSchema.properties.*.enum`）：AC-30 的**格式面**
                    # 只能从这里取证 —— `OWL_FORMATS` 是 Rust 常量，MCP 没有「列出支持格式」
                    # 的接口，它认哪些格式只写在 schema 里。
                    "schema_enums": _schema_enums(schema_items),
                    # token 估算口径（03 §5.6 待补写）：ceil(字节/3)。
                    # 对中文（3 字节/字≈1 token）是等值，对英文是**上界** ⇒ 偏严不偏松。
                    "schema_tokens": (sbytes + 2) // 3,
                    "calls": calls, "call_count": len(calls),
                    "calls_ok": sum(1 for c in calls if c["ok"]),
                    "calls_with_envelope": sum(1 for c in calls
                                               if c.get("has_ok") and c.get("has_diagnostics")),
                    "alive_after_errors": alive_after_errors,
                    "format_calls": fmt_calls, "notes": notes},
           "diagnostics": errors,
           "meta": {"tool": "onto", "harness": "acceptance-mcp-probe"}}
    return Rec(["mcp"], REPO, 0, json.dumps(env, ensure_ascii=False), "")


def chk_mcp_tools(ctx, step, rec, names_csv):
    """工具面**集合相等**。`names_csv == "@spec"` ⇒ 期望集从 03 §五 反解（brief #344）。

    判「恰好相等」而不是「包含」：多一个就是 MCP 自创了规格没有的能力，少一个就是规格
    承诺了没实现——两种都必须红，且 detail 必须把**差集**列出来（否则红在一句话里，没法改）。
    """
    if names_csv.strip() == "@spec":
        existing, owl, forbidden = load_mcp_toolset()
        want = sorted(set(existing) | set(owl))
        src = "03 §五：原有 %d（%s）+ OWL %d（%s）= %d，禁用 %s" % (
            len(existing), ",".join(existing), len(owl), ",".join(owl),
            len(want), ",".join(forbidden) or "—")
    else:
        want = sorted(x.strip() for x in names_csv.split(",") if x.strip())
        forbidden, src = [], "用例内联的期望集合"
    got = dig(rec.envelope or {}, "data.tool_names")
    if not isinstance(got, list):
        return False, "没观测到工具面（tools/list 未返回）—— %s" % src
    got = sorted(got)
    missing = [n for n in want if n not in got]
    extra = [n for n in got if n not in want]
    leaked = [n for n in got if n in forbidden]
    ok = not (missing or extra or leaked)
    return ok, "工具面=%s（%d）| 期望=%s（%d）| 缺=%s | 多=%s%s ｜ %s" % (
        got, len(got), want, len(want), missing, extra,
        (" | 禁用工具泄漏=%s" % leaked) if leaked else "", src)


def chk_mcp_budget(ctx, step, rec, limit):
    t = dig(rec.envelope or {}, "data.schema_tokens")
    b = dig(rec.envelope or {}, "data.schema_bytes")
    if not _is_int(t) or not _is_int(b) or b == 0:
        return False, "没观测到工具 schema 体量（bytes=%r tokens=%r）" % (b, t)
    ok = t <= int(limit)
    return ok, "全部工具 schema %d B ≈ %d tokens（上限 %s，口径 ceil(bytes/3) 上界）" % (b, t, limit)


def chk_mcp_envelopes(ctx, step, rec, n):
    n = int(n)
    cnt = dig(rec.envelope or {}, "data.call_count")
    ok_n = dig(rec.envelope or {}, "data.calls_with_envelope")
    if cnt is None:
        return False, "没有观测到任何工具调用"
    if cnt != n:
        return False, "实际发起了 %d 次工具调用（期望 %d）" % (cnt, n)
    ok = ok_n == n
    return ok, "%d/%d 次调用返回结构化信封（含 ok 与 diagnostics，03 §5.6）" % (ok_n, n)


def chk_mcp_alive(ctx, step, rec):
    v = dig(rec.envelope or {}, "data.alive_after_errors")
    return (v is True), "非法输入之后 tools/list %s" % ("仍然可用（连接没崩）" if v is True else "失败")


# ── AC-30 双入口同源（04 §三 AC-30 / 02 §19.7）──

# 工具面一律 `@spec` 反解（见 `load_mcp_toolset`）：这里不再留任何「五个 / 十二个」的抄写值。
# NG-01 的禁用名同样从 03 §五 的「**不做**：…」反解，不写死。


def chk_mcp_owl_toolset(ctx, step, rec, allowed_csv, forbidden_csv):
    """OWL 工具面必须**恰为** 03 §五 定义的那几个，且不得有推理工具（02 §19.7 / 03 §5 / NG-01）。

    判「恰为」而不是「包含」：多一个就是「MCP 多做了 CLI 没有的能力」，两套判据迟早分叉。
    `owl_` 之外的原有五工具不管（它们不属 AC-30 的比对面）。
    `@spec` = 从 03 §五 反解（brief #344：规格列了的东西不抄写）——本用例原先写死五个，
    §五 变成七工具后它会报一条假红（"多出 owl_edit/owl_diff"），而实现是对的。
    """
    names = dig(rec.envelope or {}, "data.tool_names")
    if not isinstance(names, list):
        return False, "没观测到工具面（tools/list 未返回）"
    if allowed_csv.strip() == "@spec" and forbidden_csv.strip() == "@spec":
        _existing, owl_all, forbidden = load_mcp_toolset()
        allowed = sorted(owl_all)
        src = "03 §五 OWL 工具表"
    else:
        allowed = sorted(x.strip() for x in allowed_csv.split(",") if x.strip())
        forbidden = [x.strip() for x in forbidden_csv.split(",") if x.strip()]
        src = "用例内联"
    owl = sorted(n for n in names if isinstance(n, str) and n.startswith("owl_"))
    bad = [n for n in names if isinstance(n, str) and n in forbidden]
    extra = [n for n in owl if n not in allowed]
    missing = [n for n in allowed if n not in owl]
    items = [("恰为规格集合", not (missing or extra),
              "owl_* 工具是 %s（期望 %s；缺 %s；多 %s）［%s］" % (
                  owl, allowed, missing, extra, src)),
             ("无推理工具", not bad,
              "%s %s" % (forbidden, "一个都没有" if not bad else "出现了 %s（NG-01）" % bad))]
    return all(i[1] for i in items), "；".join(
        "%s %s %s" % (lab, "ok" if good else "红", det) for lab, good, det in items)


def _cli_triples(ctx, cap):
    val = ctx.captures.get(cap)
    if not isinstance(val, list):
        return None, "未捕获 CLI 侧诊断（cap=%s）" % cap
    return _sorted_triples([t for t in (_triple(d) for d in val) if t]), None


def _mcp_triples(rec, index):
    calls = dig(rec.envelope or {}, "data.calls")
    if not isinstance(calls, list) or len(calls) <= int(index):
        return None, "MCP 侧没有第 %s 次调用记录" % index
    val = calls[int(index)].get("diag_triples")
    if val is None:
        return None, "MCP 侧那次调用没按 03 §3.1 给出 diagnostics 数组"
    return _sorted_triples(val), None


def chk_diag_triples_equal(ctx, step, rec, cli_cap, mcp_index):
    """04 AC-30 的核心判据：两端（码/severity/subject）有序集合相等。

    为什么不是「条数相等」或「码集合相等」：换一个 subject 的两条不同类型违规也过条数相等；
    只比码会让「点错了实体」也算过。为什么不是「message 相等」：那是把话术写进契约。
    """
    a, why = _cli_triples(ctx, cli_cap)
    if a is None:
        return False, why
    b, why = _mcp_triples(rec, mcp_index)
    if b is None:
        return False, why
    if a == b:
        return True, "两端诊断三元组有序集合相同（%d 条）：%s" % (len(a), _short(a, 220))
    only_cli = [t for t in a if t not in b]
    only_mcp = [t for t in b if t not in a]
    return False, ("两端诊断集合不同：CLI %d 条 / MCP %d 条；仅 CLI 有 %s；仅 MCP 有 %s"
                   % (len(a), len(b), _short(only_cli, 220), _short(only_mcp, 220)))


def chk_envelope_keys_equal(ctx, step, rec, cli_cap, mcp_index):
    """02 §19.7：两端产出**同一个 03 §3.1 信封**——字段集必须一致（不是只看 ok/diagnostics）。"""
    cli = ctx.captures.get(cli_cap)
    if not isinstance(cli, dict):
        return False, "未捕获 CLI 侧信封（cap=%s）" % cli_cap
    calls = dig(rec.envelope or {}, "data.calls")
    if not isinstance(calls, list) or len(calls) <= int(mcp_index):
        return False, "MCP 侧没有第 %s 次调用记录" % mcp_index
    keys = calls[int(mcp_index)].get("body_keys")
    if not isinstance(keys, list):
        return False, "MCP 侧信封体不是对象（没有字段集可数）"
    want = sorted(cli.keys())
    if want == sorted(keys):
        return True, "两端信封字段集相同：%s" % want
    return False, ("两端信封字段集不同：CLI %s / MCP %s（仅 CLI 有 %s；仅 MCP 有 %s）"
                   % (want, sorted(keys), sorted(set(want) - set(keys)),
                      sorted(set(keys) - set(want))))


def _fmt_set(s):
    s = sorted(set(x for x in s if isinstance(x, str)))
    return "{%s}" % ",".join(s) if s else "∅"


def chk_format_probe_rejects_unknown(ctx, step, rec):
    """负探针：**文档里没有**的格式必须被拒，且拒绝报文要**列出可用格式**（03 §2.2 / R3）。

    两件事都不能省：
      · 只判「文档里的都认」⇒ 一个「--format 随便写都返回 0」的实现全绿；
      · 只判「exit≠0」⇒ 用户只拿到「不支持」三个字，不知道能写什么（可用性，可判定）。
    """
    d = rec.envelope.get("data") if isinstance(rec.envelope, dict) else None
    if not isinstance(d, dict):
        return False, "格式探针没有产出可解析的观测记录：%s" % rec.parse_note
    documented = [x for x in (d.get("documented") or []) if isinstance(x, str)]
    bad = d.get("unknown_accepted") or []
    if bad:
        return False, "文档里没有的格式也被接受了：%s（反过来会把「集合不等」判绿）" % bad
    extra = [r for r in (d.get("results") or [])
             if isinstance(r, dict) and not r.get("documented")]
    if not extra:
        return False, "没有跑任何「文档里没有」的格式探针 —— 「都认」与「按规格认」分不开"
    silent = [r.get("format") for r in extra
              if not any(f in str(r.get("note") or "") for f in documented)]
    if silent:
        return False, ("拒绝时报文没有列出可用格式（03 §2.2 / R3）：%s —— 用户只拿到"
                       "「不支持」，不知道能写什么" % silent)
    return True, "负探针 %s 全部被拒，且报文列出可用格式 %s" % (
        [r.get("format") for r in extra], documented)


def chk_format_parity(ctx, step, rec, cli_cap, mcp_cap, mcp_call_cap):
    """**能力面同源**：文档集合 == CLI 认的集合 == MCP 声明的集合（AC-30 的格式面）。

    AC-30 原来只比 `owl_check` 的诊断三元组 —— 但「MCP 只支持一种格式」在诊断集合里
    **看不出来**（不存在的格式根本没人调它），所以它绿着而缺陷在。同源不只是「诊断相同」。

    三处来源全是**解析**的，判据里没有一个具体格式名（04 §一 第 6 条）：
      · 文档集合 = 03 §2.1 `owl import`/`owl export` 行的 `--format a/b/c`；
      · CLI 集合 = 逐格式跑 `onto owl export --format <f>` 的**退出码**（0=认）；
      · MCP 集合 = `tools/list` 里带 `format` 参数的 OWL 工具的 `inputSchema…enum`。
    任一不等 ⇒ 红，且 detail 必须列**差集**（只说「不相等」不给人改的入口）。

    判据边界（自陈，见 `who-audits-the-auditor`）：CLI 侧是**探针**，它证明「文档里的每个
    格式都认」+「一个非文档格式被拒」，**不是 CLI 接受域的穷举** —— 若实现多认一个文档
    没有的格式，本判据看不见（MCP 侧则是集合相等，没有这个缺口）。
    """
    prop, doc = load_owl_format_spec()
    doc = set(doc)
    probe = ctx.captures.get(cli_cap)
    if not isinstance(probe, dict):
        raise NotRun("未观测到 CLI 格式探针结果（cap=%s；上游步骤 NOT-RUN 或探针未实现）"
                     % cli_cap)
    enums = ctx.captures.get(mcp_cap)
    if not isinstance(enums, dict):
        raise NotRun("未观测到 MCP schema 的枚举面（cap=%s；tools/list 没返回 inputSchema）"
                     % mcp_cap)
    cli = set(x for x in (probe.get("accepted") or []) if isinstance(x, str))
    if not cli:
        blob = "\n".join(str(r.get("note") or "") for r in (probe.get("results") or []) if isinstance(r, dict))
        if UNSUPPORTED_PAT.search(blob):
            # 一个文档格式都不认 + 报文是用法错误 ⇒ **命令面没接完**，不是「集合不等」。
            raise NotRun("命令面没接完：onto owl … --format 对全部文档格式回用法错误")

    problems, parts = [], ["文档(03 §2.1)=%s" % _fmt_set(doc), "CLI=%s" % _fmt_set(cli)]
    miss_cli = sorted(doc - cli)
    extra_cli = sorted(cli - doc)
    if miss_cli:
        problems.append("CLI 不认 %s" % miss_cli)
    if extra_cli:
        problems.append("CLI 多认 %s（规格里没有）" % extra_cli)

    seen = {}
    for tool in load_owl_format_tools():
        vals = (enums.get(tool) or {}).get(prop)
        if not isinstance(vals, list):
            problems.append("MCP %s 没有 `%s` 枚举（机读面缺失，能力面无从判定）" % (tool, prop))
            parts.append("MCP %s=缺失" % tool)
            continue
        got = set(v for v in vals if isinstance(v, str))
        seen[tool] = got
        parts.append("MCP %s=%s" % (tool, _fmt_set(got)))
        miss = sorted(doc - got)
        extra = sorted(got - doc)
        if miss:
            problems.append("MCP %s 缺 %s" % (tool, miss))
        if extra:
            problems.append("MCP %s 多 %s（规格里没有）" % (tool, extra))

    # 两个 MCP 入口之间也必须一致：import/export 是同一套格式语义，分叉即两套契约。
    names = sorted(seen)
    for n in names[1:]:
        if seen[n] != seen[names[0]]:
            problems.append("MCP 入口之间不一致：%s=%s vs %s=%s" % (
                names[0], _fmt_set(seen[names[0]]), n, _fmt_set(seen[n])))

    # 声明 ≠ 凭据（`claim-coverage-level`）：enum 只证明「声明了」，不证明「真能导出」。
    # 只读枚举，一个「声明四种、实现一种」的实现照样绿 —— 所以逐格式各调一次。
    fcalls = ctx.captures.get(mcp_call_cap)
    if not isinstance(fcalls, list):
        raise NotRun("未观测到 MCP 逐格式能力探针（cap=%s；tools/call 没有记录）" % mcp_call_cap)
    by_fmt = {}
    for r in fcalls:
        if isinstance(r, dict) and isinstance(r.get("format"), str):
            by_fmt[r["format"]] = r
    parts.append("MCP 调用=%s" % _fmt_set(by_fmt))
    for f in sorted(doc):
        r = by_fmt.get(f)
        if r is None:
            problems.append("MCP 没有对 %s 发起调用（能力面无凭据）" % f)
        elif r.get("ok") is not True:
            problems.append("MCP 导出 %s 失败（能力面无凭据，声明与实现不一致）：%s"
                            % (f, _short(r.get("note") or r.get("error_code"), 120)))
    for f in sorted(by_fmt):
        if f in doc:
            continue
        r = by_fmt[f]
        if r.get("ok") is True:
            problems.append("MCP 接受了规格里没有的格式 %s" % f)
            continue
        if not r.get("error_code") and not r.get("diag_codes"):
            problems.append("MCP 拒绝 %s 但没报码（R3：未知输入必须报码）" % f)
        if not any(x in str(r.get("note") or "") for x in doc):
            problems.append("MCP 拒绝 %s 但报文没列出可用项（R3）" % f)

    ok = not problems
    return ok, "%s ｜ %s" % (" ｜ ".join(parts), "；".join(problems) if problems
                              else "三处相等且逐格式可导出（差集为空）")


def chk_diag_subjects_nonempty(ctx, step, rec, src):
    """三元组里的 subject 必须真的存在：两端**都丢 subject** 时集合相等是空对空。

    `src` 形如 `cli:<cap>` 或 `mcp:<index>`。
    """
    kind, _, ref = (src or "").partition(":")
    if kind == "cli":
        triples, why = _cli_triples(ctx, ref)
    elif kind == "mcp":
        triples, why = _mcp_triples(rec, ref)
    else:
        return False, "未知来源 %r（应为 cli:<cap> 或 mcp:<index>）" % src
    if triples is None:
        return False, why
    if not triples:
        return False, "诊断集为空，没有 subject 可查（本条样本必须能报出违规）"
    empty = [t for t in triples if not t[2]]
    if empty:
        return False, "%d/%d 条诊断缺 subject：%s" % (len(empty), len(triples), _short(empty, 200))
    return True, "%d 条诊断的 subject 全部非空（首条=%s）" % (len(triples), _short(triples[0], 160))


# ────────────── AC-18 适配器契约：第二条载入路径不得改语义（brief #437）──────────────
#
# 判据面（04 §三 AC-18）：两条载入路径（内置 file / stub）加载**同一模型**后导出 JSON-LD，
#   ① 产物**逐字节**相同；② 诊断集合（码/severity/subject 有序三元组）相同。
# 两者任一不等 = 适配器改了内核语义 ⇒ FAIL。
#
# 观测方式：`probe_adapters` 用规格反解的取值域逐个跑**同一条** `export --format jsonld`
# （默认一个人跑 = 05 §Q-22 的「默认 file」），每个取值一条真进程、一份真产物、一份真信封。
DEFAULT_ADAPTER_LABEL = "(默认)"


def _adapter_probe(ctx, cap):
    probe = ctx.captures.get(cap)
    if not isinstance(probe, dict):
        raise NotRun("未观测到适配器探针结果（cap=%s；上游步骤 NOT-RUN 或探针未实现）" % cap)
    return probe


def _adapter_runs(probe):
    return [r for r in (probe.get("results") or [])
            if isinstance(r, dict) and isinstance(r.get("adapter"), str)]


def chk_adapter_surface(ctx, step, rec, cap):
    """**入口面**：规格声明的每个适配器都认，规格外的一个被拒且报文列出可用值（R3）。

    为什么必需：一条被**静默忽略**的 `--adapter` 也会让产物逐字节相同（它什么都没做），
    只比字节就把「参数根本没接线」洗成「适配器语义一致」。所以入口面要单独一条：
      · 文档里的每个取值 ⇒ exit=0；
      · 文档里没有的取值 ⇒ **用法错**（03 §2.3 exit=2）+ 报文点名 `--adapter` + **列出全部可用值**。

    判据边界（自陈）：本判据证明「flag 被解析且值域被校验」，**不**证明 stub 路径内部真的走了
    内存 Storage —— 那要观测实现内部（从实现写判据），而「字节存取路径换了、字节不变」
    本来就是它的外部语义。
    """
    flag, values, declared_in = load_adapter_spec(step.get("spec_sources"))
    probe = _adapter_probe(ctx, cap)
    runs = _adapter_runs(probe)
    by = dict((r["adapter"], r) for r in runs)
    doc = list(values)
    unknown = probe.get("unknown")

    accepted = [v for v in doc if (by.get(v) or {}).get("exit") == 0]
    if not accepted:
        blob = "\n".join(str(r.get("message") or "") for r in runs)
        if UNSUPPORTED_PAT.search(blob) or (UNIMPLEMENTED_OPT_PAT.search(blob) and flag in blob):
            raise NotRun("命令面没接完：%s 对全部规格取值回用法错误" % flag)

    problems = []
    for v in doc:
        r = by.get(v)
        if r is None:
            problems.append("探针没跑到规格取值 %s（不可判定不算通过）" % v)
        elif r.get("exit") != 0:
            problems.append("CLI 不认 %s（exit=%s）：%s"
                            % (v, r.get("exit"), _short(r.get("message") or "", 120)))
    if unknown:
        r = by.get(unknown)
        if r is None:
            problems.append("探针没跑到规格外的取值 %s" % unknown)
        else:
            if r.get("exit") == 0:
                problems.append("接受了规格里没有的适配器 %s（取值域不受规格约束）" % unknown)
            if r.get("exit") != 2:
                problems.append("拒绝 %s 的退出码是 %s，不是用法错 2（03 §2.3）"
                                % (unknown, r.get("exit")))
            if r.get("envelope") is not None:
                problems.append("拒绝 %s 时仍输出了可解析信封（把用法错当成正常退出）" % unknown)
            msg = str(r.get("message") or "")
            if flag not in msg:
                problems.append("拒绝 %s 的报文没点名 %s" % (unknown, flag))
            missing = [v for v in doc if not _id_token_hit(msg, v)]
            if missing:
                problems.append("拒绝 %s 的报文没列出可用值 %s（R3）" % (unknown, missing))
    # 展示名由**用例**声明（ac18.py 的 `ADAPTER_SPEC_SOURCES` 给 `文档05`/`文档03`），
    # 判据里不再写死文档号；受控规格之外的文档不同步时**明示**，不静默。
    where = " ｜ ".join("%s=%s" % (label, _fmt_set(vs) if vs else "未列出")
                        for label, vs in declared_in.items())
    drift = ["%s=%s" % (label, _fmt_set(vs)) for label, vs in declared_in.items()
             if vs and sorted(vs) != list(values)]
    ok = not problems
    return ok, ("%s=%s ｜ 入口面: %s ｜ CLI 认 %s / 拒 %s ｜ %s" % (
        flag, _fmt_set(doc), where, _fmt_set(accepted), unknown or "（未探）",
        "；".join(problems) if problems else "规格取值全认、规格外必拒且列出可用值"
        + ("（未受控文档不同步，取值域以受控规格为准：%s）" % "、".join(drift) if drift else "")))


def chk_adapter_identity(ctx, step, rec, cap):
    """04 AC-18 的核心：**产物逐字节相同 + 诊断三元组相同**（适配器不改内核语义）。

    基准件是 S1（内置适配器、不加 --adapter）的产物文件；另有默认运行（不加 flag）在同一探针里
    再跑一次，用诊断三元组做交叉核对 ---- S1 的错误集与默认运行同源（R4 确定性）。
    两条路径只要有一条少报/多报一条诊断，集合就不等了 ---- 这正是「适配器改了语义」的征候。
    """
    probe = _adapter_probe(ctx, cap)
    runs = [r for r in _adapter_runs(probe) if r.get("documented")]
    base = probe.get("baseline") if isinstance(probe.get("baseline"), dict) else {}
    if not base.get("sha"):
        return False, "S1 的基准件不存在或为空：%s" % (base.get("path") or "（未声明）")

    labels = [r["adapter"] for r in runs]
    if DEFAULT_ADAPTER_LABEL not in labels:
        return False, ("探针里没有默认运行（不加 %s）—— 基准侧不可判定"
                       % load_adapter_spec(step.get("spec_sources"))[0])

    problems = []
    for r in runs:
        name = r["adapter"]
        if r.get("exit") != 0:
            problems.append("%s 导出失败 exit=%s（产物无从比对）" % (name, r.get("exit")))
            continue
        if not r.get("sha"):
            problems.append("%s 没有产物（--out 未落地）" % name)
            continue
        if r["sha"] != base["sha"]:
            problems.append("%s 产物与 S1 不同：sha=%s… bytes=%s（S1 %s… bytes=%s）" % (
                name, str(r["sha"])[:16], r.get("bytes"), str(base["sha"])[:16], base.get("bytes")))

    triples = dict((r["adapter"], _sorted_triples(r.get("triples") or [])) for r in runs)
    ref_name = DEFAULT_ADAPTER_LABEL
    for name in sorted(triples):
        if triples[name] != triples[ref_name]:
            only_me = [t for t in triples[name] if t not in triples[ref_name]]
            only_ref = [t for t in triples[ref_name] if t not in triples[name]]
            problems.append("诊断集合不同：%s %d 条 / %s %d 条；仅 %s 有 %s；仅 %s 有 %s" % (
                name, len(triples[name]), ref_name, len(triples[ref_name]),
                name, _short(only_me, 200), ref_name, _short(only_ref, 200)))

    parts = "%s=%s(%s 条诊断)" % (ref_name, str(base["sha"])[:16], len(triples[ref_name]))
    for r in runs:
        if r["adapter"] != ref_name:
            parts += " ｜ %s=%s" % (r["adapter"], str(r.get("sha") or "无产物")[:16])
    return (not problems), "%s ｜ %s" % (parts, "；".join(problems) if problems
                                         else "两条载入路径的产物逐字节相同、诊断三元组相同")


# ────────────── P2（标准互操作与 OWL 2）判据 —— brief #354 ──────────────
#
# 04 §一 第 6 条：「判据不得用正则解析结构化产物 —— JSON 用 JSON 解析器、RDF 用 RDF 处理器、
# SQL 用数据库、XML 用 XML 解析器」。所以下面三类产物一律交给**真处理器**：
#   · JSON-LD：rdflib 的 json-ld 处理器（JSON-LD 1.1 的 expansion 由它做，不是我们自己切字符串）
#   · RDF    ：rdflib 的 turtle/ntriples 解析器 + `rdflib.compare.isomorphic`
#   · OWL/JSON：CPython json
# rdflib 是**第三方**包（不是我们自己的 importer）：它缺失时本条记 NOT-RUN（缺裁判 ≠ 通过），
# 绝不退回正则。当前判定器是 rdflib 7.6（05 Q-20：OWL API 无头判定仍缺 hppcrt）。

# IRI 的非法字符（RFC 3987 §2.2：`<` `>` `"` `{` `}` `|` `\` `^` 与空白、控制字符一律不得出现在 IRI 里）。
# 这是对**一个 IRI 记号**的文法校验，不是解析产物结构 —— 后者才受第 6 条约束。
IRI_FORBIDDEN_CHARS = set(' <>"{}|\\^`')
IRI_SCHEME_PAT = re.compile(r"^[A-Za-z][A-Za-z0-9+.\-]*:")


class MissingJudge(NotRun):
    """判据要的第三方裁判不在本机 ⇒ NOT-RUN（不折算 PASS，也不降级成正则）。"""


def _require_rdflib():
    try:
        import rdflib
        return rdflib
    except Exception as e:
        raise MissingJudge("缺第三方 RDF 处理器 rdflib（%s）—— 本条判据规定由真处理器当裁判；"
                           "装不上就记 NOT-RUN，不折算 PASS，也不退回正则" % type(e).__name__)


def _rdf_load(path, fmt):
    """用 rdflib 解析一份 RDF 产物，返回 (graph, notes)。note 是处理器自己的抱怨（含无效 IRI）。"""
    _require_rdflib()
    from rdflib import Graph
    buf = io.StringIO()
    g = Graph()
    try:
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
            g.parse(path, format=fmt)
    except Exception as e:
        return None, "rdflib 解析 %s（format=%s）失败: %s: %s" % (path, fmt, type(e).__name__, e)
    return g, buf.getvalue()


def _iri_absolute(s):
    """只判「绝对」：有 scheme。相对 IRI / 空串 / 含空白的记号判不绝对。

    与 `_iri_ok` 分家的理由：JSON-LD 的 expansion 判据（04 AC-22 第 2 句）只说「都是**绝对 IRI**」；
    「IRI 字符合法」是另一条规格（02 §19.3.1 第 2 条 / 04 AC-29 第 1 条「零警告（无无效 IRI）」），
    由 `rdf_iris_valid` 判。把两条判据混在一个断言里，红出来的时候会指错规格。
    """
    if not isinstance(s, str) or not s:
        return False
    if any(c.isspace() for c in s):
        return False
    return IRI_SCHEME_PAT.match(s) is not None


def _iri_ok(s):
    """绝对 IRI 且字符合法（RFC 3987）。相对 IRI（无 scheme）判不合法。"""
    if not isinstance(s, str) or not s:
        return False
    if any(c in IRI_FORBIDDEN_CHARS for c in s):
        return False
    if any(ord(c) < 0x20 for c in s):
        return False
    return IRI_SCHEME_PAT.match(s) is not None


def _read_json(ctx, path_tpl):
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return None, None, "%s 不存在（前序步骤没产出）" % p
    try:
        with open(p, encoding="utf-8") as f:
            return json.load(f), p, None
    except Exception as e:
        return None, p, "%s 不是可解析 JSON: %s: %s" % (p, type(e).__name__, e)


def _sorted_triples_of(g):
    return sorted((str(s), str(p), str(o)) for s, p, o in g)


def _g_after_drop(g, drop_uris):
    """从图里去掉**产物自己声明的有损面**（谓词 IRI 整串比对，不是正则）。"""
    from rdflib import Graph as _G
    out = _G()
    for t in g:
        if str(t[1]) in drop_uris:
            continue
        out.add(t)
    return out


def chk_json_at(ctx, step, rec, path_tpl, dotted, pred):
    """JSON **产品文件**里的字段断言（PATH 用 `a.b.@context` 这种点号路径；JSON 解析器读文件）。"""
    doc, p, err = _read_json(ctx, path_tpl)
    if doc is None:
        return False, err
    val = dig(doc, dotted)
    ok, why = _apply_pred(val, pred)
    return ok, "%s:%s = %s%s" % (os.path.basename(p), dotted, _short(val, 160), why)


def chk_jsonld_context_declares(ctx, step, rec, path_tpl, prefixes_csv):
    """04 AC-22 第 4 句：模型里每个前缀都出现在 `@context` 里（否则产物自带未声明前缀）。"""
    doc, p, err = _read_json(ctx, path_tpl)
    if doc is None:
        return False, err
    ctxt = doc.get("@context")
    if not isinstance(ctxt, dict):
        return False, "@context 不是对象（JSON-LD 1.1 的 @version 无法承载）：%r" % _short(ctxt, 80)
    want = [x.strip() for x in prefixes_csv.split(",") if x.strip()]
    missing = [x for x in want if x not in ctxt]
    if missing:
        return False, "@context 缺前缀 %s（现有 %s）" % (missing, sorted(ctxt))
    return True, "@context 声明了 %s（键 %s）" % (want, sorted(ctxt))


def chk_jsonld_expands_absolute(ctx, step, rec, path_tpl):
    """04 AC-22 的核心：把 JSON-LD 交给**真处理器**做 expansion，每个 IRI 必须是绝对 IRI。

    为什么不是遍历文档查 `:`：未声明前缀 / 相对 IRI 在 expansion 里会被处理器展开或拒绝，
    自己切字符串则会把 `pv:X`（未声明）当成「绝对 IRI」而判绿。这里的不合格只有两种来源：
    ① 处理器报错（未声明前缀/非法上下文）；② 展开后仍出现无 scheme 或字符合法的 IRI。
    """
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在（前序 export 没产出）" % p
    g, notes = _rdf_load(p, "json-ld")
    if g is None:
        return False, "expansion 失败：%s" % notes.strip().splitlines()[:3]
    triples = list(g)
    if not triples:
        return False, "expansion 后是空图（拒绝空对空：范本必须真带节点与谓词）"
    from rdflib import URIRef
    refs = sorted({str(t) for s, pr, o in triples for t in (s, pr, o)
                   if isinstance(t, URIRef)})
    bad = [x for x in refs if not _iri_absolute(x)]

    # 第二道：**展开后**再看不出「相对 IRI」。rdflib 会拿文档所在路径当 base 把相对 `@id`
    # 解析成 `file:///…`（这不是产物合规，是处理器替它补了 base），所以必须回到 JSON 值上判
    # 「这个记号本身是不是相对引用」。JSON 用 JSON 解析器读（04 §一 第 6 条）。
    rel = []
    try:
        with open(p, encoding="utf-8") as f:
            doc = json.load(f)
    except Exception as e:
        return False, "%s 不是可解析 JSON: %s" % (p, e)
    ctx_obj = doc.get("@context") if isinstance(doc, dict) else None
    vocab = isinstance(ctx_obj, dict) and "@vocab" in ctx_obj

    def unresolvable(v, vocab_ok):
        """这个记号（`@id`/`@type`/字段名）**展开不出**绝对 IRI 吗？

        JSON-LD 1.1 的三种情形要分开，混在一起判会造出假红/假绿：
          · 含 `:`  ⇒ 绝对 IRI 或紧凑 IRI（前缀未声明时按带 scheme 的绝对 IRI 处理）；
          · `_:x` / `#frag` ⇒ 空白节点 / 文档内片段，不是「相对 IRI」；
          · 不含 `:` 的**词项** ⇒ 只有声明了 `@vocab` 才能展开成绝对 IRI；
            没有 `@vocab` 时它是**相对 IRI 引用**（`@id` 位置由处理器拿 base 补成文件路径，
            那正是必须抓的假绿：`expansion 后全是绝对 IRI` 会因此恒真）。
        """
        if not isinstance(v, str) or not v:
            return False
        if ":" in v:
            return False
        if v.startswith("_:") or v.startswith("#"):
            return False
        return not vocab_ok

    def walk(node, where):
        if isinstance(node, dict):
            for k, v in node.items():
                if k == "@context":
                    continue          # 术语表（前缀定义）不是数据面，别把前缀名当字段名判
                if k == "@id":
                    # @id 位置靠 base 解析：没有 `@vocab` 兜底，任何无 scheme 的写法都是相对引用
                    for item in (v if isinstance(v, list) else [v]):
                        if unresolvable(item, False):
                            rel.append("%s.@id=%r（相对 IRI 引用）" % (where, item))
                elif k in ("@type", "@reverse"):
                    for item in (v if isinstance(v, list) else [v]):
                        if unresolvable(item, vocab):
                            rel.append("%s.%s=%r（无 scheme 且无 @vocab）" % (where, k, item))
                elif not k.startswith("@") and unresolvable(k, vocab):
                    # 谓词/字段名没有 scheme 又没声明 @vocab ⇒ 展开不出绝对 IRI
                    rel.append("%s 的字段名 %r（无 scheme 且无 @vocab）" % (where, k))
                walk(v, where + "." + str(k))
        elif isinstance(node, list):
            for i, v in enumerate(node):
                walk(v, "%s[%d]" % (where, i))

    walk(doc, "$")
    detail = "expansion 后 %d 条三元组 / %d 个 IRI" % (len(triples), len(refs))
    if bad or rel:
        return False, ("%s；非绝对 IRI %d 个 %s；相对引用 %d 处 %s"
                       % (detail, len(bad), _short(bad, 160), len(rel), _short(rel, 200)))
    return True, "%s 全部是绝对 IRI，且无相对引用（样例 %s）" % (detail, _short(refs[0], 80))


def chk_jsonld_node_field(ctx, step, rec, path_tpl, node_id, field, pred):
    """在 JSON-LD 产物的 `@graph` 里按 `@id` 找节点，断言它的某个字段（04 AC-24 的映射面）。"""
    doc, p, err = _read_json(ctx, path_tpl)
    if doc is None:
        return False, err
    graph = doc.get("@graph")
    if not isinstance(graph, list):
        return False, "产物没有 @graph 数组（不是 JSON-LD 视图）"
    hit = [n for n in graph if isinstance(n, dict) and n.get("@id") == node_id]
    if not hit:
        return False, "@graph 里找不到节点 %r（现有 %s）" % (
            node_id, _short([n.get("@id") for n in graph if isinstance(n, dict)], 160))
    if len(hit) > 1:
        return False, "节点 %r 出现了 %d 次（@graph 里 @id 必须唯一）" % (node_id, len(hit))
    val = hit[0].get(field)
    ok, why = _apply_pred(val, pred)
    return ok, "节点 %s 的 %s = %s%s" % (node_id, field, _short(val, 160), why)


def chk_text_lacks(ctx, step, rec, path_tpl, tokens_csv):
    """04 AC-22 第 5 句 / AC-29 第 2 条：产物里不得出现占位域名。**整串**比对（不是正则）。"""
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在" % p
    text = open(p, encoding="utf-8", errors="replace").read()
    banned = [x.strip() for x in tokens_csv.split(",") if x.strip()]
    hit = [b for b in banned if b in text]
    if hit:
        return False, "产物里出现了禁用占位域名 %s" % hit
    return True, "未出现禁用占位域名 %s" % banned


def chk_data_text_has(ctx, step, rec, path, tokens_csv):
    """`data.<path>` 这个**字符串字段**必须含全部 token。

    用途：04 AC-27「输出必须显式写『只判语法，不判蕴含』」。token 是规格原文里的词，
    不读整句话术（只要求这两个断言在场）。
    """
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    val = dig(rec.envelope.get("data") or {}, path)
    if not isinstance(val, str):
        return False, "data.%s 不是字符串：%r" % (path, val)
    want = [x.strip() for x in tokens_csv.split(",") if x.strip()]
    missing = [w for w in want if w not in val]
    if missing:
        return False, "data.%s 缺 %s（原文：%s）" % (path, missing, _short(val, 200))
    return True, "data.%s 含 %s" % (path, want)


def chk_envelope_no_keys(ctx, step, rec, tokens_csv):
    """02 §19.7 / NG-01：**不得声称能推理**。信封里不得出现蕴含/一致性/分类这类字段名。

    结构化扫描（键名整串小写比对），不解析任何文案。
    """
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    banned = [x.strip().lower() for x in tokens_csv.split(",") if x.strip()]
    hits = []

    def walk(obj, path):
        if isinstance(obj, dict):
            for k, v in obj.items():
                lk = str(k).lower()
                if any(b in lk for b in banned):
                    hits.append("%s.%s" % (path, k))
                walk(v, "%s.%s" % (path, k))
        elif isinstance(obj, list):
            for i, v in enumerate(obj[:50]):
                walk(v, "%s[%d]" % (path, i))

    walk(rec.envelope, "$")
    if hits:
        return False, "信封里出现推理类字段 %s（NG-01：本产品不做推理）" % _short(hits, 200)
    return True, "信封无推理类字段（扫描 %s）" % banned


def chk_rdf_isomorphic(ctx, step, rec, a_tpl, a_fmt, b_tpl, b_fmt, drop_csv=""):
    """两份 RDF 产物**图同构**（04 AC-23「语义等价」/ AC-29 第 4 条）。

    比图不比字节：注解顺序、前缀选择、空白节点编号都会让同一语义的两个文件字节不同（02 §19.8）。
    `drop_csv` 是**产物自己声明的有损面**（谓词 IRI 列表），去掉它再比 —— 声明过的损失不入判据，
    未声明的差异一条都不放过。
    """
    pa, pb = ctx.expand(a_tpl), ctx.expand(b_tpl)
    for p in (pa, pb):
        if not os.path.isfile(p):
            return False, "%s 不存在（前序步骤没产出）" % p
    ga, na = _rdf_load(pa, a_fmt)
    if ga is None:
        return False, "左件解析失败：%s" % na.strip().splitlines()[:3]
    gb, nb = _rdf_load(pb, b_fmt)
    if gb is None:
        return False, "右件解析失败：%s" % nb.strip().splitlines()[:3]
    drop = {x.strip() for x in drop_csv.split(",") if x.strip()}
    ga, gb = _g_after_drop(ga, drop), _g_after_drop(gb, drop)
    if len(ga) == 0 or len(gb) == 0:
        return False, "有产物在去掉声明损失后是空图（%d / %d 条）—— 空对空不算等价" % (len(ga), len(gb))
    # 先做一次**确定性**的 IRI 体检：rdflib 在规范化阶段遇到非法 IRI 会挑一个抛裸异常，
    # 挑哪个是集合顺序决定的 ⇒ 同一输入两次报告的 IRI 会不一样（违反 R4）。
    # 排序后先报，既确定，又比「只报它撞到的第一个」信息量大。
    from rdflib import URIRef as _U
    bad = sorted({str(t) for g in (ga, gb) for s_, p_, o_ in g for t in (s_, p_, o_)
                  if isinstance(t, _U) and not _iri_ok(str(t))})
    if bad:
        return False, "产物含 %d 个不合规 IRI（rdflib 无法规范化，故不可能判同构）：%s" % (
            len(bad), _short(bad, 240))
    from rdflib.compare import isomorphic
    try:
        same = isomorphic(ga, gb)
    except Exception as e:
        # rdflib 在规范化/序列化阶段拒绝非法 IRI（如含 `>` 的关系实例 IRI）时抛裸异常。
        # 这是**产物不合规**，不是检查器坏了 ⇒ 归类为红，并把处理器自己的话带出来。
        return False, ("第三方处理器拒绝比较（产物含它无法序列化的 IRI）: %s: %s"
                       % (type(e).__name__, _short(e, 240)))
    if same:
        return True, "两图同构：各 %d 条三元组（去掉声明损失 %s）" % (len(ga), sorted(drop) or "—")
    ta, tb = set(ga), set(gb)
    return False, ("两图不同构：左 %d 条 / 右 %d 条；仅左有 %d 条 %s；仅右有 %d 条 %s"
                   % (len(ta), len(tb), len(ta - tb), _short(_sorted_triples_of(ta - tb), 200),
                      len(tb - ta), _short(_sorted_triples_of(tb - ta), 200)))


def chk_rdf_covers(ctx, step, rec, sup_tpl, sup_fmt, sub_tpl, sub_fmt, drop_csv=""):
    """子集判据：子图里的**每一条**三元组都必须在超图里（方向单一，不放松）。

    用途（04 AC-23）：jsonld 是超集（多带 `onto:schema`/`onto:meta`/`onto:assertions` 与
    `onto:span` 的对象形态，这些是**产物自己声明**的 JSON 侧结构），turtle/ntriples 是同一张
    实例图。判据只允许「RDF 侧有的，jsonld 侧必须都有」——反向的多出必须由声明解释，
    所以另用 `rdf_isomorphic` 判 turtle↔ntriples 的**严格**同构。
    """
    ps, pb = ctx.expand(sup_tpl), ctx.expand(sub_tpl)
    for p in (ps, pb):
        if not os.path.isfile(p):
            return False, "%s 不存在（前序步骤没产出）" % p
    gs, ns = _rdf_load(ps, sup_fmt)
    if gs is None:
        return False, "超图解析失败：%s" % ns.strip().splitlines()[:3]
    gb, nb = _rdf_load(pb, sub_fmt)
    if gb is None:
        return False, "子图解析失败：%s" % nb.strip().splitlines()[:3]
    drop = {x.strip() for x in drop_csv.split(",") if x.strip()}
    gs, gb = _g_after_drop(gs, drop), _g_after_drop(gb, drop)
    if len(gb) == 0:
        return False, "子图去掉声明损失后是空的（空对空不算覆盖）"
    missing = set(gb) - set(gs)
    if missing:
        return False, "子图有 %d 条三元组不在超图里：%s" % (
            len(missing), _short(_sorted_triples_of(missing), 240))
    return True, "子图 %d 条全部被超图 %d 条覆盖（去掉声明损失 %s）" % (
        len(gb), len(gs), sorted(drop) or "—")


def chk_rdf_iris_valid(ctx, step, rec, path_tpl, fmt):
    """04 AC-29 第 1 条 / 02 §19.3.1 第 2 条：IRI 必须合法（零无效 IRI）。

    裁判是**第三方处理器 rdflib**：它遇到不合法 IRI 会自己打 `does not look like a valid URI`；
    另一半（相对 IRI）由 `_iri_ok` 的 scheme 判定补上。两者都不算过才判过。
    """
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在（前序步骤没产出）" % p
    g, notes = _rdf_load(p, fmt)
    if g is None:
        return False, "rdflib 解析失败：%s" % notes.strip().splitlines()[:3]
    refs = sorted({str(t) for s, pr, o in g for t in (s, pr, o)})
    from rdflib import URIRef
    iris = sorted({str(t) for s, pr, o in g for t in (s, pr, o) if isinstance(t, URIRef)})
    if not iris:
        return False, "图里没有 IRI（%d 个记号）—— 空对空不算合法" % len(refs)
    bad = [x for x in iris if not _iri_ok(x)]
    complained = [ln for ln in notes.splitlines() if "valid URI" in ln]
    if bad or complained:
        return False, ("不合规 IRI %d 个（rdflib 抱怨 %d 行）：%s" % (
            len(bad), len(complained), _short(sorted(set(bad)) or complained, 260)))
    return True, "%d 个 IRI 全部合法（rdflib 零抱怨）" % len(iris)


def chk_text_has(ctx, step, rec, path_tpl, tokens_csv):
    """产物里必须出现这些 token（整串比对）。用途：AC-31 rename 后**新 IRI 必须在场**。"""
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在" % p
    text = open(p, encoding="utf-8", errors="replace").read()
    want = [x.strip() for x in tokens_csv.split(",") if x.strip()]
    missing = [w for w in want if w not in text]
    if missing:
        return False, "产物里没有 %s" % missing
    return True, "产物里出现 %s" % want


def chk_data_list_text_has(ctx, step, rec, path, tokens_csv):
    """`data.<path>` 这个**数组**序列化后必须含全部 token。用途：AC-32 语义 diff 的公理内容。"""
    if rec.envelope is None:
        return False, "无法判定：%s" % rec.parse_note
    val = dig(rec.envelope.get("data") or {}, path)
    if not isinstance(val, list):
        return False, "data.%s 不是数组：%r" % (path, val)
    blob = json.dumps(val, ensure_ascii=False)
    want = [x.strip() for x in tokens_csv.split(",") if x.strip()]
    missing = [w for w in want if w not in blob]
    if missing:
        return False, "data.%s 里没有 %s（实际 %s）" % (path, missing, _short(blob, 240))
    return True, "data.%s（%d 条）含 %s" % (path, len(val), want)


def chk_stdout_stable(ctx, step, rec):
    """04 AC-32「两次运行输出字节相同」：同输入再跑一次，比较**原始 stdout 字节**。

    与 `diagnostics_stable` 的分工：那条只比 diagnostics 序列（AC-04 的顺序稳定），
    这条比整段 stdout（AC-32 的确定性要求在信封层面，不只 diagnostics）。
    """
    if not (rec.stdout or "").strip():
        return False, "第一次运行 stdout 为空（空对空不算稳定）"
    rec2 = execute_step(ctx, dict(step), rerun=True)
    if rec2.timed_out:
        return False, "第二次运行超时"
    if rec.stdout != rec2.stdout:
        return False, "两次运行 stdout 字节不同（%d / %d 字节）" % (
            len(rec.stdout or ""), len(rec2.stdout or ""))
    return True, "两次运行 stdout 逐字节相同（%d 字节）" % len(rec.stdout)


def chk_sql_executes(ctx, step, rec, path_tpl):
    """04 §一 第 6 条：SQL 交给数据库当裁判。只判「能建立体执行」，不在这里判注入
    （注入是 AC-08 的 `sql_ddl_safe` 的活）。"""
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在" % p
    sql = open(p, encoding="utf-8").read()
    con = sqlite3.connect(":memory:")
    try:
        con.executescript(sql)
        tables = [r[0] for r in con.execute(
            "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").fetchall()]
    except sqlite3.Error as e:
        return False, "sqlite3 执行 DDL 失败：%s" % e
    finally:
        con.close()
    if not tables:
        return False, "sqlite3 执行后没有任何表（空产物不算可解析）"
    return True, "sqlite3 建立体执行通过：%d 张表 %s" % (len(tables), _short(tables, 200))


def chk_rdf_no_predicates(ctx, step, rec, path_tpl, fmt, banned_csv):
    """02 §19.3.1 第 1 条：关系必须是**三元组**，不得用 `onto:from`/`onto:to` 具体化节点。"""
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在（前序步骤没产出）" % p
    g, notes = _rdf_load(p, fmt)
    if g is None:
        return False, "rdflib 解析失败：%s" % notes.strip().splitlines()[:3]
    banned = {x.strip() for x in banned_csv.split(",") if x.strip()}
    hit = sorted({str(t[1]) for t in g if str(t[1]) in banned})
    if hit:
        return False, "产物里出现了具体化谓词 %s（02 §19.3.1 第 1 条禁止）" % hit
    preds = sorted({str(t[1]) for t in g})
    return True, "无具体化谓词（扫描 %s；产物谓词 %d 种）" % (sorted(banned), len(preds))


def chk_rdf_roundtrip(ctx, step, rec, path_tpl, fmt):
    """04 AC-29 第 5 条：经第三方 rdflib 序列化再回读，**图与 IRI 集合不变**。"""
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在（前序步骤没产出）" % p
    g, notes = _rdf_load(p, fmt)
    if g is None:
        return False, "rdflib 解析失败：%s" % notes.strip().splitlines()[:3]
    if len(g) == 0:
        return False, "图是空的（空对空不算往返保真）"
    from rdflib import Graph, URIRef
    from rdflib.compare import isomorphic
    buf = io.BytesIO()  # rdflib 的 turtle 序列化返回 bytes，StringIO 会 TypeError
    with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
        g.serialize(destination=buf, format="turtle")
    g2 = Graph()
    try:
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
            g2.parse(data=buf.getvalue(), format="turtle")
    except Exception as e:
        return False, "rdflib 回读自己写出的 turtle 失败：%s: %s" % (type(e).__name__, e)
    iris = lambda gr: sorted({str(t) for s, pr, o in gr for t in (s, pr, o) if isinstance(t, URIRef)})
    if not isomorphic(g, g2):
        return False, "回读后图不同构（%d → %d 条三元组）" % (len(g), len(g2))
    if iris(g) != iris(g2):
        a, b = set(iris(g)), set(iris(g2))
        return False, "回读后 IRI 集合变了：丢 %s；多 %s" % (_short(sorted(a - b), 160), _short(sorted(b - a), 160))
    return True, "rdflib 往返保真：%d 条三元组、%d 个 IRI 图同构且集合不变" % (len(g), len(iris(g)))


def chk_sha_differs(ctx, step, rec, a_tpl, b_tpl):
    """两份产物必须**字节不同**。用途：AC-31 证明「事务中的编辑确实改变了模型」——

    没有这一步，「回滚后与事务前字节相同」会在一件事都没发生时也绿（空对空）。
    两侧都必须存在且非空，否则先红。
    """
    pa, pb = ctx.expand(a_tpl), ctx.expand(b_tpl)
    for p in (pa, pb):
        if not os.path.isfile(p) or os.path.getsize(p) == 0:
            return False, "%s 不存在或为空（前序步骤没产出）" % p
    a, b = sha256_file(pa), sha256_file(pb)
    if a == b:
        return False, "两份产物字节相同（%s…）—— 本步要求它们不同，否则「回滚」没有可回滚的改动" % a[:16]
    return True, "两份产物字节不同（%s… / %s…）" % (a[:16], b[:16])


def chk_owl_counts_equal(ctx, step, rec, cap_a, cap_b, keys_csv=""):
    """OWL 公理/实体计数逐项相等（04 AC-25「往返后类/属性/个体/断言数量一致」）。

    `keys_csv` 空 = 取两侧键的并集（任何一侧缺一项都会在「值是 None」处红）。
    """
    a, b = ctx.captures.get(cap_a), ctx.captures.get(cap_b)
    if not isinstance(a, dict) or not isinstance(b, dict):
        return False, "没有两侧的计数（%s=%r / %s=%r）" % (cap_a, type(a).__name__, cap_b, type(b).__name__)
    keys = [x.strip() for x in keys_csv.split(",") if x.strip()] or sorted(set(a) | set(b))
    diff = [(k, a.get(k), b.get(k)) for k in keys if a.get(k) != b.get(k)]
    if diff:
        return False, "计数不等（左 %s / 右 %s）：%s" % (cap_a, cap_b, _short(diff, 260))
    if not keys or all(a.get(k) == 0 for k in keys):
        return False, "两侧计数全 0（空对空不算往返保真）"
    return True, "%d 项计数逐项相等：%s" % (len(keys), _short({k: a.get(k) for k in keys}, 240))


# ═════════ AC-29b「Protégé 基准」判据：L0 可读 / L1 往返保真 / L2 结构等价 ═════════
#
# 口径来自 02 §19.3.0 五级（唯一口径，04 §三 AC-29b）：
#   L0 可读      —— 能读入并解出公理；**读不动的结构必须报确定码并写明缺哪种**
#   L1 往返保真  —— 读→写→再读，公理集合与 IRI 集合完全一致；产物被第三方的 rdflib
#                   **零警告**解析，并且与原文件**图同构**（规格要求的「隐式 IRI 补
#                   Declaration」是唯一允许多出来的东西，一条都不许多、一条都不许少）
#   L2 结构等价  —— owl:Ontology 头 + 四类声明齐全；restriction 逐条对上 OWL 2 RDF 映射；
#                   隐式 IRI 自动补 Declaration
#   **L3 语义（推理）/ L4 GUI 明确不承诺**：本段判据里没有一条推理或界面断言 ——
#   不许把「AC-29b 绿」读成「Protégé 里语义不丢」或「有图形编辑器」。
#
# L0 的三态为什么这样分（04 AC-29b 第 1 条的原话是「必须能读入（或明确报 NOT-RUN 并写明
# 缺哪种结构，不许崩溃）」）：
#   · exit=0 但解出 0 条公理            ⇒ FAIL（静默丢：读得动却什么都没解出）
#   · 崩溃（退出码 3 / panic / 超时）   ⇒ FAIL（崩溃不是「报码」）
#   · 报确定的码 + 报文**点名**缺哪种结构 ⇒ NOT-RUN（规格自己允许的边界；绝不折算 PASS，
#                                        也不许被读成「已兼容」）
#   · 报码但报文没写缺哪种结构          ⇒ FAIL（「报码」不含「说清楚缺什么」时不算明确）
#   · **基础样本**（只含 02 §19.3 已承诺的基础 RDF/XML 映射）被拒绝 ⇒ FAIL：那不是新结构，
#     是退化。没有这一条，「永远明确拒绝」就能把 AC-29b 永久钉在 NOT-RUN 上。
RDF_TYPE = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"
RDF_FIRST = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first"
OWL_NS = "http://www.w3.org/2002/07/owl#"
OWL_ONTOLOGY = OWL_NS + "Ontology"
OWL_CLASS = OWL_NS + "Class"
OWL_RESTRICTION = OWL_NS + "Restriction"
OWL_NAMED_INDIVIDUAL = OWL_NS + "NamedIndividual"
OWL_ON_PROPERTY = OWL_NS + "onProperty"
OWL_ON_CLASS = OWL_NS + "onClass"
OWL_PROPERTY_KINDS = (OWL_NS + "ObjectProperty", OWL_NS + "DatatypeProperty",
                      OWL_NS + "AnnotationProperty")
# OWL 2 RDF 映射里 restriction 的「限定符」：一个 restriction 节点必须恰好命中其中一种
# （W3C OWL 2 Mapping to RDF Graphs 表 11；两个同时出现就不是合法映射）。
OWL_RESTRICTION_QUALIFIERS = (
    OWL_NS + "someValuesFrom", OWL_NS + "allValuesFrom", OWL_NS + "hasValue",
    OWL_NS + "hasSelf", OWL_NS + "minCardinality", OWL_NS + "maxCardinality",
    OWL_NS + "cardinality", OWL_NS + "minQualifiedCardinality",
    OWL_NS + "maxQualifiedCardinality", OWL_NS + "qualifiedCardinality",
)


def _types_of(g, node):
    """某节点被声明成了哪几种 owl 类型（只读 rdf:type，不猜）。"""
    from rdflib import URIRef
    return {str(o) for o in g.objects(node, URIRef(RDF_TYPE))}


def chk_l0_readable(ctx, step, rec, structures_csv, allow_refusal="0"):
    """02 §19.3.0 L0 可读（04 AC-29b 第 1 条）：读入并**解出公理**；读不动必须「报码 + 写明
    缺哪种结构」。

    `structures_csv` 是**这个样本**用到的高级结构名（如 `Collection,xml:base,nodeID`），
    用于判「报文有没有说清楚缺什么」——不点名就意味着用户拿不到可行动的信息。
    `allow_refusal=1` 只给「含 02 §19.3.0 新增结构」的样本用；基础样本拒绝一律 FAIL。
    """
    allow = str(allow_refusal).strip().lower() in ("1", "true", "yes")
    structures = [x.strip() for x in str(structures_csv or "").split(",") if x.strip()]
    if rec.timed_out:
        return False, "超时 %ds 无结论 —— 挂死不算「报码并写明缺哪种结构」" % CMD_TIMEOUT
    blob = ((rec.stdout or "") + "\n" + (rec.stderr or "")).strip()
    if rec.exit == 0:
        if rec.envelope is None:
            return False, "exit=0 但不是信封输出（%s）—— 成功必须给出结构化的 counts" % rec.parse_note
        n = dig(rec.envelope.get("data") or {}, "counts.axioms")
        errs = [d.get("code") for d in (rec.envelope.get("diagnostics") or [])
                if isinstance(d, dict) and d.get("severity") == "error"]
        if not _is_int(n):
            return False, "信封里没有 data.counts.axioms —— 「解出几条公理」不可判"
        if n <= 0:
            return False, "解出 0 条公理 —— 静默丢（读得动，但公理一条都没解出）"
        if errs:
            return False, "exit=0 却带 error 诊断 %s（退出码与诊断自相矛盾）" % errs
        return True, "L0 可读：解出 %d 条公理（counts=%s）" % (
            n, _short(dig(rec.envelope.get("data") or {}, "counts"), 220))
    # ── 非 0 退出：先分清「崩溃」与「明确拒绝」──
    if rec.exit == 3 or "panicked" in blob.lower() or "stack backtrace" in blob.lower():
        return False, "崩溃（exit=%s）—— 崩溃不是「报码」，04 AC-29b 第 1 条判 FAIL：%s" % (
            rec.exit, _short(blob, 220))
    if rec.envelope is None:
        return False, "exit=%s 且 stdout 不是信封（%s）—— 既不是明确拒绝，也不是可判定的失败" % (
            rec.exit, rec.parse_note)
    ds = [d for d in (rec.envelope.get("diagnostics") or []) if isinstance(d, dict)]
    codes = [d.get("code") for d in ds]
    if [c for c in codes if c in CODES_ALWAYS_FORBIDDEN]:
        return False, "把已知限制报成内部错误 %s（03 §4：已知错误不得伪装成内部错误）" % codes
    if rec.exit != 1:
        return False, ("exit=%s —— 03 §2.3 里「有 error 级诊断」是 1；2=用法错误 / 5=安全IO "
                       "都不是「该结构不支持」的明确拒绝" % rec.exit)
    if not allow:
        return False, ("该样本只含 02 §19.3 已承诺的基础映射，必须能读；实际 exit=1 codes=%s：%s"
                       % (codes, _short(blob, 220)))
    for d in ds:
        if d.get("severity") != "error":
            continue
        msg = str(d.get("message") or "")
        hit = [t for t in structures if t.lower() in msg.lower()]
        if d.get("code") in ctx.spec_codes and hit:
            raise NotRun("规格允许的明确拒绝（不是崩溃、不是静默丢）：%s 报文点名缺 %r —— "
                         "04 AC-29b 第 1 条允许记 NOT-RUN；该样本的 L1/L2 因此未触发"
                         % (d.get("code"), hit[0]))
    return False, ("读不动但报文没写明缺哪种结构（码=%s，期望点名 %s 之一）：%s"
                   % (codes, structures, _short([d.get("message") for d in ds], 240)))


def chk_named_structures_cover(ctx, step, rec, structures_csv, baseline_csv):
    """02 §19.3.0 L0「message 必须**写明缺哪一种结构**」的**棘轮**（brief #401）。

    与 `l0_readable` 的分工：那条判「点了名 ⇒ 记 NOT-RUN（而不是 FAIL）」，只要求**任意一种**
    结构被点名；本条判「点名覆盖**不许回退**」—— 样本在 `named_baseline` 里登记的每一种结构名，
    **本次** error 报文的并集里都必须仍在。

    为什么必须单独一条：只判「报了码」等于允许「不支持」四个字；只判「任意一种被点名」等于允许
    点名覆盖从 4 种退到 1 种仍然是绿的 —— 那不是判据，是签名。棘轮把「今天已经做到的那部分」
    钉成下界，回归即红。

    三态（与 l0_readable 的边界分开，不互相掩盖）：
      · 样本已可读（exit=0）                     ⇒ ok（闸门**未触发**，不是 PASS 也不是 FAIL）
      · 崩溃 / 超时 / 非信封 / 码不在 03 §4 表内   ⇒ False（那本来就让 l0_readable 判 FAIL）
      · baseline 里某个结构名不再出现              ⇒ False（R3：不许静默丢）
      · baseline 全部仍被点名                      ⇒ True

    **自陈边界**：它判**下界**，不判**全量**。点名不全的已知成因是 **D-4**（`dedup_diags` 按
    `(code, subject)` 去重而 `fail()` 不设 subject，`crates/onto-owl/src/{rdfxml,turtle}.rs`，
    不在本 OWN）—— 实测 `advanced.owl` 的 `hasSelf` / `datatypeDefinition` / `equivalentProperty`
    在任何 error 报文里一次都不出现。本断言**不**声称「样本用到的每一种结构都被点名」。
    另：`baseline ⊆ structures` 是自检（闸门与被测对象必须同一张清单），不一致直接红，
    防止下界里混进一个永远匹配不上的名字、把闸门变成永红或永绿。
    """
    allowed = [x.strip() for x in str(structures_csv or "").split(",") if x.strip()]
    baseline = [x.strip() for x in str(baseline_csv or "").split(",") if x.strip()]
    if not baseline:
        return False, "判据没登记任何必点名结构（空对空不算闸门）"
    stray = [b for b in baseline if b not in allowed]
    if stray:
        return False, ("named_baseline 里的 %s 不在本样本的 structures 清单里（%s）—— "
                       "闸门与被测对象不是同一张清单" % (stray, allowed))
    if rec.timed_out:
        return False, "超时 %ds 无结论 —— 挂死不等于「点名覆盖未回退」" % CMD_TIMEOUT
    if rec.exit == 0:
        return True, ("样本已可读（exit=0），点名闸门未触发；下界 %s 保留待用" % baseline)
    blob = ((rec.stdout or "") + "\n" + (rec.stderr or "")).strip()
    if rec.exit == 3 or "panicked" in blob.lower() or "stack backtrace" in blob.lower():
        return False, "崩溃（exit=%s）—— 崩溃不是「报码并点名」：%s" % (rec.exit, _short(blob, 200))
    if rec.envelope is None:
        return False, "exit=%s 且 stdout 不是信封（%s）—— 报文去哪儿了都不可判" % (
            rec.exit, rec.parse_note)
    ds = [d for d in (rec.envelope.get("diagnostics") or []) if isinstance(d, dict)]
    msgs = [str(d.get("message") or "") for d in ds
            if d.get("severity") == "error" and d.get("code") in ctx.spec_codes]
    named = [s for s in allowed if any(s.lower() in m.lower() for m in msgs)]
    missing = [b for b in baseline if b not in named]
    if missing:
        return False, ("点名覆盖回退：%s 以前在 error 报文里被点名，现在不出现了（R3：不许静默丢）—— "
                       "本次点名 %s / 声明 %s" % (missing, named or "[]", allowed))
    return True, ("点名棘轮：下界 %d 种全部仍被点名（%s）；本样本声明 %d 种，未点名的 %s 属 D-4 已知缺口"
                  % (len(baseline), baseline, len(allowed),
                     [x for x in allowed if x not in named] or "无"))


def _unshare_bnodes(g):
    """把被**多处引用**的空白节点克隆成多份（每个入边一份）。

    OWL 里空白节点身份没有语义：一个被两条公理共享的匿名表达式（Protégé 常见，
    如 `owl:equivalentClass rdf:nodeID="genid7"` + `rdfs:subClassOf rdf:nodeID="genid7"`）
    与"两个结构相同的副本"表达的是同一组公理。不归一化就会把语义等价的往返判成"丢了三元组"。
    只做这一种归一化，**不放宽任何其他判据**。
    """
    from rdflib import BNode
    for _ in range(16):
        indeg = {}
        for _s, _p, o in g:
            if isinstance(o, BNode):
                indeg[o] = indeg.get(o, 0) + 1
        shared = [b for b, n in indeg.items() if n > 1]
        if not shared:
            break
        for b in shared:
            parents = [(s2, p2) for s2, p2, o2 in g if o2 == b]
            for s2, p2 in parents[1:]:
                clone = BNode()
                for _bs, bp, bo in list(g.triples((b, None, None))):
                    g.add((clone, bp, clone if bo == b else bo))
                g.remove((s2, p2, b))
                g.add((s2, p2, clone))
    return g


# OWL 2 里**对称**的谓词：方向不承载语义（`EquivalentClasses(A B)` ≡ `(B A)`）。
# 图级比对前把两侧都补成正反双写，方向差异不再产生"丢/多三元组"的假红。
SYMMETRIC_OWL_PREDICATES = (
    "http://www.w3.org/2002/07/owl#equivalentClass",
    "http://www.w3.org/2002/07/owl#equivalentProperty",
    "http://www.w3.org/2002/07/owl#disjointWith",
    "http://www.w3.org/2002/07/owl#propertyDisjointWith",
    "http://www.w3.org/2002/07/owl#sameAs",
    "http://www.w3.org/2002/07/owl#differentFrom",
    "http://www.w3.org/2002/07/owl#inverseOf",
)


def _symmetrize(g):
    """对称谓词补成正反双写（只消除方向差异，不改任何其他三元组）。"""
    from rdflib import URIRef, Literal
    for uri in SYMMETRIC_OWL_PREDICATES:
        p = URIRef(uri)
        for s2, _p, o2 in list(g.triples((None, p, None))):
            if not isinstance(o2, Literal):
                g.add((o2, p, s2))
    return g


def chk_rdf_preserves(ctx, step, rec, orig_tpl, orig_fmt, prod_tpl, prod_fmt,
                      allowed_add_types_csv="", allowed_add_preds_csv=""):
    """02 §19.3.0 L1 往返保真：产物相对**原文件**一条三元组都不许丢，多出来的只许是
    规格要求的那几类（隐式 IRI 补 `Declaration`；02 §19.3.1 末尾声明过的 `onto:*` 注解）。

    比的是**图**不是字节（Protégé 保存会重排/重编号空白节点），所以用第三方
    `rdflib.compare.graph_diff`（空白节点感知）。方向也判：**丢了**就是 L1 断，
    **多出未声明的三元组**同样红——多出来的东西在 Protégé 里就是凭空多出的公理。
    """
    po, pp = ctx.expand(orig_tpl), ctx.expand(prod_tpl)
    for p in (po, pp):
        if not os.path.isfile(p):
            return False, "%s 不存在（前序步骤没产出）" % p
    go, no = _rdf_load(po, orig_fmt)
    if go is None:
        return False, "原文件 rdflib 解析失败：%s" % _short(no.strip().splitlines(), 200)
    gp, np_ = _rdf_load(pp, prod_fmt)
    if gp is None:
        return False, "产物 rdflib 解析失败：%s" % _short(np_.strip().splitlines(), 200)
    if len(go) == 0 or len(gp) == 0:
        return False, "有图是空的（原 %d 条 / 产物 %d 条）—— 空对空不算保真" % (len(go), len(gp))
    from rdflib import URIRef
    from rdflib.compare import graph_diff, to_isomorphic
    # 空白节点身份无语义：先归一化"共享 bnode → 多份副本"，再比图。
    go, gp = _symmetrize(_unshare_bnodes(go)), _symmetrize(_unshare_bnodes(gp))
    inboth, lost, added = graph_diff(to_isomorphic(go), to_isomorphic(gp))
    decl_types = {x.strip() for x in str(allowed_add_types_csv or "").split(",") if x.strip()}
    decl_preds = {x.strip() for x in str(allowed_add_preds_csv or "").split(",") if x.strip()}
    if len(lost):
        return False, ("往返丢了 %d/%d 条三元组（L1 断裂）：%s"
                       % (len(lost), len(go), _short(_sorted_triples_of(lost), 300)))
    extra = []
    for s, p_, o in sorted(added):
        if str(p_) == RDF_TYPE and str(o) in decl_types:
            continue          # ← 规格要求的「隐式 IRI 自动补 Declaration」
        if str(p_) in decl_preds:
            continue          # ← 02 §19.3.1 结尾声明过的 onto:* 注解
        extra.append((s, p_, o))
    if extra:
        return False, ("产物多出 %d 条未声明的三元组（凭空多出的公理）：%s"
                       % (len(extra), _short([(str(a), str(b), str(c)) for a, b, c in extra], 300)))
    return True, ("往返保真：原 %d 条一条不丢（共有 %d 条），多出的 %d 条全部是补的 Declaration/声明注解"
                  % (len(go), len(inboth), len(added)))


def chk_owl_structure(ctx, step, rec, path_tpl, fmt, kinds_csv, orig_tpl=None, orig_fmt=None):
    """02 §19.3.0 L2 结构等价（02 §19.3.1 第 3/4 条）：`owl:Ontology` 头 + 四类声明齐全 +
    **隐式 IRI 已补 Declaration**（restriction 里的 `onProperty`/填充类、断言里的谓词与主语）。

    只读 RDF 图，交给第三方 rdflib；不解析我们的导出器文本，也不看 message。
    """
    p = ctx.expand(path_tpl)
    if not os.path.isfile(p):
        return False, "%s 不存在（前序步骤没产出）" % p
    g, notes = _rdf_load(p, fmt)
    if g is None:
        return False, "rdflib 解析失败：%s" % _short(notes.strip().splitlines(), 200)
    from rdflib import URIRef
    kinds = [x.strip() for x in str(kinds_csv or "").split(",") if x.strip()]
    # 「声明齐全」的参照是**原文件**，不是固定的四类：样本里本来就没有数据属性时，
    # 要求产物必须有 DatatypeProperty 是伪要求（collections.owl 就是这种情况）。
    if orig_tpl and orig_fmt:
        go, _n = _rdf_load(ctx.expand(orig_tpl), orig_fmt)
        if go is not None:
            kinds = [k for k in kinds
                     if set(go.subjects(URIRef(RDF_TYPE), URIRef(k)))]
    heads = sorted({str(s) for s in g.subjects(URIRef(RDF_TYPE), URIRef(OWL_ONTOLOGY))})
    if not heads:
        return False, "没有 owl:Ontology 头（02 §19.3.1 第 3 条）"
    detail, missing = {}, []
    for k in kinds:
        n = len(set(g.subjects(URIRef(RDF_TYPE), URIRef(k))))
        detail[k.rsplit("#", 1)[-1]] = n
        if n == 0:
            missing.append(k.rsplit("#", 1)[-1])
    if missing:
        return False, "缺声明 %s（02 §19.3.1 第 4 条；四类声明是 OWL API 建实体表的依据）实际=%s" % (
            missing, detail)
    undeclared = []
    # ① restriction 的 onProperty 目标必须声明成某种属性
    for r, prop in g.subject_objects(URIRef(OWL_ON_PROPERTY)):
        if isinstance(prop, URIRef) and not (_types_of(g, prop) & set(OWL_PROPERTY_KINDS)):
            undeclared.append(("owl:onProperty", str(prop)))
    # ② 类填充物（someValuesFrom / allValuesFrom / onClass）必须声明成 owl:Class
    for q in (OWL_NS + "someValuesFrom", OWL_NS + "allValuesFrom", OWL_ON_CLASS):
        for r, filler in g.subject_objects(URIRef(q)):
            if isinstance(filler, URIRef) and OWL_CLASS not in _types_of(g, filler):
                undeclared.append(("owl:" + q.rsplit("#", 1)[-1], str(filler)))
    # ③ 断言的主语与谓词必须声明（ClassAssertion 的类 / 属性断言的属性 / 个体）
    declared_classes = {str(s) for s in g.subjects(URIRef(RDF_TYPE), URIRef(OWL_CLASS))}
    for a, c in g.subject_objects(URIRef(RDF_TYPE)):
        if (isinstance(a, URIRef) and isinstance(c, URIRef) and str(c) in declared_classes
                and OWL_NAMED_INDIVIDUAL not in _types_of(g, a)):
            undeclared.append(("ClassAssertion 主语", str(a)))
    for s, p_, o in g:
        if not isinstance(p_, URIRef) or str(p_) == RDF_TYPE:
            continue
        if (_types_of(g, p_) & {OWL_NS + "ObjectProperty", OWL_NS + "DatatypeProperty"}):
            if isinstance(s, URIRef) and OWL_NAMED_INDIVIDUAL not in _types_of(g, s):
                undeclared.append(("属性断言主语", str(s)))
    if undeclared:
        uniq = sorted(set(undeclared))
        return False, ("%d 处被引用但**未声明**的 IRI（隐式 IRI 必须自动补 Declaration，"
                       "04 AC-29b 第 2 条）：%s" % (len(uniq), _short(uniq, 300)))
    return True, ("L2 结构等价：本体头 %s；四类声明 %s；隐式 IRI 全部已声明"
                  % (_short(heads, 120), detail))


def chk_not_promised(ctx, step, rec, required_csv="L3 语义（推理）|L4 GUI"):
    """02 §19.3.0：L3 语义（推理）/ L4 GUI **明确不承诺**，不在「兼容」的词义里。

    这条判据把「不判什么」变成**可机检字段**（用例模块的 `NOT_PROMISED`）而不是散文里的
    一句承诺 —— 下一轮的人改用例时，删掉边界会让本步红，而不是让报告悄悄多承诺两级。
    """
    mod = getattr(ctx, "case_mod", None)
    declared = getattr(mod, "NOT_PROMISED", None)
    want = [x.strip() for x in str(required_csv or "").split("|") if x.strip()]
    if not want:
        return False, "判据没要求任何边界项（空对空不算声明）"
    if not isinstance(declared, (list, tuple, set)) or not list(declared):
        return False, "用例没有声明 NOT_PROMISED（L3/L4 的边界无处可查）"
    declared = list(declared)
    missing = [w for w in want if w not in declared]
    if missing:
        return False, "NOT_PROMISED 缺 %s（实际声明 %s）—— 边界没写全" % (missing, declared)
    # 光说「不判」不算说清楚：**为什么不判**必须落成字段（brief #401：「在 detail 写明理由」）。
    # 散文里的理由会失传，字段不会 —— 与 NOT_PROMISED 同一个理由。
    reason = getattr(mod, "NOT_PROMISED_REASON", None)
    if not isinstance(reason, str) or not reason.strip():
        return False, ("边界声明缺理由（NOT_PROMISED_REASON 为空）—— 「不判 L3/L4」必须写明"
                       "为什么不判，否则下一个人会把它读成「还没做」而不是「承诺外」")
    return True, ("L3/L4 已显式不承诺：%s —— 按 02 §19.3.0 **不在承诺范围**；"
                  "理由：%s" % ("、".join(declared), reason.strip()))


def chk_owl_restrictions(ctx, step, rec, path_tpl, fmt, orig_tpl, orig_fmt, min_count="0"):
    """02 §19.3.0 L2「restriction 逐条对上 OWL 2 RDF 映射」+ 02 §19.3.1 第 5 条。

    两件事：① 产物里的 restriction 节点**逐条**合法（`owl:onProperty` + 恰好一个限定符，
    不许把谓词压平成字符串参数）；② 条数与**原文件**一致（少一条就是静默丢约束）。
    """
    pp, po = ctx.expand(path_tpl), ctx.expand(orig_tpl)
    for p in (pp, po):
        if not os.path.isfile(p):
            return False, "%s 不存在（前序步骤没产出）" % p
    gp, n1 = _rdf_load(pp, fmt)
    if gp is None:
        return False, "产物 rdflib 解析失败：%s" % _short(n1.strip().splitlines(), 200)
    go, n2 = _rdf_load(po, orig_fmt)
    if go is None:
        return False, "原文件 rdflib 解析失败：%s" % _short(n2.strip().splitlines(), 200)
    from rdflib import URIRef
    # 共享空白节点 vs 多份副本在 OWL 里等价；不归一化会把"内联"当成"多出一条约束"。
    gp, go = _unshare_bnodes(gp), _unshare_bnodes(go)
    qual = [URIRef(x) for x in OWL_RESTRICTION_QUALIFIERS]
    bad = []
    nodes = sorted(set(gp.subjects(URIRef(RDF_TYPE), URIRef(OWL_RESTRICTION))),
                   key=lambda x: str(x))
    for r in nodes:
        props = list(gp.objects(r, URIRef(OWL_ON_PROPERTY)))
        hits = [str(q) for q in qual if (r, q, None) in gp]
        if not props:
            bad.append((str(r), "缺 owl:onProperty"))
        if len(hits) != 1:
            bad.append((str(r), "限定符应为恰好 1 个，实际 %s" % (hits or "[]")))
    if bad:
        return False, "restriction 结构不合 OWL 2 RDF 映射 %d 处：%s" % (len(bad), _short(bad, 300))
    n_orig = len(set(go.subjects(URIRef(RDF_TYPE), URIRef(OWL_RESTRICTION))))
    want = int(str(min_count).strip() or "0")
    if n_orig < want:
        return False, "原文件只有 %d 条 restriction，本样本规格要求 >= %d（fixture 不对）" % (n_orig, want)
    if n_orig != len(nodes):
        return False, "restriction 条数不一致：原文件 %d 条 / 产物 %d 条（少的是被静默丢掉的约束）" % (
            n_orig, len(nodes))
    return True, "restriction %d 条逐条合法，且与原文件条数一致" % len(nodes)


# ══════════ AC-29c：OWL 语义层互等（裁判 = ROBOT 1.9.11 / OWL API 4.5.29）══════════
#
# 为什么必须另立一条（brief #448 的依据）：AC-29b 的裁判是 rdflib，判的是 **RDF 图层**
# （三元组、IRI、图同构）。两层漏判是实测出来的，不是推想的：
#   · 属性种类误判（`hasSerialNumber` 的 domain 记成 DataPropertyDomain，原文件是
#     ObjectPropertyDomain）在 RDF 图上**只是一条不同的三元组**，`isomorphic` 判「不同」但
#     说不清「OWL 2 里这条公理不存在、OWL API 会直接丢弃」；
#   · 凭空多出的 `HasKey(…)` 在 RDF 图上是合法三元组，图差只能报「多了一条」，报不出
#     「多了一条 OWL 公理」。
# 判「公理集合」必须有 OWL 2 结构映射的实现 —— 本机唯一可无头运行的是 ROBOT 1.9.11，
# 它内置 OWL API **4.5.29**，与 Protégé 5.5 自带版本**完全相同**（05 Q-20 升级路径的落地）。
#
# 判据只能读 ROBOT 的**裁定语**，不能读退出码：实测 ROBOT 1.9.11 在「两份不同」时
# **退出码也是 0**（差异写在报文里）。用退出码当判据会把每一份本体都判绿 —— 那是本判据
# 最容易踩、且从报告上完全看不出来的假绿。
ROBOT_IDENTICAL = "Ontologies are identical"
# 我们的 `--format` 名 ↔ rdflib 的解析器名（两套词表不通用：rdflib 认 `xml`，不认 `rdfxml`）。
# 只在本节用来**读样本自己声明的 owl:imports**（不扫 XML 文本，04 §一 第 6 条）。
RDFLIB_FMT = {"rdfxml": "xml", "turtle": "turtle", "ntriples": "nt"}
ROBOT_JAR_REL = "tools/acceptance/judge/robot.jar"
ROBOT_PROTEGE_JAVA = "/Applications/Protégé.app/Contents/jre/bin/java"
ROBOT_TIMEOUT = 300
# `robot -V` 只取一次：每个样本都起一次 JVM 问版本是浪费，且版本不会在一个进程里变。
_ROBOT_VERSION_CACHE = {}


def robot_jar_path():
    """`(路径, 来源说明)`。`ONTO_ACCEPTANCE_ROBOT_JAR` 是**自测的唯一覆盖点**。

    robot.jar 有 82MB 且是第三方产物，按 `.gitignore` 不入库 ⇒ 工作副本里可能没有它。
    所以「不在」是常态而不是异常：必须给 NOT-RUN + 写明缺什么，绝不折算 PASS。
    """
    ov = (os.environ.get("ONTO_ACCEPTANCE_ROBOT_JAR") or "").strip()
    if ov:
        return ov, "env ONTO_ACCEPTANCE_ROBOT_JAR"
    return os.path.join(REPO, ROBOT_JAR_REL), ROBOT_JAR_REL


def robot_java_path():
    """`(可执行文件, 来源标签)`；都找不到返回 `(None, "")`。

    顺序：`ONTO_ACCEPTANCE_JAVA`（自测唯一覆盖点，**设定后即权威**）→ Protégé 5.5 自带 JRE
    → PATH 里的 java。
    Protégé 自带的 JRE 优先，理由不是「方便」：ROBOT 的 OWL API 版本与 Protégé 自带的一致，
    用同一个 JRE 跑才是「Protégé 视角」；换一个 JDK 也可能跑，但那是另一份观测对象。

    受控覆盖**不做回落**：设了 `ONTO_ACCEPTANCE_JAVA` 就只用它。回落到「碰巧存在」的 java
    会让自测（「缺 java ⇒ NOT-RUN」那一组）在本机永远绿着，而那条路早就不成立了。
    """
    ov = (os.environ.get("ONTO_ACCEPTANCE_JAVA") or "").strip()
    if ov:
        return (ov, "env ONTO_ACCEPTANCE_JAVA") if (os.path.isfile(ov) and os.access(ov, os.X_OK)) \
            else (None, "")
    if os.path.isfile(ROBOT_PROTEGE_JAVA) and os.access(ROBOT_PROTEGE_JAVA, os.X_OK):
        return ROBOT_PROTEGE_JAVA, "Protégé 5.5 自带 JRE"
    w = shutil.which("java")
    if w:
        return w, "PATH 里的 java"
    return None, ""


def robot_version(jar, java):
    """ROBOT 自己的版本串（第一行）。取不到就返回 `（版本未知）` —— 不编造。"""
    key = (jar, java)
    if key in _ROBOT_VERSION_CACHE:
        return _ROBOT_VERSION_CACHE[key]
    try:
        p = subprocess.run([java, "-jar", jar, "-V"], capture_output=True, text=True,
                           timeout=120)
        line = ((p.stdout or "") + (p.stderr or "")).strip().splitlines()
        ver = line[0].strip() if line else "（版本未知）"
    except Exception:
        ver = "（版本未知）"
    _ROBOT_VERSION_CACHE[key] = ver
    return ver


def _robot_identity(jar, java):
    """裁判的身份（jar 指纹 + 来源标签 + 版本）。

    只打**仓库相对路径/来源标签**与 sha256，不打本机绝对路径：verdict 要跨机器可比（R4）。
    """
    try:
        sha = sha256_file(jar)[:16] + "…"
    except Exception:
        sha = "（读不到指纹）"
    return "jar=sha256:%s（%s）｜ java=%s ｜ %s" % (
        sha, _robot_source_label(jar), _java_source_label(java), robot_version(jar, java))


def _robot_source_label(jar):
    """jar 的来源标签：仓库内的打成仓库相对路径，仓库外的只报文件名（不泄露本机绝对路径）。"""
    try:
        rel = os.path.relpath(os.path.abspath(jar), REPO)
    except Exception:
        rel = jar
    return rel if not rel.startswith("..") else os.path.basename(jar)


def _java_source_label(java):
    """java 的来源标签（同上：不把 `$HOME` 之类的绝对路径写进 verdict）。"""
    if os.environ.get("ONTO_ACCEPTANCE_JAVA"):
        return "env ONTO_ACCEPTANCE_JAVA(%s)" % os.path.basename(java)
    if os.path.abspath(java) == ROBOT_PROTEGE_JAVA:
        return "Protégé 5.5 自带 JRE"
    return "PATH 里的 java"


def _robot_require():
    """裁判就位？不就位 ⇒ `MissingJudge`（= NotRun）。

    缺什么就写什么：jar 不在 vs java 不可用是两种不同的环境缺失，混成一句「ROBOT 不可用」
    会让下一个人不知道要修哪一样。
    """
    jar, jsrc = robot_jar_path()
    if not os.path.isfile(jar):
        raise MissingJudge(
            "缺 ROBOT 裁判：`%s` 不存在（来源=%s）。robot.jar 是 82MB 第三方产物、按 .gitignore "
            "不入库，需手工就位（ROBOT 1.9.11 内置 OWL API 4.5.29 = Protégé 5.5 自带版本）；"
            "本条判据规定由 OWL API 当裁判 —— 缺裁判记 NOT-RUN，不折算 PASS" % (ROBOT_JAR_REL, jsrc))
    java, jsrc = robot_java_path()
    if not java:
        raise MissingJudge(
            "缺 java：`%s` 不存在且 PATH 里没有 java（来源=%s）。ROBOT 是 jar，没有 JVM 跑不起来；"
            "缺裁判记 NOT-RUN，不折算 PASS" % (
                (os.environ.get("ONTO_ACCEPTANCE_JAVA") or ROBOT_PROTEGE_JAVA),
                jsrc or "未找到"))
    return jar, java


def _parse_import_map(csv):
    """`IRI=文件名,IRI2=文件名2` → dict。

    为什么判据需要一张「导入表」：`annotations.owl` 里有 `owl:imports` 指向一个**远程 IRI**，
    ROBOT 会去 dereference（离线必然失败 ⇒ 裁判自己 exit=1）。把 IRI 映射到本目录里的样本，
    是 OWL API 生态的标准做法（Protégé 也是靠自己的 import 策略/目录解析 imports），
    它改变的是**裁判怎么找到文件**，不改变「公理集合是否相等」这条判据。
    """
    out = {}
    for item in str(csv or "").split(","):
        item = item.strip()
        if not item:
            continue
        if "=" not in item:
            raise ValueError("导入表项必须是 `IRI=文件名`：%r" % item)
        iri, fn = item.split("=", 1)
        out[iri.strip()] = fn.strip()
    return out


def _src_imports(path, fmt):
    """用**第三方 RDF 处理器**读出样本声明的 `owl:imports`（不用正则扫 XML）。

    返回 `(状态, 列表, 说明)`，状态只有三种（混成一种就会造出假绿）：
      · `"ok"`   —— 读到了（可能为空列表）；
      · `"na"`   —— 该语法不是 RDF（Functional），rdflib 不适用：本函数不猜；
      · `"error"` —— RDF 语法但 rdflib 读不了（样本坏了）：必须响。
    """
    if fmt not in RDFLIB_FMT:
        return "na", [], "%s 不是 RDF 语法" % fmt
    g, notes = _rdf_load(path, RDFLIB_FMT[fmt])
    if g is None:
        return "error", [], "rdflib 读不了 %s：%s" % (os.path.basename(path), notes)
    from rdflib import URIRef as _U
    return "ok", sorted({str(o) for o in g.objects(None, _U(OWL_NS + "imports"))}), ""


def _robot_catalog(ctx, src_path, src_fmt, imports_csv):
    """按导入表在 `<root>/work/` 里生成 OASIS catalog；返回 `(路径或None, 错误或"")`。

    三态要分清（混成一种就会造出假绿/假红）：
      · 样本没有 `owl:imports`                          ⇒ 无 catalog（不需要；导入表里多余的项不影响判定）；
      · 样本有 imports，导入表缺项                     ⇒ **错误**（判据自己的数据不全，必须响）；
      · 导入表指向的样本不在 work/                      ⇒ **错误**（catalog 指不到文件，裁判会去联网）。
    """
    want = _parse_import_map(imports_csv)
    status, actual, note = _src_imports(src_path, src_fmt)
    if status == "error":
        return None, "样本读不出来（%s）—— 连 imports 都取不到就不能声称「已判定」" % note
    if status == "na":
        # 非 RDF 语法（Functional）的样本读不出 imports 声明。这里不记错也不是静默：
        # 若这类样本真带 imports，ROBOT 会去联网、失败、exit≠0 ⇒ 本步骤记 FAIL 并贴 stderr。
        # 也就是说「未登记」的后果是**响的**，不是绿的。
        return None, ""
    missing = [i for i in actual if i not in want]
    if missing:
        return None, ("样本 import 了判据没登记的 IRI：%s —— 离线无法 dereference，判据必须登记"
                      "（cases/ac29c.py 的 IMPORT_MAP）；没观测到就不判，不猜" % missing)
    if not actual:
        return None, ""
    files = {fn: os.path.join(ctx.work, fn) for fn in want.values()}
    gone = sorted(fn for fn, p in files.items() if not os.path.isfile(p))
    if gone:
        return None, ("导入表指向的样本不在 work/：%s —— 该文件必须出现在本步骤的 fixtures 里"
                      % gone)
    lines = ['<?xml version="1.0" encoding="UTF-8"?>',
             '<catalog xmlns="urn:oasis:names:tc:entity:xmlns:xml:catalog" prefer="public">']
    for iri in actual:
        lines.append('  <uri name="%s" uri="%s"/>' % (
            iri, pathlib.Path(files[want[iri]]).as_uri()))
    lines.append('</catalog>')
    out = os.path.join(ctx.work, "robot-catalog.xml")
    with open(out, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    return out, ""


def _robot_diff(left, right, catalog=None):
    """跑一次 `robot diff`。返回 dict（调用方负责判读）。"""
    jar, java = _robot_require()
    argv = [java, "-jar", jar, "diff"]
    if catalog:
        argv += ["--left-catalog", catalog, "--right-catalog", catalog]
    argv += ["--left", left, "--right", right]
    res = {"argv": argv, "report": "", "err": "", "exit": None, "timed_out": False,
           "identity": _robot_identity(jar, java)}
    try:
        p = subprocess.run(argv, capture_output=True, text=True, timeout=ROBOT_TIMEOUT)
        res.update(report=p.stdout or "", err=p.stderr or "", exit=p.returncode)
    except subprocess.TimeoutExpired as e:
        res.update(report=(e.stdout or ""), err=(e.stderr or ""), exit=None, timed_out=True)
    return res


def _diff_lines(report):
    """ROBOT plain 格式里「这一侧多出来的公理」行（`+ …` / `- …`）。"""
    return [l.strip() for l in str(report or "").splitlines()
            if l.startswith("+ ") or l.startswith("- ")]


def _robot_calibrate(ctx, src, catalog):
    """**基准校验**（brief #446 的那条实测，做成机检）：让 ROBOT 自己把原文件读→写一遍。

    为什么要它：`robot diff --left 原文件 --right 我们的产物` 隐含一个前提 ——「原文件本身是
    OWL API 的**不动点**」。实测这个前提**并非对每份样本都成立**：`annotations.owl` 里
    `hasPart`/`Impeller` 只在 restriction 里出现（隐式 IRI、无 Declaration），ROBOT 自己往返一次
    也会多出同样那 2 条 `Declaration`。也就是说，那份文件不是「Protégé 会写出的样子」
    （真 Protégé 会把 signature 里的实体全部声明出来）；拿它当「必须 identical」的目标，
    会让我们为一个**裁判自己也做不到**的目标担责任。

    返回 `(往返产物路径 或 None, 说明)`。写出的文件落在 `<root>/work/` 里（扩展名与原文件相同，
    ROBOT 按扩展名选序列化）。
    """
    jar, java = _robot_require()
    ext = os.path.splitext(src)[1] or ".owl"
    out = os.path.join(ctx.work, "robot-baseline" + ext)
    argv = [java, "-jar", jar, "convert"]
    if catalog:
        argv += ["--catalog", catalog]
    argv += ["-i", src, "-o", out]
    try:
        p = subprocess.run(argv, capture_output=True, text=True, timeout=ROBOT_TIMEOUT)
    except subprocess.TimeoutExpired:
        return None, "robot convert 超时（%ds）" % ROBOT_TIMEOUT
    if p.returncode != 0 or not os.path.isfile(out):
        return None, "robot convert 退出码 %s：%s" % (
            p.returncode, _short(((p.stderr or "").strip() or "（stderr 空）"), 200))
    return out, ""


def chk_robot_diff_identical(ctx, step, rec, left_tpl, right_tpl, imports_csv="", src_fmt=""):
    """AC-29c 的核心：`robot diff` 的裁定必须是 `Ontologies are identical`。

    判据**只能**是这句裁定（brief #448），不能是退出码 —— 实测 ROBOT 1.9.11 在「两份不同」
    时退出码**也是 0**（差异写在报文里）。用退出码会把每份本体都判绿，且报告上完全看不出。

    空输出 / 裁判自己失败（exit≠0）/ 超时 一律 **FAIL**，不是「一致」，也不是 NOT-RUN：
    这几种都是「跑到了但没拿到合格裁定」。真正的 NOT-RUN 只有一种 —— 裁判本身不在
    （jar 或 java 缺失，`MissingJudge` 上抛）。

    ## 不等时的唯一出路：**基准校准**（不是一个优先级更低的「宽容」分支，而是同一个判据）
    「与原文件 identical」隐含前提「原文件是 OWL API 的不动点」。前提不成立时（裁判自己往返
    也写不回去），目标就不是「与一份裁判都写不回的文件逐公理相同」，而是「**与 OWL API 自己
    写出的结果逐公理相同**」。三个条件缺一不可，少一个就是**放宽**：
      ① 原文件 ≠ 我们的产物（确实不等，不是白拿一个绿）；
      ② 原文件 ≠ 裁判自己往返的产物（前提真的不成立；否则就是真差异，必须红）；
      ③ 我们的产物 ≡ 裁判自己往返的产物（**逐公理相同**，不是「差得不多」）。
    ③ 是本分支的分量：`#33` 属性种类误判（OWL API 写出的是 ObjectPropertyDomain）、`#34` 凭空
    多出的 `HasKey` 都不可能通过它 —— 因为裁判往返不会凭空生成那两条。三条都进 detail，
    校准路径自曝（下一轮的人不用读源码就能看出这条绿是怎么来的）。
    """
    left, right = ctx.expand(left_tpl), ctx.expand(right_tpl)
    for p in (left, right):
        if not os.path.isfile(p):
            return False, "%s 不存在（前序 export 没产出）" % p
    catalog, err = _robot_catalog(ctx, left, src_fmt, imports_csv)
    if err:
        return False, err
    r = _robot_diff(left, right, catalog)
    ident = r["identity"] + (" ｜ catalog=%s" % os.path.basename(catalog) if catalog else "")
    if r["timed_out"]:
        return False, "robot diff 超时（%ds 无裁定）—— 挂死不等于「一致」｜ %s" % (ROBOT_TIMEOUT, ident)
    report = (r["report"] or "").strip()
    if r["exit"] != 0:
        return False, ("robot diff 退出码 %s（裁判自己失败了，不是「一致」）：%s ｜ %s" % (
            r["exit"], _short((r["err"] or "").strip(), 300) or "（stderr 空）", ident))
    if not report:
        return False, "robot diff 零输出（空对空不算 identical，也不许当成一致）｜ %s" % ident
    ok = (report == ROBOT_IDENTICAL)
    if ok:
        return True, "裁定=%s ｜ %s" % (report, ident)
    diffs = _diff_lines(report)
    mine = "OWL 语义层不等：原文件 vs 产物 %d 条差异公理 ｜ 裁定=%s" % (
        len(diffs), _short(report.replace("\n", " "), 420))
    rt, why = _robot_calibrate(ctx, left, catalog)
    if rt is None:
        return False, "%s ｜ 基准校准失败（%s）—— 前提未验证就不许判绿 ｜ %s" % (mine, why, ident)
    rb = _robot_diff(left, rt, catalog)
    base_report = (rb["report"] or "").strip()
    if rb["exit"] != 0 or not base_report:
        return False, "%s ｜ 基准校准没拿到裁定（exit=%s）｜ %s" % (mine, rb["exit"], ident)
    if base_report == ROBOT_IDENTICAL:
        return False, ("%s ｜ **裁判自己往返原文件是 identical** ⇒ 原文件是 OWL API 的不动点，"
                       "差异在我们这侧，不许拿校准洗白 ｜ %s" % (mine, ident))
    rc = _robot_diff(rt, right, catalog)
    virt_report = (rc["report"] or "").strip()
    if rc["exit"] != 0 or not virt_report:
        return False, "%s ｜ 与裁判往返比对没拿到裁定（exit=%s）｜ %s" % (mine, rc["exit"], ident)
    if virt_report != ROBOT_IDENTICAL:
        return False, ("%s ｜ 裁判自己往返原文件也写不回去（%d 条差异），但**我们的产物与裁判往返的"
                       "产物也不等**（%d 条）—— 差异在我们这侧 ｜ 与往返比：%s ｜ %s" % (
                           mine, len(_diff_lines(base_report)), len(_diff_lines(virt_report)),
                           _short(virt_report.replace("\n", " "), 420), ident))
    return True, ("裁定=与**裁判自己往返的产物** identical（目标已校准：原文件本身不是 OWL API 的"
                  "不动点）｜ 原文件 vs 产物 %d 条差异 = 裁判自己往返也多的那 %d 条 %s ｜ "
                  "与往返逐公理相同 ｜ %s ｜ 边界：本条证明「与 OWL API 写出的一致」，"
                  "不证明「原文件可逐公理复现」（那份样本判别本身写不回去）" % (
                      len(diffs), len(_diff_lines(base_report)),
                      _short(_diff_lines(base_report), 300), ident))


def chk_robot_diff_detects_difference(ctx, step, rec, left_tpl, right_tpl, imports_csv="",
                                      src_fmt=""):
    """**自证能红**（brief #448 第 4 条）：喂一对**已知不同**的样本，裁判必须报出差异。

    没有这一步，`robot_diff_identical` 可能是个恒真谓词（裁判不会/没在读文件），而报告上它
    永远是绿的。所以本判据要求：裁定**不是** `identical`，且报文里至少有一条 `+`/`-` 公理行 ——
    「报了差异」必须落实成一条具体公理，不接受「不同」四个字。
    """
    left, right = ctx.expand(left_tpl), ctx.expand(right_tpl)
    for p in (left, right):
        if not os.path.isfile(p):
            return False, "%s 不存在（自证样本必须在 fixtures 里）" % p
    catalog, err = _robot_catalog(ctx, left, src_fmt, imports_csv)
    if err:
        return False, err
    r = _robot_diff(left, right, catalog)
    ident = r["identity"]
    if r["timed_out"]:
        return False, "robot diff 超时（%ds）—— 挂死不能证明「会红」｜ %s" % (ROBOT_TIMEOUT, ident)
    if r["exit"] != 0:
        return False, ("robot diff 退出码 %s（裁判自己失败，证明不了判据会红）：%s ｜ %s" % (
            r["exit"], _short((r["err"] or "").strip(), 300), ident))
    report = (r["report"] or "").strip()
    if not report:
        return False, "robot diff 零输出 —— 什么都报不出，不能证明「会红」｜ %s" % ident
    if report == ROBOT_IDENTICAL:
        return False, ("喂进去的是**已知不同**的样本，裁判却说 identical ⇒ 核心判据是恒真谓词"
                       "（它会把每份本体都判绿）｜ %s" % ident)
    diffs = _diff_lines(report)
    if not diffs:
        return False, "裁判报了非 identical，但报文里没有一条 +/- 公理行：%s ｜ %s" % (
            _short(report, 300), ident)
    return True, ("已知不同的一对样本 ⇒ 报出 %d 条差异公理（核心判据因此会红）｜ 例=%s ｜ %s" % (
        len(diffs), _short(diffs[0], 200), ident))


# ─────────────────── AC-35 `onto watch --emit` 现场监视（brief #455）───────────────────
# 零 JS 实时渲染的核心：Markdown 靠**编辑器监听文件**、HTML 靠**浏览器 meta refresh** —— 两者都
# 只要求一件事：**模型变了就把 SVG 文件重写掉**。所以本条判的不是「推送到了没有」，而是四个
# **文件事实**：① 变了要写 ② 没变**不打开文件写**（不是「写了同样内容」）③ 写的时候原子
# （读者从不看到 0 字节/半截）④ manifest 与文件 sha256 对应。判据只读 emit 目录里的产物，
# 不读实现源码、不读内部状态（读了就会照着实现写判据，假绿就是这么来的）。
WATCH_MANIFEST = "manifest.json"
WATCH_FIRST_EMIT_TIMEOUT = 25.0   # 首次 emit 的等待上限（秒）；超时 = 「没观测到」，不是「没问题」
WATCH_CHANGE_TIMEOUT = 25.0       # 改模型后等重写的上限（秒）
WATCH_READ_BUDGET = 3.0           # S4 原子性观测窗口（秒）
WATCH_MIN_READS = 60              # 窗口内至少要读到的次数（观测不足 ⇒ 不判通过）
WATCH_MIN_FLIPS = 2               # 窗口内至少要制造的重写次数（没压力 ⇒ 证明不了原子性）


class WatchAbort(Exception):
    """采集阶段就得出三态（**不是异常，是结论**）：把 ok/detail 带出 try/finally。

    为什么不直接 `return`：进程必须在 `finally` 里收尸（不留孤儿）。用异常穿过去，
    三态结论一个字都不会因为要清理进程而丢掉。
    """

    def __init__(self, ok, detail):
        Exception.__init__(self, detail)
        self.ok = ok
        self.detail = detail


def _watch_abs(ctx, tpl):
    """`{rel}/emit` → 绝对路径（--root 之内）；`{work}/x` 本来就是绝对路径，原样返回。

    argv 里用相对 `--root` 的形式（R4：verdict 里不得出现本机绝对路径），
    判据读文件用绝对路径（cwd 是 REPO，相对路径会指到别处）。
    """
    raw = ctx.expand(tpl)
    return raw if os.path.isabs(raw) else os.path.join(ctx.root, raw)


def _watch_argv(ctx, emit_rel, views_csv, interval_ms, once, src_rel):
    argv = ["--root", ctx.root_rel, "watch", "--emit", ctx.expand(emit_rel),
            "--views", views_csv, "--interval", str(interval_ms)]
    if once:
        argv.append("--once")
    argv.append(ctx.expand(src_rel))
    return argv


def _watch_spawn(ctx, argv):
    """起 watch。stdout/stderr **落文件而不是 PIPE**：长运行命令若不停输出，PIPE 缓冲区写满会把
    它自己阻塞住 —— 那时判据观测到的「没写文件」是**管道阻塞**造成的，不是「未变零写入」。
    """
    env = dict(os.environ)
    env.setdefault("NO_COLOR", "1")
    held = {}
    for key, name in (("out", "watch.stdout"), ("err", "watch.stderr")):
        path = os.path.join(ctx.root, name)
        held[key] = (path, open(path, "w+", encoding="utf-8", errors="replace"))
    p = subprocess.Popen([ctx.binary] + argv, cwd=REPO, stdout=held["out"][1],
                         stderr=held["err"][1], text=True, env=env)
    p._acc_streams = held
    return p


def _watch_collect(p):
    """收尸：terminate → wait → kill。**绝不留下孤儿 watch 进程**（它会继续改文件，污染下一组）。"""
    if p.poll() is None:
        try:
            p.terminate()
        except OSError:
            pass
        try:
            p.wait(timeout=5)
        except subprocess.TimeoutExpired:
            try:
                p.kill()
            except OSError:
                pass
            try:
                p.wait(timeout=5)
            except subprocess.TimeoutExpired:
                pass
    out = err = ""
    for key in ("out", "err"):
        held = getattr(p, "_acc_streams", {}).get(key)
        if not held:
            continue
        path, fh = held
        try:
            fh.flush()
            fh.close()
        except Exception:
            pass
        try:
            with open(path, encoding="utf-8", errors="replace") as g:
                text = g.read()
        except OSError:
            text = ""
        if key == "out":
            out = text
        else:
            err = text
    return p.returncode, out, err


def _watch_died(ctx, argv, rc, out, err):
    """watch 在观测中途退出：**命令面缺**（NOT-RUN）与**跑到了但行为不对**（FAIL）分开。"""
    rec = Rec(argv, REPO, rc, out, err)
    if rc == 2 and looks_unsupported(rec, argv):
        raise NotRun("命令面不支持：onto watch（exit=2 用法错误）—— brief #454 的 `watch` 未上岗，"
                     "不折算 PASS")
    raise WatchAbort(False, "watch 在观测中途退出（exit=%s）：%s"
                            % (rc, _short((err or "").strip() or "（stderr 空）", 300)))


def _watch_manifest(emit_dir):
    p = os.path.join(emit_dir, WATCH_MANIFEST)
    if not os.path.isfile(p):
        return None, p, "缺 %s（emit 没写 manifest）" % WATCH_MANIFEST
    try:
        with open(p, encoding="utf-8") as f:
            obj = json.load(f)
    except Exception as e:
        return None, p, "%s 不可解析：%s: %s" % (WATCH_MANIFEST, type(e).__name__, e)
    if not isinstance(obj, dict):
        return None, p, "%s 顶层不是对象（%s）" % (WATCH_MANIFEST, type(obj).__name__)
    return obj, p, ""


def _watch_keys_unordered(obj, path=""):
    """brief #454 第 3 条「键有序」：递归判每层键是否按字典序（对格式不敏感，只判顺序）。"""
    bad = []
    if isinstance(obj, dict):
        ks = list(obj.keys())
        if ks != sorted(ks):
            bad.append(path or "<root>")
        for k in ks:
            bad.extend(_watch_keys_unordered(obj[k], ("%s.%s" % (path, k)) if path else k))
    elif isinstance(obj, list):
        for i, v in enumerate(obj):
            bad.extend(_watch_keys_unordered(v, "%s[%d]" % (path, i)))
    return bad


def _watch_two_contents(ctx, base_tpl, alt_tpl):
    """读**仓库里的两份样本**（只读，不会被前面的步骤改过），并要求两份内容真的不同。

    为什么不用「work/ 里当前的源文件」当基线：S2/S4 前面的步骤会把它换成改后版本，
    于是「基线」与「改后」变成同一份内容 ⇒ 交替写入不再改变模型 ⇒ 改写压力为零而判据全绿
    （实测踩过：S4 因此假绿一次）。样本必须来自**不可变**的一侧。
    """
    out = []
    for tpl in (base_tpl, alt_tpl):
        p = _watch_abs(ctx, tpl)
        if not os.path.isfile(p):
            return None, None, "缺样本 %s（fixtures 未就位）" % os.path.basename(p)
        with open(p, "rb") as f:
            out.append(f.read())
    if out[0] == out[1]:
        return None, None, ("两份样本内容相同（%s / %s）⇒ 本步的改写压力为空，判据会是空对空的绿；"
                            "判 FAIL 而不是 PASS" % (os.path.basename(base_tpl), os.path.basename(alt_tpl)))
    return out[0], out[1], ""


def _watch_snapshot(emit_dir, views):
    """<view>.svg 与 manifest 的 (sha256, bytes, mtime_ns)。

    mtime 用**纳秒**：秒级粒度会把「同一秒内重写了」看成「没写」—— 那正好把 S3 判成假绿。
    """
    snap = {}
    for name in ["%s.svg" % v for v in views] + [WATCH_MANIFEST]:
        p = os.path.join(emit_dir, name)
        if not os.path.isfile(p):
            snap[name] = None
            continue
        st = os.stat(p)
        snap[name] = {"sha": sha256_file(p), "bytes": st.st_size, "mtime_ns": st.st_mtime_ns}
    return snap


def _watch_wait_first_emit(ctx, p, argv, emit_dir, views):
    """等第一次 emit：manifest 在、三个视图的 SVG 都在且非空。

    超时判 **FAIL（观测不足）而不是 PASS**：S3「零写入」在一个从来没写过的实现上**天生绿**，
    所以「先证明它会写」是 ③ 的前置条件，不是可选的锦上添花。
    """
    deadline = time.time() + WATCH_FIRST_EMIT_TIMEOUT
    while time.time() < deadline:
        if p.poll() is not None:
            rc, out, err = _watch_collect(p)
            _watch_died(ctx, argv, rc, out, err)
        obj, _mp, _why = _watch_manifest(emit_dir)
        if obj is not None and all(
                os.path.isfile(os.path.join(emit_dir, "%s.svg" % v))
                and os.path.getsize(os.path.join(emit_dir, "%s.svg" % v)) > 0 for v in views):
            return obj
        time.sleep(0.02)
    raise WatchAbort(False, "%.0fs 内没有第一次 emit（模型在场却没有 SVG+manifest）—— "
                            "「没观测到」不是「没问题」" % WATCH_FIRST_EMIT_TIMEOUT)


def chk_watch_emit_manifest(ctx, step, rec, emit_rel, views_csv):
    """**S1**：`--once` 一次 emit 的产物必须自洽（brief #455 第 1 条 + #454 第 3 条）。

    判四件事：
      ① `views` 集合与请求**完全相同**（少一个 = 漏视图；多一个 = 请求面没被遵守）；
      ② `views.<v>.sha256` == `<v>.svg` 的**实际** sha256、`bytes` == 实际字节数、
        `file` 指向该视图（三者任一不对，manifest 就不是「对应物」而是装饰）；
      ③ `model.hash` 非空 —— 模型身份必须是**内容 hash**，不是时间戳（否则两次 emit 不逐字节相同）；
      ④ 键有序 + 无时间戳/UUID/PID/绝对路径（同一模型两次 emit 必须逐字节相同）。
    """
    emit_dir = _watch_abs(ctx, emit_rel)
    views = [v.strip() for v in (views_csv or "").split(",") if v.strip()]
    obj, mp, why = _watch_manifest(emit_dir)
    if obj is None:
        return False, why
    items, ok = [], True
    mv = obj.get("views")
    if not isinstance(mv, dict):
        return False, "%s 里没有 views 对象（实际键: %s）" % (WATCH_MANIFEST, sorted(obj))
    if set(mv) != set(views):
        ok = False
        items.append("views 集合不符：manifest=%s 请求=%s" % (sorted(mv), sorted(views)))
    for v in views:
        e = mv.get(v) if isinstance(mv.get(v), dict) else {}
        f = os.path.join(emit_dir, "%s.svg" % v)
        if not os.path.isfile(f):
            ok = False
            items.append("缺 %s.svg" % v)
            continue
        real_sha, real_bytes = sha256_file(f), os.path.getsize(f)
        name = os.path.basename(str(e.get("file") or ""))
        if name != "%s.svg" % v:
            ok = False
            items.append("%s.file=%r 不是 %s.svg" % (v, e.get("file"), v))
        if e.get("sha256") != real_sha:
            ok = False
            items.append("%s.sha256=%r ≠ 文件实际 %s…" % (v, _short(str(e.get("sha256")), 24),
                                                        real_sha[:12]))
        elif e.get("bytes") != real_bytes:
            ok = False
            items.append("%s.bytes=%r ≠ 实测 %d" % (v, e.get("bytes"), real_bytes))
        else:
            items.append("%s.svg sha256=%s… bytes=%d 与 manifest 一致" % (v, real_sha[:12], real_bytes))
    model = obj.get("model") if isinstance(obj.get("model"), dict) else {}
    h = model.get("hash")
    if not (isinstance(h, str) and len(h) >= 8):
        ok = False
        items.append("model.hash 缺失/过短（%r）—— 模型身份必须是内容 hash，不是时间戳" % (h,))
    else:
        items.append("model.hash=%s…" % h[:12])
    for key in ("onto_version", "model_format"):
        if not (isinstance(obj.get(key), str) and obj.get(key).strip()):
            ok = False
            items.append("缺 %s（brief #454 第 3 条要求 manifest 带版本与格式）" % key)
    bad = _watch_keys_unordered(obj)
    if bad:
        ok = False
        items.append("键未按字典序：%s" % _short(bad))
    text = open(mp, encoding="utf-8", errors="replace").read()
    hits = ["%s=%r" % (nm, m.group(0)) for nm, pat in FORBIDDEN_OUTPUT for m in [pat.search(text)] if m]
    if REPO in text:
        hits.append("含仓库绝对路径")
    if hits:
        ok = False
        items.append("manifest 不得含时间戳/UUID/PID/绝对路径：%s" % _short(hits))
    return ok, " ｜ ".join(items)


def chk_watch_rewrites_on_change(ctx, step, rec, src_tpl, base_fx_tpl, alt_fx_tpl, emit_rel,
                                 views_csv, interval_ms):
    """**S2 变化才写**：后台起 watch → 换掉被监视模型 → **每个**视图的 SVG sha256 与
    `manifest.model.hash` 都必须变（brief #455 第 1 条）。

    为什么「每个视图」而不是「至少一个」：只要求一个，一个**只更新 instance 的实现**就能绿，
    而 schema/impact 视图会一直是旧的 —— 用户看到的图就是错的。样本已保证三层都真的变
    （见 cases/ac35.py 的「样本为什么这么配」），所以这里收紧不会造成假红。
    """
    emit_dir, src = _watch_abs(ctx, emit_rel), _watch_abs(ctx, src_tpl)
    views = [v.strip() for v in (views_csv or "").split(",") if v.strip()]
    if not os.path.isfile(src):
        return False, "缺被监视模型 %s（fixtures 未就位）" % os.path.basename(src)
    base_bytes, alt_bytes, why = _watch_two_contents(ctx, base_fx_tpl, alt_fx_tpl)
    if why:
        return False, why
    shutil.rmtree(emit_dir, ignore_errors=True)
    # **从已知的基线内容起跑**：前面步骤可能已经把这个路径换成了改后版本，靠「当前内容」当基线
    # 会让本步在「两份内容相同」时变成空对空（实测踩过：S4 因此假绿过一次）。
    with open(src, "wb") as f:
        f.write(base_bytes)
    argv = _watch_argv(ctx, emit_rel, views_csv, interval_ms, False, src_tpl)
    proc = _watch_spawn(ctx, argv)
    try:
        first = _watch_wait_first_emit(ctx, proc, argv, emit_dir, views)
        before = _watch_snapshot(emit_dir, views)
        before_hash = str((first.get("model") or {}).get("hash") or "")
        with open(src, "wb") as f:                    # 改模型：同一个路径换内容 ⇒ 真的「模型变了」
            f.write(alt_bytes)
        t0, changed, now_hash = time.time(), [], ""
        while time.time() - t0 < WATCH_CHANGE_TIMEOUT:
            obj, _mp, _why = _watch_manifest(emit_dir)
            after = _watch_snapshot(emit_dir, views)
            now_hash = str(((obj or {}).get("model") or {}).get("hash") or "")
            changed = [v for v in views
                       if (before.get("%s.svg" % v) or {}).get("sha")
                       and (after.get("%s.svg" % v) or {}).get("sha")
                       and after["%s.svg" % v]["sha"] != before["%s.svg" % v]["sha"]]
            if now_hash and now_hash != before_hash and len(changed) == len(views):
                # detail 里**不写耗时**：R4 要求两次运行的 verdict 逐字节相同，而「多少毫秒内
                # 重写的」每次都不一样。写进去就是把不确定的数字混进结论里。
                return True, ("interval=%dms ｜ 改模型后 %d 个视图全部重写（%s）｜ "
                              "model.hash %s… → %s…" % (
                                  interval_ms, len(views),
                                  ", ".join("%s %s…→%s…" % (v, before["%s.svg" % v]["sha"][:8],
                                                            after["%s.svg" % v]["sha"][:8])
                                            for v in views), before_hash[:12], now_hash[:12]))
            if proc.poll() is not None:
                rc, out, err = _watch_collect(proc)
                _watch_died(ctx, argv, rc, out, err)
            time.sleep(0.02)
        return False, ("改模型后 %.0fs 内没有按规格重写：未变的视图=%s ｜ model.hash %s… → %r"
                       "（判据要求**每个**视图 sha256 都变、model.hash 也变）" % (
                           WATCH_CHANGE_TIMEOUT, [v for v in views if v not in changed],
                           before_hash[:12], now_hash))
    except WatchAbort as e:
        return e.ok, e.detail
    finally:
        _watch_collect(proc)


def chk_watch_zero_write(ctx, step, rec, src_tpl, emit_rel, views_csv, interval_ms):
    """**S3 未变零写入（最关键的一条）**：模型不动、等 ≥2 个 interval ⇒ 三个 SVG 与 manifest
    的 **mtime_ns 全部一字不变**（brief #455 第 2 条反向 + #454 第 4 条）。

    为什么不用 sha256 代替：重写同样内容 sha256 也不变，但**编辑器仍会无意义刷新、git 仍会脏** ——
    brief 原文要求的是「不打开文件写」，mtime 是它唯一诚实的文件层代理。
    为什么不用秒级 mtime：秒级粒度会把「同一秒内重写了」看成「没写」⇒ 判据假绿。
    为什么先要求「第一次 emit 已发生」：否则「什么都不做」的实现天生满足零写入。
    """
    emit_dir, src = _watch_abs(ctx, emit_rel), _watch_abs(ctx, src_tpl)
    views = [v.strip() for v in (views_csv or "").split(",") if v.strip()]
    if not os.path.isfile(src):
        return False, "缺样本 %s（fixtures 未就位）" % os.path.basename(src)
    shutil.rmtree(emit_dir, ignore_errors=True)
    argv = _watch_argv(ctx, emit_rel, views_csv, interval_ms, False, src_tpl)
    proc = _watch_spawn(ctx, argv)
    try:
        _watch_wait_first_emit(ctx, proc, argv, emit_dir, views)   # 先证明「它会写」
        before = _watch_snapshot(emit_dir, views)
        wait_s = max(2.0 * interval_ms / 1000.0 + 0.35, 0.7)        # ≥2 个 interval + 调度余量
        time.sleep(wait_s)
        after = _watch_snapshot(emit_dir, views)
        alive = proc.poll() is None
        names = ["%s.svg" % v for v in views] + [WATCH_MANIFEST]
        moved = [n for n in names if (before.get(n) or {}).get("mtime_ns") is not None
                 and (after.get(n) or {}).get("mtime_ns") != before[n]["mtime_ns"]]
        lost = [n for n in names if before.get(n) and not after.get(n)]
        rewrote = [n for n in names if before.get(n) and after.get(n)
                   and after[n]["sha"] != before[n]["sha"]]
        if moved or lost or rewrote:
            return False, ("模型未变，%.0fms（≥2 个 interval=%dms）内目标文件仍被写入："
                           "mtime 变了 %s ｜ 消失 %s ｜ 内容变了 %s —— 「写了同样内容」同样算违背"
                           "（编辑器会白刷新、git 会脏）" % (wait_s * 1000.0, interval_ms,
                                                       _short(moved), _short(lost), _short(rewrote)))
        if not alive:
            return False, ("watch 在静默期自己退出了 ⇒ 「零写入」不是它的行为（观测对象没了，"
                           "不能算过）")
        # 不把 mtime_ns 实测值写进 detail：那是一个每次都变的数字，写进去就破坏了 R4 的
        # 「两次运行逐字节相同」（结论要能逐字节复现，证据是「全部不变」这个断言本身）。
        return True, ("模型未变，%.0fms（≥2 interval=%dms）内 %d 个目标文件 mtime_ns 全部一字未变"
                      "（writes=0；静默前已观测到首次 emit）" % (
                          wait_s * 1000.0, interval_ms, len(names)))
    except WatchAbort as e:
        return e.ok, e.detail
    finally:
        _watch_collect(proc)


def chk_watch_atomic_reads(ctx, step, rec, src_tpl, base_fx_tpl, alt_fx_tpl, emit_rel,
                           views_csv, interval_ms):
    """**S4 原子性**：watch 运行期间（并**制造改写压力**：交替替换模型）反复读 SVG，
    每次都不得是 0 字节、不得截断（brief #455 第 3 条 + #454 第 2 条）。

    判定用**便宜的字节事实**：空文件 / 不以 `</svg>` 结尾（截断）/ 不以 `<` 开头。
    为什么要制造改写压力：不改模型时读到的都是同一个好文件，「永不半截」证明不了任何事。
    为什么观测不足判 FAIL：`reads`/`flips` 不够时循环是空转的，它的绿是空对空的绿。
    """
    emit_dir, src = _watch_abs(ctx, emit_rel), _watch_abs(ctx, src_tpl)
    views = [v.strip() for v in (views_csv or "").split(",") if v.strip()]
    if not os.path.isfile(src):
        return False, "缺被监视模型 %s（fixtures 未就位）" % os.path.basename(src)
    base_bytes, alt_bytes, why = _watch_two_contents(ctx, base_fx_tpl, alt_fx_tpl)
    if why:
        return False, why
    shutil.rmtree(emit_dir, ignore_errors=True)
    with open(src, "wb") as f:            # 同样从已知基线起跑（见 chk_watch_rewrites_on_change）
        f.write(base_bytes)
    argv = _watch_argv(ctx, emit_rel, views_csv, interval_ms, False, src_tpl)
    proc = _watch_spawn(ctx, argv)
    reads, bad, flips, cur = 0, [], 0, base_bytes
    try:
        _watch_wait_first_emit(ctx, proc, argv, emit_dir, views)
        deadline = time.time() + WATCH_READ_BUDGET
        last_flip = time.time()
        flip_every = max(3.0 * interval_ms / 1000.0, 0.2)
        while time.time() < deadline:
            for v in views:
                f = os.path.join(emit_dir, "%s.svg" % v)
                try:
                    with open(f, "rb") as fh:
                        b = fh.read()
                except FileNotFoundError:
                    # 原子 rename 的路径**永远存在**；不存在说明实现是「先删后写」（读者看到空洞）。
                    bad.append("%s.svg 不存在（rename 之间出现空窗）" % v)
                    continue
                except OSError as e:
                    bad.append("%s.svg 读失败 %s" % (v, type(e).__name__))
                    continue
                reads += 1
                # 违规描述**不带每次都会变的数字**（字节数/次数）：R4 要求两次运行的 verdict
                # 逐字节相同。定性种类（0 字节 / 半截 / 不存在 / 不可解析）已经足够定位缺陷。
                if len(b) == 0:
                    bad.append("%s.svg 读到 0 字节" % v)
                elif not b.rstrip().endswith(b"</svg>"):
                    bad.append("%s.svg 读到半截（结尾不是 </svg>）" % v)
                elif not b.lstrip().startswith(b"<"):
                    bad.append("%s.svg 不是 XML 开头" % v)
            now = time.time()
            if now - last_flip >= flip_every:
                cur = alt_bytes if cur is base_bytes else base_bytes
                with open(src, "wb") as f:
                    f.write(cur)
                flips += 1
                last_flip = now
            if proc.poll() is not None:
                rc, out, err = _watch_collect(proc)
                _watch_died(ctx, argv, rc, out, err)
            time.sleep(0.004)
        # 收尾：交付的文件必须良构（能过标准 XML 解析器），证明「最后一版不是半截」。
        for v in views:
            f = os.path.join(emit_dir, "%s.svg" % v)
            try:
                ET.parse(f)
            except Exception as e:
                bad.append("%s.svg 收尾时不可解析：%s: %s" % (v, type(e).__name__, e))
    except WatchAbort as e:
        return e.ok, e.detail
    finally:
        _watch_collect(proc)
    if bad:
        # 只报**去重后的违规种类**（顺序按首次出现）：种类集合是确定的，次数每次不同。
        kinds, seen = [], set()
        for b in bad:
            if b not in seen:
                seen.add(b)
                kinds.append(b)
        return False, ("观测到非原子写（窗口 %.1fs、间隔 %dms）：%s"
                       % (WATCH_READ_BUDGET, interval_ms, _short(kinds, 300)))
    if reads < WATCH_MIN_READS:
        return False, ("观测不足：%.1fs 窗口内读取次数没到 %d 次 —— 空转的绿不算过"
                       % (WATCH_READ_BUDGET, WATCH_MIN_READS))
    if flips < WATCH_MIN_FLIPS:
        return False, ("观测不足：窗口内制造的改写压力不到 %d 次 —— 没有改写就证明不了原子性"
                       % WATCH_MIN_FLIPS)
    return True, ("窗口 %.1fs（interval=%dms）内反复读三个 SVG、并持续制造改写压力：无 0 字节、"
                  "无半截、无缺失；收尾时三个 SVG 均过 XML 解析"
                  % (WATCH_READ_BUDGET, interval_ms))


CHECKS = {
    "code_present": chk_code_present,
    "code_absent": chk_code_absent,
    "all_codes_known": chk_all_codes_known,
    "no_internal": chk_no_internal,
    "diag_field": chk_diag_field,
    "diag_count_at_least": chk_diag_count_at_least,
    "diag_count_eq": chk_diag_count_eq,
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
    # ── P1（brief #213）新增判据 ──
    "data_field": chk_data_field,
    "no_error_diagnostics": chk_no_error_diagnostics,
    "file_absent": chk_file_absent,
    "sha_equal": chk_sha_equal,
    "xml_parses": chk_xml_parses,
    "file_text_clean": chk_file_text_clean,
    "file_matches": chk_file_matches,
    "rows_segments": chk_rows_segments,
    "rows_relations": chk_rows_relations,
    "rows_sorted": chk_rows_sorted,
    "sql_ddl_safe": chk_sql_ddl_safe,
    "bench_under": chk_bench_under,
    "mcp_tools": chk_mcp_tools,
    # ── AC-30 双入口同源（brief #319）──
    "mcp_owl_toolset": chk_mcp_owl_toolset,
    "format_probe_rejects_unknown": chk_format_probe_rejects_unknown,
    "format_parity": chk_format_parity,
    # ── AC-18 适配器契约（brief #437）──
    "adapter_surface": chk_adapter_surface,
    "adapter_identity": chk_adapter_identity,
    "diag_triples_equal": chk_diag_triples_equal,
    "envelope_keys_equal": chk_envelope_keys_equal,
    "diag_subjects_nonempty": chk_diag_subjects_nonempty,
    "mcp_budget": chk_mcp_budget,
    "mcp_envelopes": chk_mcp_envelopes,
    "mcp_alive": chk_mcp_alive,
    "list_objects_have_fields": chk_list_objects_have_fields,
    "list_objects_field_in": chk_list_objects_field_in,
    "render_covers": chk_render_covers,
    # ── 新增（brief #266）约束谓词 AC-19/20/21：message 的稳定 token + error 级码集合 ──
    "diag_message": chk_diag_message,
    "error_codes_subset_of": chk_error_codes_subset_of,
    # ── P2（brief #354）标准互操作与 OWL 2：JSON 用 JSON 解析器 / RDF 用 rdflib ──
    "json_at": chk_json_at,
    "jsonld_context_declares": chk_jsonld_context_declares,
    "jsonld_expands_absolute": chk_jsonld_expands_absolute,
    "jsonld_node_field": chk_jsonld_node_field,
    "text_lacks": chk_text_lacks,
    "data_text_has": chk_data_text_has,
    "envelope_no_keys": chk_envelope_no_keys,
    "rdf_isomorphic": chk_rdf_isomorphic,
    "rdf_covers": chk_rdf_covers,
    "rdf_iris_valid": chk_rdf_iris_valid,
    "owl_counts_equal": chk_owl_counts_equal,
    # ── AC-29b Protégé 基准（L0 可读 / L1 往返保真 / L2 结构等价；L3/L4 不承诺）──
    "l0_readable": chk_l0_readable,
    "named_structures_cover": chk_named_structures_cover,
    "rdf_preserves": chk_rdf_preserves,
    "owl_structure_complete": chk_owl_structure,
    "owl_restrictions_match": chk_owl_restrictions,
    "not_promised": chk_not_promised,
    "sha_differs": chk_sha_differs,
    "text_has": chk_text_has,
    "data_list_text_has": chk_data_list_text_has,
    "stdout_stable": chk_stdout_stable,
    "sql_executes": chk_sql_executes,
    "rdf_no_predicates": chk_rdf_no_predicates,
    "rdf_roundtrip": chk_rdf_roundtrip,
    # ── AC-29c：OWL 语义层互等（裁判 = ROBOT 1.9.11 / OWL API 4.5.29）──
    "robot_diff_identical": chk_robot_diff_identical,
    "robot_diff_detects_difference": chk_robot_diff_detects_difference,
    # ── AC-35 `watch --emit` 现场监视（brief #455）：判四个文件事实 ──
    "watch_emit_manifest": chk_watch_emit_manifest,
    "watch_rewrites_on_change": chk_watch_rewrites_on_change,
    "watch_zero_write": chk_watch_zero_write,
    "watch_atomic_reads": chk_watch_atomic_reads,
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
        # 步骤级「已观测到某事实」登记（`requires_flags` 用它做前置门）：
        # 例：AC-31/S10「回滚后与事务前相同」必须先看到「事务中的编辑真的改了模型」，
        # 否则那条断言在一件事都没发生时会变成**空对空**的绿。
        self.flags = set()
        self.emitted_codes = []
        self.records = []
        self.bench = {}        # 步骤 id → {wall_ms, exit, ...}（AC-14 基准记录）
        self.case_mod = None   # 当前用例模块（读 BENCH_MD_GROUPS）
        self.warnings = []     # 本轮用例的醒目告警（超限已声明）；每条用例跑完挂到结果上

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
    # 上游产物缺席时不得拿「文件不存在」去判红：那是**未观测到**（上游 NOT-RUN / 入口未实现），
    # 不是「输出与规格不符」。AC-29/AC-31/AC-32 的判据面全在产物上，必须先要求产物在场。
    for req in step.get("requires_files") or []:
        p = ctx.expand(req)
        if not os.path.isfile(p):
            raise NotRun("前序产物未产出：%s（上游步骤 NOT-RUN 或入口未实现）" % os.path.basename(p))
    for flag in step.get("requires_flags") or []:
        if flag not in (ctx.flags or set()):
            raise NotRun("前序步骤没有观测到 %r（上游 NOT-RUN 或未实现）—— 本步的断言会变成空对空"
                         % flag)
    need = step.get("needs_cmd")
    if isinstance(need, dict):
        # 带理由的形态：`{"name": "adapter", "why": "..."}`。`why` 只用于把「为何无入口」说清楚，
        # 判定条件一字不变（命令面不存在 ⇒ NOT-RUN，不折算 PASS）。
        if not ctx.cmd_available(need.get("name") or ""):
            raise NotRun("命令面不支持：%s（%s）" % (need.get("name"),
                                                need.get("why") or "03 §2.1 未见入口"))
    elif need and not ctx.cmd_available(need):
        raise NotRun("命令面不支持：%s（03 §2.1 未见入口）" % need)
    # 「不存在」类断言只能被**被测实现**弄成红：上一轮遗留的残留文件会把它假红
    # （与 AC-08/S3·S4 同一课，只是这次残留撞在 target/ 而不是二进制）。
    # 先清声明的观测面再跑命令：清完还会出现 ⇒ 确实是它写的。
    for target in step.get("clean") or []:
        p = ctx.expand(target)
        if os.path.isdir(p):
            shutil.rmtree(p, ignore_errors=True)
        elif os.path.exists(p):
            try:
                os.remove(p)
            except OSError:
                pass
    # 生成式样本（AC-14 基准规模）：由本检查器确定性生成到 --root 之内，不入仓库。
    if step.get("generate"):
        return _run_generate(ctx, step)
    # 逐格式探针（AC-30 格式面）：一个步骤跑 N+1 条命令，用**退出码**取证「认不认」。
    if step.get("probe_formats"):
        return _probe_formats(ctx, step, rerun)
    # 适配器探针（AC-18）：一个步骤跑「默认 + 每个规格取值 + 一个规格外名字」，
    # 一次取齐**退出码 / 产物字节 / 诊断三元组**。
    if step.get("probe_adapters"):
        return _probe_adapters(ctx, step, rerun)
    # MCP 是 stdio 长连接：没有「一条命令一个退出码」，改成会话探针，汇总成合成信封。
    if step.get("mcp"):
        rec = mcp_session(ctx, step)
        if not rerun:
            ctx.records.append(rec)
            ctx.emitted_codes.extend(diag_codes(rec.envelope or {}))
        return rec
    # 纯判定步（无 argv / 无 mcp / 无 generate）：只跑 checks，**不起进程**。
    # 否则 `onto --root <root>` 这种没有子命令的调用返回 exit=2，会被误判成
    # "输出与规格不符"——AC-29/S3-S4 就是这么假红的（判据本身没问题）。
    if not step.get("argv"):
        rec = Rec([], REPO, None, "", "")
        if not rerun:
            ctx.records.append(rec)
        return rec
    # 裁决 14：--root 显式传入（03 §1.1 全局参数），绝不让"cwd 默认值"参与判定。
    # 用相对 REPO 的形式传，verdict 里就不会出现本机绝对路径（R4 跨机器可比）。
    argv = ["--root", ctx.root_rel] + resolve_argv(ctx, step)
    cwd = ctx.work if step.get("cwd") == "work" else os.path.join(REPO, step.get("cwd") or ".")
    binary, wrapped = ctx.binary, argv
    if step.get("sandbox_net") == "deny":
        # AC-13 的「断网」：不靠口头声明，用 OS 沙箱真禁网。环境不支持 ⇒ NOT-RUN（不折算 PASS）。
        sb = "/usr/bin/sandbox-exec"
        if not (os.path.isfile(sb) and os.access(sb, os.X_OK)):
            raise NotRun("本机没有 /usr/bin/sandbox-exec，无法在断网沙箱里取证")
        binary = sb
        wrapped = ["-p", "(version 1)(allow default)(deny network*)", ctx.binary] + argv
    # 基准步（声明了 "bench"）取 **best-of-2**：墙钟阈值在机器负载下会抖动，
    # 单次取样会把同一份代码报成"性能退化"（假红）。取两次里快的那次只消除噪声，
    # **目标值一个字没动**；失败不重试——重试只用于压噪声，不用于掩盖错误。
    rounds = 2 if step.get("bench") else 1
    rec = None
    for _ in range(rounds):
        t0 = time.time()
        cand = run_cmd(binary, wrapped, cwd)
        cand.wall_ms = (time.time() - t0) * 1000.0
        if rec is None or (cand.exit == 0 and rec.exit != 0) or (
                cand.exit == rec.exit and (cand.wall_ms or 0) < (rec.wall_ms or 0)):
            rec = cand
        if cand.exit != 0:
            break
    if looks_unsupported(rec, argv):
        raise NotRun("命令面不支持：onto %s 返回用法错误（exit=2）" % " ".join(argv))
    if not rerun:
        ctx.records.append(rec)
        ctx.emitted_codes.extend(diag_codes(rec.envelope or {}))
    return rec


# ── 确定性规模样本生成（AC-14） ──
# 只写进 <root>/work/，不入仓库；内容只由参数决定（无时间/随机/绝对路径）。
def _gen_layered_dsl(path, stations, devices, alarms, raises_total):
    if devices <= 0 or alarms <= 0 or stations <= 0:
        raise ValueError("规模参数必须为正")
    per, extra = divmod(raises_total, devices)
    if per + (1 if extra else 0) > alarms:
        raise ValueError("raises 边数超过可分配的报警节点数（会产生重复引用）")
    out = ["// AC-14 基准规模样本（由 tools/acceptance 确定性生成，不入仓库）",
           "namespace pv", "",
           "type Station {", "  code: string! @key", "  name: string!", "}", "",
           "type Device {", "  sn: string! @key", "  station: Station!",
           "  alarms: [Alarm]?", "}", "",
           "type Alarm {", "  code: string! @key", "  level: int!", "}", "",
           "relation located_at: Device -> Station { src: 1..1, dst: 0..* }",
           "relation raises: Device -> Alarm { src: 0..*, dst: 0..* }", ""]
    for i in range(stations):
        out.append('entity S%05d: Station { code = "S-%05d" name = "station-%05d" }'
                   % (i, i, i))
    for i in range(alarms):
        out.append('entity A%05d: Alarm { code = "A-%05d" level = %d }' % (i, i, i % 5))
    for i in range(devices):
        k = per + (1 if i < extra else 0)
        refs = ", ".join("A%05d" % (((i * (per + 1)) + j) % alarms) for j in range(k))
        out.append('entity D%05d: Device { sn = "D-%05d" station = S%05d alarms = [%s] }'
                   % (i, i, i % stations, refs))
    with open(path, "w", encoding="utf-8") as f:
        f.write("\n".join(out) + "\n")
    return {"nodes": stations + devices + alarms,
            "edges": devices + raises_total,
            "bytes": os.path.getsize(path)}


def _probe_formats(ctx, step, rerun):
    """逐格式跑一次，用**退出码**取证（03 §2.3：0=成功，2=用法错误）。

    判据里不许自己维护一份「支持的格式清单」：那是抄写规格（04 §一 第 6 条）。
    `probe_formats.argv` 里的 `{f}` 每个格式替换一次；`extra` 是**文档里没有**的格式，
    用来挡住「什么都认」—— 只判「文档里的都认」会被一个永远返回 0 的实现全绿。

    合成信封里放的是**观测记录**（每个格式的退出码与报文），不是被测实现的新输出。
    """
    spec = step["probe_formats"]
    prop, doc = load_owl_format_spec()
    want = doc if (spec.get("formats") or "@spec").strip() == "@spec" else [
        s.strip() for s in str(spec["formats"]).split(",") if s.strip()]
    extra = [str(s).strip() for s in (spec.get("extra") or []) if str(s).strip()]
    tpl = list(spec["argv"])
    results = []
    for f in list(want) + extra:
        argv = ["--root", ctx.root_rel] + [ctx.expand(a.replace("{f}", f)) for a in tpl]
        rec = run_cmd(ctx.binary, argv, os.path.join(REPO, step.get("cwd") or "."))
        codes = diag_codes(rec.envelope or {})
        if not rerun:
            ctx.emitted_codes.extend(codes)
        results.append({"format": f, "documented": f in doc, "exit": rec.exit,
                        "diagnostic_codes": codes,
                        "note": _short(((rec.stderr or "") + (rec.stdout or "")).strip(), 160)})
    accepted = [r["format"] for r in results if r["documented"] and r["exit"] == 0]
    unknown_accepted = [r["format"] for r in results if not r["documented"] and r["exit"] == 0]
    env = {"ok": not unknown_accepted,
           "data": {"format_prop": prop, "documented": list(doc), "accepted": accepted,
                    "unknown_accepted": unknown_accepted, "results": results},
           "diagnostics": [],
           "meta": {"tool": "onto", "harness": "acceptance-format-probe"}}
    out = Rec(["probe_formats"], REPO, 0, json.dumps(env, ensure_ascii=False), "")
    if not rerun:
        ctx.records.append(out)
    return out


def _probe_adapters(ctx, step, rerun):
    """按规格反解的 `--adapter` 取值域逐个跑**同一条**导出，一次取齐三件证据。

    一个取值 = 一条真进程，记下：退出码 / 产物 sha256 与字节数 / 诊断三元组 / 报文。
    共跑 N+2 条：默认（不加 flag，05 §Q-22 说是 file）+ 规格里的每个取值 + 一个规格外的名字。

    为什么不写成普通 argv 步骤：写成 argv 就得在用例里把 `stub` 抄一遍 —— 而那是**规格**的
    取值域（05 ?-22）。抄一份的后果是规格换形状时判据不变而假红/假绿。
    """
    spec = step["probe_adapters"]
    flag, values, declared_in = load_adapter_spec(spec.get("spec_sources"))
    unknown = str(spec.get("unknown") or "").strip()
    base_tpl = spec.get("baseline")
    base = {"path": (ctx.expand(base_tpl) if base_tpl else ""), "sha": None, "bytes": None}
    if base["path"] and os.path.isfile(base["path"]):
        base["sha"] = sha256_file(base["path"])
        base["bytes"] = os.path.getsize(base["path"])

    cwd = os.path.join(REPO, step.get("cwd") or ".")
    runs = [(DEFAULT_ADAPTER_LABEL, None, True)]
    runs += [(v, v, True) for v in values]
    if unknown:
        runs.append((unknown, unknown, False))

    results = []
    for label, value, documented in runs:
        tpl = spec["argv"] if value is not None else (spec.get("default_argv") or [])
        argv = ["--root", ctx.root_rel] + [ctx.expand(a.replace("{v}", value or "")) for a in tpl]
        rec = run_cmd(ctx.binary, argv, cwd)
        out_path = ""
        for i, a in enumerate(argv):
            if a == "--out" and i + 1 < len(argv):
                out_path = argv[i + 1]
        # argv 里的路径是**相对 --root** 的（03 §1.1），而 --root 相对 REPO（裁决 14）；
        # 直接拿相对路径判 isfile 会拿 REPO 当基准，产物在那里当然不存在（假红）。
        if out_path and not os.path.isabs(out_path):
            out_path = os.path.join(ctx.root, out_path)
        sha, size = None, None
        if out_path and os.path.isfile(out_path):
            sha, size = sha256_file(out_path), os.path.getsize(out_path)
        results.append({
            "adapter": label, "documented": documented, "exit": rec.exit,
            "sha": sha, "bytes": size,
            "triples": [t for t in (_triple(d) for d in (dig(rec.envelope or {}, "diagnostics") or [])) if t],
            "envelope": (None if rec.envelope is None else True),
            "message": _short(((rec.stderr or "") + "\n" + (rec.stdout or "")).strip(), 2000),
            "timed_out": bool(rec.timed_out),
        })
        if not rerun:
            ctx.emitted_codes.extend(diag_codes(rec.envelope or {}))

    env = {"ok": True,
           "data": {"flag": flag, "documented": list(values),
                    "declared_in": dict((k, list(v)) for k, v in declared_in.items()),
                    "unknown": unknown, "baseline": base, "results": results},
           "diagnostics": [],
           "meta": {"tool": "onto", "harness": "acceptance-adapter-probe"}}
    out = Rec(["probe_adapters"], REPO, 0, json.dumps(env, ensure_ascii=False), "")
    if not rerun:
        ctx.records.append(out)
    return out


SCALE_PRESETS = {
    # 04 §9.2：校验/查询 = 1 万节点/5 万边；渲染 = 2000 节点/5000 边（渲染层硬上限 2000/5000）。
    "scale-10k50k": dict(stations=1000, devices=3000, alarms=6000, raises_total=47000),
    "scale-2k5k": dict(stations=200, devices=600, alarms=1200, raises_total=4400),
}


def _run_generate(ctx, step):
    g = step["generate"]
    preset = SCALE_PRESETS.get(g.get("kind"))
    if preset is None:
        raise NotRun("未知生成式样本 kind=%r（已知: %s）" % (g.get("kind"), sorted(SCALE_PRESETS)))
    dest = ctx.expand(g.get("path") or "{work}/scale.onto")
    parent = os.path.dirname(dest)
    if parent and not os.path.isdir(parent):
        os.makedirs(parent)
    stats = _gen_layered_dsl(dest, **preset)
    env = {"ok": True, "data": dict(stats, path=os.path.relpath(dest, REPO)),
           "diagnostics": [], "meta": {"tool": "acceptance-generator"}}
    return Rec(["generate", g.get("kind")], REPO, 0, json.dumps(env, ensure_ascii=False), "")


def check_exit(step, rec):
    if not step.get("argv") and not step.get("mcp") and not step.get("generate"):
        return True, "本步是纯判定（不跑命令），退出码不适用"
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
    ctx.case_mod = mod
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
                if rec.wall_ms is not None:
                    sres["wall_ms"] = round(rec.wall_ms, 1)
                    ctx.bench[step["id"]] = {"wall_ms": rec.wall_ms, "exit": rec.exit,
                                             "cmd": rec.cmd_str()}
                if step.get("bench"):
                    ctx.bench[step["bench"]] = {"wall_ms": rec.wall_ms, "exit": rec.exit,
                                               "cmd": rec.cmd_str()}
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
                        # "$" = 整个信封（AC-30 要比两端的信封结构，播路径等于没捕）
                        val = (rec.envelope if p in ("$", "") else
                               dig(rec.envelope or {}, p))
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
        for m in re.findall(r"\b(eval|validate|lint|query|diff|merge|export|render|tx|mcp|spec|init|"
                            r"import|owl|watch)\b", blob):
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
    # 观测对象的身份与新鲜度：先定，再跑（结论要么归因到这份二进制，要么不出）
    ctx.binary_prov = binary_provenance(binary)
    stale, stale_detail = binary_staleness(binary)
    ctx.stale_binary = stale_detail
    ctx.binary_stale = stale
    ctx.binary_candidates = binary_candidates()
    ctx.source_newest = newest_source_mtime(src_root())
    mods = load_cases(only)
    if not mods:
        raise SystemExit("check: 没有匹配的用例（--case %s）" % ",".join(sorted(only)))
    mutation_note = apply_mutation(mods, mut)

    results = []
    for mod in mods:
        ctx.captures, ctx.sha, ctx.work, ctx.emitted_codes = {}, {}, None, []
        ctx.warnings = []
        # ctx.bench 跨用例累积（键带 AC 前缀，不会撞车）：AC-14 的记录要在全部用例跑完后落盘。
        try:
            r = run_case(mod, ctx)
        except Exception:
            r = {"ac": mod.AC, "title": getattr(mod, "TITLE", ""),
                 "spec": getattr(mod, "SPEC", ""), "steps": [],
                 "verdict": FAIL, "steps_err": traceback.format_exc()}
        r["warnings"] = list(ctx.warnings)
        results.append(r)

    # 旧产物不得出三态结论（见 binary_staleness）：把结果降为 NOT-RUN，原判保留在 verdict 里。
    results = apply_stale_gate(results, stale is True, stale_detail)
    # 覆盖率：规格里定义但没用例的 AC 必须现身（否则"删用例→报告更好看"）
    documented, ran_acs, missing_acs = inject_coverage_gap(results, frozenset(only))
    ctx.coverage = (documented, missing_acs)
    # 反向覆盖：用例里有的 AC，04 §三 里没定义 ⇒ 规格缺口（docs OWN）。
    # 它不改变任何 AC 的三态（不许拿它把 FAIL 洗成 NOT-RUN），只让「覆盖率 X/X」这句话不失真。
    ctx.undocumented = undocumented_cases(results, frozenset(only))

    counts = {PASS: 0, FAIL: 0, NOTRUN: 0}
    for r in results:
        counts[r["verdict"]] += 1

    if json_out:
        print(json.dumps({"binary": binary, "binary_provenance": ctx.binary_prov,
                          "binary_fresh": (None if stale is None else not stale),
                          "binary_fresh_detail": stale_detail,
                          "binary_profile": rebuild_hint(binary)[0] if binary else None,
                          "rebuild_hint": rebuild_hint(binary)[1] if binary else None,
                          "source_newest_mtime": ctx.source_newest[0] or None,
                          "source_newest_path": ctx.source_newest[1],
                          "binary_candidates": ctx.binary_candidates,
                          "selftest": selftest, "mutation": mutation_note,
                          "counts": {PASS: counts[PASS], FAIL: counts[FAIL], "NOT-RUN": counts[NOTRUN]},
                          "results": [{"ac": r["ac"], "verdict": r["verdict"], "steps": r["steps"],
                                       "original_verdict": r.get("original_verdict"),
                                       "warnings": r.get("warnings") or []}
                                      for r in results]},
                         ensure_ascii=False, indent=2))
    else:
        print_report(ctx, results, counts, mutation_note)

    if not selftest:
        write_verdicts(results, binary, ctx)
        write_bench(results, ctx)
    else:
        print("\n[SELFTEST-ONLY] 本次喂的是测试替身（%s）：上面的 PASS/FAIL 只用于证明判据会红/会绿，"
              "\n                  一律不可作为项目证据，verdict 文件未写入。" % STUB_MARKER)

    if counts[FAIL]:
        return 1
    if counts[NOTRUN]:
        return 4 if selftest else 3
    return 4 if selftest else 0


def documented_acs():
    """从 `04-验收与测试.md` §三 解析定义的全部 AC 编号。

    04 §一 第 6 条的衍生原则：**规格里列了的东西要解析，不要抄写**。
    抄写的后果就是"04 定义 32 条、报告只跑 21 条、剩下的连未观测都没有"。
    """
    path = os.path.join(REPO, "04-验收与测试.md")
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read()
    except OSError:
        return []
    acs, in_section = [], False
    for line in text.splitlines():
        if line.startswith("## 三、验收用例"):
            in_section = True
            continue
        if in_section and line.startswith("## "):
            break
        if not in_section:
            continue
        m = re.match(r"^\|\s*(AC-\d+[a-z]?)\s*\|", line)
        if m:
            acs.append(m.group(1))
    return sorted(set(acs))


def undocumented_cases(results, only=frozenset()):
    """反向覆盖：用例里有的 AC，`04 §三` 里**没定义** ⇒ 规格缺口（docs OWN）。

    与 [`inject_coverage_gap`] 对称，但方向相反：缺用例会让报告**更好看**（最危险的假绿）；
    多出用例不会让报告更好看，却会让「覆盖率: 规格 AC N 条 / 有用例 N 条」这句话**失真**——
    而那句话正是被人读成「规格被全覆盖」的那句（brief #448：AC-29c 先落地、04 §三 的行还未补）。

    刻意**不**改任何 AC 的三态：把一条已经判出 FAIL 的新用例记成 NOT-RUN，就是用红换绿。
    """
    if only:
        # 单条模式只跑被测项：全局缺口会污染「该条的三态」。
        return []
    documented = set(documented_acs())
    return sorted({r["ac"] for r in results} - documented)


def inject_coverage_gap(results, only=frozenset()):
    """把「04 定义了但没有用例」的 AC 以 NOT-RUN 注入结果。

    没有这一步，报告会写 `PASS=21 FAIL=0 NOT-RUN=0` 而规格有 32 条——
    **删掉一个用例文件，报告会变得更好看**。这是最危险的一类假绿。
    """
    documented = documented_acs()
    ran = {r["ac"] for r in results}
    if only:
        # 单条模式（--case）只跑被测项：把全局缺口也列出来会污染"该条的三态"。
        # 覆盖率是全局属性，只在全量跑时判定。
        return documented, ran, []
    missing = [ac for ac in documented if ac not in ran]
    for ac in missing:
        results.append({
            "ac": ac,
            "title": "（无用例）",
            "verdict": NOTRUN,
            "spec": "04 §三 定义了该 AC，但 tools/acceptance/cases/ 里没有对应用例",
            "steps": [{
                "id": ac + "/—",
                "cmd": None,
                "exit": None,
                "status": NOTRUN,
                "items": [{
                    "what": "case_exists()",
                    "ok": False,
                    "detail": "缺用例文件——**无用例 ≠ 通过**；补齐 cases/ 前该 AC 永远不算过",
                }],
            }],
            "warnings": [],
        })
    return documented, ran, missing


def print_report(ctx, results, counts, mutation_note):
    prov = getattr(ctx, "binary_prov", {}) or {}
    print("onto 独立验收检查器 · repo=%s" % REPO)
    print("binary : %s" % (ctx.binary or "（缺失 —— 本轮 onto-cli 未上岗）"))
    if prov.get("sha256"):
        print("指纹   : sha256=%s bytes=%s mtime=%s" % (
            prov["sha256"][:16] + "…", prov.get("bytes"), prov.get("mtime")))
    src_m, src_path = getattr(ctx, "source_newest", (0.0, None))
    print("源码   : 最新 mtime=%s (%s)" % (
        (time.strftime("%Y-%m-%dT%H:%M:%S", time.localtime(src_m)) if src_m else "扫不到"),
        (os.path.relpath(src_path, src_root()) if src_path else "?")))
    stale = getattr(ctx, "binary_stale", None)
    print("陈旧   : %s" % ("**是** ⇒ 本轮不产生三态结论（每条降 NOT-RUN，退出码 3）"
                          if stale is True else
                          ("否（二进制不早于源码）" if stale is False else "未判 —— 见下行归因")))
    print("归因   : %s" % (getattr(ctx, "stale_binary", "") or "（未判）"))
    for c in (getattr(ctx, "binary_candidates", None) or []):
        mark = {True: "陈旧", False: "新鲜", None: "未判"}[c["stale"]]
        print("候选   : target/%s/onto mtime=%s %s" % (c["profile"], c["mtime"] or "—", mark))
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
    warns = [(r["ac"], w) for r in results for w in (r.get("warnings") or [])]
    if warns:
        print("── 超限告警（已按 04 §9.2 声明 ⇒ 判 PASS，目标未改）" + "─" * 12)
        for ac, w in warns:
            print("   [%s] %s" % (ac, w))
        print("")
    print("── 汇总 " + "─" * 40)
    n_orig = [r for r in results if r.get("original_verdict")]
    if n_orig:
        print("⚠ 观测对象不归因：%s" % (getattr(ctx, "stale_binary", "") or ""))
        print("   上面每条原本的判定 = %s；本轮的结论一律降为 NOT-RUN（不予入账）。"
              % ", ".join("%s=%s" % (r["ac"], r["original_verdict"]) for r in n_orig))
        print("   在旧产物上继续看三态，就是把自己的结论建在一次没有发生的构建上。")
    print("PASS=%d  FAIL=%d  NOT-RUN=%d" % (counts[PASS], counts[FAIL], counts[NOTRUN]))
    groups = group_tally(results)
    print("分组三态（PASS/FAIL/NOT-RUN）: " + "  |  ".join(
        "%s %d/%d/%d" % (g, groups[g][0], groups[g][1], groups[g][2])
        for g in GROUP_ORDER if g in groups))
    documented, missing_acs = getattr(ctx, "coverage", ([], []))
    undoc = getattr(ctx, "undocumented", None) or []
    print("覆盖率: 规格 AC %d 条 / 有用例 %d 条 / 缺用例 %d 条%s" % (
        len(documented), len(documented) - len(missing_acs), len(missing_acs),
        ("  →  " + ", ".join(missing_acs)) if missing_acs else
        ("（规格侧无缺口，但另有 %d 条用例在规格里没定义 → %s）" % (len(undoc), ", ".join(undoc))
         if undoc else "（无缺口）")))
    if undoc:
        print("规格反向缺口: 用例 %s 在 `04-验收与测试.md §三` 里**没有定义**（docs OWN 待补）；"
              "这些用例**照常计三态**（不折算 NOT-RUN），但「覆盖率全等」这句话在补行前不成立。"
              % ", ".join(undoc))
    print("NOT-RUN 不计入 PASS。存在 NOT-RUN 时检查器以退出码 3 结束，不当通过。")
    if counts[FAIL]:
        print("结论: 存在 FAIL —— 不得通过。")
    elif counts[NOTRUN]:
        print("结论: 无 FAIL，但 %d 条未观测到（未触发 ≠ 通过）。" % counts[NOTRUN])
    else:
        acs = sorted(set(r["ac"] for r in results))
        print("结论: %d 条 AC 全部 PASS（P0 %d 条 + P1 %d 条 + 新增 %d 条 + P2 %d 条 + 未分组 %d 条），仍需 04 §十一 独立验收流程复跑。"
              % (len(acs), groups.get("P0", [0])[0], groups.get("P1", [0])[0],
                 groups.get("新增", [0])[0], groups.get("P2", [0])[0],
                 groups.get("未分组", [0])[0]))


def group_tally(results):
    """按 P0/P1/新增/未分组 统计三态。总数变绿不得掩盖单条失守（brief #266）。"""
    idx = {PASS: 0, FAIL: 1, NOTRUN: 2}
    out = {}
    for r in results:
        g = ("P0" if r["ac"] in P0_SET else
             "P1" if r["ac"] in P1_SET else
             "新增" if r["ac"] in NEW_SET else
             "P2" if r["ac"] in P2_SET else "未分组")
        row = out.setdefault(g, [0, 0, 0])
        row[idx[r["verdict"]]] += 1
    return out


def write_bench(results, ctx):
    """AC-14 的计时/内存记录。**唯一**显式声明为非确定性的产物：

    报告与 `org/verdicts/AC-*.json` 承诺两次运行逐字节相同（R4）；计时逐次不同，
    所以数字单独落盘到这个文件，不进报告、不进 verdict。判据文本（是否超限、超限理由）
    仍在 verdict 里，温度由这个文件提供。
    """
    bench = getattr(ctx, "bench", None) or {}
    acs = sorted(set(r["ac"] for r in results))
    for ac in acs:
        rows = dict((k, v) for k, v in bench.items() if re.match(r"^%s/S\d+$" % re.escape(ac), k))
        if not rows:
            continue
        path = os.path.join(VERDICTS_DIR, "%s.bench.json" % ac)
        payload = {
            "ac": ac,
            "binary": getattr(ctx, "binary", None),
            "note": "计时随机器负载逐次不同，故与 verdict 分开落盘；判据不读本文件。",
            "targets_ms": {"AC-14/S2": 2000, "AC-14/S3": 500, "AC-14/S5": 3000},
            "steps": [{"label": k, "wall_ms": round(v["wall_ms"], 1), "exit": v["exit"],
                       "cmd": v["cmd"]} for k, v in sorted(rows.items())],
        }
        with open(path, "w", encoding="utf-8") as f:
            json.dump(payload, f, ensure_ascii=False, indent=2)


def write_verdicts(results, binary, ctx=None):
    os.makedirs(VERDICTS_DIR, exist_ok=True)
    prov = getattr(ctx, "binary_prov", None) or {}
    for r in results:
        payload = {
            "ac": r["ac"], "verdict": r["verdict"], "title": r.get("title", ""),
            "spec": r.get("spec", ""), "binary": binary,
            # 观测对象的身份：同一份二进制不再是口头承诺（brief #319 的教训）
            "binary_sha256": prov.get("sha256"), "binary_bytes": prov.get("bytes"),
            "binary_mtime": prov.get("mtime"),
            "binary_fresh": getattr(ctx, "stale_binary", None),
            "steps": [{"id": s["id"], "cmd": s["cmd"], "exit": s["exit"], "status": s["status"],
                       "spec": s.get("spec", ""),
                       "evidence": [i for i in s["items"]]} for s in r["steps"]],
            "note": "NOT-RUN 绝对不折算 PASS；判据只认命令+退出码+输出（04 一、验收原则）。",
        }
        if r.get("original_verdict"):
            payload["original_verdict"] = r["original_verdict"]
            payload["downgrade_reason"] = r.get("stale_binary")
        path = os.path.join(VERDICTS_DIR, "%s.json" % r["ac"])
        with open(path, "w", encoding="utf-8") as f:
            json.dump(payload, f, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
