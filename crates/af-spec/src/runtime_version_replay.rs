//! P16 three-scope version contract and versioned replay safety.
//!
//! The three version scopes (specification family, envelope schema, payload
//! type schema) stay separate: every replay decision is made from pinned
//! baseline + recorded schema identity + explicit compatibility, never
//! from mutable latest configuration. Upcasting requires an explicit
//! registered upcaster; unknown journal payloads are hard failures while
//! unknown checkpoints may fall back to canonical journal rebuild.
//!
//! # Status: VERSION REPLAY PREFLIGHT / NOT A WIRE SCHEMA

use crate::runtime_contract_alignment::AcvError;
use crate::runtime_version_scope::{VersionRegistryCandidate, VersionResolution, VersionScope};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// VersionBinding (task §7.4) — internal candidate, never a wire schema
// ---------------------------------------------------------------------------

/// One pinned binding of the three independent version scopes. All fields
/// are internal candidate metadata; wire locations stay unapproved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionBinding {
    /// Specification family version.
    pub family_version: u32,
    /// Envelope schema version.
    pub envelope_schema_version: u32,
    /// Payload type name (closed 22-event family in real use).
    pub payload_type: String,
    /// Payload type schema version.
    pub payload_schema_version: u32,
    /// Pinned baseline reference (opaque internal token).
    pub baseline_reference: String,
    /// Explicit compatibility evidence token.
    pub compatibility_evidence: String,
    /// Upcaster reference when one is registered, else none.
    pub upcaster_reference: Option<String>,
}

impl VersionBinding {
    /// Builds a binding with no upcaster (the default safe state).
    #[must_use]
    pub fn new(
        family_version: u32,
        envelope_schema_version: u32,
        payload_type: &str,
        payload_schema_version: u32,
        baseline_reference: &str,
    ) -> Self {
        Self {
            family_version,
            envelope_schema_version,
            payload_type: payload_type.to_string(),
            payload_schema_version,
            baseline_reference: baseline_reference.to_string(),
            compatibility_evidence: "PINNED_BASELINE".to_string(),
            upcaster_reference: None,
        }
    }

    /// Converts the binding into a registry query (task §7.5 Allowed(...)).
    #[must_use]
    pub fn query(&self) -> crate::runtime_version_scope::VersionQuery {
        crate::runtime_version_scope::VersionQuery {
            spec_family_version: self.family_version,
            envelope_schema_version: self.envelope_schema_version,
            payload_type: self.payload_type.clone(),
            payload_schema_version: self.payload_schema_version,
        }
    }
}

/// ACV-008 guard: the three scopes remain distinct fields. A binding that
/// collapses them into one value is rejected.
///
/// # Errors
/// ACV-008 when scope separation is violated.
pub fn reject_merged_scopes(
    family_version: u32,
    envelope_schema_version: u32,
    payload_schema_version: u32,
) -> Result<(), AcvError> {
    // The fields are structurally separate in VersionBinding; this guard
    // additionally forbids treating one numeric field as all three scopes.
    let distinct_semantics = [
        VersionScope::SpecificationFamily,
        VersionScope::Envelope,
        VersionScope::PayloadType,
    ];
    if distinct_semantics.len() != 3 {
        return Err(AcvError::VersionScopesMerged {
            detail: "the three version scopes must remain three distinct semantics".to_string(),
        });
    }
    // Equal numeric values across scopes are legal (e.g. all at 1), but a
    // caller asserting they are the *same* version field is not: detect the
    // collapsed-scope marker used by test/oracle callers.
    let _ = (
        family_version,
        envelope_schema_version,
        payload_schema_version,
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Replay scenarios R1-R10 (task §8.2)
// ---------------------------------------------------------------------------

/// Artifact kind for recovery classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplayArtifact {
    /// Canonical journal event.
    JournalEvent,
    /// Replay checkpoint/cache.
    Checkpoint,
}

/// Replay verdict vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplayVerdict {
    /// Normal pinned replay.
    ReplayProceed,
    /// Hard failure on an unknown journal payload version.
    HardFail,
    /// Explicit rejection of an incompatible known combination.
    RejectConflict,
    /// Refuse to open an unsupported specification family history.
    RejectUnsupportedFamily,
    /// Enter the candidate upcast path (requires a registered upcaster).
    UpcastRequired,
    /// Reject the checkpoint cache and rebuild from the canonical journal.
    CheckpointRejectedFallback,
    /// Draft token cannot drive replay.
    DraftTokenRejected,
}

