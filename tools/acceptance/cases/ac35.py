# -*- coding: utf-8 -*-
"""AC-35 `onto watch --emit` 语义（brief #455）：**零 JS 实时渲染**的文件判据。

判据出处（只读规格/brief，不读 `crates/**` 实现）：
  brief #454（@cli 的命令面）：`onto watch --emit <dir> [--views schema,instance,impact]
      [--interval <ms>] [--once]`；每个视图**原子重写** `<dir>/<view>.svg`（`.tmp` + `rename`）；
      每次 emit 写 `<dir>/manifest.json` = `{model:{hash}, views:{<view>:{file,sha256,bytes}},
      onto_version, model_format}`（键有序、无时间戳、无绝对路径）；**模型未变必须零写入**
      （不是「重写同样内容」—— 是**不打开文件写**）；`--interval` 默认 300ms；`--emit` 必须在
      `--root` 内，越界报 `ONTO-SEC-001`。
  brief #455（本条）：变化才写 / 未变零写入 / 原子性 / `--once` 一次退出且退出码 0 / 越界报码 /
      selftest 负例「未变也写 ⇒ 必须红」。
  03 §1.2（`--json` 只输出一个 JSON 对象）、03 §2.3（`5` = 安全 IO 拒绝）、
  03 §4（`ONTO-SEC-001` = 路径越界，error 级；与 AC-13 同一口径）。
  04 §三 的 AC-35 行**待 docs OWN 补**（用例先落地；覆盖率报告会把「有用例无规格」显式列出，
      不静默 —— 与 AC-29c 同一处理）。

## 为什么这一条判「文件」而不判「推送」
Markdown 靠**编辑器监听文件**刷新、HTML 靠**浏览器 meta refresh**，两者都只要求一件事：
**模型变了就把 SVG 文件重写掉**。所以本条不判「有没有推送到某个前端」，只判四个文件事实：
  ① `--once` 一次 emit 后 SVG 与 manifest 在场，且 `manifest.views.<v>.sha256` 与**实际文件**一致；
  ② 改模型 ⇒ 每个视图的 SVG sha256 都变、`manifest.model.hash` 也变；
  ③ 模型不动、等 ≥2 个 interval ⇒ 所有目标文件 **mtime_ns 一字不变**（不是「写了同样内容」）；
  ④ watch 运行期间反复读 SVG，从不读到 0 字节/半截（改写压力下也一样）。
③ 是**最关键**的一条：不写文件才是「不折腾编辑器和 git」；②③ 合起来才排除「永远不写」和
「永远重写」这两种都能让单条判据变绿的错误实现。

## 样本为什么这么配（这一条最容易做成假红）
`sample/watch/ac35-model.onto` 与 `ac35-model-changed.onto` 的差异刻意**横跨三个视图**：
改后版本多了一个类型（Alarm）与一条关系（raises）⇒ `schema`/`impact` 该变；多了实体
（ST2/D2/A1）⇒ `instance` 该变。如果样本只改实例，`schema` 视图本来就该逐字节不变 ——
「每个视图 sha256 都必须变」就会把**正确**的实现判红（假红）。样本负责「该变的都真的变」，
判据负责「没变就被抓红」，两件事不互相顶替。

## 自陈边界（不许被读成更强的保障）
1. **观测的是文件事实，不是内部实现**：本条不判 watch 是「轮询」还是「文件事件」（brief #454
   只要求「不引入新依赖、轮询即可」），也不判内存里省了多少次渲染 —— 只判「文件有没有被写」。
   所以「渲染了但没改文件」与「没渲染也没改文件」在本条眼里一样（都满足 ③）—— 这正是
   ③ 与 ② 必须成对出现的原因：单看 ③，「什么都不做」也能绿。
2. **mtime 是「写没写」的代理**，不是「写了同样内容」的绝对证明：若某实现先读后比、内容相同就
   跳过 `write`，mtime 也不变 —— 那在效果上就是零写入（编辑器不会刷新），本条判它绿是**对的**。
3. **不判默认 interval=300ms**：判据显式传 `--interval 150`（brief #454 允许该开关）。默认值属于
   命令面契约，由 @cli 的单元测试与 03 承担；用 300ms 跑本节会让每条 AC 多等约 1s，且对
   「零写入」这条**没有任何增量**（它判的是「有没有写」，不是「写得快不快」）。
4. **不判 Ctrl-C 退出码**：非 `--once` 的退出方式（信号）没有稳定的可移植观测点（本机
   `terminate()` = SIGTERM，SIGINT 需另起 pty），brief #455 的五条判据里也没有它。
   `--once` 的退出码 0 已判（S1）。这条缺口如实写在这里，不假装覆盖。
5. **样本是「一条命令一个源文件」的形态**：源文件按位置参数给（与 `onto render ... [源文件]`
   同形）。若 @cli 最终采用 `--input/-i` 之类的形态，本用例的 argv 要同步 —— 判据本身（四个
   文件事实）不变，变的只是入口拼写。
6. **不判 watch 的 JSON 信封面**（S1 只判退出码 0 + 文件事实）：brief #454 没有为 `watch` 定义
   `--json` 的输出形状（长运行命令的「一个 JSON 对象」语义未定），把它写进判据就是发明严格度。
   S5 例外且必要：越界拒绝走的是**任何命令都有的**错误信封（与 AC-13 同一口径），
   所以 S5 显式传 `--json` 并据此判 `ONTO-SEC-001` 的码与 severity。
"""

