//! P40 draft projection producers (gate phase 3).
//!
//! Each projection is deterministic JSON with the seven required envelope
//! keys and the internal draft markers. They are byte-compared against the
//! files under
//! `docs/implementation/drafts/runtime-release-bootstrap-entry-closure/`,
//! generated exclusively through `spec-check ... export`. Nothing here is
//! wire-compatible, golden-frozen or ratified.

use af_audit_runtime::ebv::EntryBootstrapViolation as EBV;
use serde_json::{Value, json};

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

const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE: &str = "same-UID hostile process needs OS mandatory access control";
const PROD: &str = "production durable backend/authority remains BLOCKED";
const POWER: &str = "no block-device/power-loss experiment authorized";

/// 1. The audited legacy entry inventory and their fail-closed behavior.
#[must_use]
pub fn legacy_entry_inventory_json() -> String {
    envelope(
        "legacy-entry-inventory",
        "INV-P40-01 legacy open symbols stay nameable but return no protected head",
        "LE-01..LE-16, gate Q-01/Q-02, p39 child legacy-open",
        "legacy_surface_audit",
        "LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED",
        NO_BLOCKER,
        &json!({
            "v1_legacy_entry": "LocalDurableTransactionStore::open",
            "v0_legacy_entry": "LocalFileTransactionStorePrototype::open",
            "v1_committed_head_diagnostic": EBV::LegacyV1OpenUnguardedRejected.code(),
            "v0_committed_head_diagnostic": EBV::LegacyV0OpenUnguardedRejected.code(),
            "legacy_unguarded_protected_success_entries": 0,
            "empty_pointer_behavior": "observational-only-no-handle-no-state",
            "static_classifier": ["classify_v0_static", "classify_v1_static"],
        }),
    )
}

/// 2. The four-level compatibility contract audit.
#[must_use]
pub fn compatibility_contracts_json() -> String {
    envelope(
        "compatibility-contracts",
        "INV-P40-02 distinguish frozen artifacts from historical test expectations",
        "four-level-contract-audit, frozen corpus md5 unchanged",
        "contract_audit",
        "STRUCTURAL_VERIFIED",
        NO_BLOCKER,
        &json!({
            "frozen_machine_artifacts": [
                "historical JSON oracle corpora", "projection drafts", "canonical journal", "hash domain"
            ],
            "historical_test_expectations": "migrated with before/after semantic record",
            "unfrozen_rust_api": "legacy open symbols retained but behavior retired",
            "normative_legacy_success_contract_conflicts": 0,
            "backfitting_rejected": EBV::BackfitEvidenceRejected.code(),
        }),
    )
}

/// 3. The unified protected observation boundary.
#[must_use]
pub fn protected_observation_boundary_json() -> String {
    envelope(
        "protected-observation-boundary",
        "INV-P40-03 one reader-guard boundary for every committed-head recovery",
        "LE-09/LE-15, gate Q-03/Q-04/Q-05/Q-15",
        "protected_boundary",
        "PROTECTED_BOOTSTRAP_SHARED_GUARD_VERIFIED",
        NO_BLOCKER,
        &json!({
            "single_guarded_entry": "VerifiedLocalBootstrapSession",
            "phase_order": [
                "AFTER_BOOTSTRAP_LOCK", "BEFORE_POINTER_READ", "AFTER_POINTER_READ",
                "BEFORE_GENERATION_OPEN", "AFTER_GENERATION_OPEN",
                "BEFORE_SNAPSHOT_DECODE", "AFTER_SNAPSHOT_DECODE", "BEFORE_GUARD_RELEASE"
            ],
            "pointer_before_guard_successes": 0,
            "generation_open_without_guard_successes": 0,
            "snapshot_decode_after_guard_release_successes": 0,
            "requires_reader_guard": true,
        }),
    )
}

