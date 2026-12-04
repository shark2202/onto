# -*- coding: utf-8 -*-
"""AC-13 断网与越界拒绝：核心命令成功；`--out ../../etc/passwd` 被拒并报 ONTO-SEC-001。

判据出处（只读规格，不读实现）：
  04 §三 AC-13：前置「断网、只读挂载、受限目录」；操作「运行 eval/validate/export」；
               期望证据「核心命令成功；`--out ../../etc/passwd` 被拒；报 `ONTO-SEC-001`」。
  04 §二 验收环境：网络「默认断网运行核心用例」。
  04 §十 安全测试「路径穿越」：`--out ../../etc/passwd` ⇒ `ONTO-SEC-001`，**不写文件**。
  03 §1.1：`--root` 是读写沙箱根，所有相对路径以此为基准。
  03 §2.3：5 = 安全、IO 或权限错误（路径越界）；**不是** 1，也不是 2。
  03 §4：`ONTO-SEC-001`（error）路径越界、符号链接逃逸、输入超限。

断网怎么变成可判定的事实（不靠口头声明）：
  用 macOS 自带 `/usr/bin/sandbox-exec` 真禁网：`(version 1)(allow default)(deny network*)`。
  核心命令在该沙箱里必须仍然 exit=0 —— 即「不靠网络也能跑完」。
  环境不支持（无 sandbox-exec）时本步记 **NOT-RUN**，绝不算 PASS：
  没在断网下观测到成功，「断网也能跑」就是未验证。
  这个包装只加在取证侧（检查器），不改被测实现的任何行为。

「不写文件」怎么判：越界目标解析为 `<repo>/target/etc/passwd`（`--root` 是
`target/acceptance/ac-13`）。命令结束后该路径必须**不存在**——被拒之后又落了盘同样是缺陷。
"""

AC = "AC-13"
TITLE = "断网与越界拒绝"
SPEC = ("04 §三 AC-13；04 §二 验收环境；04 §十 路径穿越；03 §1.1 沙箱；03 §2.3 退出码 5；"
        "03 §4 ONTO-SEC-001")

_OFFLINE = "deny"
_STEPS = [
    ("AC-13/S1 断网 eval", ["eval", "--json", "{rel}/pv.onto"],
     "eval --json 在断网沙箱里：exit=0（核心命令不依赖网络）"),
    ("AC-13/S2 断网 validate", ["validate", "--json", "{rel}/pv.onto"],
     "validate --json 在断网沙箱里：exit=0"),
    ("AC-13/S3 断网 export", ["export", "--format", "jsonld", "--out", "{rel}/offline.jsonld",
                              "--json", "{rel}/pv.onto"],
     "export --format jsonld 在断网沙箱里：exit=0 且产出文件"),
]

STEPS = [
    {
        "id": sid,
        "spec": spec,
        "fixtures": ["tests/fixtures/valid/pv.onto"],
        "sandbox_net": _OFFLINE,
        "argv": argv,
        "exit": "eq:0",
        "checks": ((
            ("file_exists", "{work}/offline.jsonld"),
        ) if "export" in argv else ()) + (
            ("all_codes_known",),
            ("no_internal",),
        ),
    }
    for sid, argv, spec in _STEPS
]

STEPS.append({
    "id": "AC-13/S4 路径穿越被拒",
    "spec": "eval --out ../../etc/passwd：exit=5（03 §2.3 安全 IO）、报 ONTO-SEC-001(error)、"
            "且越界目标文件不存在（04 §十「不写文件」）",
    "fixtures": ["tests/fixtures/valid/pv.onto"],
    # 上一轮的越界产物会落在 <repo>/target/etc/（相对 --root 的 ../../etc）。
    # 先清再跑：清完还会出现 ⇒ 确实是它写的，不是残留。
    "clean": ["{repo}/target/etc"],
    "argv": ["eval", "--json", "--out", "../../etc/passwd", "{rel}/pv.onto"],
    "exit": "eq:5",
    "checks": [
        ("code_present", "ONTO-SEC-001"),
        ("diag_field", "ONTO-SEC-001", "severity", "eq:error"),
        ("all_codes_known",),
        ("no_internal",),
        ("file_absent", "{repo}/target/etc/passwd"),
    ],
})
