#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""ROBOT 的**测试替身**（只在自证里用；绝不参与真实取证）。

为什么需要它：AC-29c 的裁判是一个 82MB 的 jar + 一个 JVM，跑一次约 1–2 秒。要让
`run_selftest.sh` 端到端证明「这条判据会绿也会红」，就得能在**不装 ROBOT 的机器上**
把「裁定是 identical」和「裁定是差异」两种事实喂进去 —— 于是用这个脚本冒充 `java`：
`ONTO_ACCEPTANCE_JAVA=<本文件>`，`ONTO_ACCEPTANCE_ROBOT_JAR=<任意存在的文件>`。

它**冒充不到的地方**很重要（不许被读成「已验证 ROBOT 行为」）：
  · 不做 OWL 2 结构映射、不读公理；它只是在演「ROBOT 会说哪句话」。
  · 所以 selftest 的绿只证明「判据会读裁定语并按它判三态」，**不**证明「我们的导出让 OWL API 满意」。
    后者只有真 ROBOT 能说 —— 那是 `check.py --case AC-29c` 在生产跑法下的结论。

## 它怎么决定说哪句话（尽量贴 ROBOT 的可观测行为）
  · `-V` / `--version`            ⇒ `ROBOT version 1.9.11`
  · `diff --left L --right R`     ⇒
      - 任一文件不存在 ⇒ exit=1 + stderr（真 ROBOT 也是这样：加载失败就不是「一致」）
      - `ONTO_STUB_ROBOT_FORCE_DIFF=1` ⇒ 报差异（自证变红用）
      - `L` 与 `R` 内容相同 ⇒ `Ontologies are identical`
      - `R` 是**替身产物**（首行以 `stub ` 开头）⇒ `Ontologies are identical`
        （模拟「我们导出的那一侧与原文件等价」；AC-29c 的控制组需要这个）
      - 其他（两份不同的真本体，如 basic.owl vs collections.owl）⇒ 报差异，并给出 `+/-` 公理行
        （自证能红正是靠这一条：判据必须看见「已知不同的一对」被判成不同）
  · `convert -i L -o O`           ⇒ 把 L 字节复制到 O（除非 `ONTO_STUB_ROBOT_CONVERT_FROM=<f>`，
                                    那时写 f 的字节）。AC-29c 的**基准校准**要用它：
                                    「裁判自己往返原文件」到底 identical 不 identical，
                                    是两个完全不同的判定分支。
  · 其他子命令 ⇒ exit=1 + stderr（不做的事不要假装做了）

自证用的四个开关（生产跑法不设它们）：
  `ONTO_STUB_ROBOT_FORCE_DIFF=1`      ⇒ 永远报差异（测「每一个样本都不等」那一侧）
  `ONTO_STUB_ROBOT_EXIT=N`            ⇒ 用退出码 N 结束（测「裁判自己失败了」必须判红）
  `ONTO_STUB_ROBOT_REPORT_FILE=<f>`   ⇒ 报文原样输出该文件（测「子串匹配」「零输出」两条判据）
  `ONTO_STUB_ROBOT_CONVERT_FROM=<f>`  ⇒ convert 写出 f 的字节（测「目标校准」与「校准不能洗白」）
  `ONTO_STUB_ROBOT_STDERR=<text>`     ⇒ 往 stderr 写一段（与上面几个配合看 detail 可读性）
"""

import os
import sys

ITSELF = os.path.basename(__file__)
IDENTICAL = "Ontologies are identical"


def _arg(argv, flag):
    for i, a in enumerate(argv):
        if a == flag and i + 1 < len(argv):
            return argv[i + 1]
    return None


def _read(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError:
        return None


def main(argv):
    if any(a in ("-V", "--version") for a in argv):
        print("ROBOT version 1.9.11（测试替身 %s）" % ITSELF)
        return 0
    if "convert" in argv:
        src, dst = _arg(argv, "-i"), _arg(argv, "-o")
        if not src or not dst:
            sys.stderr.write("%s: convert 需要 -i 与 -o\n" % ITSELF)
            return 1
        blob = _read(os.environ.get("ONTO_STUB_ROBOT_CONVERT_FROM") or src)
        if blob is None:
            sys.stderr.write("Could not load ontology: <%s> Cause: 文件不存在\n" % src)
            return 1
        with open(dst, "wb") as f:
            f.write(blob)
        return 0
    if "diff" not in argv:
        sys.stderr.write("%s: 只实现了 diff（-V 也支持），收到 %s\n" % (ITSELF, argv))
        return 1
    left, right = _arg(argv, "--left"), _arg(argv, "--right")
    if not left or not right:
        sys.stderr.write("%s: diff 需要 --left 与 --right\n" % ITSELF)
        return 1
    lb, rb = _read(left), _read(right)
    for path, blob in ((left, lb), (right, rb)):
        if blob is None:
            sys.stderr.write("Could not load ontology: <%s> Cause: 文件不存在\n" % path)
            return 1
    if os.environ.get("ONTO_STUB_ROBOT_STDERR"):
        sys.stderr.write(os.environ["ONTO_STUB_ROBOT_STDERR"] + "\n")
    forced_exit = os.environ.get("ONTO_STUB_ROBOT_EXIT")
    if forced_exit:
        return int(forced_exit)
    rep = os.environ.get("ONTO_STUB_ROBOT_REPORT_FILE")
    if rep:
        blob = _read(rep)
        if blob is None:
            sys.stderr.write("Could not read report file: %s\n" % rep)
            return 1
        sys.stdout.write(blob.decode("utf-8", "replace"))
        return 0
    # 基准校准时**右端是裁判自己的产物**（`robot-baseline.<ext>`）：对它的比对不走 FORCE_DIFF
    # （逼差异的开关逼的是「我们那一侧」，不是裁判的往返），但仍**逐字节比**，
    # 否则「裁判自己写不回去」这个事实就演不出来了。
    forced = bool(os.environ.get("ONTO_STUB_ROBOT_FORCE_DIFF")) \
        and not os.path.basename(right).startswith("robot-baseline")
    if forced:
        print("0 axioms in left ontology but not in right ontology:\n")
        print("2 axioms in right ontology but not in left ontology:")
        print("+ Declaration(Class(<http://example.invalid#StubOnly>))")
        print("+ Declaration(ObjectProperty(<http://example.invalid#stubOnly>))")
        return 0            # 真 ROBOT 在「不同」时退出码也是 0（判据不许看退出码）
    if lb == rb or rb.startswith(b"stub "):
        print(IDENTICAL)
        return 0
    print("0 axioms in left ontology but not in right ontology:\n")
    print("1 axioms in right ontology but not in left ontology:")
    print("+ Declaration(Class(<http://example.invalid#FromStub>))")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
