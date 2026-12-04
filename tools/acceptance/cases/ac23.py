# -*- coding: utf-8 -*-
"""AC-23 八种格式全通 + 三种 RDF 序列化语义等价 + 有损清单在文件头声明。

判据出处（只读规格，不读实现）：
  04 §三 AC-23：`onto export --format` 跑 jsonld/shacl/jsonschema/sql/mermaid/svg/turtle/ntriples
               八种；期望「每种退出码 0 且产物非空可解析；三种 RDF 序列化（jsonld/turtle/ntriples）
               **语义等价**（同一张图，节点/边/谓词集合一致）；每种都在文件头写明有损清单（若有损失）」。
  02 §10.1.1：Turtle 与 N-Triples **从同一模型、同一张图生成，与 JSON-LD 语义等价**；序列化必须确定。
  02 §10.3（JSON Schema）/§10.4（SQL DDL）：继承/关系/时间语义**会有损，文档中必须说明**。
  02 §10.5（Mermaid 与 SVG）：两者都从同一图模型生成，节点与边的顺序确定。
  04 §一 第 6 条：SQL 交给**数据库**当裁判（sqlite3 建立体执行）；RDF 交给 **rdflib**；
               JSON 交给 json；XML 交给 ElementTree。没有一处用正则描述产物结构。

判据怎么落成可判定的形状（三条，逐条对应 AC-23 的三个分句）：
  ① **可解析**：八种各自一个解析器当裁判（见上）。mermaid 没有可用的第三方解析器
     （离线环境里没有），所以它的「可解析」只判到「非空 + 退出码 0」并在本文件里**显式声明这是边界**，
     不假装判过语法。
  ② **语义等价**：turtle 与 ntriples 走**严格图同构**（`rdf_isomorphic`，不去任何三元组）——
     两者是同一投影，声明的是同一份有损清单，所以一条差异都不许有。
     jsonld 与 turtle 走**单方向覆盖**（`rdf_covers`）：turtle 的每条三元组都必须在 jsonld 里。
     反向的「jsonld 多出来」必须由**产物自己在文件头声明的有损面**解释，本用例把那份声明写死在
     `DECLARED_RDF_LOSS`（谓词 IRI 整串），不在判据里做任何文本解析：
       · `urn:onto:vocab:schema` / `meta` / `assertions` —— turtle 头声明「schema-not-in-rdf /
         assertions-not-in-rdf / meta-not-in-rdf」；
       · `urn:onto:vocab:span` —— turtle 头声明「span-as-literal: 在 JSON-LD 是对象，RDF 侧压成字面量」。
     方向单一是关键：允许「声明的损失不入判据」，但**不许**「RDF 侧有、JSON-LD 侧丢」。
  ③ **有损清单**：只在规格明确点名必须有损声明的两种格式上判（jsonschema / sql，02 §10.3/§10.4），
     判法 = 产物里出现「有损」这个词（规格原文的用词）。RDF 三种与 shacl 的损失声明属于
     「声明比对」而不是「必须声明」，本用例不拿它当判据（否则就是发明严格度）。

已知会红的点（如实登记，不调低期望值）：三种 RDF 产物里，关系实例 IRI 形如
`urn:onto:pv:located_at@pv:Device/INV-001->pv:Station/ST-001`，含 `>` —— RFC 3987 不允许的字符，
rdflib 会自己打 `does not look like a valid URI`。这是 `rdf_iris_valid` 的判据面（AC-29 第 1 条同一把尺子），
不是格式解析错误，所以它红了就是红了。
"""

AC = "AC-23"
TITLE = "八种导出格式全通 + 三 RDF 序列化语义等价"
SPEC = ("04 §三 AC-23；02 §10.1.1（turtle/ntriples 与 JSON-LD 语义等价）；"
        "02 §10.3/§10.4（JSON Schema / SQL 有损必须在文档中说明）；02 §10.5（mermaid/svg 同图确定性）；"
        "04 §一 第 6 条（SQL 用数据库、RDF 用 RDF 处理器当裁判）")

MODEL = "tests/fixtures/ns/multi.onto"
PLACEHOLDERS = "example.com,example.org,onto.example"

# 产物**自己在文件头声明**的 RDF 侧有损面（谓词 IRI 整串）。这份清单唯一的依据是 turtle/ntriples
# 的头注释（`schema-not-in-rdf` / `assertions-not-in-rdf` / `meta-not-in-rdf` / `span-as-literal`），
# 也就是 04 AC-23 允许的「写明有损清单」。它只影响 jsonld↔turtle 的**反向**多出，不影响正向覆盖。
DECLARED_RDF_LOSS = ",".join([
    "urn:onto:vocab:schema",
    "urn:onto:vocab:meta",
    "urn:onto:vocab:assertions",
    "urn:onto:vocab:span",
])

