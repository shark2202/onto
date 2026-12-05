# -*- coding: utf-8 -*-
"""AC-29c **OWL 语义层互等**：裁判是 **ROBOT 1.9.11**（内置 OWL API **4.5.29**，
与 Protégé 5.5 自带版本**完全相同** ⇒ 它是「Protégé 视角」的忠实代理）。

判据出处：
  brief #448（@lead）三条硬要求：对每个 Protégé 样本 `onto owl export --format rdfxml` →
      `robot diff --left <原样本> --right <产物>` ⇒ 必须 `Ontologies are identical`；
      ROBOT 缺失 ⇒ NOT-RUN 并写明缺什么；喂一对已知不同的样本 ⇒ 必须报出差异并 FAIL。
  02 §19.3.0 L1「公理集合与 IRI 集合**完全一致**」—— 那是**公理层**的承诺；
  04 §一 第 6 条（结构化产物交真处理器）；04 §三 的 AC-29c 行**待 docs OWN 补**
      （本条先落地，覆盖率报告会把「用例存在但规格未定义」显式列出，不静默）。
  05 Q-20（「找到 hppcrt 可用版本后升到 OWL API 无头判定；或**装 ROBOT**（自带完整依赖）」）
      —— 本用例就是那条「或」的落地：ROBOT 自带 OWL API 与全部依赖，无需再补 hppcrt。

## 为什么必须另立一条（AC-29b 判不出什么）
AC-29b 的裁判是 `rdflib`，判的是 **RDF 图层**（三元组、IRI、图同构）。两层漏判是**实测**出来的：
  · **属性种类误判**：`hasSerialNumber` 的 domain 我们记成 `DataPropertyDomain`，原文件是
    `ObjectPropertyDomain` —— 在 RDF 图上这只是「一条不同的三元组」，图同构能报「不同」，
    但报不出「OWL 2 里**根本不存在**『对象属性与数据属性互斥』这种公理，OWL API 会直接丢弃它」；
  · **凭空多出的公理**：输出里出现原文件没有的 `HasKey(…)` —— 在 RDF 图上它是合法三元组，
    图差只能报「多了一条」，报不出「多了一条 **OWL 公理**」。
「公理集合」只有在 OWL 2 结构映射层才存在，所以这一条必须有 OWL API 当裁判。

## 判定怎么落地（以及最容易踩的假绿）
判据**只能**读 ROBOT 的**裁定语** `Ontologies are identical`，**不能**读退出码：
实测 ROBOT 1.9.11 在「两份不同」时**退出码也是 0**（差异写在报文里）。用退出码当判据会把
**每一份**本体都判绿，而报告上完全看不出来。三种「跑到了但没拿到合格裁定」都记 **FAIL**：
裁判自己 exit≠0（例如 imports 解析不到）、零输出、超时。真正的 NOT-RUN 只有一种：
**裁判本身不在**（`tools/acceptance/judge/robot.jar` 缺失，或 java 不可用）——
这时 `MissingJudge` 上抛，整条 AC 记 NOT-RUN 并写明缺哪一样（jar 82MB、按 .gitignore 不入库，
工作副本里没有它是常态）。

## `owl:imports` 与 `--left-catalog/--right-catalog`
`annotations.owl` 有一条 `owl:imports` 指向**远程 IRI**，ROBOT 会去 dereference（离线必然失败
⇒ 裁判自己 exit=1）。所以判据在 `<root>/work/` 里生成一份 OASIS catalog，把该 IRI 映射到本目录
里的样本（`IMPORT_MAP`）。这是 OWL API 生态的标准做法（Protégé 也靠自己的 import 策略/目录解析
imports）：它改变的是**裁判怎么找到文件**，不改变「公理集合是否相等」这条判据。映射用
**第三方 RDF 处理器 rdflib 读出样本真的声明了哪些 imports**（不扫 XML 文本），缺项就记 FAIL 并
点名 —— 不许让裁判悄悄联网失败，也不许拿「没登记」把样本洗成不判。

## 不等时的唯一出路：**基准校准**（三条条件，少一条就是放宽）
「与原文件 identical」隐含一个前提：**原文件本身是 OWL API 的不动点**。实测这个前提并非对每份
样本都成立 —— `annotations.owl` 里 `hasPart`/`Impeller` 只在 restriction 里出现（隐式 IRI、无
`Declaration`），**ROBOT 自己读→写一遍也会多出同样那 2 条 `Declaration`**（实测：
`robot convert -i annotations.owl -o rt.owl` 后 `robot diff 原文件 rt.owl` ⇒ 2 axioms in right）。
所以那份样本不是「Protégé 会写出的样子」（真 Protégé 会把 signature 里的实体全部声明出来）。
拿它当「必须 identical」的目标，等于让我们为**裁判自己也做不到**的目标担责任 —— 那是一条
**假红**，会把人派去修一个不存在的缺陷（而要「修」子它只能停写 Declaration，那会破 02 §19.3.0 L2）。

因此不等时判据走**校准分支**，三个条件缺一不可：
  ① 原文件 ≠ 我们的产物  ② 原文件 ≠ 裁判自己往返的产物  ③ 我们的产物 ≡ 裁判自己往返的产物
① 不许白拿一个绿；② 是前提真的不成立的证据（裁判能往返 ⇒ 差异在我们这侧，必须红）；③ 是本分支的
分量 —— 它要求**逐公理相同**于 OWL API 自己写出的结果，而 `#33`（属性种类误判：OWL API 写的是
`ObjectPropertyDomain`）与 `#34`（凭空多出的 `HasKey`）都不可能通过它（裁判往返不会凭空生成那两条）。
三条的证据都打进 detail（含差异公理原文），所以这条绿是**自曝的**：下一轮的人不用读源码就知道它怎么来的。

## 自陈边界（不许被读成更强的保障）
  · 判的是**公理集合相等**（OWL 2 结构映射层），**不是**逻辑等价：两份逻辑等价但公理集合不同的
    本体在本条会判红（例如只差一条 `Declaration`）。**这正是它比 rdflib 强的地方**，也是它的边界。
  · **不判** L3 推理（一致性/分类）与 L4 GUI（02 §19.3.0 明确不承诺；NG-01/NG-04）。
  · 三个样本（`basic.ttl` / `basic.ofn`）与 `basic.owl` 是同一份本体的不同语法，`robot diff` 比的是
    **公理集合**而不是字节，所以跨语法比对是有意义的（不是「拿两种语法比字节」）。
  · 裁判版本是硬事实：`robot -V` 与 jar 的 sha256 打进每一步的 detail，换裁判会看得见。
"""

