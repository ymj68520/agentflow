//! Gate-33 draft projection producers (gate phase 3).
//!
//! Each projection is deterministic, byte-stable JSON built only from the
//! registered GNV/F56/T32 surfaces and fixed structural facts (no sandbox
//! execution), so it can be byte-compared against the files under
//! `docs/implementation/drafts/runtime-store-genesis-admission/`. The dynamic
//! sandbox oracle runs separately in the check phase and is never part of a
//! byte-compared projection. Nothing here is wire-compatible, golden-frozen or
//! ratified.

use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use af_audit_runtime::p41_matrix::{p41_fault_matrix, p41_threat_matrix};
use serde_json::{Value, json};

const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE: &str = "same-UID hostile process needs OS mandatory access control";
const POWER: &str = "no block-device/power-loss genesis experiment authorized";
const PROD: &str = "local genesis identity is not production trust or an external identity";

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

/// 1. The audited genesis entry inventory and its authority source.
#[must_use]
pub fn genesis_entry_inventory_json() -> String {
    let entries = json!([
        {"symbol": "classify_bootstrap_admission", "entry_type": "SANDBOX_ADMISSION", "creates_lock_object": false, "publishes_pointer": false, "requires_writer_guard": false, "authority_source": "observation-only", "disposition": "observational"},
        {"symbol": "classify_v1_static", "entry_type": "OBSERVATIONAL_CLASSIFICATION", "creates_lock_object": false, "publishes_pointer": false, "requires_writer_guard": false, "authority_source": "none", "disposition": "non-authoritative"},
        {"symbol": "inspect_materials", "entry_type": "OBSERVATIONAL_CLASSIFICATION", "creates_lock_object": false, "publishes_pointer": false, "requires_writer_guard": false, "authority_source": "none", "disposition": "non-authoritative"},
        {"symbol": "admit_fresh_genesis", "entry_type": "GENESIS_ADMISSION", "creates_lock_object": true, "publishes_pointer": false, "requires_writer_guard": true, "authority_source": "explicit-request-plus-O_EXCL-lock", "disposition": "sealed-authority"},
        {"symbol": "GenesisAdmission::publish", "entry_type": "GENESIS_PUBLICATION", "creates_lock_object": false, "publishes_pointer": true, "requires_writer_guard": true, "authority_source": "sealed-genesis-admission", "disposition": "coherent-publication"},
        {"symbol": "replay_genesis", "entry_type": "EXISTING_STORE_RECOVERY", "creates_lock_object": false, "publishes_pointer": false, "requires_writer_guard": false, "authority_source": "committed-gen1-identity", "disposition": "idempotent-or-conflict"},
        {"symbol": "VerifiedLocalBootstrapSession::open", "entry_type": "EXISTING_STORE_RECOVERY", "creates_lock_object": false, "publishes_pointer": false, "requires_writer_guard": false, "authority_source": "shared-reader-guard", "disposition": "read-only-existing"},
        {"symbol": "LocalDurableTransactionStore::admit", "entry_type": "LEGACY_SANDBOX_ADMISSION", "creates_lock_object": false, "publishes_pointer": false, "requires_writer_guard": false, "authority_source": "owner-marker-only", "disposition": "not-a-genesis-authority"}
    ]);
    envelope(
        "genesis-entry-inventory",
        "INV-P41-01 observation is never genesis authority",
        "GAP-01/GAP-03/A-01",
        "RUNTIME",
        "IN_MEMORY_RUNTIME_VERIFIED",
        NO_BLOCKER,
        &json!({
            "empty_observation_grants_authority": false,
            "sealed_admission_public_constructor": false,
            "entry_count": entries.as_array().expect("array").len(),
            "entries": entries,
        }),
    )
}

/// 2. Fresh-namespace admission facts.
#[must_use]
pub fn fresh_namespace_admission_json() -> String {
    envelope(
        "fresh-namespace-admission",
        "INV-P41-02 a fresh claim needs explicit admission, not an empty hint",
        "SC-02/A-02/FI-02",
        "RUNTIME",
        "LOCAL_GENESIS_ADMISSION_VERIFIED",
        NO_BLOCKER,
        &json!({
            "verified_fresh_namespace_provenance": "TEST_ONLY_VERIFIED_FRESH_NAMESPACE",
            "constructor_visibility": "pub(crate)",
            "freshness_conditions": {
                "no_committed_pointer": true,
                "no_generation_files": true,
                "no_candidate_files": true,
                "no_lock_object": true,
                "no_unknown_entries": true,
                "no_foreign_owner_marker": true
            },
            "unknown_material_rejection": "GNV-007",
            "partial_genesis_inferred_fresh": false
        }),
    )
}

/// 3. Lock and owner identity contract.
#[must_use]
pub fn lock_and_owner_identity_json() -> String {
    envelope(
        "lock-and-owner-identity",
        "INV-P41-03 one stable O_EXCL + held-flock lock domain per namespace",
        "LK-01..LK-14/GI-07/C-01/C-02",
        "RUNTIME",
        "LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED",
        NO_BLOCKER,
        &json!({
            "first_creation_primitive": "OpenOptions.create_new (O_EXCL)",
            "held_descriptor_flock": "LOCK_EX | LOCK_NB",
            "identity_check": "held-fd (dev,inode) equals path (dev,inode)",
            "lock_retained_on_release": true,
            "already_exists_never_self_created": true,
            "domain_split_rejection": "GNV-014",
            "inode_drift_rejection": "GNV-013",
            "owner_binding_phase": "under-exclusive-lock-inside-publication"
        }),
    )
}