/// 4. Classifier non-authority and TOCTOU revalidation.
#[must_use]
pub fn classifier_authority_json() -> String {
    envelope(
        "classifier-authority",
        "INV-P40-04 unlocked classifiers are observational only",
        "CT-01..CT-12, gate Q-07/Q-08",
        "classifier_toctou",
        "CLASSIFIER_TOCTOU_REVALIDATION_VERIFIED",
        NO_BLOCKER,
        &json!({
            "classifier_result_grants_write_authority": false,
            "classifier_result_grants_recovery_authority": false,
            "empty_to_safe_initialize": "REJECTED",
            "ready_to_recovery_authority": "REJECTED",
            "lock_available_to_writer_authority": "REJECTED",
            "concurrent_initialization_split": EBV::ConcurrentInitializationLockObjectSplit.code(),
            "revalidation": "authoritative decision re-runs under the reader guard",
        }),
    )
}

/// 5. Recovery error / forbidden fallback closure.
#[must_use]
pub fn error_fallback_closure_json() -> String {
    envelope(
        "error-fallback-closure",
        "INV-P40-05 no forbidden failure mapping has a success producer",
        "ER-01..ER-07, RG-12, gate Q-09/Q-11/Q-12",
        "recovery_fallback",
        "RECOVERY_FALLBACK_REJECTION_VERIFIED",
        NO_BLOCKER,
        &json!({
            "legacy_open_rejected_to_empty_store": "REJECT",
            "lock_busy_to_no_commit": "REJECT",
            "missing_pointer_to_not_applied": "REJECT",
            "snapshot_corrupt_to_safe_replay": "REJECT",
            "legacy_v0_to_v1_empty_history": "REJECT",
            "ack_unknown_to_not_applied": "REJECT",
            "v0_implicit_upgrade": "REJECT",
            "history_unknown": "stays explicit",
        }),
    )
}

/// 6. Release-surface reachability and feature closure.
#[must_use]
pub fn release_surface_coverage_json() -> String {
    envelope(
        "release-surface-coverage",
        "INV-P40-06 no feature, shim or wrapper reopens an unguarded path",
        "RC-01..RC-06, release probes 193..204, all-features build",
        "release_surface_audit",
        "STRUCTURAL_VERIFIED",
        NO_BLOCKER,
        &json!({
            "independent_release_probes": 204,
            "compile_probe_is_not_runtime_proof": EBV::CompileProbeNotRuntimeRejection.code(),
            "all_features_reopens_legacy_success": false,
            "compatibility_shim_bypass": "REJECTED",
            "unguarded_reexport": "REJECTED",
            "unexplained_bootstrap_success_entries": 0,
            "runtime_negative_harness": "LE-01..LE-16",
        }),
    )
}

/// 7. Historical compatibility / frozen evidence integrity.
#[must_use]
pub fn historical_compatibility_json() -> String {
    envelope(
        "historical-compatibility",
        "INV-P40-07 frozen machine artifacts stay byte-identical",
        "historical corpus md5, gate S-03",
        "frozen_evidence",
        "STRUCTURAL_VERIFIED",
        NO_BLOCKER,
        &json!({
            "p18_to_p39_oracle_corpora": "byte-identical",
            "p18_to_p39_projection_drafts": "byte-identical",
            "journal_events": 22,
            "opcode_domains": 14,
            "specification_ids": 74,
            "rules": 531,
            "static_classification_authority": EBV::StaticClassificationNotRecoveryAuthority.code(),
        }),
    )
}

/// 8. Approval readiness / governance non-claims.
#[must_use]
pub fn approval_readiness_json() -> String {
    envelope(
        "approval-readiness",
        "INV-P40-08 the local closure never expands the production claim",
        "governance pins, gate S-04, overclaim probes",
        "governance",
        "STRUCTURAL_VERIFIED",
        HOSTILE,
        &json!({
            "release_readiness": "RELEASE_BLOCKED",
            "hostile_same_uid_protection_verified": false,
            "production_read_linearization_verified": false,
            "power_loss_durability_verified": false,
            "local_closure_not_linearization": EBV::LocalClosureNotProductionLinearization.code(),
            "release_readiness_pin": EBV::ReleaseReadinessRemainsBlocked.code(),
            "production_backend_blocker": PROD,
            "power_loss_blocker": POWER,
        }),
    )
}