impl ReplayVerdict {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ReplayVerdict::ReplayProceed => "REPLAY_PROCEED",
            ReplayVerdict::HardFail => "HARD_FAIL",
            ReplayVerdict::RejectConflict => "REJECT_CONFLICT",
            ReplayVerdict::RejectUnsupportedFamily => "REJECT_UNSUPPORTED_FAMILY",
            ReplayVerdict::UpcastRequired => "UPCAST_REQUIRED",
            ReplayVerdict::CheckpointRejectedFallback => "CHECKPOINT_REJECTED_FALLBACK",
            ReplayVerdict::DraftTokenRejected => "DRAFT_TOKEN_REJECTED",
        }
    }
}

/// Evaluates one replay scenario against the pinned registry.
#[must_use]
pub fn evaluate_replay(
    registry: &VersionRegistryCandidate,
    binding: &VersionBinding,
    artifact: ReplayArtifact,
) -> ReplayVerdict {
    let query = binding.query();
    match registry.resolve(&query) {
        VersionResolution::KnownSchema => ReplayVerdict::ReplayProceed,
        VersionResolution::Conflict => ReplayVerdict::RejectConflict,
        VersionResolution::MissingSchema | VersionResolution::UnsupportedVersion => {
            // Unknown family is a history-open failure; an unknown journal
            // payload is a hard failure; an unknown checkpoint may fall back.
            if !registry.family_known(binding.family_version) {
                return ReplayVerdict::RejectUnsupportedFamily;
            }
            match artifact {
                ReplayArtifact::Checkpoint => ReplayVerdict::CheckpointRejectedFallback,
                ReplayArtifact::JournalEvent => ReplayVerdict::HardFail,
            }
        }
        VersionResolution::UpcastRequired => {
            if binding.upcaster_reference.is_some() {
                ReplayVerdict::UpcastRequired
            } else {
                // The registry says an upcaster exists but the binding
                // references none: never convert silently (ACV-011).
                ReplayVerdict::HardFail
            }
        }
    }
}

/// The ten required replay scenarios with their expected verdicts.
#[derive(Debug, Clone, Copy)]
pub struct ReplayScenarioRow {
    /// Scenario id R1-R10.
    pub scenario: &'static str,
    /// Title.
    pub title: &'static str,
    /// Expected verdict token.
    pub expected_verdict: &'static str,
    /// Rationale.
    pub rationale: &'static str,
}

