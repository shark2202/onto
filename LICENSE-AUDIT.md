# 依赖许可证审计（LICENSE-AUDIT）

> 服务需求：**N-10 许可证卫生**（01-需求.md §六）、R-14 / N-02（02-设计.md §17）。
> 判据不是“这份文档写了没问题”，而是 **`scripts/package.sh` 会在门禁失败时拒绝产出发布物**（退出码 1）。
> 本文只解释规则与现状；可执行的真值在脚本里。

## 一、范围与方法

| 项 | 内容 |
|---|---|
| 审计对象 | `Cargo.lock` 锁定的全部**非本工作区**依赖（`source != null`），含构建期 proc-macro |
| 不在范围 | 本工作区 6 个 crate（`onto-core` / `onto-lang` / `onto-export` / `onto-render` / `onto-cli` / `onto-mcp`）——它们的许可证是项目决策，见 §5 |
| 数据来源 | `cargo metadata --offline --format-version 1` 的 `license` / `license_file` 字段（不手抄、不凭记忆） |
| 生成物 | 发布包内 `LICENSES.md`（随 `scripts/package.sh` 生成，N-10 要求“随产物生成”） |
| 复核 | 见 §6 的复跑命令；清单任何一项变动都会让门禁重算 |

## 二、允许清单与判定规则（判据，可机检）

依赖的 SPDX 表达式按 `AND` / `OR` / 括号切成标识符，逐个判定：

| 类别 | 标识符 | 判定 |
|---|---|---|
| 宽松（允许） | `MIT` `Apache-2.0` `BSD-2-Clause` `BSD-3-Clause` `ISC` `Unlicense` `Zlib` `0BSD` `CC0-1.0` `Unicode-3.0` `CC-BY-4.0` | 通过 |
| 传染性（**拒绝**） | `GPL-*` `AGPL-*` `LGPL-*` `SSPL-*` `CPAL-*` `EPL-*` `MPL-*` `CDDL-*` `OSL-*` `RPL-*` `CC-BY-(NC\|SA\|ND)-*` | 失败，退出码 1 |
| 未知（**拒绝**） | 不在上两行的任何标识符，或 `license` 与 `license_file` 都缺 | 失败，退出码 1 |
| 坏输入 | metadata 不是合法 JSON | 退出码 5，**不吐栈**（dirty-input 纪律） |

两条设计取舍，写下来以免日后被“改松”：

- **未知 = 红，不是绿。** “没见过的许可证”只说明还没人裁决过，不说明可分发。
- **`OR` 不按“挑一个宽松的”放过。** 表达式整体必须每一项都在允许清单内；`MIT OR GPL-3.0` 这种双许可要在分发时**书面选定** `MIT`，选定动作属 §5 的许可证决策，不在门禁里偷偷替人选。

门禁的**会红**实证（本机实跑，非推断）：

```text
$ bash scripts/package.sh --license-check <把 syn 的 license 改成 GPL-3.0-or-later 的 metadata>
  DENY  syn 3.0.10  license=GPL-3.0-or-later
package: 许可证门禁失败（1 个依赖不在允许清单内；…）        EXIT=1

$ … --license-check <删掉 itoa 的 license 字段的 metadata>
  DENY  itoa 1.0.19  license=<缺失>                          EXIT=1

$ … --license-check <把 memchr 改成 WTFPL-9 的 metadata>
  DENY  memchr 2.8.3  license=WTFPL-9                         EXIT=1

$ … --license-check <截断成非法 JSON 的 metadata>
package: 读不了 metadata（Expecting property name …）          EXIT=5

$ … --license-check <真实 metadata>                            EXIT=0   # 控制组
```

> 复跑于 `90678b3`（P1 六件全部合入后）：四条 DENY/坏输入与上面**逐字节相同**，控制组 `EXIT=0`；依赖清单仍是 §三 的 11 个（`onto-render` / `onto-mcp` 未引入任何新依赖，发布物 1,446,032 字节、11 个依赖、0 copyleft）。门禁没有被 P1 改松。

## 三、依赖清单（现状：11 个传递依赖，0 个传染性）

