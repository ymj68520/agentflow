//! Gate-34 draft projection producers (gate phase 3).
//!
//! Each projection is deterministic, byte-stable JSON built only from the
//! registered GHV/F56/T32 surfaces and fixed structural facts (no sandbox
//! execution), so it can be byte-compared against the files under
//! `docs/implementation/drafts/runtime-genesis-authority-continuity/`. The
//! dynamic sandbox oracle runs separately in the check phase and is never part
//! of a byte-compared projection. Nothing here is wire-compatible,
//! golden-frozen or ratified.

use af_audit_runtime::ghv::GenesisHandoffViolation as GHV;
use af_audit_runtime::p42_matrix::{p42_fault_matrix, p42_threat_matrix};
use serde_json::{Value, json};

const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE: &str = "same-UID hostile process needs OS mandatory access control";
const POWER: &str = "no block-device/power-loss continuity experiment authorized";
const PROD: &str = "local handoff continuity is not a production durable commit or authority";

fn envelope(
    name: &str,
    source_rule: &str,
    actual_test: &str,
    evidence_type: &str,
    evidence_level: &str,
    residual_blocker: &str,
    extra: &Value,
) -> String {
    let doc = json!({
        "projection": name,
        "status_markers": {
            "classification": "INTERNAL_DRAFT",
            "wire_compatibility": "NOT_WIRE_COMPATIBLE",
            "golden_frozen": "NOT_GOLDEN_FROZEN",
            "freeze_eligibility": "BLOCKED",
            "ratified": false,
        },
        "previous_draft": null,
        "source_rule": source_rule,
        "actual_test": actual_test,
        "evidence_type": evidence_type,
        "evidence_level": evidence_level,
        "residual_blocker": residual_blocker,
        "approval_status": "RELEASE_BLOCKED",
        "detail": extra,
    });
    serde_json::to_string_pretty(&doc).expect("valid json")
}

/// 1. The audited first-protected-commit entry inventory (15 fields per entry).
#[must_use]
pub fn first_commit_entry_inventory_json() -> String {
    let entries = json!([
        {"symbol": "LocalFileTransactionStorePrototype::admit", "visibility": "pub", "release_reachable": true, "creates_owner_marker": true, "creates_lock_object": false, "creates_first_generation": false, "first_commit_possible": true, "requires_genesis_admission": false, "requires_writer_guard": true, "store_identity_source": "caller-argument", "genesis_identity_source": "none", "transaction_identity_source": "caller-argument", "lock_identity_source": "writer.lock", "first_commit_legacy_bypass": "GAP-P42-02-CONFIRMED", "disposition": "legacy-plane-confined", "actual_test": "gap02"},
        {"symbol": "LocalDurableTransactionStore::admit", "visibility": "pub", "release_reachable": true, "creates_owner_marker": true, "creates_lock_object": false, "creates_first_generation": false, "first_commit_possible": true, "requires_genesis_admission": false, "requires_writer_guard": true, "store_identity_source": "caller-argument", "genesis_identity_source": "none", "transaction_identity_source": "caller-argument", "lock_identity_source": "writer.lock", "first_commit_legacy_bypass": "GAP-P42-01-CONFIRMED", "disposition": "legacy-plane-confined", "actual_test": "gap01"},
        {"symbol": "LocalKernelWriterGuard::acquire", "visibility": "pub", "release_reachable": true, "creates_owner_marker": false, "creates_lock_object": true, "creates_first_generation": false, "first_commit_possible": false, "requires_genesis_admission": false, "requires_writer_guard": false, "store_identity_source": "lock-record", "genesis_identity_source": "none", "transaction_identity_source": "none", "lock_identity_source": "held-fd-dev-inode", "first_commit_legacy_bypass": "GAP-P42-03-CONFIRMED", "disposition": "coordinator-not-authority", "actual_test": "gap03"},
        {"symbol": "admit_fresh_genesis", "visibility": "pub", "release_reachable": true, "creates_owner_marker": true, "creates_lock_object": true, "creates_first_generation": false, "first_commit_possible": false, "requires_genesis_admission": true, "requires_writer_guard": true, "store_identity_source": "GenesisRequest", "genesis_identity_source": "request-identity", "transaction_identity_source": "genesis-request", "lock_identity_source": "O_EXCL-writer.lock", "first_commit_legacy_bypass": "n/a", "disposition": "sealed-genesis-authority", "actual_test": "ho01"},
        {"symbol": "verify_genesis_handoff", "visibility": "pub", "release_reachable": true, "creates_owner_marker": false, "creates_lock_object": false, "creates_first_generation": false, "first_commit_possible": false, "requires_genesis_admission": true, "requires_writer_guard": false, "store_identity_source": "gen1-proof", "genesis_identity_source": "gen1-proof", "transaction_identity_source": "gen1-request-identity", "lock_identity_source": "shared-bootstrap-lock", "first_commit_legacy_bypass": "n/a", "disposition": "sealed-handoff-capability", "actual_test": "ho01/ho02"},
        {"symbol": "commit_first_ordinary_transaction", "visibility": "pub", "release_reachable": true, "creates_owner_marker": false, "creates_lock_object": false, "creates_first_generation": true, "first_commit_possible": true, "requires_genesis_admission": true, "requires_writer_guard": true, "store_identity_source": "handoff-lineage", "genesis_identity_source": "retained-gen1", "transaction_identity_source": "business-tx", "lock_identity_source": "reopened-writer.lock", "first_commit_legacy_bypass": "n/a", "disposition": "genesis-plane-first-commit", "actual_test": "ho04"},
        {"symbol": "LocalHistoryMaintenance::plan/execute", "visibility": "pub", "release_reachable": true, "creates_owner_marker": false, "creates_lock_object": false, "creates_first_generation": false, "first_commit_possible": false, "requires_genesis_admission": false, "requires_writer_guard": true, "store_identity_source": "owner-marker", "genesis_identity_source": "gen1-retention-root", "transaction_identity_source": "cumulative-index", "lock_identity_source": "held-fd-dev-inode", "first_commit_legacy_bypass": "n/a", "disposition": "guarded-by-genesis-root", "actual_test": "gl04/gl05"}
    ]);
    envelope(
        "first-commit-entry-inventory",
        "INV-P42-01 every new protected store first commit traces to a genesis authority",
        "gap01/gap02/gap03/ho04",
        "RUNTIME",
        "LOCAL_FIRST_COMMIT_AUTHORITY_VERIFIED",
        NO_BLOCKER,
        &json!({
            "entry_count": entries.as_array().expect("array").len(),
            "new_store_commit_without_genesis_authority": 0,
            "legacy_bypass_confined_to_legacy_plane": true,
            "sealed_handoff_public_constructor": false,
            "entries": entries,
        }),
    )
}

