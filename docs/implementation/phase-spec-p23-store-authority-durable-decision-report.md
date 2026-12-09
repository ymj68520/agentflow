# P23 阶段报告：Store Authority Provenance / Operation-scoped Authorization / Durable Transaction Decision

> **文档编号**：AF-PHASE-P23-REPORT@1
> **日期**：2026-11-07
> **范围**：关闭 label 自证、通用 verdict repair、非规范 commitment 三个缺口，并给出 Durable 事务条件决策。
> **定位**：INTERNAL / NON-WIRE / NOT-FROZEN；无生产 durable backend、无跨进程权威、无签名服务。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1（待同步验证） |
|---|---|---|
| Branch / HEAD | linux/linux-primary-migration，af141eaa…cc327 不变 | 同基线 |
| Porcelain | P22 441 → 新增 P23 文件（终态见补遗） | 同步后同口径核对 |
| 资源条件 | offline、locked、`-j 1`、RUST_TEST_THREADS=2 | 项目 CARGO_HOME 离线 vendor |
| guardian/cgroup | 未运行（无授权） | 同 |

零 commit/push/merge/ratify；P18–P22 投影与门禁全部保持；P22 报告已补最终证据（441/`1e37fc7c…`）。

## B. 授权审计

允许：内部 store identity/ledger/resolver/repair/hold/commitment/durable 模块收紧、确定性生命周期模拟、
操作绑定 repair proof、严格 key 解析、只读 validator/oracle/draft。禁止项（生产 DB、跨进程 store、
真实 provider、KMS/Signing、AFIDL/ABI、新 HashV1 domain、Journal/Reducer/P3、RATIFIED）零触碰。

## C. Store Identity Audit

源码事实：`AdmissionStoreIdentity::new` 公开可构造/Clone、有默认值、两 store 可同 label、
`with_identity` 信任调用方输入、ledger 可随 store 复制。确认 label 自证缺口（INV-P23-01）。

## D. Store Authority Provenance

四级 `StoreTrustLevel`；`StoreInstanceIdentity` 以 label+discriminator 确定性派生 64 hex 物理身份；
`TestStoreAuthorityRegistry` 按物理身份注册，未注册 resolve 仅 InstanceIdentified（SAV-002），
generation 不符 SAV-004；production level 无构造器。

## E. Store Lifecycle

8 态 `StoreLifecycleState`（不另建工作流状态机）；`StoreGeneration` 独立 newtype，
注册回退 SAV-004、handoff 单调；恢复证据四级，durable 恢复 BLOCKED；新 store 不继承旧 permit。

## F. Consumption Ledger

Issuer/Ledger/Transition Owner 三权威一致性；P22 CPC-006/007 诊断保留，P23 SAV 词汇补充闭包语义；
ledger 丢失 fail-closed（SAV-006）、owner mismatch（SAV-005）、双消费（SAV-008）；
仅声明 `SINGLE_PROCESS_CONSUMPTION_CONSISTENCY_VERIFIED`。

## G. Repair Authorization（INV-P23-03）

`RepairOperationContext`（11 字段）+ 密封 `RepairAuthorityProof` + `RepairAuthorityIssuer`；
旧 `execute_repair(verdict)` 恒定 SAV-010 且零追加；`execute_repair_authorized` 校验 stream（SAV-012）、
evidence identity/digest、revision（SAV-013），跨操作 SAV-011；backfill 保持 append-only、幂等、不签 grant。

## H. Legal Hold Trust Origin

四级 Trust Origin；自注册 credential 限定 TEST_ONLY（SAV-014），跨 scope SAV-015；
production hold BLOCKED；place/release 隔离、hold A/B 隔离、index rebuild 不解除等 P19 不变量保持。

## I. Correction / Incident 回归

P22 correction 闭包保持（旧入口 AUV-014/CPC-012）；incident 通用 verdict 仍 MGV-016/CPC-014，
结构化绑定路径不变；audit 不驱动 reducer、不合成 workflow failure。

## J. Commitment Canonicalization（INV-P23-04）

选 K-B versioned structured encoding：`bound-v2:<append>:<64-lowercase-hex>`；
`parse_bound_v2_key` 严格拒绝空白/重复前缀/legacy（SAV-018）/unknown（SAV-017）/
大小写/长度/非法 hex/多余分隔（SAV-016）；`classify_strict` 四态分类；round-trip 字节一致。

## K. D-A / D-B / D-C

统一 24 故障点 72 outcome；D-A 内部原子面最小但外部 provider 不原子；
D-B 部分提交固有非原子（SAV-019）；D-C 硬依赖 provider idempotency（SAV-020）、非第二 journal。

## L. Durable Decision

14 维矩阵；结论 `CONDITIONALLY_PREFERRED_D_A`（单权威边界最清晰、兼容 P9 fence），
附未决前置（durable ACK、跨进程 owner、外部 effect、reconciliation）；
仅输出 DESIGN_CANDIDATE_ASSESSED/CONDITIONAL_PREFLIGHT，禁止 DURABLE_BACKEND_APPROVED。

## M. Prototype Admission Contract

15 字段合同；reconciliation reference 为 BLOCKED_MISSING_MACHINE_CONTRACT、
recovery lineage 为 DURABLE_CONTRACT_CANDIDATE；无字段达到 PRODUCTION_DURABLE_VERIFIED。

## N. Release API

probe 扩至 19 编译负例：新增伪造 store verdict、registry 私有绑定、自造 repair proof、
store generation 类型隔离；环境性错误 verify.sh 仍显式拒收。

