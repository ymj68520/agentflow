# runtime-transaction-integrity-recovery（P30 第 22 门禁投影）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN

## 目录内容

| 文件 | 说明 |
|---|---|
| `transaction-state-ownership.draft.json` | 17 个所有权入口与六个缺口闭包 |
| `protected-append-atomicity.draft.json` | 十阶段流水线与 TIV-001..008 |
| `commit-fact-integrity.draft.json` | 工作集六字段与 TIV-009..015 |
| `authority-revision-freshness.draft.json` | 密封当前修订与 TIV-016..021 |
| `recovery-lineage.draft.json` | 八态/四级证据与 TIV-022..028 |
| `fault-injection.draft.json` | 32 故障/20 威胁矩阵计数 |
| `storage-contract.draft.json` | 五类能力矩阵与 TIV-029..033 |
| `approval-readiness.draft.json` | 允许/禁止声明、词汇范围、RELEASE_BLOCKED |
| `transaction-integrity-recovery-oracle.json` | 独立 Python oracle 136 案例语料 |

## 复现

```bash
# 独立生成 oracle（stdlib，不读 Rust 输出）
python3 -I tools/transaction-integrity-recovery-oracle.py
# 重新生成投影
for k in transaction-state-ownership protected-append-atomicity commit-fact-integrity \
         authority-revision-freshness recovery-lineage fault-injection storage-contract \
         approval-readiness; do
  target/debug/spec-check transaction-integrity-recovery-closure export "$k" \
    > "$k.draft.json"
done
# 门禁（模型校验 + 136 oracle + 8 投影字节比对）
target/debug/spec-check transaction-integrity-recovery-closure
```

旧 P18–P29 草稿目录与 oracle 语料保持不变。
