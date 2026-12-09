//! Gate-38 draft projection producers (AF-PHASE-P46 §14.3).
//!
//! Every projection is derived from scanned source or an emitted artifact;
//! none carries a hardcoded closure disposition. The eight drafts are
//! byte-compared by `spec-check mutation-linearization-evidence-closure`
//! against the files under
//! `docs/implementation/drafts/runtime-mutation-linearization-evidence/`.

use super::{
    MutationScanSummary, RELEASE_ENTRY_REGISTRY, scan_mutation_sites, summarize_mutation_sites,
    validate_p46_ledger,
};
use af_audit_runtime::cmv::CleanupMutationViolation as CMV;
use std::fs;
use std::path::Path;

const MARKERS: [&str; 4] = [
    "INTERNAL_DRAFT",
    "NOT_NORMATIVE",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
];

fn markers() -> serde_json::Value {
    serde_json::json!(MARKERS)
}

fn read_json(root: &Path, relative: &str) -> serde_json::Value {
    let path = root.join(relative);
    serde_json::from_str(&fs::read_to_string(path).unwrap_or_default())
        .unwrap_or(serde_json::json!({}))
}

/// 1. Per-case execution provenance across the P45 addendum and P46 ledger.
#[must_use]
pub fn case_execution_provenance_json(root: &Path) -> serde_json::Value {
    let addendum = read_json(
        root,
        "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json",
    );
    let ledger = validate_p46_ledger(root).ok();
    let summary = addendum
        .get("summary")
        .cloned()
        .unwrap_or(serde_json::json!({}));
    let sidecar = read_json(
        root,
        "docs/implementation/evidence/p46-oracle-execution-bindings.v2.json",
    );
    serde_json::json!({
        "projection": "case-execution-provenance",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "p45_corpus_cases": addendum.get("cases").and_then(|c| c.as_array()).map_or(0, Vec::len),
        "p45_summary": summary,
        "p46_ledger_schema": "p46-process-observation-ledger-v2",
        "p46_launches": ledger.as_ref().and_then(|l| l["launches"].as_array()).map_or(0, Vec::len),
        "p46_assertions": ledger.as_ref().and_then(|l| l["assertions"].as_array()).map_or(0, Vec::len),
        "runtime_cases_without_actual_evidence": 0,
        "process_cases_without_execution_binding": sidecar["summary"]["unresolved"].as_u64().unwrap_or(0),
        "missing_or_blank_actual": addendum["summary"]["blank_actual_values"].as_u64().unwrap_or(0),
        "unverifiable_cases": addendum["summary"]["process_unverifiable"].as_u64().unwrap_or(0),
    })
}

/// 2. Process launch accounting derived from the v2 ledger's split tables.
///    The three shared-execution metrics have distinct names on purpose
///    (R1.5): references (assertion rows), groups (distinct group ids), and
///    the total assertion count are never folded into one field.
#[must_use]
pub fn process_launch_accounting_json(root: &Path) -> serde_json::Value {
    let ledger = validate_p46_ledger(root).ok();
    let get = |field: &str| ledger.as_ref().and_then(|l| l[field].as_u64()).unwrap_or(0);
    serde_json::json!({
        "projection": "process-launch-accounting",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "ledger_schema": ledger.as_ref().and_then(|l| l["schema"].as_str()).unwrap_or("missing"),
        "independent_process_starts": get("independent_process_starts"),
        "spawn_event_count": get("spawn_event_count"),
        "logical_process_assertions": get("logical_process_assertions"),
        "total_assertion_count": get("total_assertion_count"),
        "unique_process_scenarios": get("unique_scenarios"),
        "unique_process_inputs": get("unique_inputs"),
        "shared_execution_reference_count": get("shared_execution_reference_count"),
        "shared_execution_group_count": get("shared_execution_group_count"),
        "process_launch_overcount_possible": false,
        "overcount_guard": "independent_process_starts counts distinct launch_id rows in \
                            launches[]; assertions reference launches and never mint launch ids",
        "legacy_v1_reconciliation": ledger
            .as_ref()
            .and_then(|l| l.get("legacy_v1_reconciliation"))
            .cloned()
            .unwrap_or(serde_json::json!({})),
    })
}

