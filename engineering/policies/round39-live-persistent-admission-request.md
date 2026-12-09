# AgentFlow Round39 真实工具往返与持久执行最小准入申请

申请编号：AF-R39-LIVE-PERSISTENT-ADMISSION-REQUEST-001
状态：REQUESTED（不是授权文件，不得作为执行依据）

## 当前事实

- Round39 既有持久实验额度 r1–r4 已用完；没有通过换批次、重装或换根目录刷新额度。
- r1 直接 Final；r2 返回 ToolUse 但在工具执行前被结构化校验拒绝；r3/r4 已发送并结算，但最终业务证据缺失。
- R32 持久执行闭包当前拒绝 provider/MCP/network/credential capability，因此真实模型持久 Session 尚未获得执行准入。
- 现有 Owner 文件仅以 SHA256 `88a8205bd57477e6c1211dc4e2e14b31a99a69acb13c10ce3c406f705786aafc` 绑定；本申请不读取或复制其中凭据。

## 请求的最小新增授权

如 Owner 批准，请形成独立授权 `AF-R39-LIVE-PERSISTENT-GRANT-001`，且仅授权以下范围：

1. **新增真实请求额度**：独立追加最多 **4 次** HTTP 请求，其中 2 次用于一次
   真实 Model→ToolCall→本地数据 Tool→Observation→真实 Model Final，
   其余最多 2 次仅用于合法 Followup 或持久重开验证。不得自动重试，
   不得为日志或打包重复请求。
2. **固定 Provider/Model/Endpoint**：复用既有
   `cordapp` / `deepseek-flash` /
   `https://chat.cordapp.org/v1/chat/completions`，不得改 host、path、scheme
   或模型；复用既有 `LiveHttpsProviderTransport`，不得增加第二执行器。
3. **持久执行准入的精确例外**：仅允许上述 grant-pinned live identity 及既有
   credential handle 进入 R32 持久执行闭包。不得泛化为允许其他 Provider、
   MCP、任意网络、任意 Credential 或 Shell。
4. **发送前权威条件**：每次真实 HTTP 发送前仍必须同时满足合法准入、实际
   Credential Handle、已持久提交 Command、Effect 占用与 Dispatch Permit、
   持久共享预算与剩余真实额度、当前 Owner/Fence。任何一项缺失均在发送前拒绝。
5. **工具与数据**：仅允许 pure 本地数据 Tool；输入仅使用非敏感示例文本。
   不授权 MCP、任意网络工具、额外 Worker 池或新依赖。
6. **会话与恢复**：通过实际安装版 Launcher/Studio 创建用户可编辑 Harness，
   正常 `/api/shutdown` 后重开原 Session；禁止以空 Conversation 冒充恢复。
   已完成业务不得重复执行，Replay 必须为零 Provider/Handler/MCP 调用。
7. **费用与证据**：沿用既有保守价格上限估算，不宣称账单事实或生产 SLA。
   保存脱敏 HTTP 状态、精确调用身份、Token 统计、预算、持久 Receipt、
   原始日志与 Chrome 证据；凭据、HostAuthority 秘密和有效 Capability 不入包。
8. **其他治理保持不变**：13 Opcode、22 Journal Event、11 Runtime Command、
   5 Internal Decision、14 Hash 域、ABI、AFIDL、Golden、workspace0019；
   禁止 unsafe、sudo、VM、C1/C2、跨 UID Socket、MAC、fwq 及 Git
   commit/push/merge。

## 请求 Owner 决定

- [ ] APPROVED：按上述精确范围授予 AF-R39-LIVE-PERSISTENT-GRANT-001。
- [ ] NOT_AUTHORIZED：不授予新增真实请求或持久执行准入，保持离线交付与 BLOCKED 裁定。
