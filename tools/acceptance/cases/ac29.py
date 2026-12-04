# -*- coding: utf-8 -*-
"""AC-29 Protégé / OWL API 兼容：判定者是**第三方 RDF 处理器 `rdflib`**，不是我们自己的 importer。

判据出处（只读规格，不读实现）：
  04 §三 AC-29：一份 P0 本体 → `onto owl export --format rdfxml` 与 `--format turtle`，判定者是
               **第三方 RDF 处理器 `rdflib`**；期望五条：
               (1) 两个产物都能被 `rdflib` 解析且**零警告**（无无效 IRI）；
               (2) 产物中**不出现** `example.com`/`example.org`/`onto.example`；
               (3) 关系是**三元组**（`S P O`）而不是带 `onto:from`/`onto:to` 的节点；
               (4) 两种序列化**图同构**（`rdflib.compare.isomorphic`）；
               (5) 经 rdflib 序列化再回读，**公理集合与 IRI 集合不变**。
  02 §19.3.1（与 Protégé / OWL API 的兼容要求）：第 1 条 关系必须是三元组、禁止具体化节点；
               第 2 条 IRI 必须绝对且前缀已声明、占位域名一律禁止；第 4 条 必须显式声明；
               第 5 条 约束必须落成 `owl:Restriction`；第 6 条 空白节点只能承载匿名类表达式。
  05 Q-20（判定器现状）：当前判定者是 `rdflib 7.6`（RDF 层）；更强的判定器是 Protégé 自带的
               OWL API 4.5.29，仍缺 `com.carrotsearch:hppcrt`（Maven `0.7.x` 全 404）。
               **在此之前不许声称"已通过 OWL API 验证"**——本用例的输出措辞也按这条写。

**判据不许用正则**（04 §一 第 6 条）：五条全部交给 rdflib —— 解析、`isomorphic`、
序列化再回读。本用例里没有一处 grep 产物结构（只有「禁用域名」是整串 token 比对，
那是 AC-29 第 2 条的原文，且产物是文本格式，没有「域名」这种结构化字段可解析）。

**自陈边界（不许被读成更强的保障）**：
  · 判的是 **RDF 图层**（三元组、IRI、图同构），不是 OWL 2 结构映射层（公理类型、空白节点承载的
    匿名类表达式）。02 §19.3.1 第 5/6 条（`owl:Restriction` 结构、空白节点只承载匿名类表达式）
    **本用例不判** —— 要判它们必须有 OWL 2 结构映射的判定器（OWL API），而它现在还缺依赖（05 Q-20）。
  · 因此「本用例通过」只说明「RDF 层能被第三方处理器读且两序列化同构」，**不说明**「Protégé 打开后
    语义不丢」。后者需要把判定器升到 OWL API，登记在 05 Q-20。

**当前三态**：`owl export --format rdfxml` / `--format turtle` 在 main 上**显式拒绝**
（退出码 2；报文点名 `--format rdfxml` 的写出模块是 @owl-rdf 的 OWN 面、当前仍是空模块）。
与 AC-25 同一口径：**入口在**（03 §2.2 定义了这两种 `--format`，02 §19.3.1 要求 RDF/XML 与
Turtle 可写），拒绝是一个具体的、与规格不符的输出 ⇒ 记 **FAIL**，不记 NOT-RUN。
本用例因此整体 **FAIL**，红在 S1/S2（产物不存在）；S3/S4 因为依赖产物而记 **NOT-RUN**
（`requires_files`：上游没产出 ≠ 判据失败）。
写出实现合入后，S1/S2 转绿、S3/S4 自动变可判定，五条判据一个字不用改。

另一条与 05 Q-20 的关系：即便写出实现合入，**OWL API 无头判定仍缺 `hppcrt`**，
所以本用例的判定器仍是 rdflib 7.6（RDF 层），**不许把它读成「已通过 OWL API 验证」**。
"""

AC = "AC-29"
TITLE = "Protégé / OWL API 兼容（第三方 rdflib 判定）"
SPEC = ("04 §三 AC-29 五条；02 §19.3.1 第 1/2/4 条（三元组、绝对 IRI、显式声明）；"
        "05 Q-20（判定器 = rdflib 7.6，OWL API 仍缺 hppcrt）；04 §一 第 6 条（RDF 用 RDF 处理器）")

MODEL = "tools/acceptance/samples/owl/ac29-ontology.ofn"
PLACEHOLDERS = "example.com,example.org,onto.example"
# 02 §19.3.1 第 1 条禁止的具体化谓词（关系必须是 S P O 一条，不是带 from/to 的节点）
REIFICATION = "urn:onto:vocab:from,urn:onto:vocab:to"

RDFXML = "{work}/ac29.rdf"
TURTLE = "{work}/ac29.ttl"

STEPS = [
    {
        "id": "AC-29/S1 export rdfxml 且过 rdflib 读入与 IRI 合法性",
        "spec": "04 AC-29 第 1/2/3 条：`owl export --format rdfxml` ⇒ exit=0；rdflib 能解析且零抱怨"
                "（无无效 IRI）；无占位域名；无 onto:from/onto:to 具体化谓词",
        "fixtures": [MODEL],
        "argv": ["owl", "export", "--format", "rdfxml", "--out", RDFXML,
                 "--json", "{rel}/ac29-ontology.ofn"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", RDFXML),
            ("rdf_iris_valid", RDFXML, "xml"),
            ("text_lacks", RDFXML, PLACEHOLDERS),
            ("rdf_no_predicates", RDFXML, "xml", REIFICATION),
        ],
    },
    {
        "id": "AC-29/S2 export turtle 且过 rdflib 读入与 IRI 合法性",
        "spec": "04 AC-29 第 1/2/3 条同一把尺子（turtle 侧）",
        "fixtures": [MODEL],
        "argv": ["owl", "export", "--format", "turtle", "--out", TURTLE,
                 "--json", "{rel}/ac29-ontology.ofn"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", TURTLE),
            ("rdf_iris_valid", TURTLE, "turtle"),
            ("text_lacks", TURTLE, PLACEHOLDERS),
            ("rdf_no_predicates", TURTLE, "turtle", REIFICATION),
        ],
    },
    {
        "id": "AC-29/S3 两种序列化图同构（rdflib.compare.isomorphic）",
        "spec": "04 AC-29 第 4 条：rdfxml 与 turtle 是**同一张图**（比图同构，不比字节 —— "
                "Protégé 保存时会重排/重编号空白节点，02 §19.3.1 的「已知不可消除的差异」）",
        "fixtures": [MODEL],
        "requires_files": [RDFXML, TURTLE],
        "checks": [
            ("rdf_isomorphic", RDFXML, "xml", TURTLE, "turtle"),
        ],
    },
    {
        "id": "AC-29/S4 经 rdflib 序列化再回读：公理集合与 IRI 集合不变",
        "spec": "04 AC-29 第 5 条：把图交给 rdflib 序列化成 turtle 再回读，图必须同构、IRI 集合必须逐项相等",
        "fixtures": [MODEL],
        "requires_files": [RDFXML],
        "checks": [
            ("rdf_roundtrip", RDFXML, "xml"),
        ],
    },
]
