# P31 主题 5：Current-at-Commit 权威新鲜度

`commit_authorization_record` 在候选构建前做首次 `resolve_current_revision` +
`VerifiedCommitTarget::revalidate`，并在 `self.working = candidate` 交换前做第二
次解析，以 `CurrentAuthorityRevision: PartialEq` 比较整份密封裁决（含
source_identity/revision/marker），不一致即 TIV-017。源码证明（§4.2）：
authority_source.rs/witness.rs/commit_binding.rs 无 Cell/RefCell/UnsafeCell/
Atomic/Mutex/unsafe；提交期 registry 以 `&` 借用，仅 `&mut self` 能改 working，
registry 仅 `&mut publish` 推进——故单进程内两次解析之间无未受控写者。跨进程/分布
式线性化不在本阶段结论内。
