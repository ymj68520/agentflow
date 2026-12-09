# P29 安全事实边界（runtime-security-fact-boundary）

> INTERNAL DRAFT。P27 七平面保持不变，P29 增补三个能力事实平面。

## 1. 新增三平面（`CapabilityFactPlane`）

1. CAPABILITY_PROVENANCE —— 域由受控验证函数派生的事实；
2. OPERATION_BINDING_VERDICT —— 消费点全量绑定判定；
3. PERMIT_CONSUMPTION_FACT —— 账本单一消费事实。

`CapabilityFactTable` 与 P27 `SecurityFactTable` 同构但独立：空证据引用被 PCV-027 拒绝，行字段私有。

## 2. 禁止的推断链（保持与新增）

P27 已禁止：Permit Issued ⇒ Consumed、Consumed ⇒ Committed、Audit ⇒ Witness/Admission。P29 新增并测试：

- Issued 不蕴含 Consumed：permit 铸造不写账本（`operation_consumption` 初始空账本断言）；
- Consumed 不蕴含 Committed：consumption 事实与 `ModelCommitFact` 分属不同所有者；
- TEST_ONLY 域事实不蕴含 AuthorityIssued 事实：域旁表与 PCV-005 守卫；
- 三平面之间无自动推导，均需独立证据。

## 3. 与 commit/witness/admission 的关系

- `TestCommitAuthority.fact_domains` 仅为受保护事实记录域；通用事实无域（`fact_domain` 返回 None）。
- `commit_in_model` 的 PAV-023 受保护类别拒绝不变；witness 的生产环境 `ExecutionEnvironment::Production` 检查不变。
- mandatory gate 的 MGV 平面与 admission 事实不受 PCV 影响。

## 4. 测试与证据

`capability_domain::capability_fact_planes_require_independent_evidence`、oracle H 组 10 case（含 PAV-021/022 与 TBV-026 交叉引用）、gate-21 模型验证检查三平面数量为 3。

## 5. 剩余阻断

事实表为内存对象；平面标记是内部草案；跨进程事实传播与加密锚点未实现。
