//! Gate 36 draft projections (§14.3, eight byte-stable JSON artifacts).
//!
//! Every projection is deterministic and self-contained: counts and tokens
//! are derived from the registered MSV family and F56/T32 matrix rather than
//! from a live sandbox, so repeated gate runs produce identical bytes.

use af_audit_runtime::msv::MutationSurfaceViolation as MSV;
use af_audit_runtime::p44_matrix::{p44_fault_matrix, p44_threat_matrix};
use serde_json::json;

fn gate_status_markers() -> serde_json::Value {
    json!([
        "INTERNAL_DRAFT",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN"
    ])
}

/// 1. Global release mutation entry inventory (19 fields).
///
/// P45 EA-01 correction: the v1 draft conflated F56 matrix rows with real
/// filesystem call sites (`entry_count=56`) and hardcoded both
/// `unclassified_mutation_entries=0` and `disposition=CLOSED` even when the
/// computed classification predicate was false. Schema v2 reports matrix
/// rows and source-scanned sites separately and derives every closure
/// field; `CLOSED` is emitted only when all predicates hold.
#[must_use]
pub fn release_entry_inventory_json(root: &std::path::Path) -> serde_json::Value {
    let faults = p44_fault_matrix();
    let authority_classes = [
        "AUTHORIZED_GENESIS",
        "AUTHORIZED_PROTECTED_COMMIT",
        "AUTHORIZED_MAINTENANCE",
        "AUTHORIZED_OWNED_CLEANUP",
        "NON_MUTATING_OBSERVATION",
        "TEST_ONLY_NON_RELEASE",
    ];
    let canonical: std::collections::BTreeSet<&str> = authority_classes.into_iter().collect();
    let matrix_rows_canonical = faults
        .iter()
        .all(|row| canonical.contains(row.authority_class));
    let (scanned_entries, unclassified) =
        crate::runtime_cleanup_provenance::scan_mutation_entries(root);
    let production_sites: usize = scanned_entries
        .iter()
        .map(|entry| entry.production_token_sites)
        .sum();
    let all_entries_classified = matrix_rows_canonical
        && unclassified == 0
        && scanned_entries
            .iter()
            .all(|entry| entry.authority_class != "UNCLASSIFIED");
    let inventory_consistency_verified = all_entries_classified
        && scanned_entries
            .iter()
            .all(|entry| entry.production_token_sites > 0);
    json!({
        "schema": "p45-release-entry-inventory-v2",
        "status_markers": gate_status_markers(),
        "fault_matrix_rows": faults.len(),
        "registered_mutation_files": scanned_entries.len(),
        "actual_fs_mutation_call_sites": production_sites,
        "authority_classes": authority_classes,
        "all_entries_classified": all_entries_classified,
        "unclassified_mutation_entries": unclassified,
        "inventory_consistency_verified": inventory_consistency_verified,
        "release_reachable_v0_fixture_mutators": 0,
        "release_reachable_v1_fixture_mutators": 0,
        "store_identity_required": true,
        "lock_identity_required": true,
        "genesis_identity_required": true,
        "disk_head_required": true,
        "owner_marker_required_for_cleanup": true,
        "genesis_protected_in_maintenance": "GAV-025..032",
        "genesis_protected_in_owned_cleanup": MSV::CleanupGenesisProofPreserved.code(),
        "head_protected_in_owned_cleanup": MSV::CleanupCurrentHeadPreserved.code(),
        "deletion_paths": ["safe_cleanup", "crash_safe_cleanup", "LocalHistoryMaintenance::execute"],
        "side_effect_accounting": "rejections publish no pointer/generation/index",
        "actual_test": "p44_mutation_surface MU-16 + gate-37 source scanner",
        "v1_generation": "docs/implementation/evidence/p45-projection-history/runtime-release-mutation-surface/release-entry-inventory.p44-v1-generation.json",
        "disposition": if inventory_consistency_verified { "CLOSED" } else { "OPEN" }
    })
}