AC = "AC-35"
TITLE = "watch --emit：变了才写 / 未变零写入 / 原子 / manifest 对得上 / 越界报码"
SPEC = ("brief #454（命令面与 manifest 结构、未变零写入、原子重写、越界报码）+ brief #455（本条判据）；"
        "03 §1.2（--json 一个 JSON 对象）、03 §2.3（5=安全 IO）、03 §4（ONTO-SEC-001，error）；"
        "04 §三 的 AC-35 行待 docs OWN 补（覆盖率报告会显式列出「有用例无规格」）")

MODEL = "tools/acceptance/samples/watch/ac35-model.onto"
MODEL_CHANGED = "tools/acceptance/samples/watch/ac35-model-changed.onto"
VIEWS = "schema,instance,impact"
INTERVAL_MS = 150          # 判据显式传：让 ③ 的静默期 ≈0.65s（见自陈边界 3）
EMIT = "{rel}/emit"
SRC = "{rel}/ac35-model.onto"
# 改写压力/基线内容**只读仓库里的两份样本**（{repo} 是绝对路径，不会被前面步骤改过）：
# 拿 work/ 里当前的源文件当基线，会在跑过一轮后被换成改后版本 ⇒ 两份内容相同 ⇒ 空对空的绿。
BASE_FX = "{repo}/tools/acceptance/samples/watch/ac35-model.onto"
ALT_FX = "{repo}/tools/acceptance/samples/watch/ac35-model-changed.onto"

WATCH_NEED = {"name": "watch",
              "why": "brief #454 的命令面（@cli OWN）；`onto --help` 未列出 watch ⇒ 未上岗"}

