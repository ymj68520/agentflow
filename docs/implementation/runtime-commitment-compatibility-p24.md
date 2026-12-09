# P24 Commitment 编码兼容性（INV-P24-03）

> **文档编号**：AF-COMMITMENT-COMPAT-P24@1
> **日期**：2026-11-07
> **机器投影**：`commitment-compatibility.draft.json`
> **真实测试**：`tests/commitment_compatibility.rs`（12 测试）
> **纪律**：生成器与解析器必须在同一合法输入域上一致；不引入 V3。

## 1. P23 解析器缺陷（源码确认）

P23 的 `parse_bound_v2_key` 对 strip 前缀后的剩余部分使用
`split(':').collect()` 并要求恰好两段。但
`PreCommitActionBinding::bound_idempotency_key()` 允许 append identity
包含冒号，于是生成器能产出、解析器却以 SAV-016 拒绝的 key 真实存在：

```text
bound-v2:append:part:<64-hex>   →  P23: SAV-016（错误），P24: 合法
```

## 2. P24 解析规则（末分隔符边界）

1. 首尾空白 → SAV-016；
2. 精确 legacy 前缀 `bound:` → SAV-018；
3. 非 `bound-v2` 前缀（如 `bound-v9`）→ SAV-017；
4. `bound-v2` 前缀出现次数必须为 1（版本号嵌套/重复前缀 → SAV-016）；
5. strip `bound-v2:` 后以 **`rsplit_once(':')`** 切出 append identity 与 digest；
6. append identity 合法域：1..=256 字节、全部落在 ASCII 0x21..=0x7E
   （可含内部冒号，禁止空格/控制字符/非 ASCII）；
7. digest 必须恰好 64 个小写 hex 字符，否则 SAV-016。

固定宽度的尾部 digest 让该解析在合法域内无歧义，因此 **V3 长度前缀编码
没有引入**，`BOUND_COMMITMENT_V3_DRAFT` 不存在；投影中记录该决策与理由。

## 3. Round-trip 性质

对所有合法 key：

```text
parse(key).canonical_string() == key
encode(decode(key)) == key
```

测试覆盖 `append`、`append:part`、`append:part:subpart:leaf`、256 字节边界、
257 字节拒绝、非 ASCII、空 identity、空白、大小写、错误长度、非法 hex、
重复前缀、版本嵌套、unknown/legacy 版本，以及带冒号 identity 的真实
`verify_committed_binding` 提交记录。

## 4. 历史稳定性

P23 corpus 与既有投影使用的 append identity 均无内部冒号，新规则对它们的
判定完全不变；P18–P23 投影字节保持。SAV-016/017/018 代码不复用、不重编号；
AEV-012（歧义）/AEV-013（round-trip）/AEV-014（legacy 升级）作为守卫词汇
供校验器与独立 oracle 使用。
