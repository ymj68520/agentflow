//! P15 version-scope closure (ND-11/C-A).
//!
//! The u32 version primitive and unknown-version fail-closed behavior are a
//! user-authorized design direction; the *scope* of a version — envelope,
//! payload type or specification family — is explicitly unapproved. This
//! module keeps the three scopes separate, models a non-normative version
//! resolution candidate and pins the replay-safety invariants without
//! merging the scopes into one field or promoting draft tokens.
//!
//! # Status: VERSION SCOPE PREFLIGHT / NOT A NORMATIVE REGISTER

use crate::runtime_schema_closure::ScvError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

// ---------------------------------------------------------------------------
// Three version scopes (task §8.1) — never merged
// ---------------------------------------------------------------------------

/// The layer a schema version belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum VersionScope {
    /// Version of the whole envelope machine structure.
    Envelope,
    /// Version of one event payload type's schema.
    PayloadType,
    /// Version of the journal specification family.
    SpecificationFamily,
}

impl VersionScope {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            VersionScope::Envelope => "ENVELOPE",
            VersionScope::PayloadType => "PAYLOAD_TYPE",
            VersionScope::SpecificationFamily => "SPECIFICATION_FAMILY",
        }
    }
    /// All three scopes in fixed order.
    pub const ALL: [VersionScope; 3] = [
        VersionScope::Envelope,
        VersionScope::PayloadType,
        VersionScope::SpecificationFamily,
    ];
}

/// One row of the three-scope comparison (task §8.1).
#[derive(Debug, Clone, Copy)]
pub struct VersionScopeRow {
    /// Scope.
    pub scope: VersionScope,
    /// What the version controls.
    pub controls: &'static str,
    /// Whether it can be upgraded independently.
    pub independent_upgrade: bool,
    /// Replay impact of an upgrade.
    pub replay_impact: &'static str,
    /// Upcaster requirement at upgrade.
    pub upcaster_requirement: &'static str,
    /// Layer at which an unknown version is rejected.
    pub unknown_rejection_layer: &'static str,
}

/// The three-scope comparison. The scopes coexist; merging them would lose
/// the independent payload-type upgrade path and is explicitly denied.
pub const VERSION_SCOPE_MATRIX: &[VersionScopeRow] = &[
    VersionScopeRow {
        scope: VersionScope::Envelope,
        controls: "the 15-field envelope machine structure",
        independent_upgrade: false,
        replay_impact: "all historical envelopes need an envelope upcaster",
        upcaster_requirement: "mandatory at every structure change",
        unknown_rejection_layer: "journal ingress before acceptance",
    },
    VersionScopeRow {
        scope: VersionScope::PayloadType,
        controls: "one event payload schema inside the closed 22-name family",
        independent_upgrade: true,
        replay_impact: "only events of that payload type are affected",
        upcaster_requirement: "per payload type, registered deterministically",
        unknown_rejection_layer: "payload decode of the affected event",
    },
    VersionScopeRow {
        scope: VersionScope::SpecificationFamily,
        controls: "the journal specification family contract as a whole",
        independent_upgrade: false,
        replay_impact: "family-level compatibility rules change",
        upcaster_requirement: "family migration manifest",
        unknown_rejection_layer: "run admission / journal open",
    },
];

// ---------------------------------------------------------------------------
// Non-normative version resolution candidate (task §8.2)
// ---------------------------------------------------------------------------

/// Resolution verdict vocabulary (task §8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VersionResolution {
    /// Every referenced schema is known at the pinned versions.
    KnownSchema,
    /// A version is outside the supported set; fail closed.
    UnsupportedVersion,
    /// The payload type has no schema entry at all.
    MissingSchema,
    /// Scope-level compatibility rules contradict each other.
    Conflict,
    /// An upcaster exists and is required before interpretation.
    UpcastRequired,
}

impl VersionResolution {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            VersionResolution::KnownSchema => "KNOWN_SCHEMA",
            VersionResolution::UnsupportedVersion => "UNSUPPORTED_VERSION",
            VersionResolution::MissingSchema => "MISSING_SCHEMA",
            VersionResolution::Conflict => "CONFLICT",
            VersionResolution::UpcastRequired => "UPCAST_REQUIRED",
        }
    }
}

/// One version query against the non-normative registry candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionQuery {
    /// Specification family version.
    pub spec_family_version: u32,
    /// Envelope schema version.
    pub envelope_schema_version: u32,
    /// Payload type name (one of the closed 22 events in real use).
    pub payload_type: String,
    /// Payload schema version.
    pub payload_schema_version: u32,
}

