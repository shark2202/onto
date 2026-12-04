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
| 基线 commit | `95d05aa`（main） |

## 二、四组场景

采样方式：每组先跑 1 次预热丢弃，再取 n 次；`p50/p95/max` 为**墙钟**；峰值内存取 `/usr/bin/time -l` 的 `maximum resident set size`。

| # | 场景 | 规模 | 命令 | n | p50 | p95 | max | 峰值内存 | 退出码 | N-01 初定目标 | 判定 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 校验 `validate` | 1 万节点 / 5 万边 | `onto validate --json <m>` | 7 | **0.560 s** | 0.580 s | 0.580 s | 148 MB | 0 | ≤ 2 s | **PASS**（余量 3.4×） |
| 2 | 校验 `eval --json`（含 identity 全量序列化） | 1 万节点 / 5 万边 | `onto eval --json <m>` | 7 | 0.780 s | 0.930 s | 0.930 s | 464 MB | 0 | ≤ 2 s | **PASS**（余量 2.2×） |
| 3 | 路径查询 `query` | 1 万节点 / 5 万边 / 三跳 | `onto query 'Station -> Device -> Alarm' --format json` | — | — | — | — | — | **2** | ≤ 500 ms | **NOT-RUN**（未触发，见 §四） |
| 4 | 渲染 `render` | 2000 节点 / 5000 边 | `onto render --view schema --out <svg> <m>` | — | — | — | — | — | **2** | ≤ 3 s | **NOT-RUN**（未触发，见 §四） |
| 5 | 加载 `eval --json` | 10 万节点 / 10 万边 | `onto eval --json <m>` | 5 | 9.040 s | 9.790 s | 9.790 s | 1614 MB | 0 | “可加载”（无耗时目标） | **可加载** |
| 6 | 加载 `validate` | 10 万节点 / 10 万边 | `onto validate --json <m>` | 3 | 7.870 s | 7.990 s | 7.990 s | 736 MB | 0 | “可加载” | **可加载** |

模型：`scripts/gen-bench.py` 生成（确定性，两次运行 `cmp` rc=0）。
- 1 万节点 / 5 万边：`--stations 4000 --devices 5000 --alarms 1000 --alarms-per-device 9` → 计数 `{"entities":10000,"relations":50000,"types":3,"properties":11,"assertions":0}`，文件 1,195,683 字节。
- 10 万节点 / 10 万边：`--stations 40000 --devices 50000 --alarms 10000 --alarms-per-device 1`，文件 9,794,583 字节。

## 三、确定性（04 §9.1）

同一输入两次运行，stdout **逐字节相同**（`cmp` rc=0）：

| 模型 | sha256（两次相同） | stdout 字节 |
|---|---|---|
| 1 万节点 / 5 万边 | `dad670f47975d46ddbea98db48001189fb685ed8bbd053209da4f00964f7e3b4` | 3,038,451 |
| 10 万节点 / 10 万边 | `8d67f79cb654e03e81ba7839818bf4aa5c0ff167aeb49f9ffa37ec98b6197383` | 8,380,455 |

发布产物侧：`scripts/package.sh --verify-twice` 两次装配 `diff -r` 无差异；`cargo clean -p onto-{cli,core,lang,export}` 后全量重建，二进制 sha256 与清空前一致（`b073e9a1…`）。

## 四、未触发项（**不是通过**）

| 项 | 状态 | 实测证据 | 何时可判 |
|---|---|---|---|
| 路径查询 ≤ 500 ms | **NOT-RUN** | `onto query …` → exit **2**，stderr `未知命令 \`query\`：P0 只实现 eval / validate / …` | `onto query` 落地（P1 @query）后按本表第 3 行复跑 |
| SVG 渲染 ≤ 3 s | **NOT-RUN** | `onto render --view …` → exit **2**，stderr `未知参数 \`--view\`` | `onto render` 落地（P1 @render）后按本表第 4 行复跑 |
| 跨平台（Linux / Windows） | **NOT-RUN** | 本机仅有 macOS；未做交叉编译或 CI 矩阵 | 需 CI 或第二台机器；N-02 目前只有单平台证据 |
| 10 万节点**内存** | 无目标值 | 实测 1614 MB（`eval`，含 8.4 MB identity 序列化） | N-01 只给耗时目标，内存仅记录；若要设阈值需上板新增 |

**如实说明**：N-01 的四个初定目标里，本报告只核了 1 条（1 万节点/5 万边校验），另 2 条命令面不存在、1 条（跨平台）无环境。**不把 NOT-RUN 记成 PASS。**

## 五、风险与如实说明

1. **内存随模型线性增长，且目前没有上限闸门。** 10 万节点 1.6 GB（`eval` 含 identity 全量序列化；同规模 `validate` 736 MB）。按此斜率线性外推，100 万节点约 16 GB —— 会撞上本机 16 GB 的墙，且 02 §15.1 的“资源耗尽 → `ONTO-LIMIT-001`”目前**没有触发点**。这是待办，不是已解决项（属 `onto-core` graph/limit 的 OWN）。
2. **`eval --json` 的峰值内存包含 identity 序列化**（5 万边 → 3 MB stdout，10 万边 → 8.4 MB）。做内存优化前应先区分“图本身”与“输出缓冲”，否则会把输出成本误记到内核头上。
3. **brief 与 04 文档的口径差异**：brief #189 写“1 万节点/5 万边的 render”，04 §9.2 的渲染场景是 **2000 节点/5000 边**。本报告按 04 文档（判据源）记录；因 render 未实现，两套口径目前都无数据。
4. **未做统计显著性/多次冷启动分离**：第 1 次运行（冷页缓存）已丢弃；首次冷启动实测为 1.48 s（1 万/5 万 `eval`），仍低于 2 s 目标。

## 六、复跑

```bash
# 生成确定性基准模型（两次运行 cmp rc=0）
python3 scripts/gen-bench.py --stations 4000 --devices 5000 --alarms 1000 --alarms-per-device 9 \
  > target/bench/n10k-e50k.onto
python3 scripts/gen-bench.py --stations 40000 --devices 50000 --alarms 10000 --alarms-per-device 1 \
  > target/bench/n100k-e100k.onto

# 打包（离线，含许可证门禁）
bash scripts/package.sh --verify-twice

# 计时 + 峰值内存（macOS）
/usr/bin/time -l ./target/dist/onto-0.1.0-aarch64-apple-darwin/onto validate --json target/bench/n10k-e50k.onto

# 确定性
./target/dist/onto-0.1.0-aarch64-apple-darwin/onto eval --json target/bench/n10k-e50k.onto | shasum -a 256

# 未触发项（应看到 exit=2 + 未知命令/参数）
./target/dist/onto-0.1.0-aarch64-apple-darwin/onto query 'Station -> Device -> Alarm' --format json; echo "rc=$?"
```

> `target/bench/`（基准模型）与 `target/dist/`（发布产物）都在 `target/` 下 —— 该目录已在 `.gitignore` 内，**基线与产物不入库**；入库的只有生成器 `scripts/gen-bench.py` 与本报告。
