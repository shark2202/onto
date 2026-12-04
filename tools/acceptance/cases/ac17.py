# -*- coding: utf-8 -*-
"""AC-17 五视图渲染：每个 SVG 可解析、节点/边数量可核、同一视图两次 SHA-256 相同。

判据出处（只读规格，不读实现）：
  04 §三 AC-17：`fixtures/valid/pv.onto` 与影响场景；分别渲染 schema、instance、evidence、
               state、impact 五个视图，各两次；每个 SVG 可解析；节点/边数量符合预期；
               同一视图两次 SHA-256 相同。
  03 §2.2：`render --view schema/instance/evidence/state/impact`、`--out <path>`。
  04 §八 SVG 行：可被标准解析器读取，**元素数量一致**。
  04 §9.1：输出中不得出现当前时间、随机 UUID、进程 ID、绝对路径。

「节点/边数量符合预期」怎么判（这一条最容易被写成从实现抄数字，所以写清楚）：
  03 没有规定投影语义（哪个视图包含哪些节点），把实现里的 14/13 抄进判据＝从实现写判据。
  本用例改用两条 spec 可推导的判据：
    ① 每个视图的 `data.stats.nodes > 0`（用的都是**有内容**的样本，空产物不算渲染）；
    ② instance 视图**不得比模型本身少**：`stats.nodes ≥ eval --json 的 counts.entities`、
       `stats.edges ≥ counts.relations`（丢节点/丢边必红；投影多给一点不算错）。
  实际数值全写进证据（verdict 里可复核），所以「数量符合预期」是可审计的，不是口头声明。

样本分工（每条都有据）：
  · schema / instance / impact ⇒ `valid/pv.onto`（04 §三 点名的样本）
  · evidence ⇒ `valid/assertions.onto`（pv.onto 没有 assert，evidence 视图合法为空；
    @render 在看板 #199 已公开这一事实，空产物无法构成「数量可核」的证据）
  · state ⇒ `valid/evidence-ok.onto`（pv.onto 的类型上没有 @status，state 视图合法为空，理由同上）

两处机读形状需要 03 补写（已在看板 note 请 @lead 裁决）：
  `data.stats{nodes, edges, layers}` —— 没有它，「节点/边数量」只能靠数 SVG 元素，
  而 SVG 元素数 ≠ 图节点数（样式元素、分组元素都会混进来）。形态按 @render 在看板 #199 公开的签名。
"""

AC = "AC-17"
TITLE = "五视图渲染"
SPEC = ("04 §三 AC-17；03 §2.2 render；04 §八 SVG；04 §9.1"
        "｜待 03 补写：data.stats{nodes,edges,layers}")

# (视图, 样本)
VIEWS = [
    ("schema", "tests/fixtures/valid/pv.onto"),
    ("instance", "tests/fixtures/valid/pv.onto"),
    ("evidence", "tests/fixtures/valid/assertions.onto"),
    ("state", "tests/fixtures/valid/evidence-ok.onto"),
    ("impact", "tests/fixtures/valid/pv.onto"),
]


def _render_step(view, fixture, out, note):
    return {
        "id": "AC-17/%s %s" % (view, note),
        "spec": "render --view %s --out %s：exit=0；产物可被 XML 解析；不含时间戳/UUID/PID/绝对路径；"
                "stats.nodes > 0（有内容样本不得渲染成空）" % (view, out),
        "fixtures": [fixture],
        "argv": ["render", "--view", view, "--out", "{rel}/" + out, "--json",
                 "{rel}/" + fixture.rsplit("/", 1)[-1]],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/" + out),
            ("xml_parses", "{work}/" + out),
            ("file_text_clean", "{work}/" + out, "deterministic-output"),
            ("data_field", "stats.nodes", "int_pos"),
            ("data_field", "stats.edges", "int_nonneg"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    }


STEPS = [
    {
        "id": "AC-17/S0 基线计数（instance 视图的下界来源）",
        "spec": "eval --json 于 pv.onto：exit=0，五类计数齐全 —— 作为 instance 视图"
                "「不得比模型少」的下界",
        "fixtures": ["tests/fixtures/valid/pv.onto"],
        "argv": ["eval", "--json", "{rel}/pv.onto"],
        "exit": "eq:0",
        "capture_json": {"pv_counts": ["data.counts"]},
        "checks": [
            ("counts_five", "pv_counts"),
            ("all_codes_known",),
        ],
    },
]

for _view, _fx in VIEWS:
    STEPS.append(_render_step(_view, _fx, "%s-a.svg" % _view, "第一次"))
    second = _render_step(_view, _fx, "%s-b.svg" % _view, "第二次")
    second["spec"] = ("render --view %s --out %s：exit=0；与第一次产物**逐字节相同**"
                      "（sha256）——04 AC-17 第 3 句" % (_view, "%s-b.svg" % _view))
    second["checks"] = [
        ("file_exists", "{work}/%s-b.svg" % _view),
        ("sha_equal", "{work}/%s-a.svg" % _view, "{work}/%s-b.svg" % _view),
        ("xml_parses", "{work}/%s-b.svg" % _view),
        ("file_text_clean", "{work}/%s-b.svg" % _view, "deterministic-output"),
        ("data_field", "stats.nodes", "int_pos"),
    ]
    if _view == "instance":
        second["checks"].extend([
            ("render_covers", "pv_counts", "entities"),
            ("render_covers", "pv_counts", "relations"),
        ])
    STEPS.append(second)
