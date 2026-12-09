# Runtime Audit Hardening Drafts (P19)

> **状态：NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN**
> 日期：2026-11-06
> 本目录是 P18 `runtime-audit-evidence` 的硬化后继；P18 八份字节钉死投影继续由 `audit-evidence` 门禁校验，本目录不静默覆盖旧制品（§19.1 previous_draft 字段保留溯源）。
> 全部材料仍为内部模型证据：无生产 Durable Backend、无签名/External Anchor、无正式 AFIDL/ABI/domain 变更。

| 文件 | schema / 生成器 | 内容 |
|---|---|---|
| `api-surface.draft.json` | `agentflow.internal.hardening-api-surface/1-draft`；`spec-check audit-hardening export api-surface` | Release 可达/不可达 API 清单；故障注入 `#[cfg(test)]` 私有模块、纯验证器策略 B、compile-fail 证据指针 |
| `evidence-resolution.draft.json` | `…hardening-evidence-resolution/1-draft`；`… export evidence-resolution` | 四级证据状态、权威阈值、自证摘要边界、TEST_ONLY Authority Snapshot |
| `action-state-machine.draft.json` | `…hardening-action-state/1-draft`；`… export action-state-machine` | 12 动作状态、Audit Append Identity vs Protected Action Identity 分离、双门禁、模型去重 vs 外部 exactly-once |
| `crash-safety.draft.json` | `…hardening-crash-safety/1-draft`；`… export crash-safety` | P19-F01..F16 故障矩阵（11 属性，含 test/oracle 双映射），无外部效果 |
| `trusted-head.draft.json` | `…hardening-trusted-head/1-draft`；`… export trusted-head` | 五级 head 保证、TrustedHeadReference 独立 expected head、不可达的 authenticated/external 构造器、信任边界 |
| `authority-hardening.draft.json` | `…hardening-authority/1-draft`；`… export authority-hardening` | Hold 四级状态、七字段 credential、字符串即授权拒绝、repair 权威证据要求 |
| `incident-boundary.draft.json` | `…hardening-incident-boundary/1-draft`；`… export incident-boundary` | Incident cause 三级、六平面保持、STILL_UNKNOWN 不可由审计路径改写 |
| `approval-readiness.draft.json` | `…hardening-approval-readiness/1-draft`；`… export approval-readiness` | 5 个允许声称 vs 6 个禁止声称、RELEASE_BLOCKED、零成熟度计数 |
| `audit-hardening-oracle.json` | `…audit-hardening-oracle/1-draft`；**独立 Python** `tools/audit-hardening-oracle.py`（stdlib） | 36 case（实验 A-G），freeze_eligibility 全 BLOCKED |

## P19 关键硬化结论

1. **编译期隔离**：`fault_injection` 模块整体 `#[cfg(test)]`，`records_mut_internal` 同步 test-gated；release 依赖方无法命名危险路径。
   证据有三层：crate 内 3 个 `compile_fail` doctest、`tests/` 策略 B 纯验证器测试、`tools/release-probe/verify.sh`
   （allowed 构建成功；denied 以 E0603/E0624/E0599/E0605 失败，脚本断言失败性质而非笼统失败）。
2. **权威不能自证**：自算 digest 最高只到 `DIGEST_SELF_CONSISTENT`；`SnapshotEvidenceResolver` 必须解析到注册权威对象并通过
   run/epoch/scope/版本/吊销检查才能达到 `AUTHORITY_AND_CONTEXT_VERIFIED`（AHV-003/004/005/006/007）。
3. **两类幂等身份分离**：Audit Append Identity 去重审计记录，`ProtectedActionIdentity`（action_id 稳定、delivery_id 随重投递变化）
   跟踪逻辑动作；混用触发 AHV-008；UNKNOWN 禁止盲目重试（AHV-009）；模型只声明 `MODEL_ACTION_DEDUPLICATION_VERIFIED`。
4. **Trusted Head 独立参考**：字符串 label 升级路径（`with_test_anchor`）已删除，替换为含独立 expected head digest/seq/provenance/version
   的 `TrustedHeadReference`；authenticated/external 构造器恒返回 AHV-013，`EXTERNALLY_ANCHORED_HEAD_VERIFIED` 不可达。
5. **Legal Hold 去字符串化**：`place_hold/release_hold` 必须出示经 `LegalHoldAuthorityResolver` 注册的七字段 `HoldAuthorityCredential`，
   未注册/跨 scope 凭据被 AUV-015 拒绝；repair 只接受 authority-sufficient 证据（AHV-016）。
6. **Incident cause 三级**：格式合法 digest 不确认根因；`verify_cause` 要求权威解析结论，否则保持 UNVERIFIED。
7. P18 全部既有投影、P17 `PATCH_PARTIAL`/`WIRE_LOCATION_UNDECIDED` 与十一个既有门禁零回归；
   词汇 22/11/13/5、14 digest domain、775 ABI 全部冻结。
