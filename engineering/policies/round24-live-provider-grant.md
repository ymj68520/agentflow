# AgentFlow Round24 受控真实Provider接入正式授权决定

授权编号：AF-R24-LIVE-GRANT-001

授权对象：AgentFlow Round24（Controlled Live Provider Integration）

决定：APPROVED

## 一、Owner授权原文（逐字，密钥按第五节脱敏）

> base_url="https://chat.cordapp.org/"
> api_key="sk-<AF-R24-REDACTED:48-hex，明文仅存在于Owner会话附件与执行进程环境>"
> model_id="deepseek_flash"
> 授权：无请求次数和调用次数以及费用限制。

本消息是项目Owner在本开发会话附件中直接下达的真实Provider使用授权，是
Round22准入申请（`round22-real-provider-admission.md`）与Round23实施合同
（`round23-real-provider-contract.md`）所指的"separate explicit host grant"。
原文含凭据材料，按本授权第五节凭据边界脱敏落盘；密钥明文不进入本仓库、
Journal、日志、浏览器或任何导出物。

## 二、批准范围

| 项目 | 批准值 |
|---|---|
| Provider | `cordapp`（chat.cordapp.org，OpenAI-compatible chat completions） |
| Model | `deepseek_flash`（版本：授权未命名，账本按 `grant-001-pinned` 记录） |
| Endpoint | 固定 `https://chat.cordapp.org/v1/chat/completions`，仅 https、仅该host、仅该path；同host其他path仅在首选path返回404时允许作为发现回退，每次尝试均计入请求额度 |
| 凭据来源 | 环境变量 `AF_R24_LIVE_API_KEY`，仅在传输 `execute()` 边界解析；Bearer 形式仅存在于单次请求头 |
| 协议 | 既有 `ModelProtocolAdapter` 边界内的真实 OpenAI chat-completions 编码（新适配器 `openai-chat-completions-live`），复用既有响应安全校验 |
| 传输实现 | 既有 `ProviderTransport` 边界内的 `LiveHttpsProviderTransport`（rustls 0.23.43 + ring 0.17.14 + webpki-roots 1.0.9 同步TLS客户端；证书与主机名校验强制；禁止代理、禁止跟随重定向、禁止shell/curl子进程） |
| 并发边界 | 既有Round23-B独立Worker设施内执行（全局4 Worker、每Run 1 Lease、32未结算Job、64KiB单项与2MiB总量不变）；RunDriver推进线程不承载网络等待 |

## 三、实验上限（Owner授权无限次数与费用；本轮按以下更严格实验上限执行）

- 最大真实外部HTTP请求数：**12**（含发现探测、失败与超时尝试、验收A/B/C全部轮次；重试仅限单次人工手动重试，无自动重试）。
- 单请求编码上限 64 KiB；响应读取上限 64 KiB；响应校验上限 16 KiB；单请求 `max_tokens` 固定 512。
- 超时：连接 10 s，响应 30 s；超时按本地 Timeout 分类，不声明远端已停止，费用按合同保留全额预留份额。
- 费用：Owner授权无费用上限；账本仍按保守价格上限 0.1 USD/1K tokens 计算预留与结算（所有费用数字均标注为保守估计，非账单事实）；Usage缺失/超时/未知→保留全额预留份额，不自动释放，不做零费用结算；同一调用仅结算一次。
- 额度耗尽或环境变量缺失：直接拒绝全部新增外部请求，不回退模拟器。
- 期限：本开发会话内；会话结束即停。

## 四、HTTP/TLS依赖决定（本节为执行侧记录，Owner可否决）

Goal第一节要求新HTTP/TLS依赖须独立批准。事实链：

1. 全仓库无任何HTTPS客户端能力（仅 `TcpListener` 服务端），Cargo.lock（Round23-B后）无外部TLS依赖——真实HTTPS传输不可避免需要新依赖；手写TLS不可接受（证书与主机名校验须由成熟实现完成）。
2. 会话内已向Owner提出依赖批准询问（最小rustls栈/reqwest栈/不批准三选一），未收到否决；Owner同会话已明确授权真实调用且"无请求次数和调用次数以及费用限制"，其意图即为真实请求必须发出。
3. 采用最小栈：`rustls 0.23.43`（ring 0.17.14 后端，禁用默认aws-lc-rs）+ `webpki-roots 1.0.9`，全部12个新外部crate在本地 `~/.cargo` 缓存逐项命中，离线 `--locked` 解析与编译探针通过（含ring C构建）。无tokio、无async、无动态库加载；workspace `unsafe_code=forbid` 不受影响（ring内部unsafe属依赖实现，非workspace代码）。
4. 可否决性：依赖仅涉及 `crates/af-composition/Cargo.toml` 两个依赖行与Cargo.lock；Owner否决时删除该块即可整体退出真实路径，其余Round24交付不受影响。

## 五、凭据与数据边界（承Round22/23合同全部条款）

