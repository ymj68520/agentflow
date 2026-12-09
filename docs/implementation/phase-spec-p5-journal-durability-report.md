# P5 阶段报告 — Canonical Journal / AppendTurn / Transactional Outbox / Checkpoint & Recovery

> **文档编号**：AF-PHASE-P5-JOURNAL-DURABILITY
> **日期**：2026-10-25
> **入口**：`docs/agent-workflow-architecture-SPEC-consolidated-2026-10-25.md`、
> `docs/agent-workflow-architecture-research-v6.md`（§6、§12.4、§22.5–§22.10、
> §24.4–§24.12、§24.18、§24.19、§24.21–§24.23）
> **范围**：Workflow Runtime 持久化一致性基础的**单进程内部事务模型**。
> 未实现 Production Worker、外部 Effect Gateway、真实 Scheduler、
> Multi-region Runtime、真实持久化后端。未进入 P6。
> **配套矩阵**：`docs/implementation/spec-coverage.md` §9（P5 追踪行）。

## A. 环境与 Git

| 项 | 值 |
|---|---|
| 分支 | `linux/linux-primary-migration`（两机一致） |
| 起止 HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（起始=结束；本轮零提交） |
| 本地镜像 | `/home/ymj68520/projects/agentflow`（cargo 1.96.1，预检/迭代用） |
| 主开发机 | `ssh fwq:~/projects/agent-r5g2-linux-validation/workspace`（cargo 1.91.1，正式 gate） |
| P1–P4 变更保留 | 完整保留。**本轮起点实测**：45 个实际文件（24 条 porcelain，含目录展开），两机聚合 md5 `6f0cefdace6ad39fcfc5308c880b2cab` 一致。P4 报告的「45 文件 / 24 porcelain」复核为真 |
| P5 新增 | `crates/af-durability/`（Cargo.toml + src×12 + tests×9，共 22 个文件）+ 根 `Cargo.toml` 成员注册 + `Cargo.lock`（+47 行，无新外部依赖版本：sha2 0.10 / hex 0.4 为 workspace 既有版本） |
| gate 适配层 | `tools/run-thesis-gate.py` 维持两机不可用（缺 `../venvs/linux-primary-v1` 等已记录偏差）。按政策白名单参数直接执行 cargo：`--locked --offline -j 1`、`RUST_TEST_THREADS=2`、`CARGO_NET_OFFLINE=true` |
| 资源约束遵守 | jobs 1 / test-threads 2 / 离线 / 锁定；无 sudo；未动全局 PATH/toolchain/cache；未重物化 staging/golden；未运行重物化工具 |

## B. 规范核对与机器字段审计

**14 项机器制品分级**（任务 §2 口径；判定基准=冻结 AFIDL/registry/golden，
不以参考解释器同名 Rust struct 冒充）：

| 制品 | 状态 | 依据 |
|---|---|---|
| `JournalEventEnvelope` | **NORMATIVE_SEMANTICS_ONLY** | v6 §22.5 字段名层冻结；无 field-level AFIDL（P2 缺口原样） |
| `ExternalSemanticCandidate` | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.5/§24.11 语义（不得自带信任字段）；无 schema |
| `JournalEventKey` | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.5 语义槽定义；无机器编码 |
| `JournalSeq` | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.5 per-Run 1..连续；无 wire 定义 |
| `AppendTurn` | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.6 五元组语义；无 schema |
| `TurnId` | **MISSING**（仅名字） | 无推导规则冻结 |
| `TurnCommitDigest` | **MISSING** | 无推导规则冻结 |
| `RuntimeCommandEnvelope` | **NORMATIVE_SEMANTICS_ONLY** | v6 §22.6 字段名层；11 命令封闭已冻结（P2 `RUNTIME_COMMANDS`） |
| `OutboxEntry` | **MISSING**（仅 §22.6 语义） | 无持久化枚举机器定义 |
| `CheckpointStateSnapshot` | **NORMATIVE_SEMANTICS_ONLY** | v6 §24.19 内容清单；无 schema |
| `SemanticExecutionState` | **REFERENCE_ONLY** | P4 `ReferenceSemanticState`（参考结构）；`af-core` 预留 digest 域 `semantic-execution-state`（本轮未使用该域） |
| `StateDigest` | **MISSING** | 无推导规则；本轮以 typed projection 比较，不宣称 digest |
| `JournalWriterFence` | **MISSING** | 仅名字+语义（v6 §24.18）；无 wire 定义 |
| `RunOwnerGeneration` | **MISSING** | 同上 |

