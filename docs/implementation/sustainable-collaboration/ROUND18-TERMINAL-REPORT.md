# Round18 Terminal Report — 异步 Effect 边界、Adapter 生命周期与图编辑一致性

日期: 2026-11-29 · HEAD 基线: af141eaa3b3c45cb7aad2b683792efc5c79cc327 · 分支 linux/linux-primary-migration

## 一、P0 交付

### 异步 Effect 执行边界 (ASYNC_EFFECT_EXECUTION=TESTED, 进程内确定性 Transport)
- 合同审计结论: 冻结规范已含合法跨 Turn 完成事实路径, 无需新增 Opcode/Journal Event/Runtime Command:
  - reducer 接受 Started/CancelRequested 尝试的 `TaskAttemptOutcome` (af-reference-interpreter/src/reducer.rs:2095)。
  - `TaskAttemptLost` (仅 Started) → RecoveryBlocked → `ManualRecoveryResolution` 显式关闭 → reducer 重试决策 (Unknown 路径)。
  - `CancelTaskAttempt` outbox 命令 → cooperative Cancelled outcome (v6 §22.4)。
  - Journal gate EventKey 去重 + reducer 阶段检查天然拒绝重复/迟到事实。
- 实现 (af-composition/src/execute.rs):
  - `InvocationHandler` 增加默认方法 `submit`/`poll`/`cancel_pending` (默认=同步语义, 全部既有实现零改动)。
  - `DeferredOutcome::{Ready,Pending{deadline_turns}}`、`PollOutcome`、`CancelDisposition{Cancelled,Unknown,NotPending}`。
  - RunDriver: pending 派发记录 (派发轮次+输入快照+期限), owner 完成收件箱 (交付时按 invocation_id 校验), `invocation_closure` 关闭分类, `DeliveryRecord` 证据。
  - `RunDriver::deliver_completion` / `resolve_unknown_recovery` / `pending_effects` / `delivery_log`; RunRepository 与 AgentRuntime 全链路暴露 (`deliver_effect`, `pending_effects`, `effect_delivery_log`, `resolve_effect_recovery`, 会话归属校验)。
- 实现 (af-composition/src/adapter.rs):
  - `DeferredEffectQueue` (运行作用域 job 记账; 显式 settle/auto-settle 确定性延迟模型; `declaring_unknown_side_effects` 建模不可保证终止的 Transport)。
  - `AdapterHandler::submit/poll/cancel_pending` 覆写: 派发守卫 (重复/冲突) 复用 `admit_guards`; profile 模型额度预留账 (`profile_model_pending`): 派发时预留、执行时恰好一次消耗、取消释放、Unknown 保守消耗。
- Box<dyn InvocationHandler>/RefHandler 转发全部钩子 (修复 boxed 延迟 handler 退化为同步的转发缺口)。
- 诚实性: advance 从不阻塞等待结果; pending 每 pass 至多一次有界 poll; 未宣称真实异步外部 Provider/并行执行。

### 真实等待与多任务推进 (NONBLOCKING_SCHEDULING=TESTED)
- `case_f`: CooperativeScheduler 交错两个 run — beta settle 完成期间 alpha 保持 pending; alpha 的唤醒只触达其自身 Run/Occurrence/Attempt。
- pending 状态来自 RunDriver 派发记录 (`pending_effects`), 非忙轮询: 无事实时 advance 恰好一个无进展 Turn 后停止。

### 超时、取消与迟到结果 (TIMEOUT_CANCELLATION=TESTED, LATE_RESULT_INTEGRITY=TESTED)
- 真实超时: 派发时声明的 in-flight 窗口按 committed turns 判定 (`turns_committed >= deadline_turn`), 非预设 Fault。
- Transport 自报处置: 保证非交付 → cooperative Cancelled outcome; 不保证 → `TaskAttemptLost` → RecoveryBlocked → 显式 owner 解析 → reducer 重试预算 (case_e)。
- CancelRequested 尝试按冻结合同只经 cooperative outcome 关闭 (TaskAttemptLost 仅限 Started); 取消 Unknown 的额度保守消耗不释放 (case_j)。
- 迟到结果: running 中 `late_after_close` / `already_completed` 拒绝; 终态后交付整体拒绝 (case_c/d/i)。

### 共享 Tool 来源绑定 (SHARED_TOOL_AUTHORIZATION=BLOCKED)
- 审计结论: 数据流 slot 值不携带来源身份; 同内容 action envelope 跨模型 occurrence 撞 digest; 唯一可靠来源 = 节点绑定 + `tool_owner` 目录互斥 (Round17 已实现并被 round17_extension case B 固化)。
- 按目标条款保留目录互斥并明确 BLOCKED: 不以猜测/first-match 宽松分派换取功能。模型级 catalog 互斥与同 profile 多节点共享额度均已有真实测试覆盖。
- 精确缺口: 若需跨 profile 共享同一 tool 名, 需要数据流值携带可验证的来源 Seal (端口值格式变更触及 envelope/golden 面), 或 reducer 端口增加来源血缘 — 两者均超出本轮授权边界。

