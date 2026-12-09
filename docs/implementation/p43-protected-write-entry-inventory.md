# P43 Protected Write Entry Inventory

AF-PHASE-P43-EXECUTION@1 §4.2/§19.1. Status: INTERNAL DRAFT, NON-NORMATIVE,
NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Field schema (15 fields per §4.2)

`entry_symbol | visibility | release_reachable | genesis_authority_required
| writer_guard_required | store_identity_source | genesis_identity_source |
lock_identity_source | disk_head_cas_required | genesis_proof_required |
legacy_status | test_or_negative_harness | actual_test | evidence_level |
remaining_blocker`

## Entries

| entry_symbol | visibility | release reachable | genesis authority | guard | store identity | genesis identity | lock identity | disk CAS | proof | legacy status | negative harness | actual test | evidence | blocker |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| LocalDurableTransactionStore::commit_with_local_store_authority | pub | yes | sealed VerifiedLocalStoreAuthority | yes | GenesisRequest | GenesisRequestIdentity | writer.lock inode | yes | gen-1 digest | authority plane | — | p36/p37/p43 suites | LOCAL_RUNTIME_AUTHORITY_VERIFIED | none (local) |
| LocalDurableTransactionStore::commit_idempotent_with_kernel_guard | pub (source compat) | yes but always errors | n/a | accepted then rejected | n/a | n/a | n/a | n/a | n/a | retired GAV-001 | p43_wa01, p42_gap01 | tests/p43_write_authority.rs | LOCAL_RUNTIME_AUTHORITY_VERIFIED | none |
| LocalFileTransactionStorePrototype::commit_with_kernel_guard | pub (source compat) | yes but always errors | n/a | accepted then rejected | n/a | n/a | n/a | n/a | n/a | retired GAV-002 | p43_wa02, p42_gap02 | tests/p43_write_authority.rs | LOCAL_RUNTIME_AUTHORITY_VERIFIED | none |
| LocalFileTransactionStorePrototype::commit | pub | yes | n/a | none | marker | n/a | n/a | n/a | n/a | guardless DLV-006 | local_durable_prototype | tests/local_durable_prototype.rs | LOCAL_RUNTIME_VERIFIED | none |
| LocalHistoryMaintenance::plan | pub | yes | n/a | yes | marker | — | writer.lock | head check | gen-1 excluded | engine guarded | p43_ga02 | tests/p43_raw_gc.rs | LOCAL_GC_ROOT_PROTECTION_VERIFIED | none |
| LocalHistoryMaintenance::execute | pub | yes | n/a | yes | marker | — | writer.lock | stale-plan CAS | GAV-026 refusal | engine guarded | p43_ga03/ga11 | tests/p43_raw_gc.rs | LOCAL_GC_ROOT_PROTECTION_VERIFIED | none |
| LocalFileTransactionStorePrototype::publish_historical_v0_fixture | pub | yes (test-only constructor) | n/a | no | marker | n/a | creates lock | n/a | n/a | TEST_ONLY fixture | p43_lc04 | tests/p43_legacy_compatibility.rs | STRUCTURAL_VERIFIED | no release write path |
| LocalDurableTransactionStore::publish_historical_v1_fixture | pub | yes (test-only constructor) | n/a | no | marker | n/a | creates lock | n/a | n/a | TEST_ONLY fixture | p43_lc05 | tests/p43_legacy_compatibility.rs | STRUCTURAL_VERIFIED | no release write path |
| resolve_local_store_authority | pub | yes | verifier (mint) | no | GenesisRequest | derived | observed | head | required | authority mint | p43_wa13 | tests/p43_write_authority.rs | LOCAL_RUNTIME_AUTHORITY_VERIFIED | none |
| VerifiedLocalStoreAuthority::new | pub(crate) | no | sealed | — | — | — | — | — | — | private | release probes 229-232 | tools/release-probe | COMPILE_TIME_ISOLATION_VERIFIED | none |

## Conclusion

No release-reachable protected write creates a business fact without a
sealed authority except the two retired guard-only entries, which fail
closed with GAV-001/GAV-002 and perform no file I/O.
