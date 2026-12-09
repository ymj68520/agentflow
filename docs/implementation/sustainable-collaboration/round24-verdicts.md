# Round24 — Controlled Live Provider Integration · Verdicts

Date: 2026-11-30 · Baseline: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` ·
generation `workspace0019` (`PENDING_FULL_REGRESSION`, `RELEASE_BLOCKED`) ·
Grant: **AF-R24-LIVE-GRANT-001**
(`engineering/policies/round24-live-provider-grant.md`,
SHA256 `3abf3d7c62ffe68fe39e07da7e0dd6a5cf338a7b1eecedcec1e0e907c54654ca`).

真实Provider授权来源：项目Owner在本开发会话附件中直接下达的授权消息
（`base_url=https://chat.cordapp.org/`、`model_id=deepseek_flash`、
"授权：无请求次数和调用次数以及费用限制。"），按授权文件§一以
AF-R24-REDACTED脱敏逐字落盘。P49-B保持NOT_AUTHORIZED。本轮真实wire
请求总计 **24 次**（授权文件附录一/二/三逐项记录，含发现探测、404、
诊断与全部实验尝试；费用按保守估计口径记账，全部收据见
`.round24/live-experiment-evidence.json` 与 `.round24/logs/`）。

## 裁定

| 裁定项 | 状态 | 依据 |
|---|---|---|
| LIVE_PROVIDER_AUTHORIZATION | **AUTHORIZED** | AF-R24-LIVE-GRANT-001（Owner会话附件逐字落盘；依赖决定§四含不可避免性证明与可否决说明；P49-B不受影响） |
| LIVE_PROVIDER_TRANSPORT | **TESTED** | `provider_live.rs`：`LiveHttpsProviderTransport`（rustls 0.23.43+ring 0.17.14+webpki-roots 1.0.9，精确锁定，全部本地缓存命中，离线`--locked`构建）+ `OpenAiChatCompletionsLiveAdapter`（真实wire形状）；全部在既有 `ProviderTransport`/`ModelProtocolAdapter` 边界内，零per-provider核心分派；真实HTTPS POST 200 + 真实usage多次（logs 13/15/17/18） |
| NETWORK_DESTINATION_BOUNDARY | **TESTED** | Endpoint为grant常量（host/port/path）；3xx在读取body前拒绝（单测）；无代理、无重定向跟随、无shell/curl；DNS直连；固定host在证书与主机名校验之后 |
| CREDENTIAL_ISOLATION | **TESTED** | 凭据仅在transport `execute()`边界从 `AF_R24_LIVE_API_KEY` 解析；缺失→`Unauthorized`且**先于**任何预留/wire（runtime fail-closed测试）；不读取其他环境变量；证据仅presence+短摘要（`CredentialReference::evidence()`复用）；密钥明文不进入仓库/Journal/日志/浏览器/导出 |
| LIVE_REQUEST_BUDGET | **TESTED** | `LiveRequestLedger`：reserve→executed→settled恰好一次；已执行请求上限（单测覆盖超限拒绝）；NotSent不计入已执行；本轮24次wire全部逐项计数于授权附录 |
| LIVE_COST_ACCOUNTING | **TESTED** | Provider usage逐字记录（reported）；usage缺失/超时→保留全额预留份额（unreported_retained）；可证明未发出→零结算；保守价格上限0.1 USD/1K tokens、所有费用为估计值；末次尝试（进程60s上界终止）收据未落盘→标记人工对账项 |
| REAL_MODEL_EXECUTION | **TESTED** | 真实模型输出：A/B阶段多次 `http_200:stop` + 真实Final + 真实usage（333+3=336、327+1=328 tokens等）；模型回显身份校验（`deepseek-flash`） |
| LIVE_STRUCTURED_TOOL_ROUNDTRIP | **PARTIAL** | 真实模型在线产出结构化ToolCall（`http_200:tool_use`×3，JSON参数规范化→内部段格式，空content规范化）；**在线工具已真实执行且观察经provenance绑定**（attempt7: tool行 `deferred_dispatch`,`observation`）；二轮闭环被设施lease异常阻断（见Finding-1）+ Studio路径工具步为Round23-B既有故障（Chrome路径 `adapter_bad_parameters`，见Finding-2）；完整闭环在离线blocked-fixture测试中全程通过（同一设施/完成通道/provenance机械） |
| LIVE_EXECUTION_NONBLOCKING | **TESTED** | Rust：真实live调用在Worker内执行期间，独立本地Run到终态 + 设施视图/队列视图/调用行查询全部响应；Chrome 31/31（`run-b-terminal-while-a-executes`、`a-still-executing-after-b`） |
| LIVE_COMPLETION_INTEGRITY | **TESTED** | 完成走既有lease门控通道；结算恰好一次（执行计数==结算计数断言）；无模拟器回退（fail-closed验证） |
| LIVE_PROVIDER_REPLAY | **TESTED** | `replay_recorded(run-live-a)`：handler_calls=0、projection matches、新增外部请求=0（进程内recorded replay；跨进程语义Replay仍BLOCKED） |
| VISUAL_LIVE_PROVIDER | **TESTED** | Chrome场景31/31（`.round24/round24-live-chrome.log`）：真实Chrome+真实Studio；LIVE面板（grant/endpoint/凭据presence/额度/收据）；真实Executing捕获；Run B并行推进；全程零外部请求；受控阻塞本地Fixture闩锁释放后合法终态；设施恰好一次结算 |
| TOOL_RESULT_PROVENANCE | **TESTED** | Round23双链反例（`two_identical_chains_bind_distinct_completions_and_reject_the_stale_alias`）维持绿；live路径观察经既有 `ObservationProvenance` 机械绑定（attempt7 tool observation行） |
| TARGETED_ACCEPTANCE | **TESTED** | 26 provider_live单元/负向矩阵 + 7目标测试 + worker 33rd-job反例（`unsettled_capacity_refuses_the_thirty_third_job`）全绿；纪律日志 `.round24/logs/01–29`（首命令/原始输出/退出码/耗时/选择原因） |
| FULL_WORKSPACE_REGRESSION | **NOT_RUN_BY_POLICY** | goal §二纪律 |
| RELEASE_READINESS | **RELEASE_BLOCKED** | 不变 |
| P49-B | **NOT_AUTHORIZED** | 不变 |

