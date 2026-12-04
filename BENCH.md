# 基准报告（BENCH）

> 服务需求：**N-01 性能基线**（01-需求.md §六）、**AC-14**（04-验收与测试.md §一）、**N-02 可移植性**。
> 规则：**超限不是自动失败，但必须说明原因；不得静默修改目标**（04 §9.2）。本文只写实测，不写期望。

## 一、参考机器

| 项 | 值 |
|---|---|
| CPU | Apple M5 |
| 内存 | 16 GB |
| 系统 | macOS 26.7.1（25G241） |
| 工具链 | rustc 1.97.1 (8bab26f4f 2026-07-14) / cargo 1.97.1 |
| 平台 | `aarch64-apple-darwin`（单文件二进制，除 `libSystem` 外无动态依赖） |
| 构建 | `release`（LTO=fat、codegen-units=1、panic=abort、strip=symbols） |
| 基线 commit | `90678b3`（main，P1 六件全部合入之后） |
| 二进制 | `target/release/onto`，1,446,032 字节，sha256 `ceb8bf540e4ce7f8…`（全量 `cargo clean` 后重建仍同值，见 §三） |

**为什么必须是 release**：验收器（`tools/acceptance/run.sh`）在非 release 二进制上把 `bench_under` 降级为「仅记录，不参与 N-01 比对」。所以 **debug 数字不是同一把尺子**，N-01 的判定只认本节的 release 实测。

## 二、六组场景

采样方式：每组先跑 1 次预热丢弃，再取 n 次；`p50/p95/max` 为**墙钟**；峰值内存取 `/usr/bin/time -l` 的 `maximum resident set size`。

| # | 场景 | 规模 | 命令 | n | p50 | p95 | max | 峰值内存 | 退出码 | N-01 初定目标 | 判定 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 校验 `validate` | 1 万节点 / 5 万边 | `onto validate --json <m>` | 7 | **0.575 s** | 0.608 s | 0.613 s | 140 MB | 0 | ≤ 2 s | **PASS**（余量 3.5×） |
| 2 | 校验 `eval --json`（含 identity 全量序列化） | 1 万节点 / 5 万边 | `onto eval --json <m>` | 7 | **0.786 s** | 0.801 s | 0.802 s | 444 MB | 0 | ≤ 2 s | **PASS**（余量 2.5×） |
| 3 | 路径查询 `query`（结案） | 1 万节点 / 5 万边 / 三跳，**结果 45000 行** | `onto query 'Station -> Device -> Alarm' <m> --format json --limit 50000` | 7 | **0.697 s** | 0.731 s | 0.736 s | 292 MB | 0 | ≤ 500 ms | **超限 1.39×**（原因见 §五，目标未改） |
| 3′ | 同上但**不加 `--limit`**（默认上限 100） | 同上 | `onto query 'Station -> Device -> Alarm' <m> --format json` | 7 | 0.630 s | 0.643 s | 0.647 s | 157 MB | **5** | ≤ 500 ms | 不计时判定：结果被上限挡住（`ONTO-LIMIT-001`，见 §五 注 1） |
| 4 | 渲染 `render --view instance`（结案，主行） | 2000 节点 / 5000 边**全渲染** | `onto render --view instance --out <svg> <m>` | 7 | **0.059 s** | 0.061 s | 0.061 s | 30 MB | 0 | ≤ 3 s | **PASS**（余量 51×；SVG 3,075,009 B） |
| 4′ | 渲染 `render --view schema`（对照行） | 同上（类型层 17 节点/16 边） | `onto render --view schema --out <svg> <m>` | 7 | 0.043 s | 0.048 s | 0.050 s | 24 MB | 0 | ≤ 3 s | PASS（SVG 12,652 B） |
| 5 | 加载 `eval --json` | 10 万节点 / 10 万边 | `onto eval --json <m>` | 5 | 9.232 s | 10.064 s | 10.255 s | 1305 MB | 0 | “可加载”（无耗时目标） | **可加载** |
| 6 | 加载 `validate` | 10 万节点 / 10 万边 | `onto validate --json <m>` | 3 | 7.792 s | 7.837 s | 7.843 s | 704 MB | 0 | “可加载” | **可加载** |

**本表就是 `bash scripts/package.sh --bench` 的输出**（目标值从 01 N-01 抄来、写在脚本里，超限退 1 并指向本文 §五）。没有第二条取数路径。

**与上一版（基线 commit `95d05aa`）的差异**：P1 合入后代码变了，组 1/2/3/5/6 全部重跑，本表数字是 `90678b3` 的；旧值留档在此供比对 ——

