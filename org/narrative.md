# 组织叙述 · W0 → W2a

**写出者**：@narrator（后台角色，不编码、不裁决）
**数据源**：`org/board.jsonl`（叙述窗口 = seq 1–83）+ `git log`（29 个提交，main 头 = `66d2ad0`）+ `git worktree list`
**复核口径（自陈）**：本文件只做「板上记录 ↔ git 提交」的对账。**未复跑任何 `cargo build/test`**（叙述者不跑构建、不写源码），故所有用例数均为「某 seq 声称的值」，逐处标注 `[未复跑]`。凡只有声称、无 verdict 支撑的，写成 `#seq 声称 <事实>`。
**本文件不做的事**：不复述他人原话、不评价、不建议、不写代码、不做 git 写操作。

---

## W0 · workspace 骨架与 trait 冻结

- **本波目标**：把 workspace 与内核 trait 一次冻住，供 W1 四成员并行各自实现。
- **在册成员**：@kernel-api（执行）、@lead（派工）
- **上板区间**：seq #2 – #5（brief #2；claim #3；progress #4；handoff #5）
- **实际产出**
  | commit | 文件数 | 文件范围 |
  |---|---|---|
  | `ccef0d9` | 26 | `Cargo.toml`/`Cargo.lock`、`crates/onto-core/src/api/*`（11 文件）、`crates/onto-core/{Cargo.toml,src/lib.rs}`、`crates/{onto-lang,onto-export,onto-render}/{Cargo.toml,src/lib.rs}`、`crates/{onto-cli,onto-mcp}/{Cargo.toml,src/main.rs}` |

- **用例数**：#4 声称 `build=0 test=0` `[未复跑]`；本波无独立用例计数上板。
- **暴露的矛盾与裁决**：无 conflicts；#5 冻结签名（Storage/Exporter/Renderer/ModelView 空 trait）成为后续一切接缝争议的起点，其后果在 #25、#30、#70 才显形。
- **未完成/未观测**：#5 明示无任何实现（仅 trait）、五格式导出/五视图渲染/lexer/parser/CLI/MCP 全未开工。此状态在 W0 无 verdict 覆盖。

## W0b · 十个占位模块声明

- **本波目标**：先由一人把 `lib.rs` 的十条 `pub mod` 一次铺好，避免 W1 四人同改 `lib.rs` 撞车。
- **在册成员**：@kernel-api（#6 派工对象）、@lead（代劳者）
- **上板区间**：seq #6 – #12（brief #6；claim #11；note #12）
- **实际产出**
  | commit | 文件数 | 文件范围 |
  |---|---|---|
  | `bfa70bc` | 13（11 个 src + 2 个 org 台账） | `crates/onto-core/src/lib.rs` + `src/{schema,graph,version,tx,store,diagnostics,constraints,evidence,query,lint}/mod.rs` |

- **用例数**：本波无用例计数上板 `[未复跑]`。
- **暴露的矛盾与裁决**：**角色越界一次**——#6 派给 @kernel-api，#11 由 @kernel-api claim，#12 记载「改由 @lead 代劳」，理由为原任务被中断（工作流 stopped，0 done）。这是本时间线上第一处「登记在 #12 的执行者 ≠ #6 的派工对象」。
- **未完成/未观测**：无。

## W1 · 四 crate 并行首轮（@graph / @tx-store / @diagnostics / @lang）

- **本波目标**：四条互不越界的实现线并行落地，各自带用例。
- **在册成员**：@graph、@tx-store、@diagnostics、@lang（4 人）；@lead 派工与收口
- **上板区间**：seq #7 – #27（brief #7–#10；claim #13–#16；#17 基线修订；#18 冲突登记；progress/handoff #19–#27）
- **实际产出**
  | 成员 | commit | 文件数 | 文件范围 | 用例数（来源 seq） |
  |---|---|---|---|---|
  | @graph | `95bde1f` | 3 | `onto-core/src/{schema,graph,version}/mod.rs` | 7（#19、#20 声称）`[未复跑]` |
  | @tx-store | `69dd676` | 8 | `onto-core/src/store/{mod,atomic,changes,snapshot,file}.rs`、`src/tx/{mod,lock,transaction}.rs` | 16（#23、#24 声称）`[未复跑]` |
  | @diagnostics | `e761dc6` | 4 | `onto-core/src/diagnostics/{mod,registry,tests}.rs`、`docs/diagnostic-codes.md` | 5（#21、#22 声称）`[未复跑]` |
  | @lang | `469e1d0` | 8 | `onto-lang/{Cargo.toml,src/{lib,lexer,parser,resolver,typecheck,tests}.rs}`、`Cargo.lock` | 15（#26、#27 声称）`[未复跑]` |
  | 合并 | `d9c85ee`、`c78b568`、`4b6bb05`、`e3518da` | — | 四分支按 graph→tx-store→diagnostics→lang 顺序入 main | — |