/// A deliberately small in-memory registry candidate. No mutable "latest"
/// lookup exists: every entry is an explicit pinned set.
#[derive(Debug, Clone, Default)]
pub struct VersionRegistryCandidate {
    known_family_versions: BTreeSet<u32>,
    known_envelope_versions: BTreeSet<u32>,
    known_payload_versions: std::collections::BTreeMap<String, BTreeSet<u32>>,
    /// `(payload_type, from_version)` pairs with a registered upcaster.
    registered_upcasters: BTreeSet<(String, u32)>,
    /// Envelope versions each family version permits.
    family_envelope_compatibility: std::collections::BTreeMap<u32, BTreeSet<u32>>,
}

impl VersionRegistryCandidate {
    /// Creates an empty registry candidate.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    /// Registers a supported family version.
    pub fn with_family(mut self, version: u32) -> Self {
        self.known_family_versions.insert(version);
        self
    }

    /// Whether a family version is in the pinned known set.
    #[must_use]
    pub fn family_known(&self, version: u32) -> bool {
        self.known_family_versions.contains(&version)
    }

    #[must_use]
    /// Registers a supported envelope version.
    pub fn with_envelope(mut self, version: u32) -> Self {
        self.known_envelope_versions.insert(version);
        self
    }

    #[must_use]
    /// Registers a supported payload-type version.
    pub fn with_payload(mut self, payload_type: &str, version: u32) -> Self {
        self.known_payload_versions
            .entry(payload_type.to_string())
            .or_default()
            .insert(version);
        self
    }

    /// Declares that family `family` permits envelope `envelope`.
    #[must_use]
    pub fn with_family_envelope(mut self, family: u32, envelope: u32) -> Self {
        self.family_envelope_compatibility
            .entry(family)
            .or_default()
            .insert(envelope);
        self
    }

    #[must_use]
    /// Registers an upcaster for one payload type/version.
    pub fn with_upcaster(mut self, payload_type: &str, from_version: u32) -> Self {
        self.registered_upcasters
            .insert((payload_type.to_string(), from_version));
        self
    }

    /// Resolves one query. Unknown versions never fall back to a latest
    /// version; draft tokens never reach here because they are rejected at
    /// decode (SCV-010).
    #[must_use]
    pub fn resolve(&self, query: &VersionQuery) -> VersionResolution {
        if !self
            .known_family_versions
            .contains(&query.spec_family_version)
            || !self
                .known_envelope_versions
                .contains(&query.envelope_schema_version)
        {
            return VersionResolution::UnsupportedVersion;
        }
        if let Some(allowed) = self
            .family_envelope_compatibility
            .get(&query.spec_family_version)
            && !allowed.contains(&query.envelope_schema_version)
        {
            return VersionResolution::Conflict;
        }
        let Some(versions) = self.known_payload_versions.get(&query.payload_type) else {
            return VersionResolution::MissingSchema;
        };
        if versions.contains(&query.payload_schema_version) {
            return VersionResolution::KnownSchema;
        }
        // An older (or any non-current) payload version resolves only via an
        // explicitly registered upcaster; there is no silent conversion.
        if self
            .registered_upcasters
            .contains(&(query.payload_type.clone(), query.payload_schema_version))
        {
            return VersionResolution::UpcastRequired;
        }
        VersionResolution::UnsupportedVersion
    }
}

/// Formal version numbers start at 1; zero and any `-draft` token are
/// internal draft markers and can never be interpreted as formal versions.
#[must_use]
pub fn formal_version_allowed(version_token: &str) -> bool {
    match version_token {
        "0-draft" | "1-draft" => false,
        other => other
            .strip_prefix('@')
            .and_then(|number| number.parse::<u32>().ok())
            .is_some_and(|number| number >= 1),
    }
}

/// SCV-010 guard: draft tokens are never silently promoted.
///
/// # Errors
/// SCV-010 when a draft token is presented as a formal version.
pub fn reject_draft_promotion(version_token: &str) -> Result<(), ScvError> {
    if formal_version_allowed(version_token) {
        Ok(())
    } else {
        Err(ScvError::DraftVersionPromoted {
            detail: format!("draft token {version_token:?} is not a formal @n version"),
        })
    }
}

/// SCV-009 guard: an unknown version must fail closed rather than default to
/// the newest known version.
///
/// # Errors
/// SCV-009 when a resolution claims success for an unsupported version.
pub fn reject_unknown_acceptance(
    registry: &VersionRegistryCandidate,
    query: &VersionQuery,
) -> Result<VersionResolution, ScvError> {
    let resolution = registry.resolve(query);
    if resolution == VersionResolution::UnsupportedVersion {
        Err(ScvError::UnknownVersionAccepted {
            detail: format!(
                "unknown version for payload {} v{} must fail closed",
                query.payload_type, query.payload_schema_version
            ),
        })
    } else {
        Ok(resolution)
    }
}

// ---------------------------------------------------------------------------
// Replay safety (task §8.3)
// ---------------------------------------------------------------------------

/// One replay-safety rule (seven required, task §8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayRule {
    /// Stable rule id.
    pub rule_id: &'static str,
    /// Human-readable requirement.
    pub requirement: &'static str,
    /// Whether the rule is executable in this module.
    pub executable: bool,
}