/// 4. Atomic genesis publication and ACK ordering.
#[must_use]
pub fn publication_and_ack_json() -> String {
    envelope(
        "publication-and-ack",
        "INV-P41-04 one coherent generation-1 transaction, ACK after sync",
        "D-01/E-05/FI-01..FI-20",
        "RUNTIME",
        "LOCAL_GENESIS_ACK_ORDERING_VERIFIED",
        POWER,
        &json!({
            "publication_sequence": "tmp-write/sync -> generation rename/dir-sync -> pointer candidate/sync -> disk-head re-read -> pointer rename -> root dir-sync -> ACK",
            "genesis_generation": 1,
            "bound_identity_material": ["store_identity", "genesis_identity", "owner_epoch", "gen1_snapshot", "empty_index", "commit_pointer"],
            "fault_barriers": 20,
            "ack_before_sync_rejected": "GNV-032",
            "ack_stages": ["GENESIS_CANDIDATE_PREPARED", "GENESIS_GENERATION_PUBLISHED", "GENESIS_POINTER_PUBLISHED", "GENESIS_REQUIRED_SYNC_COMPLETED", "GENESIS_ACK_RETURNED", "GENESIS_ACK_UNKNOWN"]
        }),
    )
}

/// 5. Partial-genesis recovery classification.
#[must_use]
pub fn partial_genesis_recovery_json() -> String {
    envelope(
        "partial-genesis-recovery",
        "INV-P41-05 an interrupted init is recovery, never a fresh rebuild",
        "CG-01..CG-12/E-01/E-02/GI-10",
        "RUNTIME",
        "CONTROLLED_GENESIS_CHILD_RECOVERY_OBSERVED",
        NO_BLOCKER,
        &json!({
            "forbidden_inferences": 7,
            "forbidden_inference_codes": ["GNV-026", "GNV-027", "GNV-028", "GNV-029", "GNV-030", "GNV-031", "GNV-043"],
            "crash_experiment_gate": "AF_P34_ENABLE_CRASH_EXPERIMENT",
            "sigkill_skipped_honestly_without_gate": true,
            "deterministic_fault_barriers": 20,
            "partial_namespace_fresh": false
        }),
    )
}

/// 6. Replay and conflict handling.
#[must_use]
pub fn replay_conflict_json() -> String {
    envelope(
        "replay-conflict",
        "INV-P41-06 idempotent replay, same-slot/different-material conflict",
        "GI-01..GI-16/F-02/F-03/F-04",
        "RUNTIME",
        "LOCAL_GENESIS_REPLAY_VERIFIED",
        NO_BLOCKER,
        &json!({
            "same_request_same_material": "returns identical genesis, no new generation",
            "same_slot_different_material": "GNV-034",
            "different_request_same_store": "GNV-036",
            "duplicate_genesis_identity": "GNV-033",
            "corrupt_generation": "GNV-048",
            "concurrent_initializer_excluded": "GNV-037"
        }),
    )
}

/// 7. Legacy and evidence boundary.
#[must_use]
pub fn legacy_and_evidence_json() -> String {
    envelope(
        "legacy-and-evidence",
        "INV-P41-07 no genesis history fabricated for legacy V0/V1 stores",
        "GI-14/LC/H-01/H-02",
        "RUNTIME",
        "LEGACY_HISTORY_BOUNDARY_VERIFIED",
        NO_BLOCKER,
        &json!({
            "provenance_vocabulary": ["NEWLY_VERIFIED_GENESIS_STORE", "EXISTING_VALID_LEGACY_STORE", "LEGACY_V0_READ_ONLY", "STORE_UNPROVISIONED", "STORE_CORRUPTED"],
            "legacy_v0_fabrication_rejected": "GNV-041",
            "legacy_v1_implicit_migration_rejected": "GNV-042",
            "empty_index_fabrication_rejected": "GNV-044",
            "frozen_historical_artifacts_preserved": true
        }),
    )
}

/// 8. Sandbox, release surface and governance non-claims.
#[must_use]
pub fn sandbox_and_surface_json() -> String {
    let faults = p41_fault_matrix();
    let threats = p41_threat_matrix();
    let gnv_codes = GNV::ALL.len();
    envelope(
        "sandbox-and-surface",
        "INV-P41-08 contained resources and blocked governance overclaims",
        "SC-01..SC-09/LC-budget",
        "STRUCTURAL",
        "STRUCTURAL_VERIFIED",
        HOSTILE,
        &json!({
            "gnv_codes": gnv_codes,
            "fault_rows": faults.len(),
            "threat_rows": threats.len(),
            "sandbox_byte_budget": "64MiB",
            "file_budget": 128,
            "write_transaction_budget": 1000,
            "release_probe_target": 216,
            "hostile_same_uid_protection_verified": false,
            "power_loss_durability_verified": false,
            "local_genesis_is_production_trust": false,
            "release_readiness": "RELEASE_BLOCKED",
            "residual_power_loss_blocker": POWER,
            "residual_production_blocker": PROD
        }),
    )
}

/// The full registered GNV diagnostic registry, for cross-gate inspection.
#[must_use]
pub fn gnv_registry_json() -> String {
    let codes: Vec<&str> = GNV::ALL.iter().map(|gnv| gnv.code()).collect();
    let doc = json!({ "prefix": "GNV", "count": codes.len(), "codes": codes });
    serde_json::to_string_pretty(&doc).expect("valid json")
}
