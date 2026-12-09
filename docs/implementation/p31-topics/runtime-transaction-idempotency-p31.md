# P31 主题 6：事务身份与幂等

三张索引分工：protected_index（stream,seq,append_identity）→generation 保证每
位置一个事实；transaction_index（transaction_identity）→generation 保证每事务
一个受保护事实；ledger permit_index 按 permit 指纹保证单次使用。相同身份+相同材
料幂等返回且不产生第二条记录（sp11）；相同身份不同材料 TIV-006/PCV-024 拒绝
（sp12）；permit 跨身份 TIV-007；跨事务目标 PCV-021。冲突是显式恢复状态，绝不静
默覆盖。
