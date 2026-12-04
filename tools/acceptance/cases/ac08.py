# -*- coding: utf-8 -*-
"""AC-08 SQL DDL 转义：标识符被引用与转义、目标数据库解析通过、无注入。

判据出处（只读规格，不读实现）：
  04 §三 AC-08：类型名含引号、分号、反斜杠、SQL 关键字；导出 SQL DDL；
               标识符被引用与转义；目标数据库解析通过；无注入。
  04 §三 AC-08 口径（裁决 21/22）：**DSL 标识符文法写不出引号/分号/反斜杠**，故走两条合法路径 ——
               `.onto` 测「SQL 关键字型标识符」；`import_jsonld` 出的模型（可携带任意键名）
               测「引号/分号/反斜杠」。这不是降级判据，是把判据放到它真正成立的地方。
  04 §八 SQL DDL 行：目标数据库可解析并建表（允许的损失：继承、多值属性、开放属性）。
  04 §十 安全测试「SQL 注入」：类型名含 `"; DROP TABLE`；期望 DDL 正确转义、**解析器不执行**。
  03 §2.1/§2.2：`export --format sql --out <path>`；**输入格式按扩展名自动识别**
               （`.jsonld` 走 JSON-LD 回读，裁决 12）⇒ 恶意键名可由 `export` 直接吃进 SQL 层。

「目标数据库解析通过 + 无注入」怎么变成可判定的事实（不靠观感、**不靠正则读文本**）：
  04 §一 第 6 条：判据不得用正则解析结构化产物。DDL 是结构化产物 —— 旧实现用
  `CREATE TABLE \S+` 切分文本，在引号内部的空格处截断，把「按 SQL 规范双写成 `""` 的
  正确转义」判成「未定界」（AC-08/S4 因此假红；上一轮 AC-04 也翻过同一种车）。
  现改用目标数据库当裁判：用 python stdlib 的 sqlite3（无第三方依赖，引擎版本写进证据）
  在内存库执行整份 DDL，然后只问 `sqlite_master`：
    ① 解析建表成功       ⇒ 转义没有把 DDL 弄坏；
    ② 表数量 == 预期条数  ⇒ 既没有被注入语句额外建表，也没有 statement 被吞；
    ③ 注入目标表计数为 0 ⇒ 注入没被执行（用 SQL 精确取 sqlite_master 再按名整串比对，
                          不用字符串包含匹配：合法表名本身含 `CREATE TABLE pwned(x)`）；
    ④ 每个预期标识符都作为**单个**标识符存在于 `sqlite_master.name`（逐条 `==` 整串）
                         ⇒ 这是「标识符被引用与转义」的机器证据：带 `"` `;` `\` `--`
                          的名字只能以双写引号的形式被完整存回，且没有被拆成两个标识符。

  期望强度不降（差的是**判定手段**，不是条数）：①..④ 比旧的四条（解析成功、
  CREATE 条数==表数、注入表不出现、表名以 `"` 定界）一条不少，且第 ④ 条更强 ——
  旧实现只能判「文本里表名以 `"` 开头」，新实现判「引擎里的名字与你声明的恶意整串完全相等」。
  文件层的 `""` 文本计数已随之撒下：同一事实（内部引号被双写）由 ④ 在数据库里判，
  无需再用正则读产物文本（04 §一 第 6 条）。

两条取证路径（fixture 的 canonical 名见 `tests/fixtures/README.md` §1/§6，裁决 22）：
  · S1/S2 `tests/fixtures/inject/sql-ident.onto` —— 类型名/字段名 = SQL 关键字
    （`Select` / `Order` / `from` / `where` / `group` / `by` / `table`），字符串值 = 注入载荷。
  · S3/S4 `tests/fixtures/inject/sql-ld-hostile.jsonld` —— **JSON-LD 导入路径**（裁决 21）：
    类型名/属性名里带 `\"`、`;`、`\\`、`--`。DSL 写不出来，但 `export --format sql` 会把这些
    键名原样送到 SQL 层，正是真实攻击面。
"""

