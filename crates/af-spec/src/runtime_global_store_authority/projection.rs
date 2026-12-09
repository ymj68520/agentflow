//! Gate 35 draft projections (§14.4, eight byte-stable JSON artifacts).
//!
//! Every projection is deterministic and self-contained: counts and tokens
//! are derived from the registered GAV family and F56/T32 matrix rather than
//! from a live sandbox, so repeated gate runs produce identical bytes.

use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::p43_matrix::{p43_fault_matrix, p43_threat_matrix};
use serde_json::json;

fn gate_status_markers() -> serde_json::Value {
    json!([
        "INTERNAL_DRAFT",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN"
    ])
}

/// 1. Release write entry inventory (the authority-accepting surface).
#[must_use]
pub fn write_entry_inventory_json() -> serde_json::Value {
    let faults = p43_fault_matrix();
    let retired_v1 = faults
        .iter()
        .any(|row| row.expected_diagnostic == GAV::LegacyV1CommitEntryRequiresAuthority.code());
    let retired_v0 = faults
        .iter()
        .any(|row| row.expected_diagnostic == GAV::LegacyV0CommitEntryRequiresAuthority.code());
    json!({
        "schema": "p43-write-entry-inventory-v1",
        "status_markers": gate_status_markers(),
        "authority_accepting_entry": "LocalDurableTransactionStore::commit_with_local_store_authority",
        "sealed_authority_type": "VerifiedLocalStoreAuthority",
        "sole_mint_path": "resolve_local_store_authority(verified genesis lineage)",
        "retired_entries": {
            "v1_guard_only_commit": "GAV-001",
            "v0_guard_only_commit": "GAV-002"
        },
        "retired_entries_fail_closed": retired_v1 && retired_v0,
        "observation_never_authority": true,
        "writer_guard_never_authority": true,
        "freeze_eligibility": "BLOCKED"
    })
}

/// 2. Legacy V0/V1 first-commit closure.
#[must_use]
pub fn legacy_commit_closure_json() -> serde_json::Value {
    json!({
        "schema": "p43-legacy-commit-closure-v1",
        "status_markers": gate_status_markers(),
        "v1_first_commit": {
            "entry": "commit_idempotent_with_kernel_guard",
            "diagnostic": GAV::LegacyV1CommitEntryRequiresAuthority.code(),
            "side_effects": "none"
        },
        "v0_first_commit": {
            "entry": "commit_with_kernel_guard",
            "diagnostic": GAV::LegacyV0CommitEntryRequiresAuthority.code(),
            "side_effects": "none"
        },
        "historical_fixture_constructors": [
            "af_audit_runtime_testkit::publish_historical_v0_fixture",
            "af_audit_runtime_testkit::publish_historical_v1_fixture"
        ],
        "fixtures_sealed_to_test_boundary": true,
        "implicit_migration": "rejected"
    })
}

/// 3. Per-commit genesis lineage enforcement.
#[must_use]
pub fn authority_lineage_enforcement_json() -> serde_json::Value {
    json!({
        "schema": "p43-authority-lineage-enforcement-v1",
        "status_markers": gate_status_markers(),
        "validated_on_every_commit": [
            "canonical sandbox root",
            "store identity",
            "stable lock object (device/inode)",
            "current disk head",
            "generation-1 genesis proof digest and request binding"
        ],
        "failure_diagnostics": {
            "lineage_invalid": GAV::CommitAuthorityLineageInvalid.code(),
            "proof_missing": GAV::CommitAuthorityGenesisProofMissing.code(),
            "proof_corrupted": GAV::CommitAuthorityGenesisProofCorrupted.code(),
            "request_identity_mismatch": GAV::CommitAuthorityRequestIdentityMismatch.code(),
            "stale_disk_head": GAV::StaleDiskHeadAtAuthorizedCommit.code()
        },
        "zero_side_effect_on_rejection": true
    })
}

