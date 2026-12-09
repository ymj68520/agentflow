# P33 主题 7：文件系统故障注入

22 点枚举覆盖 encode/temp/sync/rename/dir-sync/pointer/ACK/recovery，经受控 store handle 注入，
不损坏真实 fs、不 sleep、不 kill、不填满磁盘（INV-P33-05）。证据等级 DETERMINISTIC_IO_FAULT_VERIFIED，
区别于真实崩溃。
