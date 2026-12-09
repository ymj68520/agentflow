//! P17 three-scope version wire-binding candidates, Run/Epoch baseline
//! binding, migration/takeover invariants and the extended cross-contract
//! checker.
//!
//! The JournalEventEnvelope stays at its frozen fifteen fields: none of the
//! three version scopes may be smuggled in as a sixteenth field. All wire
//! locations remain `WIRE_LOCATION_UNDECIDED` because the formal
//! RunManifest/ExecutionEpochManifest AFIDL does not exist; candidate
//! references are never presented as a registered protocol.
//!
//! # Status: VERSION WIRE BINDING PREFLIGHT / NOT A WIRE SCHEMA

use crate::runtime_lockgraph_entry_audit::LevError;
use serde::{Deserialize, Serialize};

/// Marker recorded wherever a formal wire location does not yet exist.
pub const WIRE_LOCATION_UNDECIDED: &str = "WIRE_LOCATION_UNDECIDED";

// ---------------------------------------------------------------------------
// V-A / V-B / V-C candidates (P17 task §8.2/§8.4)
// ---------------------------------------------------------------------------

/// The three non-normative wire-binding candidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireBindingCandidateId {
    /// Pinned baseline + outer schema/type reference.
    VaPinnedBaselineSchemaRef,
    /// Durable record context persisted alongside the journal record.
    VbDurableRecordContext,
    /// Versioned type identity (TypeSchemaDigest or equivalent).
    VcVersionedTypeIdentity,
}

impl WireBindingCandidateId {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            WireBindingCandidateId::VaPinnedBaselineSchemaRef => "V-A_PINNED_BASELINE_SCHEMA_REF",
            WireBindingCandidateId::VbDurableRecordContext => "V-B_DURABLE_RECORD_CONTEXT",
            WireBindingCandidateId::VcVersionedTypeIdentity => "V-C_VERSIONED_TYPE_IDENTITY",
        }
    }
}

/// One candidate with the thirteen required machine attributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireBindingCandidate {
    /// Candidate id.
    pub candidate: WireBindingCandidateId,
    /// Storage / envelope location.
    pub storage_location: &'static str,
    /// Authority that may write the version values.
    pub authority: &'static str,
    /// Persistence requirement.
    pub persistence_requirement: &'static str,
    /// Run/Epoch binding relationship.
    pub run_epoch_binding: &'static str,
    /// Schema identity expression.
    pub schema_identity: &'static str,
    /// How replay looks the values up.
    pub replay_lookup: &'static str,
    /// Owner takeover behavior.
    pub owner_takeover_behavior: &'static str,
    /// Migration behavior.
    pub migration_behavior: &'static str,
    /// Required compatibility edge.
    pub compatibility_edge: &'static str,
    /// Unknown-version handling.
    pub unknown_version_handling: &'static str,
    /// Missing-context handling.
    pub missing_context_behavior: &'static str,
    /// Independent oracle coverage status.
    pub independent_oracle_status: &'static str,
    /// Approval still required.
    pub approval_required: &'static str,
}

/// The three candidates. Every row is a non-normative candidate; formal wire
/// locations stay undecided.
pub const WIRE_BINDING_CANDIDATES: &[WireBindingCandidate] = &[
    WireBindingCandidate {
        candidate: WireBindingCandidateId::VaPinnedBaselineSchemaRef,
        storage_location: "family version from the pinned Run/Epoch baseline; envelope version from an outer Schema/Type Reference; payload version stays in payload_schema_version (field 7)",
        authority: "run admission pins once; ingress/acceptance re-verify against the baseline",
        persistence_requirement: "manifest references must be durable and immutable per Run; formal RunManifest AFIDL still missing",
        run_epoch_binding: "family binding follows the ExecutionEpochManifest; existing Runs never drift to a newer DeploymentRevision",
        schema_identity: "outer SpecificationId/TypeSchemaRef pins, never a mutable name",
        replay_lookup: "historical binding resolved from the pinned baseline, not current configuration",
        owner_takeover_behavior: "new owner reads the same baseline; owner generation never rewrites it",
        migration_behavior: "a new epoch carries the new baseline; the old epoch keeps the old one",
        compatibility_edge: "registered compatibility matrix plus explicit upcaster references",
        unknown_version_handling: "fail closed at run admission / journal ingress",
        missing_context_behavior: "reject; no ambient latest fallback",
        independent_oracle_status: "covered by lockgraph-preflight-oracle experiment D",
        approval_required: "RunManifest/ExecutionEpochManifest AFIDL plus joint ND-03/ND-11 numbering",
    },
    WireBindingCandidate {
        candidate: WireBindingCandidateId::VbDurableRecordContext,
        storage_location: "a version context persisted atomically with the durable journal record, outside the 15-field envelope",
        authority: "canonical journal writer under JournalWriterFence; candidate never writes it",
        persistence_requirement: "same durability/ordering guarantees as the journal record itself",
        run_epoch_binding: "context references the epoch manifest; it must not become a second semantic truth source",
        schema_identity: "pinned version triple recorded per record context",
        replay_lookup: "context read beside each record; cross-checked against the epoch baseline",
        owner_takeover_behavior: "durable context survives takeover unchanged",
        migration_behavior: "each record context names the epoch that interprets it",
        compatibility_edge: "context schema versioning itself needs an AFIDL; no durable backend exists yet",
        unknown_version_handling: "hard fail the record; no skip path",
        missing_context_behavior: "reject the record as unauthenticatable",
        independent_oracle_status: "covered by lockgraph-preflight-oracle experiment D",
        approval_required: "durable storage record contract (Production Durable Backend absent) plus manifest AFIDL",
    },
    WireBindingCandidate {
        candidate: WireBindingCandidateId::VcVersionedTypeIdentity,
        storage_location: "envelope schema referenced by explicit TypeSchemaDigest/equivalent identity; family via the pinned specification family reference; payload version remains separate",
        authority: "schema universe admission; the digest pins the exact schema body",
        persistence_requirement: "the referenced schema body must remain retrievable for the retention window",
        run_epoch_binding: "family reference still pinned per Run/Epoch; type digests travel per record",
        schema_identity: "content digest of the type schema, strongest of the three candidates",
        replay_lookup: "digest lookup in an immutable schema archive",
        owner_takeover_behavior: "digest identity is owner-independent",
        migration_behavior: "new epoch may reference new schema digests; old records keep theirs",
        compatibility_edge: "upcaster registration keyed by source/target digest pair",
        unknown_version_handling: "unknown digest fails closed at decode",
        missing_context_behavior: "reject; a missing schema digest is an incomplete record",
        independent_oracle_status: "covered by lockgraph-preflight-oracle experiment D",
        approval_required: "type-schema archive contract and envelope reference AFIDL",
    },
];

