# P49-B development resumption inventory

Source of authority: the existing P49-A records, not this continuation
prompt. This inventory does not create a P49-B technical goal that those
records do not already contain.

Read:

- `docs/implementation/P49-PREFLIGHT-REPORT.md`
- `docs/implementation/P49-AUTHORIZATION-GAP-REPORT.md`
- `docs/implementation/P49-VM-AUTHORIZATION-PACKET-PENDING.md`
- `docs/implementation/P49-CODE-READINESS.md`
- `docs/implementation/P49-ATTACK-AND-CONTROL-PREREGISTRATION.md`

Standing fact from those files: Gate P49-B0 is conjunctive. All eight
packet elements are `MISSING`. All four operational permission bits are
`NOT_AUTHORIZED`. The gap report states that B-phase actions are not
severable into an authorized subset. Therefore no row below is
`AUTHORIZED_LOCAL_IMPLEMENTATION` or `AUTHORIZED_LOCAL_TEST_ONLY`.

No P49-B code was written in this continuation.

| requirement_id | original_source | current_implementation | approval_status | remaining_gap | required_capability | environment_requirement | expected_runtime_behavior | actual_test | security_boundary | compatibility_risk | implementation_disposition |
|---|---|---|---|---|---|---|---|---|---|---|---|
| P49-B0 | packet pending §4 | B0 record exists; 8/8 elements MISSING | NOT_AUTHORIZED | signed eight-element packet | owner signature | VM packet | gate stays P49_NOT_AUTHORIZED | p49a-06, reconfirmed by reading the packet file | no host change | none if unimplemented | PRECONDITION_MISSING |
| P49-C0-REF-01..10 and CTL01/CTL02 | preregistration §2 | P48 C0 same-UID reference only | REFERENCE_ONLY | not a P49-B execution credit | none for new code | existing P48 evidence | do not recount as cross-UID | P48 C0 ledger | same-UID is not cross-UID | rewriting P48 evidence forbidden | OUT_OF_SCOPE |
| P49-C1-FS-01..11 | preregistration §3 | design rows only; actual_result=null | NOT_AUTHORIZED | distinct attacker UID, service-owned tree, packet | cross_uid_process_execution, guest_dac_acl_changes, vm_provisioning | three UIDs inside an authorized VM | EACCES/EPERM, inode unchanged | none this session; prior status NOT_EXECUTED | distinct UID vs service-owned 0750/0640 | none if unimplemented | SYSTEM_PRIVILEGE_REQUIRED |
| P49-C1-API-01 | preregistration §4; code readiness §7 | zero socket/SO_PEERCRED references | NOT_AUTHORIZED | api_patch sub-charter | SO_PEERCRED write interface | separate signed sub-charter | unauthorized connect denied by peer cred | none; API_NOT_IMPLEMENTED | file writes must not substitute for the socket | new ABI/protocol would be out of scope | PRODUCTION_AUTHORITY_REQUIRED |
| P49-C2-SVC-01..04 | preregistration §5 | design-ready, not executed | NOT_AUTHORIZED | packet plus service identity | cross_uid_process_execution after B0 | service UID in the VM | writer/commit/cleanup/read-back succeed for the service UID only | none this session | not severable from the missing packet | must not bypass journal/authority | PRECONDITION_MISSING |
| P49-C2-ADM-01 | preregistration §6 | no reviewed maintenance entry | NOT_AUTHORIZED | interface absent | guest_account_changes plus a reviewed entry | admin UID | scoped maintenance only | NOT_EXECUTED_INTERFACE_ABSENT | no host account change | new maintenance protocol not authorized | SYSTEM_PRIVILEGE_REQUIRED |
| P49-C2-ADM-02 | preregistration §6 | over-scope probe remains a DENY case | NOT_AUTHORIZED | admin UID not provisioned | cross_uid_process_execution | admin UID | over-scope write denied | none this session | distinct admin UID | none if unimplemented | SYSTEM_PRIVILEGE_REQUIRED |
| vm_provisioning / snapshot / rollback | packet §2 | no VM tooling invoked | NOT_AUTHORIZED | elements 1–3 MISSING | hypervisor and snapshot owner | authorized VM | not run | P49-A recorded tooling absent | host hypervisor change forbidden | none if unimplemented | SYSTEM_PRIVILEGE_REQUIRED |
| mac_activation | packet §2 | unprivileged profile load not attempted | NOT_AUTHORIZED | CAP_MAC_ADMIN sub-charter | MAC policy load | separate signed sub-charter | not run | not run | host LSM change forbidden | none if unimplemented | SYSTEM_PRIVILEGE_REQUIRED |
| destructive_tests | packet §2 | not run | NOT_AUTHORIZED | CMV-056 stays BLOCKED | power/SIGKILL/unmount grant | separate signed sub-charter | not run | not run | real power loss unverified | none if unimplemented | SYSTEM_PRIVILEGE_REQUIRED |

WP-A through WP-D in the continuation prompt have no row in the first two
dispositions. They are not implemented. A workflow demo executor was not
created.