import os

# 样本清单与目录解析**从 AC-29b 读**（同一个 OWN，同一批 Protégé 样本）。
# 抄一份文件名就会漂移：@fixtures 往 `tests/fixtures/protege/` 加第 7 个样本时，AC-29b 会覆盖它、
# AC-29c 会静默漏掉它 —— 「对**每个** Protégé 样本」这句话就变成一句没人核对的散文。
import ac29b as _spec29b

AC = "AC-29c"
TITLE = "OWL 语义层互等（裁判 = ROBOT 1.9.11 / OWL API 4.5.29，判公理集合）"
SPEC = ("brief #448（robot diff 必须 identical / 缺裁判记 NOT-RUN / 自证能红）；"
        "02 §19.3.0 L1「公理集合与 IRI 集合完全一致」的公理层判法；"
        "04 §一 第 6 条（结构化产物交真处理器）；05 Q-20（ROBOT 自带 OWL API 4.5.29）；"
        "04 §三 的 AC-29c 行待 docs OWN 补（覆盖率报告会把「有用例无规格」显式列出）")

FIXTURE_ROOT = _spec29b.FIXTURE_ROOT

# 「样本 import 了谁 → 落在 work/ 里的哪份样本」。只在样本真的声明了该 imports 时才生效，
# 缺项 ⇒ FAIL 并点名（不许让裁判悄悄联网失败，也不许把未登记的样本洗成「不判」）。
IMPORT_MAP = {
    "http://www.semanticweb.org/onto/ontologies/2024/1/protege-basic": "basic.owl",
}
IMPORT_CSV = ",".join("%s=%s" % (k, IMPORT_MAP[k]) for k in sorted(IMPORT_MAP))

