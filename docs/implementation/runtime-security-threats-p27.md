# P27 安全威胁模型（P27-T01..T18）与残余风险

> INTERNAL DRAFT。源码：`p27_matrix.rs`。全部证据级别 MODEL_VERIFIED，无生产/分布式声明。

## 1. 威胁与缓解

| ID | 入口 | 攻击能力 | 缓解 | 残余风险 |
|---|---|---|---|---|
| T01 | snapshot 摄入 | 自造 Active grant + 匹配 binding | 密封 handle 按类型强制（TBV-001/002） | 进程内任意代码执行在模型外 |
| T02 | snapshot 修订 | 自写修订号 | `AuthoritySourceRevision` 密封（TBV-004） | registry 内存非持久 |
| T03 | snapshot 克隆 | 撤销后复用克隆 | 每次 resolve 校验修订（TBV-005） | 跨进程失效需 durable 来源 |
| T04 | 多 test registry | 外来 handle | 来源身份比较（TBV-006） | 无生产 registry 身份 |
| T05 | 生产提升 | 声称生产权威根 | 无变体枚举 `ProductionAuthorityRoot`（TBV-007） | 生产信任根未建 |
| T06 | prepare/commit 窗口 | prepare 后撤销 | 当前修订 + 活对象检查（TBV-008/ECV-008） | 跨进程 TOCTOU 未线性化 |
| T07 | store/来源绑定 | 他店 fence | handle 绑定 store 实例（TBV-010） | 跨进程 store 所有权缺失 |
| T08 | repair 身份 | 同 id 换材料重投递 | ledger 统一指纹（TBV-014） | durable 幂等索引缺失 |
| T09 | proof 复用 | 一 proof 两事务 | proof→事务索引（TBV-015） | 内存索引销毁不可重建 |
| T10 | 扁平 repair 入口 | 借旧入口绕索引 | 扁平入口委托同一 ledger（TBV-016） | R-B 仍需对账 |
| T11 | proof-use registry | 无 append 驱动 record_use | 突变限于交换候选（TBV-017） | registry 仍是模型组件 |
| T12 | 通用 audit append | 无权威写 AUDIT_BACKFILL | 受保护类别需密封 permit（TBV-018） | 类别词汇内部、非 wire |
| T13 | pre-commit 构造 | 喂 raw String 身份 | `VerifiedPreCommitRecord` 门（TBV-019） | legacy String 构造器保留给历史读取 |
| T14 | legacy commitment | 复用截断/unknown key | TBV-020/021 失败关闭 | 历史记录可读但不授权 |
| T15 | commit fact 权威 | 仅凭 audit 声称 admission | 七平面守卫（TBV-024/025/026） | Provider UNKNOWN 外部不可恢复 |
| T16 | crash/restart 声称 | 易失恢复冒充 durable | TBV-027 + PARTIAL 裁定 | 无 fsync 证据；emergency_ro 历史未结 |
| T17 | 发布治理 | 篡改就绪标记/oracle | gate-19 来源/篡改检查（TBV-028） | 治理仍是内部草案流程 |
| T18 | 进程边界 | 任意进程内代码执行 | 明确模型边界，不做生产声称 | 单进程内不可防御，需 OS/进程隔离 |

## 2. 不可防御项（诚实登记）

- 进程内任意代码执行（T18）：密封类型提高门槛但不是信任根；
- 跨进程权威线性化、durable 单用途消费、外部 exactly-once：无存储/网络合同，全部 BLOCKED；
- fwq ext4 `emergency_ro` 历史：当前 rw 不构成 crash/restart 可靠性证据。
