# P6 阶段报告 — TaskInvocation / Attempt / Worker Protocol / Started Barrier

> **文档编号**：AF-PHASE-P6-WORKER-STARTED-BARRIER
> **日期**：2026-10-25
> **入口**：`docs/agent-workflow-architecture-SPEC-consolidated-2026-10-25.md`、
> `docs/agent-workflow-architecture-research-v6.md`（§11、§22.9–§22.10、
> §24.9、§24.12–§24.13、§24.15）
> **范围**：Worker Protocol 的**可验证内部实现**（非 Production Worker
> Service）；未连接真实外部 Effect；未进入 P7。
> **配套矩阵**：`docs/implementation/spec-coverage.md` §10（P6 追踪行）。

## A. 环境与 Git

| 项 | 值 |
|---|---|
| 分支 | `linux/linux-primary-migration`（两机一致） |
| 起止 HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（起始=结束；本轮零提交） |
| 本地镜像 | `/home/ymj68520/projects/agentflow`（cargo 1.96.1，预检/迭代用） |
| 主开发机 | `ssh fwq:~/projects/agent-r5g2-linux-validation/workspace`（cargo 1.91.1，正式 gate） |
| P1–P5 变更保留 | 完整保留。起点实测复核 P5 报告为真：26 porcelain / 69 文件，聚合 md5 `f09727b94166ff87dc97372d0b9c339a` 两机一致 |
| P6 新增 | `crates/af-worker-protocol/`（Cargo.toml + src×9 + tests×7 = 17 文件）+ 根 `Cargo.toml` 成员注册 + `Cargo.lock`（无新外部依赖版本：af-core/af-spec/af-durability/af-reference-interpreter 为 path 依赖，sha2/hex 既有版本） |
| P5 侧本轮唯一适配 | `crates/af-durability/src/outbox.rs`：`SimulatedHandler::accept` 的 Start/Cancel target 键归一化（剥离 `/cancel` 后缀，落实 v6 §24.10/§24.11「Start/Cancel 对共享同一 handler target」）；af-durability 全部 70 测试无回归 |
| gate 适配层 | `tools/run-thesis-gate.py` 维持两机不可用（已记录偏差）；按政策白名单参数直接执行 cargo |

## B. 规范核验与机器字段审计

15 项制品分级（任务 §2.1 口径；不以 P4/P5 内部 Rust struct 冒充冻结 wire schema）：

| 制品 | 状态 | 依据 |
|---|---|---|
| `TaskInvocation` | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.9 七相位冻结；无 AFIDL |
| `TaskAttempt` | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.9 四相位 + ordinal 规则冻结；无 AFIDL |
| `AttemptEnvelope` | **NORMATIVE_SEMANTICS_ONLY** | v6 §11.2/§22.9 概念绑定清单；无 field-level schema |
| `SchedulingTicket` | **MISSING**（仅名字 §24.12） | 本轮内部模型 |
| `AttemptController` | **MISSING**（仅名字 §24.12） | 本轮内部模型 |
| `ExecutionGeneration` | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.18 五代际分离语义；P5 newtype 复用；无 wire |
| `AttemptExecutionLease` | **MISSING**（名字+语义） | 侧状态模型，不入语义状态 |
| `WorkerExecution` | **MISSING**（仅名字 §22.9） | 本轮 FakeWorker 模型 |
| `StartPermit` | **MISSING**（仅名字 §24.12） | 内部受限类型（非布尔，绑定七元组） |
| `TaskAttemptStarted` | **NORMATIVE_SEMANTICS_ONLY** | 22 事件族名冻结；payload schema 未物化（P2 open field） |
| `TaskAttemptLost` | **NORMATIVE_SEMANTICS_ONLY** | 同上 |
| `TaskAttemptOutcome` | **NORMATIVE_SEMANTICS_ONLY** | 同上；Outcome 值集为 open sheet field（P4 已记录） |
| `EffectReceipt` | **NORMATIVE_SEMANTICS_ONLY** | §22.10 四态冻结（Applied/NotApplied/PartiallyApplied/StillUnknown——P4 参考命名）；无 AFIDL |
| `UsageReceipt` | **MISSING**（仅名字） | 内部模型 |
| `ProviderDispatchRecord` | **MISSING**（仅名字 §24.13） | 内部模型 |

