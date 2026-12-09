# runtime-durable-transaction-identity（P36 Gate 28 草案投影）

> INTERNAL DRAFT / EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED /
> NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false
>
> 本目录全部内容为 P36 内部草案，不构成线协议、黄金快照或正式批准；
> 本地重放安全不得被提升为外部 exactly-once、生产持久 ACK、断电持久性或
> 同 UID 恶意进程防护声称（DTI-044..048）。

## 1. 产物清单

| 文件 | 来源命令 | 内容 |
|---|---|---|
| `transaction-identity.draft.json` | `spec-check durable-transaction-identity-closure export transaction-identity` | 四层身份：物理 generation / 逻辑事务 / 受保护事实 / 回执 |
| `replay-classification.draft.json` | `... export replay-classification` | Absent / Replay / Conflict 三决策与零重复事实 |
| `disk-head-cas.draft.json` | `... export disk-head-cas` | 锁内磁盘指针双读、DTI-017/018/021 词表 |
| `writer-takeover.draft.json` | `... export writer-takeover` | 接管不重置 generation/epoch/历史，SIGKILL 非断电证据 |
| `ack-unknown-recovery.draft.json` | `... export ack-unknown-recovery` | 禁止 NOT_APPLIED/POINTER/LOCK 三类推断，HISTORY_UNKNOWN |
| `protected-fact-consistency.draft.json` | `... export protected-fact-consistency` | 索引与 payload 交叉校验，DTI-013/014/033 |
| `fault-and-corruption.draft.json` | `... export fault-and-corruption` | F52/T30 矩阵与证据级别 |
| `approval-readiness.draft.json` | `... export approval-readiness` | RELEASE_BLOCKED 与 DTI-044..048 治理非声称 |
| `durable-transaction-identity-oracle.json` | `python3 -I tools/durable-transaction-identity-oracle.py` | 184 case 独立 Expected 语料 |

## 2. 七字段合同

每个投影都携带：`previous_draft`（首版为 null）、`source_rule`、`actual_test`、
`evidence_type`、`evidence_level`、`residual_blocker`、`approval_status`，
以及 `status_markers`（INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE /
NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false）。

## 3. 字节稳定性

投影由纯函数 producer 生成，无时钟、无随机、无环境读取：重复 export 与磁盘文件
逐字节相等；Gate 28 阶段 3 以该字节比较作为通过条件，漂移即 FAILURE。

## 4. Oracle 语料的独立性

`durable-transaction-identity-oracle.json` 的 Expected 仅从 INV-P36-01..07 与
AF-PHASE-P36-EXECUTION@1 派生（184 case：A16 B20 C20 D20 E20 F24 G16 H16 I16 J16；
RUNTIME 132、真实独立进程 46、EVIDENCE 6）。生成器不读取 Rust 判定；Actual 由
`tools/durable-transaction-identity-oracle.py` 另行执行 `cargo test`、
`spec-check ... export oracle-actual`、32+ 个 `p36-tx-child` 独立进程场景与
156 探针独立报告收集；15 个 tamper 负例必须全部 FAIL-CLOSED。

## 5. V0/V1 边界

V1 快照使用独立 magic `AFP36LS1`，V0（`AFP33LS0`）字节与编解码器保持原样、
只读恢复。V1 存储在遇到 V0 头时返回 `LegacyV0WithoutIndex`，拒绝隐式迁移与
空索引伪造（DTI-039..043）。
