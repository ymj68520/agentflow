# P32 主题 5：单一发布

七个提交前故障阶段零变更（LM-05..08、uw01），ReturnAck 仅在提交后扣留 ACK。
`single-publication.draft.json` 将 fully_closed_across_all_entries 机器固定为 true，
legacy_dual_owner_success_entries=0；panic/unwind 仅限提交前模型，崩溃维度仍 BLOCKED。
