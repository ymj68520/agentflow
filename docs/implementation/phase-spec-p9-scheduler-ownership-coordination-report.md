# P9 阶段报告 — Scheduler / Run Ownership / Execution Fencing / Distributed Coordination

> **文档编号**：AF-PHASE-P9-COORDINATION@1
> **日期**：2026-11-05
> **入口**：P9 任务（Ready Work/Governance/Fairness/Placement/Capacity、
> AttemptController 协调、RunOwnership/Writer Fence CAS、Dispatcher fencing、
> Regional Ingress、Partition/RPO、P4–P9 E2E）
> **配套矩阵**：`docs/implementation/spec-coverage.md` §13
> **范围**：新 crate `crates/af-coordination-runtime`（INTERNAL / NON-WIRE / NOT
> PRODUCTION PUBLISHED；单进程确定性分布式协调模拟；VirtualTick 虚拟时间；无网络/
> 线程/锁/sleep/真实存储/生产 Scheduler/Lease Service/多区域存储）。
> **定位**：可执行、可验证的单进程分布式协调模拟，**不是** Production Distributed
> Runtime；不宣称跨进程崩溃恢复、分布式强一致 Lease 或 RPO=0。

## A. 环境与 Git（任务 §1.1）

| 项 | 值 |
|---|---|
| 分支 | `linux/linux-primary-migration`（两机一致） |
| 起止 HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（本轮零提交） |
| P9 起点复核 | 37 默认 porcelain / 142 all-files records / 聚合 md5 `d390bc1c…`（path:md5 行法），两机同脚本一致，与 P8 报告完全吻合 |
| 本地镜像 | `/home/ymj68520/projects/agentflow`（cargo 1.96.1） |
| 主开发机 | fwq（cargo 1.91.1；显式 `$HOME/.cargo/bin` + `CARGO_HOME=…/cache/cargo-linux-primary-v1`） |
| 冻结保护 | `git status` 无 Analysis8/registry/rule-areas/ABI/golden 路径变更；P9 仅修改 Cargo.toml/Cargo.lock 两个 tracked 文件 |
| 聚合 hash 自引用 | 遵循 P8 教训：含聚合 hash 的报告本身不纳入终值固化，终值仅在阶段交付消息与两机实时计算中给出 |

统一统计方法沿用 `/tmp/p8_baseline_stats.py`（`git status -z --untracked-files=all`，
NUL 解析、字节序排序、逐文件 md5、`<path>:<md5>` 行拼接）。P1–P8 未提交成果全部保留。

## B. 规范与机器定义（任务 §2，25 对象审计）

独立全文提取 v6/SPEC/17 AFIDL 后审计，结论与 explorer 报告一致：

- **字段级 FROZEN（1.5 项）**：`ExecutionRequirements`（`agentflow.execution.requirements@1`
  8 字段 AFIDL）、静态 `RegionRef`/flow-execution-relation 的 region pair。
- **INTERNAL_MODEL（P5/P6 已有的 Rust 侧态，无 AFIDL）**：SchedulingTicket（P6）、
  AttemptController、AttemptExecutionLease、RunOwnershipRecord/RunOwnerGeneration/
  JournalWriterFence（P5）、CommandDispatchGeneration、AttemptExecutionGeneration、
  PendingFact(Store)。
- **NORMATIVE only**：ReadyWork、Quota、Priority、RunOwnershipLease（spec 命名但
  全仓无 Rust 类型，仅在禁用名测试中出现）、DispatchFence/CommandDispatchFence（仅
  generation newtype）、运行时 Region 拓扑。
- **MISSING（本轮新建内部模型）**：GovernanceEligibility、FairQueue、PlacementDecision、
  WorkerCapability 运行时形态、CapacityReservation、AdmissionPermit、RegionalIngress、
  PendingCandidate（运行时）、RpoState、ReplicaState。
- 关键规范沉默（不静默补齐）：无 scheduler tie-breaker/starvation 界/cancel 释放
  capacity 的逐字规则（均标 INTERNAL_IMPLEMENTATION_CHOICE，v6 L3995/L4000）；
  无「fence 不可验证即 fail closed」逐字句（由 valid-fence gate + unknown-durable
  fail-closed 组合强制）；`distributed-runtime@1` 为 Optional Profile（v6 L4831/4833），
  Distributed Authority Model 设计层 FROZEN 但机器制品未物化。

## C. 代码增量（crate DAG 无环）

