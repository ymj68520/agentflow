# P33 主题 9：幂等与单次消费

恢复后的 ledger 仍拒绝 permit 重用、同身份异材料重投（DLV-033/034）。同材料重投返回一致逻辑结果不产生
第二条 record；外部 Provider 仍 UNKNOWN，不因本地审计恢复而重放外部效果。