/// 2. The sealed genesis handoff and identity continuity contract.
#[must_use]
pub fn genesis_handoff_json() -> String {
    envelope(
        "genesis-handoff",
        "INV-P42-03 handoff preserves store, lock and genesis identity",
        "HO-01..HO-16/C-01/C-02",
        "RUNTIME",
        "LOCAL_GENESIS_HANDOFF_VERIFIED",
        NO_BLOCKER,
        &json!({
            "verified_handoff_provenance": "TEST_ONLY_VERIFIED_GENESIS_HANDOFF",
            "constructor_visibility": "pub(crate)",
            "reopen_boundary": "P39 protected bootstrap under shared reader guard",
            "reader_lock_released_before_writer_guard": true,
            "live_handle_reused": true,
            "no_second_transaction_index": true,
            "no_second_commit_pointer": true,
            "store_identity_regenerated": false,
            "genesis_identity_regenerated": false,
            "lock_object_recreated": false,
            "wrong_request_rejection": "GHV-015",
            "stale_handle_overwrite_rejection": "GHV-016"
        }),
    )
}

/// 3. The generation-1 lineage proof and storage decision.
#[must_use]
pub fn genesis_lineage_json() -> String {
    envelope(
        "genesis-lineage",
        "INV-P42-04 generation 1 stays the unique verifiable genesis proof",
        "ho05/ho_lineage_chain/D-01",
        "RUNTIME",
        "LOCAL_GENESIS_LINEAGE_PRESERVED",
        NO_BLOCKER,
        &json!({
            "lineage_storage_decision": "PLAN_A_RETAIN_GENERATION_ONE",
            "plan_b_rejected": "would require a frozen V1 snapshot field change (GHV-023)",
            "genesis_proof_generation": 1,
            "genesis_proof_location": "generations/gen-1.snap",
            "genesis_request_identity_slot": "gen1.transaction_identity",
            "head_chain_check": "previous_generation links walked while present",
            "ordinary_commit_mints_second_genesis": false,
            "frozen_v1_byte_encoding_changed": false
        }),
    )
}

/// 4. GC retention-root integration and the unlink double check.
#[must_use]
pub fn gc_retention_root_json() -> String {
    envelope(
        "gc-retention-roots",
        "INV-P42-05 the unique genesis proof is never reclaimed",
        "GL-01..GL-16/E-01/E-02",
        "RUNTIME",
        "LOCAL_GC_SAFE_GENESIS_REPLAY_VERIFIED",
        NO_BLOCKER,
        &json!({
            "retention_root": "generations/gen-1.snap",
            "plan_time_guard": "guard_plan_for_genesis strips the proof from eligible paths",
            "unlink_time_guard": "assert_genesis_unlink_safe refuses gen-1 (GHV-029)",
            "raw_p37_plan_exposes_gap": true,
            "genesis_only_root_reclaimable": false,
            "business_generations_still_reclaimable": true,
            "stale_plan_rejection": "HRV-011",
            "reused_p37_engine": true,
            "second_gc_engine_built": false
        }),
    )
}

