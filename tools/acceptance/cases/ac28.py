# -*- coding: utf-8 -*-
"""AC-28 OWL 视图确定性：`onto owl render --view class-hierarchy|property-matrix` 各两次
⇒ 两次 SHA-256 相同；SVG 可解析；节点/边数符合预期；无时间戳/绝对路径。

判据出处（只读规格，不读实现）：
  04 §三 AC-28：类层次与属性矩阵，`onto owl render --view class-hierarchy|property-matrix` 各两次；
               期望「两次 SHA-256 相同；SVG 可解析；节点/边数符合预期；无时间戳/绝对路径」。
  02 §19.6（视图）：「类层次（`SubClassOf` 的传递闭包，按 IRI 字典序稳定布点）与属性矩阵
               （domain×range）两种只读视图，复用 `onto-render` 的分层布局；两次渲染 SHA-256 相同」。
  02 §11.1（确定性分层布局）：按关系方向分层；同层节点按 `(type, id)` 排序；边按 `(from, to, type)` 排序。
  04 §3.1（AC-09 的字节一致判定）：同一命令两次的 sha256 必须相同；若不同，依次检查节点排序、
               边排序、元素 ID、字体度量、浮点格式、时间戳。

「节点/边数符合预期」怎么变成判据（样本 `samples/owl/ac28-views.ofn` 是**我们自己的**工装，
所以期望值可由样本本身数出来，不是抄实现）：
  · 类层次：样本声明 4 个类（A/B/C/D）、3 条 `SubClassOf`（A⊑B、B⊑C、D⊑C）。
    **节点数必须恰为 4**（4 个类都在图上）；**边数必须在 [3, 4] 之间** ——
    下界 3 = 三条直接公理一条都不许丢，上界 4 = 传递闭包的边数（A⊑C 是闭包里唯一多出来的）。
    为什么给区间而不写死：02 §19.6 说的是「传递闭包」，04 §三 说的是「节点/边数符合预期」；
    一个只画直接公理、另一个画闭包，两种都符合规格，写死其中一种就是发明严格度。
    但**丢公理（<3）或重复边（>4）都必须红**，所以区间不是放宽，是把判据放在规格真正约束的区间上。
  · 属性矩阵：4 个类作为 domain/range 出现（A/B/C/D）、2 条对象属性**同时**有 domain 与 range
    （p: A→B、q: C→D）⇒ 节点恰为 4、边恰为 2。样本里另有一条只有 domain 的数据属性（d: A）
    刻意不给 range：只有 domain 的属性凑不出 domain×range 的一格，不得凭空生成一条边。
  · 「无时间戳/绝对路径」用既有的 `file_text_clean(deterministic-output)`（04 §9.1 同一口径）。
"""

AC = "AC-28"
TITLE = "OWL 只读视图确定性（类层次 / 属性矩阵）"
SPEC = ("04 §三 AC-28；02 §19.6（两种视图 + 两次 SHA-256 相同）；02 §11.1（确定性分层布局）；"
        "04 §3.1（字节一致判定）；04 §9.1（产物无时间戳/绝对路径）")

SAMPLE = "tools/acceptance/samples/owl/ac28-views.ofn"
NS = "urn:onto:ac28#"

_VIEWS = [
    # (view, spec, 额外判据)
    ("class-hierarchy",
     "节点数 = 样本声明的 4 个类；边数 ∈ [3, 4]（3 条直接 SubClassOf 一条不许丢，"
     "跨度为 4 条闭包边）；两次 SHA-256 相同；SVG 可解析；无时间戳/绝对路径",
     [("data_field", "stats.nodes", "int_eq:4"),
      ("data_field", "stats.edges", "int_ge:3"),
      ("data_field", "stats.edges", "int_le:4")]),
    ("property-matrix",
     "节点数 = domain/range 上出现的 4 个类；边数 = 2（只有同时具备 domain 与 range 的对象属性成边，"
     "缺 range 的数据属性不得凭空成边）；两次 SHA-256 相同；SVG 可解析；无时间戳/绝对路径",
     [("data_field", "stats.nodes", "int_eq:4"),
      ("data_field", "stats.edges", "int_eq:2")]),
]

STEPS = []
for _view, _spec, _extra in _VIEWS:
    STEPS.append({
        "id": "AC-28/S-%s-1 第一次渲染 %s" % (_view, _view),
        "spec": "04 AC-28：`owl render --view %s` 第一次 ⇒ exit=0、SVG 可解析、%s" % (_view, _spec),
        "fixtures": [SAMPLE],
        "argv": ["owl", "render", "--view", _view, "--out", "{rel}/%s-a.svg" % _view,
                 "--json", "{rel}/ac28-views.ofn"],
        "exit": "eq:0",
        "checks": [("file_exists", "{work}/%s-a.svg" % _view),
                   ("xml_parses", "{work}/%s-a.svg" % _view),
                   ("file_text_clean", "{work}/%s-a.svg" % _view, "deterministic-output")] + list(_extra),
    })
    STEPS.append({
        "id": "AC-28/S-%s-2 第二次渲染并与第一次比 SHA-256" % _view,
        "spec": "04 AC-28 第 1 句 + 02 §19.6「两次渲染 SHA-256 相同」：同一命令再跑一次，"
                "两个 SVG 的 sha256 必须相同（节点/边排序、元素 ID、浮点格式、时间戳任一漂移都会红）",
        "fixtures": [SAMPLE],
        "argv": ["owl", "render", "--view", _view, "--out", "{rel}/%s-b.svg" % _view,
                 "--json", "{rel}/ac28-views.ofn"],
        "exit": "eq:0",
        "checks": [("sha_equal", "{work}/%s-a.svg" % _view, "{work}/%s-b.svg" % _view),
                   ("xml_parses", "{work}/%s-b.svg" % _view)] + list(_extra),
    })
