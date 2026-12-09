# P29 TEST_ONLY 能力域隔离（runtime-test-capability-domain）

> INTERNAL DRAFT。证据级别 MODEL_VERIFIED，单进程内存模型；不构成生产权威、durable backend 或 wire 词汇。

## 1. 来源与差距

P28 允许外部依赖方完整运行 TEST_ONLY 注册表→handle→permit→受保护写入链，但「测试事实」与「权威事实」的区分只存在于 permit 的 provenance 枚举上，提交事实没有域标记，也没有编译期所有者边界。P29 审计 GAP-1/4/5 确认：能力域可被调用方自声明、测试事实缺少端到端域保留。

## 2. 实现

- `capability.rs`：`ProtectedCapabilityDomain { TestOnly, AuthorityIssued }`；`VerifiedPermitDomain` 字段私有，仅 `verify_test_permit_domain` / `verify_authority_domain` 可构造。
- `TestModelAuthorityBoundary`：所有者令牌，mint 为 pub(crate)，外部 crate 无法构造（release probe #62/#67，E0616/E0624）。
- `reject_test_capability_elevation`（PCV-001）与 `claim_production_domain`（PCV-006）恒定拒绝；P27 `ProductionAuthorityRoot` 与 TBV-007 保持不变。
- `witness.rs` 新增 `fact_domains` 旁表与 `fact_domain(generation)` 访问器；受保护事实端到端保留 TEST_ONLY 来源。
- `CapabilityFactPlane` 三平面（CapabilityProvenance/OperationBindingVerdict/PermitConsumptionFact）独立于 P27 七平面，空证据被 PCV-027 拒绝。

## 3. 测试与证据

- `capability_domain`（8）：派生域、外来 registry（PCV-007）、republish 陈旧 handle（PCV-008）、提升拒绝、生产域不可达、独立证据。
- 库内单测（2）：AuthorityIssued permit 不能走测试域路径（PCV-005）、权威域修订检查（PCV-017）。
- `release_runtime_surface`（3）：外部依赖方端到端链，事实域为 TestOnly。
- release probe #61-63/#67/#69：私有字段/构造器编译失败，无 E0432 环境错误。

## 4. 剩余阻断

生产权威根不存在；能力域标记是内部草案字符串，不是 wire 字段；进程内任意代码执行（T20）不在模型防御范围内。
