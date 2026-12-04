# -*- coding: utf-8 -*-
"""AC-29b Protégé 基准：**Protégé 亲手写的** RDF/XML / Turtle / Functional 样本上的
L0 可读 / L1 往返保真 / L2 结构等价（02 §19.3.0 三级承诺）。

判据出处（只读规格，不读实现）：
  02 §19.3.0（唯一口径）五级承诺：
      L0 可读     —— 能读入并解出公理；**不可读结构必须报确定码并写明缺哪种**（不许崩溃、不许静默丢）
      L1 往返保真 —— 读→写→再读，公理集合与 IRI 集合完全一致；产物被第三方 RDF 处理器
                     **零警告**解析，且与**原文件**图同构
      L2 结构等价 —— `owl:Ontology` 头 + 四类声明齐全；restriction 逐条对上 OWL 2 RDF 映射；
                     **隐式 IRI 自动补 Declaration**
      L3 语义（推理）/ L4 GUI —— **明确不承诺**，不在「兼容」的词义里
  04 §三 AC-29b 四条：(1) 必须能读入（或明确报 NOT-RUN 并写明缺哪种结构，不许崩溃）
      (2) 隐式出现的 IRI 必须自动补 `Declaration`，否则「导入→导出→再导入」不自洽
      (3) 往返后公理集合与 IRI 集合一致
      (4) **禁止只测自己导出的文件**——那只是自洽，不是兼容
  02 §19.3.1 第 1/2/3/4/5/6 条（三元组、绝对 IRI、本体头、显式声明、restriction、空白节点）
  04 §一 第 6 条：RDF 交给 RDF 处理器 —— 全部判据由第三方 `rdflib` 当裁判，本用例没有一处正则。

## 被测样本从哪来（判据吃的是谁写的文件）
`FIXTURE_ROOT` 按优先级解析，并且**打印在每一步的 spec 里**（谁都能看出这一轮判的是哪份样本）：
  ① `tests/fixtures/protege/`（brief #384 / @fixtures 的 OWN：5 个 Protégé 风格样本，规范位置）
  ② `tools/acceptance/samples/protege/`（本目录，@acceptance 的 OWN，**判据自证用**的同一形状样本）
② 是兜底而不是替代：它在，AC-29b 立刻可判定（不必等 #384 合入）；① 一旦落地就自动接管。
两份都是**手写的 Protégé 格式**，不是 `onto owl export` 的产物 —— 04 AC-29b 第 4 条禁止的
是「只测自己导出的文件」，而这两个目录里没有一个字节来自我们的导出器。
缺样本 ⇒ `NOT-RUN`（`fixture 缺失`），不是 PASS 也不是 FAIL。

## L0 的三态怎么落（04 AC-29b 第 1 条允许「明确报 NOT-RUN」）
  · `exit=0` 且解出公理数 > 0                        ⇒ PASS
  · `exit=0` 但公理数 = 0 / 没有公理数字段            ⇒ **FAIL**（静默丢：读得动却什么都没解出）
  · 崩溃（退出码 3 / panic / 超时）                    ⇒ **FAIL**（崩溃不是「报码」）
  · `exit=1` + 03 §4 表内的码 + 报文**点名**缺哪种结构 ⇒ **NOT-RUN**（规格自留的边界）
  · 报码但报文没写缺哪种结构                          ⇒ **FAIL**
  · **基础样本**（basic.owl / basic.ttl / basic.ofn，只含 02 §19.3 已承诺的基础映射）被拒绝
                                                      ⇒ **FAIL**（那是退化，不是「新结构不支持」）
最后这条是防止「永远明确拒绝」把 AC-29b 永久钉在 NOT-RUN 上：没有它，NOT-RUN 会变成免死金牌。

## 自陈边界（不许被读成更强的保障）
  · **L3 推理 / L4 GUI 不判**：本用例没有一条断言涉及分类、一致性求解、图形编辑器
    （02 §19.3.0 明确不承诺；NG-01）。所以「AC-29b 绿」只说 L0~L2，**不说**「Protégé 里语义不丢」。
  · 裁判是 `rdflib 7.6`（RDF 层：零警告 / 图同构 / 结构映射）。OWL API 无头判定仍缺
    `com.carrotsearch:hppcrt`（05 Q-20）——**不许**把本用例绿读成「已通过 OWL API 验证」。
  · `basic.ofn` 是 Functional 样本，没有 RDF 原文件可比，因此它**不判** restriction 条数一致性
    （只判 restriction 逐条合法性）；其余四个样本都对着**原文件**判（04 AC-29b 第 4 条）。
  · L1 的「公理集合与 IRI 集合完全一致」用两把尺子：(a) 第三方 rdflib 对**原文件 ↔ 产物**做
    空白节点感知的图差（丢一条即红；多出的只许是补的 Declaration）；(b) 规范形式（Functional）
    读两圈的**逐字节相等** + `data.counts` 逐项相等（任何 IRI 或公理结构变化都会改字节）。
"""