结论：零项 `FROZEN_MACHINE_DEFINED` → 零对象进入正式 Durable ABI；本轮全部
实现为 INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED。P4/P5 缺口基线原样。

## C. 代码增量（逐文件，crate DAG：worker-protocol → durability/reference-interpreter/spec/core，无环）

| 文件 | 协议对象 / 职责 | 测试 |
|---|---|---|
| `src/lib.rs` | crate 契约（六条非宣称）+ 导出 | static_surface |
| `src/identity.rs` | 六类身份 newtype（P1 `IdentityCategory` 分类 + `require_category` 编译期执行） | conformance×2 |
| `src/ticket.rs` | `SchedulingTicket`（仅从已提交 Outbox 命令创建；模拟 durable acceptance 显式标注） | replacement_recovery、e2e |
| `src/controller.rs` | `AttemptController`：代际唯一分配（每 Attempt 单调不复用）、`AttemptExecutionLease` 签发/吊销/过期、pre/post-start fence（canonical 查询前置） | replacement_recovery×6 |
| `src/scheduler.rs` | `FakeScheduler`（确定性 round-robin、资源不可用/预算注入、无生产调度） | e2e、started_barrier |
| `src/envelope.rs` | `AttemptEnvelope`（§22.9 概念绑定 12 类字段）+ `prepare_validate` 八项按序校验 + `WorkerView` | started_barrier |
| `src/worker.rs` | `FakeWorker`：prepare→candidate→permit 验证→typed `ExecutionHandle`→`begin_effect_capable_execution`（唯一执行入口 + 可观测计数器；无 journal/store 访问路径） | started_barrier×5 |
| `src/barrier.rs` | `canonical_started_fact`（仅 committed+processed 事实）/ `PermitIssuer::issue`（`PermitRequest`）/ `StartPermit`（七元组绑定 + `verifies_against`） | started_barrier×5 |
| `src/outcome.rs` | `OutcomeLedger`（Accept/IdempotentAck/ProtocolViolation/StaleOutcomeRejected 四路判定） | cancellation_outcome |
| `src/evidence.rs` | `EvidenceQuarantine`（accept-late/quarantine）、`FakeEffectAdapter`（计数/状态注入/崩溃位/独立 Receipt/无外部 I/O）、`ProviderDispatchRecord`、`WorkerChannel` 三通道、`UsageReceipt` | cancellation_outcome、e2e |
| `tests/`（7 文件） | started_barrier 5 / replacement_recovery 6 / cancellation_outcome 5 / conformance 7 / e2e_chain 2 / static_surface 7 / common harness | `cargo test -p af-worker-protocol`（32/32） |
| `crates/af-durability/src/outbox.rs`（适配） | handler target 归一化（`/cancel` 剥离） | af-durability 70 项无回归 |

**未触碰**：冻结 registry/rule-areas/ABI Numbers、ACE1/HashV1、13 Opcode、
22 事件、11 命令、5 决策、Analysis8 staging、portable golden、P2 draft_blocked、
P1–P5 报告与源码（除上表所列单点适配）。

## D. Invocation / Attempt（实测证据）

- **逻辑分离**：Task Retry 创建新 Attempt 不创建新 Invocation——controller 对
  同 (invocation, ordinal) 重复 `accept_schedule` 恢复同一 ticket/attempt id
  （`attempt_ordinals_and_single_business_attempt`）。
- **ordinal 连续**：P4 状态 attempts == [1..n] 断言；单一 non-terminal
  business attempt 断言。
