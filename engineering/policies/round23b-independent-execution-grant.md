# AgentFlow 独立执行宿主正式授权决定

授权编号：AF-R23B-WORKER-GRANT-001

授权对象：AgentFlow Round23-B

决定：APPROVED

本人作为具备相应权限的项目Owner，明确批准 `round23-independent-execution-authorization-request.md` 所申请的有限本地独立执行实验。

本消息是明确授权决定，不是授权申请、设计建议或待审批草案。

## 一、批准范围

批准在当前本地Linux开发环境中使用Rust标准库 `std::thread` 创建、启动和验证全局有界的进程内Worker设施。

允许实施Worker设施、Lease生命周期、有界Completion通道、真实非阻塞执行、阶段期限、取消、资源回收、Conversation并发事务及对应Studio工作台。

仅允许执行现有合法准入的确定性本地Model、Tool和受控测试Transport。

## 二、资源硬上限

- 全局Worker设施：1个。
- Worker总数：最多4个。
- 每Run实际执行Lease：最多1个。
- 全局未结算Job：最多32项。
- 单Job请求：最多64 KiB。
- 单Job结果：最多64 KiB。
- 请求总容量：最多2 MiB。
- 结果总容量：最多2 MiB。

未退出Worker及仍在执行的Lease必须继续占用资源。

禁止通过detach、提前释放Lease或创建额外设施规避上限。

## 三、授权落盘

将本授权决定原样保存至：

`engineering/policies/round23b-independent-execution-grant.md`

记录真实授权来源、授权时间、适用范围及文件SHA256。

不得伪造Owner身份、签名或其他审批证据。

核验现有正式治理是否还存在必须满足的独立前置条件。如果存在，则先满足相应条件；本授权不得用于绕过其他正式门禁。

在全部必要条件满足后，将本轮独立执行授权状态更新为AUTHORIZED，并直接恢复此前Round23-B开发目标。

## 四、局部测试授权

允许执行直接相关的 `round23_nonblocking_acceptance` 小型专用测试目标及新增真实同源Chrome场景。

旧目标必须精确筛选具体受影响用例。

严禁全工作区测试、无筛选整包或库测试、无筛选旧目标、全量Oracle、Probe、spec-check及分批变相全量回归。

禁止辅助Agent及Verifier执行上述全量测试。

无相关源码变化不得重复已通过测试。

## 五、未授权范围

本授权不包含：

真实Provider、真实API凭据、外部网络、MCP、外部Worker进程、任意Shell、动态库加载、unsafe、新外部依赖、sudo、VM、C1/C2、跨UID Socket、MAC、生产Authority、P49-B及正式发布。

冻结Opcode、Journal Event、Runtime Command、Internal Decision、Hash域、正式ABI、AFIDL及历史Golden继续保持。

## 六、执行决定

无需再次提交相同授权申请。

授权落盘及必要门禁核验完成后，直接执行既有Round23-B开发指令，包含Conversation并发事务、精确ToolResult来源及终态资源释放三个前置修复。

完成实际功能及最小必要局部验证后STOP。

REAL_PROVIDER_ADMISSION=NOT_AUTHORIZED

P49-B=NOT_AUTHORIZED

FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY

RELEASE_READINESS=RELEASE_BLOCKED

---

## 落盘记录（非授权正文）

- 授权来源：项目Owner在本开发会话中直接下达的授权决定消息（AF-R23B-WORKER-GRANT-001），答复对象为 `docs/implementation/sustainable-collaboration/round23-independent-execution-authorization-request.md`。
- 授权时间：2026-11-30T18:39+08:00（落盘时刻，本地Linux开发环境）。
- 适用范围：当前本地Linux检出（`/home/ymj68520/projects/agentflow`，HEAD `af141ea`），仅限本授权第一、四节所列内容。
- 文件SHA256：由 `SHA256SUMS.round23b` 与 Round23-B 执行JSON记录（本节为落盘元数据，不改动上方授权正文）。
- 上方第一至六节为Owner授权决定原文，逐字保存，未作任何增删改写。
