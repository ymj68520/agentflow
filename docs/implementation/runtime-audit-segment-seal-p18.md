# Segment Seal / Merkle Root 候选模型（P18）

> **文档编号**：AF-SEGMENT-SEAL-P18@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-audit-evidence/segment-seal.draft.json`
> **真实测试**：`af-audit-runtime/tests/segment_seal.rs`（6 测试）
> **纪律**：算法全部 INTERNAL DRAFT；无真实签名、无外部锚定，普通 SHA-256 不冒充签名。

## 1. 固定的 Merkle 实验算法（任务 §7.2）

| 规则 | 固定选择 |
|---|---|
| Leaf digest | `frame_hash("…/merkle-leaf/1-draft", record_digest_hex)` |
| Internal node | `hash_frames("…/merkle-node/1-draft", [left, right])`，左/右按索引升序 |
| 奇数叶 | 最后单节点**原样提升**，不复制 |
| 空 segment | 专用 empty root（`merkle-empty/1-draft`） |
| Range | start_seq..=end_seq 连续，digest 数必须等于范围长度 |
| Previous segment | 首段绑定 stream genesis，后续绑定前段 root |

根对 leaf 顺序敏感（重排即变根），对同一材料确定性可重复。

## 2. Segment 负例（任务 §7.3，均有测试）

- leaf 替换/删除/重排 → root 不验证（AUV-010）；
- range 不连续或 count 不匹配 → AUV-009；
- previous segment 错误 → AUV-005；
- proof 路径错误/索引越界 → AUV-010；
- 跨 stream 混淆由 stream 身份绑定与 genesis 差异阻止。

`MerkleProofCandidate::for_leaf` 生成包含侧标记（sibling 在左/右）的包含证明，
`verify()` 自叶向上重算并与 expected root 比较；奇数提升节点不产生伪 sibling。

## 3. Signature / External Anchor 边界（任务 §7.4）

`SegmentSealCandidate::draft` 固定：

- `signature_status = SIGNATURE_NOT_IMPLEMENTED`；
- `external_anchor_status = EXTERNAL_ANCHOR_NOT_AVAILABLE`；
- 无 test anchor 时验证层级为 SEGMENT_SEAL_VERIFICATION；
- `with_test_anchor("lab")` 显式打 `TEST_ONLY_TRUST_ANCHOR:` 前缀，层级升至 TRUSTED_HEAD_VERIFICATION；
  移除锚后证明能力相应下降（测试验证该降级）；
- `EXTERNAL_ANCHOR_VERIFIED` 声称在任何现有层级都被 AUV-008 拒绝。

## 4. 与正式规范的隔离

本 Merkle 规则不伪称 ACE1/AFIDL Audit Wire；segment 对象不进入 `spec/idl/**`，
不新增 digest domain，不产生外部可验证承诺。正式签名服务、WORM 存储与外部 anchor 接入均属后续授权范围。
