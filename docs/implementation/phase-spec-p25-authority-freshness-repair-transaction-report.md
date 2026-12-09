# P25 阶段报告：Commit-time Authority Freshness / Transactional Repair / Commitment Producer Closure / Durable Prototype Admission

> **文档编号**：AF-PHASE-P25-REPORT@1
> **日期**：2026-11-07
> **范围**：P25 任务 §0–§24 全量；内部未发布 crate 的安全收紧与内存事务加固
> **定位**：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> **基础阶段**：P24 Authority Enforcement Integration（报告 AF-PHASE-P24-REPORT@1）
> **停止纪律**：零 commit/push/merge；RATIFIED=0；RELEASE_BLOCKED

---

## A. 环境与 Git

| 项 | 值 |
|---|---|
| Branch / HEAD | linux/linux-primary-migration / `af141eaa…cc327`（零提交） |
| 本地工具链 | rustc 1.96.1（offline，项目 CARGO_HOME） |
| fwq 工具链 | rustc 1.91.1（末轮复核） |
| 资源约束 | `-j 1`、`RUST_TEST_THREADS=2`、无 guardian/cgroup、无外部 Provider/Storage/Signing |
| P24 基线 | 511 / 17 / 494，清单聚合 `68dbb45a…`，两机一致 |
| P24 补遗 | `phase-p24-final-evidence-addendum.md` 解释 510→511（唯一新增为 P24 报告文件） |

## B. 授权审计

仅允许内部 API 收紧与模型合同；无 AFIDL/ABI、无新 digest domain、无 SQL/NoSQL/
文件持久后端、无 KMS/Signing/Anchor、无正式 Registry/Golden/Analysis8 改动。
新增能力全部 TEST_ONLY/内存模型，生产构造路径不存在。

## C. Authority Freshness 审计

源码确认 P24 窗口：`InMemoryTransactionBackend::run` 入口一次
`verify_admission` 后到 clone-and-swap 之间无提交点重验；gate admit 与后端
run 是两次独立调用。P25 新增 registry 单调 `authority_revision`（register/签发
均递增），token/context/current_owner 绑定该修订号。

## D. Commit-time Authority Enforcement

`CommitAuthorityExpectation`（12 字段密封）+ `CommitAuthorityGuard::check`
在单一受控提交前比较：current owner 存在性、store generation（FTV-002）、
ledger owner（FTV-004）、store view 一致性、fence（FTV-003）、CAS
（FTV-007）、权威修订号（FTV-001）。Prepare/Commit/Committed 三事实由
`CommitFreshnessStage` 区分，prepare proof 不可冒充 commit proof。
AF-01..AF-12 全部映射 FTV 码，失败路径 committed_count 不增长。

## E. Commit Failure Safety

守卫在工作集替换之前执行，失败候选直接丢弃：不消耗 permit/proof、不推进
admission、不增加 start intent、不清除 UNKNOWN、不触碰 journal。同
transaction id 冲突材料（action/intent 不一致）返回 FTV-006，不再仅因 id
相同而成功。

## F. Repair Transaction 审计

P24 `execute_repair_authorized` 的 `record_use`（392 行）先于 `append`
（452 行），append 失败留下“已消费未提交”。P25 新增
`RepairTransactionCoordinator`（R-A 单所有者）持有 stream 与 proof ledger。

## G. Repair Transaction 实现

prepare 零变更完成全部检查；commit 在 clone 的 stream/ledger 上登记消费并
append，完全成功才整体替换。五阶段 CHECKED → CONSUMPTION_RESERVED →
APPEND_ATTEMPTED → APPEND_COMMITTED_IN_MODEL → REPAIR_TERMINAL_CONFIRMED。
同 id 幂等返回原 seq；冲突材料 FTV-013；跨 stream SAV-012；head 变化
FTV-012；撤销权威 FTV-011。FTV-009（已消费未提交）在 R-A 下不可达。

## H. Repair Crash Recovery

RP-01..RP-16 全部有处置（见 `runtime-repair-crash-recovery-p25.md`）。
ACK 丢失只按 transaction id 查询（FTV-014）；ledger 缺失 FTV-015；
R-B 独立所有者输出 `REPAIR_PARTIAL_COMMIT_DETECTED`/
`REPAIR_RECONCILIATION_REQUIRED`，不自动第二次 backfill；内存销毁诚实
返回 VOLATILE_STATE_LOST。

## I. Commitment Producer/Parser

P24 绑定构造器接受任意 String。P25 新增 `ValidatedAppendIdentity`
（FTV-016）与 `CanonicalBoundCommitmentKey`（FTV-017/018），复用
`is_legal_append_identity` 单一规则，encode 内部立即回解析证明等价性；
`canonical_idempotency_key` 提供不可产出非法 key 的绑定路径。

