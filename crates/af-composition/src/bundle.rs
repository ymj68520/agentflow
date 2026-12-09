//! Experimental, read-only replay bundle and its new-process verification.
//!
//! # What this is
//!
//! A replay bundle binds the complete evidence needed to re-verify one run
//! outside the process that executed it:
//!
//! * the full workflow document and the admitted run inputs;
//! * the sealed admission identities (PlanCore/IR/LockGraph digests, reducer
//!   closure revision, semantics version, component pins, resolution token);
//! * every committed journal envelope with its payload, dedupe and integrity
//!   digests;
//! * the committed-turn count and the live/full-replay projection digests.
//!
//! # What this is not
//!
//! The frozen per-event payload AFIDL schemas are not materialized, so a
//! fresh process cannot reconstruct a [`af_durability::DurabilityStore`] from
//! the bundle. This module therefore never claims store restore, checkpoint
//! restore or production durability. New-process verification re-binds the
//! document through the real compile world, recomputes every envelope
//! integrity digest from its recorded `(seq, event type, payload digest)`,
//! checks the frozen event family, contiguity, uniqueness and run-identity
//! binding, and confirms the projection evidence. The reducer-state full
//! replay itself remains the in-process, handler-free
//! [`crate::RunRepository::replay_recorded`] path.
//!
//! A summary-only run record ([`crate::RUN_RECORD_FORMAT`]) is refused: it
//! lacks the journal digests and must never be used as a recovery input.

use crate::compile::CompileWorld;
use crate::document::WorkflowDocument;
use crate::error::CompositionError;
use af_durability::journal::internal_sha2;
use af_spec::opcodes::JOURNAL_EVENT_FAMILY;
use serde_json::Value;

/// Format token. A different token is refused.
pub const REPLAY_BUNDLE_FORMAT: &str = "agentflow.replay-bundle.experimental";
/// Format version. Later versions are separately admitted.
pub const REPLAY_BUNDLE_FORMAT_VERSION: u64 = 1;
/// Scope token every bundle carries.
pub const REPLAY_BUNDLE_SCOPE: &str = "in_process_read_only_replay_bundle";
/// Maturity marker for cross-process semantic replay.
///
/// Cross-process *semantic* replay would mean a fresh process rebuilds
/// reducer state by re-executing the reference reducer over full event
/// payloads. That is blocked while the frozen per-event payload AFIDL schemas
/// are not materialized: this bundle's digest equality is integrity
/// verification of recorded envelopes and projections, not a reducer
/// re-execution. The marker is embedded in every exported bundle and checked
/// during verification, so the boundary cannot be silently upgraded.
pub const SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED: &str = "SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED";

/// One successful bundle verification. All fields are observations, and the
/// check list makes every pass independently auditable.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleVerification {
    /// Run identity bound by every journal envelope.
    pub run_id: String,
    /// Number of journal envelopes verified.
    pub events: usize,
    /// Re-bound PlanCore digest equals the bundle admission.
    pub plan_digest_match: bool,
    /// Re-bound IR digest equals the bundle admission.
    pub ir_digest_match: bool,
    /// Reducer closure revision equals the bundle admission.
    pub reducer_revision_match: bool,
    /// Semantics version equals the bundle admission.
    pub semantics_match: bool,
    /// Every envelope integrity digest recomputed correctly.
    pub integrity_ok: bool,
    /// The recorded live and full-replay projections agree.
    pub projections_match: bool,
    /// Independent check names and outcomes, in execution order.
    pub checks: Vec<(String, bool)>,
    /// Always zero: verification never invokes a component.
    pub handler_calls: usize,
}

impl BundleVerification {
    /// Whether every check passed.
    #[must_use]
    pub fn all_checks_pass(&self) -> bool {
        self.plan_digest_match
            && self.ir_digest_match
            && self.reducer_revision_match
            && self.semantics_match
            && self.integrity_ok
            && self.projections_match
            && self.checks.iter().all(|(_, ok)| *ok)
    }
}