/// 5. Partial-genesis forward resolution verdicts.
#[must_use]
pub fn partial_genesis_resolution_json() -> String {
    envelope(
        "partial-genesis-resolution",
        "INV-P42-06 only a durable genesis is safely resumable, by replay",
        "PG-01..PG-16/F-01/F-02",
        "RUNTIME",
        "LOCAL_PARTIAL_GENESIS_RESOLUTION_VERIFIED",
        NO_BLOCKER,
        &json!({
            "resolution_verdicts": [
                "GENESIS_ALREADY_COMPLETE",
                "GENESIS_REPLAY_CONFIRMED",
                "GENESIS_PREPARED_RECOVERY_REQUIRED",
                "GENESIS_FORWARD_RESUME_ELIGIBLE",
                "GENESIS_FORWARD_RESUME_COMPLETED",
                "GENESIS_CONFLICT",
                "GENESIS_HISTORY_UNKNOWN",
                "GENESIS_CORRUPTED"
            ],
            "safe_resume_is_idempotent_replay_only": true,
            "destructive_recovery_used": false,
            "partial_inferred_fresh": false,
            "wrong_owner_rejection": "GHV-035",
            "different_request_rejection": "GHV-036",
            "lock_replaced_rejection": "GHV-037"
        }),
    )
}

/// 6. Replay / ACK / receipt-domain separation.
#[must_use]
pub fn replay_ack_receipt_json() -> String {
    envelope(
        "replay-ack-receipt",
        "INV-P42-07 genesis and business receipts are distinct identity domains",
        "gap08/rc01..rc06/G-01/G-02",
        "RUNTIME",
        "IN_MEMORY_RUNTIME_VERIFIED",
        NO_BLOCKER,
        &json!({
            "genesis_receipt_type": "LocalGenesisReceipt",
            "business_receipt_type": "DurableTransactionReceipt",
            "genesis_receipt_generation": 1,
            "business_receipt_first_generation": 2,
            "genesis_ack_implies_business_applied": false,
            "transaction_committed_issues_new_genesis": false,
            "genesis_replay_consumes_permit": false,
            "genesis_replay_appends_fact": false,
            "ack_unknown_causes_duplicate_genesis": false,
            "forbidden_inference_count": 5
        }),
    )
}

/// 7. Cross-process continuity evidence.
#[must_use]
pub fn cross_process_continuity_json() -> String {
    envelope(
        "cross-process-continuity",
        "INV-P42-08 one genesis identity survives four independent processes",
        "xp_process_a_b_c_d/H-01/H-02",
        "RUNTIME_PROCESS",
        "LOCAL_CROSS_PROCESS_HANDOFF_OBSERVED",
        HOSTILE,
        &json!({
            "process_chain": ["A-genesis", "B-handoff-and-commit", "C-reopen-gc-query", "D-reopen-replay"],
            "single_genesis_identity_across_processes": true,
            "gen1_retained_after_process_c_gc": true,
            "sigkill_gate": "AF_P34_ENABLE_CRASH_EXPERIMENT",
            "sigkill_skipped_honestly_without_gate": true,
            "termination_classes": ["NORMAL_PROCESS_EXIT", "DETERMINISTIC_FAULT", "REAL_CONTROLLED_SIGKILL", "NOT_RUN"],
            "hostile_same_uid_protection_verified": false
        }),
    )
}

/// 8. Sandbox, compatibility and governance non-claims.
#[must_use]
pub fn continuity_sandbox_surface_json() -> String {
    let faults = p42_fault_matrix();
    let threats = p42_threat_matrix();
    let ghv_codes = GHV::ALL.len();
    envelope(
        "continuity-sandbox-surface",
        "contained resources, legacy compatibility and blocked overclaims",
        "sc-*/gl13/probe-217..228",
        "STRUCTURAL",
        "STRUCTURAL_VERIFIED",
        HOSTILE,
        &json!({
            "ghv_codes": ghv_codes,
            "fault_rows": faults.len(),
            "threat_rows": threats.len(),
            "sandbox_root": "target/p42-genesis-handoff",
            "sandbox_byte_budget": "64MiB",
            "file_budget": 128,
            "write_transaction_budget": 1000,
            "legacy_v0_implicit_migration_rejected": "GHV-050",
            "legacy_v1_implicit_genesis_migration_rejected": "GHV-051",
            "release_probe_target": 228,
            "hostile_same_uid_protection_verified": false,
            "power_loss_durability_verified": false,
            "production_durable_commit_verified": false,
            "release_readiness": "RELEASE_BLOCKED",
            "residual_power_loss_blocker": POWER,
            "residual_production_blocker": PROD
        }),
    )
}

/// The full registered GHV diagnostic registry, for cross-gate inspection.
#[must_use]
pub fn ghv_registry_json() -> String {
    let codes: Vec<&str> = GHV::ALL.iter().map(|ghv| ghv.code()).collect();
    let doc = json!({ "prefix": "GHV", "count": codes.len(), "codes": codes });
    serde_json::to_string_pretty(&doc).expect("valid json")
}