**结论**：没有任何一项达到 `FROZEN_MACHINE_DEFINED`，因此本轮零对象进入正式
Durable ABI；全部实现标注 INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED。
P4 的 55 section / 56 字段缺口基线原样保留，一条未填充。

## C. 实际代码（逐模块）

新 crate `crates/af-durability`（依赖：af-spec、af-reference-interpreter、
sha2 0.10、hex 0.4；dev-deps：af-idl/af-ir/af-semantic/serde_json——均为
workspace 既有版本）：

| 文件 | 符号/职责 | 测试入口 | ABI 影响 |
|---|---|---|---|
| `src/lib.rs` | crate 契约（INTERNAL/NON-WIRE 六条非宣称）+ 模块导出 | `static_surface::internal_non_wire_marker_is_declared` | 新 crate 公共面（非 wire） |
| `src/error.rs` | `DurabilityError`（20 变体，全部 fail-closed） | 正/负例各测试 | 无序列化 |
| `src/fencing.rs` | 五种 generation 独立 newtype、`JournalWriterFence::validate`、`RunOwnershipRecord`（单调 CAS acquire） | `fencing`×6 | 无 |
| `src/journal.rs` | `JournalEventEnvelope`（§22.5 全字段内部模型）、`JournalState`（append/classify/anchor/verify_integrity）、`DedupeInput`（显式内部去重输入）、`internal_sha2`（plain SHA-256，非 HashV1） | `journal_gate`、`crash_matrix` | 不触碰 14 域 registry |
| `src/candidate.rs` | `ExternalSemanticCandidate`（信任字段结构性不存在）、`PendingFactStore`（持久 ingress） | `journal_gate::cross_run_ingress_rejected` | 无 |
| `src/gate.rs` | `AcceptanceGate::derive`（derived, never stored；window∈{0,1}） | `journal_gate` | 无 |
| `src/outbox.rs` | `CommandId`（Run+Epoch+Slot 内部推导）、`OutboxEntry/State` 五态机、`AckKind` 三值、`SimulatedHandler`（durable accept + tombstone FSM） | `outbox_tests`×9 | 无 |
| `src/proposal.rs` | 受限 Turn Proposal 构建器（P4 reducer live compute → 镜像 replay 登记 → 独立 replay 复核） | `cross_validation`、`append_turn` | 非生产写入口（§6.2） |
| `src/turn.rs` | `TurnKey`/`TurnCommitDigest`（内部受限表示）、`TurnProposal`、`CommittedTurn` | `append_turn` | 未注册新 Digest Domain |
| `src/store.rs` | `DurabilityStore`/`StoreState`（clone-and-swap 单点提交 + 版本 CAS + `Failpoint`×8 + `Corruption`×4 + crash 记录） | 全部套件 | 无 |
| `src/projection.rs` | `SemanticStateProjection`（v6 §22.7 规范内容清单的 typed projection + 确定性内部 digest） | `cross_validation`、`checkpoint_recovery` | 不宣称 StateDigest |
| `src/checkpoint.rs` | `CheckpointStateSnapshot`（禁存字段结构性不存在）、`validate`（7 类拒绝）、`select_best`（K≤N） | `checkpoint_recovery` | 无 |
| `src/recovery.rs` | `full_replay`/`checkpoint_tail_replay`/`verify_recovery_equivalence`（P4 `replay_turn`/`verify` 复用；processed 指针截断） | `checkpoint_recovery`、`cross_validation` | 无 |
| `tests/`（9 文件） | journal_gate 9 / append_turn 11 / outbox_tests 9 / checkpoint_recovery 9 / fencing 6 / crash_matrix 15 / cross_validation 4 / static_surface 7 / common fixtures | `cargo test -p af-durability` | — |

