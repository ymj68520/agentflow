# AgentFlow Round34 持久多Agent协作实验授权

## 落盘元数据（非 Owner 授权原文）

- 授权来源：项目 Owner 在当前 ZCode 开发会话中直接提供的正式授权原文（`# AgentFlow Round34 持久多Agent协作实验授权`，编号 `AF-R34-DURABLE-COLLABORATION-GRANT-001`）；不是模型推定或自我批准。
- 授权日期：2026-12-03。
- 适用检出：`/home/ymj68520/projects/agentflow`，HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327`，保留 Round21–33 既有工作树（`SHA256SUMS.round33` 335/335 修改前核验一致）。
- 本文件先记录 Owner 批准，再开展新增持久协调事实及执行恢复实现；不替代其他正式门禁。
- 正文摘要算法：SHA-256；范围为下方标记内的授权正文，不含末尾换行。
- 正文 SHA-256：`1d735d473e634539e9be3193975f4640223ca9006eaf1b0e62d7150630742cfb`；另见 `.round34/authorization-audit.json` 与 `.round34/round34-execution.json`。

## Owner 授权决定与获准范围

<!-- AF-R34-DURABLE-COLLABORATION-GRANT-001-BEGIN -->
授权编号：AF-R34-DURABLE-COLLABORATION-GRANT-001

决定：APPROVED

本人作为具备相应权限的项目Owner，在符合现有正式治理合同的前提下，批准Round34实施有限本地持久多Agent协作及恢复实验。

批准范围：

1. 为既有OrchestrationInstance、CollaborationSupervisor、Delegation及共享预算建立版本化实验持久协调事实。
2. 使用既有Store Authority保存协作进度、父子Run关系、控制位置、Reservation、Settlement及合法接管证据。
3. 完善共享Profile预算的持久执行前置占用，以及共享Memory、Proposal和Interaction的版本及消费连续性。
4. 在原宿主正常退出且执行资源合法处置后，允许新宿主通过已有Run接管机制恢复同一个协作实例及未完成子Run。
5. 允许确定性故障注入、有限顺序进程交接及最小必要局部测试。
6. 允许同源Studio提供协作任务创建、观察、安全关闭、恢复及继续执行功能。

资源限制：

- 继续使用既有唯一Worker设施，最多4个Worker。
- 单实验协作实例最多4个Agent、8个子Run。
- 不新增后台宿主、自动接管服务或线程池。
- 仅使用确定性本地Model及无外部副作用的Tool。

不得创建第二套Run执行权威，不得修改未批准的正式Reducer、Opcode、Journal Event、Hash域或ABI合同。

已经完成的任务不得重复执行。Unknown Effect不得自动重试。不能证明完整协调事实及所有权时必须拒绝恢复。

本授权不包含真实Provider、MCP、外部网络、任意Shell、真实断电、生产Authority、新依赖、unsafe、P49-B或正式发布。

实际授权原文保存至engineering/policies/round34-durable-collaboration-grant.md，记录真实来源和正文SHA256。其他必要正式门禁仍须满足。

FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY。

RELEASE_READINESS=RELEASE_BLOCKED。
<!-- AF-R34-DURABLE-COLLABORATION-GRANT-001-END -->