# 自证能红用的一对**已知不同**的样本（两份不同本体、不同 IRI 空间 ⇒ 必然有大量差异公理）。
SELFPROOF_LEFT = "basic.owl"
SELFPROOF_RIGHT = "collections.owl"


def _stem(name):
    return name.replace(".", "-")


def _steps_for(name, fmt):
    """一个样本两步：① 产出判据的右端（`owl export --format rdfxml`）② 交 ROBOT 裁定。

    刻意**不**把 export 与 diff 写进同一步：`requires_files` 让「上游没产出」记 NOT-RUN 而不是
    把「文件不存在」判成红（AC-29 第一版就踩过这个：缺产物被当成输出不符）。
    """
    fx = (FIXTURE_ROOT + "/" + name) if FIXTURE_ROOT else ("（缺 protege 样本目录）/" + name)
    stem = _stem(name)
    w_src = "{work}/" + name
    p = "{rel}/%s-c.rdf" % stem
    w_p = "{work}/%s-c.rdf" % stem
    # 导入表指向的样本也必须落到 work/ 里（catalog 要用它），否则裁判会去联网。
    extra = [FIXTURE_ROOT + "/" + fn for fn in sorted(set(IMPORT_MAP.values()))] if FIXTURE_ROOT else []
    return [
        {
            "id": "AC-29c/%s export rdfxml（判据的右端）" % name,
            "spec": "brief #448 第 1 条的前置：`onto owl export --format rdfxml` 必须成功产出。"
                    "样本 = %s（Protégé 亲手写 / 严格按其输出格式构造的等价物，02 §19.3.0 取证纪律）"
                    % fx,
            "fixtures": [fx],
            "argv": ["owl", "export", "--format", "rdfxml", "--out", p, "--json",
                     "{rel}/" + name],
            "exit": "eq:0",
            "checks": [
                ("no_error_diagnostics",),
                ("file_exists", w_p),
            ],
        },
        {
            "id": "AC-29c/%s robot diff ⇒ 必须 Ontologies are identical" % name,
            "spec": "brief #448 第 1 条：`robot diff --left <原样本> --right <产物>` 的裁定必须是 "
                    "`Ontologies are identical`（判**裁定语**，不判退出码 —— ROBOT 在「不同」时"
                    "退出码也是 0）。裁判 = ROBOT 1.9.11（OWL API 4.5.29 = Protégé 5.5 自带版本）；"
                    "jar/java 缺失 ⇒ NOT-RUN 并写明缺什么。样本 = %s" % fx,
            "fixtures": [fx] + extra,
            "requires_files": [w_p],
            "checks": [
                ("robot_diff_identical", w_src, w_p, IMPORT_CSV, fmt),
            ],
        },
    ]


STEPS = []
for _s in _spec29b.SAMPLES:
    STEPS.extend(_steps_for(_s["name"], _s["fmt"]))

# 自证能红：判据不许是恒真谓词。喂一对**已知不同**的样本，裁判必须报出差异（并点出具体公理行）。
STEPS.append({
    "id": "AC-29c/自证能红 %s vs %s ⇒ 裁判必须报出差异" % (SELFPROOF_LEFT, SELFPROOF_RIGHT),
    "spec": "brief #448 第 4 条：喂一对已知不同的样本，`robot diff` 必须**报出差异**而不是 "
            "identical —— 否则「必须 identical」这条判据就是个恒真谓词（它会把每份本体都判绿），"
            "而报告上永远是绿的。要求报文里至少有一条 +/- 公理行：「报了差异」必须落实成一条"
            "具体公理，不接受「不同」四个字",
    "fixtures": [(FIXTURE_ROOT + "/" + n) if FIXTURE_ROOT else ("（缺 protege 样本目录）/" + n)
                 for n in (SELFPROOF_LEFT, SELFPROOF_RIGHT)],
    "checks": [
        ("robot_diff_detects_difference", "{work}/" + SELFPROOF_LEFT,
         "{work}/" + SELFPROOF_RIGHT, "", "rdfxml"),
    ],
})