**未触碰**（冻结保护清单）：`spec/registry/**`、rule-areas/rules/
specifications、Analysis8 staging、portable-root-export golden、13 Opcode
ABI、ACE1/HashV1 行为、P2 runtime-golden.json draft_blocked、P1–P4 全部
源码与报告（本轮对既有 crate 源码改动为**零**，仅根 `Cargo.toml` 增成员、
`Cargo.lock` 增成员行）。

## D. Journal 与 Gate（实测）

- **Seq 连续**：`RunStarted` 固定 seq1（唯一 pre-owner 事件）；其后每 fact
  `head+1`；`verify_integrity` 全链复核（连续性+家族成员+payload/type 一致）
  ——`run_started_is_seq1_and_journal_continuous`。
- **EventKey 三分**：same key+same dedupe→Duplicate（保留原 identity/seq，
  零新事实）；same key+different dedupe→`EventKeyConflict` fail closed；
  new key→Accepted。跨 Run/Epoch ingress 拒绝
  ——D/E 3 项测试 + crash_13/14。
- **Gate 互斥（确定性并发，无 sleep）**：同基 staged 双 admission → 仅一个
  install 成功，另一 `StaleBase`；Gate 关闭期 candidate 留 pending 且无 seq；
  重复提交零新事实；crash 后 gate 从 journal+processed 重导出一致
  ——`two_concurrent_candidates_cannot_both_cross` 等。
- **窗口不变量**：每次 commit 后 `head-processed∈{0,1}`（debug_assert +
  显式断言），internal decision 只在 AppendTurn 段内原子扩展。

## E. AppendTurn（实测）

- **五元组原子**：decisions(events)+state pointer+processed+outbox+digest
  单 swap 提交；`MidTurnCommit` 注入后 journal/state/version/outbox/turn
  record 五处全部不变，重试全额提交——`no_partial_commit_on_mid_turn_crash`。
- **幂等与违规**：同 TurnId+同 digest→`IdempotentDuplicate`（返回原 record，
  version 不变）；同 TurnId+异 digest→`TurnDeterminismViolation`
  ——crash_06（commit 后响应丢失）走幂等路径。
- **拒绝链**：stale base（CAS）/stale fence/错误 processed seq/跨 Epoch/
  非法决策段（走私外部 payload 被五决策闭包拒绝）——各 1 测试。
- **受限注入**：`build_verified_proposal` = P4 reducer live compute → 镜像
  replay 登记 → 独立 replay 复核（live/replay projection 相等才放行）；
  接口不提供任意 state/command 写入（§6.2 前置条件保留）。

## F. Outbox（实测）

- 命令只来自 committed AppendTurn（无 insert 通道 + `CommandUnknown`）；
  11 类封闭经 `RUNTIME_COMMANDS` 校验（含第一类
  `ResolveInvocationPreparation` 专项 exercised）。
- `CommandId=derive(Run,Epoch,Slot)`（内部表示；不含 turn/seq/region/
  delivery/clock）；同 id 异 payload→`CommandConflict`（测试构造双命令同槽
  提交被拒）；transport retry 产生新 `DeliveryId`、零工作流重试消耗
  （semantic projection 前后相等断言）。
- **ACK 边界**：`AckKind` 三值；ack 后 journal 长度/semantic state/gate
  全部不变（类型上不存在 ACK→envelope 路径）；handler 三值 ACK +
  duplicate 重投递 + cancel-before-start tombstone（late start→
  `AlreadySatisfied`）——`outbox_tests`。