| 组 | 旧 p50（`95d05aa`） | 新 p50（`90678b3`） | 旧/新 峰值内存 |
|---|---|---|---|
| 组 1 | 0.560 s | 0.575 s | 148 MB → 140 MB |
| 组 2 | 0.780 s | 0.786 s | 464 MB → 444 MB |
| 组 5 | 9.040 s | 9.232 s | 1614 MB → 1305 MB |
| 组 6 | 7.870 s | 7.792 s | 736 MB → 704 MB |

**同二进制重复运行的波动（如实给出，不做平滑）**：同一份 sha256 的二进制作**四轮**全量采样，p50 区间 —— 组 1 `0.572–0.582 s`（±1%）、组 2 `0.784–0.864 s`（跨度 **10.2%**，四轮里最大的一项）、组 3 `0.697–0.718 s`（3%）、组 5 `9.057–9.242 s`（2.0%）、组 6 `7.745–7.938 s`（2.5%）；组 4 `0.059–0.062 s`。这是机器负载抖动，不是代码变化（二进制逐字节相同）。**推论：单次读数判不了 1% 量级的变化**；本文所有判定余量都在 1.39× 以上，不受影响，但组 2 若要贴近 2 s 目标时须回到多轮中位数。

模型：`scripts/gen-bench.py` 生成（确定性，两次运行 `cmp` rc=0）。
- 1 万节点 / 5 万边：`--stations 4000 --devices 5000 --alarms 1000 --alarms-per-device 9` → 计数 `{"entities":10000,"relations":50000,"types":3,"properties":11,"assertions":0}`，文件 1,195,683 字节，sha256 `573bb5cb…`。
- 10 万节点 / 10 万边：`--stations 40000 --devices 50000 --alarms 10000 --alarms-per-device 1`，文件 9,794,583 字节，sha256 `981b9824…`。
- 2000 节点 / 5000 边（04 §9.2 渲染场景）：`--stations 800 --devices 1000 --alarms 200 --alarms-per-device 4` → 800+1000+200 = 2000 节点、1000+1000×4 = 5000 边，文件 206,029 字节，sha256 `6dbf1c55…`。

**组 4 为什么把主行换成 `instance`**：04 §9.2 的「2000 节点、5000 边」是**模型规模**，而 `--view schema` 只渲染类型层（17 节点 / 16 边、12.6 KB），跟 2000/5000 这个规模无关 —— 拿它当第 4 组等于把规模口径偷换成类型层。所以主行改用 `--view instance`（真把 2000 节点 / 5000 边画出来，3.08 MB），`schema` 保留为对照行。**目标（≤ 3 s）一个字没改**，改的是「测的是不是真场景」。

## 三、确定性（04 §9.1）

同一输入两次运行，stdout **逐字节相同**（`cmp` rc=0）：

| 模型 / 命令 | sha256（两次相同） | stdout 字节 |
|---|---|---|
| 1 万节点 / 5 万边 `eval --json` | `dad670f47975d46ddbea98db48001189fb685ed8bbd053209da4f00964f7e3b4` | 3,038,451 |
| 10 万节点 / 10 万边 `eval --json` | `8d67f79cb654e03e81ba7839818bf4aa5c0ff167aeb49f9ffa37ec98b6197383` | 8,380,455 |
| 1 万节点 / 5 万边 `query` 三跳（`--limit 50000`） | `6177409a5af30bb32331fea2c938230b5bcef57e2ab5f0373edaa706f6fd6c3c` | 11,205,249 |
| 2000/5000 `render --view instance` | `31126b4d159e74a541adb2515532497139276cd14719678961a0cbf4e129f513` | 3,075,009（SVG 文件） |

`eval` 两行的 sha256 与上一版报告（`95d05aa`）**逐字节相同** —— P1 没有动这两条命令的输出面。

发布产物侧：`scripts/package.sh --verify-twice` 两次装配 `diff -r` 无差异；**全量 `cargo clean` 后整仓重建**，二进制 1,446,032 字节、sha256 `ceb8bf540e4ce7f81713b4a9b1f2298062ebd80424e9438be3d72e8a806dab8e`，与清空前同值。

> **踩过的坑（写下来免得下一个人假绿）**：先试的是 `cargo clean -p onto-{cli,core,lang,export,render,mcp}`（report 打印「Removed 5764 files, 719.8MiB」），紧接着 `cargo build --release` **只用了 0.02 s**、`target/release/onto` 的 mtime 没变 —— 也就是**没真重建**，那次「sha256 与清空前一致」是自己跟自己比。改用全量 `cargo clean`（真删掉 `target/`）后重建，才拿到上行的真值。**判「重建后一致」必须先确认产物 mtime 变了。**

## 四、未触发项（**不是通过**）

第 3 组与第 4 组**已结案**（不再是 NOT-RUN）：

