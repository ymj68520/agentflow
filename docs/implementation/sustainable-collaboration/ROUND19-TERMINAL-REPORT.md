# Round19 Terminal Report — 自主本地 Effect、Invocation Policy 与可信调用来源

日期: 2026-11-29 · HEAD 基线: af141eaa3b3c45cb7aad2b683792efc5c79cc327 · 分支 linux/linux-primary-migration · reducer reference-reducer-closure@4 · 世代 workspace0019（PENDING_FULL_REGRESSION）

## 一、P0 交付

### 自主 Effect 执行 (AUTONOMOUS_EFFECT_EXECUTION=TESTED)
- `DeferredEffectQueue` 增加 Manual/Test/Automatic 三种显式模式（adapter.rs）。Automatic 默认一次有界 poll 即就绪；Manual/Test 保留 Round18 的显式 Settle 语义，且对 Automatic 队列调用 Settle 直接拒绝（`deferred_wrong_mode`）。
- 队列增加容量（`set_capacity`，超限 `deferred_backpressure`）、关闭（`close` 拒绝新提交并列出遗留 job）、按节点 Pending 计数与确定性延迟（`set_ready_after`）。
- `AgentRuntime::drive_runs_automatic`（agent.rs）：对显式 run 集合做有界 round-robin（≤64 轮 × ≤32 turns，每 pass 恰好一次有界 poll），不阻塞在单次 advance 内、不忙轮询、无后台线程/进程；返回每轮真实 Advance、Pending 视图与共享预算。
- 会话层新操作 `studio.effect.enable {mode,capacity}`、`studio.effect.automatic_advance {run_ids|instance_id}`、`studio.effect.close`；前端 Effect 工作台接通模式选择、有限自主推进、前端停止（明确不等于取消 Transport）与 Transport 关闭。
- 诚实性边界：本地确定性 Transport 不是外部异步 Provider；advance 从不等待结果。

### 可信 Completion 提交 (COMPLETION_AUTHORITY=TESTED)
- 每次派发记录不可变 `CompletionIdentity`（run、occurrence、node、attempt、请求摘要、adapter、implementation digest、profile、policy digest）并派生 run 绑定 `completion_token`（execute.rs）。
- 公开提交必须显式声明来源 `manual_recovery` 或 `deterministic_test`；Automatic 模式拒绝全部公开来源（`wrong_completion_source`），Test 注入仅在 Test 队列被接受并被标记。
- 校验链：token 不匹配（跨 Run 同名 invocation 现在被拒绝 `completion_token_mismatch`）、请求摘要不符、重复提交（`duplicate_inbox`）与冲突改写（`conflicting_completion`）分类拒绝；终态后交付在 repository 层直接报错；原始 payload/digest 不可覆盖。
- Transport 完成与 owner 完成在 delivery log 中分别以 `transport` / `manual_recovery` / `deterministic_test` 标记；未新增 Journal Event 或 Hash 域。

### 现实时间期限 (MONOTONIC_DEADLINE=TESTED)
- 新 `MonotonicClock`（System=Instant / Manual=可注入），RunRepository/RunDriver 携带，`set_clock` 仅允许在无活动派发时替换。
- 每节点四类毫秒期限（queue/dispatch/completion/cancel）+ 逻辑 Turn 窗口（与 Session/Transport 声明取最小值），在派发记录中不可变保存。
- 到期判定在下一个合法调度点进行：真实时间可以在 Run 未推进时流逝，Turn 计数不变；完成与超时以接收时刻线性化——先入收件箱且未过期的完成胜出，过期接收按 `late_completion` 丢弃并走超时路径；迟到结果不能覆盖终态。
- 期限决定记录为 `TimeDecisionRecord`（仅观察证据）；Replay 只消费已提交 `TaskAttemptOutcome/TaskAttemptLost`，从不重读时钟。
- 无法保证副作用终止的 Transport（`declaring_unknown_side_effects`）在超时/取消时保持 Unknown → 既有 RecoveryBlocked 合同，不伪造 Cancelled；显式 `resolve` 之前 `RunCancelRequested` 被 recovery_hold 阻止覆盖该事实。

### 节点级 Invocation Policy (NODE_INVOCATION_POLICY=TESTED)
- 新 `invocation.rs`：`InvocationPolicy` 严格解析（未知字段拒绝）、只允许收紧——attempt 上限、非 pure 禁止 Unknown 重试、byte 限额不得超过实现/Profile、profile 身份必须与 Seal 一致、失败集合不得超出 Profile。
- 进入不可变 Seal：`ExecutionAdmission.invocation_policy_digest`（`verify_sealed` 防篡改）；`AdmissionSnapshot`/RunReport 携带；编辑后旧 Run 保持原绑定（handler 克隆 policy map，document 修改不影响已启动 Run）。
- 循环 Occurrence 共享节点 policy（同一 digest）；模块展开经 `OriginRecord` 把 body 内 policy 克隆到每个实例节点（修复了 `id@version` 匹配缺陷），不同实例互不覆盖；运行时逐派发执行 policy_guard、pending 额度、输出字节上限（node_output_bytes）与失败集合过滤。
- UI：Inspector 增加结构化 Policy 区块（期限/限额/失败/取消/副作用/retry/pending），canvas 导出与 harness/workflow round-trip 保留 `policy` 与 `invocation_policies`，项目重载回填节点字段。