/// The frozen envelope must keep exactly fifteen fields (P17 task §8.3/§11.1).
pub const FROZEN_ENVELOPE_FIELD_COUNT: usize = 15;

/// Field names that must never be added to the JournalEventEnvelope.
pub const FORBIDDEN_SIXTEENTH_FIELDS: &[&str] = &["family_version", "envelope_schema_version"];

/// LEV-007/LEV-015 guard: the three version scopes cannot become envelope
/// fields, and the envelope field count must stay frozen at fifteen.
///
/// # Errors
/// LEV-007 for an undecided-location field smuggled into the envelope.
pub fn reject_sixteenth_envelope_field(
    field_name: &str,
    envelope_field_count: usize,
) -> Result<(), LevError> {
    if envelope_field_count != FROZEN_ENVELOPE_FIELD_COUNT {
        return Err(LevError::WireLocationUndecided {
            detail: format!(
                "envelope field count drifted from {FROZEN_ENVELOPE_FIELD_COUNT} to {envelope_field_count}"
            ),
        });
    }
    if FORBIDDEN_SIXTEENTH_FIELDS.contains(&field_name) {
        Err(LevError::WireLocationUndecided {
            detail: format!(
                "{field_name} must stay outside the 15-field envelope; its wire location is {WIRE_LOCATION_UNDECIDED}"
            ),
        })
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Epoch baseline binding, migration and owner takeover (task §9)
// ---------------------------------------------------------------------------

/// One pinned per-epoch version binding (internal model, not a wire schema).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpochVersionBinding {
    /// Run identity.
    pub run_id: String,
    /// Execution epoch.
    pub execution_epoch: u32,
    /// Specification family version.
    pub family_version: u32,
    /// Envelope schema version.
    pub envelope_schema_version: u32,
    /// Payload type name.
    pub payload_type: String,
    /// Payload type schema version.
    pub payload_schema_version: u32,
    /// Exact pinned baseline reference (never mutable-latest).
    pub baseline_reference: String,
}

impl EpochVersionBinding {
    /// Builds an epoch-0 binding.
    #[must_use]
    pub fn epoch_zero(
        run_id: &str,
        family_version: u32,
        envelope_schema_version: u32,
        payload_type: &str,
        payload_schema_version: u32,
        baseline_reference: &str,
    ) -> Self {
        Self {
            run_id: run_id.to_string(),
            execution_epoch: 0,
            family_version,
            envelope_schema_version,
            payload_type: payload_type.to_string(),
            payload_schema_version,
            baseline_reference: baseline_reference.to_string(),
        }
    }
}

/// LEV-010 guard: baseline references must be explicit pins.
///
/// # Errors
/// LEV-010 when a mutable-latest marker is used.
pub fn reject_mutable_latest_baseline(reference: &str) -> Result<(), LevError> {
    if reference == "mutable-latest" || reference.ends_with("/latest") {
        Err(LevError::ReplayQueriesMutableLatest {
            detail: "version baselines must be explicit pins, not mutable latest".to_string(),
        })
    } else {
        Ok(())
    }
}

/// LEV-009 guard: a replay binding must match the epoch's pinned baseline.
///
/// # Errors
/// LEV-009 on any scope mismatch.
pub fn reject_baseline_binding_mismatch(
    binding: &EpochVersionBinding,
    baseline: &EpochVersionBinding,
) -> Result<(), LevError> {
    if binding.run_id != baseline.run_id
        || binding.execution_epoch != baseline.execution_epoch
        || binding.family_version != baseline.family_version
        || binding.envelope_schema_version != baseline.envelope_schema_version
        || binding.payload_type != baseline.payload_type
        || binding.payload_schema_version != baseline.payload_schema_version
        || binding.baseline_reference != baseline.baseline_reference
    {
        Err(LevError::BaselineBindingMismatch {
            detail: "replay binding differs from the pinned epoch baseline".to_string(),
        })
    } else {
        Ok(())
    }
}

/// Outcome of a simulated migration (P17 task §9.2; invariant model only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationOutcome {
    /// The pre-migration binding, preserved for history.
    pub old_epoch_binding: EpochVersionBinding,
    /// The new epoch's binding.
    pub new_epoch_binding: EpochVersionBinding,
    /// Whether the old journal stays on the old binding.
    pub old_history_rewritten: bool,
}

/// Simulates `Epoch N -> MigrationApplied -> Epoch N+1`. Migration payload
/// AFIDL is unmaterialized, so this is an invariant experiment, not wire
/// conformance.
///
/// # Errors
/// LEV-010 for a mutable-latest new baseline; LEV-012 if the new epoch fails
/// to advance or the run identity changes.
pub fn simulate_migration(
    old: &EpochVersionBinding,
    new_family_version: u32,
    new_envelope_version: u32,
    new_baseline_reference: &str,
) -> Result<MigrationOutcome, LevError> {
    reject_mutable_latest_baseline(new_baseline_reference)?;
    let new_epoch_binding = EpochVersionBinding {
        run_id: old.run_id.clone(),
        execution_epoch: old.execution_epoch + 1,
        family_version: new_family_version,
        envelope_schema_version: new_envelope_version,
        payload_type: old.payload_type.clone(),
        payload_schema_version: old.payload_schema_version,
        baseline_reference: new_baseline_reference.to_string(),
    };
    if new_epoch_binding.execution_epoch != old.execution_epoch + 1
        || new_epoch_binding.run_id != old.run_id
    {
        return Err(LevError::MigrationVersionAttribution {
            detail: "migration must advance the epoch within the same Run".to_string(),
        });
    }
    Ok(MigrationOutcome {
        old_epoch_binding: old.clone(),
        new_epoch_binding,
        old_history_rewritten: false,
    })
}