`af-coordination-runtime → af-core/af-spec/af-semantic/af-execution/af-durability/
af-worker-protocol/af-effect-runtime/af-reference-interpreter/af-usage`；dev-deps：
af-idl/af-interaction-runtime/serde_json。**不依赖 af-compiler**（P3 发布门零引用）。
13 个 src 模块 + 8 个测试文件 + common，全部内部类型无 serde wire、无 wall clock、
无线程原语（static surface 词法验证）。

| 模块 | 职责 |
|---|---|
| `identity.rs` | P1 RuntimeOccurrence 分类：RegionId/TenantId/HierarchyNode/PlacementId/ReservationId/IngressId/RunOwnershipLeaseId/ReadyWorkId（不重声明 WorkerId，直接用 P6 类型） |
| `time.rs` | VirtualTick 显式虚拟时钟（lease expiry 输入） |
| `capability.rs` | WorkerSnapshot（静态 StaticExecutorProfile + 实时 slots/load/warm/cost）、WorkerRegistry、HardRejection、af-execution 构造辅助 |
| `placement.rs` | PlacementMatcher：hard 走冻结 `match_execution_requirements`（Unproven/Rejected fail-closed），soft 仅排序（warm/locality/load/cost），稳定 tie-break `(score desc, region, worker id)` |
| `governance.rs` | Priority 受控枚举、QuotaLimit、QuotaLedger（pending/concurrent 双计数）、EligibilityPolicy（Default fail-closed，`new()` 显式可用；outage→GovernanceUnavailable） |
| `fairness.rs` | HierarchicalFairQueue：tenant 轮询游标→priority→sequence，cancel 释放队列位 |
| `admission.rs` | AdmissionController：worker slot 池、单 ticket 单有效 placement、Held/Confirmed/Released、无超卖 |
| `scheduler.rs` | Scheduler 治理管线（eligibility→quota→HFQ→priority→placement→atomic reservation），只决定 WHEN/WHERE；ReadyWork 必须带 committed command id |
| `ownership.rs` | OwnershipCoordinator：P5 CAS 之上的 RunOwnershipLease（临时协调 authority）、dormant/wakeup、observed-head RPO 前置检查；不碰 journal/语义状态 |
| `dispatcher.rs` | DispatcherCoordinator：四态分类（RejectedStaleFence/Duplicate/PayloadConflict/Redelivery），CommandId failover 不变、DeliveryId 多对一 |
| `region.rs` | RegionalIngress：两模拟 region、pending/routed/failed、EventKey 去重、run/epoch 校验、ingress seq 规范序（非网络到达序） |
| `partition.rs` | Fault 9 类确定性注入、FaultInjection（routing/fence/classify_write/takeover_allowed/exactly_one_writer）、Replica RPO 检查 |
| `invariants.rs` | OwnershipHistory（generation 不复用/epoch 不变）、quota-budget 分离、region 排除语义身份、五代际 newtype 编译期分离文档 |

**未修改任何既有 crate 的 src**（仅 workspace 成员注册与 lockfile）。

## D. Scheduler（任务 §4–§7 执行证据）

- 输入纪律：`ReadyWork.command_id_hex` 强制溯源到 committed outbox；scheduler 无
  Invocation/Branch/Retry/Loop 写入路径（static + 类型边界）。
- 幂等：重复 submit 不二次计费 quota；重复 reservation 请求复用同一 ticket 的
  capacity（`duplicate_submit_is_idempotent` 断言单 reservation）。
- Quota：max_concurrent_runs/max_pending 双闸；Critical priority 在 concurrency=0
  下仍 WAITING_QUOTA（`priority_does_not_bypass_quota`）。
- Fairness：两 tenant 确定性轮询（A→B→A），priority 只在同 tenant 内排序。
- Hard/Soft：region-b 的便宜 worker 不违反 region-a residency；弱 sandbox/错误
  trust domain/GPU 不足全部 hard reject；无匹配 worker 与等待 capacity 是不同
  Operational Condition，均不产生业务 Failure、不消耗 Retry。
- 确定性：同冻结输入两次调度选同一 worker（w-a，低 load）；placement 不携带
  grant/budget 字段。

## E. Attempt / Lease（任务 §7.2–7.3）

P9 不分配任何 ExecutionGeneration（P6 AttemptController 独占，static surface 禁止
重声明）。本轮聚焦协调侧不变量：pre-start 新 generation 不增 ordinal、post-start
不透明重跑由 P6 保证并在 P7/P8 测试覆盖；P9 的 lease 验证覆盖
`RunOwnershipLease` 过期边界（issued+ttl 排他）与 stale fence 拒绝。Started Barrier
前置条件不变（Chain A 只到 admission，effect-capable 执行仍走 P6 permit + P8 grant）。

