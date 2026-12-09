# P29 Permit 来源与 Proveenance（runtime-permit-source-provenance）

> INTERNAL DRAFT。OCV 前缀已被 `af-spec` 的 oracle 校验族占用，P29 按规范 §11 规则登记 PCV。

## 1. 来源与差距

P28 在签发时密封了 permit 绑定，但消费点不重新解析来源：TEST_ONLY permit 可在没有活 registry 的情况下被使用，republish 后的陈旧 permit 仍可通过追加。审计 GAP-3 将其确认为真实可执行缺口。

## 2. 实现

- `ProtectedOperationContext::for_test_model` 构造时即调用 `registry.resolve_current(handle)`：外来源映射 TBV-006→PCV-007，陈旧 handle 映射 TBV-005→PCV-008，store 绑定缺失映射 TBV-010→PCV-012。
- `for_authority_issued` 上下文仅 pub(crate) 可构造，携带状态所有者当前修订；外部调用方无法伪造权威上下文（probe #66 E0624）。
- permit 绑定新增第五字段 `record_binding`（材料指纹）；`ProtectedPermitProvenance::as_str()` 提供稳定机器标记。
- 三类 issuer（repair/correction/pre-action）保持 pub(crate)，外部唯一公开工厂 `for_test_with_handle` 永久带 TestOnlyHandle provenance。
- `resolve_domain` 强制：TestOnlyHandle permit 必须配活 registry，AuthorityIssued permit 不能借测试上下文（PCV-005）。

## 3. 测试与证据

- `capability_domain::foreign_registry_handle_fails_closed`（PCV-007）、`stale_handle_fails_after_republish`（PCV-008）。
- `rebind_matrix::ob14_revoked_snapshot_makes_the_handle_stale`（PCV-008）。
- `protected_permit`：来源可观察、不可混淆、provenance 标记端到端保留。
- 128-case oracle B 组 14 case；矩阵 F07-F12 逐码登记。

## 4. 剩余阻断

撤销传播仅在单进程 registry 内有效；跨进程/持久撤销未实现；来源字符串为草案词汇，未冻结为 wire 字段。
