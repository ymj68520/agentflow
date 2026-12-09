# runtime-kernel-local-writer-closure（P35 Gate 27 草案投影）

> INTERNAL DRAFT / EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED /
> NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false
>
> 本目录全部内容为 P35 内部草案，不构成线协议、黄金快照或正式批准；
> 任何生产授权、断电持久性与同 UID 恶意进程防护声称均被禁止。

## 1. 产物清单

| 文件 | 来源命令 | 内容 |
|---|---|---|
| `kernel-lock-admission.draft.json` | `spec-check kernel-local-writer-closure export kernel-lock-admission` | flock 准入/争用词汇与零冲突观察 |
| `writer-ownership.draft.json` | `... export writer-ownership` | `(dev,inode)` 身份与三个校验点 |
| `commit-linearization.draft.json` | `... export commit-linearization` | guardless 零成功、双重校验、DLV-006 |
| `takeover-recovery.draft.json` | `... export takeover-recovery` | 12 TK 场景与受控终止证据级别 |
| `ack-idempotency.draft.json` | `... export ack-idempotency` | ACK UNKNOWN 仅查询、禁止 NOT_APPLIED 推断 |
| `release-probe-integrity.draft.json` | `... export release-probe-integrity` | 独立探针合同（最终 144/144） |
| `sandbox-evidence.draft.json` | `... export sandbox-evidence` | target 沙箱根、所有权清理、零 /tmp 泄漏 |
| `approval-readiness.draft.json` | `... export approval-readiness` | advisory 声明上限与四治理计数=0 |
| `kernel-local-writer-oracle.json` | `python3 -I tools/kernel-local-writer-oracle.py [--no-execute]` | 176 case 独立 Expected 语料 |

## 2. 七字段合同

每个投影都携带：`previous_draft`（首版为 null）、`source_rule`、`actual_test`、
`evidence_type`、`evidence_level`、`residual_blocker`、`approval_status`，
以及 `status_markers`（INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE /
NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false）。

## 3. 字节稳定性

投影由纯函数 producer 生成，无时钟、无随机、无环境读取：重复 export 与磁盘文件
逐字节相等；Gate 27 阶段 3 以该字节比较作为通过条件，漂移即 FAILURE。

## 4. Oracle 语料的独立性

`kernel-local-writer-oracle.json` 的 Expected 仅从 INV-P35-01..06 与诊断合同
派生（176 case：A16 B20 C22 D20 E18 F18 G18 H16 I14 J14；RUNTIME 112、
真实跨进程竞争 27、STRUCTURAL 61、EVIDENCE 3）。生成器不读取 Rust 输出；
Actual 由 `tools/kernel-local-writer-oracle.py` 另行执行 cargo test、
`spec-check export oracle-actual`、24 份 PC 记录与 12 份 TK 记录后比对，
比较报告位于 `docs/implementation/evidence/p35-logs/kernel-local-writer-oracle.json`，
14 类篡改自校验全部失败关闭。

## 5. 非声称（residual blockers）

- 协作式 advisory flock 不防同 UID 恶意进程（KLV-045 开放威胁）；
- 受控 SIGKILL 是进程生命周期证据，不是断电/宿主文件系统崩溃证据（KLV-047）；
- 无生产 durable backend、无生产 authority linearization；
- release readiness 恒为 RELEASE_BLOCKED，治理四计数恒为 0。
