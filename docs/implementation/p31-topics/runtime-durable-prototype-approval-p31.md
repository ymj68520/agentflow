# P31 主题 9：本地 Durable 原型准入

`evaluate_prototype_admission()` 恒返回 PROTOTYPE_CONTRACT_PARTIAL（机器字段评审
齐备但缺机器合同来源）；`reject_durable_overclaim(true)` 报 FTV-020，false 通过。
本阶段不创建任何后端、不做 fsync/rename、不 kill/restart、不接 KMS/HSM/外部 anchor、
不引入未固定外部依赖。审批输入 `LOCAL_DURABLE_PROTOTYPE_APPROVAL_INPUT` 仅作下一
阶段独立授权的材料；PARTIAL 不被改写为 READY_FOR_REVIEW。
