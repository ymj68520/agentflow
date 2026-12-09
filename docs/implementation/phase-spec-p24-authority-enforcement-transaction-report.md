# P24 阶段报告：Authority Enforcement Integration / Proof Issuer Provenance / D-A Transaction Prototype

> **文档编号**：AF-PHASE-P24-REPORT@1
> **日期**：2026-11-07
> **范围**：P24 任务 §0–§25 全量；内部未发布 crate 的安全收紧与内存事务原型
> **定位**：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> **基础阶段**：P23 Store Authority Provenance（报告 AF-PHASE-P23-REPORT@1）
> **停止纪律**：零 commit/push/merge；RATIFIED=0；RELEASE_BLOCKED

---

## A. 环境与 Git

| 项 | 值 |
|---|---|
| Branch / HEAD | linux/linux-primary-migration / `af141eaa…cc327`（零提交） |
| 本地工具链 | rustc 1.96.1（offline，CARGO_HOME 项目内） |
| fwq 工具链 | rustc 1.91.1（末轮复核） |
| 资源约束 | `-j 1`、`RUST_TEST_THREADS=2`、无 guardian/cgroup、无外部 Provider |
| porcelain（阶段末） | 510 = 17 tracked M + 493 untracked（P23 基线 474，新增 36） |
| 新增可复现清单 | `tools/workspace-manifest-md5.py`；P23 基线 474 文件聚合 md5 `009f6f6e…`（两机一致） |

历史聚合 md5 `54e10fc0…` 的生成命令无检查点留存，P24 不做等价断言，统一改走显式脚本
（`ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE` 纪律，见 I 节）。

## B. 授权审计

P24 只允许内部未发布 crate 的破坏性收紧；无 AFIDL/ABI 分配、无正式 wire schema、
无 KMS/HSM、无真实数据库/Provider 接入。所有新类型为 TEST_ONLY 模型设施，
生产构造路径不存在。冻结面（22/11/13/5、14 digest domain、ABI 775、
SpecificationId 74、rules 531、P17 applied=false）零修改。

## C. Store Authority 审计与强制接入（INV-P24-01）

### C.1 执行入口审计（spec §3.1，源码事实）

| entry_id | symbol | visibility | 强制前状态（P23 源码事实） | P24 后状态 |
|---|---|---|---|---|
| ENF-01 | `MandatoryActionGate::admit` | pub | 不接收 registry/ownership 输入 | 新增 `authority_registry`+`store_authority` 必填字段，步骤 0 调 `verify_admission` |
| ENF-02 | `ActionTransitionStore::cas` | pub | 无任何权威校验 | 未绑定 ownership 直接 MGV-002/AEV-001 拒绝 |
| ENF-03 | `consume_permit_for_start` | pub | 仅标签比对（CPC-006） | 增加未绑定 store fail-closed；标签比对保留 |
| ENF-04 | `TestStoreAuthorityRegistry::issue_ownership_token` | pub（P24 新） | 不存在 | 解析失败即 SAV-002/SAV-004；每次签发唯一 ledger owner |
| ENF-05 | `admission_context` | pub（P24 新） | 不存在 | 仅当前 token 可换密封 context，否则 AEV-004/005 |
| ENF-06 | `verify_admission` | pub（P24 新） | 不存在 | 实例/generation/ledger owner/标签/fence 五项联检 |
| ENF-07 | `record_outcome` | pub | 经 cas | 继承 cas 的未绑定拒绝 |
| ENF-08 | `RepairAuthorityIssuer::issue_proof` | pub | 自供 context 即可成功（P24 审计确认） | 恒定失败 AEV-008/SAV-010 |
| ENF-09 | `execute_repair_authorized` | pub | 4 参数，无重验 | 8 参数，执行前快照重解析+head+单次使用登记 |
| ENF-10 | `parse_bound_v2_key` | pub | `split(':')` 误拒冒号 identity | 末分隔符解析 + 显式合法字节域 |