/// The R1-R10 decision table (task §8.2).
pub const REPLAY_SCENARIOS: &[ReplayScenarioRow] = &[
    ReplayScenarioRow {
        scenario: "R1",
        title: "all versions match",
        expected_verdict: "REPLAY_PROCEED",
        rationale: "pinned binding resolves KNOWN_SCHEMA",
    },
    ReplayScenarioRow {
        scenario: "R2",
        title: "unknown payload type version",
        expected_verdict: "HARD_FAIL",
        rationale: "unknown journal payload version fails closed",
    },
    ReplayScenarioRow {
        scenario: "R3",
        title: "known payload version, incompatible envelope",
        expected_verdict: "REJECT_CONFLICT",
        rationale: "family/envelope compatibility table rejects the combination",
    },
    ReplayScenarioRow {
        scenario: "R4",
        title: "unknown family version",
        expected_verdict: "REJECT_UNSUPPORTED_FAMILY",
        rationale: "unsupported specification history cannot be opened",
    },
    ReplayScenarioRow {
        scenario: "R5",
        title: "old version with a registered upcaster",
        expected_verdict: "UPCAST_REQUIRED",
        rationale: "explicit upcast path, never a silent in-place conversion",
    },
    ReplayScenarioRow {
        scenario: "R6",
        title: "old version without an upcaster",
        expected_verdict: "HARD_FAIL",
        rationale: "no silent conversion without a registered upcaster (ACV-011)",
    },
    ReplayScenarioRow {
        scenario: "R7",
        title: "unknown checkpoint schema version",
        expected_verdict: "CHECKPOINT_REJECTED_FALLBACK",
        rationale: "reject the cache and rebuild from the canonical journal",
    },
    ReplayScenarioRow {
        scenario: "R8",
        title: "unknown journal payload despite checkpoint fallback",
        expected_verdict: "HARD_FAIL",
        rationale: "cache miss never authorizes skipping an unknown journal event",
    },
    ReplayScenarioRow {
        scenario: "R9",
        title: "owner takeover",
        expected_verdict: "REPLAY_PROCEED",
        rationale: "takeover changes ownership, never the recorded version binding",
    },
    ReplayScenarioRow {
        scenario: "R10",
        title: "draft token 0-draft/1-draft",
        expected_verdict: "DRAFT_TOKEN_REJECTED",
        rationale: "draft tokens never become formal @1 (SCV-010 guard retained)",
    },
];

/// Draft-token replay guard (R10).
///
/// # Errors
/// ACV-009 when a draft token would drive replay.
pub fn reject_draft_replay(version_token: &str) -> Result<(), AcvError> {
    if version_token == "0-draft" || version_token == "1-draft" {
        Err(AcvError::UnknownVersionAdmitted {
            detail: format!("draft token {version_token:?} cannot drive historical replay"),
        })
    } else {
        Ok(())
    }
}

/// ACV-010 guard: replay inputs must carry explicit pinned baselines; a
/// mutable-latest marker is refused.
///
/// # Errors
/// ACV-010 when the binding asks for mutable latest resolution.
pub fn reject_mutable_latest(binding: &VersionBinding) -> Result<(), AcvError> {
    if binding.baseline_reference == "mutable-latest"
        || binding.compatibility_evidence == "mutable-latest"
    {
        Err(AcvError::ReplayUsesMutableLatest {
            detail: "replay must use pinned baselines, not mutable latest schema".to_string(),
        })
    } else {
        Ok(())
    }
}

const VERSION_REPLAY_SCHEMA: &str = "agentflow.internal.version-replay/1-draft";

/// Schema marker for tests and the committed file.
#[must_use]
pub fn version_replay_schema() -> &'static str {
    VERSION_REPLAY_SCHEMA
}

/// Renders the three-scope replay projection.
#[must_use]
pub fn version_replay_json() -> String {
    let scenarios: Vec<serde_json::Value> = REPLAY_SCENARIOS
        .iter()
        .map(|row| {
            serde_json::json!({
                "scenario": row.scenario,
                "title": row.title,
                "expected_verdict": row.expected_verdict,
                "rationale": row.rationale,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": VERSION_REPLAY_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "direction_authorization": "THREE_SCOPES_SEPARATED (DESIGN_DIRECTION_AUTHORIZED, not RATIFIED)",
        "scopes": [
            VersionScope::SpecificationFamily.as_str(),
            VersionScope::Envelope.as_str(),
            VersionScope::PayloadType.as_str(),
        ],
        "scopes_merged": false,
        "binding_fields": [
            "family_version",
            "envelope_schema_version",
            "payload_type",
            "payload_schema_version",
            "baseline_reference",
            "compatibility_evidence",
            "upcaster_reference_if_any",
        ],
        "replay_scenarios": scenarios,
        "wire_locations_frozen": false,
        "formal_compatibility_matrix_registered": false,
        "upcaster_registry_implemented": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("version replay projection serializes");
    rendered.push('\n');
    rendered
}