### 共享 Tool 来源授权 (SHARED_TOOL_PROVENANCE=PARTIAL)
- 打开范围：仅当某 tool 的全部消费节点均为"唯一、直接、无投影的 Model→Tool 边"时，静态 `ToolProvenanceIndex` 允许跨 Profile 目录共享（`seal_profiles_with_provenance`）；其余保持 Round17 目录互斥与 `profile_tool_catalog_conflict`。
- 运行时证明：`tool_origin_proof` 从 reducer 不可变值表反查实际 slot 拥有 Occurrence（父链优先、否则与 `resolve_inputs` 相同的"最新成功拥有者"路径），要求 owner 即唯一 plan 边来源、消费文本与绑定值一致、journal 中存在该 owner 的成功 `TaskAttemptOutcome`；证明与消费 attempt 绑定且不可替换。
- 相同 Action 文本来自两个 Model：两条 origin 记录按 occurrence/node/attempt 区分（action_digest 仅一致性核对，非身份）；计费按来源 Model 的 profile 各自结算（不再用 `tool_owner` first-match）。
- 仍拒绝：merge、复制/转换值、投影、多来源消费——无可靠证明即拒绝，不猜名称、不 first-match、不新增血缘字段/协议/reducer 语义。

### Effect 预算与恢复完整性 (EFFECT_RESOURCE_INTEGRITY=TESTED, RECOVERY_CORRECTNESS=TESTED)
- 发现并修复 Round18 跨 Run 缺口：`profile_model_pending` 原为 handler 本地，两个 Run 各自获得"最后额度"。新 `ProfileBudgetLedger`（Arc<Mutex>）在 Runtime 内共享 model_calls/model_pending/tool_executions；锁中毒读取返回饱和值拒绝新派发；直接构造 handler 保留原行为。
- 预算事务修正：超预算派发拒绝不再双重计入 `model_calls`（仅证据行）；首次合法 owner 完成时同步关闭队列 job 并结算预留（manual 恢复保守消耗一次，test 注入仅释放不计执行）；取消 Unknown 保守消耗、Cancelled 释放。
- Unknown/非幂等：`retry_unknown=false`（默认）时 `resolve_unknown_recovery` 返回 false，不盲目重试；Unknown 不因超时/重复恢复刷新预算。
- 容量竞争：capacity=1 时第二个 Pending 请求在实际业务调用前失败且零执行；close 后提交拒绝；全部执行恰好一次（观察计数断言）。

## 二、P1 交付

### Adapter 资产恢复 (ADAPTER_PROJECT_RESTORE=TESTED)
- `studio.project.save_runtime`：后端导出 canonical Provider/ToolDefinition/Profile 文档（内容摘要限定文件名），前端零状态依赖。
- Agent 资产升级：保存实际 bindings、profile pairs、instance_name、capabilities、definition_digest、profile seal、invocation_policy_digest、task/result 端口。
- `studio.project.restore`：在**全新空临时 AgentRuntime**（模拟新进程）按依赖阶段（Provider→Tool→Profile→Agent）重建；逐步校验 implementation pin/digest/version、harness 版本、definition digest、policy seal；对每份 workflow 重新 `inspect_document` 编译准入；全部成功才原子替换会话 runtime；任何失败（如缺失 bindings → `adapter_restore_incomplete`）不留下默认回退（快照断言 registry 仍为空）。
- 依赖解析修复：引用按稳定资产 id 匹配内容限定文件名（profile/provider/tool），不放宽依赖门。
- 明确边界：`runtime_runs_restored=false`，项目重开 ≠ 跨进程 Runtime 恢复；跨进程语义 Replay 仍 BLOCKED。
- 会话级验证（进程内新 Runtime 模型）：restore 后重复 run 的真实 adapter 调用序列（component/adapter/digest/profile/outcome/request_digest）与保存前逐字节一致，terminal 一致；真实"新进程"由 Chrome 场景承担。

### 自主运行工作台 (VISUAL_AUTONOMOUS_EXECUTION=TESTED)
- 面板：模式选择、有限自主推进按钮（每轮等待后端响应；停止仅停前端循环并明确提示）、Transport 关闭、双期限显示（logical_turn 与四个 monotonic ms）、来源标记交付日志、`studio.effect.time_decisions`（标注 replay_reads_clock=false）、`studio.effect.origins`（精确 origin 证明）、checked 人工/测试完成入口（digest+token 必填，Automatic 拒绝）、共享预算视图、显式 Action-未执行语义提示行。
- Node Inspector：完整 policy 字段；canvas 导出/导入 round-trip。
- Save 路径：保存画布/创建 Agent 现在同时 `save_runtime`，Agent 资产写全量恢复字段。