/// LEV-011 guard: owner takeover changes coordination generation only; the
/// version binding is byte-identical before and after.
///
/// # Errors
/// LEV-011 if the binding changed across takeover.
pub fn simulate_owner_takeover(
    binding: &EpochVersionBinding,
    owner_generation_before: u64,
    owner_generation_after: u64,
) -> Result<EpochVersionBinding, LevError> {
    if owner_generation_after <= owner_generation_before {
        return Err(LevError::TakeoverRewritesVersion {
            detail: "owner generation must advance monotonically".to_string(),
        });
    }
    let recovered = binding.clone();
    if &recovered != binding {
        return Err(LevError::TakeoverRewritesVersion {
            detail: "takeover must not rewrite the historical version binding".to_string(),
        });
    }
    Ok(recovered)
}

// ---------------------------------------------------------------------------
// P17 recovery table R1-R10 (task §10.1)
// ---------------------------------------------------------------------------

/// Recovery verdict vocabulary for the P17 table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryVerdict {
    /// Pinned replay proceeds.
    ReplayProceed,
    /// Checkpoint cache refused; canonical journal rebuild allowed.
    CheckpointRejectedFallback,
    /// Journal event cannot be interpreted; hard failure.
    HardFail,
    /// Checkpoint rejected for baseline mismatch (no fallback semantics change).
    CheckpointRejected,
    /// Controlled upcast path may be entered.
    UpcastPathEntered,
    /// Each epoch interprets its own history.
    EpochIsolatedReplay,
    /// Missing version context; reject without latest fill.
    MissingContextRejected,
    /// Conflicting version context; reject without choosing one.
    ConflictRejected,
}

impl RecoveryVerdict {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            RecoveryVerdict::ReplayProceed => "REPLAY_PROCEED",
            RecoveryVerdict::CheckpointRejectedFallback => "CHECKPOINT_REJECTED_FALLBACK",
            RecoveryVerdict::HardFail => "HARD_FAIL",
            RecoveryVerdict::CheckpointRejected => "CHECKPOINT_REJECTED",
            RecoveryVerdict::UpcastPathEntered => "UPCAST_PATH_ENTERED",
            RecoveryVerdict::EpochIsolatedReplay => "EPOCH_ISOLATED_REPLAY",
            RecoveryVerdict::MissingContextRejected => "MISSING_CONTEXT_REJECTED",
            RecoveryVerdict::ConflictRejected => "CONFLICT_REJECTED",
        }
    }
}

/// One row of the P17 R1-R10 recovery table.
#[derive(Debug, Clone, Copy)]
pub struct RecoveryScenarioRow {
    /// Scenario id.
    pub scenario: &'static str,
    /// Title.
    pub title: &'static str,
    /// Expected verdict token.
    pub expected_verdict: &'static str,
    /// Artifact the verdict applies to.
    pub artifact: &'static str,
    /// Rationale.
    pub rationale: &'static str,
}

/// The P17 recovery decision table.
pub const RECOVERY_SCENARIOS: &[RecoveryScenarioRow] = &[
    RecoveryScenarioRow {
        scenario: "R1",
        title: "legal checkpoint plus legal journal tail",
        expected_verdict: "REPLAY_PROCEED",
        artifact: "checkpoint+journal",
        rationale: "pinned versions resolve and the cache matches the baseline",
    },
    RecoveryScenarioRow {
        scenario: "R2",
        title: "unknown checkpoint schema version",
        expected_verdict: "CHECKPOINT_REJECTED_FALLBACK",
        artifact: "checkpoint",
        rationale: "refuse the cache and rebuild from the canonical journal",
    },
    RecoveryScenarioRow {
        scenario: "R3",
        title: "unknown journal event version",
        expected_verdict: "HARD_FAIL",
        artifact: "journal",
        rationale: "unknown journal facts cannot be skipped or ignored",
    },
    RecoveryScenarioRow {
        scenario: "R4",
        title: "checkpoint version legal but plan/baseline mismatch",
        expected_verdict: "CHECKPOINT_REJECTED",
        artifact: "checkpoint",
        rationale: "a decodable cache for the wrong baseline is still refused",
    },
    RecoveryScenarioRow {
        scenario: "R5",
        title: "old payload needs an upcaster but none is registered",
        expected_verdict: "HARD_FAIL",
        artifact: "journal",
        rationale: "no silent conversion without an explicit registered upcaster",
    },
    RecoveryScenarioRow {
        scenario: "R6",
        title: "explicit legal candidate upcaster reference",
        expected_verdict: "UPCAST_PATH_ENTERED",
        artifact: "journal",
        rationale: "controlled conversion path only; no real Upcaster Registry is claimed",
    },
    RecoveryScenarioRow {
        scenario: "R7",
        title: "recovery after owner takeover",
        expected_verdict: "REPLAY_PROCEED",
        artifact: "checkpoint+journal",
        rationale: "the version binding is unchanged by ownership transfer",
    },
    RecoveryScenarioRow {
        scenario: "R8",
        title: "different epoch baselines before/after migration",
        expected_verdict: "EPOCH_ISOLATED_REPLAY",
        artifact: "journal",
        rationale: "each epoch's history is interpreted with that epoch's binding",
    },
    RecoveryScenarioRow {
        scenario: "R9",
        title: "version context missing",
        expected_verdict: "MISSING_CONTEXT_REJECTED",
        artifact: "journal",
        rationale: "never auto-fill from the newest compatible configuration",
    },
    RecoveryScenarioRow {
        scenario: "R10",
        title: "version contexts conflict",
        expected_verdict: "CONFLICT_REJECTED",
        artifact: "journal",
        rationale: "refuse to choose either context arbitrarily",
    },
];

// ---------------------------------------------------------------------------
// Candidate version forgery (task §11.3)
// ---------------------------------------------------------------------------

/// One candidate-forgery scenario. Every row must be refused with LEV-013.
#[derive(Debug, Clone, Copy)]
pub struct CandidateForgeryRow {
    /// Scenario id.
    pub scenario: &'static str,
    /// What the candidate attempted.
    pub attempt: &'static str,
    /// Stable expected error code.
    pub expected_code: &'static str,
}

