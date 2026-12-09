# AgentFlow Round32 本地执行接管实验授权

## 落盘元数据（非 Owner 授权原文）

- 授权来源：项目 Owner 于当前 ZCode 开发会话直接发送的用户消息；不是模型推定、伪造或自我批准。
- 授权日期：2026-12-02。
- 适用检出：`/home/ymj68520/projects/agentflow`，HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（workspace0019，Reducer `reference-reducer-closure@4`），既有 Round21–31 保留工作树。
- 摘要算法：SHA-256；摘要范围为下方标记之间从 `# AgentFlow Round32 本地执行接管实验授权` 到最后一个 `RELEASE_READINESS=RELEASE_BLOCKED。` 的 UTF-8 原文，不含末尾换行及标记。
- 原文 SHA-256：`0fb24e9bed5d02ef34f746e389ce094f84f6fca138550ea5a8406394450d6976`（标记内正文，不含末尾换行）；整文件摘要另见 `SHA256SUMS.round32`。

## Owner 授权原文（逐字）

<!-- AF-R32-TAKEOVER-GRANT-001-BEGIN -->
# AgentFlow Round32 本地执行接管实验授权

授权编号：AF-R32-TAKEOVER-GRANT-001

决定：APPROVED

本人作为具备相应权限的项目Owner，在符合既有正式治理合同的前提下，批准Round32实施有限本地跨进程执行接管实验。

批准范围：

1. 复用Round31权威持久提交、可逆编码、Checkpoint及只读语义Replay。
2. 在固定获准实验Store中重建未完成Run，并建立新的、经过验证的执行所有权。
3. 原宿主正常关闭、活动执行资源得到合法处置后，允许新宿主继续推进已准入的确定性本地Model及纯数据Tool。
4. 允许使用既有Worker设施及原授权资源上限，不新增第二执行设施。
5. 允许持久Outbox执行占用、Effect Receipt及接管Fence相关的实验合同实现，但不得修改未获批准的正式语义。
6. 允许确定性故障注入、顺序进程交接、陈旧Writer拒绝及最小必要定向测试。
7. 允许同源Studio展示合法恢复条件，并提供获准的执行接管操作。

已经发送但结果未知的Effect不得自动重试。不能证明旧宿主执行资源已经合法处置时，不得接管。

已终止Run只允许只读恢复，不重新执行。

本授权不包含真实Provider、真实API凭据、MCP调用、外部网络、任意Shell、真实断电、强制进程崩溃、生产Authority、新外部依赖、P49-B或正式发布。

若正式Epoch、Fence、Ownership或Recovery合同要求其他Owner签署或独立批准，必须先满足对应条件，不得绕过。

授权原文保存至engineering/policies/round32-execution-takeover-grant.md，记录真实来源及摘要。

FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY。

RELEASE_READINESS=RELEASE_BLOCKED。
<!-- AF-R32-TAKEOVER-GRANT-001-END -->