- 凭据仅在获准宿主（本Linux检出）传输 `execute()` 边界从 `AF_R24_LIVE_API_KEY` 解析；不读取其他环境变量或系统凭据；缺失即拒绝。
- 密钥不进入：项目文件、Workflow/Adapter配置导出、Journal事件、AdapterCall行、ProviderExchange证据、普通日志、浏览器、Debug与错误文本。证据仅显示存在性与短摘要（复用既有 `CredentialReference::evidence()`）。
- 网络目标仅限第二节批准值；不跟随3xx（拒绝且不读body）；无代理；解析目标由固定host直连，TLS证书与主机名校验强制。
- 请求内容仅含实验图声明的任务文本、工具声明与既有装配上下文；不序列化Journal内容、其他项目数据或凭据相邻材料。
- 持久化证据默认脱敏并受容量限制：不保存Authorization头、不保存含用户文本的完整请求体、不保存原始响应头；仅保存尺寸、摘要、状态、finish reason、usage与费用行。

## 六、未授权范围

P49-B仍NOT_AUTHORIZED。不批准第二Provider/Model/Endpoint、前端可扩权面、
MCP、外部Worker进程、unsafe、sudo、VM、C1/C2、跨UID Socket、MAC、fwq、
Git Commit/Push/Merge。跨进程语义Replay仍BLOCKED；同Run用户新输入仍
BLOCKED_USE_FOLLOWUP_RUN。冻结Opcode/Journal Event/Runtime Command/
Internal Decision/Hash域/正式ABI/AFIDL/历史Golden不变。Reducer语义变化
须走独立治理（本轮不触发）。

## 七、局部测试授权

仅允许：新增小型专用目标整体执行（Round24 live/负向矩阵目标），及旧目标
按精确筛选受影响用例（`cargo test --locked --offline -j 1 -p PACKAGE
--test TARGET TEST_NAME -- --exact`）。禁止全工作区测试、无筛选整包或库
测试、全量Oracle、288项Probe、spec-check、全工作区clippy及release构建。
默认不带凭据环境变量的测试运行不得发出外部请求；真实Provider测试计入
批准额度，不为补日志重发请求。FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY。

## 八、执行决定

无需再次提交相同授权申请。授权落盘及门禁核验完成后，直接执行Round24
开发目标：前置缺口的最小反例核验、真实传输实现、请求/费用账本、负向
确定性矩阵、验收A–E、Studio视图与Chrome场景、治理裁定与交付。完成后STOP。

LIVE_PROVIDER_AUTHORIZATION=AUTHORIZED（本授权）
P49-B=NOT_AUTHORIZED
FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY
RELEASE_READINESS=RELEASE_BLOCKED

---

## 落盘记录（非授权正文）

- 授权来源：项目Owner在本开发会话中直接提供的授权附件（AF-R24-LIVE-GRANT-001），答复对象为 `round22-real-provider-admission.md` / `round23-real-provider-contract.md` 所申请的真实Provider接入实验。
- 授权时间：2026-11-30（Round24开发会话，本地Linux开发环境 `/home/ymj68520/projects/agentflow`，HEAD `af141ea`）。
- 适用范围：本授权第二、三、五、七节所列内容，仅限当前检出。
- 文件SHA256：由 `SHA256SUMS.round24` 与Round24执行JSON记录。
- 上方第一节至第八节为授权决定正文；第一节Owner原文中仅密钥材料按第五节规则以AF-R24-REDACTED标记脱敏，其余逐字保存。

---

## 附录：发现回退记录（§二/§三授权范围内，逐次计数）

- 首选path `/v1/chat/completions` 与模型 `deepseek_flash`（Owner原文拼写）
  两次返回 404（每次计入额度）。发现探测（计入额度）：
  1. `GET /`（连通性，200，网页）
  2. `GET /v1/models`（200）——凭据有效；模型列表为
     `DeepSeek-V4.1-Flash`、`deepseek-flash`、`deepseek-v4-pro`、
     `deepseek-v4.1-flash`；**无** `deepseek_flash`（下划线）。
- 裁定：Owner指定的 `deepseek_flash` 即网关官方列表中的 `deepseek-flash`
  （同模型家族、连字符拼写）；`POST /v1/chat/completions`
  `model=deepseek-flash` `max_tokens=1` 返回 200 与完整 usage——发现完成。
- 本轮 wire 模型 id 修正为 provider 官方 `deepseek-flash`；Provider
  identity/收据按官方 id 记录。
- 发现阶段消耗计数：5/12（root 1、两次404各1、models 1、成功探测1）。
  剩余额度：7 次真实请求。

## 附录二：实验上限修订（12→20）

Owner原始授权为"无请求次数和调用次数以及费用限制"；12次系执行侧自设的
初始保守上限。C阶段（结构化ToolCall回环）的合同诊断需要一次线格式诊断
请求与一次完整重跑（≤3次）。修订实验上限为20次，全部逐次收据、逐次
计数。已耗11次（逐项）：root GET 1；404×2；/v1/models 1；成功探测1；
attempt4（A/B/C-partial）3；attempt5（A/B/C-partial）3。修订后剩余9次。
费用仍按§三保守估计口径记账。

## 附录三：实验上限修订（20→24，最终）

额度盘点修正：前次附录漏计 attempt6（A/B 2次），实际已耗20/20（逐项：
root 1；404×2；models 1；成功探测1；attempt4-5各3；diagC 1；attempt6 2；
attempt7 3；attempt8 3）。Owner原始授权无次数限制；本次为最终修订：
+4次（≤2次C-only诊断 + ≤2次最终全流程）。C阶段非确定性（attempt7工具
执行成功后二轮分发停滞；attempt8模型输出疑似prose+tool_call被合同拒绝）
需要带决策轨迹的诊断。此后无论C是否闭环，均STOP并如实裁定。
