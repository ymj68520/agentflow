# runtime-release-transaction-authority（P31 第 23 门禁投影）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN

## 阶段状态

P31 内部开发，RELEASE_BLOCKED。本目录承载第 23 个 spec-check
（`release-transaction-authority-closure`）的独立 oracle 语料；投影字节比对与
Rust runner 是该门禁的待落地组成部分，未完成前不得宣称 23/23。

## 目录内容

| 文件 | 说明 | 状态 |
|---|---|---|
| `release-transaction-authority-oracle.json` | 独立 Python oracle，A–J 共 144 案例，12 类篡改负例，全部 `freeze_eligibility=BLOCKED` | 已生成 |
| `release-entry-surfaces.draft.json` | 全部受保护成功入口与处置（P31 §3 inventory） | 待第 23 门禁 export |
| `single-publication.draft.json` | `ProtectedAppendState` 单一聚合发布与 LIV-001..008 | 待第 23 门禁 export |
| `witness-authority.draft.json` | 统一 Witness 守卫、PBV-022、LIV-009..015 | 待第 23 门禁 export |
| `commit-freshness.draft.json` | 最终提交新鲜度围栏与 LIV-016..022 | 待第 23 门禁 export |
| `transaction-identity.draft.json` | 事务身份/幂等/冲突与 LIV-023..028 | 待第 23 门禁 export |
| `recovery-lineage.draft.json` | 恢复血缘八态与禁止推断链 | 待第 23 门禁 export |
| `durable-admission.draft.json` | 存储合同与本地 Durable 原型准入（PARTIAL） | 待第 23 门禁 export |
| `approval-readiness.draft.json` | 允许/禁止声明、LIV 词汇范围、RELEASE_BLOCKED、治理四计数为 0 | 待第 23 门禁 export |

## 复现

```bash
# 独立生成 oracle（仅标准库，python3 -I 隔离，不读任何 Rust 输出）
python3 -I tools/release-transaction-authority-oracle.py
# 第 23 门禁落地后（Rust facade + projection + runner）：
#   target/debug/spec-check release-transaction-authority-closure export "<kind>" \
#     > "<kind>.draft.json"
#   target/debug/spec-check release-transaction-authority-closure
```

## 独立性与篡改纪律

- Python Expected 仅由 INV-P31-01..06 与既有诊断词汇推导，不 import、不读取
  `af-spec` / `af-audit-runtime`。
- 运行时拒绝沿用真实 Rust 路径实际发出的码：聚合 append 驱动 TIV-001..008、
  统一 witness 守卫新增 PBV-022（保护发行者仍为 TIV-013）、最终新鲜度围栏映射
  TIV-017、持久性过度声明 FTV-020/TIV-029..036；LIV-001..036 是 af-spec
  校验器对同一线性化条件的词汇。
- 旧 P18–P30 草稿目录与 oracle 语料保持不变；本目录不出现 GOLDEN_FROZEN。
