//! Draft projections for the evidence-epoch publication gate.
//!
//! Each document is an internal draft. Nothing here is wire-compatible or
//! golden-frozen, and freeze eligibility stays blocked.

use super::{EVIDENCE_RELATIVE, GENERATION_ID, validate_evidence_epoch};
use af_audit_runtime::evidence_epoch::{EvidencePublisher, PublishedGeneration};
use std::path::Path;

#[allow(clippy::needless_pass_by_value)]
fn base(name: &str, body: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "schema": "evidence-epoch-draft-v1",
        "document": name,
        "status": "INTERNAL_DRAFT",
        "wire_compatible": false,
        "golden_frozen": false,
        "freeze_eligibility": "BLOCKED",
        "release_readiness": EvidencePublisher::release_readiness(),
        "power_loss_durability_verified": false,
        "hostile_same_uid_protection_verified": false,
        "body": body,
    })
}

fn loaded(root: &Path) -> Option<PublishedGeneration> {
    PublishedGeneration::load(&root.join(EVIDENCE_RELATIVE), GENERATION_ID).ok()
}

#[must_use]
pub fn logical_launch_identity_json(root: &Path) -> serde_json::Value {
    let launch_count = loaded(root).map_or(0, |value| value.launch_count());
    base(
        "logical-launch-identity",
        serde_json::json!({
            "formula": "eev-launch:{case_id}:{role}:{case_local_sequence}",
            "global_spawn_sequence": false,
            "launch_count": launch_count,
        }),
    )
}

#[must_use]
pub fn case_execution_binding_json(root: &Path) -> serde_json::Value {
    let loaded = loaded(root);
    base(
        "case-execution-binding",
        serde_json::json!({
            "launch_count": loaded.as_ref().map_or(0, PublishedGeneration::launch_count),
            "assertion_count": loaded.as_ref().map_or(0, PublishedGeneration::assertion_count),
            "assertions_mint_launches": false,
        }),
    )
}

#[must_use]
pub fn generation_manifest_json(root: &Path) -> serde_json::Value {
    let loaded = loaded(root);
    base(
        "generation-manifest",
        serde_json::json!({
            "generation_id": loaded.as_ref().map_or("", PublishedGeneration::generation_id),
            "source_tree_identity": loaded.as_ref().map_or("", PublishedGeneration::source_tree_identity),
            "source_revision": loaded.as_ref().map_or("", PublishedGeneration::source_revision),
        }),
    )
}

#[must_use]
pub fn artifact_publication_json(root: &Path) -> serde_json::Value {
    let loaded = loaded(root);
    base(
        "artifact-publication",
        serde_json::json!({
            "publication_status": "PUBLISHED",
            "manifest_sha256": loaded.as_ref().map_or("", PublishedGeneration::manifest_sha256),
            "local_claim": "LOCAL_EVIDENCE_PUBLICATION_CONSISTENCY_ONLY",
        }),
    )
}

#[must_use]
pub fn mixed_generation_rejection_json(root: &Path) -> serde_json::Value {
    let errors = validate_evidence_epoch(root);
    base(
        "mixed-generation-rejection",
        serde_json::json!({
            "mixed_generation_acceptances": errors.iter().filter(|e| e.contains("fixture was accepted")).count(),
            "validation_errors": errors.len(),
        }),
    )
}

#[must_use]
pub fn concurrent_regeneration_json(root: &Path) -> serde_json::Value {
    let summary =
        std::fs::read_to_string(root.join(EVIDENCE_RELATIVE).join("process-summary.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .unwrap_or_else(|| serde_json::json!({}));
    base(
        "concurrent-regeneration",
        serde_json::json!({
            "concurrent_generations": summary.get("concurrent_generations").cloned().unwrap_or(serde_json::json!(0)),
        }),
    )
}

#[must_use]
pub fn historical_compatibility_json(root: &Path) -> serde_json::Value {
    let errors = validate_evidence_epoch(root);
    base(
        "historical-compatibility",
        serde_json::json!({
            "historical_pin_errors": errors.iter().filter(|e| e.contains("historical pin")).count(),
        }),
    )
}

#[must_use]
pub fn approval_readiness_json(root: &Path) -> serde_json::Value {
    let _ = root;
    base(
        "approval-readiness",
        serde_json::json!({
            "release_readiness": "RELEASE_BLOCKED",
            "production_durable_backend": "BLOCKED",
            "hostile_same_uid_protection": "UNVERIFIED",
            "real_power_loss_durability": "UNVERIFIED",
            "ratified_decisions": 0,
            "field_closed": 0,
            "machine_registered": 0,
            "conformance_frozen": 0,
        }),
    )
}
