<!-- AF-R39-LIVE-PERSISTENT-GRANT-001-BEGIN -->
# AgentFlow Round39 真实工具往返与精确持久执行授权

授权编号：AF-R39-LIVE-PERSISTENT-GRANT-001
决定：APPROVED
授权时间：2026-12-04（当前开发会话）

## Owner 批准原文

> 我明确批准AF-R39-LIVE-PERSISTENT-GRANT-001

该决定出现在当前对话中，紧随本授权所对应的独立追加额度及精确 R32 持久执行准入要求，批准范围是 `engineering/policies/round39-live-persistent-admission-request.md` 的全部精确范围，不作扩大解释。

## 授权范围

1. 独立追加最多 **4 次**真实 HTTP 请求：2 次用于一次真实
   Model→ToolCall→本地数据 Tool→Observation→真实 Model Final；
   其余最多 2 次仅用于合法 Followup 或持久重开验证。禁止自动重试及为日志、
   打包重复请求。
2. 仅允许既有 `cordapp` / `deepseek-flash` /
   `https://chat.cordapp.org/v1/chat/completions` 与既有
   `LiveHttpsProviderTransport`、Credential Handle。不得改变 Endpoint、模型，
   不得增加第二 Provider 执行器。
3. R32 持久执行闭包仅对上述 grant-pinned live identity 作精确例外；
   不泛化到其他 Provider、MCP、任意网络、任意 Credential 或 Shell。
4. 每次发送前必须同时满足：合法准入、实际 Credential Handle、已持久提交
   Command、Effect 占用及 Dispatch Permit、持久共享预算与剩余真实额度、
   当前 Owner/Fence。任何一项缺失均在发送前拒绝。
5. 仅 pure 本地数据 Tool 与非敏感示例输入；MCP 零调用，无额外 Worker 池、
   无新依赖。
6. 通过实际安装版 Launcher/Studio 创建用户可编辑 Harness，正常
   `/api/shutdown` 后重开原 Session；禁止空 Conversation 冒充恢复。
   已完成业务不得重复执行，Replay 零 Provider/Handler/MCP 调用。
7. 保存脱敏 HTTP 状态、调用身份、Token 统计、预算、持久 Receipt、原始日志和
   Chrome 证据。真实 Key、HostAuthority 秘密及有效 Capability 不入包。
8. 13 Opcode、22 Journal Event、11 Runtime Command、5 Internal Decision、
   14 Hash 域、ABI、AFIDL、Golden、workspace0019 及其余治理约束保持不变。

## 凭据边界

现有 Owner 凭据文件只在既有 Transport 执行边界解析；本授权不包含、复制或
要求输出任何 Key。授权文件内容的哈希绑定沿用既有记录，不作为扩权依据。
<!-- AF-R39-LIVE-PERSISTENT-GRANT-001-END -->
