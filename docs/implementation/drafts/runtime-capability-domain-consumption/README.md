# runtime-capability-domain-consumption（P29 第 21 门禁投影）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN

## 1. 目录内容

| 文件 | 来源 | 说明 |
|---|---|---|
| `capability-domain-consumption-oracle.json` | `tools/capability-domain-consumption-oracle.py`（Python stdlib 独立生成） | 128 个独立期望裁定（A–J 十组：14/14/16/14/14/12/12/10/12/10），全部 `freeze_eligibility=BLOCKED` |
| `capability-domain.draft.json` | `spec-check capability-domain-consumption-closure export …` | 能力域、密封类型、PCV-001..006 |
| `permit-provenance.draft.json` | 同上 | 来源/provenance、五字段密封绑定、PCV-007..012 |
| `operation-consumption.draft.json` | 同上 | 账本消费入口与八维校验、PCV-013..020 |
| `protected-entry-surfaces.draft.json` | 同上 | P29 受保护入口闭包与 28/20 矩阵计数 |
| `commit-target-freshness.draft.json` | 同上 | target 八字段钉绑、revalidate、幂等、PCV-021..025 |
| `permit-recovery.draft.json` | 同上 | 六态恢复词汇、PCV-026..029 |
| `durable-preflight.draft.json` | 同上 | 14 项准入审查、PARTIAL 裁定、PCV-030/TBV-027 |
| `approval-readiness.draft.json` | 同上 | 十项允许/九项禁止成熟度声明、PCV-031/032、OCV 冲突说明、RELEASE_BLOCKED |

## 2. 前缀登记

规范建议的 OCV 前缀经仓库审计确认已被 `af-spec::runtime_oracle`（OCV-001..008）占用；P29 按 §11 碰撞规则登记 **PCV（Permit/Capability Consumption Violation）**，OCV 保留不重编号。

## 3. 独立性与防篡改

- 期望裁定仅依据 P29 六条不变量与 PCV-001..032 词汇推导，不读取任何 Rust 输出；
- 生成器名称被门禁精确固定为 `capability-domain-consumption-oracle.py`；
- `status_markers` 缺项、出现 `GOLDEN_FROZEN`、生成器来源替换、`case_count != 128` 均导致 PCV-032 失败；
- 篡改负例（期望码、provenance、golden 标记、marker 缺失）在 `tests/capability_domain_consumption.rs` 中断言失败；
- 全部 case 为实验字节，不进入 wire/golden 规范。

## 4. 复现

```bash
python3 -I tools/capability-domain-consumption-oracle.py
cargo build --locked --offline -j 1 -p af-spec --bin spec-check
for k in capability-domain permit-provenance operation-consumption \
         protected-entry-surfaces commit-target-freshness permit-recovery \
         durable-preflight approval-readiness; do
  target/debug/spec-check capability-domain-consumption-closure export "$k" \
    > "docs/implementation/drafts/runtime-capability-domain-consumption/$k.draft.json"
done
target/debug/spec-check capability-domain-consumption-closure
```

## 5. 与历史草稿的关系

P18–P28 草稿目录、oracle 语料与投影字节保持不变；本目录 `previous_draft` 字段溯源 P28 `runtime-protected-append-binding-closure`。