### C.2 同 label/discriminator 反例（spec §3.3）

两次 `StoreInstanceIdentity::new("lab","same")` 得到相同物理 digest，但两次
token 签发的 `ledger_owner_id` 不同；旧 token 换 context 被 AEV-005 拒绝；
外来 registry 的 context 无法验证绑定 store。确定性 digest 不等于共同所有权。

### C.3 失败关闭条件

未注册 SAV-002/AEV-001、实例不匹配 AEV-002、来源不匹配 AEV-003、
generation 过期 AEV-004、ledger owner 不匹配 AEV-005、fence 过期 AEV-006、
TEST_ONLY 越权 AEV-007。唯一支持声明
`SINGLE_PROCESS_STORE_OWNED_CONSUMPTION_VERIFIED`。

## D. Ledger 所有权与 §5 场景

`ConsumptionLedger` 保留 CPC-006/007 语义；P24 在 store 层补入密封
`StoreOwnershipBindingView`（仅 token 可绑定，方法 pub(crate)，probe E0624）。
Ledger 替换、Clone 不共享权威、旧 ledger 快照、双消费者、同 permit 两提交、
ACK 丢失、handoff、恢复缺可信记录等场景由 store_enforcement/da_transaction/
store_scoped_permit 测试覆盖。

## E. Repair Issuer 来源（INV-P24-02）

四级阶段 `REFERENCE_WELL_FORMED → OBJECT_RESOLVED →
AUTHORITY_CONTEXT_VERIFIED → REPAIR_OPERATION_AUTHORIZED`。成功入口
`issue_proof_resolved` 强制 `SnapshotEvidenceResolver` 达 authority-sufficient，
并交叉校验 identity/digest/source/run/epoch/scope/revision。执行前六重检查
（stream、proof 单次使用、head、当前快照重解析、证据匹配、revision）全部在
append 之前；18 类负例（自供、缺失、撤销、自算 digest、来源/run/epoch/scope/
stream/operation/revision 不匹配、head 变化、撤销后执行等）全部零追加，
由 `tests/repair_issuer_provenance.rs` 断言 `stream.len()` 不变。

## F. Repair 不变量

append-only、不签发 grant、不改 PolicyDecision、不驱动 reducer、
STILL_UNKNOWN 不被改写、Legal Hold 隔离保持；backfill 幂等再执行不产生第二条记录。

## G. Repair 负例矩阵

18 项输入映射到稳定诊断（SAV-010/011/012/013，AEV-008/009/011），
矩阵测试与独立 oracle C 组（10 case）双向对照。

## H. Commitment 编码兼容性（INV-P24-03）

P23 解析器对生成器可产出的冒号 key 误报 SAV-016（源码确认）。P24 改为
`rsplit_once(':')` 末分隔符边界，append identity 合法域为 1..=256 字节、
ASCII 0x21..=0x7E（内部冒号合法），digest 固定 64 小写 hex。固定宽度尾部
使 V2 在合法域内无歧义，**V3 不引入**，决策与理由写入投影。
12 个 round-trip/边界测试覆盖 spec §8.5 全部输入；P23 corpus 与投影字节不变。

## I. Oracle 独立性（INV-P24-04）

P23 六处调整的原始 expected/日志无检查点，按 §9.4 标注
`ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE`，不复用 runner 输出当依据。
`P23-ORACLE-REVIEW-01..06` 给出五分类根因（见
`runtime-oracle-independence-review-p24.md`）。新独立 oracle
`tools/authority-enforcement-transaction-oracle.py`（stdlib，76 case，
A10/B8/C10/D10/E6/F10/G8/H6/I8），generator provenance 校验拒绝
rust/af-spec 字样与 GOLDEN_FROZEN；篡改 expected/provenance/marker 负例
分别触发失败/AEV-016/AEV-015。

## J. D-A 单权威事务原型（INV-P24-05）

