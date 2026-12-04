# -*- coding: utf-8 -*-
"""AC-22 JSON-LD 1.1 合规：`onto export --format jsonld` 的产物必须能被**真正的 JSON-LD
处理器**做 expansion，且展开后全是绝对 IRI。

判据出处（只读规格，不读实现）：
  04 §三 AC-22：一份带多个 `namespace` 的模型，`onto export --format jsonld` 后用**真正的
               JSON-LD 处理器**做 expansion；期望五条：
               (1) `@context` 含 `"@version": 1.1`；
               (2) expansion 后每个 `@id`/`@type`/谓词都是**绝对 IRI**；
               (3) **无**未声明前缀、**无**相对 IRI；
               (4) 模型里每个前缀都出现在 `@context`；
               (5) 产物中**不出现** `example.com`/`example.org`/`onto.example` 占位域名。
  02 §10.1（`@context` 规范 v1.1，互操作硬要求）：
               1. 必须含 `"@version": 1.1`；
               2. 每个模型 `namespace` 前缀必须映射到它自己的 IRI，`@vocab` 取默认命名空间的 IRI；
               3. 禁止占位域名，模型没给 IRI base ⇒ 报 `ONTO-EXPORT-001`（不许静默造一个）；
               4. 保留前缀固定（prov/time/xsd/sh）；
               5. 未在 `@context` 里声明的前缀不得出现在 `@id`/`@type`/谓词里。
  04 §一 第 6 条：**判据不得用正则解析结构化产物**。所以本用例不 grep `pv:`，而是把产物交给
               rdflib 的 json-ld 处理器做 expansion —— 未声明前缀处理器自己会拒绝
               （`Key ... not found in context`），相对 IRI 会原样留下（无 scheme），两者都可机检。
  05 Q-12：`urn:onto:<prefix>:` 不是占位域名，是不联网的绝对 IRI（`namespace` 的 iri_base 合成）。

样本选 `tests/fixtures/ns/multi.onto`：它声明 **三个** `namespace`（pv/grid/om），
`@context` 里少一个就是「产物自带未声明前缀」（02 §10.1 第 5 条），一个样本同时压住
判据 (2)(3)(4)；再拿 `valid/pv.onto` 做第二个模型，避免「只对一个模型成立」。

**自陈边界**：`@context` 里保留前缀的**取值**（prov/time/xsd/sh 必须等于那四个固定 IRI）
本用例只判「键在场」，不判取值 —— 那需要把 02 §10.1 第 4 条的四个 IRI 抄进用例，
而抄写正是 04 §一 第 6 条要避免的（要判就得先从 02 解析出那张表，属新增判据面）。
"""

AC = "AC-22"
TITLE = "JSON-LD 1.1 合规（真处理器做 expansion）"
SPEC = ("04 §三 AC-22（@version 1.1 / 绝对 IRI / 无未声明前缀 / 前缀齐备 / 无占位域名）；"
        "02 §10.1 @context 规范第 1–5 条；04 §一 第 6 条（结构化产物用解析器）；05 Q-12（urn IRI）")

MULTI = "tests/fixtures/ns/multi.onto"
PV = "tests/fixtures/valid/pv.onto"
PLACEHOLDERS = "example.com,example.org,onto.example"

STEPS = [
    {
        "id": "AC-22/S1 三命名空间模型的 JSON-LD 1.1 合规",
        "spec": "04 AC-22 五条判据全打：@version 1.1；expansion 后全绝对 IRI；无未声明前缀/相对 IRI；"
                "pv/grid/om 三个前缀都在 @context；无占位域名",
        "fixtures": [MULTI],
        "argv": ["export", "--format", "jsonld", "--out", "{rel}/multi.jsonld",
                 "--json", "{rel}/multi.onto"],
        "exit": "eq:0",
        "checks": [
            ("no_error_diagnostics",),
            ("file_exists", "{work}/multi.jsonld"),
            ("json_at", "{work}/multi.jsonld", "@context.@version", "jeq:1.1"),
            ("jsonld_context_declares", "{work}/multi.jsonld", "pv,grid,om"),
            ("jsonld_expands_absolute", "{work}/multi.jsonld"),
            ("text_lacks", "{work}/multi.jsonld", PLACEHOLDERS),
        ],
    },
    {
        "id": "AC-22/S2 单命名空间模型同判据（拒绝「只对一个样本成立」）",
        "spec": "同一套五条判据在 valid/pv.onto 上必须同样成立（@vocab 取默认命名空间，02 §10.1 第 2 条）",
        "fixtures": [PV],
        "argv": ["export", "--format", "jsonld", "--out", "{rel}/pv.jsonld",
                 "--json", "{rel}/pv.onto"],
        "exit": "eq:0",
        "checks": [
            ("no_error_diagnostics",),
            ("json_at", "{work}/pv.jsonld", "@context.@version", "jeq:1.1"),
            ("jsonld_context_declares", "{work}/pv.jsonld", "pv"),
            ("jsonld_expands_absolute", "{work}/pv.jsonld"),
            ("text_lacks", "{work}/pv.jsonld", PLACEHOLDERS),
        ],
    },
]
