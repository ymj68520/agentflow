# P33 主题 1：机器准入

只读采集 ext4 事实（同设备、容量/inode 充足、target 可归属），沙箱限定 `target/p33-local-durable/<run-id>/`，
owner marker 绑定，canonicalize 防穿越。裁定 LOCAL_SANDBOX_ADMITTED；详见 `p33-local-durable-machine-admission.md`。
64MiB/4MiB/128 文件/1000 事务/单写者为硬上限，超预算 fail-closed（DLV-037..040）。
