# P39 Release API Security

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §15、§18.1(13)

## source

发布边缘由 `tools/release-probe/denied`（192 个编译探针，其中
#181..#192 为 P39 新增）与 `tools/release-probe/allowed` 共同约束；
`verify-independent.py` 逐探针隔离编译，`semantic-coverage.py`
要求每个 PUBLIC_API_RUNTIME_GUARD_VERIFIED 都有磁盘上的运行时测试。

## previous_gap → implementation

12 个 P39 探针分别证明：外部 crate 不能构造 bootstrap 会话、
改写 observed head、偷走 guard、命名私有 bootstrap 模块、
构造 receipt/observation/view、调用无锁 bootstrap 或锁升级、
把 BOV 诊断升级为生产线性化声称、伪造 release readiness
（E0603/E0616/E0599 性质错误）。独立验证 192/192，语义覆盖
183 PRIVATE_BOUNDARY_COMPILE_VERIFIED + 8 RUNTIME_GUARD +
1 ENCAPSULATION。

## actual_test

`docs/implementation/evidence/p39-logs/release-probe-independent-192.json`、
`release-probe-semantic-192.json`；探针语义与
`p39_bootstrap`/`p39_readonly`/`p39_counterexamples` 运行时测试绑定。

## evidence_level

PRIVATE_BOUNDARY_COMPILE_VERIFIED /
PUBLIC_API_RUNTIME_GUARD_VERIFIED

## residual_blocker

编译探针只证明可见性/类型边界；敌对同 UID 进程的运行时隔离、
生产线性化与断电耐用性仍是未验证项（BOV-053/054/055），
release readiness 保持 RELEASE_BLOCKED（BOV-056）。
