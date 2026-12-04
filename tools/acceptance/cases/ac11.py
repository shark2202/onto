# -*- coding: utf-8 -*-
"""AC-11 事务写入非法数据后回滚：快照哈希与事务前一致、无临时文件残留、崩溃后快照可读。

判据出处：
  01 七、AC-11：事务中写入非法数据后回滚，快照哈希与事务前一致；崩溃模拟下不产生半写文件。
  01 R-10：begin/commit/rollback；失败不落盘；临时文件+原子替换；单写者锁。
  04 三、AC-11：已提交的快照；开启事务，写入非法数据，回滚；快照哈希与事务前一致；
               无临时文件残留；模拟崩溃后快照可读。
  03 §2.2：tx begin/commit/rollback、--id <tx>；03 §5.3：未提交事务在进程退出时回滚。
  03 §2.3：非法数据是 error 级诊断 ⇒ 写命令退出码 1。

崩溃模拟的做法：每次调用是一个新进程，`tx begin` 之后进程退出即"崩溃"（03 §5.3 语义），
因此在回滚之前先取证：非法写入被拒、快照哈希未变、无半写文件。
快照"可读"的证据取「文件哈希不变 + 无残留 + 基线可重放」——03 §2.1 未定义公开的快照读取命令，
缺读数入口的部分写进 handoff，不在这里自行编一个命令。
"""

AC = "AC-11"
TITLE = "事务回滚与原子写入"
SPEC = "01 §七 AC-11；01 R-10；04 §三 AC-11；03 §2.2/§2.3/§5.3"

STEPS = [
    {
        "id": "AC-11/S1 基线快照",
        "spec": "eval --out 于合法的 snapshot-base.onto：exit=0，产出快照文件，记录基线 sha256",
        "fixtures": ["tests/fixtures/tx/snapshot-base.onto"],
        "stage": ["tests/fixtures/tx/snapshot-base.onto", "tests/fixtures/tx/illegal-write.onto"],
        "cwd": "work",
        "argv": ["eval", "--json", "--out", "{work}/snapshot.json", "snapshot-base.onto"],
        "exit": "eq:0",
        "track": "{work}/snapshot.json",
        "checks": [
            ("file_exists", "{work}/snapshot.json"),
            ("all_codes_known",),
            ("sha_recorded", "baseline"),
        ],
    },
    {
        "id": "AC-11/S2 开启事务",
        "spec": "tx begin --json：exit=0；若返回事务标识则捕获（03 §2.2 支持 --id）",
        "cwd": "work",
        "argv": ["tx", "begin", "--json"],
        "exit": "eq:0",
        "capture": {"tx_id": ["data.tx_id", "data.id", "tx_id"]},
        "checks": [
            ("all_codes_known",),
        ],
    },
    {
        "id": "AC-11/S3 写入非法数据被拒（崩溃点）",
        "spec": "在事务中写 illegal-write.onto：exit 非 0、报 KEY-001 或 REF-001、"
                "且**失败不落盘**（快照 sha256 仍等于基线）—— 01 R-10 语义",
        "cwd": "work",
        "argv": ["eval", "--json", "--out", "{work}/snapshot.json", "illegal-write.onto"],
        "exit": "nonzero",
        "track": "{work}/snapshot.json",
        "checks": [
            ("any_code_in", ["ONTO-KEY-001", "ONTO-REF-001"]),
            ("all_codes_known",),
            ("no_internal",),
            ("sha_recorded", "unchanged"),
        ],
    },
    {
        "id": "AC-11/S4 回滚",
        "spec": "tx rollback [--id <tx>] --json：exit=0",
        "cwd": "work",
        "argv": ["tx", "rollback", "--json",
                 {"pair_if": "tx_id", "then": ["--id", "{tx_id}"], "else": []}],
        "exit": "eq:0",
        "checks": [
            ("all_codes_known",),
        ],
    },
    {
        "id": "AC-11/S5 回滚后核对",
        "spec": "回滚后：快照 sha256 与基线一致（04 AC-11 第一句）、无临时/锁文件残留（第二句）、"
                "基线可重放（崩溃后快照可用）",
        "cwd": "work",
        "argv": ["eval", "--json", "--out", "{work}/replay.json", "snapshot-base.onto"],
        "exit": "eq:0",
        "track": "{work}/snapshot.json",
        "checks": [
            ("sha_recorded", "unchanged"),
            ("no_temp_files",),
            ("file_exists", "{work}/replay.json"),
            ("all_codes_known",),
        ],
    },
]