## J. Commitment E2E

Create→Validate→Encode→Commit→Parse→Verify→Witness 全链测试固定；
首/末/多重冒号、256/257 边界、非 ASCII、控制字符、空白、非规范 hex、
重复前缀、unknown/legacy version、幂等重投递均覆盖。V3 未引入，P21/P22/
P24 编码行为保持，legacy 仍 SAV-018/FTV-019 只读。

## K. D-A Hardening

八态保留；请求新增可选 `freshness` 字段，提供期望即在提交点强制守卫。
CAS 单胜、stale writer、takeover、冲突 intent 的确定性规则不变且增加
FTV 词汇；`DA_SINGLE_AUTHORITY_TRANSACTION_MODEL_VERIFIED` 不升级。

## L. Crash/Restart

三类恢复事实（process-local/TEST snapshot/production durable）中第三类
不可达；9.2 的 15 个崩溃场景由 TX/RP 故障点与 recovery view 覆盖；
缺回执永不推断未执行，durable 冒称 FTV-020。

## M. D-B/D-C Compatibility

D-B 部分提交继续可观测（FTV-022）；D-C outbox 保持非第二 journal、不签发
grant，无 provider 合同的重投递实际返回 AEV-023（语料记录真实代码，
FTV-023 为同族守卫词汇，不制造重复诊断）。D-A 选型维持条件优先，无降级
为 NO_ADMISSIBLE_CANDIDATE 的证据。

## N. Durable Prototype Admission

20 个最小持久字段（ModelOnly/Blocked 二分）、15 条合同答复、
`LocalDurablePrototypeAdmissionCandidate` 12 项资源/隔离约束；裁定
`PROTOTYPE_CONTRACT_PARTIAL`——合同完整但机器来源缺失，批准裁定结构性
不可达。未实施任何后端、无 fsync/网络/新依赖。

## O. Release API

denied probe 扩至 34 个编译负例：新增伪造 CommitAuthorityExpectation、
ValidatedAppendIdentity、CanonicalBoundCommitmentKey、RepairCommitResult
（E0451/E0616 等显式可见性错误）；verify.sh 拒绝环境性错误；allowed
probe 保持构建成功。

## P. Independent Oracle

`tools/authority-freshness-repair-transaction-oracle.py`（stdlib，90 case，
A13/B8/C10/D8/E10/F9/G10/H6/I8/J8），generator provenance 校验、
GOLDEN_FROZEN 拒绝、4 类篡改负例；runner 输出 total=90 failed=0。
P23/P24 corpus md5（`a83a56ce…`/`ca8537c4…`）零变化。

## Q. Test Gate

| 套件 | 数量（本地 1.96.1） |
|---|---|
| 全工作区通过 | 1685 passed / 0 failed / 0 ignored（P24：1646，+39） |
| 结果行 | 200（P24：195，+5 新二进制） |
| 新增测试二进制 | authority_freshness(10)、repair_transaction(6)、commitment_producer(7)、durable_prototype(5) + af-spec 门禁测试(9) |
| doctest compile_fail | 8/8 |
| 17 spec-check 门禁 | 全 EXIT=0 |
| release probe | 34 编译负例 PASS |
| clippy/fmt | 0 error 0 warning；FMT_OK |

## R. Readiness

允许 8 项模型级声明（见 approval-readiness 投影）；禁止 9 项生产级声明。
RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；
release_readiness=RELEASE_BLOCKED；P17 applied=false。

## S. 风险与阻断

Production Durable Backend、跨进程 Authority Store、Durable Consumption
Ledger、RunAdmissionRecord、Provider Idempotency、External Exactly-once、
Cryptographic Trusted Head/Anchor、Audit AFIDL、Action/Store 持久合同、
Hold/Incident Wire Schema、P17 PATCH_PARTIAL/WIRE_LOCATION_UNDECIDED、
CC17-05、C-4、NAMING-1、P3 blockers、TODO-RETRIEVE-001..004、
TODO-ARTIFACT-006、guardian/cgroup 全部保持。进程内任意代码执行与跨进程
篡改为显式模型边界外风险（P25-T16）。

## T. 下一阶段审批输入

1. 提交点新鲜性是否达到单进程闭包（已达，跨进程未达）；
2. Prepare/Commit 是否共享可证明版本条件（CommitAuthorityExpectation）；
3. Repair ledger/append 是否具备一致提交模型（R-A 具备，R-B 仅检测）；
4. 部分提交窗口是否被正确识别（R-B 标记 + reconciliation）；
5. Commitment 创建与校验合法域是否一致（单一规则密封类型）；
6. D-A 是否仍符合候选优先（维持 CONDITIONALLY_PREFERRED_D_A）；
7. 真实 Durable Store 最少原子提交能力（候选合同已列 fsync/rename/CAS）；
8. 真实 Commit ACK/Fsync 实验合同（待受限原型授权）；
9. 哪些 Recovery State 必须跨进程重建（recovery lineage 等 BLOCKED 字段）；
10. 是否具备申请受限本地 Durable Prototype 的条件（合同 PARTIAL，需授权）。