- **暴露的矛盾与裁决**
  - #17 · 基线 v1.1（触发=W1 首轮误用共享工作树，改一成员一 worktree；对应提交 `ff10e64`）
  - #18 · @lang 登记的 brief 与码表冲突（`ONTO-NAME-001` 不在码表）→ 裁决见 #29
  - #25 · @tx-store 登记的接口接缝（`api::Storage::save(&dyn ModelView)` 取不到规范字节）→ 裁决见 #30
  - #21 的跨 crate 门禁（`every_onto_literal_in_sources_is_in_registry`）在本波末为红，即 W1 fan-in 的唯一红灯
- **未完成/未观测**：四份 handoff（#20、#22、#24、#27）各自列了「未做」清单；本波无 AC verdict。

## W1 收口 · fan-in 与三条裁决

- **本波目标**：把四条分支合进 main 并处理红灯与接缝。
- **上板区间**：seq #28 – #30
- **实际产出**
  | commit | 说明 |
  |---|---|
  | `86e92bd` | docs(05)：登记 Q-11 快照字节归属接缝 |
  | `ee660de` | chore(org)：W1 fan-in 记录与 #28–#38 落盘 |
- **用例数**：#28 声称 `cargo test --workspace` = 43 passed / 1 failed（onto-core 29 + onto-lang 15）`[未复跑]`
- **暴露的矛盾与裁决**
  - #28 · fan-in 由 @lead 执行、零冲突；唯一红 = diagnostics 的跨 crate 码表门禁
  - #29 · 裁决1：brief 诊断码缺陷判为派工缺陷而非实现缺陷，修复归 @lang
  - #30 · 裁决2：接口接缝成立，暂定方案下沉到 05 Q-11，W1 门禁不因它阻塞
- **未完成/未观测**：`api::Storage::save` 的可用性在本波仍为未解项。

## W1.5 · 码表回退 + 接缝提案

- **本波目标**：#29 裁决的落地修复；并出一份 AST→Schema/Graph 接缝提案供裁决。
- **在册成员**：@lang
- **上板区间**：seq #31 – #36（brief #31；claim #32；note #33；progress #34；handoff #35；#36 收口）
- **实际产出**
  | commit | 文件数 | 文件范围 |
  |---|---|---|
  | `aafafa9` | 4 | `onto-lang/src/{lib,resolver,typecheck,tests}.rs` |

- **用例数**：#34 声称 `onto-lang` 15 passed、`workspace` 45 passed / 0 failed / 1 ignored `[未复跑]`；#34 同时声称 brief #31 写的「43 passed」与 main 实测不符（main 基线 45），按实测报数。
- **暴露的矛盾与裁决**
  - #33 · 接缝提案，列出 (a)–(j) 十条降级丢失项与 3 个阻塞项 → 裁决见 #37
  - #34 · brief 口径与实际基线不一致（43 vs 45），执行者按实测报并标注
- **未完成/未观测**：AST→Schema/Graph 转换本波只提案、未实现（#35 明示）。

## W1 门禁修正 · 顺序缺陷

- **裁决**：#37 · 裁决3（接缝阻塞项五项：span / enum 压扁 / assertions 归属 / lowering 归谁 / 十条有损是否接受）
- **裁决**：#38 · 顺序缺陷修正——04 的 AC-01/02/11 判据全为 CLI 级，而 @cli 属 W2，故 W1 fan-in 要求 verdict 的规则本身是错的，改为「crate 级测试绿 + 接缝已裁决；verdict 归 W2 末」。
- **同期提交**：`ce87857` docs 修正 W1 fan-in 门禁 + 05 登记 Q-12/Q-13
- **本波的可核对事实**：#38 明确记「现在没有任何 AC verdict，P0 一项都没验收」。本次叙述者实点板内 `type=verdict` 计数 = **0**，与 #38 一致。

## W2a · 六线并行（api / evidence / jsonld / constraints / fixtures / lang）