`InMemoryTransactionBackend` 复用 ActionTransitionStore/ConsumptionLedger/
密封 permit/registry，无第二状态机。六类事实（proof/permit/admission/
start intent/CAS/fence）在 clone-and-swap 候选工作集上一次提交，失败无部分
状态。8 个事务状态、24 个 TX 故障点（TX08 为唯一幂等成功，其余映射 AEV），
事务 id 幂等，冲突 intent/CAS 单胜者，owner takeover 阻断旧写者。

## K. D-A 崩溃安全（spec §11/§12）

ACK 丢失（TX06/07/12）→ `TX_COMMIT_ACK_UNKNOWN`+AEV-019+可查询 recovery view，
不重放 invocation；内存销毁 → `VOLATILE_STATE_LOST`/AEV-020，空 store 不得
假装恢复；UNKNOWN → AEV-021 禁止盲重试；恢复快照缺失/过期 → AEV-020/AEV-004。

## L. D-A / Audit Commit 关系（spec §13）

Audit commit fact、admission commit fact、provider invocation fact、
outcome fact 保持独立；pre-action-durable 路径仍需 witness，缺 witness
AEV-020；primary-evidence 路径无 witness 也可准入的既有语义保留。

## M. 权威入口审计汇总

见 C.1 十行入口表；所有敏感变更收敛到 registry 密封类型 + 强制 gate 字段，
无平行启动入口（`ActionStartGate` 仍只产出诊断型 admission，不能驱动
transition store）。

## N. 模块级 A–T 报告索引

| 模块 | 主题文档 |
|---|---|
| enforcement/aev/store_authority/admission | runtime-store-authority-enforcement-p24.md |
| repair_authority/resolver | runtime-repair-issuer-provenance-p24.md |
| commitment_canonical | runtime-commitment-compatibility-p24.md |
| 独立 oracle | runtime-oracle-independence-review-p24.md |
| transaction | runtime-da-transaction-prototype-p24.md |
| 恢复 | runtime-da-crash-recovery-p24.md |
| p24_matrix | runtime-transaction-security-threats-p24.md |
| closure/outbox | runtime-db-dc-compatibility-p24.md |
| P5/P8/P9 | runtime-transaction-compatibility-p24.md |
| 发布纪律 | runtime-transaction-approval-p24.md |

## O. 独立 Oracle

76 case 全 BLOCKED；runner 输出 `total=76 failed=0`；tamper 负例 4 类；
P23 74-case corpus md5 `a83a56ce…` 与全部历史 oracle 计数零变化。

## P. 16 门禁与投影

`spec-check authority-enforcement-transaction` 为第十六门禁：
model validation 0、oracle 76/76、8 投影字节钉死、status markers 四件套。
既有 15 门禁全部保持 EXIT=0；P18–P23 drafts 零改写。

## Q. 测试门

| 套件 | 数量（本地 1.96.1） |
|---|---|
| 全工作区通过 | 1646 passed / 0 failed / 0 ignored（P23：1582，+64） |
| 结果行 | 195（P23：189） |
| af-audit-runtime 集成二进制 | 33（新增 store_enforcement/repair_issuer_provenance/commitment_compatibility/da_transaction/db_dc_compatibility） |
| doctest compile_fail | 8/8 |
| release probe | 30 编译负例 PASS（P23：19，新增密封 token/context/view、pub(crate) 绑定、私有 Generation、私有事务工作集） |
| clippy/fmt | 0 error 0 warning；FMT_OK |

spec §19 的 80 条验收条件映射到 10 个新/改测试文件与 validator 规则，
无跳过项；外部执行在所有测试中仅为模型 stub。

## R. Readiness

允许 8 项模型级声明、禁止 8 项生产级声明（见 approval-readiness 投影）。
RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；
`release_readiness = RELEASE_BLOCKED`；P17 patch 仍 applied=false。

## S. 残余风险与阻断（spec §23）

