# P25 Commitment 生产/解析闭包（INV-P25-03）

> **文档编号**：AF-COMMITMENT-PRODUCER-P25@1
> **日期**：2026-11-07
> **机器投影**：`commitment-producer.draft.json`
> **真实测试**：`tests/commitment_producer.rs`（7 测试）、第 17 门禁 E/F 组
> **纪律**：单一合法域规则同时约束生产器与解析器，非法材料不进入可授权记录。

## 1. P24 遗留边界

P24 解析器已强制合法域，但 `PreCommitActionBinding::new` 接受任意 String，
`bound_idempotency_key()` 因此仍可产出解析器拒绝的 key（非 ASCII、超长、
空白）。生产端没有构造期校验。

## 2. 密封类型

- `ValidatedAppendIdentity(String)`：私有字段，唯一入口
  `new() -> Result<_, FTV-016>`，规则直接复用
  `commitment_canonical::is_legal_append_identity`（ASCII 0x21..=0x7E、
  1..=256 字节、内部冒号合法），生产器与解析器不存在两套规则。
- `CanonicalBoundCommitmentKey`：仅接受已验证 identity 与恰好 64 位小写
  hex digest（FTV-018）；`encode` 内部立即回解析验证，保证
  `parse(encode(x)) == x`，域不一致即 FTV-017。
- `PreCommitActionBinding::canonical_idempotency_key(&ValidatedAppendIdentity)`
  提供不可产出非法 key 的绑定路径。

## 3. 必测输入（spec §7.6）

普通 ASCII、内部/多重/首/末冒号、256 边界、257 拒绝、空 identity、前后
空白、控制字符、非 ASCII、非规范 hex、摘要长度不足/过长、重复前缀、
unknown version、legacy truncated、同 binding 幂等重投递、不同 binding
复用 append identity——均由 `commitment_producer` 与 P24
`commitment_compatibility` 套件覆盖。

## 4. 端到端路径

```text
Binding Constructed → Append Identity Validated → Canonical Key Encoded
→ Audit Record Committed in Model → Canonical Key Parsed
→ Committed Binding Verified → Bound Witness Issued
```

测试 `e2e_construct_encode_commit_parse_verify_path` 断言提交记录的
idempotency key 与 canonical key 字节一致，且 `verify_committed_binding`
通过。非法输入在编码前被拒，不依赖 unwrap、字符替换、自动截断或大小写转换。

## 5. 历史兼容

P21 truncated key 仍只读不可授权（SAV-018/FTV-019）；P22 full-width V2 与
P24 末分隔符修正保持；P18–P24 历史投影零改写。Draft encoding 未变更，
因此无 V3、无 AFIDL/ABI 分配；未来任何编码变更必须显式版本化并附兼容性分析。
