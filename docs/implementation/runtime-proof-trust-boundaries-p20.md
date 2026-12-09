# P20 可信头与提交证明的信任边界

> **文档编号**：AF-PROOF-TRUST-P20@1
> **日期**：2026-11-06
> **机器投影**：`trust-boundary.draft.json`、`cross-plane-proof.draft.json`
> **真实测试**：`tests/proof_trust.rs`（5）、oracle F 组（5）
> **纪律**：头引用证明历史一致性，commit witness 证明单次动作提交，两者不可互换。

## 1. 两类证明的分离（任务 §10.2）

| 维度 | TrustedHeadReference | AuditCommitWitness |
|---|---|---|
| 证明对象 | 一条 stream 的 head（digest+seq） | 一条动作绑定的提交记录 |
| 绑定 | stream、独立期望 head、reference version | action/intent/run/epoch/revision/generation |
| 可达级别 | 最高 TEST_REFERENCE_MATCHED | 最高 TEST_COMMIT_WITNESSED |
| 生产构造器 | authenticated/external_anchor 恒 AHV-013 | production_durable_witness 恒 PBV-013 |
| 互换 | 冒充 witness → PBV-019 | 不具备 head pinning 语义 |

`reject_head_as_commit_witness(true)` 固定 PBV-019；矩阵 P20-F13 与 oracle TRUST-01 钉住该边界。

## 2. Reference 生命周期（任务 §10.1）

- `new_test_reference` 仍要求独立期望 head（seq≠0、digest 非空、固定 provenance）；
- 新增 `check_current(current_reference_version)`：版本过期/冲突 → AHV-012；
- 新增 `verify_stream_at(stream, version)`：先版本后链比对，旧 reference 复用于新 segment
  直接拒绝；
- stream 绑定错误、seq/digest 不符仍为 AHV-012，链自洽失败为 AUV-005。

## 3. 攻击场景覆盖（任务 §10.3）

| 场景 | 结果 |
|---|---|
| 错误 stream 的 reference | AHV-012（TRUST-03） |
| reference 过期/版本冲突 | AHV-012（TRUST-02） |
| 旧 reference 钉到增长后的 stream | AHV-012 |
| 仅链自洽却声称 authenticated head | AHV-013（TRUST-05） |
| authenticated/external 构造 | AHV-013（TRUST-04） |
| 整链+本地 reference 同时被改写 | `TRUST_BOUNDARY`：内部哈希无法检测 |
| 以 head 替代 commit witness | PBV-019（TRUST-01） |
| 以 commit witness 声称外部 anchor | 无构造路径，PBV-013/AHV-013 |

## 4. 五级头保证保持不变

`CHAIN_SELF_CONSISTENT → TEST_REFERENCE_PINNED → TEST_REFERENCE_MATCHED →
AUTHENTICATED_HEAD_VERIFIED → EXTERNALLY_ANCHORED_HEAD_VERIFIED`，
后两级无构造器，`evaluate_unpinned` 对超纲声称返回 AHV-013。

## 5. 跨平面禁令（任务 §9.3）

proof/witness 均不能：签发 EffectGrant、扩大 DelegationGrant、创建 journal fact、
跳过 fence、清除 RecoveryBlock、关闭 Incident、驱动 Reducer（AUV-017 守卫保留）、
合成 workflow failure（AUV-016 守卫保留）。`AuditSeq` 仍无 journal seq 转换
（release probe E0605）。