## 三、端到端案例（A–H）落实
- A/B：`automatic_transport_interleaves_distinct_completion_order_without_settle`（不同就绪顺序 beta→alpha，等待者不阻塞他人，零 Settle 到 succeeded）。
- C：`completion_sources_digests_conflicts_cross_run_and_terminal_stay_fail_closed`（来源/摘要/token/跨 Run/重复/冲突/终态全拒绝链）。
- D：`monotonic_deadline_is_independent_of_turns_and_linearizes_completion`（Turn 不变时间流逝；先完成/先超时/迟到三序）。
- E：`node_policy_seal_tightens_limits_and_survives_loop_and_module_expansion`（同图不同节点不同期限/副作用；非法升级拒绝；循环 Occurrence 同 digest；模块实例各自 digest）+ Chrome policy-m1/policy-t1。
- F：`shared_tool_direct_origin_distinguishes_identical_actions_and_budgets`（同文本两 Model 按 occurrence 区分、两 Profile 独立计费）+ `shared_tool_merge_or_unproven_source_remains_blocked`（不可证明保持拒绝）。
- G：`capacity_backpressure_close_and_profile_pending_competition_do_not_double_execute` + `dispatch_timeout_and_cancel_keep_unknown_instead_of_fake_cancelled`（共享额度竞争、取消释放、Unknown 保守、关闭排空、零重复执行）。
- H：Chrome 场景全流程（拖拽建图→节点策略→保存→Manual 等待观察→取消等待任务→Automatic 无 Settle 完成→关闭 Transport→关进程→新进程 restore→重跑成功）。
- 附加：`declared_action_output_is_not_an_executed_tool_business_result`——显式 `action=tool` 输出可绑定成功，但无 Tool observation 时 UI/测试均不宣称工具业务已执行。

## 四、定向验证记录（全部原始日志存于 round19-logs/，机器可读清单见 round19-execution.json）
- `cargo test --locked --offline -j 1 -p af-composition --test round19_autonomous_effect` — 最终源整体运行 9/9 PASS（首次运行 6 失败已存档，不计通过；失败驱动了 completion_token、Unknown 取消、共享账本、模块 policy 继承等修复）。
- `cargo test ... --test round19_session_restore` — 最终源整体运行 3/3 PASS（首次运行 3 失败存档；驱动了 restore 依赖排序、身份依赖解析、空根目录 fixture 修复）。
- clippy（lib+bins+两新目标，-D warnings）exit 0；fmt exit 0；af-bridge 构建 exit 0。
- Chrome `headless-studio-round19-autonomous.mjs` — 31/31 PASS exit 0（45.5s；真实指针/键盘；中间轮次失败存档：m2 组件冲突、select 焦点串扰、陈旧断言，均已修复于场景而非放宽后端）。
- Chrome `headless-studio-round18-workbench.mjs` — 受 UI 行词汇变更影响的最小更新后重跑 19/19 PASS exit 0。
- FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY。

## 五、治理
- 无新增 Opcode/Journal Event/Runtime Command/Internal Decision/Hash 域；reducer reference-reducer-closure@4 未动；冻结 fixture 宇宙未动。
- 无新依赖、无 unsafe（`#![forbid(unsafe_code)]` 保持）、无 Git Commit/Push；workspace0019 保留；PENDING_FULL_REGRESSION 维持；RELEASE_READINESS=RELEASE_BLOCKED；P49-B NOT_AUTHORIZED；跨进程语义 Replay BLOCKED；同 Run 用户新输入 BLOCKED_USE_FOLLOWUP_RUN。
- 诚实性：逻辑 Turn 期限不称现实时间超时；Test 注入不称真实 Transport；本地自主执行不称生产 Provider；共享 Tool 仅在可证明范围内开放。

## 六、最终交付物
- 源码/测试/前端：crates/af-composition/src/{invocation.rs(新), execute.rs, adapter.rs, adapter_profile.rs, agent.rs, session.rs, runrepo.rs, binding.rs, document.rs, lower.rs, user_harness.rs, harness_template.rs, project.rs, lib.rs}、editor/{index.html, app.js, studio.js}、tests/{round19_autonomous_effect.rs(新), round19_session_restore.rs(新)}、editor/headless-studio-round19-autonomous.mjs(新)、editor/headless-studio-round18-workbench.mjs(受影响最小更新)。
- 证据：docs/implementation/sustainable-collaboration/round19-logs/（原始 stdout/stderr/退出码/耗时 meta、round19-execution.json、Chrome 日志）。
- 唯一最终包：agentflow-round19-final-20261129.tar.gz（含全部实际制品，SHA256 见同名 .sha256）。