| 原 NOT-RUN 项 | 结案状态 | 实测证据 | 指向 |
|---|---|---|---|
| 路径查询 ≤ 500 ms | **已触发 → 超限 1.39×**（四轮 1.39–1.44×） | 见 §二 第 3 行（p50 0.697 s / max 0.736 s / rc=0 / 45000 行） | 原因与影响见 §五 |
| SVG 渲染 ≤ 3 s | **已触发 → PASS** | 见 §二 第 4 行（p50 0.059 s / max 0.061 s / rc=0 / 3.08 MB SVG） | — |

仍**未触发**的项（不折算 PASS）：

| 项 | 状态 | 实测证据 | 何时可判 |
|---|---|---|---|
| 跨平台（Linux / Windows） | **NOT-RUN** | 本机仅有 macOS；未做交叉编译或 CI 矩阵 | 需 CI 或第二台机器；N-02 目前只有单平台证据 |
| 10 万节点**内存** | 无目标值 | 实测 1305 MB（`eval`，含 8.38 MB identity 序列化；同规模 `validate` 704 MB） | N-01 只给耗时目标，内存仅记录；若要设阈值需上板新增 |

**如实说明**：N-01 的四个初定目标里，本报告现在核了 **3 条**（校验 2 s / 查询 500 ms / 渲染 3 s），其中 **1 条超限**（查询）；第 4 条（跨平台）无环境。**不把 NOT-RUN 记成 PASS，也不把超限记成 PASS。**

## 五、超限项：路径查询（**目标未改**）

| 项 | 值 |
|---|---|
| 目标（01 N-01 / 04 §9.2，**原样保留**） | ≤ 500 ms |
| 本节实测（`90678b3`，release，`target/bench/n10k-e50k.onto`） | p50 **697–718 ms**（四轮区间；表内那轮 697 ms） / max 736 ms → 超限 **1.39–1.44×** |
| 验收器实测（`tools/acceptance/run.sh`，release，`--root` 沙箱内生成的 `scale-10k50k`） | AC-14/S3 = **1013.7 ms** → 超限 **2.03×**（`org/verdicts/AC-14.bench.json`） |
| 结果规模（04 §9.2 要求记录的「结果行数」） | **45000 行**，JSON 11,205,249 字节 |

**原因（拆分实测，不是推测）**：同一模型上逐段测量同一份二进制 ——

| 测的动作 | p50 | 相对缺口 |
|---|---|---|
| `validate --json`（只有解析+校验，**查询为 0**） | 0.574 s | 冷加载基线 |
| `query` 三跳 `--limit 1`（枚举 45000 条路径但不序列化） | 0.651 s | +77 ms |
| `query` 三跳 `--limit 50000 --format json`（11.2 MB） | 0.709 s | **+135 ms** |
| `query` 两跳 `Station -> Device --limit 50000`（775 KB） | 0.597 s | +23 ms |

即：**查询本身只花 135 ms（目标的 27%），697–709 ms 里的 574 ms（≈81%）是每次进程启动后重新解析 1.2 MB 模型。** 超限的主因不是查询算法，是「一次性 CLI 进程每次重付冷加载」—— 这一点由「`validate` 这个不查询的命令也要 574 ms」直接证明。

**影响（三条，都是可验的）**：

1. 发布物是短命进程，**每调一次 `query` 都付 0.57 s 冷加载**；这就是最终用户体感的 ~0.7 s。
2. 长驻进程（MCP 会话，模型已在内存里）不付这笔 —— **但这是推断，本报告未在 MCP 会话里实测查询耗时**，不作为证据。
3. 45000 行的结果集本身要 58 ms 序列化 + 11.2 MB 输出缓冲（峰值内存 291 MB，远高于同模型 `validate` 的 140 MB）；默认上限 100 会把这类查询直接挡成 exit=5（见注 1），所以「大结果查询」不是默认路径。

**后续处理（不在本 brief 的 OWN 内，列出来给 @lead 派工，不是我改的）**：

- (a) 进程内复用图/缓存（`crates/**` 属 LOCK）：能把 ~0.7 s 压到 ~135 ms，是唯一能真正达标的路径。
- (b) 目标本身**是否校准**属 @lead/用户裁决 —— 01 N-01 原文已写明「初定目标，**P1 结束时用完整基准场景校准**」。**我没有自己改 500 ms 这个数**；本文与 01/04 一致地写着 500 ms。若裁决为改，那是新裁决，不是本报告顺手改的。
- (c) 验收器侧的机读门（下一段）需要 @acceptance 补一行，否则 release 口径会一直红。

**注 1（默认上限）**：`onto query 'Station -> Device -> Alarm' <m> --format json` 不加 `--limit` 时 **exit=5**，诊断 `ONTO-LIMIT-001`「查询结果 45000 行超过上限 100」。这是**设计行为**（02 §8.2），不是缺陷；但它意味着 §二 第 3 行的命令**必须显式带 `--limit`**，否则量到的是一个 315 字节的错误信封，不是查询。本节两个口径都记了（第 3 行与第 3′ 行）。