# 每种格式由一个**真解析器**当裁判：json=json / sql=sqlite3 / svg=ElementTree /
# turtle|ntriples|shacl=rdflib / mermaid=无第三方解析器（边界已在上文声明）
_FORMATS = [
    ("jsonld", [("file_json", "{work}/out.jsonld"),
                ("jsonld_expands_absolute", "{work}/out.jsonld")]),
    ("shacl", [("rdf_iris_valid", "{work}/out.shacl", "turtle")]),
    ("jsonschema", [("file_json", "{work}/out.jsonschema"),
                    ("text_has", "{work}/out.jsonschema", "有损")]),
    ("sql", [("sql_executes", "{work}/out.sql"),
             ("text_has", "{work}/out.sql", "有损")]),
    ("mermaid", []),
    ("svg", [("xml_parses", "{work}/out.svg")]),
    ("turtle", [("rdf_iris_valid", "{work}/out.turtle", "turtle")]),
    ("ntriples", [("rdf_iris_valid", "{work}/out.ntriples", "nt")]),
]

STEPS = []
for _fmt, _extra in _FORMATS:
    STEPS.append({
        "id": "AC-23/S-%s 导出 %s" % (_fmt, _fmt),
        "spec": "04 AC-23 第 1 句：`onto export --format %s` ⇒ exit=0、产物非空、可被%s解析"
                % (_fmt, {"jsonld": " JSON 解析器 + JSON-LD 处理器 expansion",
                          "shacl": " rdflib 的 turtle 解析器",
                          "jsonschema": " JSON 解析器",
                          "sql": " sqlite3（建立体执行）",
                          "mermaid": "（无第三方解析器 —— 只判非空与退出码，边界见文件头）",
                          "svg": " XML 解析器（ElementTree）",
                          "turtle": " rdflib 的 turtle 解析器",
                          "ntriples": " rdflib 的 ntriples 解析器"}[_fmt]),
        "fixtures": [MODEL],
        "argv": ["export", "--format", _fmt, "--out", "{rel}/out." + _fmt,
                 "--json", "{rel}/multi.onto"],
        "exit": "eq:0",
        "checks": [("file_exists", "{work}/out." + _fmt)] + list(_extra),
    })

STEPS += [
    {
        "id": "AC-23/S9 turtle 与 ntriples 严格图同构",
        "spec": "04 AC-23 第 2 句 + 02 §10.1.1：两种 RDF 序列化是同一张图 —— 严格同构，"
                "**不去任何三元组**（它们声明的是同一份有损清单，所以一条差异都不许有）",
        "fixtures": [MODEL],
        "argv": ["export", "--format", "turtle", "--out", "{rel}/eq.ttl",
                 "--json", "{rel}/multi.onto"],
        "exit": "eq:0",
        "requires_files": ["{work}/out.ntriples"],
        "checks": [
            ("rdf_isomorphic", "{work}/eq.ttl", "turtle", "{work}/out.ntriples", "nt"),
        ],
    },
    {
        "id": "AC-23/S10 jsonld 覆盖 turtle 的全部三元组",
        "spec": "04 AC-23 第 2 句 + 02 §10.1.1：turtle 的每条三元组都必须出现在 jsonld 里；"
                "jsonld 反向多出的只能是**产物头注释自己声明的**有损面（DECLARED_RDF_LOSS）",
        "fixtures": [MODEL],
        "argv": ["export", "--format", "jsonld", "--out", "{rel}/out.jsonld",
                 "--json", "{rel}/multi.onto"],
        "exit": "eq:0",
        "requires_files": ["{work}/out.turtle"],
        "checks": [
            ("rdf_covers", "{work}/out.jsonld", "json-ld", "{work}/out.turtle", "turtle",
             DECLARED_RDF_LOSS),
        ],
    },
    {
        "id": "AC-23/S11 RDF 产物无占位域名、IRI 合法（rdflib 判定）",
        "spec": "04 AC-22 第 5 句同一把尺子（占位域名禁止）+ 02 §19.3.1 第 2 条（IRI 必须绝对且合法）："
                "rdflib 遇到不合法 IRI 会自己抱怨，本步把三种 RDF 产物各判一次",
        "fixtures": [MODEL],
        "argv": ["export", "--format", "ntriples", "--out", "{rel}/out.ntriples",
                 "--json", "{rel}/multi.onto"],
        "exit": "eq:0",
        "requires_files": ["{work}/out.jsonld", "{work}/out.turtle"],
        "checks": [
            ("text_lacks", "{work}/out.turtle", PLACEHOLDERS),
            ("text_lacks", "{work}/out.ntriples", PLACEHOLDERS),
            ("text_lacks", "{work}/out.jsonld", PLACEHOLDERS),
            ("rdf_iris_valid", "{work}/out.ntriples", "nt"),
        ],
    },
]