### 调用及预算事务 (EFFECT_BUDGET_ACCOUNTING=TESTED)
- case_h: 预留阻断超额准入 → 拒绝消耗一次 → 执行恰好一次消耗 → 取消释放 → 释放后重新准入; 重复结果/结果拒绝由既有守卫与 journal gate 覆盖 (case_c)。
- 准入预算仍为权威 (preparation gate 未动); Pending 效果保留必要额度, 失败/超时/取消不刷新已消耗预算。

## 二、P1 交付

### 图编辑一致性回归修复 (GRAPH_EDIT_INTEGRITY=TESTED)
- 根因 (editor/app.js): `underControl()` 把 `controlChildren(root)` 返回的**活数组**直接用作 DFS 栈 — `stack.pop()/push()` 原地改写 sequence.children。首次 loop.item→model.in 数据连线触发 checkEdge→underControl 即清空控制子节点。
- 修复: 栈改为拷贝 `[...controlChildren(root)]` (一行, 带注释)。
- 验证 (Chrome 真实指针/键盘, 全部 exit 0):
  - 最小反例 headless-studio-round18-children.mjs: 连线后 children 保留。
  - 原失败场景 palette-profile: children-after-edges、created-agent (bad_sequence 消除)、joined-collab、compiled、reopened 全部恢复 PASS; 保存文件 sequence.children 完整。
  - undo/redo/graph-tx 场景 (含 children+layout 恢复) 全部 PASS。
- 剩余 run 失败根因定位 (非图编辑): profile echo-route 的 tool_call_limit=2 被每轮循环中两个 tool 角色节点 (结构化语义在 context-4 join 与 tool-5 search 适配器各执行一次 search action) 消耗, 且图无观察反馈边使模型永不 finalize, 第二次迭代被诚实拒绝 (AdapterCapability)。trace 证据: iter.0 全部成功, iter.1 model-3 failed=AdapterCapability, model_used=2/tool_used=3。此为场景语义 × Round17 profile 决策路径的交互, 属预算合同正确执行; 修复需场景图增加观察反馈边或放宽 profile 限额 (两者均为测试场景语义变更, 留待 Round19 决策)。

### Adapter 资产装配与真实调用工作台 (见增补轮：装配 PARTIAL、工作台 TESTED)
- 已有: ProviderRegistry、ToolDefinition、Profile、Project save/reopen (reopen-file-still-the-dragged-graph PASS)。
- 本段为第一轮的中间状态记录；增补轮已实施 per-node implementation/组件新建、无全局依赖的 create-agent 绑定与 Effect 工作台 UI，见下文"五、增补轮"与 round18-execution.json（每节点超时/失败/副作用三项仍为部分覆盖，如实标注）。

## 三、定向验证记录 (全部首次执行即存档, deliverables/round18-logs/)
- `cargo test --locked --offline -j 1 -p af-composition --test round18_deferred_effect` — 新目标整体运行, 10/10 PASS (case A-J)。
- `cargo test ... --test round17_extension` — 直接相关回归 (AdapterHandler 守卫/去重/profile), 11/11 PASS。
- `cargo test ... --test react_loop <两个筛选用例>` — 同步路径+预算守卫回归, 2/2 PASS。
- clippy: `-p af-composition --lib --bins --test round18_deferred_effect --no-deps -D warnings` exit 0 (修复全部新增 lint, 含 RunDriver 取消标志合并为 CancelState; af-reference-interpreter 的 3 个预存 lint 未触碰)。
- fmt: af-composition clean。
- 浏览器场景: undo/redo/graph-tx/children-repro exit 0; palette-profile after-fix 全记录 (含剩余 run 失败的完整 trace)。
- FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY。

## 四、治理
- 无新增 Opcode/Journal Event/Runtime Command/Internal Decision/Hash 域; reducer reference-reducer-closure@4 未动; 冻结 fixture 宇宙未动。
- 无新依赖、无 unsafe、无 Git Commit/Push; workspace0019 保留; PENDING_FULL_REGRESSION 维持; RELEASE_READINESS=RELEASE_BLOCKED; P49-B NOT_AUTHORIZED。

## 五、增补轮（P1-八 / P1-十 / P0-四 闭环）