- **ExecutionGeneration**：controller 是唯一分配方；同 Attempt 单调
  （1→2）；`pre_start_replacement` 后旧代际 `is_generation_current=false`、
  旧 lease Revoked（`pre_start_worker_lost_replaces_same_attempt`）。
- **WorkerExecution 与 Attempt/Lease 分离**：worker 身份为 RuntimeOccurrence、
  lease 身份为 AuthorityLease，编译期不可互换；e2e 中 worker-1/worker-2
  计数器独立可观测。

## E. Started Barrier（完整链路 + 计数器证据）

链路（全部在 `started_barrier::full_barrier_chain_candidate_fact_permit_execution`
与 e2e 中逐环断言）：

```text
Candidate 提交（worker）            ← 非 Fact（入队断言）
→ P5 gate admit（owner fence）      ← AppendTurn 提交才是 canonical
→ canonical_started_fact 命中      ← 仅 committed+processed 事实
→ PermitIssuer.issue → StartPermit  ← 绑定 run/epoch/invocation/attempt/
                                      generation/started_fact(event_id+seq+
                                      payload_digest)/lease_id
→ FakeWorker::verify_permit         ← scope 七元组 + 单次消费
→ begin_effect_capable_execution    ← 唯一入口，counter: 0→1（恰一次）
```

- **规范依据与模拟边界**：Started=canonical fact（v6 §11.5/§24.12 冻结语义）；
  candidate/入队/ACK/lease/mid-write 均非 Fact（`candidate_without_...`
  五种注入证明）；Permit 绑定与单次消费为本轮内部模型（wire 未冻结）。
- **计数器证据（任务 §18.E 硬要求）**：`#1–#3`（坏 envelope/lease/contract）、
  `#4`（仅入队）、`#5`（gate 拒绝）、`#6`（fact 已收但 permit 未发）、
  `#7`（permit 错配）、`#8`（stale generation）、`permit reuse`、
  `execution_entry_requires_permit_handle`（forged permit）——每条路径断言
  `execution_count == 0`；有效 permit 恰好 1。

## F. Recovery / Cancellation

- **Pre-start**（§8.1）：worker lost/lease 过期 → `pre_start_replacement`
  同 AttemptId 新 Generation + 新 lease，**ordinal 不变**；新 worker 重走
  Prepare+Barrier；stale envelope（旧代际 lease）被 prepare 拒绝。
- **Post-start**（§8.2）：`post_start_lost_fence` 只在 canonical started
  存在时合法（反向情形报 `NotCanonicalStarted`）；fence+close 后
  `AlreadyCanonicalStarted` 封死同 Attempt 重跑；Lost fact 未被 canonical
  接受时不推进任何 recovery（crash-before-admission 注入）。
- **Recovery 门**：recovery open（`recovery_pending_attempt.is_some()`）期间
  调度轮次产生零条新 `ScheduleTaskAttempt` 命令；Retry 决策归 Runtime（P4）。
- **UNKNOWN 安全**（§8.3）：注入 StillUnknown 后 recovery 无法关闭
  （reconciliation 协议缺失 → 阻断保留，未把 UNKNOWN 解释为 NOT_APPLIED）；
  e2e 失败链证明全管线总执行数恰为 1。
- **Cancellation**：cancel-before-start → tombstone（同 target slot），late
  start → `AlreadySatisfied` + prepare `CancelTombstoned` 拒绝 + counter 0；
  cancel-after-start → notice cooperative，语义状态零变化，直到 Cancelled
  outcome 走完 canonical 路径（#19）。

## G. Terminal / Evidence

- **幂等/冲突/stale 三路**：同 digest → `IdempotentAck`；异 digest →
  `ProtocolViolation`；stale 代际 → `StaleOutcomeRejected{presented, valid}`
  且 accepted 集合不变（#20–#22）。
