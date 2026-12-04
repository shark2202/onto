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

「目标数据库解析通过 + 无注入」怎么变成可判定的事实（不靠观感）：
  用 python stdlib 的 sqlite3（无第三方依赖，引擎版本写进证据）在内存库执行整份 DDL，
  然后读 `sqlite_master`：
    ① 解析建表成功       ⇒ 转义没有把 DDL 弄坏；
    ② CREATE TABLE 条数 == 建出的表数
                          ⇒ 既没有被注入语句额外建表，也没有 statement 被吞；
    ③ 不出现注入想建的表名（用例把 payload 的预期后果写死在下面常量里）
                          ⇒ 注入没被执行；
    ④ 每一条 CREATE TABLE 的表名都整体用双引号定界（检查器在 sql_ddl_safe 里顺带判）。
  这四条任一条红就是真的红：文本「看起来转义了」但引擎解析失败，会红。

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
        "spec": "同一份 DDL：建立体执行（sqlite3）成功；CREATE TABLE 条数 == 建出表数；"
                "注入目标表名不出现；每条表名以双引号定界",
        "fixtures": ["tests/fixtures/inject/sql-ident.onto"],
        "argv": ["export", "--format", "sql", "--out", "{rel}/ddl2.sql", "--json",
                 "{rel}/sql-ident.onto"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/ddl2.sql"),
            ("sql_ddl_safe", "{work}/ddl2.sql", INJECTION_TABLES),
            ("file_matches", "{work}/ddl2.sql", '""', 1),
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
        "spec": "JSON-LD 路径的 DDL：建立体执行（sqlite3）成功；CREATE TABLE 条数 == 建出表数；"
                "注入目标表名不出现；每条表名以双引号定界（引号/分号/反斜杠型标识符）",
        "fixtures": ["tests/fixtures/inject/sql-ld-hostile.jsonld"],
        "argv": ["export", "--format", "sql", "--out", "{rel}/ddl_ld2.sql", "--json",
                 "{rel}/sql-ld-hostile.jsonld"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/ddl_ld2.sql"),
            ("sql_ddl_safe", "{work}/ddl_ld2.sql", INJECTION_TABLES),
            ("file_matches", "{work}/ddl_ld2.sql", '""', 1),
        ],
    },
]