Production Durable Backend、跨进程 Authority Store、Durable Consumption
Ledger、RunAdmissionRecord、Provider Idempotency Contract、External
Exactly-once、Cryptographic Trusted Head/Anchor、正式 Audit Record
AFIDL/ABI、Hold/Incident Wire Schema 继续缺失；进程内任意代码执行与
跨进程篡改显式列为模型边界外（P24-T16）。C-4、NAMING-1、P3 blockers、
guardian/cgroup 保持。

## T. 下一阶段审批输入

1. Store enforcement 是否在真实动作路径闭合（模型层已闭合，待跨进程合同）；
2. Repair issuer 是否不再允许自供材料（已闭包，待生产权威快照）；
3. 六项 oracle 修订的独立依据（已重建，原始证据不可得已诚实标注）；
4. Commitment V2 合法输入域（末分隔符无歧义，V3 不需要）；
5. D-A 条件结论维持，新证据为 24 故障点/原子状态集/ACK 恢复；
6. 缺失机器合同 9 项不变；7. 18 项 P23 阻断无新增可关闭项；
8. 无自动进入 P25，需单独授权。

---

**P24 只授权内部强制安全集成与 D-A 内存事务原型。未经单独授权，不得
Commit/Push/Merge、接入真实 Durable Backend/数据库/Provider、Signing/Anchor、
分配 AFIDL/ABI、修改 Registry/Domain/Golden、写入 RATIFIED 或进入 P25。**

---

## 附录 U：两机最终证据（fwq 复核回填，2026-11-07）

| 项目 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| HEAD | `af141eaa…cc327` 零提交 | 相同 |
| porcelain（path / tracked M / untracked） | 511 / 17 / 494 | 511 / 17 / 494 |
| `workspace-manifest-md5.py` 聚合 md5 | `9859134987009d96fa653fbe4baf7fb5` | 相同（清单字节 md5 一致） |
| `rsync --checksum --dry-run` 内容差异 | 零差异 | 零差异 |
| `cargo fmt --all --check` | FMT_OK | FMT_OK |
| clippy `--workspace --all-targets` | 0 error 0 warning | 0 error 0 warning（项目 CARGO_HOME） |
| 全量测试 | 1646 passed / 0 failed / 0 ignored | 同 |
| 结果行 / 逐二进制计数 | 195 行 | 195 行，`diff` 完全一致 |
| doctest（compile_fail） | 8/8 | 8/8（含全工作区 doctest 行） |
| spec-check 门禁 | 16/16 EXIT=0 | 16/16 EXIT=0 |
| release probe | PASS（30 负例，E0423/E0624 等显式错误） | PASS |
| `cargo build --release -p af-audit-runtime` | OK | OK |
| P24 corpus 独立再生成 md5 | `ca8537c467e28ce6550ca7027cc434b5` | fwq `python3 -I` 再生成后相同 |
| P23 corpus md5（历史保持） | `a83a56ce1fea3cc01d2a9303300e9fd3` | 相同 |
| Cargo.lock md5（相对 P23 基线） | `bb48df48…` 无变化 → 无新增外部依赖 | 相同 |

P23 补遗中标注“待复核”的项目由本表闭环：两机文件集合、聚合清单、
测试计数与语料 md5 全部一致。probe 临时构建产物仅位于 gitignored
`target/`，不进入 porcelain/清单统计。

### 停止纪律终检

- RATIFIED / FIELD_CLOSED / MACHINE_REGISTERED / CONFORMANCE_FROZEN 计数全 0；
- 无 AFIDL/ABI 新分配、无新 digest domain（14 不变）、无 journal 事件
  （22）/command（11）/opcode（13）/decision（5）变化、无 Reducer/P3 改动；
- P17 `PROPOSED_COMPILER_ALIGNMENT_PATCH.applied = false`；
- P18–P23 投影/门禁/矩阵/语料零改写，P24 仅追加新空间；
- 全程零 commit/push/merge；发布就绪保持 `RELEASE_BLOCKED`。
