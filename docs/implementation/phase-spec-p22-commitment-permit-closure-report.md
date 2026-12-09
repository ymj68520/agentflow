# P22 阶段报告：Commitment Integrity / Permit Consumption Closure / Durable Boundary Preflight

> **文档编号**：AF-PHASE-P22-REPORT@1
> **日期**：2026-11-06
> **范围**：关闭承诺截断、跨 store permit 复用、legacy 权威旁路与恢复事实混淆四个缺口。
> **定位**：INTERNAL / NON-WIRE / NOT-FROZEN；无生产 durable backend、无签名服务、无外部 anchor。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1（待同步验证） |
|---|---|---|
| Branch / HEAD | linux/linux-primary-migration，af141eaa…cc327 不变 | 同基线 |
| Porcelain | P21 413 → **431**（17 tracked M + 414 untracked） | 同步后同口径核对 |
| 聚合 md5 | 交付消息给出最终值 | 跨机一致 |
| 资源条件 | offline、locked、`-j 1`、RUST_TEST_THREADS=2 | 项目 CARGO_HOME 离线 vendor |
| guardian/cgroup | 未运行（无授权） | 同 |

零 commit/push/merge/ratify；P18–P21 投影与门禁全部保持；P21 报告已追加最终证据补遗（413/`a0692ce5…`）。

## B. 授权审计

允许：收紧内部未冻结 API、删除 legacy 旁路、full-width draft commitment、store 身份绑定、
确定性事务模拟、只读 validator/独立 oracle/draft 投影。禁止项（生产 backend、DB/跨进程 store、
真实 provider、AFIDL/ABI、新 HashV1 domain、Journal/Reducer/P3、KMS/Signing/Anchor、RATIFIED）零触碰。

## C. Commitment Audit（TRUNCATED_COMMITMENT_CONFIRMED）

源码事实：P21 `commitment_short()` 取 16 hex = **64 位**，`bound_idempotency_key` 用截断值；
完整 SHA-256 为 64 hex/256 位。确认截断，未声称发现真实碰撞。

## D. Full-width Binding（INV-P22-01）

`bound-v2:` key 内嵌完整 64 hex 承诺；`require_full_width` 守卫 CPC-001；
长度前缀 13 帧分帧无歧义；record digest 算法零修改；合成前缀反例证明截断信息损失。

## E. Commitment Compatibility

三版本 `CommitmentVersion`（LegacyTruncated/FullWidthV2/Unknown）按前缀分类；
legacy key 可读不可授权（CPC-003）；P21 历史投影字节不动；无生产历史但按有历史处理。

## F. Permit Entry Surface

14 问调用图：Issuer=MandatoryActionGate、State Owner=ActionTransitionStore、
Consumer=consume_permit_for_start/recorder、Registry=track permit_id + ConsumptionLedger、
CAS Boundary=单调 version。P21 permit 无 store 身份的缺口确认并关闭。

## G. Permit Consumption（INV-P22-02）

`AdmissionStoreIdentity`（确定性 label）；permit 新增私有 `store_identity`；
foreign store 返回 MGV-002（detail CPC-006）；双消费 MGV-005/CPC-007；
stale CAS MGV-009、stale fence CPC-011；唯一声称 STORE_SCOPED_CONSUMPTION_MODEL_VERIFIED。

## H. Legacy Authority（INV-P22-03）

`append_correction` 恒定失败（AUV-014/CPC-012），4 处成功调用迁移到 `append_correction_authorized`；
hold 自注册限定 TEST_ONLY（CPC-013）；incident 通用 verdict 关闭（CPC-014）；
repair 保留 AHV-016 守卫（CPC-015）；四类权威入口矩阵入投影。

## I. Recovery Refinement（INV-P22-04）

四平面 16 状态（Audit/Admission/Invocation/Outcome）；C07 精化为 audit-committed +
admission-not-verified（不再推断 start）；ACK 六类独立恢复分类；UNKNOWN 降级 CPC-018、
事实混淆 CPC-016/CPC-017。

## J. Crash Matrix

P22-C01..C24（24 点，12 属性）与 P21 C01-C18 id 空间独立；每点稳定 CPC 诊断，
确定性注入，无 sleep/网络/随机。

## K. Durable Simulation（INV-P22-05）

D-A 单事务（D_A_MODEL_VERIFIED）、D-B 分离存储（非原子窗口确认，CPC-019）、
D-C outbox（重投递幂等、缺 provider 合同则 UNKNOWN）；72 个模拟 outcome 全 MODEL_VERIFIED；
outbox 非第二份 canonical journal。

## L. Cross-plane

P8 StillUnknown、P9 owner/epoch 真实类型参与测试；audit 不签 grant/不进 reducer/不合成 failure；
AuditSeq/JournalSeq 无转换；UNKNOWN 不被任何路径改写。

## M. Release API

probe 扩至 15 编译负例：新增 permit store_identity 私有（E0616）、transition/ledger 内部私有；
保留全部 P19–P21 负例；环境性错误（E0432 等）verify.sh 显式拒收。

## N. Independent Oracle

