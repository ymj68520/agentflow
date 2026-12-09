# AgentFlow Round28 本地 MCP 实验授权决定

## 落盘元数据（非 Owner 授权原文）

- 授权来源：项目 Owner 于当前 ZCode 开发会话直接发送的用户消息；不是模型推定、伪造或自我批准。
- 授权日期：2026-12-02。
- 适用检出：`/home/ymj68520/projects/agentflow`，HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327` 及既有 Round21–27 保留工作树。
- 对应申请：`.round27/mcp-live-authorization-request.md`；本决定仅取代其中“真实 MCP 未获授权”的准入状态，不解除其他正式门禁。
- 摘要算法：SHA-256；摘要范围为下方标记之间从 `# AgentFlow Round28 本地MCP实验授权决定` 到最后一个 `RELEASE_READINESS=RELEASE_BLOCKED。` 的 UTF-8 原文，不含末尾换行及标记。
- 原文 SHA-256：`58cd251ea488959d0a473153daa091a0d93c06e3a5bc5f8c08bdc5013601e5b0`

## Owner 授权原文（逐字）

<!-- AF-R28-MCP-GRANT-001-BEGIN -->
# AgentFlow Round28 本地MCP实验授权决定

授权编号：AF-R28-MCP-GRANT-001

决定：APPROVED

本人作为具备相应权限的项目Owner，在符合现有正式治理合同的前提下，批准Round28实施有限本地MCP接入实验。

允许开发一个项目自有、确定性、仅处理有界输入数据的本地MCP服务器，并通过固定STDIO传输连接。

允许使用Rust标准库进程及管道机制，直接启动经准入固定身份的该服务器二进制文件，不使用Shell。

限制：

- MCP服务器最多1个。
- 服务器进程最多1个。
- 执行工具最多2种，均为只读或纯数据处理。
- 实际tools/call最多16次。
- 同时执行最多1个调用。
- 单消息、请求和结果各不超过64 KiB。
- 单次调用期限不超过5秒。
- 初始化、发现及关闭消息也必须独立限量及记录。
- 禁止任意程序启动、任意命令参数、任意文件访问、凭据读取及外部网络。
- 禁止未经批准的新外部依赖。

既有Worker批准范围仅扩展至本次获准MCP Tool Adapter调用。

实际服务器身份、二进制摘要、参数、工作目录、环境白名单、协议版本、工具名称、Schema及数据范围须在启动前固定并核验。

本授权不包含第三方MCP服务器、远程MCP、HTTP连接、真实Provider额外请求、任意Shell、sudo、VM、P49-B或正式发布。

将真实授权决定保存于engineering/policies/round28-mcp-local-grant.md，记录来源及摘要。不得伪造Owner身份或绕过其他正式前置门禁。

允许新增小型专用定向测试及同源Chrome验收。继续严禁全工作区回归、无筛选旧测试目标及无关测试。

FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY。

RELEASE_READINESS=RELEASE_BLOCKED。
<!-- AF-R28-MCP-GRANT-001-END -->