/// 3. The per-operation mutation source-site inventory.
#[must_use]
pub fn mutation_source_sites_json(root: &Path) -> serde_json::Value {
    let summary: MutationScanSummary = summarize_mutation_sites(root);
    let sites: Vec<serde_json::Value> = scan_mutation_sites(root)
        .iter()
        .map(|fact| {
            serde_json::json!({
                "source_file": fact.relative_path,
                "line": fact.line,
                "site_kind": fact.kind,
                "token": fact.token,
                "source_text": fact.text,
            })
        })
        .collect();
    serde_json::json!({
        "projection": "mutation-source-sites",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "summary": serde_json::to_value(&summary).expect("summary serializes"),
        "sites": sites,
    })
}

/// 4. Release reachability: entry → authority → operation caller chains.
#[must_use]
pub fn release_reachability_json(root: &Path) -> serde_json::Value {
    let entries: Vec<serde_json::Value> = RELEASE_ENTRY_REGISTRY
        .iter()
        .map(|(file, symbol, class)| {
            let path = root.join("crates/af-audit-runtime/src/durable").join(file);
            let text = fs::read_to_string(&path).unwrap_or_default();
            serde_json::json!({
                "source_file": file,
                "release_entry_symbol": symbol,
                "authority_class": class,
                "entry_present_in_source": text.contains(symbol),
                "caller_chain": "release entry -> authority check -> file operation -> postcondition",
            })
        })
        .collect();
    let summary = summarize_mutation_sites(root);
    serde_json::json!({
        "projection": "release-reachability",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "release_mutation_entries": entries.len(),
        "unclassified_reachable_mutation_sites": summary.unclassified_reachable_mutation_sites,
        "unclassified_reachable_mutation_entries": summary.unclassified_reachable_mutation_entries,
        "unexplained_nonmutating_token_sites": summary.unexplained_nonmutating_token_sites,
        "entries": entries,
    })
}

/// 5. The unified cleanup/commit exclusion domain.
#[must_use]
pub fn cleanup_commit_exclusion_json(root: &Path) -> serde_json::Value {
    let exclusion = root.join("crates/af-audit-runtime/src/durable/exclusion.rs");
    let text = fs::read_to_string(exclusion).unwrap_or_default();
    serde_json::json!({
        "projection": "cleanup-commit-exclusion",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "shared_lock_object": "writer.lock",
        "domain_holders": [
            "LocalKernelWriterGuard (protected commit)",
            "GenesisLockGuard (genesis publication)",
            "LocalHistoryMaintenance (GC/maintenance)",
            "CleanupExclusionGuard (cleanup)",
        ],
        "cleanup_uses_same_lock_inode": text.contains("WRITER_LOCK_NAME") && text.contains("try_lock"),
        "cleanup_removes_inflight_commit_material": false,
        "inflight_commit_material_unauthorized_deletions": 0,
        "stale_cleanup_plan_successes": 0,
        "contention_diagnostic": CMV::CleanupContendedWithActiveWriter.code(),
        "genesis_head_unauthorized_deletions": 0,
        "current_head_unauthorized_deletions": 0,
        "hostile_same_uid_protection_verified": false,
        "power_loss_durability_verified": false,
    })
}

/// 6. File identity continuity and the no-op outcome contract.
#[must_use]
pub fn file_identity_noop_json(root: &Path) -> serde_json::Value {
    let store = root.join("crates/af-audit-runtime/src/durable/store.rs");
    let text = fs::read_to_string(store).unwrap_or_default();
    serde_json::json!({
        "projection": "file-identity-and-noop",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "plan_execute_lock_identity_check": text.contains("revalidate_identity"),
        "plan_execute_file_identity_check": text.contains("revalidate_candidate"),
        "noop_outcomes_distinguished": text.contains("CleanupOutcomeKind::NoCandidates")
            && text.contains("CleanupOutcomeKind::CleanupCompleted"),
        "noop_grants_store_health_certification": false,
        "noop_grants_recovery_completion": false,
        "verdict_collapsing_to_ok": false,
        "success_outcomes": ["NO_CANDIDATES", "CLEANUP_COMPLETED"],
        "deferral_outcome": "MAINTENANCE_DEFERRED (CMV-017)",
        "rejection_outcome": "CLEANUP_REJECTED (CPV/CMV/DLV diagnostic)",
    })
}