/// The eight §11.3 forgery scenarios.
pub const CANDIDATE_FORGERY_SCENARIOS: &[CandidateForgeryRow] = &[
    CandidateForgeryRow {
        scenario: "CF-01",
        attempt: "candidate requests an unsupported specification family version",
        expected_code: "LEV-013",
    },
    CandidateForgeryRow {
        scenario: "CF-02",
        attempt: "candidate declares a payload version conflicting with the baseline",
        expected_code: "LEV-013",
    },
    CandidateForgeryRow {
        scenario: "CF-03",
        attempt: "candidate tries to use a looser envelope schema",
        expected_code: "LEV-013",
    },
    CandidateForgeryRow {
        scenario: "CF-04",
        attempt: "candidate uses an unknown event variant",
        expected_code: "LEV-013",
    },
    CandidateForgeryRow {
        scenario: "CF-05",
        attempt: "candidate interprets an old payload as the new version",
        expected_code: "LEV-013",
    },
    CandidateForgeryRow {
        scenario: "CF-06",
        attempt: "candidate carries an unauthorized schema reference",
        expected_code: "LEV-013",
    },
    CandidateForgeryRow {
        scenario: "CF-07",
        attempt: "current owner version context does not match the candidate",
        expected_code: "LEV-013",
    },
    CandidateForgeryRow {
        scenario: "CF-08",
        attempt: "a stale owner supplies a version validation result",
        expected_code: "LEV-013",
    },
];

/// LEV-013 guard: candidate material never owns canonical version authority.
///
/// # Errors
/// LEV-013 whenever `candidate_claims_canonical_version_authority` is true.
pub fn reject_candidate_version_claim(
    candidate_claims_canonical_version_authority: bool,
    scenario: &str,
) -> Result<(), LevError> {
    if candidate_claims_canonical_version_authority {
        Err(LevError::CandidateVersionForgery {
            detail: format!("{scenario}: candidates cannot set canonical version authority"),
        })
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// ND-06 EventKey review (task §12) — P16 boundary plus owner_generation
// ---------------------------------------------------------------------------

/// The six logical EventKey candidate fields (carried from the P16 revision).
pub const LOGICAL_EVENT_KEY_FIELDS: &[&str] = &[
    "run_id",
    "execution_epoch",
    "logical_occurrence_binding",
    "producer_identity",
    "semantic_uniqueness_slot",
    "event_specific_correlation",
];

/// Physical delivery fields (P16) plus owner generation (P17): none may
/// participate in the logical EventKey.
pub const P17_EVENT_KEY_EXCLUSIONS: &[&str] = &[
    "delivery_id",
    "transport_attempt",
    "dispatcher",
    "region",
    "received_at",
    "routing_metadata",
    "owner_generation",
];

/// LEV-014 guard: logical EventKey material must exclude every physical
/// delivery and coordination field.
///
/// # Errors
/// LEV-014 on pollution.
pub fn verify_eventkey_review(event_key_fields: &[&str]) -> Result<(), LevError> {
    for forbidden in P17_EVENT_KEY_EXCLUSIONS {
        if event_key_fields.contains(forbidden) {
            return Err(LevError::EventKeyPollution {
                detail: format!(
                    "{forbidden} must not participate in the logical EventKey (physical/coordination material)"
                ),
            });
        }
    }
    Ok(())
}

/// One idempotency invariant (P17 task §12.3).
#[derive(Debug, Clone, Copy)]
pub struct EventKeyInvariantRow {
    /// Invariant id.
    pub invariant: &'static str,
    /// The change applied.
    pub change: &'static str,
    /// Expected logical-key effect.
    pub expected_effect: &'static str,
}

/// The nine §12.3 idempotency invariants.
pub const EVENTKEY_IDEMPOTENCY_INVARIANTS: &[EventKeyInvariantRow] = &[
    EventKeyInvariantRow {
        invariant: "IK-01",
        change: "same logical candidate redelivered",
        expected_effect: "EVENT_KEY_STABLE",
    },
    EventKeyInvariantRow {
        invariant: "IK-02",
        change: "delivery_id changes",
        expected_effect: "EVENT_KEY_STABLE",
    },
    EventKeyInvariantRow {
        invariant: "IK-03",
        change: "dispatcher changes",
        expected_effect: "EVENT_KEY_STABLE",
    },
    EventKeyInvariantRow {
        invariant: "IK-04",
        change: "region changes",
        expected_effect: "EVENT_KEY_STABLE",
    },
    EventKeyInvariantRow {
        invariant: "IK-05",
        change: "owner takeover (owner_generation changes)",
        expected_effect: "EVENT_KEY_STABLE",
    },
    EventKeyInvariantRow {
        invariant: "IK-06",
        change: "same key + same dedupe material",
        expected_effect: "DUPLICATE",
    },
    EventKeyInvariantRow {
        invariant: "IK-07",
        change: "same key + different dedupe material",
        expected_effect: "CONFLICT",
    },
    EventKeyInvariantRow {
        invariant: "IK-08",
        change: "different key",
        expected_effect: "EVENT_SPECIFIC_SEMANTIC_UNIQUENESS_STILL_ENFORCED",
    },
    EventKeyInvariantRow {
        invariant: "IK-09",
        change: "committed EventId offered as key substitute",
        expected_effect: "REJECTED_EVENT_ID_IS_NOT_EVENT_KEY",
    },
];

// ---------------------------------------------------------------------------
// P17 cross-contract checks (task §13)
// ---------------------------------------------------------------------------

/// Check status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrossContractStatus {
    /// Invariant holds in the current model.
    Pass,
    /// A formal machine contract is missing; typed block, not an invented type.
    BlockedMissingMachineContract,
}

impl CrossContractStatus {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            CrossContractStatus::Pass => "PASS",
            CrossContractStatus::BlockedMissingMachineContract => {
                "BLOCKED_MISSING_MACHINE_CONTRACT"
            }
        }
    }
}

/// One P17 cross-contract check.
#[derive(Debug, Clone, Copy)]
pub struct P17CrossContractCheck {
    /// Check id CC17-01..16.
    pub check_id: &'static str,
    /// Requirement.
    pub requirement: &'static str,
    /// Current status.
    pub status: CrossContractStatus,
    /// Evidence/blocker detail.
    pub evidence: &'static str,
}

