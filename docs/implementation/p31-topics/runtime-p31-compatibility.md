# P31 主题 13：兼容性与冻结保持

纯新增：LIV-001..036、PBV-022、`ProtectedAppendState`、第 23 门禁、144 oracle、
96 probe、p31_matrix。零重编号：AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV/PCV/
TIV/OCV 全保留；公开协调器 API（new/stream/ledger/into_parts/commit/recover/
stream_len）签名不变，P30 oracle 无需改动。冻结面 22/11/13/5、14 HashV1 域、
ABI775、Spec74、Rules531 不变；P18–P30 语料零改写；治理四计数 0、RELEASE_BLOCKED。
Cargo.lock MD5 维持 bb48df48…，无新外部依赖。
