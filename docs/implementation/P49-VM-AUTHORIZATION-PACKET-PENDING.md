# P49 一次性 VM 实验授权包 — 待填写（PENDING / NOT_AUTHORIZED）

Charter: `AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1`，步骤 P49-A/A1。
模板来源：`AF-PHASE-P49-VM-AUTHORIZATION-PACKET-TEMPLATE.md`（UNSIGNED /
NOT_AUTHORIZED）。本文件是**准备件，不是签署结果**：所有值来自只读核验，
无法核实者一律写 `MISSING`；不存在虚构的 VM 名称、UID、签名、快照或审批
时间。填写本表不构成任何批准，执行代理只有在 Gate P49-B0 逐项 PASS 后
才可进入 P49-B。

当前主机实测（`p49-input-freeze.v1.json` → `host`，2026-11-19 只读采集）：
uid/gid=1000，`CapEff=0000000000000000`，AppArmor `unconfined`，LSM
`lockdown,capability,landlock,yama,apparmor,ima,evm`，`/tmp` 为 root:root
`1777` 且与仓库同处一个 ext4 文件系统；`sudo`/`docker` 组成员资格存在但
`AGENTS.md` 明令 No sudo，且组资格不是授权，两者均未被调用。

## 1. 八要素授权表

| # | 授权要素 | 必须提交的信息 | 当前状态/实际填写 |
|---|---|---|---|
| 1 | VM 唯一身份 | VM ID、镜像名称及 SHA-256、用途、管理平台/管理人 | `MISSING` — 仓库与主机上不存在任何一次性 VM 标识、镜像引用或 hypervisor 分配；容器运行时不是章程所指 VM，未调用 |
| 2 | 宿主/网络隔离 | 宿主机隔离措施、VM 网络出口、明确禁止连接的生产 IP/域名/资源 | `MISSING` — 无隔离合同；当前为非特权开发主机；无网络出口 allowlist 或生产禁连清单 |
| 3 | 快照与回滚 | 初始快照 ID、快照摘要、回滚操作、恢复验收标准和责任人 | `MISSING` — 无快照点、无经测试的回滚程序、无恢复验收责任人 |
| 4 | 测试身份 | Service/Attacker/Admin 的 UID/GID、全部补充组及创建权限 | `MISSING` — 仅存在 uid/gid 1000 单一身份；未配置任何第二/第三 UID；`useradd` 需要特权且无授权 |
| 5 | 允许变更范围 | VM 内可写目录绝对路径、挂载点、mode/ACL、更改名单与禁止路径 | `MISSING` — 无 allowlist；设计候选 `/var/lib/af-writer/store`（0750/0640、私钥目录 0700）仅为 P48 矩阵设计提案，不是授权 |
| 6 | 负责人 | 有权批准/停止的责任人及可核验批准记录 | `MISSING` — 任何包内均无具名负责人 |
| 7 | UTC 有效时段 | 起始和结束时间（ISO 8601，带 UTC 时区） | `MISSING` — 无起止时间边界；本表不含任何臆造时间戳 |
| 8 | 审计与保全 | VM 内审计目录、只读留存位置、取证与保全责任人 | `MISSING` — 无指定审计目录或异地只读保存位置 |

## 2. 独立操作许可位（每项均须显式批准，不可从“开展 P49”推断）

| 许可位 | 状态 | 备注 |
|---|---|---|
| `vm_provisioning`（VM provision / snapshot / rollback） | `NOT_AUTHORIZED` | 无要素 1–3 |
| `guest_account_changes`（VM 内账户与组的创建修改） | `NOT_AUTHORIZED` | 无要素 4；主机侧账户管理需要 root |
| `guest_dac_acl_changes`（VM 内目录、DAC/ACL 指定变更） | `MISSING` 授权 → `NOT_AUTHORIZED` | 无要素 5 |
| `cross_uid_process_execution`（VM 内真实跨 UID 进程实验） | `NOT_AUTHORIZED` | 无要素 4–8 |
| `api_patch`（AF_UNIX/`SO_PEERCRED` 写入接口代码修改） | `NOT_AUTHORIZED`（独立子章程） | 当前代码库零 socket 引用，`API_NOT_IMPLEMENTED` |
| `mac_activation`（MAC/LSM 策略激活） | `NOT_AUTHORIZED`（独立子章程） | 非特权 profile 加载被内核拒绝（需 CAP_MAC_ADMIN） |
| `destructive_tests`（SIGKILL、断电、卸载、故障注入） | `NOT_AUTHORIZED`（独立子章程） | CMV-056 继续 BLOCKED |
| 宿主/真实 VDNS、TTACA、DNS 与生产数据操作 | `FORBIDDEN` | 恒定禁止 |
| Git commit/push/merge、生产发布 | `FORBIDDEN` | 本阶段 Git 操作计数保持 0 |

## 3. 必须填写的签署记录（当前全部空缺）

- 负责人：`MISSING`
- 授权时间（UTC）：`MISSING`
- 授权有效期：`MISSING`
- 授权证明或签名记录及其 SHA-256：`MISSING`
- 回滚验收责任人：`MISSING`
- 审计责任人：`MISSING`
- 批准操作集合及其边界：`MISSING`

## 4. Gate 判定

任一要素、操作许可或签署记录缺失时，Gate P49-B0 输出
`P49_NOT_AUTHORIZED`。本准备表、组成员身份、P49-A 设计工件或本轮研究
指令均不能代替真实授权。`RELEASE_BLOCKED` 始终有效；
CMV-054/055/056 保持 `BLOCKED`。所有者须提供的具体文件与核验方式见
`P49-AUTHORIZATION-GAP-REPORT.md`。