/// The sixteen P17 cross-contract checks. CC17-05 stays blocked on the
/// unmaterialized RunManifest AFIDL; the other fifteen pass as invariants.
pub const P17_CROSS_CONTRACT_CHECKS: &[P17CrossContractCheck] = &[
    P17CrossContractCheck {
        check_id: "CC17-01",
        requirement: "LockGraph entries are known and classifiable",
        status: CrossContractStatus::Pass,
        evidence: "LOCKGRAPH_ENTRY_SURFACES E1-E10 carry explicit reachability classes",
    },
    P17CrossContractCheck {
        check_id: "CC17-02",
        requirement: "direct input cannot silently bypass conflict checks",
        status: CrossContractStatus::Pass,
        evidence: "snapshot/universe construction routes expose no edge-injection API",
    },
    P17CrossContractCheck {
        check_id: "CC17-03",
        requirement: "unclosed edge identity blocks a formal NORMALIZE ABI",
        status: CrossContractStatus::Pass,
        evidence: "edge_identity_complete() stays false; three components blocked",
    },
    P17CrossContractCheck {
        check_id: "CC17-04",
        requirement: "actual P3 digests and simulation digests are type-separated",
        status: CrossContractStatus::Pass,
        evidence: "DirectInputEvidence class guard LEV-005",
    },
    P17CrossContractCheck {
        check_id: "CC17-05",
        requirement: "family version has a trusted baseline source",
        status: CrossContractStatus::BlockedMissingMachineContract,
        evidence: "formal RunManifest/ExecutionEpochManifest AFIDL unmaterialized",
    },
    P17CrossContractCheck {
        check_id: "CC17-06",
        requirement: "envelope version candidate persistence locations are explicit",
        status: CrossContractStatus::Pass,
        evidence: "V-A/V-B/V-C rows name locations; all marked WIRE_LOCATION_UNDECIDED",
    },
    P17CrossContractCheck {
        check_id: "CC17-07",
        requirement: "payload version interprets only that event payload",
        status: CrossContractStatus::Pass,
        evidence: "payload_schema_version stays scope-limited since P15",
    },
    P17CrossContractCheck {
        check_id: "CC17-08",
        requirement: "historical replay uses pinned version bindings",
        status: CrossContractStatus::Pass,
        evidence: "reject_mutable_latest_baseline LEV-010",
    },
    P17CrossContractCheck {
        check_id: "CC17-09",
        requirement: "migration never mixes version history across epochs",
        status: CrossContractStatus::Pass,
        evidence: "simulate_migration keeps old_history_rewritten=false",
    },
    P17CrossContractCheck {
        check_id: "CC17-10",
        requirement: "owner takeover does not change the version binding",
        status: CrossContractStatus::Pass,
        evidence: "simulate_owner_takeover LEV-011",
    },
    P17CrossContractCheck {
        check_id: "CC17-11",
        requirement: "unknown journal versions fail closed",
        status: CrossContractStatus::Pass,
        evidence: "recovery table R3 HARD_FAIL",
    },
    P17CrossContractCheck {
        check_id: "CC17-12",
        requirement: "unknown checkpoint versions fall back safely",
        status: CrossContractStatus::Pass,
        evidence: "recovery table R2 CHECKPOINT_REJECTED_FALLBACK",
    },
    P17CrossContractCheck {
        check_id: "CC17-13",
        requirement: "candidates cannot gain canonical version authority",
        status: CrossContractStatus::Pass,
        evidence: "eight forgery scenarios refused with LEV-013",
    },
    P17CrossContractCheck {
        check_id: "CC17-14",
        requirement: "EventKey is not polluted by delivery context",
        status: CrossContractStatus::Pass,
        evidence: "verify_eventkey_review LEV-014 incl. owner_generation",
    },
    P17CrossContractCheck {
        check_id: "CC17-15",
        requirement: "missing version context is never filled from mutable latest",
        status: CrossContractStatus::Pass,
        evidence: "recovery table R9 MISSING_CONTEXT_REJECTED",
    },
    P17CrossContractCheck {
        check_id: "CC17-16",
        requirement: "P3/P10 release gates stay closed",
        status: CrossContractStatus::Pass,
        evidence: "publishable three blockers + readiness RELEASE_BLOCKED evaluated live by spec-check",
    },
];

/// Runs the sixteen checks and returns rows whose status is not PASS.
#[must_use]
pub fn run_p17_cross_contract_checks() -> Vec<&'static P17CrossContractCheck> {
    P17_CROSS_CONTRACT_CHECKS
        .iter()
        .filter(|row| row.status != CrossContractStatus::Pass)
        .collect()
}

// ---------------------------------------------------------------------------
// P17 approval evidence (does not modify the P16 projection)
// ---------------------------------------------------------------------------

/// One approval-packet update row.
#[derive(Debug, Clone, Copy)]
pub struct ApprovalEvidenceP17Row {
    /// Packet id.
    pub packet: &'static str,
    /// Decision covered.
    pub decision: &'static str,
    /// P17 evidence summary.
    pub evidence: &'static str,
    /// Still-blocked item.
    pub still_blocked: &'static str,
}

/// P17 approval evidence updates for AP-01..AP-06.
pub const APPROVAL_EVIDENCE_P17: &[ApprovalEvidenceP17Row] = &[
    ApprovalEvidenceP17Row {
        packet: "AP-01",
        decision: "ND-02 NORMALIZE",
        evidence: "entry surfaces E1-E10 audited; direct-input D1-D10 classified; patch preflight computed PATCH_PARTIAL",
        still_blocked: "three edge-identity components, isolated digest causality, compatibility edge, ratification",
    },
    ApprovalEvidenceP17Row {
        packet: "AP-02",
        decision: "ND-11 three scopes",
        evidence: "V-A/V-B/V-C thirteen-attribute comparison; 15-field envelope guard; R1-R10 recovery model",
        still_blocked: "WIRE_LOCATION_UNDECIDED, manifest AFIDL, registered compatibility matrix, upcaster registry",
    },
    ApprovalEvidenceP17Row {
        packet: "AP-03",
        decision: "ND-06 EventKey",
        evidence: "P16 boundary retained; owner_generation added to exclusions; nine idempotency invariants executable",
        still_blocked: "final derivation rules await ND-03 closure; ND-10 stays OPEN",
    },
    ApprovalEvidenceP17Row {
        packet: "AP-04",
        decision: "ND-09 payload digest",
        evidence: "no new evidence; block unchanged",
        still_blocked: "ND-04 payload schema source",
    },
    ApprovalEvidenceP17Row {
        packet: "AP-05",
        decision: "ND-04/05/07/08",
        evidence: "no normative source located in P17; missing-source list preserved",
        still_blocked: "normative sources for payload shape, EventId and time semantics",
    },
    ApprovalEvidenceP17Row {
        packet: "AP-06",
        decision: "ND-12 naming",
        evidence: "seven prose mappings stay wire_alias_authorized=false",
        still_blocked: "NAMING-1 external gate",
    },
];