`tools/commitment-permit-closure-oracle.py`（stdlib，独立 hashlib 实现 full-width 承诺）
74 case（A8/B8/C10/D8/E10/F10/G10/H10），全 BLOCKED；runner 74/74；
6 篡改负例（expected/truncated/durable/provenance/golden/marker）CPC-021 拒绝；
再生 md5 一致 `973a7f474cd11e13fbe6dd92659d5a6d`；历史 oracle 计数零变化。

## O. Compatibility

破坏性收紧限未发布内部 crate；8 投影带 previous_draft 溯源 P21；
P19 语料经既有映射层继续通过；冻结词汇与 14 domain 零修改。

## P. Test Gate（本地实测，fwq 待同步）

| 命令 | 本地结果 |
|---|---|
| fmt / clippy `-D warnings` | FMT_CLEAN / 0 error 0 warning |
| 14 spec-check | 全 EXIT=0（第 14 门：model 0、oracle 74/74、8 投影零漂移、RELEASE_BLOCKED） |
| 全工作区测试 | **1541 passed / 0 failed / 0 ignored，185 结果行**（P21 1505/182，净增 36） |
| 新增测试 | precommit +4、store_scoped_permit 7、closure_recovery 13、af-spec 12 |
| release probe / release build | PASS（15 负例）/ build 成功 |
| doctest | 8 项 compile_fail 保持 |

## Q. Readiness

允许 7 项模型级声称（full-width、rebinding rejected、store-scoped、legacy closure、
fact separation、durable candidates simulated、surface tested）；
RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；7 项禁止声称无构造路径；
P10 聚合 RELEASE_BLOCKED。

## R. 架构不变量

无第二份 Journal/Grant Authority/Reducer/状态机；无未授权 digest domain/ABI；
P17 applied=false；P18–P21 矩阵/投影零修改；新 id 空间 P22-C/P22-T/CPC 独立。

## S. 风险与阻断

Production Durable Backend、跨进程 Authority Store、Durable Consumption Ledger、
RunAdmissionRecord、Provider Idempotency Contract、External Exactly-once、
Cryptographic Head/Anchor、Audit Record AFIDL、Action State 持久合同、
Hold/Incident Wire Schema 全部缺失或阻断；C-4、NAMING-1、P3 blockers、
TODO-RETRIEVE-001..004、guardian/cgroup 保持。

## T. 下一阶段审批输入

1. full-width commitment 正式机器合同前置；2. permit 单次消费向 durable state 扩展条件；
3. 必须同原子事务提交的状态集合；4. D-A/D-B/D-C 未决安全假设比较；5. provider 幂等依赖场景；
6. 独立 reconciliation 依赖；7. 受限 Durable Prototype 技术前置；8. 持续 BLOCKED 项清单。

---

**P22 在此停止。未经单独授权不进入 P23；Commit/Push/Merge/RATIFIED 均未发生，RELEASE_BLOCKED。**

---

## 证据补遗（2026-11-06，fwq 双机实测回填）

P22 完成后两机实测复核（非报告转述）：

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| HEAD | af141eaa…cc327（零 commit） | 同 |
| porcelain / tracked M / untracked | 441 / 17 / 424 | 441 / 17 / 424（一致） |
| 聚合 md5 | `51b25d314ef21f0799fcece8fb9094c7` | `51b25d314ef21f0799fcece8fb9094c7`（一致） |
| 全量测试 | 1541 passed / 0 failed / 0 ignored，185 结果行 | 同；185 测试二进制逐机对账一致 |
| 14 spec-check | 全 EXIT=0 | 全 EXIT=0 |
| release probe | PASS（15 编译错误，7 类性质） | PASS |
| 新模块/oracle 源码 md5 | cpc/closure/precommit/oracle 抽查 | 全部相同 |
| P22 oracle 语料 md5 | `973a7f474cd11e13fbe6dd92659d5a6d` | 相同（fwq 独立 `python3 -I` 再生成） |
| doctest | 8 个 compile_fail 全过 | 8 个全过 |
| fmt/clippy | FMT_CLEAN / 0 error 0 warning | 同（1.91.1 兼容格式已回传对齐） |

P18–P21 机器投影字节未做任何改动；probe 临时构建产物（任意层级 `target/`）在统一统计脚本中排除，不计入源文件聚合。

---

## 最终证据补遗 AF-PHASE-P22-FINAL-EVIDENCE-ADDENDUM@1（P23 任务 §1.3，2026-11-07）

P22 正文 A 节记录 431 文件的中间统计，现以两机最终实测为准（历史机器投影字节未重新生成、未覆盖）：

| 项 | 最终两机实测 |
|---|---|
| porcelain / tracked M / untracked | **441 / 17 / 424**（两机一致） |
| 最终聚合 MD5 | `1e37fc7cccf13719786a610e9d64b412`（两机一致） |
| 全量测试 | 1541 passed / 0 failed / 0 ignored，185 结果行 |
| P22 oracle | 74/74，语料 md5 `973a7f474cd11e13fbe6dd92659d5a6d` |
| Release probe | PASS，15 编译负例，doctest 8 项 |

统计口径：统一脚本排除任意层级 `target/`（含 `tools/release-probe/**/target/`），稳定排序分帧；中间 431→441 增量来自 probe 构建产物与新增 draft 文件的完整纳入核对。P18–P21 历史机器投影保持字节不变。