/// Builds the bundle JSON for one terminal run from its repository record.
///
/// # Errors
/// [`CompositionError`] when an envelope lacks a digest (never for a store
/// built by this crate).
pub(crate) fn bundle_json(
    record: &crate::runrepo::RunRecord,
    terminal: &crate::runrepo::TerminalRecord,
) -> String {
    let journal = terminal
        .store
        .journal()
        .iter()
        .map(|envelope| {
            serde_json::json!({
                "seq": envelope.journal_seq,
                "event_type": envelope.event_type,
                "event_key": envelope.event_key,
                "event_id": envelope.event_id,
                "run_id": envelope.run_id,
                "epoch": envelope.execution_epoch,
                "source": envelope.source,
                "target": envelope.target,
                "payload_digest_hex": hex_bytes(&envelope.payload_digest),
                "dedupe_digest_hex": hex_bytes(&envelope.dedupe_digest),
                "integrity_digest_hex": hex_bytes(&envelope.integrity_digest()),
            })
        })
        .collect::<Vec<_>>();
    let document: Value = serde_json::from_str(&record.document.export()).expect("document json");
    let bundle = serde_json::json!({
        "format": REPLAY_BUNDLE_FORMAT,
        "format_version": REPLAY_BUNDLE_FORMAT_VERSION,
        "scope": REPLAY_BUNDLE_SCOPE,
        "cross_process_restore": false,
        "semantic_replay": SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED,
        "run_id": terminal.report.run_id,
        "execution_epoch": 0,
        "document": document,
        "inputs": record.inputs,
        "admission": {
            "plan_digest_hex": terminal.snapshot.plan_digest_hex,
            "ir_digest_hex": terminal.snapshot.ir_digest_hex,
            "lock_graph_digest_hex": terminal.snapshot.lock_graph_digest_hex,
            "reducer_revision": terminal.snapshot.reducer_revision,
            "semantics_version": terminal.snapshot.semantics_version,
            "max_task_attempts": terminal.snapshot.max_task_attempts,
            "component_contract_pins": terminal.snapshot.component_contract_pins,
            "resolution_snapshot": terminal.snapshot.resolution_snapshot,
        },
        "journal": journal,
        "turns": terminal.report.turns,
        "live_projection_hex": terminal.report.live_projection_hex,
        "replay_projection_hex": terminal.report.replay_projection_hex,
        "recovery_matches": terminal.report.recovery_matches,
        "non_claims": [
            "read-only evidence bundle; no DurabilityStore is reconstructed",
            "cross_process_checkpoint_restore=blocked",
            "full reducer replay is verified in-process with zero handlers",
            "simulated local components, not a production agent platform",
        ],
        "release": "RELEASE_BLOCKED",
    });
    bundle.to_string()
}

