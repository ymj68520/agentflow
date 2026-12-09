# P28 安全威胁模型（P28-T01..T20）与残余风险

> INTERNAL DRAFT。源码：`p28_matrix.rs`。全部证据级别 MODEL_VERIFIED。

## 1. 威胁与缓解（摘要）

| ID | 入口 | 攻击能力 | 缓解 | 残余风险 |
|---|---|---|---|---|
| T01 | permit 构造 | 任意引用字符串 | 字符串工厂删除，handle 强制（PAV-001） | 进程内执行在模型外 |
| T02 | permit 来源 | 复用 TEST_ONLY 许可 | 显式 TestOnlyHandle 标记（PAV-002） | 无生产根可混淆 |
| T03 | permit 字段 | 字面量伪造 | 私有字段 + probe E0616 | 编译期边界 |
| T04 | append_protected | 外来类别 permit | 操作/类别相等（PAV-008） | 类别词汇内部 |
| T05 | append_protected | 外来 stream permit | stream 身份绑定（PAV-010） | stream 身份为草案 |
| T06 | repair ledger | 外来 proof | proof/操作/指纹校验（PAV-011） | proof 内存态 |
| T07 | permit 重放 | 旧修订重投 | 修订号密封（PAV-013） | 撤销传播仅进程内 |
| T08 | model commit | 他 binding 的合法 key | 完整绑定重算（PAV-014/015） | 绑定为模型制品 |
| T09 | verified 材料 | 跨记录重用 | target 固定（PAV-017） | target 内存态 |
| T10 | 通用 commit | 路由受保护材料 | 通用入口拒绝（PAV-023） | 通用类别有意开放 |
| T11 | staging | staged 冒充事实 | 完整验证门（PAV-024） | staged 易失 |
| T12 | witness 签发 | fact 冒充 witness | 七平面独立（PAV-021） | 证据行为模型 |
| T13 | admission | witness 冒充 admission | admission 独立事实（PAV-022） | provider 外部 |
| T14 | recovery | UNKNOWN 降级 | TBV-025/026 + PAV-025 | 易失状态不可重建 |
| T15 | 幂等 | 同 key 异材料 | 指纹冲突 + ledger 索引 | 索引内存态 |
| T16 | durable 评审 | 合同冒充后端 | PARTIAL + PAV-026 | 无 fsync 证据 |
| T17 | 权威根 | 请求生产权威 | 无变体枚举（PAV-027） | 需独立授权设计 |
| T18 | 治理 | 篡改门禁/就绪标记 | 来源检查（PAV-029/030） | 治理为内部流程 |
| T19 | correction | 自供 correction 引用 | 结构化 CorrectionAuthority | correction 内存态 |
| T20 | 进程边界 | 任意进程内代码 | 明确模型边界，无生产声称 | 单进程不可防御，需 OS 隔离 |

## 2. 不可防御项

进程内任意代码执行（T20）、跨进程权威线性化、durable 单用途消费、外部 exactly-once、生产 commit ACK、加密锚点——全部保持 BLOCKED/UNVERIFIED。
