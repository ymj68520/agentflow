# P16 — Normative Decision Closure / Plan–Journal Contract Alignment / Versioned Replay Safety

> **文档编号**：AF-PHASE-P16-REPORT@1
> **日期**：2026-11-06
> **范围**：执行两项 P16 设计方向（ND-02 NORMALIZE、ND-11 三层版本分离），完成真实 P3 digest
> 传递链验证、ND-06 EventKey/DeliveryId 边界修订与跨合同一致性检查。
> **定位**：DESIGN_DIRECTION_AUTHORIZED 不等于 RATIFIED；P3 生产身份算法零修改，无编号、无 Golden、无 Staging 变化。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b…cc327` | 同 |
| P16 起点（两机实测一致） | 230 porcelain（214 untracked + 16 tracked），聚合 `e34add57…`，1178 passed/0/0，150 result 行 | 同 |
| 资源条件 | offline、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同 |

新增/修改（无 Cargo.toml/lock 变更，无新 crate/依赖）：

| 文件 | 性质 |
|---|---|
| `af-spec/src/runtime_contract_alignment.rs`（1549 行） | 新增：ACV-001..016、P16 方向表、Edge Identity 8 组件、带前置 NORMALIZE 与五项性质、证据类别隔离、对齐补丁、ND-06 修订、12 项跨合同检查、独立 Oracle Runner、投影 |
| `af-spec/src/runtime_version_replay.rs`（347 行） | 新增：VersionBinding 七字段、R1-R10 replay 模型、mutable-latest/draft 守卫、投影 |
| `tools/contract-alignment-oracle.py`（306 行，stdlib） | 新增：43 case，实验 A-F |
| `af-compiler/tests/compiler_pipeline.rs` | 修改（仅测试）：SEQUENCE 多调用 helper 与 G-A/G-B/G-C 真实 digest 集成测试（2 个） |
| `af-spec/src/lib.rs`、`src/bin/spec-check.rs`、`runtime_version_scope.rs` | 修改：模块注册、`contract-alignment` 子命令、`family_known`/`build_registry` 复用接口 |
| `af-spec/tests/contract_alignment.rs`（494 行） | 新增：23 测试，覆盖全部 ACV 码与篡改负例 |
| `drafts/runtime-contract-alignment/*` | 新增：5 份字节钉死投影 + 1 份 Python 语料 + README |
| 4 份主题文档 + coverage §20 + 本报告 | 新增 |

终态聚合 hash 见交付消息（不入报告正文，自引用纪律）。

## B. 授权审计

- `P16_DIRECTIONS` 机器表：ND-02/NORMALIZE 与 ND-11/THREE_SCOPES_SEPARATED 均为
  DESIGN_DIRECTION_AUTHORIZED，各带 allowed/denied scope；ACV-001 拒绝未授权选择，ACV-002 拒绝任何
  ratified 声称（仓库无 RATIFIED 写入路径）。
- 明确拒绝事项：修改 P3 digest 计算、合并三层版本、自行分配 field_no、应用对齐补丁、冻结 golden。

## C. Edge Identity（任务 §4.2）

8 组件中 target identity 与 pinned digest 为 INCLUDED；package identity/provenance 为 EXCLUDED；
dependency_kind、resolution_constraints、semantic_qualifiers、source_declaration 为 UNDECIDED。
`edge_identity_complete()` 恒 false，正式闭包阻断被显式保留（ACV-003），不以默认值补全。

## D. NORMALIZE 实证（任务 §4.3/§4.4）

- 四类关系：IdenticalDuplicate / CompatibleDistinct / Conflicting / InvalidGraph；
  冲突与环在去重**之前**检测（NORM-04/05/06 独立 Python expected）。
- 五项性质全部可执行：幂等、置换不变、多重性无关、冲突不可掩盖、非同身份同 target 拒绝；
  Rust 与 Python（NORM-01..08）43 语料中 8 条 A 组 case 全对齐。

## E. Real P3 Digest Propagation（本阶段核心区别于 P15）

真实编译器（非模拟器）G-A/G-B/G-C 集成测试，独立 universe，断言实际 LockGraphDigest/PlanCoreDigest：

1. **G-B 关键实测**：精确重复 CALL_SUBFLOW 在 `SubflowIrUniverse::insert` 即被去重，真实根边依赖材料
   与 G-A 相等（EDGE_MATERIAL_EQUAL，根边均为 1 条依赖）；但 G-A/G-B 是不同根 IR 文档，整图与
   PlanCoreDigest 正确地不同（DIFFERENT），回答任务 §5.1 Q3——相同闭包集合下完整 digest 仍可不同，
   等价宣称必须基于完整 digest。
2. **G-C**：两个不同 pin 保留为 2 条依赖（ACV-004 不合并），两个 digest 均 DIFFERENT，
   `verify_locked_rebuild` 失败，publishable 仍为 3 个 blocker。
3. 传递链断言 `plan.lock_graph_digest() == graph.digest()`；模拟器 identity 与 ACTUAL digest 由
   ACV-007 严格隔离，spec 侧不保存任何被测 hex golden。
4. `PROPOSED_COMPILER_ALIGNMENT_PATCH`（applied=false，ACV-006）记录 LockGraph::build 显式去重的
   待审批补丁；P3 生产代码零修改（git diff 仅测试文件）。

## F. ND-01 Contract 一致性

PlanCore 五字段候选与 NORMALIZE 的引用关系由跨合同 CC-01..03 检查；缺 LockGraphDigest/错 domain/
重复 pin 的拒绝路径复用 P15 SCV 守卫；未授权 candidate payload 升级仍阻断；正式 exact encoding
在 field_no 缺失时保持 NOT_EXECUTABLE_MISSING_SCHEMA。

## G. Three-scope Version（任务 §7）

Family/Envelope/PayloadType 三层独立字段（ACV-008 禁合并）；VersionBinding 七字段全部内部候选，
wire location 未冻结；15 字段 envelope 不增第 16 字段；`payload_schema_version` 不兼编码另两层；
兼容矩阵由钉扎注册表执行，无 latest 路径。

## H. Replay Safety（任务 §8）

R1-R10 决策表全部可执行：未知 journal payload 硬失败、未知 checkpoint 可回退重建（R7/R8 差异）、
upcaster 缺失不静默转换（R6/ACV-011，且要求 binding 携带 upcaster 引用）、takeover 不改写历史
binding（R9）、draft token 拒绝（R10/ACV-009）、mutable-latest 拒绝（ACV-010）。

## I. ND-03 Candidate/Committed

15 字段双类型矩阵与 P15 权威守卫零回归；实验 F 七条 authority case 持续拒绝伪造 canonical 字段；
版本绑定来源（candidate 可声明/ingress 验证/acceptance 复核/writer 赋值）在 P15/P16 投影可追踪。

## J. ND-06 修订（任务 §10）

DeliveryId 等 6 项物理投递字段移出逻辑 EventKey（ACV-013）；**P15 投影文件字节不动**，移动原因与
差异在 `event-key-boundary.draft.json` 的 `p15_revision_diff` 留痕；ND-03 硬依赖未满足，
ND-06 正式完成仍阻断；ND-10 保持 OPEN，14 domain 表不变。

## K. Independent Oracle

`tools/contract-alignment-oracle.py` 仅 stdlib，独立实现归一化、版本解析、replay 表、边界规则；
43 case（A=8/B=5/C=6/D=10/E=7/F=7），全部 freeze_eligibility=BLOCKED，Rust 43/43 verdict 通过；
篡改 expected（NORM-01）、provenance 改 Rust 生成器、GOLDEN_FROZEN 冒充均被 ACV-014 拒绝。
P12–P15 既有 oracle 全部继续通过，层级不混计。

## L. Compatibility

消费者事实不变（无 wire consumer、无 durable backend、仅内部夹具）；PRESERVE→NORMALIZE 的潜在影响
按七维分析写入对齐补丁与 lockgraph 文档，无静默 digest 替换；三层版本不压缩为单 u32；ND-06 修订
仅改 draft 身份边界，无 canonical history 修改；冻结 ACE1/HashV1 corpus 零接触。

## M. Test Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | FMT_OK | EXIT 0（FMT_OK，`/tmp/p16-fwq-validation.log`） |
| 原七个 spec-check 子命令 | 全 EXIT 0（P10–P15 投影零漂移） | 全 EXIT 0（`/tmp/p16-fwq-{check,runtime-contracts,runtime-drafts,field-closure,canonical-material,decision-review,schema-closure}.log`） |
| `spec-check contract-alignment` | EXIT 0：0 ACV / 43 oracle / RELEASE_BLOCKED | EXIT 0，输出一致（`/tmp/p16-fwq-contract-alignment.log`） |
| Python `tools/contract-alignment-oracle.py` | 43 case；跨机独立重生成 corpus md5 一致 | 独立重生成 md5 相同 |
| workspace clippy `-D warnings` | EXIT 0 | EXIT 0（CLIPPY_OK，`/tmp/p16-fwq-clippy.log`） |
| workspace test | **1203 passed / 0 failed / 0 ignored，151 result 行，EXIT=0**（`/tmp/p16-full-test-local.log`） | **1203 passed / 0 failed / 0 ignored，151 result 行，EXIT=0**（`/tmp/p16-fwq-full-test.log`，TEST_OK） |

af-spec 测试数：5+10+3+22+4+40+43+38+33+48+54+**23** = 323（较 P15 的 300 净增 23）；
af-compiler compiler_pipeline 净增 2 个真实 digest 测试。三层状态：① Cargo 白名单验证；
② guardian/cgroup 未运行（适配层缺失，未授权恢复）；③ 受监管正式 Gate 不可标记，维持 BLOCKED。

## N. Release Readiness（实测）

`RATIFIED_DECISIONS=0`、`MACHINE_REGISTERED=0`、`FIELD_CLOSED=0`、`CONFORMANCE_FROZEN=0`、
`RELEASE_READINESS=RELEASE_BLOCKED`；P3 publishable 三 blocker 原样；方向授权不提升任何成熟度。

## O. 架构不变量

无第二套 Compiler Semantic Identity（模拟器显式非 HashV1，ACV-007）；无第二套 Journal Truth；
candidate 不拥有 canonical writer authority；无新增 Event/Command/Decision/Opcode（22/11/5/13 不变）；
无新增 digest domain（14）；ABI（775）/SpecificationId（74）/规则（531）未改；P3 生产身份算法未改；
P10 readiness 未打开；Runtime Golden 未冻结；Staging/Portable golden 未修改；无第二套 encoder；
HEAD 不变，零 Commit/Push/Merge。

## P. 阻断与下一轮审批输入

**仍阻断**：ND-02 政策 RATIFIED 与 edge 编号；ND-11 三层 wire location 与兼容矩阵注册；
四项 UNDECIDED Edge Identity 组件来源；对齐补丁应用授权；ND-04 payload schema；ND-05 EventId 缺源；
ND-07/08 时间语义；ND-10 dedupe domain；C-4；NAMING-1；P3 blocker；Production Durable Backend/Reducer；
TODO-RETRIEVE-001..004；TODO-ARTIFACT-006；guardian/cgroup。

**下一轮最小裁定项**：① NORMALIZE 正式 RATIFIED + edge record AFIDL_NUMBERING；
② 三层版本 wire location；③ 对齐补丁应用与版本化兼容边；④ ND-06 派生规则（ND-03 闭包后）；
⑤ ND-04/05/07/08 Normative Source 补充。每项状态在机器投影可追踪；未授权前不进入 P17。

**P16 在此停止。未经独立授权不 Commit/Push/Merge、不修改 P3 正式身份算法、不写入 RATIFIED、
不分配正式 AFIDL/ABI、不修改 Registry、不重物化 Analysis8、不更新 portable golden、不冻结
Runtime Golden、不连接真实外部系统、不进入 P17。**