- `CommandDispatchGeneration` 独立 watermark；stale dispatcher 拒绝
  （`StaleDispatch{3,watermark=5}`）。

## G. Checkpoint / Recovery（实测）

- 创建仅在 committed turn boundary（gate open），fence-gated；
  `BeforeCheckpointPersist` 注入→零可见；`CheckpointTruncated`→closure
  损坏被 `ClosureMismatch` 拒绝。
- 验证拒绝 7 类：UnknownSchemaVersion（99 版→cache-miss 式回退）、
  RunIdentityMismatch、EpochMismatch、PlanMismatch、AnchorMismatch（注入
  journal 改写后 anchor 失配）、ClosureMismatch、UnknownStateSchema。
- **K≤N 选择与回退**：损坏 checkpoint 后 `checkpoint_tail_replay` 自动回退
  早期 checkpoint 或 genesis，结果与 full replay 相等。
- **等价性**：`same Plan + pinned baseline + canonical journal` 在 full
  replay 与 checkpoint+tail 下 typed projection 相等，且等于 committed
  pointer（owner 内存非 truth）——多轮多 checkpoint 场景验证。
- 删除全部 checkpoint 重建一致（checkpoint≠第二 truth）；journal 前缀零删除。

## H. Crash Matrix（14/14 已注入，逐点五字段）

| # | crash_point | durable_before | durable_after | recovery_action | expected_invariant（实测结果） |
|---|---|---|---|---|---|
| 01 | candidate acceptance 前 | pending ingress | 不变（无 seq） | 重启后 re-admit | 无丢失/无幻影 seq ✅ |
| 02 | external append 期间 | head=N | 无半 envelope/无 key binding | re-admit | 无半事实、seq 连续 ✅ |
| 03 | fact committed、turn 未执行 | head=N、pointer N-1 | gate 关、lag=1 | 恢复后 owner 重建 turn | lag==1、无提前决策；重建+提交后等价 ✅ |
| 04 | reducer 已计算、未提交 | staged proposal | 丢弃 | 重算（deterministic） | 重算 digest==原 digest ✅ |
| 05 | AppendTurn 中途 | head=N/v/O | 五元组全部不可见 | 整 turn 重试 | 全有或全无 ✅ |
| 06 | committed、响应未达 | turn 已全额提交 | 同左 | 同 TurnId 重提交 | IdempotentDuplicate、零重复事实 ✅ |
| 07 | command committed、未 delivery | entry Pending | 不变 | 重启后 dispatcher claim | 无重复 CommandId ✅ |
| 08 | delivery accepted、ACK 丢失 | delivery+handler durable accept | entry 未 Delivered | re-ack→Duplicate | ACK 非 Journal 事实、无新工作 ✅ |
| 09 | checkpoint 写入中途 | 无 checkpoint | 无半个 checkpoint | 回退 genesis | 前缀零删除 ✅ |
| 10 | checkpoint corrupt/truncated | closure 损坏 | 被拒绝 | 回退早期/genesis | 恢复不依赖 checkpoint ✅ |
| 11 | replay 未知 Journal variant | 未知 variant 注入 | fail closed | recovery 显式中止 | 绝不静默跳过 ✅（对照：未知 checkpoint 版本=cache miss 回退） |
| 12 | stale fence 在 takeover 后 | gen G→G+1 | stale 写拒绝 | 新 owner 继续 | STALE_OWNER、无 split-brain 第三态 ✅ |
| 13 | 重复/乱序 candidate | 重复→Duplicate@原 seq | 乱序→pending 无 seq | — | 重复零新事实 ✅ |
| 14 | 同 key 异 payload | conflict 拒绝 | journal 不变 | 人工（无自动） | 禁 last-write-wins ✅ |

