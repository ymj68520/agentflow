# runtime-reader-reclamation-coordination（P38 Gate 30 草案投影）

> INTERNAL DRAFT / EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED /
> NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false
>
> 本目录全部内容为 P38 内部草案，不构成线协议、黄金快照或正式批准；
> 本地共享/独占 flock 观察不得被提升为同 UID 敌对隔离、生产读线性化、
> 分布式租约、断电持久性或生产权威声称（RQV-053/054/055/056）。

## 1. 产物清单

| 文件 | 来源命令 | 内容 |
|---|---|---|
| `reader-entry-surfaces.draft.json` | `spec-check reader-reclamation-coordination-closure export reader-entry-surfaces` | Release 可达读取面与无守卫拒绝 RQV-008 |
| `reader-lock-identity.draft.json` | `... export reader-lock-identity` | 共享/独占锁与 `(dev,inode)` 统一身份 |
| `read-session-lifetime.draft.json` | `... export read-session-lifetime` | 九相位顺序、释放即惰性、不可变视图 |
| `maintenance-quiescence.draft.json` | `... export maintenance-quiescence` | 六谓词静止证据与非阻塞延迟分类 |
| `reader-writer-exclusion.draft.json` | `... export reader-writer-exclusion` | 跨进程 flock 互斥与受控终止 |
| `capacity-and-recovery.draft.json` | `... export capacity-and-recovery` | 硬预算、RQV-046 禁止路径与重放保持 |
| `fault-and-threat-evidence.draft.json` | `... export fault-and-threat-evidence` | F56/T32 矩阵与 RRV→RQV 前缀替换说明 |
| `approval-readiness.draft.json` | `... export approval-readiness` | RELEASE_BLOCKED 与 RQV-053..056 治理非声称 |
| `reader-reclamation-oracle.json` | `python3 -I tools/reader-reclamation-coordination-oracle.py` | 200 case 独立 Expected 语料 |

## 2. 七字段合同

每个投影携带 `previous_draft / source_rule / actual_test / evidence_type /
evidence_level / residual_blocker / approval_status` 七字段与内部草案标记，
只能通过 `spec-check ... export` 重新生成，并由门 30 第三阶段逐字节比对。