/// The seven replay-safety rules.
pub const REPLAY_RULES: &[ReplayRule] = &[
    ReplayRule {
        rule_id: "REPLAY-01",
        requirement: "historical events are interpreted at the schema version written at acceptance",
        executable: true,
    },
    ReplayRule {
        rule_id: "REPLAY-02",
        requirement: "unknown journal payload versions fail closed",
        executable: true,
    },
    ReplayRule {
        rule_id: "REPLAY-03",
        requirement: "unknown checkpoint versions may reject the cache and fall back",
        executable: true,
    },
    ReplayRule {
        rule_id: "REPLAY-04",
        requirement: "checkpoint cache miss never authorizes ignoring an unknown journal event",
        executable: true,
    },
    ReplayRule {
        rule_id: "REPLAY-05",
        requirement: "runtime replay never reads mutable latest schema",
        executable: true,
    },
    ReplayRule {
        rule_id: "REPLAY-06",
        requirement: "draft /0-draft never becomes formal @1",
        executable: true,
    },
    ReplayRule {
        rule_id: "REPLAY-07",
        requirement: "without a registered upcaster, old events are never silently converted",
        executable: true,
    },
];

/// Checkpoint recovery differs from journal-event handling (REPLAY-03/04):
/// an unknown checkpoint is rejected with fallback permitted; an unknown
/// journal event remains a hard failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryVerdict {
    /// Unknown checkpoint: reject cache, rebuild from journal.
    CheckpointRejectedFallback,
    /// Unknown journal event: hard failure, no fallback.
    JournalUnknownHardFail,
    /// Known version: proceed.
    KnownProceed,
}

impl RecoveryVerdict {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RecoveryVerdict::CheckpointRejectedFallback => "CHECKPOINT_REJECTED_FALLBACK",
            RecoveryVerdict::JournalUnknownHardFail => "JOURNAL_UNKNOWN_HARD_FAIL",
            RecoveryVerdict::KnownProceed => "KNOWN_PROCEED",
        }
    }
}

/// Classifies an unknown-version recovery situation.
#[must_use]
pub fn classify_recovery(artifact: ArtifactKind, version_known: bool) -> RecoveryVerdict {
    if version_known {
        return RecoveryVerdict::KnownProceed;
    }
    match artifact {
        ArtifactKind::Checkpoint => RecoveryVerdict::CheckpointRejectedFallback,
        ArtifactKind::JournalEvent => RecoveryVerdict::JournalUnknownHardFail,
    }
}

/// Artifact kind for recovery classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactKind {
    /// Replay checkpoint/cache.
    Checkpoint,
    /// Durable journal event.
    JournalEvent,
}

// ---------------------------------------------------------------------------
// Projection
// ---------------------------------------------------------------------------

const VERSION_SCOPE_SCHEMA: &str = "agentflow.internal.version-scope/1-draft";

/// Schema marker for tests and the committed file.
#[must_use]
pub fn version_scope_schema() -> &'static str {
    VERSION_SCOPE_SCHEMA
}

/// Renders the ND-11 version-scope decision record projection.
#[must_use]
pub fn version_scope_json() -> String {
    let matrix: Vec<serde_json::Value> = VERSION_SCOPE_MATRIX
        .iter()
        .map(|row| {
            serde_json::json!({
                "scope": row.scope.as_str(),
                "controls": row.controls,
                "independent_upgrade": row.independent_upgrade,
                "replay_impact": row.replay_impact,
                "upcaster_requirement": row.upcaster_requirement,
                "unknown_rejection_layer": row.unknown_rejection_layer,
            })
        })
        .collect();
    let replay: Vec<serde_json::Value> = REPLAY_RULES
        .iter()
        .map(|rule| {
            serde_json::json!({
                "rule_id": rule.rule_id,
                "requirement": rule.requirement,
                "executable": rule.executable,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": VERSION_SCOPE_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "decision_id": "ND-11",
        "candidate_id": "ND-11/C-A",
        "direction_authorization": "DESIGN_DIRECTION_AUTHORIZED for u32 + fail-closed; SCOPE UNAPPROVED",
        "version_primitive": "u32 canonical text",
        "scopes_coexist": true,
        "scopes_merged": false,
        "scope_matrix": matrix,
        "resolution_verdicts": [
            VersionResolution::KnownSchema.as_str(),
            VersionResolution::UnsupportedVersion.as_str(),
            VersionResolution::MissingSchema.as_str(),
            VersionResolution::Conflict.as_str(),
            VersionResolution::UpcastRequired.as_str(),
        ],
        "replay_rules": replay,
        "formal_versions_start_at": 1,
        "draft_tokens": ["0-draft", "1-draft"],
        "scope_frozen_claimed": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("version scope projection serializes");
    rendered.push('\n');
    rendered
}
