# P4 阶段报告 — Pure Semantic Reducer / Reference Interpreter 与 Opcode Runtime 语义验证

> **文档编号**：AF-PHASE-P4-REFERENCE-INTERPRETER
> **日期**：2026-10-25
> **入口**：`docs/agent-workflow-architecture-SPEC-consolidated-2026-10-25.md`、
> `docs/agent-workflow-architecture-research-v6.md`（§22.4–§22.10、§24.5–§24.12、§24.21–§24.22）
> **范围**：纯语义状态转换 + 独立参考解释器。**未**实现 Production Journal /
> AppendTurn / Outbox / Worker / Lease / Started Permit / Effect Adapter /
> Checkpoint / Scheduler；未进入 P5。**未**产生任何 wire ABI 或冻结 golden。
> **配套矩阵**：`docs/implementation/spec-coverage.md` §8。

## A. 环境与 Git

| 项 | 值 |
|---|---|
| 分支 | `linux/linux-primary-migration`（两机一致） |
| 起止 HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（起始=结束；本轮零提交） |
| 主开发机 | `ssh fwq:~/projects/agent-r5g2-linux-validation/workspace`（cargo 1.91.1） |
| 本地镜像 | `/home/ymj68520/projects/agentflow`（cargo 1.96.1，迭代/预检） |
| P1–P3 成果保留 | 完整保留。P4 起点实核：32 个未提交文件（P1 8 + P2 11 + P3 13），两机逐文件 md5 一致 |
| P4 新增 | `crates/af-reference-interpreter/`（manifest + 7 src + 4 test 文件）+ `Cargo.toml`/`Cargo.lock` 成员注册；两机 md5 一致 |
| 冻结制品 | `spec/registry/**`、`spec/tables/**`（含 P2 sheets 与 rule-areas）、Analysis8 staging、portable golden、ACE1/HashV1 与既有 corpus：**全部未触碰** |
| 资源约束 | 白名单参数直接执行 cargo（`--locked --offline -j 1`、`RUST_TEST_THREADS=2`）；无 sudo；未扩 jobs/thread；未恢复 venv/cache/build；**guardian/cgroup 适配层仍缺失**（见 §G） |

P2 正式 Rule 注册继续 BLOCKED（C-4 未变）。P3 `PlanCore::publishable()` 门未改，
且参考层**不依赖** `af-compiler`（static_surface 断言）。

## B. 规范依据

### B.1 实际使用的冻结规则

| 主题 | 来源 | 用法 |
|---|---|---|
| 三层状态分离、canonical state 清单、显式排除项 | v6 §22.7 / §24.7 | `ReferenceSemanticState` 字段集与类型边界 |
| Reducer 纯函数约束、Live Turn、quiescence、共用 Decision 函数 | v6 §22.8 / §24.6 | `step`、`run_to_quiescence`、`replay` |
| 五类 Internal Decision + `REDUCER_DECISION_*` | v6 §24.6 / §24.21 + `af-spec::opcodes::{INTERNAL_DECISIONS, DECISION_EVENT_MAP}` | `InternalDecisionProposal` 门禁、replay 校验 |
| 11 类 Kernel Runtime Command、ACK≠Fact | v6 §24.10 / §24.11 + `RUNTIME_COMMANDS` | `RuntimeCommandIntent` 门禁；ACK 类型不可表达 |
| 22 类 Journal 事件族 | v6 §22.5（P2 冻结名） | `EventPayload` 封闭枚举 + `JOURNAL_EVENT_FAMILY` 校验 |
| Handler target FSM、cancel tombstone | v6 §24.11 | 参考侧仅以"cancel-before-start ⇒ 语义取消、无命令"表达 |
| Attempt/Invocation/Wait/Timer/Child 相位 | v6 §24.9 | `InvocationPhase`/`AttemptPhase`/`ChildPhase` |
| 13 opcode durable state 关键规则 | v6 §24.8 + P2 sheets 各节 | 逐 opcode transition 与「missing machine fields」标注 |
| StateInvariantChecker 要求 | v6 §22.7 | `invariants::check` 14 项 |
| 11 命令 + 五决策 + 22 事件为**唯一**封闭集 | P2 `af-spec::opcodes` | 消费不重声明（static_surface） |

### B.2 §22.5 与 §24.5 的事件名表面差异（不新增事件族）

两节描述同一 22 槽位族，表面命名有 5 处差异。本仓库以 **P2 已冻结的
`JOURNAL_EVENT_FAMILY`（§22.5 拼写）** 为 canonical wire 名，并在参考侧建立
一对一映射（不叠加、不新增第 23 族）：