## O. Independent Oracle

`tools/store-authority-durable-decision-oracle.py`（stdlib，独立推导）74 case
（A10/B10/C10/D6/E10/F6/G6/H6/I10），全 BLOCKED；runner 74/74；
6 篡改负例（expected/label/durable/provenance/golden/marker）SAV-022 拒绝；再生确定性一致。

## P. Compatibility

破坏性变化限内部未发布 crate（execute_repair 闭包、新 SAV 词汇、严格解析）；
AUV/AHV/PBV/MGV/CPC 全部保留；8 投影带 previous_draft 溯源 P22；历史 oracle 计数零变化。

## Q. Test Gate（本地实测，fwq 待同步）

| 命令 | 本地结果 |
|---|---|
| fmt / clippy `-D warnings` | FMT_CLEAN / 0 error 0 warning |
| 15 spec-check | 全 EXIT=0（第 15 门：model 0、oracle 74/74、8 投影零漂移、RELEASE_BLOCKED） |
| 全工作区测试 | **1582 passed / 0 failed / 0 ignored，189 结果行**（P22 1541/185） |
| 新增测试 | store_authority_provenance 8、commitment_canonicalization 11、durable_decision 9、af-spec 11、repair 扩展 |
| release probe / release build | PASS（19 负例）/ build 成功 |

## R. Readiness

允许 8 项模型级声称（provenance/ledger/lifecycle/repair/hold/canonicalization/durable assessed/surface）；
RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；9 项禁止声称无构造路径；P10 RELEASE_BLOCKED。

## S. 风险与阻断

Production Durable Backend、跨进程 Authority Store、Durable Consumption Ledger、RunAdmissionRecord、
Provider Idempotency Contract、External Exactly-once、Cryptographic Head/Anchor、Audit Record AFIDL、
Action State/Store Authority 持久合同、Hold/Incident Wire Schema 全部缺失或阻断；
C-4、NAMING-1、P3 blockers、TODO-RETRIEVE-001..004、guardian/cgroup 保持。

## T. 下一阶段审批输入

1. Store authority 模型闭包是否足够；2. ledger 持久化前置；3. repair/hold 操作边界；
4. commitment 正式规范前置；5. D-A 条件优先级与未决假设；6. 缺失 Normative Source；
7. 受限 Durable Prototype 最小权限；8. 持续 BLOCKED 清单；9. 是否具备原型授权申请条件。

---

**P23 在此停止。未经单独授权不进入 P24；Commit/Push/Merge/RATIFIED 均未发生，RELEASE_BLOCKED。**

---

## 证据补遗（2026-11-07，fwq 双机实测回填）

P23 完成后两机实测复核（非报告转述）：

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| HEAD | af141eaa…cc327（零 commit） | 同 |
| porcelain / tracked M / untracked | 474 / 17 / 457 | 474 / 17 / 457（一致） |
| 聚合 md5 | `d74030aa905cde73e53ca59f12564643` | `d74030aa905cde73e53ca59f12564643`（一致） |
| 全量测试 | 1582 passed / 0 failed / 0 ignored，189 结果行 | 同；189 测试二进制逐机对账一致 |
| 15 spec-check | 全 EXIT=0 | 全 EXIT=0 |
| release probe | PASS（19 编译负例） | PASS |
| 新模块/oracle 源码 md5 | sav/store_authority/repair_authority/commitment_canonical/durable_decision/oracle 抽查 | 全部相同 |
| P23 oracle 语料 md5 | `a83a56ce1fea3cc01d2a9303300e9fd3` | 相同（fwq 独立 `python3 -I` 再生成） |
| fmt/clippy | FMT_CLEAN / 0 error 0 warning | 同 |

P18–P22 机器投影字节未做任何改动；probe 临时构建产物在统一统计脚本中排除。

---

## P24 补遗：P23 最终证据（两机基线复核）

> 本补遗由 P24 基线核验阶段追加，历史中间回执不覆盖。原始 P23 阶段用于聚合
> md5 的具体命令没有检查点留存（`ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE`），
> 因此 P24 引入可复现的清单脚本
> `tools/workspace-manifest-md5.py` 作为后续统一口径，并在此记录两机实测。

| 项目 | 本地 1.96.1 | fwq 1.91.1（待 P24 末复核） |
|---|---|---|
| HEAD | `af141eaa…cc327` 零提交 | 同基线 |
| porcelain 总数 / tracked M / untracked ?? | 474 / 17 / 457 | 同 |
| 工作区内容差异 | `rsync --checksum --dry-run` 零差异 | 待复核 |
| 可复现清单（新脚本，N=474）聚合 md5 | `009f6f6e…`（方法见脚本 docstring；旧值 `54e10fc0…` 的算法无检查点，不做等价断言） | 待复核 |
| 全量测试 | 1582 passed / 0 failed / 0 ignored | 待复核 |
| 结果行（result lines） | 189 | 待复核 |
| spec-check 门禁 | 15 个全 EXIT=0 | 待复核 |
| release probe | 19 编译负例 PASS | 待复核 |
| P23 oracle | 74/74，语料 md5 `a83a56ce1fea3cc01d2a9303300e9fd3` | 待复核 |
| doctest（compile_fail） | 8/8 | 待复核 |

P23 历史 oracle 计数（9/12/21/36/43/44/53/55/68/70/74）与投影保持字节不变；
P24 新增门禁与投影只追加，不回写 P18–P23 目录。