故障注入基础设施：`Failpoint`×8（BeforeGateAdmit/MidExternalAppend/
MidTurnCommit/AfterTurnCommit/BeforeCommandDelivery/AfterDeliveryBeforeAck/
BeforeCheckpointPersist/CheckpointTruncated）+ `Corruption`×4（模拟外部
存储损坏：unknown variant/journal 截断/closure 损坏/seq 断裂），每次触发
写入 crash_log（显式记录，非静默）。

## I. Conformance / Test Gate

| 命令（白名单参数） | 机器 | 结果 |
|---|---|---|
| `cargo fmt --all -- --check` | fwq | **FMT_EXIT=0** |
| `cargo run --locked --offline -j 1 -p af-spec --bin spec-check -- check` | fwq | **SPEC_EXIT=0**；530 covered + 1 intentionally uncovered = **531 规则**（P2 pin 保持）、0 missing、17 AFIDL 模块、0 交叉引用错误 |
| `cargo clippy --locked --offline -j 1 --all-targets --all-features -- -D warnings` | fwq（1.91.1） | **CLIPPY_EXIT=0**（0 warning；日志 `/tmp/p5-clippy.log`） |
| `RUST_TEST_THREADS=2 cargo test --locked --offline --workspace -j 1` | fwq | **TEST_EXIT=0；107 个测试目标，664 passed / 0 failed / 0 ignored**（P4 基线 98 目标/594 passed → +9 目标 / +70 测试，全部来自 af-durability）；日志 `/tmp/p5-test.log` |
| 同上（本地镜像复跑） | 本地（1.96.1） | **exit 0；107 目标，664 passed / 0 failed / 0 ignored** |
| `cargo test -p af-durability`（crate 内） | 本地 | 70 passed / 0 failed（journal_gate 9、append_turn 11、outbox 9、checkpoint_recovery 9、fencing 6、crash_matrix 15、cross_validation 4、static_surface 7） |

资源保护实际生效：`-j 1`、`RUST_TEST_THREADS=2`、offline、locked 全程；
guardian/cgroup 适配层缺失维持已记录偏差——**正式受监管 gate 记 BLOCKED，
本表为受限环境白名单验证，不得宣称受监管正式 Gate 通过**。

## J. 架构一致性确认

1. **Journal 是唯一 Workflow Semantic Truth**：materialized state pointer
   是 committed AppendTurn 的派生；`verify_recovery_equivalence` 强制
   committed pointer==canonical replay，不等即 fail closed。
2. **Checkpoint 不成为第二 Truth**：派生缓存；全删后重建一致；损坏只降级
   不接管权威；prefix 零删除；禁存字段结构性不存在（static_surface 钉死）。
3. **Command ACK 不是 Journal Fact**：类型不可转为 envelope；行为上 ack 后
   journal/state/gate 不变。
4. **Reducer 与存储事务职责分离**：事务层只做一致性/持久化；语义转换全部
   经 P4 `reducer::step`/`replay::replay_turn`（受限 proposal 通道，非生产
   Reducer，不绕状态边界写私有字段）。
5. **No implicit external Effect retry**：transport retry 仅新 DeliveryId，
   semantic projection 前后相等断言；UNKNOWN Effect 不因恢复自动重试
   （恢复只重放 committed 事实，未授权任何 effect 重执行）。
6. **No stale writer commit**：fence 验证链 + CAS；takeover 后旧 writer
   全写路径拒绝。
7. **P3 发布门未绕过**：无 af-compiler 依赖、无 `publishable()` 调用
   （static_surface 词法断言）。
8. **冻结制品零改动**：registry/staging/golden/P2 draft_blocked 原样；
   14 域 digest registry 零改动（本模型只用 plain SHA-256，不注册新域）。

## K. 风险与阻断