| §22.5（仓库 canonical） | §24.5 表面写法 | 说明 |
|---|---|---|
| `RunPauseRequested` / `RunResumeRequested` / `RunCancelRequested` | `PauseRequested` / `ResumeRequested` / `CancelRequested` | 同一事件，仓库名带 `Run` 前缀 |
| `InvocationPreparationOutcome` | `InvocationPreparationResolved` | 同一事件 |
| `ChildStarted` / `ChildTerminal` | `ChildExecutionStarted` / `ChildExecutionTerminal` | 同一事件 |
| `RetryDecision`（事件名） | `ComputationRetryDecision`（概念名） | **决策概念 → 事件名** 的非对称映射，已由 P2 `DECISION_EVENT_MAP` 机器化 |
| （无） | `WaitMatched` / `HandleCaseChosen` / `RunSucceeded` 等 | §24.5 明确声明**不存在**这些事件；参考侧同样不实现 |

### B.3 P2 `missing_machine_fields` 现状（P4 未改动任何一条）

P2 报告写「28 处」，实际扫描 sheets JSON 为 **55 个 section 条目 / 56 个字段
字符串**（部分条目含多个字段）。下表按 **opcode** 汇总（`required_by` 指需要该
字段的语义维度；`blocked_or_resolved` 全部为 **BLOCKED**）：

| Opcode | 主要缺口（required_by） | current_source | P4 implementation_impact | 状态 |
|---|---|---|---|---|
| INVOKE | per-microstep 表（micresteps）；attempt/invocation 状态 AFIDL（state shape）；首个 attempt 的调度前置谓词（entry rule）；TaskAttemptOutcome 值集（failure/timeout）；per-event payload（journal）；lease×retry 交互（recovery） | v6 §24.9/§24.12 文字 | 参考侧以显式 `ReferenceProfile.max_task_attempts` 与 typed outcome 代替；标注 REFERENCE-INTERPRETATION | BLOCKED |
| AWAIT | microstep 表；wait/mailbox AFIDL；correlation 匹配谓词；SignalAccepted payload | v6 §24.21/§24.9 | correlation 用值相等（`Value` 全等）；ArmWait 由 `armed` 派生 | BLOCKED |
| SEQUENCE | microstep 表；cursor/active-child schema；`active child` 谓词；非子流终态事件名；持久化 cursor | v6 §22.4/§24.21 | cursor 以 `next_child` 索引表达；非子流终态由 child latch 推导 | BLOCKED |
| SELECT | microstep 表；chosen-case slot schema；越界错误分类；SelectCaseChosen payload | v6 §22.4 | 越界用显式 `FailClosed("selector_value_outside_declared_case_set")` | BLOCKED |
| PARALLEL | cancel 下发顺序；terminal value-join 表；branch 记录 schema；max_inflight 准入规则；branch 终态事件 | v6 §24.21 | ALL 以「全 terminal 且全 success ⇒ Success，否则首个非成功」；fail-fast 立即 latch | BLOCKED |
| RACE | microstep 表；winner slot/closure schema；RaceWinnerChosen payload | v6 §24.21 | winner 由 canonical 创建+终态顺序决定，latch 后不可改写 | BLOCKED |
| ITERATE | microstep 表；cursor/index/carry schema；FOREACH 快照形态；IterationGuardDecision payload | v6 §24.21 | 快照 = 求值后的 `Value::List`；guard 每轮记录 | BLOCKED |
| RETRY | microstep 表；occurrence 计数/outcome schema；`mandatory recovery closed` 谓词；RetryDecision payload；delay→Timer 规则 | v6 §22.4/§24.12 | recovery-closed 用 `recovery_pending_attempt` + `ManualRecoveryResolution`；正 delay 走 ScheduleTimer（已标注） | BLOCKED |
| TIMEOUT | microstep 表；armed-timer/winner schema；timer-vs-child 启动顺序；TimerFired payload | v6 §22.4/§24.9 | 同 turn 内先 ScheduleTimer 再创建 child；晚到 TimerFired 惰性 | BLOCKED |
| HANDLE | microstep 表；matched-clause schema；静态 disjointness 校验锚点；无专用事件 | v6 §22.4/§24.21 | 按 HandlerOrdinal 顺序匹配；`Cancelled` 无 matcher 变体（类型层排除） | BLOCKED |
| SCOPE | microstep 表；attenuation 记录形态；attenuation 谓词 | v6 §22.4 + SPEC 附录 A §25.6 | 仅结构化 ownership；不生成授权 | BLOCKED |
| COMPENSATION_SCOPE | microstep 表；ledger/lifecycle schema；phase 转移谓词；三事件 payload | v6 §22.10/§24.21 | ledger 由 APPLIED forward effects 构建；逆序关闭；UNKNOWN 阻断 | BLOCKED |
| CALL_SUBFLOW | microstep 表；child 与 parent instance 的机器关联；StartChildExecution→StartRun 准入映射；ChildStarted/Terminal payload | v6 §24.4/§24.21 | child run 标识 = 命令 slot；仅 ChildExecutionStarted 进 started | BLOCKED |

