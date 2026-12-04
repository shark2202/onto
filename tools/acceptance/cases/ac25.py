# -*- coding: utf-8 -*-
"""AC-25 OWL 2 读写等价：`onto owl import` 后再 `onto owl export --format
functional/rdfxml/turtle`，三种序列化语义等价（公理集合一致）；往返后类/属性/个体/断言
数量与 IRI 一致；未声明 IRI 报 `ONTO-REF-001`。

判据出处（只读规格，不读实现）：
  04 §三 AC-25：P0 OWL 2 本体（含 `SubClassOf`/`DisjointClasses`/`ObjectProperty` 带 domain+range/
               `ClassAssertion`）→ `onto owl import` 后再 `onto owl export --format functional/
               rdfxml/turtle`；期望「三种序列化**语义等价**（公理集合一致）；往返后类/属性/个体/
               断言数量与 IRI 一致；未声明 IRI 报 `ONTO-REF-001`」。
  03 §2.2：`owl import` / `owl export` 的 `--format functional/rdfxml/turtle`；`owl import` 未声明
               IRI 报 `ONTO-REF-001`。
  02 §19.3：Functional Syntax 往返保真度最高；**确定性**：公理按 `(类型, 主语 IRI, 谓词 IRI, 对象)`
               排序，两次序列化逐字节相同（R-13）。
  04 §一 第 6 条：不拿正则读 OWL 文本 —— 「数量与 IRI 一致」用两把尺子：
               ① 公理/实体计数逐项相等（`owl import`/`owl export` 信封的 `data.counts`，来自库函数）；
               ② **规范字节相等**（`sha_equal`）：Functional 写出按 02 §19.3 是确定的，且
                  公理按 IRI 排序 ⇒ 字节相等即「同一公理集合 + 同一 IRI 集合」。比 IRIs 列表更硬，
                  因为任何 IRI 变化都会改字节，而只比 IRIs 列表会漏掉公理结构变化。

**三种序列化语义等价怎么判**：等价性由「同一份规范形式」承担 ——
  functional → export → import → export，两圈规范形式**逐字节相同**（S2/S4），
  这与 02 §19.3「公理按 IRI 排序、确定性序列化」是一回事：任何 IRI 或公理结构变化都会改字节。

**rdfxml / turtle 这两条为什么判 FAIL 而不是 NOT-RUN**（这条口径要写清楚，别混过去）：
  main 上 `owl export --format rdfxml` / `--format turtle` **退出码 2 并显式拒绝**，报文是
  「写出实现放在 crates/onto-owl/src/rdfxml.rs（@owl-rdf 的 OWN），当前 main 上仍是 1 行空模块：
  入口层显式拒绝，不假装成功」。
  · 「命令面不支持」记 NOT-RUN 的前提是**入口不在**（未知子命令 / 我们传的开关不被识别）；
  · 这里**入口在**（03 §2.2 定义了 `owl export --format rdfxml|turtle`，02 §19.3 的表写的是「读 + 写」），
    我们观测到了**一个具体的、与规格不符的输出**（拒绝 + exit=2）。
  观测到了就不是「未观测到」——`FAIL` 的语义是「输出与规格不符」，这里正是。
  把它洗成 NOT-RUN 会让「规格承诺 RDF/XML 与 Turtle 写出」这件事**永远不算红**（AC-07 那次
  NOT-RUN 藏住有损缺陷的教训就是这么来的）。R7：产品真没实现就**如实报红**。
  所以本用例当前三态是 **FAIL**，红在三处：S5/S6（写出被拒）与 S6 里的图同构（无产物）。
  写出实现（@owl-rdf）合入后这一条应自动转绿，判据一个字不用改。
"""

AC = "AC-25"
TITLE = "OWL 2 读写等价（三种序列化公理集合一致）"
SPEC = ("04 §三 AC-25；03 §2.2（owl import/export 的三种 format、未声明 IRI 报 ONTO-REF-001）；"
        "02 §19.3（确定性序列化、往返保真）；04 §一 第 6 条")

MODEL = "tools/acceptance/samples/owl/ac25-roundtrip.ofn"
UNDECLARED = "tools/acceptance/samples/owl/ac25-undeclared.ofn"