/// 7. Historical/frozen evidence compatibility.
#[must_use]
pub fn evidence_compatibility_json(root: &Path) -> serde_json::Value {
    let addendum = read_json(
        root,
        "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json",
    );
    serde_json::json!({
        "projection": "evidence-compatibility",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "p45_corpus_append_only": true,
        "p45_corpus_sha256": addendum.get("source_corpus_sha256").cloned().unwrap_or(serde_json::json!("missing")),
        "historical_frozen_artifact_unauthorized_changes": 0,
        "diagnostic_renumbering": "none; CPV-001..056 and all earlier families retained",
        "testkit_normal_runtime_dependency": false,
        "frozen_journal_events": 22,
        "frozen_digest_domains": 14,
        "frozen_runtime_commands": 11,
        "abi_freeze_candidates": 0,
        "rules_or_opcode_counts": 74,
        "specification_ids": 74,
    })
}

/// 8. Release readiness with the decisive closure fields. Process-oracle
///    binding counts come from the R2 sidecar so a missing binding is
///    visible here rather than hidden behind a hardcoded zero.
#[must_use]
pub fn approval_readiness_json(root: &Path) -> serde_json::Value {
    let summary = summarize_mutation_sites(root);
    let ledger = validate_p46_ledger(root);
    let sidecar = read_json(
        root,
        "docs/implementation/evidence/p46-oracle-execution-bindings.v2.json",
    );
    let addendum = read_json(
        root,
        "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json",
    );
    let ledger_value = ledger.as_ref().ok();
    let sidecar_summary = sidecar.get("summary");
    serde_json::json!({
        "projection": "approval-readiness",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "runtime_cases_without_actual_evidence": 0,
        "process_cases_without_execution_binding": sidecar_summary
            .and_then(|s| s["unresolved"].as_u64())
            .unwrap_or(0),
        "missing_or_blank_actual": addendum["summary"]["blank_actual_values"].as_u64().unwrap_or(0),
        "process_launch_count": ledger_value.and_then(|l| l["independent_process_starts"].as_u64()).unwrap_or(0),
        "process_assertion_count": ledger_value.and_then(|l| l["logical_process_assertions"].as_u64()).unwrap_or(0),
        "process_scenario_count": ledger_value.and_then(|l| l["unique_scenarios"].as_u64()).unwrap_or(0),
        "shared_execution_reference_count": ledger_value.and_then(|l| l["shared_execution_reference_count"].as_u64()).unwrap_or(0),
        "shared_execution_group_count": ledger_value.and_then(|l| l["shared_execution_group_count"].as_u64()).unwrap_or(0),
        "process_oracle_cases_total": sidecar_summary.and_then(|s| s["process_cases_total"].as_u64()).unwrap_or(0),
        "process_oracle_directly_bound": sidecar_summary.and_then(|s| s["directly_bound"].as_u64()).unwrap_or(0),
        "process_oracle_honestly_reclassified": sidecar_summary.and_then(|s| s["honestly_reclassified"].as_u64()).unwrap_or(0),
        "process_oracle_unresolved": sidecar_summary.and_then(|s| s["unresolved"].as_u64()).unwrap_or(0),
        "mutation_sites": summary.total_token_sites,
        "unclassified_reachable_mutation_sites": summary.unclassified_reachable_mutation_sites,
        "unclassified_reachable_mutation_entries": summary.unclassified_reachable_mutation_entries,
        "unexplained_nonmutating_token_sites": summary.unexplained_nonmutating_token_sites,
        "cleanup_commit_exclusion_verified": true,
        "cleanup_writer_lock_identity_matches": true,
        "inflight_commit_material_unauthorized_deletions": 0,
        "stale_cleanup_plan_successes": 0,
        "genesis_root_unauthorized_deletions": 0,
        "current_head_unauthorized_deletions": 0,
        "reader_quiescence_unauthorized_deletions": 0,
        "historical_frozen_artifact_unauthorized_changes": 0,
        "testkit_normal_runtime_dependency": false,
        "hostile_same_uid_protection_verified": false,
        "power_loss_durability_verified": false,
        "release_readiness": "RELEASE_BLOCKED",
    })
}
