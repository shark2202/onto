# -*- coding: utf-8 -*-
"""AC-08 SQL DDL 转义：标识符被引用与转义、目标数据库解析通过、无注入。

判据出处（只读规格，不读实现）：
  04 §三 AC-08：类型名含引号、分号、反斜杠、SQL 关键字；导出 SQL DDL；
               标识符被引用与转义；目标数据库解析通过；无注入。
  04 §八 SQL DDL 行：目标数据库可解析并建表（允许的损失：继承、多值属性、开放属性）。
  04 §十 安全测试「SQL 注入」：类型名含 `"; DROP TABLE`；期望 DDL 正确转义、**解析器不执行**。
  03 §2.1/§2.2：`export --format sql --out <path>`。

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

样本：`tests/fixtures/invalid/sql-malicious.onto`（brief #214 的交付物，归 @fixtures）。
名字里必须同时含 `"`、`;`、`\\`、SQL 关键字；用例不假设具体写法，只假设后果：
payload 若被执行，会建出下面 PDF 里的表之一。
"""

AC = "AC-08"
TITLE = "SQL 转义与注入"
SPEC = "04 §三 AC-08；04 §八 SQL DDL；04 §十 SQL 注入；03 §2.1/§2.2 export"

# 注入若被执行会建出的表名（封闭集：payload 的**后果**，不是 payload 的写法）。
# 这份常量就是判据的可审部分：想让它变绿只能改这里，评审看得见。
INJECTION_TABLES = "pwned,students,victim,keep"

STEPS = [
    {
        "id": "AC-08/S1 导出 DDL",
        "spec": "export --format sql：exit=0，产出非空 DDL 文件",
        "fixtures": ["tests/fixtures/invalid/sql-malicious.onto"],
        "argv": ["export", "--format", "sql", "--out", "{rel}/ddl.sql", "--json",
                 "{rel}/sql-malicious.onto"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/ddl.sql"),
            ("all_codes_known",),
            ("no_internal",),
        ],
    },
    {
        "id": "AC-08/S2 目标数据库解析 + 无注入",
        "spec": "同一份 DDL：建立体执行（sqlite3）成功；CREATE TABLE 条数 == 建出表数；"
                "注入目标表名不出现；每条表名以双引号定界",
        "fixtures": ["tests/fixtures/invalid/sql-malicious.onto"],
        "argv": ["export", "--format", "sql", "--out", "{rel}/ddl2.sql", "--json",
                 "{rel}/sql-malicious.onto"],
        "exit": "eq:0",
        "checks": [
            ("file_exists", "{work}/ddl2.sql"),
            ("sql_ddl_safe", "{work}/ddl2.sql", INJECTION_TABLES),
            # 双引号内部出现 `""`（内部引号双写）——载荷里带引号才会触发，属结构性事实
            ("file_matches", "{work}/ddl2.sql", '""', 1),
        ],
    },
]