## F. Run Ownership（任务 §8–§10，最高优先级）

- **单 Writer**：P5 clone-swap CAS 实测——两个同 base 的 staged acquire 只有一个
  install 成功，第二个 `StaleBase`（`competing_acquires_linearize_by_cas`）；
  takeover 后旧 JournalWriterFence 全部 StaleOwner。
- **五代际分离**：ExecutionEpoch/RunOwnerGeneration/AttemptExecutionGeneration/
  CommandDispatchGeneration/RunOwnershipLease 各有独立 newtype/对象，编译期不可互换。
- **线性化**：情形 A（takeover 前 RunStarted 事实 seq 不变、新 owner caught-up
  检查通过）；情形 B（takeover 后旧 owner admit → StaleOwner）；无第三结果。
- **Failover 非语义事件**：4 次连续 acquire 后 epoch=0、journal 长度不变、
  CommandId::derive 逐字节相同、outbox entries 不增加。
- **Dormant**：release 后 lease inactive，wakeup 以 generation 2 重新 acquire；
  语义指针（journal_head/processed）全程不变。

## G. Failover / Recovery（任务 §10）

恢复输入严格限定 `RunManifest+EpochManifest+Plan+Checkpoint+Journal+Outbox`
（v6 L4622）；coordinator 自身只持 lease/head 侧态，`new_owner_uses_authoritative_store`
证明无语义内存。RPO 前置：`ensure_caught_up` 对 head=5/observed=3 返回
ReplicaLagging；全可见才放行。Checkpoint+Tail vs Full Replay 的等价性由 P5 recovery
模型保证（P9 不另建恢复路径，避免第二 truth）。UNKNOWN effect 在 failover 后保持
P8 `BlockedStillUnknown`，不自动 dispatch（Chain E）。

## H. Dispatcher / Ingress（任务 §11–§12）

- 四态全部实测：stale first acceptance（watermark 5 vs presented 3）拒绝；accepted
  后同 generation 重投返回同一 DeliveryId 的 Duplicate；同 CommandId 异 payload →
  PayloadConflict；新 generation 同命令 → Redelivery（新 DeliveryId，不重执行）。
- Ingress：跨 run/epoch 拒绝；同 EventKey 重复返回既有 IngressId；无 owner 时
  candidate 可 pending，route(None) 失败但不接受；canonical 顺序按 ingress sequence
  （region-b 先到也排在后入的 region-a 之后）；region 不进 EventKey/CommandId。

## I. Partition / RPO（任务 §13）

- Split-brain：`exactly_one_writer` 在正常态要求恰一有效 fence；lease-expiry fault
  下允许至多一个；双有效恒 false。
- Fail closed：OwnerStorageIsolated + fence 不可验证 → ProgressDelayed，绝不产生
  第二历史；commit response lost → RecoveryRequired。
- RPO：confirmed_head 落后的 replica 接管被 RpoLagging 阻断（明确不宣称 RPO=0，
  无真实复制）。
- 安全不放大：coordination crate 静态无 EffectGrant/ExactEffectIntent/SemanticBudget
  （仅 invariants 只读引用 SemanticBudget 做平面分离证明）；region/worker 不进语义
  身份（`verify_region_exclusion`）。

## J. P4–P9 E2E（任务 §15 五链，全部通过）

| 链 | 独立断言 |
|---|---|
| A 调度成功 | governance→HFQ→placement→reservation 全链；确定性选 w-a；reservation Held；scheduler 无 outcome 自决 |
| B 运营阻断 | 容量满→WAITING_CAPACITY；quota=0→WAITING_QUOTA（Critical 不绕）；无匹配 worker→条件而非失败；全部零 reservation |
| C Owner Takeover | caught-up 前置、generation 单调、旧 fence StaleOwner、epoch/journal/command 不变、新 fence 可继续 |
| D Split-brain | 分区下 ProgressDelayed、lagging replica 拒绝接管、exactly-one-writer 恒成立、单 canonical history |
| E Failover+UNKNOWN | commit-lost→RecoveryRequired；takeover 后 UNKNOWN 仍 BlockedStillUnknown、无新 outbox command、无 journal event |
| 附加 | capacity 生命周期 cancel 释放 slot（`capacity_lifecycle_release_on_cancel`） |

## K. Test / Conformance Gate（locked/offline/单 Job，RUST_TEST_THREADS=2）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | **FMT_EXIT=0** | **0** |
| spec-check | 17 AFIDL / 0 cross-reference errors | 同 |
| `cargo clippy --all-targets --all-features -- -D warnings` | **0（全 workspace）** | **0** |
| `cargo test --workspace -j 1` | 见下 | fwq 日志 `/tmp/p9-full-test-fwq.log`（正式聚合以运行结束输出为准） |

