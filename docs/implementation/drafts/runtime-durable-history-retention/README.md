# runtime-durable-history-retention（P37 Gate 29 草案投影）

> INTERNAL DRAFT / EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED /
> NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false
>
> 本目录全部内容为 P37 内部草案，不构成线协议、黄金快照或正式批准；
> 本地维护与回滚观察不得被提升为生产持久 ACK、生产级抗回滚、密码学真实性、
> 断电持久性或同 UID 恶意进程防护声称（HRV-048/054/055/056）。

## 1. 产物清单

| 文件 | 来源命令 | 内容 |
|---|---|---|
| `file-reference-roots.draft.json` | `spec-check durable-history-retention-closure export file-reference-roots` | 13 类沙箱文件分类与保留根集合 |
| `generation-reclamation.draft.json` | `... export generation-reclamation` | 守卫强制、双次磁盘头确认、HRV-009/010/011 |
| `history-preservation.draft.json` | `... export history-preservation` | GC 后零重复事实、零冲突成功、tombstone 保护 |
| `compaction-contract.draft.json` | `... export compaction-contract` | 物理/逻辑压缩分离，拒绝概率与计数器身份 |
| `capacity-budget.draft.json` | `... export capacity-budget` | 64MiB/4MiB/128/1000 预算与 HRV-025..032 |
| `maintenance-recovery.draft.json` | `... export maintenance-recovery` | 维护四态、20 故障点、幂等收敛 |
| `rollback-evidence.draft.json` | `... export rollback-evidence` | 八类连续性裁定与禁止声称令牌 |
| `approval-readiness.draft.json` | `... export approval-readiness` | RELEASE_BLOCKED 与 HRV-054..056 治理非声称 |
| `durable-history-retention-oracle.json` | `python3 -I tools/durable-history-retention-oracle.py` | 192 case 独立 Expected 语料 |

## 2. 七字段合同

每个投影都携带：`previous_draft`（首版为 null）、`source_rule`、`actual_test`、
`evidence_type`、`evidence_level`、`residual_blocker`、`approval_status`，
以及 `status_markers`（INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE /
NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false）。

## 3. 字节稳定合同

投影仅能通过 `spec-check ... export` 重新生成；Gate 29 phase 3 对八个投影做
逐字节比对，漂移即 FAIL。任何手工编辑都会被门禁拒绝。

## 4. 非声称边界

- 咨询锁 flock 只协调协作进程，不防同 UID 敌对写者（T24，UNVERIFIED）；
- 完整自洽的本地存储替换在无独立信任根时不可检测（HRV-045，诚实披露而非检测能力）；
- 受控 SIGKILL 是进程生命周期证据，不是断电/宿主崩溃证据（DTI-046/HRV-054）；
- 维护面不产生任何生产 ACK、witness、admission 或生产抗回滚声明。
