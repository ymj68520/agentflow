# P28 完整绑定提交前校验（INV-P28-02，PAV-014..020）

> INTERNAL DRAFT。源码：`commit_binding.rs`、`precommit_gate.rs`、`witness.rs`。

## 1. Encoding Validation ≠ Authorization Binding（规范 §4.1）

- **Encoding**：版本合法、字节合法、256-bit commitment 长度、小写十六进制、字段边界无歧义——由 strict parser 保证；
- **Authorization Binding**：commitment 确由当前 binding 计算、record core 对应真实活记录、action/intent/run/epoch 相符、append identity 相符、stream/seq/head 符合当前上下文、操作类别与 proof/witness 适用范围正确。

P27 的缺口：格式合法 V2 key（属于 binding B）可在声明 binding A 的提交中通过 `commit_in_model`，因为该入口只做 parser 检查。

## 2. 两级密封类型

1. `VerifiedPreCommitRecord`（P27 保留）：提交前 canonical 材料验证；
2. **`VerifiedCommitTarget`（P28 新增）**：把 verified 材料绑定到**具体活记录**——校验记录存在、key 相等、类别相等、记录指纹（类型+evidence 身份+narrative+key 的确定性哈希）一致、binding commitment 重算一致、stream/seq 一致。验证对象因此不能跨记录重用（PAV-017）。

## 3. 单一受保护提交门

- `TestCommitAuthority::commit_in_model` 对受保护类别直接拒绝（PAV-023），通用类别行为不变；
- 受保护记录唯一事实入口 `commit_authorization_record(stream, request, &VerifiedCommitTarget)`；
- 非法材料在 `MODEL_COMMIT_FACT_CREATED` 之前被拒：无 fact、无 witness、无 admission、无 action start、历史不被修改。

## 4. 反例（规范 §4.2）

合法 V2 编码但 commitment 属于 binding B → `CommitmentBindingMismatch`（PAV-015）；action/intent/run/epoch/append identity/record core/stream/head 改变分别由 PAV-015/016/018/020 覆盖；verified 对象跨记录 → PAV-017；legacy 截断 → PAV-019。

## 5. 证据

`full_binding_commit.rs` 6 项；P28-F14..F20、T08..T11；witness 第二道 parser 门保留为独立复核层。
