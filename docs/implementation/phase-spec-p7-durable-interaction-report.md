# P7 阶段报告 — Await / Signal / Timer / Child Durable Interaction

> **文档编号**：AF-PHASE-P7-WORKER-STARTED-BARRIER 之后，DURABLE-INTERACTION@1
> **日期**：2026-11-04
> **入口**：P7 任务文本（Durable Await/Signal Ingress/Early-signal Mailbox、Timer
> Handler + Virtual Time、ChildExecution Lifecycle、Start/Cancel Handler
> Acceptance + Tombstone、Canonical Acceptance 竞争、TIMEOUT/AWAIT/CALL_SUBFLOW、
> Structured Concurrency/Owned-child Closure）
> **配套矩阵**：`docs/implementation/spec-coverage.md` §11
> **范围**：`crates/af-interaction-runtime`（INTERNAL / NON-WIRE / NOT PRODUCTION
> PUBLISHED 内部交互模型；Fake ingress/timer/child，显式 VirtualTime，无外部 I/O）。
> 未连接真实 HTTP/webhook、生产 timer scheduler、生产 child run service；未进入 P8。

## A. 环境与 Git

| 项 | 值 |
|---|---|
| 分支 | `linux/linux-primary-migration`（两机一致） |
| 起止 HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（本轮零提交） |
| P7 起点实测复核 | 26 porcelain / 88 文件，两机逐文件一致 |
| P7 结束 | 29 porcelain / 106 文件（新增 crate 15 文件 + 报告 + 覆盖矩阵；修改 9 个既有文件） |
| 本地镜像 | `/home/ymj68520/projects/agentflow`（cargo 1.96.1） |
| 主开发机 | `ssh fwq:~/projects/agent-r5g2-linux-validation/workspace`（cargo 1.91.1） |
| gate 适配层 | `tools/run-thesis-gate.py` 维持两机不可用（已记录偏差）；按政策白名单参数直接执行 cargo |
| P1–P7 成果保留 | 完整保留。冻结 registry/rule-areas/ABI Numbers、13 opcode、22 事件、11 命令、5 决策、Analysis8 staging、portable golden、P2 draft_blocked 原样 |

> **聚合 md5 口径说明**：P6 报告记录的 `89368bac…` 与本轮重算的 `f2f339e4…`（P7
> 前）不同，差异来自重算脚本（本轮脚本同时展开目录并逐文件排序，可复现）。两机在
> 同一脚本下逐文件 md5 完全一致，内容无漂移。

## B. 规范核验与机器字段审计（任务 §2.1，18 对象）

18 对象逐项核对 v6/SPEC/17 个 AFIDL/SHEETS（独立 explorer 全文提取 + 人工复核）：