- **Outcome 与 Effect/Usage 分离**：EffectReceipt 独立对象独立路径；late
  trusted evidence → Accept(late=true) 保留；外来代际 → Quarantine 保留
  （不销毁、不覆盖 outcome）；UsageReceipt 同通道但 ledger 零关联（#23）。
- **ACK ≠ Started/Terminal**：handler ACK 后 outbox 全 Delivered 而
  attempts 无 Started、lifecycle 非 Terminal（#24）。
- **ProviderDispatchRecord** 在（模拟）provider 调用前落位（§24.13 形态）。

## H. P4/P5 集成

- Worker 结果**只能**经 `ExternalSemanticCandidate → offer_candidate →
  admit_candidate（owner fence+gate）→ build_verified_proposal →
  commit_turn` 进入 Journal；worker.rs 无任何 store/fence 类型访问
  （`static_surface::worker_side_never_touches_journal` 词法钉死 +
  `worker_has_no_run_writer_authority` 行为断言：forged fence → StaleOwner）。
- **成功链**（§13 十六步全通）：`end_to_end_success_chain_a_then_b`——
  A、B 两次 barrier 各恰一次执行（counter 各=1）；sequence canonical 推进；
  workflow `Succeeded`；P4 invariants + journal integrity +
  `verify_recovery_equivalence`（full replay == checkpoint+tail == committed
  pointer）+ 重复重放 projection 相等（#32 determinism）。
- **失败链**：`end_to_end_failure_chain_lost_worker_unknown_effect`——
  post-start Lost + UNKNOWN → 封死 re-placement、recovery open 期间零新
  schedule 命令、无新 Attempt、总执行数恰 1、outcome ledger 零接受、
  invocation 不被伪造 terminal。

## I. Conformance / Gate

| 命令（白名单参数） | 机器 | 结果 |
|---|---|---|
| `cargo fmt --all -- --check` | fwq | **FMT_EXIT=0** |
| `cargo run --locked --offline -j 1 -p af-spec --bin spec-check -- check` | fwq | **SPEC_EXIT=0**；530+1=531 规则、0 missing、17 AFIDL、0 错误 |
| `cargo clippy --locked --offline -j 1 --all-targets --all-features -- -D warnings` | fwq | **CLIPPY_EXIT=0**（0 warning；`/tmp/p6-clippy.log`） |
| `RUST_TEST_THREADS=2 cargo test --locked --offline --workspace -j 1` | fwq | **TEST_EXIT=0；115 个测试目标，696 passed / 0 failed / 0 ignored**（P5 基线 107 目标/664 passed → +8 目标 / +32 测试，全部来自 af-worker-protocol）；日志 `/tmp/p6-test.log` |
| 同上（本地镜像复跑） | 本地 | **exit 0；115 目标，696 passed / 0 failed / 0 ignored** |
| `cargo test -p af-worker-protocol` | 本地 | 32 passed / 0 failed（started_barrier 5、replacement_recovery 6、cancellation_outcome 5、conformance 7、e2e_chain 2、static_surface 7） |
| `cargo test -p af-durability`（适配回归） | 本地 | 70 passed / 0 failed |

资源保护实际生效：`-j 1`、`RUST_TEST_THREADS=2`、offline、locked 全程；
guardian/cgroup 适配层缺失维持已记录偏差——**正式受监管 gate 记 BLOCKED，
本表为受限环境白名单验证，不得宣称受监管正式 Gate 通过**。

## J. 架构不变量

1. **Worker 不拥有 Run**：worker API 无 store/fence 路径（词法+类型双层）；
   forged fence 写入被拒。
2. **No effect-capable execution before Started Barrier**：唯一执行入口
   typed 到 permit-verified handle；所有拒绝路径 counter==0。
3. **Pre-start 可 re-place，post-start 不透明重跑**：canonical 查询决定路径；
   AlreadyCanonicalStarted/NotCanonicalStarted 双向封死。
