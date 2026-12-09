# AuditStream / AuditSeq 与 Tamper-evident Hash Chain（P18）

> **文档编号**：AF-AUDIT-STREAM-P18@1
> **日期**：2026-11-06
> **机器投影**：`audit-stream.draft.json`、`integrity-chain.draft.json`
> **真实测试**：`af-audit-runtime/tests/audit_stream.rs`（8）、`integrity_chain.rs`（10）
> **纪律**：全部 INTERNAL / NON-WIRE / NOT-FROZEN；普通 SHA-256 不是 HashV1、不是签名。

## 1. Stream Identity 与 AuditSeq（任务 §5）

`AuditStreamKey { security_boundary, audit_category, retention_class }` 按 v6 §24.20 三维分区。
`AuditSeq` 是每 stream 独立 newtype，从 1 连续：

- 无平台全局 AuditSeq、无跨 stream 强制 total order（`AuditStreams` 容器不提供排序 API）；
- AuditSeq 与 JournalSeq 是不同类型，无转换路径（AUV-003 词汇保留）；
- 不同 stream 的 genesis digest 由 stream identity 决定，digest 不可跨链复用（测试断言）。

## 2. Append 十条规则（任务 §5.3）与 CAS

`AuditStream::append(expected_head, writer, core)` 执行：stream 身份 → expected-head compare-and-set
（stale writer 拒绝，AUV-005）→ 连续 seq → record core 校验 → previous digest 链接 → evidence reference
校验（空引用 AUV-002）→ 幂等键处理：

- 同键同材料：返回既有记录，不产生第二条（redelivery 幂等）；
- 同键异材料：AUV-005 冲突，禁止 last-write-wins；
- 并发由确定性 staged/CAS 模型线性化，无 sleep/随机竞态。

## 3. Draft Hash Chain（任务 §6）

- 类型隔离：`DraftAuditDigest`（无 domain 的普通 SHA-256）与注册 digest 类 `DigestClass::RegisteredHashV1`
  不能互换；注册域声称被 AUV-007 拒绝；14 个正式 HashV1 domain 零修改。
- 分帧：`tag || u32-be(len) || bytes`，多帧各自长度前缀，消除邻接字段歧义（测试 `framed_material` 反例）。
- 链规则：record digest = H(framed(core + envelope + previous_record_digest))；
  genesis = H(stream identity)，跨 stream 必然不同。

## 4. Chain Invariants 与篡改检测（任务 §6.3/§6.4）

| 篡改 | 检测结果 | 测试 |
|---|---|---|
| 字段 mutation | AUV-006 digest 不匹配 | tamper_record_narrative |
| 中间删除 | AUV-005 seq 断裂 | delete_record |
| 重排 | AUV-005 | swap_records |
| previous digest 篡改 | AUV-005 | tamper_previous_digest |
| genesis 替换 | AUV-005 | foreign genesis 注入 |
| 末条截断 + 可信旧 head | head 不一致（AUV-008 边界） | truncation_with_trusted_head |

四级验证层级：CHAIN_INTERNAL_CONSISTENCY / TRUSTED_HEAD_VERIFICATION / SEGMENT_SEAL_VERIFICATION /
EXTERNAL_ANCHOR_VERIFICATION。**只有内部链时，整链重写后重算所有链接无法被链自身检测**——该限制以
`UNVERIFIED_WITHOUT_TRUSTED_ANCHOR` 常量和 AUV-008 守卫显式记录，禁止 TAMPER_PROOF / ALL_DELETIONS_DETECTABLE 声称。

## 5. 故障注入纪律

篡改只能经 `fault_injection` 模块（`#[doc(hidden)]` 测试支持接口，确定性、无 unsafe/网络/sleep）进入；
生产路径上 record 构造后不可变，`records_mut_for_fault_injection` 不被任何非测试代码调用。