- P9 crate：**74/74**（lib 1、scheduler/governance 11、placement 12、ownership 11、
  dispatcher/ingress 10、partition/RPO 12、e2e 6、static 11），确定性交错，零 sleep。
- P1–P8 全回归：P8 基线 135 result 行/842 tests；P9 实测 **144 result 行 / 916
  passed / 0 failed / 0 ignored**，两机一致（842 + 74 = 916 精确对账；result 行
  +9 来自新 crate 的 1 lib + 7 集成测试目标及 workspace 目标行重计，测试总数增量
  与 P9 crate 独立运行的 74 项严格一致）。
- **guardian/cgroup 未实际执行**：`tools/run-thesis-gate.py` 适配层两机仍缺失（P5 起
  记录偏差）；上表为受限环境白名单 cargo 验证，**不宣称为受监管正式 Gate**。
- Conformance 等级：仅 MODEL_VERIFIED / INTERNAL INVARIANT_VERIFIED /
  SECURITY_GATE_TESTED；`distributed-runtime@1` 正式 Profile 未通过（无声明环境），
  DISTRIBUTED_VERIFIED/DURABLE_VERIFIED/PRODUCTION_VERIFIED 全部为零行。

## L. 架构不变量（任务 §16.L）

1. Scheduler 不决定 Workflow Branch/Retry/Loop（无写路径，ReadyWork 只携带溯源）。
2. 每 Run 至多一个 Canonical Writer（P5 CAS + exactly_one_writer 双重证明）。
3. Owner Failover 不成为 Journal Event（journal len 不变）。
4. ExecutionEpoch 不与 OwnerGeneration 混用（编译期 newtype + history 校验）。
5. Failover 不改变 CommandId（derive 输入不含 region/dispatcher/delivery）。
6. Old Writer 不可覆盖 New Owner（StaleOwner/StaleBase fail-closed）。
7. ACK≠Canonical Fact（dispatcher 侧态，无 journal 转换路径）。
8. Pre/Post-start 恢复规则保持（P6 独占 generation 分配，P9 不重声明）。
9. Quota≠Budget（独立 ledger/类型，scheduler 无 SemanticBudget 写句柄）。
10. Region/Worker 不进 Semantic Identity（region 排除词法 + CommandId 构造不含 region）。
11. RPO>0 落后副本不自动继续旧 Run（takeover_allowed 硬阻断）。
12. UNKNOWN Effect 不盲重试（P8 RetryDecision 在 failover 后保持阻断）。
13. 无第二个 Workflow Truth（coordination 全侧态；无 journal/semantic 字段/serde）。
14. 无新增 Opcode/Event/Decision/Command（仅消费冻结词汇）；冻结 registry/staging/golden 零修改。

## M. 风险与阻断

- 真实 Durable Journal Backend、跨进程强一致 Lease/Writer Fence wire schema 缺失
  （RunOwnershipLease/JournalWriterFence 均 INTERNAL）。
- CommandDispatcher/Lease 正式 Schema、Cross-region Durable Ingress、存储复制与
  RPO=0、生产 Scheduler/Quota 服务、Production Reducer 全部 BLOCKED。
- Fairness 无 starvation 数值保证（规范沉默；仅确定性轮询，假设：有限 tenant、
  单进程、无无限高优先级注入）。
- P3 PlanCore publishable blockers、P2/P4 missing_machine_fields、P8 Policy/EffectGrant
  正式机器协议、TODO-RETRIEVE-001..004、guardian/cgroup、Analysis8 staging 注册维持原样。

## N. 下一阶段输入

可复用内部接口（全部 NON-WIRE）：`Scheduler::new/submit/tick`、`PlacementMatcher`、
`AdmissionController`、`OwnershipCoordinator::acquire/release/ensure_caught_up`、
`FaultInjection`、`DispatcherCoordinator::{deliver,failover_redeliver}`、
`RegionalIngress`、`HierarchicalFairQueue`、`QuotaLedger`、invariants 套件。
冻结可直接依赖：P5 ownership CAS/fence/outbox、P6 controller/ticket/barrier、
af-execution 静态匹配 universes、P8 ExecutionFence/SemanticBudget。
BLOCKED：上述全部 wire AFIDL、真实存储/复制/多区域服务、Audit/Incident plane、
distributed-runtime@1 Profile 声明环境。本阶段未开始 P10。