4. **Attempt Retry 与 Invocation 分离**：retry 只产生新 ordinal，ticket 幂等
   恢复同一 attempt id；recovery open 时零新 schedule 命令。
5. **Command ACK ≠ Started/Terminal**（#24）。
6. **Stale Outcome 不覆盖**（#22 accepted 集合不变断言）。
7. **Late Effect Evidence 不静默丢失**（accept-late/quarantine 双保留路径）。
8. **No blind retry on UNKNOWN**（recovery-close 阻断 + e2e 总执行数=1）。
9. **无新增 Journal Truth/Opcode/Command/Decision**：22/11/5 封闭词汇仅从
   af-spec 消费；`static_surface::frozen_vocabularies_consumed_not_reinvented`。
10. **冻结 registry/staging/golden 未改变**：porcelain 中零冻结路径；P3
    `publishable()` 零引用（无 af-compiler 依赖）。

## K. 风险与阻断

- **Worker Protocol field-level AFIDL 全缺**（§B 表 15 项零 FROZEN）→
  全模型 INTERNAL/NON-WIRE；`SCHEMA_FROZEN` 零行。
- **Lease/Fence wire 定义缺失**：CAS 代际规则在存储事务模型内验证，不宣称
  分布式 ownership authority。
- **EffectGrant / ResourceHandle / CredentialLease 生产前置缺失**：prepare
  第 6 检查验证的是显式标记的测试授权（流程形态，非真实授权）。
- **Output Artifact durability 缺失**：Terminal Outcome 的 input/output ref
  durability 为内部 staged 模型；未宣称真实 durable。
- **P5 真实持久化后端缺失**：durable acceptance 为模拟语义；跨进程恢复未验证
  → `DURABLE_VERIFIED` 零行。
- **Production Reducer 未完成**：AppendTurn 仍走 P5 §6.2 受限注入接口。
- **P3 发布门**：三项 blocker 原样。
- **TODO-RETRIEVE-001..004**：维持 BLOCKED。
- **guardian/cgroup 缺失**：受监管正式 gate BLOCKED（见 §I 声明）。
- **Provider Reconciliation 协议缺失**：UNKNOWN 只能安全阻断，不可恢复为
  APPLIED/NOT_APPLIED 判定。

## L. P7 输入（Await / Signal / Timer / Child Lifecycle 备援清单）

**可直接复用（内部模型，NON-WIRE）**：
- `AttemptController`/`AttemptExecutionLease`/代际 fence——Timer/Child 的
  物理 lease 模型同构。
- `SimulatedHandler` target FSM（P5）+ 本轮 target 归一化——Timer/Wait/Child
  Start/Cancel 对直接复用（P5 `start_cancel_pair` 已含 timer/wait/child/
  obligation 四对）。
- `PermitIssuer` + `canonical_started_fact` 查询模式——ChildExecution 的
  「ACK≠Started」barrier 可按同构实现（ChildStarted fact 查询）。
- `FakeEffectAdapter`（计数/注入/崩溃位）——Timer fire 与 Child terminal 的
  受控模拟基座。
- `EvidenceQuarantine`/`OutcomeLedger`——晚到 Signal/Timer 事实的证据路径。
- `WorkerChannel` 三通道——child streaming 的通道基线。
- tests/common `Harness`（P5 store+P6 组件装配）——P7 场景的测试底座。

**正式 Durable Contract（冻结依据）**：22 事件/11 命令/5 决策封闭词汇
（af-spec）；13 opcode 语义（P4）；§24.9 的 Wait/Timer/Child 语义相位。

**仍 BLOCKED（P7 前置）**：全部 field-level AFIDL 与 golden；真实持久化
后端；Production Reducer；正式 Lease/Fence wire；P3 发布门三项。

本阶段未开始 P7 的任何实现。

---

**阶段结束声明**：P6 交付完成，现在停止。未提交、未 Push、未合并、未重物化
staging；未进入 P7。