AC = "AC-29b"
TITLE = "Protégé 基准（L0 可读 / L1 往返保真 / L2 结构等价；L3/L4 不承诺）"
SPEC = ("02 §19.3.0（L0/L1/L2 承诺，L3/L4 不承诺）、02 §19.3.1 第 1~6 条；"
        "04 §三 AC-29b 四条；04 §一 第 6 条（RDF 用 RDF 处理器）；05 Q-20（裁判 = rdflib 7.6）")

# L3/L4 的边界写成**机检字段**，不只写在散文里（chk_not_promised 会核对它）。
NOT_PROMISED = ["L3 语义（推理）", "L4 GUI"]

# 02 §19.3.1 第 3/4 条：本体头 + 四类声明
FOUR_KINDS = ",".join([
    "http://www.w3.org/2002/07/owl#Class",
    "http://www.w3.org/2002/07/owl#ObjectProperty",
    "http://www.w3.org/2002/07/owl#DatatypeProperty",
    "http://www.w3.org/2002/07/owl#NamedIndividual",
])

# 唯一允许多出来的东西（L1）：补的 Declaration（含隐式 IRI）与 02 §19.3.1 末尾声明过的 onto:* 注解。
ALLOWED_ADD_TYPES = ",".join([
    "http://www.w3.org/2002/07/owl#Ontology",
    "http://www.w3.org/2002/07/owl#Class",
    "http://www.w3.org/2002/07/owl#ObjectProperty",
    "http://www.w3.org/2002/07/owl#DatatypeProperty",
    "http://www.w3.org/2002/07/owl#AnnotationProperty",
    "http://www.w3.org/2002/07/owl#NamedIndividual",
    "http://www.w3.org/2000/01/rdf-schema#Datatype",
])
ALLOWED_ADD_PREDS = "urn:onto:vocab:span,urn:onto:vocab:key,urn:onto:vocab:kind"

# 我们的 `--format` 名 ↔ rdflib 的解析器名（两套词表不通用：rdflib 认 `xml`，不认 `rdfxml`）。
RDFLIB_FMT = {"rdfxml": "xml", "turtle": "turtle", "ntriples": "nt"}

# 公理/实体计数的比对口径（`owl import`/`owl export` 信封的 data.counts，03 §3.1）。
AXIOM_KEYS = ("axioms,classes,object_properties,data_properties,named_individuals,"
              "class_assertions,object_property_assertions,data_property_assertions,"
              "sub_class_of,disjoint_classes,annotation_assertions")

# ── 样本清单（① 规范位置 / ② 判据自证兜底，见模块文档）──
SAMPLES = [
    {"name": "basic.owl", "fmt": "rdfxml", "allow_refusal": "0", "structures": "",
     "rdf_orig": True, "min_restrictions": 0,
     "what": "类 / 对象属性 / 数据属性 / 个体 / 断言（基础 RDF/XML 映射）"},
    {"name": "collections.owl", "fmt": "rdfxml", "allow_refusal": "1",
     "structures": "Collection,intersectionOf,unionOf,oneOf,parseType,Restriction",
     "rdf_orig": True, "min_restrictions": 4,
     "what": "`rdf:parseType=\"Collection\"` 的 intersectionOf/unionOf/oneOf + 基数约束；"
             "`hasPart`/`Impeller` 只在 restriction 里出现（隐式 IRI）"},
    {"name": "annotations.owl", "fmt": "rdfxml", "allow_refusal": "1",
     "structures": "xml:base,nodeID,imports,rdf:ID",
     "rdf_orig": True, "min_restrictions": 1,
     "what": "`xml:base` 相对 IRI + `rdf:nodeID` 空白节点 + `owl:imports` + `rdfs:label/comment`"},
    {"name": "basic.ttl", "fmt": "turtle", "allow_refusal": "0", "structures": "",
     "rdf_orig": True, "min_restrictions": 0,
     "what": "同一份本体的 Turtle 形态（Protégé 也可存 .ttl）"},
    {"name": "basic.ofn", "fmt": "functional", "allow_refusal": "0", "structures": "",
     "rdf_orig": False, "min_restrictions": 0,
     "what": "同一份本体的 Functional Syntax 形态（无 RDF 原文件 ⇒ 不判 restriction 条数）"},
]


