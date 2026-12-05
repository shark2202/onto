# -*- coding: utf-8 -*-
"""AC-18 适配器契约：内置适配器与测试用 stub 适配器加载同一模型，诊断集合与规范化
JSON-LD 输出一致，且核心无需修改。

判据出处（只读规格，不读实现）：
  04 §三 AC-18：前置「内置适配器与测试用 stub 适配器」；操作「通过两者加载同一模型并导出
               JSON-LD」；期望证据「校验诊断集合一致；规范化 JSON-LD 输出一致；核心无需修改」。
  01 R-16（P2）：「存储、导出、渲染通过接口扩展；v1 内置快照存储，后续可接 PostgreSQL/Neo4j；
                **不执行第三方任意代码**」。
  02 §一：适配器「通过接口注册，不修改内核」。
  02 §10.1：JSON-LD 是主格式；`@context` 必须含 `"@version": 1.1`、每个 `namespace` 前缀映射到
               自己的 IRI、禁止占位域名、未声明前缀不得出现（第 3/5 条）。
  04 §一 第 6 条：合规由**真正的 JSON-LD 处理器**判定（expansion），不得用正则解析文本。
  05 §Q-22（裁决）：适配器入口 = **全局 `--adapter <file|stub>`**（默认 `file`）。`ONTO_ADAPTER`
               环境变量**不提供**（隐式切换会让「用的是哪个适配器」不可从命令复现）。

这条 AC 的可判定形状（三件事，缺一不可）：
  ① 内置适配器（v1 的快照存储）能加载同一模型并导出 JSON-LD —— S1，自 brief #354 起可观测；
  ② **第二条载入路径**（stub 适配器）走同一内核、给出同一诊断集合与同一份规范化 JSON-LD —— S2；
  ③ 「核心无需修改」= 两条路径的产物**逐字节相同**（适配器只换存储/导出实现，不改内核语义）。

`--adapter` 的**取值域从规格反解**（`check.load_adapter_spec()` 按下面的
`ADAPTER_SPEC_SOURCES` 读 05 §Q-22 与 03 的 `--adapter <a|b>` 声明），用例里不写死
`file`/`stub`：抄一份进判据的代价是双向的 —— 规格加一个适配器而判据没跟上 ⇒ 假红；
判据多一个规格里没有的 ⇒ 假绿。

**规格漂移**（brief #442 / selftest ㊴e）：来源表里的每个文档都能被
`ONTO_ACCEPTANCE_SPEC_<doc>` 换成一份**受控规格**（例如 `ONTO_ACCEPTANCE_SPEC_05=<file>`）。
受控的那份就是**这一跑的规格**，取值域从它反解；detail 里按 `文档05={file}` 的形状打印
（集合字典序、花括号包裹）。没设就从仓库的 05 读。判据里没有一处写死取值域，所以「规格里
只剩 file」时用例仍然 PASS —— 那证明期望集是**解析出来的**，而不是抄了一份进判据。

S2 是**探针**（`probe_adapters`）：默认（不加 flag）+ 每个规格取值 + 一个规格外的名字，
各跑一条真进程，取齐「退出码 / 产物 sha256 / 诊断三元组 / 报文」。两条断言分开：
  · `adapter_surface`  —— 入口面：规格取值全认；规格外的名字必须是**用法错**（exit=2）且
                          报文点名 `--adapter` 并**列出可用值**（R3）。没有这一条，一个
                          **被静默忽略**的 `--adapter` 也会让产物相同而全绿（假绿）。
  · `adapter_identity` —— 语义面：每个取值的产物与 **S1 的产物**逐字节相同（sha256），
                          且诊断三元组（code/severity/subject）与默认运行**完全相同**。
                          多一条、少一条、换一个 subject 都红 —— 那就是「适配器改了语义」。

`AC-18/S1` 一字未动（brief 要求）：S1 的产物文件就是 S2 的基准件，判据不吃 S1 的信封。
"""