/// Verifies a replay bundle in a fresh process without invoking any handler.
///
/// # Errors
/// [`CompositionError`] with a stable code for every tamper or binding
/// failure listed in the module docs.
pub fn verify_bundle(
    world: &CompileWorld,
    bundle_text: &str,
) -> Result<BundleVerification, CompositionError> {
    let value: Value = serde_json::from_str(bundle_text)
        .map_err(|error| CompositionError::new("bundle_json_rejected", error.to_string()))?;
    // A summary run record must never be accepted as a recovery input.
    match value.get("format").and_then(Value::as_str) {
        Some(REPLAY_BUNDLE_FORMAT) => {}
        Some(crate::RUN_RECORD_FORMAT) => {
            return Err(CompositionError::new(
                "bundle_summary_only_refused",
                "a run record carries no journal payloads; it is not a replay input",
            ));
        }
        Some(other) => {
            return Err(CompositionError::new(
                "bundle_format_rejected",
                format!("format {other} is not {REPLAY_BUNDLE_FORMAT}"),
            ));
        }
        None => {
            return Err(CompositionError::new(
                "bundle_format_rejected",
                "bundle has no format token",
            ));
        }
    }
    if value["format_version"].as_u64() != Some(REPLAY_BUNDLE_FORMAT_VERSION) {
        return Err(CompositionError::new(
            "bundle_format_rejected",
            "unsupported replay bundle format version",
        ));
    }
    if value["scope"] != REPLAY_BUNDLE_SCOPE {
        return Err(CompositionError::new(
            "bundle_scope_rejected",
            "the bundle scope token is not the read-only replay scope",
        ));
    }
    if value["cross_process_restore"] != Value::Bool(false) {
        return Err(CompositionError::new(
            "bundle_claim_rejected",
            "a replay bundle must not claim cross-process restore",
        ));
    }
    if value["semantic_replay"] != SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED {
        return Err(CompositionError::new(
            "bundle_claim_rejected",
            "semantic replay maturity marker is missing or no longer blocked",
        ));
    }
    let run_id = value["run_id"]
        .as_str()
        .ok_or_else(|| CompositionError::new("bundle_field_rejected", "missing run_id"))?
        .to_owned();
    let mut checks = Vec::new();

    // 1. Re-bind the document through the real compile world.
    let document_value = value
        .get("document")
        .ok_or_else(|| CompositionError::new("bundle_field_rejected", "missing document"))?;
    let document = WorkflowDocument::parse(&document_value.to_string())?;
    let admission = crate::inspect_document(world, &document)?;
    let admission_block = value
        .get("admission")
        .ok_or_else(|| CompositionError::new("bundle_field_rejected", "missing admission"))?;
    let plan_digest_match =
        admission.plan_digest_hex() == admission_block["plan_digest_hex"].as_str().unwrap_or("");
    let ir_digest_match =
        admission.ir_digest_hex() == admission_block["ir_digest_hex"].as_str().unwrap_or("");
    let reducer_revision_match =
        admission.reducer_revision() == admission_block["reducer_revision"].as_str().unwrap_or("");
    let semantics_match = admission.semantics_version()
        == admission_block["semantics_version"].as_str().unwrap_or("");
    checks.push(("plan_digest_rebound".to_owned(), plan_digest_match));
    checks.push(("ir_digest_rebound".to_owned(), ir_digest_match));
    checks.push(("reducer_revision_bound".to_owned(), reducer_revision_match));
    checks.push(("semantics_version_bound".to_owned(), semantics_match));
    if !plan_digest_match {
        return Err(CompositionError::new(
            "bundle_admission_mismatch",
            "the embedded document no longer compiles to the sealed PlanCore digest",
        ));
    }
    if !ir_digest_match {
        return Err(CompositionError::new(
            "bundle_admission_mismatch",
            "the semantic IR digest changed against the bundle admission",
        ));
    }
    if !reducer_revision_match || !semantics_match {
        return Err(CompositionError::new(
            "bundle_version_mismatch",
            "reducer revision or semantics version does not bind the current runtime",
        ));
    }

    // 2. Structural and integrity verification of every envelope.
    let journal = value
        .get("journal")
        .and_then(Value::as_array)
        .ok_or_else(|| CompositionError::new("bundle_field_rejected", "missing journal array"))?;
    if journal.is_empty() {
        return Err(CompositionError::new(
            "bundle_journal_rejected",
            "a replay bundle must carry the full journal",
        ));
    }
    let mut seen_ids = std::collections::BTreeSet::new();
    let mut seen_keys = std::collections::BTreeSet::new();
    let mut integrity_ok = true;
    let mut family_ok = true;
    let mut identity_ok = true;
    for (index, event) in journal.iter().enumerate() {
        let expected_seq = u64::try_from(index).map_or(0, |seq| seq + 1);
        let seq = event["seq"].as_u64().ok_or_else(|| {
            CompositionError::new("bundle_journal_rejected", "event seq is not an integer")
        })?;
        if seq != expected_seq {
            return Err(CompositionError::new(
                "bundle_journal_rejected",
                format!(
                    "journal seq {seq} at position {} is not contiguous (expected {expected_seq})",
                    index + 1
                ),
            ));
        }
        let event_id = event["event_id"].as_str().unwrap_or("");
        let event_key = event["event_key"].as_str().unwrap_or("");
        if !seen_ids.insert(event_id.to_owned()) {
            return Err(CompositionError::new(
                "bundle_journal_rejected",
                format!("duplicate event_id {event_id} at seq {seq}"),
            ));
        }
        if !seen_keys.insert(event_key.to_owned()) {
            return Err(CompositionError::new(
                "bundle_journal_rejected",
                format!("duplicate event_key {event_key} at seq {seq}"),
            ));
        }
        if event["run_id"].as_str() != Some(run_id.as_str()) {
            identity_ok = false;
        }
        let event_type = event["event_type"].as_str().unwrap_or("");
        if !JOURNAL_EVENT_FAMILY.contains(&event_type) {
            family_ok = false;
        }
        let Some(payload_digest) = decode_hex(&event["payload_digest_hex"]) else {
            return Err(CompositionError::new(
                "bundle_journal_rejected",
                format!("seq {seq} has an invalid payload digest"),
            ));
        };
        let recorded_integrity = event["integrity_digest_hex"].as_str().unwrap_or("");
        let mut material = Vec::new();
        material.extend_from_slice(&seq.to_be_bytes());
        material.extend_from_slice(event_type.as_bytes());
        material.push(0);
        material.extend_from_slice(&payload_digest);
        let recomputed = hex_bytes(&internal_sha2(&material));
        if recomputed != recorded_integrity {
            integrity_ok = false;
        }
    }
    checks.push(("journal_contiguous".to_owned(), true));
    checks.push(("event_identity_unique".to_owned(), true));
    checks.push(("journal_run_binding".to_owned(), identity_ok));
    checks.push(("event_family_frozen".to_owned(), family_ok));
    checks.push(("integrity_digests".to_owned(), integrity_ok));
    if !identity_ok {
        return Err(CompositionError::new(
            "bundle_cross_run_rejected",
            "a journal envelope is bound to a different run id",
        ));
    }
    if !family_ok {
        return Err(CompositionError::new(
            "bundle_event_family_rejected",
            "an event type is outside the frozen 22-name journal family",
        ));
    }
    if !integrity_ok {
        return Err(CompositionError::new(
            "bundle_integrity_failed",
            "an envelope integrity digest does not recompute; payload tampering or reordering",
        ));
    }

    // 3. Projection evidence produced in-process by handler-free full replay.
    let live = value["live_projection_hex"].as_str().unwrap_or("");
    let replay = value["replay_projection_hex"].as_str().unwrap_or("");
    let projections_match =
        value["recovery_matches"] == Value::Bool(true) && !live.is_empty() && live == replay;
    checks.push(("projection_evidence".to_owned(), projections_match));
    if !projections_match {
        return Err(CompositionError::new(
            "bundle_projection_rejected",
            "the recorded live and replay projections do not agree",
        ));
    }
    Ok(BundleVerification {
        run_id,
        events: journal.len(),
        plan_digest_match,
        ir_digest_match,
        reducer_revision_match,
        semantics_match,
        integrity_ok,
        projections_match,
        checks,
        handler_calls: 0,
    })
}

fn decode_hex(value: &Value) -> Option<Vec<u8>> {
    let text = value.as_str()?;
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).ok())
        .collect()
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[usize::from(byte >> 4)] as char);
        encoded.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    encoded
}