def _pick_fixture_root():
    """① 规范位置优先，② 判据自证目录兜底。返回**相对仓库根**的目录名（空 = 两份都缺）。"""
    import os
    here = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(
        os.path.abspath(__file__)))))
    for rel in ("tests/fixtures/protege", "tools/acceptance/samples/protege"):
        if os.path.isdir(os.path.join(here, rel)):
            return rel
    return ""


FIXTURE_ROOT = _pick_fixture_root()


def _stem(name):
    return name.replace(".", "-")


def _steps_for(s):
    """一个样本的 L0→L1→L2 全链（每一步的 spec 都写明判的是哪一份样本）。"""
    name, fmt = s["name"], s["fmt"]
    fx = (FIXTURE_ROOT + "/" + name) if FIXTURE_ROOT else ("（缺 protege 样本目录）/" + name)
    stem = _stem(name)
    src = "{rel}/" + name            # fixture 副本落在 work/ 里（argv 只用 --root 内的相对路径）
    m1, f1 = "{rel}/%s-m1.ofn" % stem, "{rel}/%s-f1.ofn" % stem
    m2, f2 = "{rel}/%s-m2.ofn" % stem, "{rel}/%s-f2.ofn" % stem
    p1, m3 = "{rel}/%s-p1.rdf" % stem, "{rel}/%s-m3.ofn" % stem
    # requires_files 用 {work}（绝对路径），argv 用 {rel}（相对 --root）。混用会把「前序产物」
    # 判成不存在 ⇒ 整条链假 NOT-RUN（本用例第一版就踩了这个坑）。
    w_m1, w_f1, w_p1, w_m2 = ("{work}/%s-m1.ofn" % stem, "{work}/%s-f1.ofn" % stem,
                              "{work}/%s-p1.rdf" % stem, "{work}/%s-m2.ofn" % stem)
    w_src = "{work}/" + name
    # 断言里的路径模板一律用 {work}（绝对）：`{rel}` 是相对 --root 的写法，只给 argv 用。
    # 反之 argv 不能用 {work}（--root 之外的绝对路径会被沙箱按 AC-13 正确拒绝）。
    out = [
        {
            "id": "AC-29b/L0-%s 可读（读不动必须报码 + 写明缺哪种结构）" % name,
            "spec": "02 §19.3.0 L0 + 04 AC-29b 第 1 条：`owl import --format %s` 解出公理数 > 0；"
                    "读不动时报 03 §4 的码并**点名**缺哪种结构 ⇒ NOT-RUN；崩溃/静默丢 ⇒ FAIL。"
                    "样本 = %s（%s）：%s" % (fmt, fx, FIXTURE_ROOT or "缺样本目录", s["what"]),
            "fixtures": [fx],
            "argv": ["owl", "import", "--format", fmt, "--out", m1, "--json", src],
            "exit": "any",
            "capture": {"hash_import": ["data.hash"]},
            "capture_json": {"counts_import": ["data.counts"]},
            "checks": [
                ("l0_readable", s["structures"], s["allow_refusal"]),
                ("no_internal",),
                ("all_codes_known",),
            ],
        },
        {
            "id": "AC-29b/L1-%s 规范形式第一圈（import → export functional）" % name,
            "spec": "02 §19.3.0 L1 的前置 + 02 §19.3「确定性序列化」：把同一模型写成规范形式，"
                    "才能用**逐字节相等**当「公理集合与 IRI 集合一致」的硬形式（第二个样本来源：%s）"
                    % (FIXTURE_ROOT or "缺样本目录"),
            "fixtures": [fx],
            "requires_files": [w_m1],
            "argv": ["owl", "export", "--format", "functional", "--out", f1, "--json", m1],
            "exit": "eq:0",
            "capture_json": {"counts_export": ["data.counts"]},
            "checks": [("no_error_diagnostics",)],
        },
        {
            "id": "AC-29b/L1-%s 再读（export → import）后公理/实体计数逐项相等" % name,
            "spec": "04 AC-29b 第 3 条：读→写→**再读**，公理集合与 IRI 集合完全一致。"
                    "计数逐项相等（归零/缺键都算不等）—— 02 §19.3.0 L1",
            "fixtures": [fx],
            "requires_files": [w_f1],
            "argv": ["owl", "import", "--format", "functional", "--out", m2, "--json", f1],
            "exit": "eq:0",
            "capture_json": {"counts_reimport": ["data.counts"]},
            "checks": [
                ("no_error_diagnostics",),
                ("owl_counts_equal", "counts_import", "counts_reimport", AXIOM_KEYS),
            ],
        },
        {
            "id": "AC-29b/L1-%s 规范形式第二圈：逐字节相等（IRI 集合一致的硬形式）" % name,
            "spec": "02 §19.3「公理按 (类型, 主语 IRI, 谓词 IRI, 对象) 排序、两次序列化逐字节相同」"
                    "⇒ 第二圈与第一圈**逐字节相同**即「同一公理集合 + 同一 IRI 集合」；"
                    "任何 IRI 变化都会改字节（02 §19.3.0 L1）",
            "fixtures": [fx],
            "requires_files": [w_m2],
            "argv": ["owl", "export", "--format", "functional", "--out", f2, "--json", m2],
            "exit": "eq:0",
            "capture_json": {"counts_export2": ["data.counts"]},
            "checks": [
                ("sha_equal", w_f1, "{work}/%s-f2.ofn" % stem),
                ("owl_counts_equal", "counts_reimport", "counts_export2", AXIOM_KEYS),
            ],
        },
        {
            "id": "AC-29b/L1-%s 产物 RDF/XML：rdflib 零警告 + 与原文件图同构" % name,
            "spec": "02 §19.3.0 L1 + 04 AC-29b 第 4 条：产物交给第三方 rdflib —— 解析**零警告**"
                    "（无非法 IRI），并与**原文件**（%s，不是我们的产物）做空白节点感知的图差："
                    "丢一条即红；多出的只许是补的 Declaration" % fx,
            "fixtures": [fx],
            "requires_files": [w_m1],
            "argv": ["owl", "export", "--format", "rdfxml", "--out", p1, "--json", m1],
            "exit": "eq:0",
            "checks": [
                ("file_exists", w_p1),
                ("rdf_iris_valid", w_p1, "xml"),
            ] + ([("rdf_preserves", w_src, RDFLIB_FMT[fmt], w_p1, "xml",
                   ALLOWED_ADD_TYPES, ALLOWED_ADD_PREDS)]
                 if s["rdf_orig"] else []),
        },
        {
            "id": "AC-29b/L1-%s 自洽：我们导出的 RDF/XML 再读回来必须零 error" % name,
            "spec": "04 AC-29b 第 2 条：隐式 IRI 补不上 Declaration 时，「导入→导出→再导入」在闭世界下"
                    "断裂（@lead 实测：再读回来报「IRI 被引用但未声明」）。所以再读必须 exit=0 且零 error，"
                    "计数与首次 import 逐项相等",
            "fixtures": [fx],
            "requires_files": [w_p1],
            "argv": ["owl", "import", "--format", "rdfxml", "--out", m3, "--json", p1],
            "exit": "eq:0",
            "capture_json": {"counts_reread": ["data.counts"]},
            "checks": [
                ("no_error_diagnostics",),
                ("owl_counts_equal", "counts_import", "counts_reread", AXIOM_KEYS),
            ],
        },
        {
            "id": "AC-29b/L2-%s 结构等价（本体头 + 四类声明 + 隐式 Declaration%s）"
                   % (name, "" if not s["rdf_orig"] else " + restriction 逐条对上映射"),
            "spec": "02 §19.3.0 L2 + 02 §19.3.1 第 3/4/5 条：产物必须有 `owl:Ontology` 头、四类声明齐全、"
                    "被 restriction 引用的 onProperty/填充类/断言主语**已声明**（隐式 IRI 自动补）；"
                    "restriction 逐条合法（onProperty + 恰好一个限定符）且条数与原文件一致。"
                    "L3 推理 / L4 GUI 按 02 §19.3.0 **不在承诺范围**，本步不判",
            "fixtures": [fx],
            "requires_files": [w_p1],
            "checks": [("owl_structure_complete", w_p1, "xml", FOUR_KINDS)]
                      + ([("owl_restrictions_match", w_p1, "xml", w_src, RDFLIB_FMT[fmt],
                            s["min_restrictions"])]
                         if s["rdf_orig"] else []),
        },
    ]
    return out


STEPS = []
for _s in SAMPLES:
    STEPS.extend(_steps_for(_s))

# L2 之后补一步：把「不判 L3/L4」变成**可机检**的声明（不是散文里的承诺）。
STEPS.append({
    "id": "AC-29b/边界 L3-L4 不判（按 02 §19.3.0 不在承诺范围）",
    "spec": "02 §19.3.0 五级：L3 语义（推理）/ L4 GUI **明确不承诺**，不在「兼容」的词义里。"
            "本步核对用例自己的 NOT_PROMISED 台账 —— 边界写在字段里，才不会被下一轮的人"
            "把「AC-29b 绿」读成「Protégé 里语义不丢 / 有画布编辑器」",
    "checks": [("not_promised", "L3 语义（推理）|L4 GUI")],
})