AC = "AC-18"
TITLE = "适配器契约（内置与 stub 适配器同语义）"
SPEC = ("04 §三 AC-18；01 R-16（P2 适配器通过接口扩展、不执行第三方任意代码）；"
        "02 §一 适配器注册不改内核；02 §10.1 @context 规范；04 §一 第 6 条 JSON-LD 由真处理器判定；"
        "05 §Q-22 适配器入口 = 全局 --adapter <file|stub>（默认 file）")

_MODEL = "tests/fixtures/valid/pv.onto"

# ── `--adapter` 取值域的来源（顺序 = 优先级；`authority` 的才是取值域来源） ──────────────
# `doc` 指仓库根的哪一份规格；`env` 是它的**受控覆盖点**（自测喂受控规格用，生产跑法不设）。
# 05 是裁决行所在地（Q-22）⇒ 权威；03 §1.1 若也写了这一行只做**对照展示**
# （detail 里的 `文档03=…`）：两处不同步时以受控/权威的那份为准，并在 detail 里明示。
ADAPTER_SPEC_SOURCES = (
    {"doc": "05", "label": "文档05", "env": "ONTO_ACCEPTANCE_SPEC_05", "authority": True},
    {"doc": "03", "label": "文档03", "env": "ONTO_ACCEPTANCE_SPEC_03", "authority": False},
)

STEPS = [
    {
        "id": "AC-18/S1 内置适配器加载同一模型并导出 JSON-LD",
        "spec": "内置快照存储（R-16 的 v1 内置适配器）加载 pv.onto ⇒ exit=0、零 error；"
                "导出的 JSON-LD 必须过 02 §10.1 的 @context 规范（@version 1.1、无占位域名、"
                "expansion 后全是绝对 IRI）——这是两侧比对的基准件",
        "fixtures": [_MODEL],
        "argv": ["export", "--format", "jsonld", "--out", "{rel}/builtin.jsonld",
                 "--json", "{rel}/pv.onto"],
        "exit": "eq:0",
        "capture_json": {"builtin_env": ["$"]},
        "checks": [
            ("no_error_diagnostics",),
            ("file_exists", "{work}/builtin.jsonld"),
            ("json_at", "{work}/builtin.jsonld", "@context.@version", "jeq:1.1"),
            ("jsonld_expands_absolute", "{work}/builtin.jsonld"),
            ("text_lacks", "{work}/builtin.jsonld", "example.com,example.org,onto.example"),
        ],
    },
    {
        "id": "AC-18/S2 stub 适配器加载同一模型（第二条载入路径，与默认路径同语义）",
        "spec": "04 AC-18 的核心比对面：**第二条载入路径**（stub 适配器）必须给出与 S1 "
                "相同的诊断集合与相同的规范化 JSON-LD。入口形状按 05 §Q-22：全局 `--adapter`。"
                "默认（不加 flag）= file（05 §Q-22）；stub 是内存 Storage，只换字节存取路径。",
        "fixtures": [_MODEL],
        # 取值域从规格反解（`values: @spec`）；`unknown` 是规格里**没有**的名字，
        # 用来挡「什么适配器名都认」——只判「规格里的都认」会被一个永远 exit=0 的实现全绿。
        "probe_adapters": {
            # 取值域从规格反解，且**来源由本用例声明**（含受控覆盖点）：判据里不写死 `file`/`stub`。
            "spec_sources": ADAPTER_SPEC_SOURCES,
            "values": "@spec",
            "unknown": "no-such-adapter",
            "default_argv": ["export", "--format", "jsonld",
                             "--out", "{rel}/adapter-default.jsonld",
                             "--json", "{rel}/pv.onto"],
            "argv": ["--adapter", "{v}", "export", "--format", "jsonld",
                     "--out", "{rel}/adapter-{v}.jsonld",
                     "--json", "{rel}/pv.onto"],
            # S1 的产物：逐字节基准件
            "baseline": "{work}/builtin.jsonld",
        },
        "capture_json": {"adapter_probe": ["data"]},
        "checks": [
            ("adapter_surface", "adapter_probe"),
            ("adapter_identity", "adapter_probe"),
        ],
    },
]