**注 2（验收器仍红，原因在 LOCK 侧）**：`tools/acceptance/cases/ac14.py` 要求「超限时必须把理由写进该文件的 `OVER_TARGET_REASONS`，否则红」（04 §9.2 末句的反向门）。该文件在 `tools/**`，属本 brief 的 **LOCK**，我一个字没动。后果是：**release 口径全量 verdict = 16 PASS / 1 FAIL / 0 NOT-RUN，唯一红就是 AC-14/S3**（debug 口径是 17/0/0，因为 debug 不参与比对）。04 §9.2 要求的「在验收报告中说明原因、影响和后续处理」**本文已经写了**（就是本节）；`OVER_TARGET_REASONS` 的那一行需 @acceptance 或 @lead 补，我不越界。

## 六、风险与如实说明

1. **内存随模型线性增长，且目前没有上限闸门。** 10 万节点 1305 MB（`eval` 含 identity 全量序列化；同规模 `validate` 704 MB）。按此斜率线性外推，100 万节点约 13.1 GB —— 会撞上本机 16 GB 的墙，且 02 §15.1 的“资源耗尽 → `ONTO-LIMIT-001`”目前**没有触发点**。这是待办，不是已解决项（属 `onto-core` graph/limit 的 OWN）。
2. **`eval --json` 的峰值内存包含 identity 序列化**（5 万边 → 3.0 MB stdout，10 万边 → 8.38 MB）。做内存优化前应先区分“图本身”与“输出缓冲”，否则会把输出成本误记到内核头上。
3. **brief 与 04 文档的口径差异（已按 04 记录）**：brief #189 写“1 万节点/5 万边的 render”，04 §9.2 的渲染场景是 **2000 节点/5000 边**。本报告按 04 文档（判据源）记录，并按 04 §9.2 的 `instance` 视图取数（§二 组 4）；两套口径现在都有数据，结论一致（0.059 s / 0.043 s，均远低于 3 s）。
4. **未做统计显著性/多次冷启动分离**：第 1 次运行（冷页缓存）已丢弃；首次冷启动实测为 1.48 s（1 万/5 万 `eval`，`95d05aa` 口径，本版未重测）。
5. **重复采样的波动**见 §二 末段（四轮 p50 区间；组 2 跨度 10.2% 是最大的一项）。本文所有判定余量都在 1.39× 以上，不受这个抖动影响；组 2 若要贴近 2 s 目标时需回到多轮中位数。
6. **本文不记录跨平台数字**（只有 macOS），N-02 的跨平台项仍是 NOT-RUN。

## 七、复跑

```bash
# ── 一条命令跑完这一节（建 release、生成模型、六组采样、对目标比对；超限退 1）──
bash scripts/package.sh --bench

# 打包（离线，含许可证门禁；与本报告无关，同一脚本另一条路径）
bash scripts/package.sh --verify-twice
```

下面是手工做的部分（想单独看某一项时用；模型由 `--bench` 顺带生成，也可自己生成，同参数逐字节相同）：

```bash
mkdir -p target/bench
python3 scripts/gen-bench.py --stations 4000 --devices 5000 --alarms 1000 --alarms-per-device 9 \
  > target/bench/n10k-e50k.onto
python3 scripts/gen-bench.py --stations 40000 --devices 50000 --alarms 10000 --alarms-per-device 1 \
  > target/bench/n100k-e100k.onto
# 04 §9.2 渲染场景：800+1000+200 = 2000 节点；1000+1000*4 = 5000 边
python3 scripts/gen-bench.py --stations 800 --devices 1000 --alarms 200 --alarms-per-device 4 \
  > target/bench/n2k-e5k.onto

# 注意：必须用 release。debug 二进制的 bench 数字验收器只记录、不比对。
cargo build --release --locked -p onto-cli --bin onto --offline

# 计时 + 峰值内存（macOS）
B=./target/release/onto
/usr/bin/time -l $B query 'Station -> Device -> Alarm' target/bench/n10k-e50k.onto --format json --limit 50000 >/dev/null
/usr/bin/time -l $B render --view instance --out target/bench/big.svg target/bench/n2k-e5k.onto >/dev/null

# 确定性
$B eval --json target/bench/n10k-e50k.onto | shasum -a 256

# 二进制可复现（必须先确认 mtime 真的变了，见 §三 的坑）
cargo clean && cargo build --release --locked -p onto-cli --bin onto --offline
shasum -a 256 target/release/onto   # 期望 ceb8bf540e4ce7f81713b4a9b1f2298062ebd80424e9438be3d72e8a806dab8e
```

> `target/bench/`（基准模型）与 `target/dist/`（发布产物）都在 `target/` 下 —— 该目录已在 `.gitignore` 内，**基线与产物不入库**；入库的只有生成器 `scripts/gen-bench.py` 与本报告。