**结论**：P4 没有把任何一项改为 machine_frozen，也没有自造公开机器 ABI。

## C. 代码增量（逐文件）

| 文件 | 内容 | 公共 ABI | Digest/Identity |
|---|---|---|---|
| `crates/af-reference-interpreter/Cargo.toml` | deps: af-core/idl/ir/semantic/spec；dev: serde_json | — | — |
| `src/lib.rs` | crate 契约（独立性、无 wire ABI、不依赖 af-compiler）+ 导出 | 非 wire | — |
| `src/state.rs` | `RunContext`、`OccurrenceStep`/`OccurrencePath`、`ComputationOccurrence`（P1 `RuntimeOccurrence` 分类）、`LifecyclePhase`、`TerminalOutcome`、`InvocationPhase`/`AttemptPhase`/`ChildPhase`、`EffectReceiptState`、`InstanceKind`+13 个 per-opcode 状态、`ReferenceEvent`/`EventPayload`（22 族）、`MailboxSignal`、`EffectLedgerEntry`、`ReferenceSemanticState`、`InternalDecisionProposal`、`RuntimeCommandIntent`/`CommandPayload`（11 命令）、`ReducerError`、`LiveTurnOutcome` | 非 wire，无 serde | 无新 digest 域；Occurrence 为 runtime identity |
| `src/eval.rs` | 封闭 15 变元表达式求值（无宿主闭包、无 clock/env）；`constant_value`、`evaluate_int64` | — | — |
| `src/plan.rs` | `ReferencePlanInput`/`ReferenceProfile`：**先**跑 af-ir `check`，语义版本必须精确 pin；schema 解析走 `TypeSchemaUniverse`（无 latest） | reference/test-only 适配器 | — |
| `src/reducer.rs` | `step`、`run_to_quiescence`（`MAX_MICROSTEPS` 防护）、`one_microstep`、13 opcode transitions、`apply_event`（族/类型/seq/EventKey 校验）、compensation/recovery/child/cancel helpers | — | — |
| `src/invariants.rs` | 14 项 `StateInvariantChecker`（普通函数，每 Turn 运行，非 debug-only） | — | — |
| `src/replay.rs` | `replay_turn`（先独立计算，再与 recorded decision 精确比较）、`verify`（存在性/类型/payload/顺序）、`REDUCER_DECISION_*` | — | — |
| `src/lockgraph.rs` | （无；LockGraph 属 P3） | — | — |
| `tests/reference_semantics.rs` | 21 项：确定性 A 组、入口/管线负例、13 opcode 可执行场景、replay C 组 | — | — |
| `tests/invariant_groups.rs` | 12 项：正例 + 11 项注入负例 | — | — |
| `tests/scenario_registry.rs` | 3 项：65 场景逐条分类（33 executable / 32 blocked）、13 opcode 覆盖、无自证映射 | — | — |
| `tests/static_surface.rs` | 5 项：纯度/单进程、无 wire ABI 与第二 hash、词表消费、无物理对象、发布门未绕 | — | — |
| `Cargo.toml` / `Cargo.lock` | workspace 成员（无新外部依赖版本） | — | — |
| `docs/implementation/spec-coverage.md` | 追加 §8 | — | — |

**既有 crate 源码改动为零**（含 af-ir/af-computation/af-spec/af-compiler/af-portable）。

## D. 语义覆盖（13 Opcode 状态表）

见 `spec-coverage.md` §8.1。总结：**13/13 `REFERENCE_EXECUTABLE`**（均有独立断言
的可执行场景），**0 个 `GOLDEN_FROZEN`**，**0 个 `PRODUCTION_VERIFIED`**。
每个 opcode 的阻断字段见 §B.3。

