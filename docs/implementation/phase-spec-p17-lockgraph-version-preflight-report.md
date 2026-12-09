# P17 — LockGraph Direct-Input Safety / Compiler Alignment Preflight / Three-Scope Version Wire Binding

> **文档编号**：AF-PHASE-P17-REPORT@1
> **日期**：2026-11-06
> **范围**：LockGraph 真实入口与直接输入可达性审计、D1-D10 真实构造器测试、对齐补丁应用前评估、
> Edge Identity 四项深审、三层版本候选 Wire Binding、Run/Epoch baseline 与恢复边界、ND-06 派生审查。
> **定位**：不新增设计授权（继承 P15/P16 四项 DIRECTION_AUTHORIZED）；P3 生产身份算法零修改，
> 补丁不应用，无编号、无 Golden、无 Staging 变化。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b…cc327` | 同（实测 `git rev-parse HEAD` 一致） |
| P17 起点（两机实测一致） | 248 porcelain（232 untracked + 16 tracked），聚合 `a55a0f2d…`，1203 passed/0/0，151 result 行 | 同（四指标逐项一致） |
| 资源条件 | offline、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同（CARGO_HOME 指向项目离线 vendor） |

新增/修改（无 Cargo.toml/lock 变更，无新 crate/依赖）：

| 文件 | 性质 |
|---|---|
| `af-spec/src/runtime_lockgraph_entry_audit.rs` | 新增：LEV-001..016、E1-E10 入口表面（12 属性）、D1-D10 发现、Edge Identity 十属性深审、两个投影 |
| `af-spec/src/runtime_contract_preflight.rs` | 新增：三类变更分类、12 行 Current/Proposed 矩阵、AC1-AC8 准入、PATCH_PARTIAL、隔离因果常量 |
| `af-spec/src/runtime_version_wire_binding.rs` | 新增：V-A/V-B/V-C（各 13 属性）、15 字段守卫、Epoch 绑定、Migration/Takeover、R1-R10、CC17-01..16、伪造 8 场景、EventKey 审查、55 case Oracle Runner、四投影、主校验器 |
| `af-compiler/tests/lockgraph_direct_input.rs` | 新增（仅测试）：自带 harness，直调真实 `LockGraph::build`，D1-D10 共 11 测试，含证据标记常量 |
| `af-spec/tests/lockgraph_preflight.rs` | 新增：28 测试，映射任务 §16 清单 1-52，含三类篡改负例 |
| `tools/lockgraph-preflight-oracle.py`（stdlib） | 新增：55 case，实验 A-G，独立规则重推，freeze_eligibility=BLOCKED |
| `af-spec/src/lib.rs`、`src/bin/spec-check.rs` | 修改：模块注册；第九子命令 `lockgraph-version-preflight` 与 7+1 种只读 export |
| `drafts/runtime-lockgraph-preflight/*` | 新增：7 份字节钉死投影 + 1 份 Python 语料 + README |
| 6 份主题文档 + coverage §21 + 本报告 | 新增 |

终态聚合 hash 见交付消息（不入报告正文，自引用纪律）。

## B. 授权审计

- 继承 ND-01/C-B、ND-02 NORMALIZE、ND-03/C-B、ND-11/C-A（含 THREE_SCOPES_SEPARATED），
  全部保持 DESIGN_DIRECTION_AUTHORIZED；P17 未新增任何授权，仓库无 RATIFIED 写入路径。
- LEV-015 拒绝未授权成熟度声称；oracle provenance 必须是独立 Python 工具，GOLDEN_FROZEN 冒充被拒。
- 明确拒绝事项：应用对齐补丁、修改 `LockGraph::build`/`plan_core_payload`/`SubflowIrUniverse::insert`、
  新增信封第 16 字段、分配 field_no、冻结 golden、连接外部系统。

## C. LockGraph Entry Surface（任务 §4）

机器投影 `entry-surfaces.draft.json` 给出 E1-E10 十一个表面行（十二属性齐全）。关键源码事实：

1. `LockGraph::build` 的唯一生产调用方是 `compile_static`（`plan.rs`，仓库级符号审计 E10）；
2. `SubflowTarget` 只有 `SubflowIrUniverse::insert` 一个私有构造点，依赖向量在组装前 sort+dedup；
3. `LockGraph` 结构体本身私有构造，failure 枚举仅在 `lockgraph.rs` 内部产生；
4. 快照 builder 无 edge 注入 API，重复 component/export pin 直接报错。

可达性分布：PUBLIC_REACHABLE×5（E1/E2/E4/E7 + 测试外公开面）、INTERNAL_REACHABLE×2（E3/E9）、
TEST_ONLY×1（E8）、STRUCTURALLY_UNREACHABLE×3（E5/E6/E10），无 UNVERIFIED 行。

## D. Direct Input Tests（任务 §5，D1-D10）

全部经真实 builder/compiler 执行（ACTUAL_P3_OBSERVATION），无生产代码修改：

| 测试 | 真实结果 | 关键断言 |
|---|---|---|
| D1 空图 | ACCEPTED_EMPTY | 0 边、重复构建 digest 稳定、domain=lock-graph |
| D2 单依赖 | ACCEPTED_EDGE_SORTED | 边按 target key 排序，根边依赖精确 |
| D3 完全重复 | 上游去重 | 双相同 leaf → universe 依赖 1 条；重复 insert 幂等；直调 build 只见 1 依赖 |
| D4 不同 pin | 两条依赖保留 | 完整 DigestRefValue 身份，不按 target 合并 |
| D5 约束差异 | BLOCKED_MISSING_EDGE_CONTRACT | LockGraphEdge 仅 target+dependencies 两公开字段 |
| D6 输入重排 | 材料确定 | 两种 leaf 顺序的根边依赖集合相等（根 IR 不同则整图 digest 合法不同） |
| D7 自依赖 | 结构不可达 | 内容寻址不动点；实测 NotClosed，Cycle arm 无构造器 |
| D8 多节点环 | 结构不可达 | 无构造顺序满足双向 pin；closure 检查先于 cycle DFS |
| D9 缺失 pin | NotClosed 失败关闭 | 稳定码 `lock_graph_construction_failed`；MissingDependencies arm 经 builder 不可达 |
| D10 locked rebuild | 等输入通过/替换拒绝 | `PlanCoreMismatch::SemanticClosure`；publishable 仍 3 blocker |

测试文件同时定义 ACTUAL_P3_OBSERVATION/DRAFT_NORMALIZE_SIMULATION 标记常量并断言边界；
模拟材料不存在进入真实 LockGraph 的路径（LEV-005 双向守卫在 af-spec 侧）。

## E. Edge Identity（任务 §6）

十属性深审（`edge-identity.draft.json`）：`dependency_kind`、`resolution_constraints`、
`semantic_qualifiers` 维持 BLOCKED_MISSING_SOURCE（前两者分别为 UNSPECIFIED 与 SOURCE_EXPLICIT 但无机器定义）；
`source_declaration` 以 SOURCE_DERIVED 证据在 **edge record 范围**排除——它塑造上游 SemanticIrDigest
（G-A/G-B 根 IR 差异即由此被内容寻址捕获），不进入 edge 帧。未决组件 4→3，`edge_identity_complete()`
恒 false；`normalize_safety_precondition` 对未决组件返回 LEV-003，禁止默认相同/默认忽略/正式去重。

## F. Compiler Patch Preflight（任务 §7）

- 三类变更（SAFETY_PROTECTIVE/IDENTITY_SEMANTIC/API_BEHAVIOR）逐行分类，12 行矩阵覆盖 D1-D10 与 G-A/G-B/G-C；
  所有 PUBLIC_REACHABLE 行均非 IDENTITY_SEMANTIC。
- 八项准入 AC1-AC8：5 满足 3 未满足（AC1 身份未闭、AC5 隔离因果、AC7 兼容策略），机器计算 **PATCH_PARTIAL**；
  applied 声称由 LEV-006 拒绝，P16 补丁常量保持 `applied=false`。
- `ISOLATED_DIGEST_CAUSALITY_UNVERIFIED`：同根 IR/仅多重性差异输入不可构造（D3），G-A/G-B 根 IR 混杂因素
  原样保留，不宣称独立测定多重性对完整 digest 的因果影响。

## G. Actual Digest Evidence（任务 §5.2/§7.4）

真实 digest 仅在 `af-compiler` 集成测试内观察；D 测试复用 P16 传递链断言模式
（`plan.lock_graph_digest() == graph.digest()` 在既有 P16 测试中持续成立）。spec 侧投影只保存关系 token
（BASELINE/EQUAL/DIFFERENT/UNREACHABLE_RAW_DUPLICATE/NOT_EXPRESSIBLE），无被测 hex golden，
模拟器普通 SHA-256 分帧与 ACTUAL_*_DIGEST 由 LEV-005 类型隔离。

## H. Version Wire Binding（任务 §8）

V-A/V-B/V-C 三候选各记录 13 项机器约束，全部 WIRE_LOCATION_UNDECIDED。15 字段信封冻结可执行：
字段计数漂移与 `family_version`/`envelope_schema_version` 第 16 字段尝试均被 LEV-007 拒绝；
`payload_schema_version` 保持单作用域（WL-08）。版本信息的合法归宿限定为 Run/Epoch Manifest、
Type Schema Reference、Durable Record Context 等外层封装，不发明已冻结 wire location。

## I. Run/Epoch Baseline（任务 §9）

`EpochVersionBinding` + 两个模拟器：Migration 严格 epoch+1/同 run/历史不重写（LEV-010/012），
Takeover 要求 owner generation 单调且 binding 逐字段不变（LEV-011）。mutable-latest 与 `*/latest`
引用被 LEV-010 拒绝，baseline 不匹配被 LEV-009 拒绝。MigrationApplied 正式 payload 未闭包，
证据上限 MODEL_VERIFIED，不宣称 Migration Wire Conformance；OwnerGeneration 与 ExecutionEpoch 持续分离。

## J. Replay / Recovery（任务 §10）

R1-R10 决策表全部可执行：journal 未知版本硬失败（R3/R5）、checkpoint 未知可回退重建（R2/R4）、
upcaster 缺失阻断而显式引用仅进入受控路径（R5/R6）、takeover 不变 binding（R7）、
epoch 隔离解释（R8）、上下文缺失/冲突拒绝且不选 latest（R9/R10）。无 Durable Backend，
不出现 DURABLE_VERIFIED/DISTRIBUTED_VERIFIED/PRODUCTION_VERIFIED 声称。

## K. Candidate / EventKey（任务 §11/§12）

- 8 个 candidate 版本伪造场景（CF-01..08）统一 LEV-013；candidate 不拥有 canonical version authority，
  其声明的 payload version 仍须 ingress/acceptance 依钉扎 baseline 复核。
- EventKey 逻辑六字段保持候选；物理投递六字段加 `owner_generation` 共七项排除，污染即 LEV-014；
  九条幂等不变量（含 EventId 不可替代 EventKey）可执行；ND-10 OPEN、ND-03 依赖未满足，派生规则不冻结。

## L. Independent Oracle

`tools/lockgraph-preflight-oracle.py` 仅 stdlib，独立重推入口分类、准入条件、身份状态、16 字段规则、
恢复表、EventKey 污染与权威伪造；55 case（A=10/B=5/C=7/D=8/E=10/F=7/G=8），全 BLOCKED。
Rust 55/55 verdict 通过；expected 篡改（ENT-D3）产生失败 verdict，provenance 改写、GOLDEN_FROZEN 冒充、
marker 缺失均被 LEV-015 拒绝。P12–P16 既有 oracle（60/12/14/53/43）全部继续通过，层级不混计。

## M. Compatibility（任务 §18）

按 Existing Internal/Public Reachable/Test-only/Digest Identity/Replay Semantics/Wire Encoding/
Historical Recovery/Future Compatibility Edge 八维分析：公开合法输入无身份语义变化（矩阵逐行证明）；
test-only 不可达输入（D3/D5/D7/D8）不解释为生产兼容性破坏；无 wire consumer、无 durable 历史，
信封保持 15 字段故无 Wire Encoding Change；任何未来真实 digest 切换仍需版本化兼容边。

## N. Test Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | FMT_OK | FMT_OK（`/tmp/p17-fwq-gates.log`） |
| 原八个 spec-check 子命令 | 全 EXIT 0（P10–P16 投影零漂移，oracle 计数 60/12/14/53/43 不变） | 全 EXIT 0（`/tmp/p17-fwq-gate-*.log`，计数逐项相同） |
| `spec-check lockgraph-version-preflight` | EXIT 0：0 LEV / 55 oracle / RELEASE_BLOCKED | EXIT 0：0 LEV / 55 oracle / RELEASE_BLOCKED（`/tmp/p17-fwq-gate-preflight.log`） |
| Python `tools/lockgraph-preflight-oracle.py` | 55 case（A=10/B=5/C=7/D=8/E=10/F=7/G=8），独立重生成 | 独立重生成确定性一致；跨机 corpus md5 一致（digest 不嵌入报告） |
| workspace clippy `-D warnings` | EXIT 0（CLIPPY_OK，`/tmp/p17-clippy-local-2.log`） | EXIT 0（CLIPPY_OK，`/tmp/p17-fwq-final.log`） |
| workspace test | **1243 passed / 0 failed / 0 ignored，153 result 行，EXIT=0**（`/tmp/p17-full-test-local-2.log`） | **1243 passed / 0 failed / 0 ignored，153 result 行，EXIT=0**（`/tmp/p17-fwq-final2.log`） |

净增 40 个测试：af-compiler `lockgraph_direct_input` 11（D1-D10 + 标记纪律）、
af-spec `lockgraph_preflight` 29（含继承的 P15 candidate 禁字段守卫）；af-spec 总数 323→352，
af-compiler compiler_pipeline 23 不变。

三层状态：① Cargo 白名单验证；② guardian/cgroup 未运行（适配层缺失，未授权恢复）；
③ 受监管正式 Gate 不可标记，维持 BLOCKED。

工程注记：rsync 保留源文件 mtime，fwq 首次全量测试复用了旧测试二进制（报 1242）；
对同步后的测试文件执行 `touch` 强制重编译后，fwq 结果与本地完全一致（1243，29+11 新测试）。
最终聚合以重编译后的 `/tmp/p17-fwq-final2.log` 为准。

## O. Readiness（实测）

`RATIFIED_DECISIONS=0`、`MACHINE_REGISTERED=0`、`FIELD_CLOSED=0`、`CONFORMANCE_FROZEN=0`、
`RELEASE_READINESS=RELEASE_BLOCKED`；P3 publishable 三 blocker 原样；方向授权与 P17 测试不提升成熟度。

## P. 架构不变量

无第二套 Semantic Identity（LEV-005 隔离模拟/实际）；无第二套 Journal Truth；candidate 无 canonical
writer authority；无新增 Event/Command/Decision/Opcode（22/11/5/13 不变）；无新增 digest domain（14）；
ABI（775）/SpecificationId（74）/规则（531）未改；P3 生产身份算法未改（git diff 仅测试文件与 af-spec 草案模块）；
P10 readiness 未打开；Runtime Golden 未冻结；Staging/Portable golden 未修改；无第二套 encoder；
HEAD 不变，零 Commit/Push/Merge。

## Q. 风险与阻断

**仍阻断**：Edge Identity 三组件规范来源；ND-02 RATIFIED 与 edge 编号；补丁 AC1/AC5/AC7
（含隔离 digest 因果测定与兼容边）；ND-11 wire location 与 Manifest AFIDL（CC17-05）；
ND-04 payload schema；ND-05 EventId 缺源；ND-07/08 时间语义；ND-09 PayloadDigest；ND-10 dedupe domain；
C-4；NAMING-1；P3 blocker；Production Durable Backend/Reducer；TODO-RETRIEVE-001..004；
TODO-ARTIFACT-006；guardian/cgroup。

## R. 下一阶段审批输入

可申请人工裁定项：① NORMALIZE 正式 RATIFIED 与 edge record AFIDL_NUMBERING（需先闭合 Edge Identity）；
② 三层版本 wire location 与兼容矩阵注册；③ 对齐补丁应用授权（需版本化兼容边与隔离因果测定方案）；
④ ND-06 派生规则（ND-03 闭包后）；⑤ ND-04/05/07/08 Normative Source 补充。
每项状态在机器投影可追踪；未授权前不进入 P18。

**P17 在此停止。未经独立授权不 Commit/Push/Merge、不修改 P3 正式身份算法、不应用 Alignment Patch、
不写入 RATIFIED、不分配正式 AFIDL/ABI、不修改 Registry、不重物化 Analysis8、不更新 portable golden、
不冻结 Runtime Golden、不连接真实外部系统、不进入 P18。**