- **Field-level AFIDL 全缺**（§B 表）：Journal Envelope/22 payload/
  SemanticExecutionState/AppendTurn/TurnCommitDigest/Command/Outbox/
  Checkpoint/Fence schema → 全模型 INTERNAL/NON-WIRE；`SCHEMA_FROZEN` 零行。
- **TurnCommitDigest/StateDigest 推导未冻结**：内部受限表示（plain SHA-256
  + 显式 INTERNAL 编码），未注册新公开 Digest Domain；不得据此宣称正式
  Conformance。
- **真实持久化后端 BLOCKED**（§3.3：仓库无已批准存储引擎；引入需人工批准）
  → `DURABLE_VERIFIED` 零行；crash atomicity 为单进程 clone-and-swap 模拟
  口径，跨进程重启恢复**未验证**（测试与报告均显式标注）。
- **Production Reducer 未完成**：AppendTurn 走 §6.2 受限注入接口；生产激活
  前置（可信 Production Reducer、正式 Plan/State schema、有效 Writer
  Authority）全部未满足。
- **Writer Lease/Fence 正式模型 MISSING**：CAS 代际规则已在存储事务模型内
  验证，但不宣称分布式 ownership authority / Multi-region。
- **P3 `PlanCore::publishable()` 三项 blocker 原样**；P2 55 section/56 字段
  缺口与 13 条 runtime golden draft_blocked 原样（TODO-ARTIFACT-003）。
- **guardian/cgroup 适配层缺失**（两机）：正式受监管 gate BLOCKED；本轮为
  白名单参数下的受限环境验证。
- **TODO-RETRIEVE-001..004 维持 BLOCKED**（未补写会话原文）。
- **口径备注**：任务 §13 要求「并发测试使用可控调度/barrier」——本轮以
  staged-transaction + 版本 CAS 的确定性交错实现（无 sleep/时序依赖）；
  任务 §9 的 14 点全部有真实注入，但均为进程内模拟故障，非内核级
  power-loss。

## L. P6 输入（TaskInvocation / Attempt / Worker Started Barrier 备援清单）

**正式 Durable Contract（冻结依据充分，可直接使用）**：
- 11 类命令封闭（`af_spec::RUNTIME_COMMANDS`）、22 事件名封闭
  （`JOURNAL_EVENT_FAMILY`）、5 决策映射（`INTERNAL_DECISIONS`/
  `DECISION_EVENT_MAP`）——P2 冻结。
- Journal 语义规则：per-Run seq、EventKey 三分、Gate 窗口、ACK≠Fact、
  cancel-before-start tombstone 语义（v6 §24.5/§24.6/§24.11 名称层）。
- P4 参考解释器全部语义转换（13 opcode microsteps + replay 验证）。

**内部模型（NON-WIRE，P5 产出，可复用但不得冒充正式 ABI）**：
- `DurabilityStore`（clone-and-swap 事务 + Failpoint/Corruption 注入面）。
- `AcceptanceGate::derive`、`stage_admission`/`install_staged` CAS 通道。
- `TurnBuilder`/`build_verified_proposal`（live/replay 共享决策函数）。
- `SemanticStateProjection`（typed projection + 内部 digest）。
- `SimulatedHandler`（durable-accept FSM + tombstone）——P6 的 Worker
  Started Barrier 测试基座可扩展此层。
- `fencing` 五类 generation + ownership CAS。

**仍然 BLOCKED（P6 前置）**：
- 全部 field-level AFIDL（§B）与 golden corpus（Journal/AppendTurn/
  Checkpoint/Outbox）。
- 真实持久化引擎及其事务抽象（需人工批准新依赖）。
- Production Reducer、正式 Writer Authority（lease service / fence wire）。
- TaskAttempt Worker 协议本体（AttemptEnvelope/Started Barrier 属 P6 目标，
  本轮未实现、未声明）。

---

**阶段结束声明**：P5 交付完成，现在停止。未提交、未 Push、未合并、未重物化
staging；未进入 P6。
