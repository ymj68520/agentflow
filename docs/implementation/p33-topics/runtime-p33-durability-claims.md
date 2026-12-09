# P33 主题 11：持久性声明边界

仅声明 LOCAL_FILE_IO_OBSERVED / LOCAL_SYNC_SEQUENCE_OBSERVED / LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED。
power-loss、process-abort、multi-process linearization、production durable ACK/witness 保持 UNVERIFIED/BLOCKED
（DLV-041..045）；payload 哈希是完整性校验不是签名或外部锚点。