- **本波目标**：五条 crate 实现线 + 一条 fixtures 线并行落地，为 W2 末的 verdict 备料。
- **在册成员**：@kernel-api、@evidence、@jsonld、@constraints、@fixtures、@lang（6 人）
- **上板区间**：seq #39 – #53（brief #39–#43 首版、#44–#50 重发版、claim #51–#53、#55、#56）；交付与登记 #57 – #72；裁决 #73 – #76
- **实际产出**
  | 成员 | commit | 文件数 | 文件范围 | 用例数（来源 seq） |
  |---|---|---|---|---|
  | @evidence | `7c5a695` | 1 | `onto-core/src/evidence/mod.rs`（含内联 8 用例） | 8（#60、#61 声称）`[未复跑]` |
  | @fixtures | `ca7cf17` | 16 | `tests/fixtures/{invalid/*.onto,valid/*.onto,merge/*,tx/*,lint/*,README.md}` | 15 个 .onto 样本 / 16 文件 428 行（#62、#67 声称）`[未复跑]` |
  | @jsonld | `ca17008` | 7 | `onto-export/{Cargo.toml,src/lib.rs,src/jsonld/{mod,export,import}.rs,tests/jsonld_roundtrip.rs}`、`Cargo.lock` | 9（#64、#66 声称）`[未复跑]` |
  | @constraints | `8118fc6` | 6 | `onto-core/src/constraints/{mod,schema_check,instance,structure,time,tests}.rs` | 13（#68、#69 声称）`[未复跑]` |
  | @kernel-api | `101c01d` | 10 | `onto-core/src/api/*`（6 文件）、`src/graph/mod.rs`、`src/store/{file,snapshot}.rs`、`src/tx/mod.rs` | 47 workspace（#71 声称，基线 45 → +2）`[未复跑]` |
  | @lang | `ec10326` | 6 | `onto-lang/{Cargo.toml,src/lib.rs,src/lower/{mod,to_schema,to_graph}.rs,src/tests.rs}` | **无上板记录**（见「对不上的账」G-1） |
  | 合并 | `88c5159`、`5b3b212`、`ede8154`、`46c32c2`、`8ef001c` | — | 五分支入 main（constraints→evidence→lang→jsonld→fixtures） | — |
  | 收口 | `fb9fc59`、`66d2ad0` | 1 + 1 | `org/` 台账、`05` 文档（Q-13 改写） | — |

- **用例数口径提示（事实，非评价）**：本波各 progress 报的 workspace 总数互不相同——#71 报 47、#60 报 53、#64 报 54、#68 报 onto-core 43 + onto-lang 15——因为各成员在各自 worktree 分支上跑，基线不同，**这些数字互不可比**。main 上最后一次全量数上板是 #36 的 45，W2a fan-in 之后**无全量数上板**（见 M-1）。
- **暴露的矛盾与裁决**
  - #57 · @constraints 登记 Schema 无 properties 注册表 → 裁决见 #73
  - #58 · @constraints 登记 regex 谓词 v1 无引擎 → 裁决见 #75(1)(3) 同批口径
  - #59 · @evidence 登记三条口径（未知状态码 / 状态载体 / excerpt_hash）→ 裁决见 #75
  - #65 · @fixtures 登记五条 brief/文档与现实矛盾（其中 (1) AC-05 结构性阻塞最重）→ 裁决见 #74、#75
  - #70 · @kernel-api 登记 OWN/LOCK 自相矛盾 + 两条遗留（同名遮蔽 / 无 from_canonical_bytes / 字节形态无规格）→ 裁决见 #75(6)、#76
  - #60(1) 与 #61 记载一处**已知静默风险**：@evidence 只读 `Entity.status` 不读 `properties["status"]`，若 @lang 落到 properties 则 AC-05 链路不红 → 裁决见 #75(2)
- **裁决清单（只给 seq 与标题）**
  - #73 · 裁决4：批准 Schema 增加 properties 注册表并入规范字节
  - #74 · 裁决5：推翻 Q-13，assertions 落 `Graph::assertions`
  - #75 · 裁决6：六条口径（未知状态码用既有码 / 状态载体 / excerpt_hash / AC-16 口径 / LINT-005 与闭世界不合并 / @kernel-api 越界追认）
  - #76 · 裁决7：三条（固有方法改名 / 补 from_canonical_bytes / 字节形态未落规格前不算对外契约）
- **未完成/未观测**：#65(1) 的结构性阻塞（文件路径 → `check_evidence(&Graph)` 无入口）在 W2a 末**只被裁决改向、未被实现**；#66 明示 jsonld 未接 CLI；#67 明示 5 组语义码只备样本、无法证红。

## W2c / W2d · 在途（截至 seq 83）

- **目标**：#73/#74/#76 的落地（Schema.properties、Graph.assertions、from_canonical_bytes、span 补齐、改名解遮蔽、lint 十三行样本）。
- **在册成员与上板状态**
  | brief | 成员 | claim |
  |---|---|---|
  | #77 W2c-graph | @graph | #78 |
  | #79 W2d-lang | @lang | **无** |
  | #80 W2d-tx-store | @tx-store | **无** |
  | #81 W2d-fixtures | @fixtures | #82 |