状态词含义（任务 §8.4）：`STATIC_ONLY`（仅静态检查）、`REFERENCE_PARTIAL`、
`REFERENCE_EXECUTABLE`（本阶段最高可达）、`GOLDEN_FROZEN`、`PRODUCTION_VERIFIED`。

## E. Live / Replay（真实测试证据）

`replay_verifies_recorded_decisions_and_rejects_missing_wrong_and_extra` 用一个
SELECT 文档（selector 常量 2，cases 1/2）验证六个方向：

1. **正确 recorded decision** → `replay_turn` 通过；
2. **缺失**（recorded 为空，计算产生 1 条）→ `REDUCER_DECISION_MISSING`；
3. **错误 payload**（recorded ordinal 1，计算 2）→ `REDUCER_DECISION_DIFFERENT`；
4. **多余**（多记一条 RetryDecision）→ `REDUCER_DECISION_EXTRA`；
5. **非 decision 事件**充当 recorded decision → 拒绝；
6. **稳定性**：同一 canonical history 两次 replay 得到完全相同状态。

关键实现约束：`replay_turn` **先**调用同一 `reducer::step` 独立重算，之后才把
recorded decision 记入 `recorded_decisions` 并比较——历史决策从不作为语义指令
输入计算（v6 §24.6）。

Live 侧证据：`the_same_event_history_produces_the_same_semantic_state` 对同一
事件历史跑两次，逐 Turn 比较 `decisions`/`commands` 与最终 state 全等。

## F. Conformance 状态（分项）

| 层 | 状态 | 证据 |
|---|---|---|
| Static（P2 sheets） | 通过（P2 保持） | fwq `spec-check`：531 规则、0 交叉引用错误 |
| Scenario（P2 corpus 结构） | 通过（P2 保持） | 65 条结构校验 |
| **Reference Executable** | **33/65** | `scenario_registry.rs`（33 条映射到真实测试；32 条逐条给阻断理由） |
| Runtime Golden | **draft_blocked（未变）** | `runtime-golden.json` 13×draft_blocked，本轮无写入 |
| Production Verified | **无** | 未实现生产 Reducer/Journal/Worker |

## G. Test Gate（真实记录）

| Gate（fwq，白名单参数） | 结果 |
|---|---|
| `cargo fmt --all -- --check` | **FMT_EXIT=0** |
| `cargo run --locked --offline -j 1 -p af-spec --bin spec-check -- check` | **SPEC_EXIT=0**；775 active ABI 行、17 AFIDL 模块、0 交叉引用错误 |
| `cargo clippy --locked --offline -j 1 --all-targets --all-features -- -D warnings` | **CLIPPY_EXIT=0**（日志 `/tmp/p4-clippy.log`） |
| `RUST_TEST_THREADS=2 cargo test --locked --offline --workspace -j 1` | **TEST_EXIT=0；98 个测试目标，594 passed / 0 failed / 0 ignored**（P3 基线 92/550 → +6 目标 / +44 测试，均为 af-reference-interpreter）；日志 `/tmp/p4-test.log` |
| 本地 `cargo test -p af-reference-interpreter` | **44 passed / 0 failed**（lib 3 + invariants 12 + semantics 21 + registry 3 + static_surface 5） |

### G.1 资源监护与 Gate 声明（必须分开报告）

| 项 | 状态 |
|---|---|
| Cargo 命令是否通过 | 是（四项 exit 0，见上） |
| guardian/cgroup 资源采样是否运行 | **否**——`tools/run-thesis-gate.py` 所需 `../venvs/linux-primary-v1`、`../cache/cargo-linux-primary-v1`、`../build/linux-primary-v1` 在两机均不存在 |
| 是否可宣称"受监管正式 Gate 通过" | **否**。上表为**受限环境白名单参数验证**，不构成受监管正式 Gate 结论 |
| 实际使用的保护 | `-j 1`、`RUST_TEST_THREADS=2`、`--offline --locked`、单任务串行；未发生超时重跑 |

## H. 架构不变量（证明）