## 前置缺口核验（goal §三）

1. **ToolResult来源**：Round23修复维持；`observation_proof` 仅在产出链
   真实proven时允许观察进入provider对话（attempt7的live观察绑定即经该
   机械）。不以摘要唯一性代替来源：同一Action+Observation的旧链结果
   不得被新链消费的反例由Round23测试持续覆盖。
2. **第33个未结算Job**：新增直接反例 `worker::tests::unsettled_capacity_refuses_the_thirty_third_job`
   ——第33个在设施边界以 `worker_lease_refused_capacity` 拒绝、拒绝计数
   恰好一次、无close/Unknown/detach规避；已有32个保持占用。
3. **Worker占用**：blocked-fixture测试断言执行中会话持续占用
   （`live_resource_scopes>=1`）；终态/Lease释放/实际退出分离由Round23-B
   语义维持（CleanupPending/结算恰好一次）。
4. **Conversation清理防复活**：Round23 `InFlightGuard`/`release_run`
   释放域隔离维持绿；本轮无相关源码改动，无重复测试。
5. **Cargo.lock差异**：Round23-B状态为"仅内部workspace包条目"；本轮新增
   25个外部包（rustls闭包12个Linux构建相关 + 平台特定条目），**零移除、
   零既有版本变更**（解析对比脚本验证）；全部本地缓存命中。

## Finding-1（新增发现，本轮不修复）

设施lease生命周期疑似竞态：特定时序下（工具轮流程、第三次分发/首次分发
均出现过），模型任务lease被签发后worker未拾取（executing=0），handler在
后续advance中重复issue同键→`worker_lease_refused_duplicate`风暴（60次）、
lease永久unsettled、run无法推进（诊断：
`.round24/live-experiment-intervals.jsonl`，logs 17/18/20）。单轮（Stop）
流程从不触发。属Round23-B设施机械的边缘案例；按goal §三"只执行直接关联
最小反例，不全面重构Runtime"纪律，本轮记录证据不修复，交由独立治理。

## Finding-2（既有行为确认）

Studio路径（Chrome/eCO工具定义+harness序列）的工具步返回
`adapter_bad_parameters`，Round23-B Chrome日志同位置同结果
（`PASS run-a-lawfully-finished {"terminal":"failed"}`）——非Round24回归。
Round24的Chrome场景按同一"合法终态"口径记录，工具轮闭环的权威证明在
Rust层（blocked-fixture + adv1测试，全绿）。

## 纪律声明

- 无全工作区测试/无筛选整包/spec-check/全量Oracle/全工作区clippy/release构建。
- 所有真实请求在授权额度内；无自动重试；凭据仅在执行边界解析；证据默认脱敏。
- 冻结资产（13 Opcode、22 Journal Event、11 Runtime Command、5 Internal
  Decision、14 Hash域、正式ABI、AFIDL、历史Golden）零改动；Reducer
  reference-reducer-closure@4未动。
- 无Git Commit/Push/Merge、无sudo/VM/unsafe/外部Worker进程/MCP。