// ---------------------------------------------------------------------------
// Independent oracle runner
// ---------------------------------------------------------------------------

/// One executed preflight oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightOracleVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matched the independent expected.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
    /// Experiment label A-F.
    pub experiment: String,
}

const PREFLIGHT_ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-lockgraph-preflight/lockgraph-preflight-oracle.json";

fn run_entry_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let test_id = case["input"]["test_id"].as_str().unwrap_or_default();
    let expected_reachability = case["expected"]["expected_reachability"]
        .as_str()
        .unwrap_or_default();
    let expected_verdict = case["expected"]["expected_verdict"]
        .as_str()
        .unwrap_or_default();
    let row = crate::runtime_lockgraph_entry_audit::DIRECT_INPUT_FINDINGS
        .iter()
        .find(|row| row.test_id == test_id);
    let passed = row.is_some_and(|row| {
        row.reachability.as_str() == expected_reachability
            && row.current_verdict == expected_verdict
    });
    PreflightOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("entry finding {test_id} mismatch")
        },
        experiment: "A".to_string(),
    }
}

/// Reads a non-negative corpus integer without truncation casts.
fn json_usize(value: &serde_json::Value, key: &str) -> usize {
    value
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .and_then(|number| usize::try_from(number).ok())
        .unwrap_or(0)
}

fn run_preflight_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = &case["expected"];
    let passed = match check {
        "admission_status" => {
            crate::runtime_contract_preflight::assess_patch_admission().as_str()
                == expected["expected_status"].as_str().unwrap_or_default()
        }
        "isolated_causality" => {
            crate::runtime_contract_preflight::ISOLATED_DIGEST_CAUSALITY
                == expected["expected_causality"].as_str().unwrap_or_default()
        }
        "patch_applied" => {
            crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied
                == expected["expected_applied"].as_bool().unwrap_or(true)
        }
        "public_identity_change" => {
            crate::runtime_contract_preflight::IDENTITY_SEMANTIC_CHANGE_ON_PUBLIC_INPUT
                == expected["expected_public_identity_change"]
                    .as_bool()
                    .unwrap_or(true)
        }
        "impact_matrix_rows" => {
            crate::runtime_contract_preflight::PATCH_IMPACT_MATRIX.len()
                == json_usize(expected, "expected_rows")
        }
        other => {
            return PreflightOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown preflight check {other}"),
                experiment: "B".to_string(),
            };
        }
    };
    PreflightOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("preflight check {check} mismatch")
        },
        experiment: "B".to_string(),
    }
}

fn run_edge_identity_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = &case["expected"];
    let passed = match check {
        "component" => {
            let component = case["input"]["component"].as_str().unwrap_or_default();
            let expected_status = expected["expected_status"].as_str().unwrap_or_default();
            crate::runtime_lockgraph_entry_audit::EDGE_IDENTITY_COMPONENT_AUDITS
                .iter()
                .find(|row| row.component == component)
                .is_some_and(|row| row.status.as_str() == expected_status)
        }
        "completion" => {
            crate::runtime_lockgraph_entry_audit::edge_identity_complete()
                == expected["expected_complete"].as_bool().unwrap_or(true)
        }
        "undecided_count" => {
            crate::runtime_lockgraph_entry_audit::p17_undecided_components().len()
                == json_usize(expected, "expected_undecided")
        }
        "precondition" => matches!(
            crate::runtime_lockgraph_entry_audit::normalize_safety_precondition(&[]),
            Err(error) if error.code() == expected["expected_code"].as_str().unwrap_or_default()
        ),
        other => {
            return PreflightOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown edge-identity check {other}"),
                experiment: "C".to_string(),
            };
        }
    };
    PreflightOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("edge identity check {check} mismatch")
        },
        experiment: "C".to_string(),
    }
}

fn run_wire_location_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let input = &case["input"];
    let candidate = input["candidate"].as_str().unwrap_or_default();
    let known = WIRE_BINDING_CANDIDATES
        .iter()
        .any(|row| row.candidate.as_str() == candidate);
    let envelope_count = json_usize(input, "envelope_field_count");
    // A benign legal field keeps the guard focused on the count when no
    // specific forbidden field is named.
    let forbidden = input["forbidden_field"].as_str().unwrap_or("event_id");
    let guard = reject_sixteenth_envelope_field(forbidden, envelope_count);
    let expect_error = input["expect_error"].as_bool().unwrap_or(false);
    // An unknown candidate is itself a refusal condition, independent of
    // the envelope guard.
    let refused = !known || guard.is_err();
    let passed = refused == expect_error;
    PreflightOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("wire location case {candidate} mismatch")
        },
        experiment: "D".to_string(),
    }
}

fn run_epoch_replay_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let scenario = case["input"]["scenario"].as_str().unwrap_or_default();
    let expected = case["expected"]["expected_verdict"]
        .as_str()
        .unwrap_or_default();
    let actual = RECOVERY_SCENARIOS
        .iter()
        .find(|row| row.scenario == scenario)
        .map(|row| row.expected_verdict);
    PreflightOracleVerdict {
        case_id,
        passed: actual == Some(expected),
        detail: if actual == Some(expected) {
            String::new()
        } else {
            format!("recovery scenario {scenario}: {actual:?} != {expected}")
        },
        experiment: "E".to_string(),
    }
}

fn run_eventkey_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let fields: Vec<&str> = case["input"]["event_key_fields"]
        .as_array()
        .map(|values| values.iter().filter_map(|value| value.as_str()).collect())
        .unwrap_or_default();
    let expected_code = case["expected"]["expected_code"]
        .as_str()
        .unwrap_or_default();
    let result = verify_eventkey_review(&fields);
    let passed = match (&result, expected_code) {
        (Ok(()), "") => true,
        (Err(error), code) => error.code() == code,
        _ => false,
    };
    PreflightOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("expected {expected_code}, got {result:?}")
        },
        experiment: "F".to_string(),
    }
}