---

**P25 只授权内部权威新鲜性、Repair 事务安全与 Commitment 端到端闭包。
未经单独授权，不得 Commit/Push/Merge、实施真实 Durable Backend、接入本地
持久存储测试后端、调用真实 Provider、执行高权限动作、连接 Signing/Anchor、
分配正式 AFIDL/ABI、修改 Registry/Domain/Golden、写入 RATIFIED、重物化
Analysis8 或进入 P26。**

---

## 附录 U：两机最终证据与环境故障记录（fwq 复核回填，2026-11-07）

### U.1 fwq 机器故障与处置（诚实记录，不伪装正常环境）

复核期间 fwq 根文件系统 `/dev/sda2` 进入 ext4 `emergency_ro` 保护态
（`mount` 显示 `rw,relatime,emergency_ro`，普通写入返回 EROFS/os 30），
属于机器级存储故障，需管理员 remount/重启，当前会话无 sudo 权限。

处置（仅使用可写 tmpfs，不改源码、不装依赖、无网络）：

1. `CARGO_TARGET_DIR=/dev/shm/...` 与 `TMPDIR=/dev/shm` 重定向构建产物；
2. 因 tmpfs 16G 容量限制，设置 `CARGO_PROFILE_DEV_DEBUG=0` 与
   `CARGO_PROFILE_TEST_DEBUG=0`（纯环境变量，不修改 Cargo.toml）关闭
   debuginfo，并 `CARGO_INCREMENTAL=0`；
3. 将只读工作区（排除 target/.git）复制到 `/dev/shm/p25-workspace` 执行测试；
4. 初次运行出现的 3 个 `af-computation` 失败确认为 tmpfs 写满
   （os error 28 StorageFull）与只读盘写入（os error 30），非代码回归；
   精简配置重跑后全部通过。

### U.2 两机证据对照

| 项目 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| HEAD | `af141eaa…cc327` 零提交 | 相同 |
| porcelain（path / M / ??） | 547 / 17 / 530 | 547 / 17 / 530 |
| `workspace-manifest-md5.py` 聚合 md5 | `5f328ca5dd3c050585acf3c2d2bb38e9` | 相同 |
| rsync checksum 同步差异 | 零差异 | 零差异 |
| shm 副本 vs 只读工作区源树 md5（排除全部 target/.git） | — | `47db5cb04e8558a83b5d47a0da79238c` 相同 |
| `cargo fmt --check` | FMT_OK | FMT_OK |
| clippy `--workspace --all-targets` | 0 error 0 warning | 0 error 0 warning |
| 全量测试 | 1685 passed / 0 failed / 0 ignored，200 结果行 | 同；逐二进制计数 `diff` 为空 |
| doctest compile_fail | 8/8 | 8/8 |
| spec-check 门禁 | 17/17 EXIT=0 | 17/17 EXIT=0（shm 工作区） |
| release probe | PASS（34 编译负例） | PASS（34 编译负例，E0624 等显式错误） |
| P25 corpus 独立再生成 md5 | `9a3382e86a22ebe200b36a5681909300` | fwq `python3 -I` 再生成相同 |
| P24 corpus md5（历史保持） | `ca8537c4…` | 相同 |
| P23 corpus md5（历史保持） | `a83a56ce…` | 相同 |

### U.3 停止纪律终检

RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；
22/11/13/5 词汇、14 digest domain、ABI 775、SpecificationId 74、rules 531、
P17 `applied=false` 全部保持；P18–P24 投影/门禁/矩阵/语料零改写；
全程零 commit/push/merge；发布状态 RELEASE_BLOCKED。fwq 根盘恢复（remount/
重启）需管理员操作，不影响本地源码与本报告证据，重启后应在正常可写盘上
复跑一次全量测试作为补充证据。

### U.4 最终清单复核（含本补遗）

fwq 根盘只读无法回写，故在 `/dev/shm/p25-workspace`（源树 md5 `47db5cb0…`
与只读工作区一致）补齐 `.git` 与本报告后运行可复现清单：两机
total/tracked/untracked = 547/17/530，聚合 md5 均为
`0b3fa370abd1147673c6d9693c8fc856`。只读盘恢复后可直接在
`~/projects/.../workspace` 复跑同一脚本复核。