| 不变量 | 证明方式 | 结果 |
|---|---|---|
| 无第 14 个 Opcode | `ComputationBody` 枚举封闭（af-ir）；参考层 `InstanceKind` 恰 13 变体 | 成立 |
| 无第 6 类 Internal Decision | `InternalDecisionProposal::new` 对照 `INTERNAL_DECISIONS[5]`；`SixthDecision` 负例 | 成立 |
| 无第二套 HashV1 | 参考层无 `DigestDomain`/`hash_v1`/`Sha256`（static_surface） | 成立 |
| 无第二个 Runtime Truth | 仅 22 族事件 + 五个决策 + 十一个命令；无 `WaitMatched`/`HandleCaseChosen`/`RunSucceeded` | 成立 |
| Command ACK 不作 Journal Fact | ACK 在 `EventPayload` 中**不可表达**；`CommandPayload` 仅供意图 | 成立 |
| 未绕过发布门 | 不依赖 af-compiler；无 `publishable` 调用 | 成立 |
| 未改冻结 registry/staging/golden | `git status` 显示 spec/ 无改动；staging pin 相关测试全绿 | 成立 |
| 无 wire ABI | 全 crate 无 Serialize/Deserialize/serde_json（dev-dep 仅测试侧解析 corpus） | 成立 |
| 参考逻辑不调用生产 Reducer | 仓库无生产 Reducer；参考层自包含 | 成立 |

## I. 风险与阻断

- **P3 PlanCore DRAFT / publishable blocker**：原样保留。参考解释器不读取也不
  依赖 PlanCore；`publishable()` 仍返回 3 项 blocker。
- **P2 `missing_machine_fields`**：55 section / 56 字段字符串全部 BLOCKED，未改动
  （见 §B.3）。
- **Journal / State AFIDL 缺失**：Journal Envelope 与 SemanticExecutionState 的
  field-level AFIDL 均未物化 ⇒ 参考侧使用内部 typed fixture，**不声明**可处理
  生产 Journal，不输出 wire 格式。
- **TODO-RETRIEVE-001..004**：仍 BLOCKED；未补写任何会话原文（含
  AgentInstance/Session 基数）。
- **guardian/cgroup 缺失**：正式受监管 Gate 记 BLOCKED（§G.1）。
- **独立 Oracle 未冻结的 Case**：P2 `runtime-golden.json` 13 条保持 draft_blocked；
  本轮**未**产生任何参考 trace 作为 golden，也未提升任何 case。
- **参考实现的标注性判断**（不得冒充规范）：`ReferenceProfile.max_task_attempts`、
  FAIL_FAST/ALL 的 outcome 归并、RETRY 正 delay 走 ScheduleTimer、failure 匹配按
  pinned schema 坐标、cancel-before-start 的语义取消 —— 均在代码中以
  `REFERENCE-INTERPRETATION` 注释标注，并在 §B.3 对应到未冻结字段。

## J. P5 输入

**可直接复用：**

- `reducer::step(Plan, Profile, State, Event?) -> LiveTurnOutcome`（纯 step API）。
- `ReferenceSemanticState`（`SemanticExecutionState` 的参考表示，含 occurrences、
  latched outcomes、mailbox、effect ledger、recorded decisions）。
- `InternalDecisionProposal` + `replay::{replay_turn, verify}`（决策校验）。
- `RuntimeCommandIntent` + `CommandPayload`（命令意图，11 类封闭）。
- `ReferenceEvent`/`EventPayload`（22 族 typed fixture；EventKey/seq/type 分离）。
- `invariants::check`（14 项状态不变量）。
- `tests/scenario_registry.rs`（33 条 executable 映射 + 32 条阻断理由）。
- 参考语义下的 13 opcode transition 实现（含 REFERENCE-INTERPRETATION 标注点）。

**P5（AppendTurn / Journal / Checkpoint / Recovery）仍缺的机器字段：**

1. Journal Envelope 与 22 族 per-event payload 的 AFIDL（`journal-event-payload` 域仅有名）。
2. SemanticExecutionState 的字段级 AFIDL 与 StateDigest 组合规则。
3. TurnCommitDigest / AppendTurn 事务记录形态。
4. Runtime Command Envelope 与 Outbox entry 的 AFIDL。
5. CommandDispatchFence / AttemptLease / RunOwnershipLease 的机器定义（Coordination Authority）。
6. Handler target FSM（ABSENT/ACTIVE/CANCEL_TOMBSTONE/TERMINAL）的持久化形态。
7. Effect receipt / reconciliation 的 payload 与 crash-gap 处理规则。
8. Checkpoint 可重建性与 replay-equivalence 的机器判据。
9. `agentflow.resolver-semantics@1` 的包级解析机器定义（P3 遗留）。
10. TODO-RETRIEVE-001..004 会话原文（含 AgentInstance/Session）。

以上在 P4 均**未实现、未声明、未伪造**。

---

**阶段结束声明**：P4 交付完成，现在停止。未提交、未 Push、未合并；未进入 P5。