/// 2. Fixture compilation boundary.
#[must_use]
pub fn fixture_compilation_boundary_json() -> serde_json::Value {
    json!({
        "schema": "p44-fixture-compilation-boundary-v1",
        "status_markers": gate_status_markers(),
        "v0_fixture_contract": "V0_FIXTURE_NOT_EXTERNALLY_CALLABLE",
        "v1_fixture_contract": "V1_FIXTURE_NOT_EXTERNALLY_CALLABLE",
        "removed_methods": [
            "LocalFileTransactionStorePrototype::publish_historical_v0_fixture",
            "LocalDurableTransactionStore::publish_historical_v1_fixture"
        ],
        "external_diagnostic": "E0599 own-span method-not-found",
        "all_features_escape": false,
        "release_profile_escape": false,
        "feature_gated_writer_exists": false,
        "testkit_crate": "af-audit-runtime-testkit",
        "testkit_publish": false,
        "runtime_dependency_direction": "testkit -> af-audit-runtime only",
        "runtime_reference": "dev-dependency only",
        "pure_encoder_module": "af_audit_runtime::durable::legacy_format",
        "pure_encoder_filesystem_api": "none",
        "compile_harness": "tools/p44-fixture-reachability (FE-01..FE-12)"
    })
}

/// 3. Genesis publication authority.
#[must_use]
pub fn genesis_publication_authority_json() -> serde_json::Value {
    json!({
        "schema": "p44-genesis-publication-authority-v1",
        "status_markers": gate_status_markers(),
        "authorized_entry": "initialize_store_genesis / GenesisAdmission::publish",
        "lock_contract": "GenesisLockGuard O_EXCL create + exclusive flock",
        "under_lock_reinspection": true,
        "genesis_generation": 1,
        "publication_discipline": "temp write + sync + rename + dir sync + pointer rename",
        "second_genesis": "rejected (GNV/GHV)",
        "fixture_genesis_promotion": MSV::FixtureCannotBecomeGenesis.code(),
        "implicit_migration": "rejected",
        "zero_side_effect_on_rejection": true,
        "actual_test": "xp06/pv11/p41 first-creation suite"
    })
}

/// 4. Protected commit authority.
#[must_use]
pub fn protected_commit_authority_json() -> serde_json::Value {
    json!({
        "schema": "p44-protected-commit-authority-v1",
        "status_markers": gate_status_markers(),
        "sole_accepting_entry": "commit_with_local_store_authority",
        "required_token": "VerifiedLocalStoreAuthority",
        "mint_path": "resolve_local_store_authority over verified genesis lineage",
        "pre_publish_check": "revalidate_for_commit (proof, lock inode, disk head)",
        "post_publish_check": "verify_proof_intact",
        "retired_v1_entry": "GAV-001",
        "retired_v0_entry": "GAV-002",
        "direct_pointer_replacement": MSV::DirectPointerReplacementRejected.code(),
        "direct_generation_publication": MSV::UnauthorizedGenerationPublication.code(),
        "valid_bytes_are_not_authority": MSV::ValidBytesAreNotAuthority.code(),
        "actual_test": "p43 WA / p44 PV / gate-36 R-01..R-04"
    })
}

/// 5. Maintenance and cleanup boundary.
#[must_use]
pub fn maintenance_cleanup_boundary_json() -> serde_json::Value {
    json!({
        "schema": "p44-maintenance-cleanup-boundary-v1",
        "status_markers": gate_status_markers(),
        "maintenance_entry": "LocalHistoryMaintenance::plan + execute",
        "maintenance_authority": "kernel guard + quiescence + stale-plan revalidation",
        "engine_genesis_protection": "GAV-025..032",
        "owned_cleanup_entry": "safe_cleanup",
        "v1_lineage_cleanup_preserves": ["generations/gen-1.snap", "current pointer head"],
        "legacy_v0_cleanup_semantics": "P33 owned cleanup retained (no genesis proof)",
        "crash_cleanup_entry": "crash_safe_cleanup",
        "crash_cleanup_allowlist": "registered, pointer-orphan generations only",
        "symlink_escape": MSV::SymlinkEscapeCleanupRejected.code(),
        "unknown_owner_preserved": MSV::UnknownOwnerFilePreserved.code(),
        "foreign_run_preserved": MSV::ForeignRunFilePreserved.code(),
        "repeated_cleanup_scope": MSV::RepeatedCleanupNoScopeExpansion.code(),
        "actual_test": "p44_cleanup_boundary DL-01..DL-08"
    })
}

