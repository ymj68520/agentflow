# Run/Epoch Baseline、Migration、Takeover 与恢复边界（P17）

> **文档编号**：AF-EPOCH-REPLAY-P17@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-lockgraph-preflight/baseline-replay.draft.json`
> **证据上限**：MODEL_VERIFIED / INVARIANT_VERIFIED——无 Durable Backend，不宣称 DURABLE/DISTRIBUTED/PRODUCTION_VERIFIED。

## 1. Pinned Baseline 绑定（任务 §9.1，v6 §24.3/§24.4）

内部模型 `EpochVersionBinding`（run_id、execution_epoch、三层版本、baseline_reference）：

- Family Version 必须来自显式钉扎 baseline；`mutable-latest` 与 `*/latest` 引用被 LEV-010 拒绝；
- replay binding 与 epoch baseline 逐字段不一致被 LEV-009 拒绝（`reject_baseline_binding_mismatch`）；
- 既有 Run 不随 Deployment mutable pointer 漂移（v6 §24.3），模型中 baseline_reference 不可变；
- Payload 版本只解释对应 Event Type，不兼编码另两层。

## 2. Migration 不变量（任务 §9.2）

`simulate_migration(Epoch N → MigrationApplied → Epoch N+1)` 可执行：

1. 新 epoch 引用新的合法语义基线，epoch 严格 +1，run_id 不变（否则 LEV-012）；
2. 旧 epoch 的历史 Journal 仍按旧 binding 解码——`old_history_rewritten` 恒 false；
3. 不允许静默重写旧事件；新 baseline 不能用 mutable-latest（LEV-010）；
4. Migration 激活由 Canonical Fact（MigrationApplied Journal Event）决定，物理 Owner Takeover 不自动生效；
5. MigrationApplied 正式 payload 机器字段未闭包，本轮仅 P4/P5 内部模型不变量实验，**不宣称正式 Migration Wire Conformance**；
6. Unknown Migration Payload Schema 保持阻断（恢复表 R3/R5 硬失败路径）。

## 3. Owner Takeover（任务 §9.3，v6 §24.18）

`simulate_owner_takeover`：owner generation 单调递增（否则 LEV-011），恢复出的 VersionBinding 与
takeover 前逐字段相等。八步剧本在模型层可追踪：旧 owner 钉扎 binding → 事实提交 → takeover →
新 owner 恢复旧 Run/Epoch → 校验历史 binding → 不得用 Region/Worker 当前配置替换 schema →
未知版本 fail-closed → upcaster 路径必须显式。P9 的 OwnerGeneration（af-durability `RunOwnerGeneration`）
与 ExecutionEpoch 继续分离：takeover 改 generation，不改 epoch。

## 4. 恢复决策表 R1-R10（任务 §10.1）

| 场景 | 判定 | 要点 |
|---|---|---|
| R1 合法 checkpoint + journal tail | REPLAY_PROCEED | 钉扎组合可解析 |
| R2 未知 checkpoint schema 版本 | CHECKPOINT_REJECTED_FALLBACK | 拒缓存，从 canonical journal 重建 |
| R3 未知 journal event 版本 | HARD_FAIL | 不可跳过未知事实 |
| R4 checkpoint 合法但 baseline 不匹配 | CHECKPOINT_REJECTED | 可解码但属错误基线 |
| R5 旧 payload 需 upcaster 但未注册 | HARD_FAIL | 禁止静默转换 |
| R6 显式合法候选 upcaster 引用 | UPCAST_PATH_ENTERED | 受控路径，不虚构 Upcaster Registry |
| R7 takeover 后恢复 | REPLAY_PROCEED | binding 不变 |
| R8 migration 前后不同 epoch baseline | EPOCH_ISOLATED_REPLAY | 各 epoch 解释各自历史 |
| R9 版本上下文缺失 | MISSING_CONTEXT_REJECTED | 不用最新兼容版本补齐 |
| R10 版本上下文冲突 | CONFLICT_REJECTED | 不任选一个 |

Canonical Journal + Normative Reducer > Checkpoint 的优先级保持；checkpoint 可回退、journal 不可绕过。

## 5. 跨合同检查 CC17-01..16

16 项中 15 项 PASS；CC17-05（family version 可信 baseline 来源）为
BLOCKED_MISSING_MACHINE_CONTRACT——正式 RunManifest/ExecutionEpochManifest AFIDL 未物化，
返回类型化阻断而非自造机器类型。
