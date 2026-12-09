# P33 主题 4：提交协议

temp 私有候选→sync_all→rename 不可变 generation→目录 sync→pointer 候选→sync→原子 rename pointer→根目录 sync→回执。
22 个 `LocalDurableFaultPoint` 在各阶段确定性注入；早阶段故障不发布 pointer，覆盖未知文件拒绝（DLV-036）。