/// 6. Store provenance classification.
#[must_use]
pub fn store_provenance_json() -> serde_json::Value {
    json!({
        "schema": "p44-store-provenance-v1",
        "status_markers": gate_status_markers(),
        "classes": [
            "Unprovisioned",
            "NewlyVerifiedGenesisStore",
            "ExistingValidLegacyV1Store",
            "LegacyV0ReadOnly",
            "Corrupted"
        ],
        "fixture_v0_class": "LegacyV0ReadOnly",
        "fixture_v1_class": "ExistingValidLegacyV1Store",
        "digest_is_not_authentication": MSV::SnapshotDigestIsNotAuthentication.code(),
        "fixture_to_genesis_promotion": MSV::FixtureCannotBecomeGenesis.code(),
        "fixture_to_authority_promotion": MSV::FixtureCannotMintStoreAuthority.code(),
        "foreign_namespace": MSV::ForeignStoreIdentityRejected.code(),
        "implicit_legacy_migration": MSV::LegacyFormatNoImplicitMigration.code(),
        "actual_test": "p44_store_provenance PV-01..PV-16"
    })
}

/// 7. Cross-process mutation evidence.
#[must_use]
pub fn cross_process_mutation_json() -> serde_json::Value {
    json!({
        "schema": "p44-cross-process-mutation-v1",
        "status_markers": gate_status_markers(),
        "independent_process": "p42-handoff-child",
        "positive_chain": "genesis -> handoff -> authority commit -> gc -> reopen",
        "negative_chain": [
            "legacy-v1 -> GAV-001",
            "wrong-handoff -> GHV",
            "fixture handoff -> GHV (no promotion)",
            "second genesis -> GNV/GHV"
        ],
        "genesis_survives_process_gc": true,
        "controlled_termination_gate": "AF_P34_ENABLE_CRASH_EXPERIMENT",
        "sigkill_without_gate": "NOT_RUN (honest non-claim)",
        "process_evidence_requirement": MSV::ProcessCaseNeedsChildEvidence.code(),
        "actual_test": "p44_cross_process XP-01..XP-07"
    })
}

/// 8. Release readiness and governance non-claims.
#[must_use]
pub fn release_readiness_json() -> serde_json::Value {
    let codes: Vec<&str> = MSV::ALL.iter().map(|msv| msv.code()).collect();
    let groups = json!({
        "fixture_release_exposure": "MSV-001..008",
        "unauthorized_snapshot_pointer": "MSV-009..016",
        "mutation_authority_classification": "MSV-017..024",
        "store_provenance_identity": "MSV-025..032",
        "cleanup_reclamation": "MSV-033..040",
        "cargo_feature_api_reachability": "MSV-041..048",
        "evidence_compatibility": "MSV-049..053",
        "governance_overclaim": "MSV-054..056"
    });
    json!({
        "schema": "p44-release-readiness-v1",
        "status_markers": gate_status_markers(),
        "release_readiness": "RELEASE_BLOCKED",
        "diagnostic_family": "MSV",
        "code_count": codes.len(),
        "first_code": codes.first().copied().unwrap_or(""),
        "last_code": codes.last().copied().unwrap_or(""),
        "groups": groups,
        "fault_matrix_rows": p44_fault_matrix().len(),
        "threat_matrix_rows": p44_threat_matrix().len(),
        "non_claims": {
            "hostile_same_uid_protection": MSV::HostileSameUidProtectionUnverified.code(),
            "production_authority": MSV::ProductionAuthorityOverclaimBlocked.code(),
            "power_loss_durability": MSV::PowerLossDurabilityOverclaimBlocked.code()
        },
        "release_probe_total": super::EXPECTED_PROBE_TOTAL,
        "independent_oracle_cases": super::EXPECTED_ORACLE_CASES
    })
}
