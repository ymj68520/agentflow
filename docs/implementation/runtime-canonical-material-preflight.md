# Runtime Canonical Material Preflight（P13）

> **文档编号**：AF-CANONICAL-PREFLIGHT-P13@1
> **日期**：2026-11-05
> **状态**：**EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN**
> 机器投影：`docs/implementation/drafts/runtime-canonical-material/preflight.draft.json`
> 独立 Oracle：`draft-encoding-oracle.json`（Python stdlib 独立生成）+
> `tools/draft-canonical-oracle.py`。CLI：`spec-check canonical-material`。

## 1. C10/C11 阻断细分（任务 §3）

P12 的 C10（Canonical Encoding）拆为 8 个子问题 **C10-01..C10-08**：
MachineType / RecordShape / VariantTagCase / OptionalNullMissing / CollectionOrdering /
CanonicalByteEncoding / VersionTag / UnknownFieldPolicy。

C11（Identity/Digest）拆为 7 个子问题 **C11-01..C11-07**：
DigestParticipation / MaterialOrdering / DigestDomain / IdentityDerivation /
DerivedIdNamespace / PayloadVsDedupeMaterial / SemanticVsOperationalBoundary。

每个字段记录 `source → constraint → evidence_level → unresolved_choice → affected_contract →
test → decision_required`（见投影 `sub_issues`）。实现观察到的编码形式不使任何子问题转为 CONFIRMED。

## 2. 编码参与矩阵（15 字段 × 7 轴，三态）

七轴：REPLAY / PAYLOAD_DIGEST / EVENT_KEY_DEDUPE / RECORD_IDENTITY /
WRITER_ASSIGNMENT / OPERATIONAL_METADATA / SCHEMA_VERSION_GOVERNED，取值
INCLUDED / EXCLUDED / **UNDECIDED**。实测计数（CLI 输出）：

| 轴 | INCLUDED | EXCLUDED | UNDECIDED |
|---|---|---|---|
| REPLAY | 13 | 0 | 2（logical_time/committed_at） |
| PAYLOAD_DIGEST | 3 | 3 | 9 |
| EVENT_KEY_DEDUPE | 2 | 11 | 2 |
| RECORD_IDENTITY | 4 | 11 | 0 |
| WRITER_ASSIGNMENT | 4 | 11 | 0 |
| OPERATIONAL_METADATA | 1 | 12 | 2 |
| SCHEMA_VERSION_GOVERNED | 4 | 0 | 11 |

`logical_time`/`committed_at` 在 PAYLOAD_DIGEST 轴保持 UNDECIDED——不因为名字像时间戳就决定 HashV1 输入。

## 3. 三个独立编码对象（任务 §5.1）

1. **External Candidate Material**：外部未接受信息；canonical-only 四字段（event_id/journal_seq/
   logical_time/committed_at）由 AM-1..AM-4 禁止 candidate 携带（DCV-012）。
2. **Committed Journal Envelope**：接受后的完整 15 字段事实，wire shape 待 ND-03。
3. **Event Payload Canonical Material**：正式 payload digest 的输入，当前仅 event_type/payload
   内部参与，canonical bytes 待 ND-04/ND-09。
三者字段集与编码均不假设相同；Candidate/Canonical 混用触发 EPV-010。

## 4. 可执行实验编码（任务 §6）

`encode_experimental` 仅接受显式声明的 `ExperimentalDraftShape`（version 固定
`experimental-draft/1`），字段必须是 ACE1 原语（bool/int32/uint32/int64/uint64/string/bytes）：

- 复用冻结 ACE1 规则（record 按 NFC 键 UTF-8 字节序、数字为 canonical text、bytes 为 unpadded
  base64url、Option tagged object），不实现第二套生产 encoder；
- 未知版本 EPV-005、重复字段 EPV-004、复合/未知 shape token EPV-003、非规范整数（leading zero/-0）
  EPV-009、JSON number 伪装 canonical text EPV-006；
- 不完整 schema 返回 DRAFT_ENCODING_BLOCKED 并列缺口，禁止 placeholder/Any/默认 null/删字段/Debug 格式。

## 5. 独立跨实现实证（任务 §7）

Python `tools/draft-canonical-oracle.py`（仅 stdlib，独立实现 ACE1 原语编码与 hashlib HashV1）
生成 9 个 case（5 正 4 负）+ 3 个 domain probe，共 **12 个 Rust verdict 全部通过**：

- 正向：字段重排、NFC、机器数字文本、base64url、Option tagged 文本；
- 负向：版本不符、重复字段、非原语 shape、leading-zero 整数，分别映射稳定 EPV code；
- 每个 expected vector 携带完整 provenance（input/draft version/ACE1 source/shape source/
  generator/version/reviewer/freeze eligibility），不是布尔标志；
- 篡改 expected 字节、删除 status marker、伪造 Rust 生成器 provenance 均被 Runner 拒绝；
- 这些字节只存在于未注册 draft 区，**不计入 Runtime Wire Golden**。

## 6. 与 Readiness 的隔离

实验编码全部通过也不改变 P10 结论：`spec-check canonical-material` 要求聚合仍为
RELEASE_BLOCKED、MACHINE_REGISTERED=0。FIELD_CLOSED=0 的 P12 结论保持，实验成功仅证明
ACE1 基础规则在候选子结构上可跨实现复现。
