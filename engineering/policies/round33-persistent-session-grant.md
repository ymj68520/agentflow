# AgentFlow Round33 持久 AgentSession 与共享 Profile 最小实验授权

## 落盘元数据（非 Owner 授权原文）

- 授权来源：项目 Owner 在当前 ZCode 开发会话直接发送的明确批准消息；不是模型推定或自我批准。
- 授权日期：2026-12-03。
- 适用检出：`/home/ymj68520/projects/agentflow`，HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327`，保留 Round21–33 既有工作树。
- 本文件先记录 Owner 批准，再开展新增持久事实实现；不替代其他正式门禁。
- 正文摘要算法：SHA-256；范围为下方标记内的授权正文，不含末尾换行。
- 正文 SHA-256：`0edada6bb3630b4cb486ddc485c0ebb1faf933fe56b33c226ec331d131e43995`；另见 Round33 执行报告。

## Owner 授权决定与获准范围

<!-- AF-R33-PERSISTENT-SESSION-GRANT-001-BEGIN -->
授权编号：AF-R33-PERSISTENT-SESSION-GRANT-001

决定：APPROVED

Owner 明确批准版本化 AgentSession 持久事实合同和共享 Profile 持久预算账本的最小准入；随后实现并定向验收原 Session 重开、恢复后同原 Session Followup、Skill 与共享预算的剩余场景。

准确范围（以 Owner 答复时的最小准入提案为限）：

1. 版本化实验 AgentSession 投影记录：固定 Agent 定义/版本、Instance、外层 Session/Project、AgentSession 归属、任务顺序及真实 Run 引用、TaskInputSnapshot、Conversation、Memory/Interaction 来源与消费位置、记录 revision/digest；状态从合法 Run 事实复核。不得创建第二份 Run 执行权威或把 Journal 复制成可变 Session 状态。
2. 版本化共享 Profile 持久预算账本：按 Store/Profile 固定身份保存已用、pending、Unknown、reservation/settlement 及完整消费游标；接管前重验，未知消费不得释放，不得通过新 Authority 扩大额度。
3. 仅用于上述合同的定向实现与验收：原 AgentSession 正常关闭/重开、恢复后同一原 Session 的 Followup、Skill 跨进程恢复、共享预算连续性/超限前拒绝，以及一个新增同源真实 Chrome 场景。

仍禁止真实 Provider、MCP、外部网络、新外部依赖、unsafe、新增 Worker 池、常驻后台服务、自动接管、任意 Shell、sudo、真实断电、P49-B、Git commit/push/merge。继续使用同一固定实验 Store、最多 4 个既有 Worker、确定性本地 Model 和纯数据 Tool。旧目标仅精确测试。

FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY。
RELEASE_READINESS=RELEASE_BLOCKED。
<!-- AF-R33-PERSISTENT-SESSION-GRANT-001-END -->