/// 4. The engine-level genesis retention boundary.
#[must_use]
pub fn genesis_retention_boundary_json() -> serde_json::Value {
    json!({
        "schema": "p43-genesis-retention-boundary-v1",
        "status_markers": gate_status_markers(),
        "permanent_retention_root": "generations/gen-1.snap",
        "plan_excludes_root": GAV::RawReclamationPlanNamesGenesisProof.code(),
        "execute_rejects_root_unlink": GAV::RawReclamationExecuteGenesisUnlinkRejected.code(),
        "stale_plan_reprotection": GAV::StalePlanGenesisProtectionReapplied.code(),
        "engine_guarded_without_caller_wrapper": GAV::RawMaintenanceEntryIsEngineGuarded.code(),
        "ten_predicate_raw_eligibility": "may flag gen-1 in isolation; engine overrides"
    })
}

/// 5. Every supported reclamation entry and its root protection.
#[must_use]
pub fn global_reclamation_entry_json() -> serde_json::Value {
    json!({
        "schema": "p43-global-reclamation-entry-v1",
        "status_markers": gate_status_markers(),
        "supported_entry": "LocalHistoryMaintenance::plan + LocalHistoryMaintenance::execute",
        "root_protection": "engine-internal, applies to every supported plan/execute call",
        "reader_pins": "still honored for business generations 2..N",
        "current_head_protected": true,
        "unknown_owner_or_file_fail_closed": true,
        "raw_unlink_surface": "none reachable through a supported entry"
    })
}

/// 6. Cross-process authority and GC evidence.
#[must_use]
pub fn cross_process_authority_json() -> serde_json::Value {
    json!({
        "schema": "p43-cross-process-authority-v1",
        "status_markers": gate_status_markers(),
        "independent_process": "p36-tx-child / p37-gc-child",
        "child_genesis": "deterministic request, pid-free identity",
        "business_head_offsets": {
            "first_business_generation": 2,
            "first_business_revision": 2
        },
        "cross_process_replay": "idempotent through the sealed authority",
        "genesis_root_survives_cross_process_gc": true,
        "controlled_termination_gate": "AF_P34_ENABLE_CRASH_EXPERIMENT only"
    })
}

/// 7. GAV registry summary.
#[must_use]
pub fn gav_registry_json() -> serde_json::Value {
    let codes: Vec<&str> = GAV::ALL.iter().map(|gav| gav.code()).collect();
    let groups = serde_json::json!({
        "legacy_first_commit_bypass": "GAV-001..008",
        "commit_authority_genesis": "GAV-009..016",
        "lock_store_disk_head": "GAV-017..024",
        "genesis_retention_raw_gc": "GAV-025..032",
        "recovery_replay_ack": "GAV-033..040",
        "compatibility_release_reachability": "GAV-041..048",
        "sandbox_evidence": "GAV-049..053",
        "governance_overclaim": "GAV-054..056"
    });
    json!({
        "schema": "p43-gav-registry-v1",
        "status_markers": gate_status_markers(),
        "diagnostic_family": "GAV",
        "code_count": codes.len(),
        "first_code": codes.first().copied().unwrap_or(""),
        "last_code": codes.last().copied().unwrap_or(""),
        "groups": groups,
        "fault_matrix_rows": p43_fault_matrix().len(),
        "threat_matrix_rows": p43_threat_matrix().len()
    })
}

/// 8. Release readiness and the governance non-claims.
#[must_use]
pub fn release_readiness_json() -> serde_json::Value {
    json!({
        "schema": "p43-release-readiness-v1",
        "status_markers": gate_status_markers(),
        "release_readiness": "RELEASE_BLOCKED",
        "non_claims": {
            "hostile_same_uid_isolation": GAV::HostileSameUidEnforcementOverclaim.code(),
            "power_loss_durability": GAV::LocalEnforcementNotPowerLossDurability.code(),
            "production_authority": GAV::LocalEnforcementNotProductionAuthority.code()
        },
        "resource_limits": {
            "sandbox_bytes": 64 * 1024 * 1024,
            "max_files": 128,
            "max_write_transactions": 1000
        },
        "test_only_surface": "never reachable through a release-facing commit entry"
    })
}
