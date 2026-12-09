//! P35 draft projection producers (gate phase 3).
//!
//! Each projection is deterministic JSON with the same seven required keys
//! (`previous_draft`, `source_rule`, `actual_test`, `evidence_type`,
//! `evidence_level`, `residual_blocker`, `approval_status`) and the internal
//! draft markers. They are byte-compared against the files under
//! `docs/implementation/drafts/runtime-kernel-local-writer-closure/`, which are
//! generated exclusively through `spec-check ... export`. Nothing here is
//! wire-compatible, golden-frozen or ratified.

use af_audit_runtime::klv::KernelLocalWriterViolation as KLV;
use serde_json::json;

fn envelope(
    name: &str,
    source_rule: &str,
    actual_test: &str,
    evidence_type: &str,
    evidence_level: &str,
    residual_blocker: &str,
    extra: &serde_json::Value,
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

/// 1. Kernel lock admission (flock acquisition and contention vocabulary).
#[must_use]
pub fn kernel_lock_admission_json() -> String {
    envelope(
        "kernel-lock-admission",
        "INV-P35-01 exclusive advisory flock via std File::try_lock",
        "KL-01/02/03/14/16, p35_kernel_writer_lock/process, gate R-08",
        "runtime_flock_observation",
        "RUNTIME",
        "advisory only; hostile same-UID process uncontained (KLV-045 open)",
        &json!({
            "klv_family_size": KLV::ALL.len(),
            "acquisition_outcomes": [
                "KERNEL_WRITER_LOCK_ACQUIRED",
                "KERNEL_WRITER_LOCK_CONTENDED",
                "KERNEL_WRITER_LOCK_REJECTED"
            ],
            "contention_conflicts_observed": 0,
        }),
    )
}

/// 2. Writer ownership and verified `(dev, inode)` identity.
#[must_use]
pub fn writer_ownership_json() -> String {
    envelope(
        "writer-ownership",
        "INV-P35-02 lock identity is the held descriptor (dev,inode), not the path",
        "KL-06/07/08, SC-02/03/09, gate R-04/R-18",
        "runtime_identity_revalidation",
        "RUNTIME",
        "path replacement after unlink is detected, not prevented by the kernel",
        &json!({
            "identity_fields": ["device", "inode"],
            "validation_points": ["acquisition", "commit_entry", "before_pointer_publish"],
            "foreign_store_rejected": true,
        }),
    )
}

/// 3. Protected commit linearization and the guardless fail-closed path.
#[must_use]
pub fn commit_linearization_json() -> String {
    envelope(
        "commit-linearization",
        "INV-P35-01/03 every protected file commit requires a held kernel guard",
        "CL-01..08, KL-11..13, SC-01..10, gate R-01/R-02/R-03",
        "runtime_commit_observation",
        "RUNTIME",
        "in-memory commits are intentionally outside the file-lock scope",
        &json!({
            "guardless_success_entries": 0,
            "legacy_commit_disposition": "DLV-006 fail closed, no side effects",
            "double_validation": ["entry validate_commit", "pre-publish revalidate_identity"],
        }),
    )
}

/// 4. Controlled takeover and recovery linearization.
#[must_use]
pub fn takeover_recovery_json() -> String {
    envelope(
        "takeover-recovery",
        "INV-P35-04 takeover revalidates identity/fence without resetting generation",
        "TK-04/05/06 (RUNTIME_TERMINATION), KL-04, gate E-03",
        "controlled_child_termination",
        "RUNTIME_TERMINATION",
        "SIGKILL is process-lifecycle evidence, not power-loss (LCR-044/KLV-047)",
        &json!({
            "takeover_cases": 12,
            "termination_cases": 3,
            "generation_reset_observed": 0,
            "orphan_self_promotion_observed": 0,
        }),
    )
}

/// 5. ACK idempotency and the forbidden ACK-missing inference.
#[must_use]
pub fn ack_idempotency_json() -> String {
    envelope(
        "ack-idempotency",
        "INV-P35-05 ACK UNKNOWN stays query-only; never inferred NOT_APPLIED",
        "TK-07/09/10, KL-12, gate R-15",
        "runtime_fault_injection_and_classification",
        "RUNTIME",
        "no exactly-once claim at the file-store layer (EXTERNAL_EXACTLY_ONCE blocked)",
        &json!({
            "ack_lost_classification": "PUBLISHED_ACK_UNKNOWN",
            "not_applied_inference_rejected": "LCR MissingAckInferredNotApplied",
            "resubmit_semantics": "monotonic new generation, latest pointer recoverable",
        }),
    )
}

/// 6. Release probe independence and semantic coverage.
#[must_use]
pub fn release_probe_integrity_json() -> String {
    envelope(
        "release-probe-integrity",
        "INV-P35-06 each release probe rejects independently on its own span",
        "verify-independent.py 132 legacy + probes 133..144, semantic-coverage.py",
        "independent_compile_evidence",
        "RUNTIME",
        "final target is 144/144; compile probes never alone prove runtime API safety",
        &json!({
            "expected_probe_total": super::EXPECTED_PROBE_TOTAL,
            "environment_errors_required": 0,
            "semantic_statuses": [
                "PRIVATE_BOUNDARY_COMPILE_VERIFIED",
                "ENCAPSULATION_PRIVATE_HELPER",
                "PUBLIC_API_RUNTIME_GUARD_VERIFIED"
            ],
        }),
    )
}

/// 7. Sandbox evidence and ownership-verified cleanup.
#[must_use]
pub fn sandbox_evidence_json() -> String {
    envelope(
        "sandbox-evidence",
        "cleanup removes only run-owned artifacts inside admitted target sandboxes",
        "CU-01..08, gate R-12/R-13/R-14, /tmp inventory 15-tmp-inventory.txt",
        "runtime_filesystem_observation",
        "RUNTIME",
        "historical /tmp residuals inventoried, never name-pattern deleted",
        &json!({
            "sandbox_roots": [
                "target/p35-local-writer",
                "target/p35-gate-sandbox",
                "target/p35-probe-sandbox"
            ],
            "test_tmp_leaks": 0,
            "foreign_owner_cleanup_rejected": true,
            "symlink_escape_rejected": true,
        }),
    )
}

/// 8. Approval readiness and the standing governance blockers.
#[must_use]
pub fn approval_readiness_json() -> String {
    envelope(
        "approval-readiness",
        "advisory cooperative exclusion verified; production elevations stay blocked",
        "KLV-045..048, LCR-044..046, TK-12, gate S-03",
        "structural_governance_pin",
        "STRUCTURAL",
        "hostile protection, power-loss durability, production authority, external exactly-once",
        &json!({
            "advisory_claim_cap": super::ADVISORY_CLAIM_CAP,
            "power_loss_durability": "UNVERIFIED",
            "hostile_same_uid_protection": "UNVERIFIED",
            "production_authority_linearization": "BLOCKED",
            "release_readiness": super::RELEASE_READINESS,
            "governance_counters": {
                "ratified_decisions": 0,
                "field_closed": 0,
                "machine_registered": 0,
                "conformance_frozen": 0
            }
        }),
    )
}
