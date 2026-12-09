# P29 阶段报告：Test Capability Domain Isolation 与 Operation-bound Permit Consumption

> 文档编号：AF-PHASE-P29-CAPABILITY-CONSUMPTION-REPORT-@1
> 日期：2026-11-09
> 范围：`af-audit-runtime`、`af-spec`、`tools/`、`docs/implementation/`
> 纪律：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN，零 commit/push/merge；RELEASE_BLOCKED。

## A. Environment / Git

- 本地与 fwq 均 HEAD `af141eaa3b3c45cb7aad2b683792efc5c792cc327`；P28 终态 manifest（652 路径/17 新）已固化到 `docs/implementation/evidence/p28-terminal-baseline-manifest.txt`，与 fwq 字节一致（聚合 MD5 `1b17372a…`）。
- P29 新增证据：`p29-capability-and-consumption-entry-inventory.md`（17 入口、GAP-1..6 全部经可执行反例取证）、`phase-p28-final-evidence-addendum@1`（manifest 自引用口径说明）。
- Cargo.lock 内容 MD5 与 P28 基线一致（无新外部依赖）；治理四计数保持 0。

## B. 授权审计（Authorization Audit）

- 外部依赖方可达 TEST_ONLY 全链（registry/handle/permit/ledger/commit），但结果事实恒为 TestOnly 域；AuthorityIssued 三个 issuer 保持 pub(crate)。
- `TestModelAuthorityBoundary` 所有者令牌无公开构造器；`VerifiedPermitDomain` 字段私有；生产提升 PCV-001/006 恒定失败。

## C. Capability Reachability（INV-P29-01）

`capability.rs` 密封域 + `witness.rs` 事实域旁表 + PCV-001..006；`capability_domain` 8 测试与库内 2 单测覆盖外来源（PCV-007）、陈旧（PCV-008）、混淆（PCV-005）与不可达生产域。

## D. Capability Reachability 反例

release probe #61-63/#67/#69 以 E0616/E0624 编译失败证明域/边界/消费事实不可伪造；`--all-features` 不开放任何提升路径。

## E. 消费新鲜度（Consumption Freshness，INV-P29-03）

TEST_ONLY 上下文构造即活 registry 解析；permit 绑定五字段含材料指纹；修订不等 PCV-017、run/epoch 不等 PCV-018；republish/撤销在上下文层失败关闭（OB-04/14/16）。

## F. Consumption Freshness 事实

`operation_consumption` 12 测试逐码取证；所有拒绝路径断言 stream 长度与账本大小不变，无 fact/witness/admission 突变。

## G. Operation Consumption（INV-P29-02）

`consumption.rs`：类型化 `ProtectedAppendRequest`、活 `ProtectedOperationContext`、`PermitConsumptionLedger`；纯 `verify` 覆盖操作/类别/proof/材料/stream/head/run-epoch 八维；`consume_and_append` 强制单一用途与幂等。机械 `append_protected` 收为 pub(crate)。

## H. Consumption Freshness（重绑定矩阵）

`rebind_matrix` 16 测试对应 OB-01..OB-16；OB-15 明确 store generation 仍属 P24 所有者平面，消费层只叠加修订新鲜度。

## I. 三条写入路径（§6）

- Repair：单 aggregate swap 前纯消费验证，proof 索引保持证明级单一用途；
- Correction：新增账本第 5 参，PBV-017 前置检查不变；
- Pre-action：recorder 内置 `permit_ledger`，action 计数仍只由 action 平面推进。
通用投影/seed/other 路径无回归（`general_records_remain_unaffected` 等）。

## J. Replay / Idempotency（INV-P29-05）

六态 `PermitRecoveryVerdict`；同身份同材料幂等返回同 generation，冲突 PCV-024，无账本重放 PCV-026，ACK 丢失只查询 PCV-029。

## K. Transaction Consistency

target 钉绑事务身份，跨事务复用 PCV-021；一 target 一事实（pre-closure 双事实缺口已闭包，`one_target_creates_exactly_one_fact_and_redelivers_idempotently`）；repair 身份/证明索引与 R-B 标记不变。

## L. Crash / Recovery

UNKNOWN 不降级 NOT_APPLIED（TBV-025/PCV-027）；账本销毁报 VOLATILE_STATE_LOST（PCV-028）；R-B 部分提交与 D-C outbox 纪律保持；易失诚实性明确，无静默重放。

## M. Security Fact Separation（§9）

P27 七平面零改动；新增 `CapabilityFactPlane` 三平面与 `CapabilityFactTable`（空证据 PCV-027）；Issued⇏Consumed⇏Committed、TestOnly⇏AuthorityIssued 均有测试。

## N. Durable Admission Preflight（INV-P29-06）

`LocalDurablePrototypeAdmissionReview` 14 项、恒 PARTIAL、三个批准位恒 false；PCV-030 与 TBV-027 双守卫；20 字段/15 合同/12 资源约束与 emergency_ro 历史保持；无后端实施。

## O. Release API（§15）

- 编译负例 60 → 72 连续编号；verify.sh PASS，错误码全在白名单，无 E0432 环境错误；
- 运行时负例 harness `release_runtime_surface`（3）仅用公开 API 走完全链并断言 TestOnly 域与六态恢复。

## P. Test Gate

21 个 spec-check 门禁全 EXIT=0；gate-21 `capability-domain-consumption-closure`：模型错误 0、oracle 128/128、8 投影字节一致；四类篡改负例（期望码/生成器/golden/marker）全部失败关闭。

## Q. Independent Oracle

`tools/capability-domain-consumption-oracle.py`（stdlib，128 case，A14/B14/C16/D14/E14/F12/G12/H10/I12/J10），生成器名与 marker 被门禁固定；OCV 碰撞后登记 PCV 的决策记录在案。P18–P28 六份历史 corpus MD5 零变化。

## R. Compatibility / Readiness

PCV 纯新增；PAV/TBV 及更早十族不重编号；API 收紧与迁移对照见 `runtime-p29-compatibility.md`；允许十项模型声明、禁止九项生产声明；RELEASE_BLOCKED。

## S. Residual Risks

生产权威根/持久原子性/权威线性化/分布式单用途许可/外部精确一次/加密锚点仍 BLOCKED；T20 进程内任意代码执行不在模型防御内；fwq emergency_ro 为永久环境历史；permit/账本/target 索引均为易失内存。

## T. Next-phase Inputs

受限本地 durable 原型需独立授权（机器合同、专用分区、资源预算、崩溃/重启证据齐备后才可申请）；wire 冻结、跨进程信任根与生产 ACK 语义属后续阶段；P29 完成后立即停止，不自动进入 P30。

---

## 附：量化证据

| 项 | P28 基线 | P29 |
|---|---|---|
| 工作区测试通过 | 1799 | 1860（+61，0 failed/0 ignored） |
| 测试结果行 | 216 | 223 |
| runtime doctest | 8 | 8 |
| spec-check 门禁 | 20 | 21 |
| 独立 oracle case | 120 | 128（另历史六份不变） |
| release 编译负例 | 60 | 72 |
| 诊断族 | PAV-001..030 | PCV-001..032（OCV 保留） |
| 故障/威胁矩阵 | 28/20 | 28（17 字段）/20（7 字段） |
| 冻结计数 | 22/11/13/5，四计数 0 | 不变 |