| 对象 | 状态 | 依据 / 缺口 |
|---|---|---|
| WaitState | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.9「出现即 ARMED，无 CREATED 相位」；pending-wait AFIDL SHEETS 明示缺失 |
| WaitCondition | **NORMATIVE_SEMANTICS_ONLY** | v6 §2.1/§17.12 命名，零字段 |
| CorrelationHandle | **NORMATIVE_SEMANTICS_ONLY（SHOULD 强度）** | v6 §4.4「推荐每次交互独立 interaction_id」；无 schema；匹配谓词缺失 |
| InteractionId | **NORMATIVE_SEMANTICS_ONLY（SHOULD）** | Interaction 非 kernel opcode（§22.15）；INTERACTION@1 为 OPTIONAL PROFILE |
| SignalEnvelope | **MISSING** | 名字在规范中不存在；仅有 ingress 管线描述与通用 JournalEventEnvelope（文本块） |
| SignalAccepted | 事件名 **FROZEN**；payload schema **MISSING** | §22.5/§24.5 22 族成员；SHEETS 明示 payload schema 缺失 |
| PendingSignalMailbox | **NORMATIVE_SEMANTICS_ONLY** | §22.7 canonical state 含「pending Signal mailbox」；§24.9 按 JournalSeq 排序；mailbox record AFIDL 缺失；可仅由 Journal 重建 |
| SignalConsumptionRecord | **MISSING（不变量冻结）** | 无此对象；至多消费一次是冻结不变量（§4.4/§22.7），消费为派生状态 |
| TimerState | **NORMATIVE_SEMANTICS_ONLY** | 相位 `active/fired/closed` 文本冻结；IR 显式排除 TimerId/TimerState |
| TimerId | **NORMATIVE_SEMANTICS_ONLY** | §22.3 subordinate object deterministic derived ID 偏好；无具体派生 |
| TimerFired | 事件名 **FROZEN**；payload schema **MISSING** | late-fire 语义由 Gate + current state 决定（§24.9） |
| TimerHandlerTarget | **MISSING** | 仅有通用四态 target FSM（§24.11） |
| ChildExecution | **NORMATIVE_SEMANTICS_ONLY** | 四相位冻结；linkage/admission 字段缺失 |
| ChildExecutionId | **MISSING / NORMATIVE 类比** | 无 ID 规则；按 §22.3 派生 ID 偏好与 run/epoch scope 类比 |
| ChildExecutionStarted | 事件名 **FROZEN（§24.5）**；payload **MISSING** | §22.5 旧名 `ChildStarted`（命名漂移，见 §B.1） |
| ChildExecutionTerminal | 事件名 **FROZEN（§24.5）**；payload **MISSING** | 同上，旧名 `ChildTerminal` |
| ChildRunBinding / ParentChildOwnership | 对象名 **MISSING**；语义 **NORMATIVE** | 「Every running child belongs to exactly one Scope」（§4.2）+「terminal owner ⇒ no active owned semantic child」（§24.7）+ v1 no detach |
| CancellationTombstone | **NORMATIVE_SEMANTICS_ONLY** | FSM 态 CANCEL_TOMBSTONE 与「durable tombstone」行为冻结（5 pairs）；无字段/保留期 schema |

**结论：零项 FROZEN_MACHINE_DEFINED（字段级）**；只有静态 plan 侧
`AwaitBody/TimeoutBody/CallSubflowBody`（`spec/idl/semantic-ir.afidl`）是机器冻结的。
本轮全部 Rust 类型为内部受限表示，不注册、不冒充 wire schema。

### B.1 冲突/漂移记录（不静默取舍）

1. **事件命名漂移**：§22.5 用 `ChildStarted/ChildTerminal`，§24.5（固定 22 族、更晚出）
   用 `ChildExecutionStarted/ChildExecutionTerminal`。冻结 registry
   `af-spec/src/opcodes.rs::JOURNAL_EVENT_FAMILY` 采用 `ChildStarted/ChildTerminal`
   （P4/P5 以此为准且 registry 受保护不可改）。本轮**以冻结 registry 为准**，漂移作为
   规范层缺口上报，不修改 registry。
2. **CommandSlotKey 取值未冻结**：v6 只冻结
   `CommandId = derive(RunId, ExecutionEpoch, CommandSlotKey)`，未枚举每命令 slot
   形状。本轮发现 P4 为 ScheduleTimer/CancelTimer 使用相同 slot（见 §C.2），做最小
   参考实现修正。
3. **cross-epoch correlation** 无逐字规则；本轮采用安全策略（旧 epoch signal 拒绝），
   保留为 BLOCKED 缺口。
4. **CancelWait 后信号再匹配/保留期**未冻结；本轮只保证信号不删除（mailbox 不动），
   不自创重匹配语义。

## C. 代码增量（逐文件，crate DAG 无环）

### C.1 新 crate `crates/af-interaction-runtime`（15 文件，INTERNAL）