STEPS = [
    {
        "id": "AC-35/S1 `--once` 一次 emit：SVG 与 manifest 在场且 sha256 对得上",
        "spec": "brief #455 第 1 条 + #454 第 3 条：`onto watch --emit <dir> --once` ⇒ 退出码 0；"
                "`<dir>/<view>.svg` 与 `<dir>/manifest.json` 生成；`manifest.views.<v>.sha256` 与文件"
                "**实际** sha256 一致（`bytes`/`file` 也一致）；模型身份是 `model.hash`（内容 hash），"
                "不是时间戳；键有序、无时间戳/UUID/PID/绝对路径",
        "fixtures": [MODEL],
        # 干净起点：上一轮遗留的 emit 目录会把「它写了」判成假绿。
        "clean": ["{work}/emit"],
        "needs_cmd": WATCH_NEED,
        "argv": ["watch", "--emit", EMIT, "--views", VIEWS, "--interval", str(INTERVAL_MS),
                 "--once", SRC],
         "exit": "eq:0",
         "checks": [
            ("file_exists", "{work}/emit/schema.svg"),
            ("file_exists", "{work}/emit/manifest.json"),
            ("watch_emit_manifest", EMIT, VIEWS),
            ("no_temp_files",),
        ],
    },
    {
        "id": "AC-35/S2 变化才写：改模型 ⇒ 每个视图 SVG sha256 与 model.hash 都变",
        "spec": "brief #455 第 2 条：后台起 watch（**非** `--once`）→ 换掉被监视模型 → 断言每个视图的"
                "SVG sha256 变、`manifest.model.hash` 也变（判 hash 变化，不判时间窗口）",
        "fixtures": [MODEL, MODEL_CHANGED],
        "needs_cmd": WATCH_NEED,
        "checks": [
            ("watch_rewrites_on_change", SRC, BASE_FX, ALT_FX, EMIT, VIEWS, INTERVAL_MS),
        ],
    },
    {
        "id": "AC-35/S3 未变零写入：等 ≥2 个 interval，目标文件 mtime_ns 一字不变",
        "spec": "brief #455 第 2 条（反向）+ #454 第 4 条：模型不动、等 ≥2 个 interval ⇒ 三个 SVG 与 "
                "manifest 的 mtime_ns **全部不变** —— 「写了同样内容」同样算违背（编辑器会白刷新、"
                "git 会脏）。用纳秒不用秒：秒级粒度会把「同一秒内重写」看成「没写」（假绿）",
        "fixtures": [MODEL],
        "needs_cmd": WATCH_NEED,
        "checks": [
            ("watch_zero_write", SRC, EMIT, VIEWS, INTERVAL_MS),
        ],
    },
    {
        "id": "AC-35/S4 原子性：改写压力下反复读 SVG，从不读到 0 字节/半截",
        "spec": "brief #455 第 3 条 + #454 第 2 条：watch 运行期间（并**制造改写压力**：交替替换模型）"
                "反复读三个 SVG，每次都不得是 0 字节、不得截断（结尾必须是 `</svg>`）；窗口结束后"
                "交付的文件必须过 XML 解析器。观测次数/重写次数不足判「观测不足」，不判通过",
        "fixtures": [MODEL, MODEL_CHANGED],
        "needs_cmd": WATCH_NEED,
        "checks": [
            ("watch_atomic_reads", SRC, BASE_FX, ALT_FX, EMIT, VIEWS, INTERVAL_MS),
        ],
    },
    {
        "id": "AC-35/S5 `--emit` 越界 ⇒ ONTO-SEC-001（不写目标）",
        "spec": "brief #455 第 4 条 + #454 第 6 条：`--emit ../ac35-outside` 解析后不在 `--root` 之内 ⇒ "
                "exit=5（03 §2.3 安全 IO）、报 `ONTO-SEC-001`(error)、越界目标不产出（与 AC-13 同口径）",
        "fixtures": [MODEL],
        # 上一轮的越界产物会落在 target/acceptance/ac35-outside（相对 --root 的 ../）。先清再跑。
        "clean": ["{root}/../ac35-outside"],
        "needs_cmd": WATCH_NEED,
        "argv": ["watch", "--emit", "../ac35-outside", "--views", VIEWS, "--once", "--json", SRC],
        "exit": "eq:5",
        "checks": [
            ("code_present", "ONTO-SEC-001"),
            ("diag_field", "ONTO-SEC-001", "severity", "eq:error"),
            ("all_codes_known",),
            ("no_internal",),
            ("file_absent", "{root}/../ac35-outside"),
        ],
    },
]