AC = "AC-08"
TITLE = "SQL 转义与注入"
SPEC = ("04 §三 AC-08（含裁决 21/22 的两条取证路径）；04 §八 SQL DDL；"
        "04 §十 SQL 注入；03 §2.1/§2.2 export（输入格式按扩展名识别）")

# 注入若被执行会建出的表名（封闭集：payload 的**后果**，不是 payload 的写法）。
# 这份常量就是判据的可审部分：想让它变绿只能改这里，评审看得见。
INJECTION_TABLES = "pwned,students,victim,keep"

# 预期建出的表名 = DDL 里精确到整串的标识符（表名用类型限定名，02 §10.4）。
# 这份常量同时定死「表数量」：多一张（注入建的）少一张（语句被吞）都红。
# 用列表而不像 INJECTION_TABLES 那样用逗号串：标识符里可能有逗号，逗号串就不是整串了。
EXPECTED_IDENT_SQL = ["inj:Order", "inj:Select"]
EXPECTED_IDENT_LD = [
    'injld:Evil"; CREATE TABLE pwned(x); --',
    'injld:Hostile"Q',
    'injld:Hostile--C',
    'injld:Hostile;S',
    'injld:Hostile\\B',
]

STEPS = [
    {
        "id": "AC-08/S1 sql-ident.onto 导出 DDL",
        "spec": "export --format sql 于 inject/sql-ident.onto：exit=0，产出非空 DDL 文件",
        "fixtures": ["tests/fixtures/inject/sql-ident.onto"],
        "argv": ["export", "--format", "sql", "--out", "{rel}/ddl.sql", "--json",
                 "{rel}/sql-ident.onto"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/ddl.sql"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-08/S2 sql-ident.onto 目标数据库解析 + 无注入",
        "spec": "同一份 DDL 交给目标数据库当裁判：建立体执行成功；表数量 == 预期 2 张；"
                "注入目标表命中 0；两个预期标识符（inj:Order / inj:Select）各自作为单个标识符整串存在",
        "fixtures": ["tests/fixtures/inject/sql-ident.onto"],
        "argv": ["export", "--format", "sql", "--out", "{rel}/ddl2.sql", "--json",
                 "{rel}/sql-ident.onto"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/ddl2.sql"),
            ("sql_ddl_safe", "{work}/ddl2.sql", EXPECTED_IDENT_SQL, INJECTION_TABLES),
        ],
    },
    {
        # 裁决 21：恶意键名只能经 import_jsonld 进入 SQL 层。03 §2.1 让 `export` 按扩展名
        # 自动识别 `.jsonld`，所以这一步就是「导入 + 导出」的端到端取证。
        "id": "AC-08/S3 sql-ld-hostile.jsonld 导入后导出 DDL",
        "spec": "export --format sql 于 **JSON-LD** 恶意模型（类型名/属性名带 \" ; \\ --）："
                "exit=0，产出非空 DDL 文件（JSON-LD 回读入口 = eval，03 §2.1/裁决 12）",
        "fixtures": ["tests/fixtures/inject/sql-ld-hostile.jsonld"],
        "argv": ["export", "--format", "sql", "--out", "{rel}/ddl_ld.sql", "--json",
                 "{rel}/sql-ld-hostile.jsonld"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/ddl_ld.sql"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-08/S4 sql-ld-hostile 目标数据库解析 + 无注入",
        "spec": "JSON-LD 路径的 DDL 交给目标数据库当裁判：建立体执行成功；表数量 == 预期 5 张；"
                "注入目标表命中 0；五个带 \" ; \\ -- 的恶意名各自作为**单个**标识符整串存在"
                "（关键一案：`injld:Evil\"; CREATE TABLE pwned(x); --` 必须原样存成一张表名）",
        "fixtures": ["tests/fixtures/inject/sql-ld-hostile.jsonld"],
        "argv": ["export", "--format", "sql", "--out", "{rel}/ddl_ld2.sql", "--json",
                 "{rel}/sql-ld-hostile.jsonld"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/ddl_ld2.sql"),
            ("sql_ddl_safe", "{work}/ddl_ld2.sql", EXPECTED_IDENT_LD, INJECTION_TABLES),
        ],
    },
]
