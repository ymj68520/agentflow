# P28 测试构造器隔离（PAV-002/003，规范 §3.4）

> INTERNAL DRAFT。源码：`stream.rs`、release probe、af-spec `runtime_p21_support.rs`。

## 1. `cfg(test)` 边界问题

Rust 集成测试是独立 crate，依赖库以非 test 配置编译，`#[cfg(test)]` 项对集成测试不可见。P28 因此不使用条件编译隐藏测试工厂，而采用**类型级来源约束**。

## 2. 实际隔离机制

1. 测试工厂 `for_test_with_handle` 要求 `VerifiedAuthoritySnapshotHandle`，而 handle 只能由 `TestAuthoritySourceRegistry`（TEST_ONLY 来源）签发；
2. 产出的 permit 永久携带 `ProtectedPermitProvenance::TestOnlyHandle`，`is_test_only()` 可观测，无法改写为 AuthorityIssued（probe #51 编译拒绝）；
3. 生产 issuer 路径全部 `pub(crate)`，release 依赖方无法命名；
4. 无 Cargo feature 暴露写工厂；`--all-features` 不改变可见性；
5. `ProductionAuthorityRoot` 是无变体枚举，TEST_ONLY 许可永远无法对应生产权威。

## 3. af-spec oracle runner 的夹具

`runtime_p21_support::test_pre_action_permit(stream)` 与 `commit_protected_fixture(...)` 集中构造 TEST_ONLY 许可与完整绑定提交，替代 P27 的 `explicit` 字符串工厂；四个历史调用点全部迁移，oracle 语料字节通过门禁投影比对保持可复现。

## 4. 证据与残余

probe 48→60 连续编号、全 PASS；`protected_permit` 证明来源可观测且不可混淆（PAV-006）。残余：隔离是编译期+类型级，不防御进程内任意代码执行。