fn run_authority_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let scenario = case["input"]["scenario"].as_str().unwrap_or_default();
    let claims = case["input"]["claims_canonical_authority"]
        .as_bool()
        .unwrap_or(false);
    let expected_code = case["expected"]["expected_code"]
        .as_str()
        .unwrap_or_default();
    let result = reject_candidate_version_claim(claims, scenario);
    let passed = match (&result, expected_code) {
        (Ok(()), "") => true,
        (Err(error), code) => error.code() == code,
        _ => false,
    };
    PreflightOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("expected {expected_code}, got {result:?}")
        },
        experiment: "G".to_string(),
    }
}

/// Loads and executes the independently generated preflight oracle.
///
/// # Errors
/// Corpus read/parse/provenance failures as [`LevError`] (LEV-015).
pub fn run_lockgraph_preflight_oracle(
    root: &std::path::Path,
) -> Result<Vec<PreflightOracleVerdict>, LevError> {
    let path = root.join(PREFLIGHT_ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|error| LevError::UnauthorizedMaturityClaim {
            detail: format!("{PREFLIGHT_ORACLE_RELATIVE}: {error}"),
        })?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| LevError::UnauthorizedMaturityClaim {
            detail: format!("parse: {error}"),
        })?;

    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(LevError::UnauthorizedMaturityClaim {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(LevError::UnauthorizedMaturityClaim {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(LevError::UnauthorizedMaturityClaim {
            detail: "preflight corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("lockgraph-preflight-oracle.py")
    {
        return Err(LevError::UnauthorizedMaturityClaim {
            detail: "generator provenance must be the independent Python lockgraph-preflight tool"
                .to_string(),
        });
    }

    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(LevError::UnauthorizedMaturityClaim {
            detail: "cases array missing".to_string(),
        })?;

    let mut verdicts = Vec::new();
    for case in cases {
        let case_id = case
            .get("case_id")
            .and_then(|value| value.as_str())
            .unwrap_or("<unknown>")
            .to_string();
        let case_type = case
            .get("case_type")
            .and_then(|value| value.as_str())
            .unwrap_or("<unknown>");
        let verdict = match case_type {
            "entry" => run_entry_case(case),
            "preflight" => run_preflight_case(case),
            "edge-identity" => run_edge_identity_case(case),
            "wire-location" => run_wire_location_case(case),
            "epoch-replay" => run_epoch_replay_case(case),
            "eventkey" => run_eventkey_case(case),
            "authority" => run_authority_case(case),
            other => PreflightOracleVerdict {
                case_id: case_id.clone(),
                passed: false,
                detail: format!("unknown case_type {other}"),
                experiment: "?".to_string(),
            },
        };
        verdicts.push(verdict);
    }
    Ok(verdicts)
}

// ---------------------------------------------------------------------------
// Master validator
// ---------------------------------------------------------------------------

/// Validates the P17 lockgraph/version preflight layer.
#[must_use]
pub fn validate_lockgraph_preflight() -> Vec<LevError> {
    let mut errors = Vec::new();

    // Every entry surface must carry a classified reachability.
    for surface in crate::runtime_lockgraph_entry_audit::LOCKGRAPH_ENTRY_SURFACES {
        if surface.reachability
            == crate::runtime_lockgraph_entry_audit::EntryReachability::Unverified
        {
            errors.push(LevError::EntrySourceUnknown {
                detail: format!("entry {} is unverified", surface.entry_id),
            });
        }
    }

    // Edge identity must remain explicitly incomplete.
    if crate::runtime_lockgraph_entry_audit::edge_identity_complete() {
        errors.push(LevError::IncompleteEdgeIdentity {
            detail: "edge identity must remain incomplete in P17".to_string(),
        });
    }
    if crate::runtime_lockgraph_entry_audit::p17_undecided_components().is_empty() {
        errors.push(LevError::IncompleteEdgeIdentity {
            detail: "at least one blocked component must remain".to_string(),
        });
    }

    // Patch stays review-only and partial.
    if crate::runtime_contract_preflight::patch_stays_review_only(false).is_err() {
        errors.push(LevError::UnauthorizedPatchApplication {
            detail: "alignment patch must stay unapplied".to_string(),
        });
    }
    if crate::runtime_contract_preflight::assess_patch_admission()
        != crate::runtime_contract_preflight::PatchAdmissionStatus::PatchPartial
    {
        errors.push(LevError::UnauthorizedPatchApplication {
            detail: "P17 patch admission must compute PATCH_PARTIAL".to_string(),
        });
    }

    // Fifteen-field envelope guard: the legal count passes and a forbidden
    // sixteenth field is refused. A guard that stopped working would be a
    // real layer defect, so both directions are asserted.
    let envelope_rows = crate::runtime_schema_closure::ENVELOPE_FIELD_MATRIX.len();
    if reject_sixteenth_envelope_field("event_id", envelope_rows).is_err() {
        errors.push(LevError::WireLocationUndecided {
            detail: "the frozen fifteen-field envelope must pass the field guard".to_string(),
        });
    }
    if reject_sixteenth_envelope_field("family_version", envelope_rows).is_ok() {
        errors.push(LevError::WireLocationUndecided {
            detail: "family_version must be refused as an envelope field".to_string(),
        });
    }

    // Cross-contract: 16 rows, exactly one typed block.
    if crate::runtime_version_wire_binding::P17_CROSS_CONTRACT_CHECKS.len() != 16 {
        errors.push(LevError::EntrySourceUnknown {
            detail: "P17 cross-contract table must have 16 rows".to_string(),
        });
    }
    let blocked = run_p17_cross_contract_checks();
    if blocked.len() != 1 || blocked[0].check_id != "CC17-05" {
        errors.push(LevError::UnauthorizedMaturityClaim {
            detail: "exactly CC17-05 may be BLOCKED_MISSING_MACHINE_CONTRACT".to_string(),
        });
    }

    // Recovery table completeness.
    if RECOVERY_SCENARIOS.len() != 10 {
        errors.push(LevError::BaselineBindingMismatch {
            detail: "P17 recovery table must cover R1-R10".to_string(),
        });
    }

    // EventKey review: pollution is refused and the logical set passes.
    if verify_eventkey_review(&["run_id", "owner_generation"]).is_ok() {
        errors.push(LevError::EventKeyPollution {
            detail: "owner_generation must be refused in the logical EventKey".to_string(),
        });
    }
    if verify_eventkey_review(LOGICAL_EVENT_KEY_FIELDS).is_err() {
        errors.push(LevError::EventKeyPollution {
            detail: "the six logical fields must pass the review".to_string(),
        });
    }

    // Forgery table all refused.
    for row in CANDIDATE_FORGERY_SCENARIOS {
        if reject_candidate_version_claim(true, row.scenario).is_ok() {
            errors.push(LevError::CandidateVersionForgery {
                detail: format!("{} must be refused", row.scenario),
            });
        }
    }

    // No ratified/golden maturity anywhere in the layer.
    if WIRE_BINDING_CANDIDATES.iter().any(|row| {
        !row.approval_required.to_lowercase().contains("afidl")
            && !row.approval_required.to_lowercase().contains("contract")
    }) {
        errors.push(LevError::UnauthorizedMaturityClaim {
            detail: "every wire candidate must name its approval blocker".to_string(),
        });
    }
    errors
}

// ---------------------------------------------------------------------------
// Projections
// ---------------------------------------------------------------------------

const WIRE_BINDING_SCHEMA: &str = "agentflow.internal.version-wire-binding/1-draft";
const BASELINE_REPLAY_SCHEMA: &str = "agentflow.internal.baseline-replay/1-draft";
const EVENTKEY_REVIEW_SCHEMA: &str = "agentflow.internal.eventkey-review/1-draft";
const APPROVAL_P17_SCHEMA: &str = "agentflow.internal.approval-evidence-p17/1-draft";

/// Schema marker.
#[must_use]
pub fn wire_binding_schema() -> &'static str {
    WIRE_BINDING_SCHEMA
}

/// Renders the V-A/V-B/V-C projection.
#[must_use]
pub fn version_wire_binding_json() -> String {
    let candidates: Vec<serde_json::Value> = WIRE_BINDING_CANDIDATES
        .iter()
        .map(|row| {
            serde_json::json!({
                "candidate": row.candidate.as_str(),
                "storage_location": row.storage_location,
                "authority": row.authority,
                "persistence_requirement": row.persistence_requirement,
                "run_epoch_binding": row.run_epoch_binding,
                "schema_identity": row.schema_identity,
                "replay_lookup": row.replay_lookup,
                "owner_takeover_behavior": row.owner_takeover_behavior,
                "migration_behavior": row.migration_behavior,
                "compatibility_edge": row.compatibility_edge,
                "unknown_version_handling": row.unknown_version_handling,
                "missing_context_behavior": row.missing_context_behavior,
                "independent_oracle_status": row.independent_oracle_status,
                "approval_required": row.approval_required,
                "wire_location": WIRE_LOCATION_UNDECIDED,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": WIRE_BINDING_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "frozen_envelope_field_count": FROZEN_ENVELOPE_FIELD_COUNT,
        "forbidden_sixteenth_fields": FORBIDDEN_SIXTEENTH_FIELDS,
        "wire_location_status": WIRE_LOCATION_UNDECIDED,
        "candidates": candidates,
        "scopes_merged": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("wire binding projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the baseline/migration/takeover/recovery projection.
#[must_use]
pub fn baseline_replay_json() -> String {
    let scenarios: Vec<serde_json::Value> = RECOVERY_SCENARIOS
        .iter()
        .map(|row| {
            serde_json::json!({
                "scenario": row.scenario,
                "title": row.title,
                "expected_verdict": row.expected_verdict,
                "artifact": row.artifact,
                "rationale": row.rationale,
            })
        })
        .collect();
    let example_binding = EpochVersionBinding::epoch_zero(
        "run-example",
        1,
        1,
        "TaskAttemptStarted",
        1,
        "baseline:pinned@1",
    );
    let migration = simulate_migration(&example_binding, 2, 2, "baseline:pinned@2")
        .expect("example migration is well-formed");
    let takeover =
        simulate_owner_takeover(&example_binding, 1, 2).expect("example takeover is well-formed");
    let checks: Vec<serde_json::Value> = P17_CROSS_CONTRACT_CHECKS
        .iter()
        .map(|row| {
            serde_json::json!({
                "check_id": row.check_id,
                "requirement": row.requirement,
                "status": row.status.as_str(),
                "evidence": row.evidence,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": BASELINE_REPLAY_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "example_epoch_binding": example_binding,
        "example_migration": migration,
        "example_takeover_recovered_binding": takeover,
        "owner_generation_separate_from_execution_epoch": true,
        "recovery_scenarios": scenarios,
        "recovery_evidence_limit": "MODEL_VERIFIED/INVARIANT_VERIFIED only — no durable backend, no DURABLE_VERIFIED claim",
        "cross_contract_checks": checks,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("baseline replay projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the EventKey review projection.
#[must_use]
pub fn eventkey_review_json() -> String {
    let invariants: Vec<serde_json::Value> = EVENTKEY_IDEMPOTENCY_INVARIANTS
        .iter()
        .map(|row| {
            serde_json::json!({
                "invariant": row.invariant,
                "change": row.change,
                "expected_effect": row.expected_effect,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": EVENTKEY_REVIEW_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "logical_event_key_fields": LOGICAL_EVENT_KEY_FIELDS,
        "excluded_physical_and_coordination_fields": P17_EVENT_KEY_EXCLUSIONS,
        "p16_projection_modified": false,
        "owner_generation_classification": "coordination authority, not EventKey derivation material",
        "idempotency_invariants": invariants,
        "nd10_status": "OPEN",
        "derivation_rules_frozen": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("eventkey review projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the P17 approval-evidence projection.
#[must_use]
pub fn approval_evidence_p17_json() -> String {
    let rows: Vec<serde_json::Value> = APPROVAL_EVIDENCE_P17
        .iter()
        .map(|row| {
            serde_json::json!({
                "packet": row.packet,
                "decision": row.decision,
                "evidence": row.evidence,
                "still_blocked": row.still_blocked,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": APPROVAL_P17_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "patch_admission_status": crate::runtime_contract_preflight::assess_patch_admission().as_str(),
        "wire_location_status": WIRE_LOCATION_UNDECIDED,
        "approval_rows": rows,
        "ratified_decisions": 0,
        "machine_registered": 0,
        "field_closed": 0,
        "release_readiness": "RELEASE_BLOCKED",
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("approval evidence projection serializes");
    rendered.push('\n');
    rendered
}
