# AgentFlow Round31 本地持久执行与只读恢复实验授权

## 落盘元数据（非 Owner 授权原文）

- 授权来源：项目 Owner 于当前 ZCode 开发会话直接发送的用户消息；不是模型推定、伪造或自我批准。
- 授权日期：2026-12-02。
- 适用检出：`/home/ymj68520/projects/agentflow`，HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（workspace0019，Reducer `reference-reducer-closure@4`），既有 Round21–30 保留工作树。
- 摘要算法：SHA-256；摘要范围为下方标记之间从 `# AgentFlow Round31 本地持久执行与只读恢复实验授权` 到最后一个 `RELEASE_READINESS=RELEASE_BLOCKED。` 的 UTF-8 原文，不含末尾换行及标记。
- 原文 SHA-256：`70abf0f2cb87b2a302e3d411d9dbedbf2b6f92e906cb0e28d50a5099c464cb4f`（标记内正文，不含末尾换行）；整文件 SHA-256 `23eb5afa69e5fc1f248ea81d4bae0449c2cc411c59697cb874e9eed8cc1b8a66`，另见 `SHA256SUMS.round31`。

## Owner 授权原文（逐字）

<!-- AF-R31-DURABLE-GRANT-001-BEGIN -->
# AgentFlow Round31 本地持久执行与只读恢复实验授权

授权编号：AF-R31-DURABLE-GRANT-001

决定：APPROVED

本人作为具备相应权限的项目Owner，在符合既有正式治理合同的前提下，批准Round31开展有限本地持久执行与跨进程只读语义恢复实验。

批准范围：

1. 复用P33–P46已准入本地Store，接通现有VerifiedProposal与Turn提交边界。
2. 建立明确版本化、可逆且有界的实验持久记录编码，不修改正式ABI、AFIDL、HashV1、Opcode或Journal Event合同。
3. 在项目固定实验目录内保存确定性本地Adapter运行所需的完整事实及Checkpoint。
4. 在新启动的本地AgentFlow进程中读取已提交历史，使用既有Reference Interpreter与Reducer执行只读语义Replay。
5. 允许同源Studio展示重建结果、完整性及失败状态。
6. 允许相关确定性故障注入及最小必要定向测试。
7. 允许为同一实验Grant建立经既有Store Authority约束的独立持久资源账本，资源测试仅使用离线Fixture。

恢复进程不得执行Model、Tool、Worker任务、MCP或Provider调用，不得读取真实API凭据，不得接管旧Run继续执行业务。

本授权不包含真实断电、强制进程崩溃、生产数据库、生产Authority、外部网络、真实Provider、MCP执行、新外部依赖、P49-B或正式发布。

若既有治理要求其他Owner签署、正式编码批准或额外前置门禁，必须先满足对应条件，不得以本授权绕过。

授权原文落盘至engineering/policies/round31-durable-recovery-grant.md，记录真实来源、适用范围及摘要。

FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY。

CROSS_PROCESS_EXECUTION_RESTORE=BLOCKED。

RELEASE_READINESS=RELEASE_BLOCKED。
<!-- AF-R31-DURABLE-GRANT-001-END -->