| crate | version | license | 是否进入产物 | 判定 |
|---|---|---|---|---|
| `serde` | 1.0.229 | MIT OR Apache-2.0 | 是（运行期） | 允许 |
| `serde_core` | 1.0.229 | MIT OR Apache-2.0 | 是（运行期） | 允许 |
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | 是（运行期） | 允许 |
| `itoa` | 1.0.19 | MIT OR Apache-2.0 | 是（运行期） | 允许 |
| `memchr` | 2.8.3 | Unlicense OR MIT | 是（运行期） | 允许（分发取 MIT） |
| `zmij` | 1.0.23 | MIT | 是（运行期） | 允许 |
| `serde_derive` | 1.0.229 | MIT OR Apache-2.0 | 否（proc-macro，仅构建期） | 允许 |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | 否（proc-macro，仅构建期） | 允许 |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | 否（proc-macro，仅构建期） | 允许 |
| `syn` | 3.0.10 | MIT OR Apache-2.0 | 否（proc-macro，仅构建期） | 允许 |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | 否（proc-macro，仅构建期） | 允许（Unicode-3.0 是宽松许可，非传染） |

结论：**11/11 在允许清单内；0 个 copyleft；0 个未知。** 6 个进入二进制，5 个只在构建宿主上跑。

> `unicode-ident` 的 `Unicode-3.0` 是 Unicode 联盟的宽松许可（保留版权声明即可），**不是** GPL 家族；它只随 proc-macro 在构建期使用，不进入发布二进制。

## 四、特性最小集（02 §17 “最小特性集”）

`cargo tree -e features` 实测：本工作区**没有 optional feature / feature gate**，依赖只开默认特性 —— `serde` 的 `std`（+ `derive`）、`serde_json` 的 `std`。

**故意不开启**的 `serde_json` 特性，各有确定性后果：

| 特性 | 若开启的后果 | 决定 |
|---|---|---|
| `preserve_order` | 键序变成插入序，同一模型两次运行的字节可能不同 → 直接违反 04 §9.1 与 AC-09/AC-17 | 不开启（用默认的 BTree 排序） |
| `arbitrary_precision` | 数值序列化路径变化，快照哈希不可比 | 不开启 |
| `float_roundtrip` | 浮点格式化改变 → 黄金文件漂移 | 不开启 |

如实说明边界：真正“再砍依赖”（例如去掉 `serde` 的 `derive`）需要改**各 crate 自己的 `Cargo.toml`**，那不在本 brief 的 OWN 内（R1），且会波及 `#[derive(Serialize)]` 的写法。当前没有任何 optional feature 处于开启状态，所以“最小特性集”在本工作区是**已达成且可复跑**的（§6 第 3 条）。

## 五、本项目自身的许可证：**未选择**（阻塞分发，需裁决）

现状：仓库根**没有 `LICENSE` 文件**，`Cargo.toml` 也未声明 `license` 字段；README §九 已注明“尚未选择许可证”。

这是一条**未决项，不是已完成项**：

- 影响：产不出合法的对外分发（crates.io / npm / 二进制再分发都需要明确许可）；`cargo package` 会因缺 `license`/`license-file` 报警。
- 为什么我不自己定：选许可证是**对外承诺**，属“改许可”类决策，按分工必须由 @lead 或用户拍板；实现者自选会把法律风险转嫁给用户。
- 建议的默认（供裁决，不是我已执行的结论）：`MIT OR Apache-2.0`（Rust 生态惯例，与 §三 全部依赖同向，零兼容风险）。
- 代码来源：README §九 已声明“借鉴思路、不复制代码”；本审计未发现任何被复制的第三方源码，故无来源许可证负担。

→ 已在看板 `note` 给 @lead（seq 见 handoff）。

## 六、复跑

```bash
# 1) 生成发布物（内含 LICENSES.md + manifest.json），门禁不过则退出 1
bash scripts/package.sh

# 2) 只看清单（不构建）
cargo metadata --offline --format-version 1 > /tmp/meta.json
bash scripts/package.sh --license-check /tmp/meta.json

# 3) 特性最小集
cargo tree --offline -e features

# 4) 依赖树与锁文件一致性
cargo build --release --locked --offline -p onto-cli --bin onto
```

判据归属：本文件的规则由 `scripts/package.sh` 的 `license_gate()` 执行；改松门禁（扩大允许清单、把未知判绿）视为**改松判据**，需上板裁决（R7）。
