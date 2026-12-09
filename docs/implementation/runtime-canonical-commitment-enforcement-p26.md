# P26 Canonical Commitment 强制闭包（INV-P26-03）

> **文档编号**：AF-CANONICAL-COMMITMENT-P26@1
> **日期**：2026-11-09
> **机器投影**：`canonical-commitment-enforcement.draft.json`
> **真实测试**：`tests/commitment_enforcement.rs`（3）、`tests/commitment_producer.rs`、`tests/commitment_compatibility.rs`
> **纪律**：不存在可绕过 Canonical Commitment Validation 而提交新授权记录的路径。

## 1. P25 旁路（源码事实）

`bound_record_core` 直接使用 `binding.bound_idempotency_key()`（原始 String 生成器），
而 `PreCommitActionBinding::new` 接受任意 String append identity，因此可生成严格
parser 拒绝的 key；`canonical_idempotency_key` 只是调用方自愿选择，非强制。

## 2. 生产侧强制

新增 `bound_record_core_canonical(binding, &ValidatedAppendIdentity, ...)`：

- 接受密封 `ValidatedAppendIdentity`，raw `&str` 无法满足类型（probe E0308 验证）；
- 内部经 `canonical_idempotency_key` 产出 `CanonicalBoundCommitmentKey`，构造即
  round-trip；非法 identity 在编码前以 FTV-016 拒绝（P26 runner 映射 ECV-016）。
- 旧 `bound_record_core` 保留但文档标注仅用于历史读取/兼容诊断，不应用于新授权记录。

## 3. Witness 端到端闭包

`TestCommitAuthority::issue_bound_test_witness` 在 `verify_committed_binding` 之后
新增 `parse_bound_v2_key` 强制门：record 的 idempotency_key 若无法通过严格 parser，
返回携带 ECV-019 的 `PostCommitRebinding`，不签发 witness、不产生 commit fact。
完整链路 Raw Input → ValidatedIdentity → CanonicalKey → Binding → Record →
Commit Fact → Parser → Verify → Witness → Admission 由
`commitment_enforcement.rs` 端到端固定。

## 4. 历史兼容与边界

- P21 truncated key 仍被 `verify_committed_binding` 拒绝（CPC-003/ECV-017），
  unknown 版本 ECV-018，仅可历史读取；
- 含非 ASCII/空白/超长 identity 的自洽 record 在 witness 门被 ECV-019 拦截，
  测试断言无 fact 提交；
- V3 仍无独立证据支持，不引入；P18–P25 corpus 与投影字节保持，FTV 码继续由
  P25 门禁使用，ECV 是 P26 闭包词汇，二者通过 runner 显式映射而非改动模型错误类型。