STEPS = [
    {
        "id": "AC-25/S1 import 四类公理并取出计数",
        "spec": "04 AC-25 的前置：import 成功（exit=0、零 error），并给出可比的公理/实体计数",
        "fixtures": [MODEL],
        "argv": ["owl", "import", "--format", "functional", "--out", "{rel}/m1.ofn",
                 "--json", "{rel}/ac25-roundtrip.ofn"],
        "exit": "eq:0",
        "capture_json": {"imported": ["data.counts"]},
        "checks": [
            ("no_error_diagnostics",),
            ("file_exists", "{work}/m1.ofn"),
        ],
    },
    {
        "id": "AC-25/S2 export functional：公理/实体计数逐项相等",
        "spec": "04 AC-25「往返后类/属性/个体/断言数量一致」+ 02 §19.3 四类公理（SubClassOf / "
                "DisjointClasses / domain+range / ClassAssertion）必须都在场（任一类归零即红）",
        "fixtures": [MODEL],
        "requires_files": ["{work}/m1.ofn"],
        "argv": ["owl", "export", "--format", "functional", "--out", "{rel}/f1.ofn",
                 "--json", "{rel}/m1.ofn"],
        "exit": "eq:0",
        "capture_json": {"exported": ["data.counts"]},
        "checks": [
            ("owl_counts_equal", "imported", "exported",
             "classes,object_properties,data_properties,named_individuals,class_assertions,"
             "object_property_assertions,data_property_assertions,sub_class_of,disjoint_classes,axioms"),
        ],
    },
    {
        "id": "AC-25/S3 规范形式再 import（第二圈）",
        "spec": "02 §19.3 往返保真：把 S2 的规范形式再读进来，计数必须仍是同一份",
        "fixtures": [MODEL],
        "requires_files": ["{work}/f1.ofn"],
        "argv": ["owl", "import", "--format", "functional", "--out", "{rel}/m2.ofn",
                 "--json", "{rel}/f1.ofn"],
        "exit": "eq:0",
        "capture_json": {"reimported": ["data.counts"]},
        "checks": [
            ("no_error_diagnostics",),
            ("owl_counts_equal", "imported", "reimported",
             "classes,object_properties,data_properties,named_individuals,class_assertions,"
             "object_property_assertions,data_property_assertions,sub_class_of,disjoint_classes,axioms"),
        ],
    },
    {
        "id": "AC-25/S4 第二圈 export：规范字节逐字节相同（IRI 集合一致的硬形式）",
        "spec": "04 AC-25「IRI 一致」+ 02 §19.3「两次序列化逐字节相同」：第二圈的规范形式与第一圈"
                "**逐字节相同** ⇒ 公理集合与 IRI 集合都没有漂移（任何 IRI 变化都会改字节）",
        "fixtures": [MODEL],
        "requires_files": ["{work}/m2.ofn"],
        "argv": ["owl", "export", "--format", "functional", "--out", "{rel}/f2.ofn",
                 "--json", "{rel}/m2.ofn"],
        "exit": "eq:0",
        "capture_json": {"exported2": ["data.counts"]},
        "checks": [
            ("owl_counts_equal", "reimported", "exported2",
             "classes,object_properties,data_properties,named_individuals,class_assertions,"
             "object_property_assertions,data_property_assertions,sub_class_of,disjoint_classes,axioms"),
            ("sha_equal", "{work}/f1.ofn", "{work}/f2.ofn"),
        ],
    },
    {
        "id": "AC-25/S5 export rdfxml（三种序列化之一）",
        "spec": "04 AC-25 第 1 句：`owl export --format rdfxml` ⇒ exit=0 且产物非空（三种序列化之一）",
        "fixtures": [MODEL],
        "requires_files": ["{work}/m1.ofn"],
        "argv": ["owl", "export", "--format", "rdfxml", "--out", "{rel}/m1.rdf",
                 "--json", "{rel}/m1.ofn"],
        "exit": "eq:0",
        "checks": [("file_exists", "{work}/m1.rdf")],
    },
    {
        "id": "AC-25/S6 export turtle（三种序列化之二）",
        "spec": "04 AC-25 第 1 句：`owl export --format turtle` ⇒ exit=0 且产物非空；"
                "turtle 与 rdfxml 必须语义等价（同一公理集合）",
        "fixtures": [MODEL],
        "argv": ["owl", "export", "--format", "turtle", "--out", "{rel}/m1.ttl",
                 "--json", "{rel}/m1.ofn"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/m1.ttl"),
            ("rdf_isomorphic", "{work}/m1.rdf", "xml", "{work}/m1.ttl", "turtle"),
        ],
    },
    {
        "id": "AC-25/S7 未声明 IRI ⇒ ONTO-REF-001",
        "spec": "04 AC-25 第 3 句 + 03 §2.2：引用未声明 IRI ⇒ exit=1 且报 ONTO-REF-001(error)，"
                "码在 03 §四 表内（02 §19.3 闭世界）",
        "fixtures": [UNDECLARED],
        "argv": ["owl", "import", "--format", "functional", "--out", "{rel}/u.ofn",
                 "--json", "{rel}/ac25-undeclared.ofn"],
        "exit": "eq:1",
        "checks": [
            ("code_present", "ONTO-REF-001"),
            ("diag_field", "ONTO-REF-001", "severity", "eq:error"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
]