### P1-八 Adapter 资产完整装配 (ADAPTER_ASSET_RESTORE=PARTIAL)
- user_harness.rs: `ImplementationBinding` — 每个节点可声明 `implementation`（注册适配器身份）；同组件冲突声明被拒绝（`component_implementation_conflict`），同实现共享合法。
- 编辑器: Inspector 增加"实现身份"字段（agent/model/tool/context/prompt）+ 组件字段可编辑并支持新建（新组件取 makeNode 同款确定性模拟默认）。
- create-agent 绑定优先级: 每节点 implementation > profile 密封组件（全局生态默认）> 其余 agent 组件默认；**tool 组件不再固定绑定 search** — 未声明实现的 tool 组件回归 Harness 模拟器行为（修复了结构组件 window-context 等被错误绑定 search 适配器导致的语义破坏）。两 Model + 共享 Tool 各自独立实现已由 round18_effect_session 与浏览器场景证明。

### P1-十 真实调用工作台 (VISUAL_EFFECT_CONTROL=TESTED)
- 执行 JSON：`docs/implementation/sustainable-collaboration/round18-logs/round18-execution.json`（17 条定向命令、退出码、耗时与裁定；对齐 round17-execution.json 结构）。
- session 层新操作: `studio.effect.enable/pending/pending_for_instance/deliver/settle/settle_all/delivery_log/resolve_recovery` — 全部读后端派发记录与日志；run.status/run.terminal/run.errors/run.budget 补齐协作子 run 双 store 读取。
- AgentRuntime: 会话内 `enable_deferred_effects` + 跨 session 按 run 定位的 pending/deliver/delivery_log/resolve。
- Studio 新增 Effect 工作台面板: 启用延迟效果、推进一次（有限串行）、Pending 查询（含派发轮次与期限）、按 invocation 交付/结算、全部结算、恢复关闭、取消；视图展示当前 Model/Tool 身份、调用事实、预算、交付分类。
- 新浏览器场景 headless-studio-round18-workbench.mjs 19/19: 真实拖拽两 Model + 共享 Tool、每节点实现配置（含新建组件）、启用后单步推进观察到真实等待（deadline 派发记录）、UI 交付/结算驱动到 succeeded、终态后迟到交付被拒。
- Supervisor/Instance 集成: `CollaborationSupervisor::pending_effects` 与 instance observe 的 pending_effects 视图（来自 run 派发记录）。

### P0-四 调度状态区分 (NONBLOCKING_SCHEDULING=TESTED)
- CooperativeScheduler 新增 `WaitingForEffect`：pending 的 run 每 pass 恰好一次有界推进（拾取完成），状态来自运行自身派发记录；case_f 断言该状态。Supervisor pending 视图由 case_b（round18_effect_session）验证：A 等待期间 B 完成且唤醒只触达 B。

### Case H 闭环 + 场景维护
- palette-profile 23/23（含运行成功）；round17-ecosystem 19/19；round16-context-memory 27/27；case-h 22/22（trace 断言由已过时的模拟器语义 "canvas:tides" 更新为 adapter 实际输出的 action envelope——运行本身成功）；round18-workbench 19/19。
- palette-profile 的 uninvoked 断言收窄到被调用节点段（carry 血缘合法命名循环来源，非伪造调用）。

#### P1-八 每节点"超时/失败/副作用分类"覆盖实况（如实标注）
- **调用期限**：会话级 — `studio.effect.enable { deadline_turns }` 为该会话后续 run 统一声明 in-flight 窗口，非节点级字段。
- **副作用分类**：Transport 级 — `DeferredEffectQueue::declaring_unknown_side_effects` 声明该 Transport 取消时是否保证非交付，非节点级字段。
- **失败分类（failure pin）**：组件级 — 沿用组件的 failure pin 配置（Inspector 的组件级 Adapter 绑定区块），未做成节点级字段。
- 其余每节点子项（实现身份及 Pin、Provider/Model 版本经实现身份绑定、Profile 及参数、Tool Definition/Schema、工具目录权限、调用预算经 profile/文档预算）已为节点级或经既有的组件/Profile 链路生效。
- 剩余工作：把上述三项做成节点级字段（涉及节点配置 schema 扩展与派发时逐节点读取），记为 future work。

### 增补轮定向验证记录
- `cargo test --locked --offline -j 1 -p af-composition --test round18_effect_session` — 新目标整体运行 4/4（session 层 A-D）。
- 全部定向命令、退出码与耗时的机器可读清单见 `round18-logs/round18-execution.json`。
- round18_deferred_effect 10/10、round17_extension 11/11 重确认（受 agent.rs/session.rs 改动影响）。
- clippy lib+bins+两 round18 目标 --no-deps -D warnings exit 0；fmt clean。