DAG：`af-interaction-runtime → af-core / af-spec / af-durability / af-reference-interpreter`；
dev-deps：af-idl/af-ir/af-semantic/**af-worker-protocol**（仅 §11.4 live-attempt
链路）/serde_json。无环；service 层不依赖 worker-protocol（static_surface 词法钉死）。

| 文件 | 职责 |
|---|---|
| `src/lib.rs` | 六条非宣称契约 + 模块图 + 导出 |
| `src/identity.rs` | InteractionId/CorrelationHandle/TimerId/ChildExecutionId（P1 RuntimeOccurrence 分类，编译期 category witness） |
| `src/signal.rs` | SignalEnvelope（8 绑定）、FakeAuthenticator/FakeSignalValidator（TEST 标记）、SignalIngress（7 类 IngressRejection，只读 store，输出 candidate）、内部 correlation digest |
| `src/mailbox.rs` | MailboxView（JournalSeq 序、first_match、consumed、unique）、`reconstruct_mailbox_from_journal`（仅 committed+processed）、重建一致性 |
| `src/timer.rs` | VirtualTime、TimerPhase(active/fired/closed+tombstone)、FakeTimerService（register/cancel/advance/fire_candidate_for/crash_reset）、TimerServiceError、TimerCancelOutcome |
| `src/child.rs` | ChildSidePhase、FakeChildRuntime（(run,child_run)→唯一 parent 索引、Start/Cancel 侧态、started/terminal candidate、mark_*）、OwnershipError/ChildRuntimeError/ChildCancelOutcome |
| `src/dispatch.rs` | 共享 OutboxDriver：`dispatch_pending`（确定性 CommandId 序，经 P5 SimulatedHandler）、`fail_and_redeliver`（ACK 丢失→新 DeliveryId→duplicate ACK） |
| `src/invariants.rs` | 6 项 P7 交互不变量 + `check_all`（P4 11 项 + P7 + mailbox journal 重建） |
| `tests/common/mod.rs` | 4 个 pin plan（root-AWAIT / SEQUENCE(INVOKE,AWAIT) / TIMEOUT(INVOKE) / CALL_SUBFLOW）、Harness、service sync、紧凑移植的 P6 worker bridge |
| `tests/signal_await.rs` | 方向 1–10（11 测试） |
| `tests/timer_virtual.rs` | 方向 11–20（10 测试） |
| `tests/child_lifecycle.rs` | 方向 21–32（11 测试） |
| `tests/e2e_chains.rs` | §11.1/§11.2/§11.3 三成功链 + §11.4 安全失败链（4 测试） |
| `tests/recovery_consistency.rs` | 方向 33–40（8 测试） |
| `tests/static_surface.rs` | 8 项词法/结构门 |

### C.2 既有 crate 的最小修正（P4×3、P5×2、工具链卫生×6 处 3 crate）

P4（`af-reference-interpreter/src/reducer.rs`，参考解释器非冻结 ABI）：

1. **CancelTimer slot 消歧**：child-won 与 run-cancel 两处 CancelTimer 的
   CommandSlotKey 改为 `{timer_slot}/cancel`（payload.timer_slot 不变）。原因：
   CommandId=derive(run,epoch,slot)，Schedule 与 Cancel 同 slot 产生同 ID 不同 payload，
   P5 正确报 RUNTIME_COMMAND_CONFLICT；P7 经 TIMEOUT outbox 实测暴露。P4 44 测试无回归。
2. **timer-win 取消命令贯通**：`TimerFired` 赢时 loser cancellation 原来写入
   `&mut Vec::new()`（命令丢弃）；`apply_event` 增加 commands 参数，取消命令进入本
   turn outbox。P4 原测试因 child 无 attempt（纯语义取消）未暴露；live-attempt 链暴露。
3. **CancelRequested attempt 可收 terminal outcome**：任务 outcome 的相位门原为
   `== Started`，使 cooperative cancellation（§22.4 等待 child 收束）无闭合路径。
   改为 `Started | CancelRequested`；stale-*generation* outcome 拒绝仍在 P6
   OutcomeLedger（v6 §22.9 的正确位置）。P6 32 测试无回归（#19 走 Started 相位）。

P5（`af-durability`）：

4. **child handler target 归一化**：SimulatedHandler 在 pair="child" 时再剥
   `/child`（Start slot `op1:` 与 Cancel slot `op1:/child/cancel` 现归一到
   `child/op1:`），tombstone 跨 Start/Cancel 生效。af-durability 70 测试无回归。
5. **admission run/epoch 强校验（新增硬边界）**：`admit_candidate` 此前不校验
   candidate 自身 run_id/epoch（错误变体 RunIdentityMismatch/EpochMismatch P5 已
   定义但未在 admit 路径执行）；补上 per-Run journal 的 cross-run/cross-epoch 隔离
   （v6 §24.5）。offer/admit 双层现在都拒绝外来事实。

工具链卫生（clippy 1.96 新 lint，语义等价，非 P7 范围代码，均附注释/已在报告披露）：
af-flow/canonical.rs 1 处、af-contract/{canonical,universe}.rs 4 处 `sort_by→sort_by_key`；
af-portable/pipeline.rs 3 处同；af-portable/validation/content.rs 1 处
`map().unwrap_or(false)→is_ok_and`。相关 crate 测试全过。

## D. Await / Signal

- **被动 durable suspension**：AWAIT 仅占语义态；src 词法无 controller/lease/permit/
  worker 类型（static 测试）；无 ScheduleTimer 关联（`await_has_no_implicit_timeout`）。
- **Early mailbox**：signal 先于 AWAIT 接受时入 P4 canonical mailbox（JournalSeq
  序）；AWAIT 进入直接消费，**零 ArmWait 命令**（chain_1 断言 outbox 无 ArmWait）。
- **单次消费**：同 candidate 重投→P5 Duplicate（同 seq）；同 correlation 两个 signal
  时最低 seq 被消费、另一个留 pending；replay 不重复消费（mailbox consumed 计数
  full_replay 后仍为 1）。
- **Ingress 信任链**：unauthenticated / unknown run / epoch mismatch / 空 correlation /
  空 target / 未注册 signal type / payload schema 拒绝 / run terminal 后拒绝，八类分支
  全覆盖；测试 authenticator/validator 显式 TEST，非生产 PolicyDecision。
- **CancelWait ≠ DeleteSignal**：取消后 mailbox 条目原样保留，handler target
  tombstone，late ArmWait（同 target 新 CommandId）→ AlreadySatisfied。

## E. Timer（显式虚拟时间）

- `VirtualTime(u64)` 显式输入；src 无 SystemTime/Instant/sleep/std::thread/rand
  （static 词法）；`due_slots` 按 (deadline, slot) 全序，clone 双跑候选逐字节相等。
- ACK 不是 Fired；pending ingress 中的 candidate 不是事实
  （`timer_fired_only_through_gate` 双段断言）；重复 TimerFired 同 key/dedupe→Duplicate；
  child terminal 后 late fire 经 reducer 无匹配 active child→惰性，Succeeded 不被改写。
- cancel-before-schedule：FSM（cancel 先 Accepted 建 tombstone）+ service
  （register→Tombstoned 错误）双层证明 late schedule 不复活。
- 竞争：相同 VirtualTime(100) 输入，仅准入顺序不同 → timer-first=TimedOut、
  child-first=Succeeded（`journal_seq_decides_simultaneous_*`、
  `competition_does_not_depend_on_wall_clock`）。
- timer 赢 + live attempt：root Completing + latch TimedOut（workflow_outcome 仍
  None）→ CancelTaskAttempt Accepted（ACK 不 terminal）→ Cancelled outcome 经 P6
  协议门/canonical journal → parent Terminal TimedOut；执行计数器全程 == 1。
- stale：dispatch watermark 拒绝旧 dispatcher（StaleDispatch）；timer register 旧
  generation 拒绝。
- handler 崩溃：`crash_reset` 清易失表，SimulatedHandler durable acceptance 存活 →
  redelivery=duplicate，重新 register 幂等；任何时刻无 TimerFired 事实从 ACK 推出。

## F. ChildExecution

- 相位链全经 canonical fact：ACK→StartRequested（无 child_run id）；ChildStarted
  fact→Started（child_run 写入）；ChildTerminal fact→Terminal + latch + workflow
  outcome；side runtime 的 mark_started/mark_terminal 只在 gate 接受后调用。
- terminal 不可逆：精确重投 Duplicate；异 EventKey 的第二终局事实 reducer fail-closed；
  同 key 异 dedupe→EventKeyConflict。
- Ownership：(run, child_run) 双键索引；空 parent→DetachedChildForbidden；第二 parent→
  AlreadyOwnedByOtherParent；终局后 active_owned_children==0。
- Cancel：started 后 RunCancelRequested sweep 发 CancelChildExecution，相位
  CancelRequested，root 不 terminal；Cancelled terminal fact 才收束（parent
  Cancelled）；ACK 单独不 terminal。
- Cancel-before-start：handler tombstone（AlreadySatisfied）+ runtime tombstone
  （started_candidate 拒绝）双边界。**已知残留缺口**：伪造的 ChildStarted canonical
  fact 在 reducer 层仍会按 StartRequested 语义匹配（wire 级强制依赖缺失的 admission
  schema）；本轮模拟层拒绝生产该 candidate，wire 级强制随 ChildStarted payload AFIDL
  BLOCKED 上报，不擅自修改 reducer 事实语义。
- Cross-run：两 run 同名 child_run 索引独立；run-OTHER 的 candidate 在 offer 即被
  RunIdentityMismatch 拒绝，admit 路径亦有同校验（纵深防御）。

## G. 三条 E2E + 一条失败链（§11）

| 链 | 步骤断言 | 结果 |
|---|---|---|
| chain_1 Early Signal→AWAIT（11 步） | RunStarted seq1；ingress 五段；mailbox pending；P6 barrier 执行 INVOKE A（counter）；AWAIT 直接消费无 ArmWait；terminal Succeeded；consumed==1；checkpoint 前后 full==tail==committed；check_all | pass |
| chain_2 Timer→TIMEOUT→child closure（14 步） | ScheduleTimer Accepted→Active；P6 barrier live attempt counter==1；TimerFired canonical；latch TimedOut + Completing；CancelTaskAttempt Accepted 非 terminal；Cancelled outcome 收束；Terminal TimedOut；recovery 等价 | pass |
| chain_3 CALL_SUBFLOW（12 步） | Start ACK 后无 ChildStarted 事实且 Active；fact→Started；terminal Succeeded→parent terminal/workflow outcome；active owned=0；checkpoint + recovery | pass |
| chain_4 安全失败链 | cancel-before-start tombstone；late start AlreadySatisfied 且无 started candidate；stale gen-8 被 gen-9 watermark 拒绝；ACK 丢失 redelivery=duplicate 零新事实；foreign signal ingress 拒绝；check_all 合法 | pass |

## H. Replay / Recovery

- `same_history_twice_is_identical`：两次独立 drive 的 SemanticStateProjection 相等。
- mixed signal/await 历史 + 两个中点 checkpoint：full replay == checkpoint+tail ==
  committed pointer；recovery 后 consumed 计数==1。
- redelivery（`fail_and_redeliver`）journal 长度/投影零变化。
- writer takeover：owner-2 线性接管（generation 2），旧 fence admit→StaleOwner。
- unknown journal variant（P5 corruption 注入）→ full_replay 错误（fail-closed，
  不跳过）。
- P4 11 项 + P7 6 项不变量在 timeout 链 armed/executing/completing/closed 全程通过。

## I. Conformance / Gate

| 命令（白名单参数，locked/offline/单 Job，test threads 2） | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | **FMT_EXIT=0** | **FMT_EXIT=0** |
| `cargo run -p af-spec --bin spec-check -- check` | 530+1 规则、17 AFIDL、0 missing、0 error | 同（0 cross-reference errors） |
| `cargo clippy --all-targets --all-features -- -D warnings` | **CLIPPY_EXIT=0**（含新 crate 与 6 处卫生修正） | **CLIPPY_EXIT=0**（另修一处 1.91 let_and_return） |
| `RUST_TEST_THREADS=2 cargo test --workspace` | **124 targets / 748 passed / 0 failed / 0 ignored**（日志 `/tmp/p7-full-test-local.log`） | **124 / 748 / 0 / 0**（日志 `/tmp/p7-full-test-fwq.log`） |

- P7 crate 自身：**52/52**（signal 11、timer 10、child 11、e2e 4、recovery 8、static 8）。
- P4 44 / P5 70 / P6 32 在全部最小修正后无回归；af-flow/af-contract/af-portable
  卫生改写后各自测试全过。
- **资源保护实际生效：guardian/cgroup 采样未运行**——`tools/run-thesis-gate.py`
  适配层两机仍缺失（P5 起记录的偏差）；上表为受限环境白名单 cargo 验证，**不得宣称为
  受监管正式 Gate**。RLIMIT_AS 8GiB / 6 CPU / tasks128 / PID128 / 90 分钟政策未变。
- 无 guardian/cgroup 时所有测试无 sleep/thread/wall-clock，确定性交错（staged CAS/
  显式 VirtualTime/event 注入），无随机种子。

## J. 架构不变量

1. **无新增 Workflow Truth**：service（signal/timer/child/mailbox/identity）src 词法
   无 admit/commit/append/offer/dispatch/checkpoint/JournalWriterFence；唯一出口是
   ExternalSemanticCandidate。
2. **冻结词汇零变更**：22/11/5/13 全部经 af-spec/P4 消费；无 escape-literal
   （RunTask/CallModel/WriteJournal/CreateInteraction/MutateState 词法门）；
   SignalAccepted/TimerFired/ChildStarted/ChildTerminal 仅以 P4 payload variant 出现。
3. **ACK 边界**：ArmWait/ScheduleTimer/StartChildExecution/Cancel* 的 ACK 全部留 outbox
   簿记，无任何 ACK→journal/event/state 路径（类型与行为双证）。
4. **无新 digest domain**：仅复用 `af_durability::journal::internal_sha2`（correlation
   digest 一处），无 DigestDomain/HashV1/serde。
5. **Await 无 worker**：crate src 不依赖 af-worker-protocol（仅测试桥接用 dev-dep）。
6. **结构化并发**：exactly-one-parent、no-detach、terminal owner 无 active child
   （P4 与 P7 双不变量）、timer 赢后 Completing 不收尾不 terminal。
7. **P3 发布门零引用**：无 af-compiler 依赖、无 `publishable` 调用；P2 draft_blocked、
   Analysis8 staging、frozen registry/golden 未触碰（porcelain 路径核对）。
8. **所有权/隔离**：Run/epoch 绑定在 offer + admit 双层；CommandId 不含
   turn/seq/region/dispatcher/delivery/clock（P5 公式原样复用）。

## K. 风险与阻断

- **Wait/Signal/Timer/Child field-level AFIDL**：全部 BLOCKED（§B 表）；
  SCHEMA_FROZEN 零行。
- **真实 Durable Backend 缺失**：DURABLE_VERIFIED 零行；handler/timer/child 的 durable
  acceptance 仍为进程内模拟（SimulatedHandler 的 acceptance map / FakeChildRuntime
  表均为内存态），跨进程恢复未验证；`crash_reset` 只模拟易失侧态丢失。
- **生产服务**：无 HTTP/webhook、无生产 scheduler/child run service、无 RunManifest/
  admission；authenticator/validator 是 TEST fakes；PRODUCTION_VERIFIED 零行。
- **规范缺口**：cross-epoch mailbox 规则、CancelWait 后再匹配/保留期、
  §22.5↔§24.5 事件命名漂移、CommandSlotKey 取值、correlation 匹配谓词、
  ChildStarted/Terminal payload、child admission linkage、timer arm/child start
  先后机器规则（SHEETS 已列）。
- **伪造 child-start 的 wire 级强制**：见 §F 末，依赖 ChildStarted payload AFIDL。
- P3 发布门三项 blocker、TODO-RETRIEVE-001..004 维持 BLOCKED；Provider
  Reconciliation 协议仍缺失（P6 阻断原样）。

## L. P8 输入（Effect/Resource/Authority/Information Flow 备援）

内部接口与基线，供下一阶段复用（全部 INTERNAL/NON-WIRE）：

- `SignalIngress::ingest(store, auth, validator, SignalEnvelope) -> ExternalSemanticCandidate`
  （7 类 IngressRejection；TEST auth/validator  seam 可替换为生产 PolicyDecision）。
- `MailboxView::of/first_match/pending` 与
  `reconstruct_mailbox_from_journal(store)`（journal-only 重建）。
- `FakeTimerService::{register,cancel,advance,fire_candidate_for,crash_reset}` +
  `VirtualTime`（active/fired/closed 侧态；candidate 出口统一）。
- `FakeChildRuntime::{on_start_accepted,on_cancel_accepted,started_candidate,
  terminal_candidate,mark_started,mark_terminal,active_owned_children,owner_of}`
  （(run,child_run) 双键 ownership；无 detach）。
- `dispatch_pending / fail_and_redeliver`（统一五对 Start/Cancel 机制；三值 ACK）。
- `check_all(store)`（P4 11 + P7 6 + journal mailbox 重建，一条入口）。
- P4 修正后语义可直接复用：CancelTimer 独立 slot、timer-win cancel 命令贯通、
  CancelRequested outcome 闭合路径——P8 effect/resource cancellation 传播可依赖
  Completing→cleanup→Terminal 的同一收束模型。
- 正式 Durable Contract 冻结依据：ingress envelope、SignalAccepted/TimerFired/
  ChildStarted/ChildTerminal payload、mailbox record、CommandSlotKey 取值、
  correlation 谓词、child admission linkage 的 AFIDL 仍全部待物化。
本阶段未开始 P8。