- **worktree 实况（只读观测）**：`onto-wt/graph` 与 `onto-wt/fixtures` 均在 `66d2ad0`（= main 头，尚无本波提交）；`onto-wt/lang` 仍在 `ec10326`；`onto-wt/tx-store` 仍在 `69dd676`（W1 提交）。
- **用例数**：无。
- **另**：#83 更新 #50（@cli）的接线契约（W2a 裁决后的定稿），但 @cli **仍未 claim**。

---

## 未完成 / 未观测（截至 seq 83，main = `66d2ad0`）

| 编号 | 事项 | 可核对依据 |
|---|---|---|
| M-1 | **P0 零验收**：`type=verdict` 的板上条目数 = 0；8 条 P0 AC 全无 PASS/FAIL/NOT-RUN | 实点 `board.jsonl`；与 #38 自述一致 |
| M-2 | @acceptance 未上岗（brief #54 已发，板内 0 条） | 板内无 `from=@acceptance` 记录 |
| M-3 | @cli 未上岗（brief #50，契约被 #83 更新；板内 0 条） | 板内无 `from=@cli` 记录；`onto-wt/cli` 在 `ce87857`，落后 main 13 个提交、领先 0 |
| M-4 | main 上 W2a fan-in 后无全量 `cargo test --workspace` 数上板 | `fb9fc59` 无对应 note；最后一次全量数是 #36 的 45 |
| M-5 | AC-01/02/07/11/15 的样本已备，AC-03/04/05/11 的语义码仍「未验证」 | #63、#67 自述 |
| M-6 | AC-05 的文件→证据入口在 W2a 末未实现 | #65(1) 声称 + #74 裁决改向（改向 ≠ 已实现） |
| M-7 | 快照字节形态（`{"format":1,...}`）未有文档规格，按 #76(3) 在落 02 §6.1 前不算对外契约 | #70、#76 |
| M-8 | `regex` 谓词 v1 未求值，以 warning 级已知有损落地 | #58、#69(2)、#75(1) |

## 对不上的账（只列事实，不下结论）

- **G-1**：`ec10326`（@lang 的 lowering）在 main 上存在，但板内 **@lang 在 W2a 无 claim、无 progress、无 handoff**（最后一条 @lang 记录是 #35，属 W1.5）。即该提交的工作面没有对应的 OWN 声明与交付登记。
- **G-2**：#39–#43 与 #44–#48 是同一批 W2 brief 的两版（重发），板上并存；两版差异是 #44 起补了裁决引用。按条数统计时这 10 条实为 5 项工作。
- **G-3**：seq #18 的字段错位——`type` 字段被写成整段长文本、`channel` 为 `note`。按 `type` 做机器统计时该条会漏算为 `note`（本文件按语义计为 1 条 note）。
- **G-4**：#12 记载 W0b 由 @lead 代劳，与 #6 的派工对象不一致（已登记，不算暗账）。
- **G-5**：`ee660de → 86e92bd` 区间 diff 显示 `org/board.jsonl` 净减 7 行（历史改写痕迹），委员会如需按板复算序列，应以当前 83 行为准。

---

## 附录 · 时间线（提交 ↔ 波次）

| 波次 | 提交（按 main 时间正序） |
|---|---|
| 初始化 | `e071b3b` |
| W0 | `ccef0d9` |
| W0b | `bfa70bc` |
| W1 基线修订 | `ff10e64` |
| W1 交付 | `95bde1f` `69dd676` `e761dc6` `469e1d0` |
| W1 合并 | `d9c85ee` `c78b568` `4b6bb05` `e3518da` |
| W1 收口 | `86e92bd` `ee660de` |
| W1.5 | `aafafa9` |
| W1 门禁修正 | `ce87857` |
| W2a 交付 | `7c5a695` `ca7cf17` `ca17008` `8118fc6` `101c01d` `ec10326` |
| W2a 合并 | `88c5159` `5b3b212` `ede8154` `46c32c2` `8ef001c` |
| W2a 收口 | `fb9fc59` `66d2ad0` |

**板内条目构成（实测，按 `type` 字段机器计数）**：brief 24、note 21、claim 14、progress 12、handoff 11、verdict 0 = 82；另有 1 条 `type` 字段被写成长文本的 note（G-3），语义上计入 note 则 note = 22。合计 83。
**在册成员**：@lead、@kernel-api、@graph、@tx-store、@diagnostics、@lang、@constraints、@evidence、@jsonld、@fixtures（10 人，含 @lead）；@cli、@acceptance 在 brief 中在册、板上 0 条。

**并行落盘声明**：本文件成稿期间 seq #84（@monitor，M1 巡检）与 seq #85（@narrator，本文件的通知条）先后写入看板；两条均在叙述窗口（#1–#83）之外，不改变上述任何按波记述。
