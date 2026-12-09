//! Runtime / platform incident taxonomy (v6 §22.12/§24.15).
//!
//! Six result planes stay strictly separated: an incident is never a
//! workflow `FailureValue`, never caught by HANDLE, never converted into a
//! journal fact or a reducer mutation. Incidents block semantic progression
//! through an operational gate and route to safe halt / investigation /
//! recovery instead.

use crate::AuditError;
use crate::integrity::DraftAuditDigest;

/// The six v6 result planes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultPlane {
    /// Business semantic failure (workflow FailureValue).
    SemanticFailure,
    /// Structured control termination.
    ControlTermination,
    /// Recovery lifecycle state (non-terminal when blocked).
    RecoveryState,
    /// Operational condition (quota, capacity, placement).
    OperationalCondition,
    /// Runtime/protocol anomaly truth.
    RuntimeProtocolIncident,
    /// Platform degradation.
    PlatformDegradation,
}

impl ResultPlane {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ResultPlane::SemanticFailure => "SEMANTIC_FAILURE",
            ResultPlane::ControlTermination => "CONTROL_TERMINATION",
            ResultPlane::RecoveryState => "RECOVERY_STATE",
            ResultPlane::OperationalCondition => "OPERATIONAL_CONDITION",
            ResultPlane::RuntimeProtocolIncident => "RUNTIME_PROTOCOL_INCIDENT",
            ResultPlane::PlatformDegradation => "PLATFORM_DEGRADATION",
        }
    }
}

/// Runtime incident kinds (v6 §24.15 names plus security/storage/invariant
/// anomalies). Internal draft vocabulary, not a registered wire enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeIncidentKind {
    /// An internal invariant was violated.
    RuntimeInvariantViolation,
    /// Journal content did not verify against its semantic contract.
    JournalSemanticMismatch,
    /// A protocol-level conflict occurred.
    ProtocolConflict,
    /// A runtime command conflict occurred.
    CommandConflict,
    /// An artifact failed integrity verification.
    ArtifactIntegrityViolation,
    /// A durability invariant was violated.
    DurabilityInvariantViolation,
    /// A security gate failed.
    SecurityGateFailure,
    /// A compatibility boundary was crossed.
    CompatibilityIncident,
    /// Storage-layer anomaly.
    StorageIncident,
    /// Audit chain/segment integrity anomaly.
    AuditIntegrityIncident,
}

impl RuntimeIncidentKind {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            RuntimeIncidentKind::RuntimeInvariantViolation => "RuntimeInvariantViolation",
            RuntimeIncidentKind::JournalSemanticMismatch => "JournalSemanticMismatch",
            RuntimeIncidentKind::ProtocolConflict => "ProtocolConflict",
            RuntimeIncidentKind::CommandConflict => "CommandConflict",
            RuntimeIncidentKind::ArtifactIntegrityViolation => "ArtifactIntegrityViolation",
            RuntimeIncidentKind::DurabilityInvariantViolation => "DurabilityInvariantViolation",
            RuntimeIncidentKind::SecurityGateFailure => "SecurityGateFailure",
            RuntimeIncidentKind::CompatibilityIncident => "CompatibilityIncident",
            RuntimeIncidentKind::StorageIncident => "StorageIncident",
            RuntimeIncidentKind::AuditIntegrityIncident => "AuditIntegrityIncident",
        }
    }

    /// The plane every incident kind belongs to: incidents never land in
    /// the semantic-failure or control-termination planes.
    #[must_use]
    pub const fn plane(self) -> ResultPlane {
        match self {
            RuntimeIncidentKind::StorageIncident => ResultPlane::PlatformDegradation,
            _ => ResultPlane::RuntimeProtocolIncident,
        }
    }
}

/// Evidence supporting an incident. Insufficient evidence is recorded as
/// uncertainty rather than a fabricated cause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentEvidence {
    /// Evidence source label.
    pub source: String,
    /// Draft digest of the evidence material.
    pub evidence_digest: DraftAuditDigest,
    /// Whether the evidence is sufficient to confirm the cause.
    pub sufficient: bool,
}

/// Incident disposition lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncidentDisposition {
    /// Detected at the operational gate.
    Detected,
    /// Semantic progression halted.
    OperationalGateHalted,
    /// Under investigation.
    UnderInvestigation,
    /// Recovery in progress.
    Recovering,
    /// Resolved without rewriting history.
    Resolved,
}

impl IncidentDisposition {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            IncidentDisposition::Detected => "DETECTED",
            IncidentDisposition::OperationalGateHalted => "OPERATIONAL_GATE_HALTED",
            IncidentDisposition::UnderInvestigation => "UNDER_INVESTIGATION",
            IncidentDisposition::Recovering => "RECOVERING",
            IncidentDisposition::Resolved => "RESOLVED",
        }
    }
}

/// One recorded incident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentRecord {
    /// Incident kind.
    pub kind: RuntimeIncidentKind,
    /// Result plane.
    pub plane: ResultPlane,
    /// Supporting evidence.
    pub evidence: IncidentEvidence,
    /// Current disposition.
    pub disposition: IncidentDisposition,
    /// Cause verification level (P19): a well-formed digest never
    /// confirms the cause on its own.
    pub cause_level: crate::hardening::IncidentCauseLevel,
}

impl IncidentRecord {
    /// Creates an incident and immediately halts semantic progression.
    /// The cause starts at OBSERVED/UNVERIFIED, never auto-verified.
    ///
    /// # Errors
    /// AUV-016 if a caller attempts to place an incident in the
    /// semantic-failure plane; AUV-002 on bad evidence material.
    pub fn detect(
        kind: RuntimeIncidentKind,
        evidence: IncidentEvidence,
    ) -> Result<Self, AuditError> {
        let plane = kind.plane();
        if matches!(
            plane,
            ResultPlane::SemanticFailure | ResultPlane::ControlTermination
        ) {
            return Err(AuditError::IncidentConvertedToWorkflowFailure {
                detail: format!("{} must not become a workflow failure", kind.as_str()),
            });
        }
        crate::evidence::screen_sensitive(&evidence.source)?;
        let cause_level = if evidence.sufficient {
            crate::hardening::IncidentCauseLevel::IncidentCauseUnverified
        } else {
            crate::hardening::IncidentCauseLevel::IncidentObserved
        };
        Ok(Self {
            kind,
            plane,
            evidence,
            disposition: IncidentDisposition::OperationalGateHalted,
            cause_level,
        })
    }

    /// P21 legacy closure: a generic authority-sufficient verdict can no
    /// longer verify an incident cause by itself. Use
    /// [`IncidentRecord::verify_cause_bound`] with an identity-bound
    /// [`IncidentCauseBinding`].
    ///
    /// # Errors
    /// MGV-016 always.
    pub fn verify_cause(
        self,
        _verdict: &crate::resolver::EvidenceAuthorityVerdict,
    ) -> Result<Self, crate::admission::MandatoryGateError> {
        Err(crate::admission::MandatoryGateError::LegacyIncidentBypass {
            detail: "generic authority verdict cannot verify an incident cause; \
                     use bind_incident_cause + verify_cause_bound"
                .to_string(),
        })
    }

    /// P20: verifies the cause through an identity-bound
    /// [`IncidentCauseBinding`]. A generic authority-sufficient verdict
    /// cannot verify an arbitrary incident: the binding must name this
    /// incident's evidence identity and digest.
    ///
    /// # Errors
    /// PBV-018 when the binding does not match this incident's evidence.
    pub fn verify_cause_bound(
        mut self,
        binding: &IncidentCauseBinding,
    ) -> Result<Self, crate::binding::ProofBindingError> {
        if binding.cause_evidence_identity != self.evidence.source
            || binding.cause_evidence_digest != self.evidence.evidence_digest
        {
            return Err(
                crate::binding::ProofBindingError::IncidentCauseProofMismatch {
                    detail: "cause proof binds a different incident evidence identity".to_string(),
                },
            );
        }
        self.cause_level = crate::hardening::IncidentCauseLevel::IncidentCauseVerified;
        Ok(self)
    }

    /// Moves the disposition forward; resolution never edits journal state.
    #[must_use]
    pub fn transition(self, next: IncidentDisposition) -> Self {
        Self {
            disposition: next,
            ..self
        }
    }
}

/// Operational conditions that are explicitly *not* incidents or failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationalConditionKind {
    /// Waiting for quota (operational condition).
    WaitingQuota,
    /// Recovery blocked (non-terminal recovery state).
    RecoveryBlocked,
    /// Recorder unavailable (platform condition, not policy denial).
    RecorderUnavailable,
    /// Worker lost (platform condition).
    WorkerLost,
}

impl OperationalConditionKind {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            OperationalConditionKind::WaitingQuota => "WaitingQuota",
            OperationalConditionKind::RecoveryBlocked => "RecoveryBlocked",
            OperationalConditionKind::RecorderUnavailable => "RecorderUnavailable",
            OperationalConditionKind::WorkerLost => "WorkerLost",
        }
    }

    /// Classifies the condition into its non-incident plane.
    #[must_use]
    pub const fn plane(self) -> ResultPlane {
        match self {
            OperationalConditionKind::RecoveryBlocked => ResultPlane::RecoveryState,
            _ => ResultPlane::OperationalCondition,
        }
    }
}

/// AUV-017 guard: audit/incident material is never a reducer input. This
/// crate has no reducer API by construction; the guard documents and tests
/// the forbidden direction.
///
/// # Errors
/// AUV-017 whenever a reducer-input claim is made.
pub fn reject_reducer_input_claim(claims_reducer_input: bool) -> Result<(), AuditError> {
    if claims_reducer_input {
        Err(AuditError::AuditDrivesReducer {
            detail: "audit and incident records never drive the canonical reducer".to_string(),
        })
    } else {
        Ok(())
    }
}

/// AUV-016 guard: incidents never synthesize workflow failure facts.
///
/// # Errors
/// AUV-016 on a conversion claim.
pub fn reject_workflow_failure_synthesis(claims_synthetic_failure: bool) -> Result<(), AuditError> {
    if claims_synthetic_failure {
        Err(AuditError::IncidentConvertedToWorkflowFailure {
            detail: "incidents route through the operational gate, not synthetic failure events"
                .to_string(),
        })
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// P20 identity-bound incident cause proof (task §11.3)
// ---------------------------------------------------------------------------

/// Sealed binding between one incident's cause evidence and a resolved
/// authority verdict. Private fields, no public constructor: only
/// [`bind_incident_cause`] can produce one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentCauseBinding {
    incident_identity: String,
    cause_evidence_identity: String,
    cause_evidence_digest: DraftAuditDigest,
    source_authority: String,
    run_id: String,
    execution_epoch: u64,
}

impl IncidentCauseBinding {
    /// Bound incident identity.
    #[must_use]
    pub fn incident_identity(&self) -> &str {
        &self.incident_identity
    }
    /// Bound cause evidence identity.
    #[must_use]
    pub fn cause_evidence_identity(&self) -> &str {
        &self.cause_evidence_identity
    }
    /// Bound run.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
    /// Bound epoch.
    #[must_use]
    pub const fn execution_epoch(&self) -> u64 {
        self.execution_epoch
    }
    /// Resolved source authority backing the cause verification.
    #[must_use]
    pub fn source_authority(&self) -> &str {
        &self.source_authority
    }
    /// Bound cause evidence digest.
    #[must_use]
    pub fn cause_evidence_digest(&self) -> &DraftAuditDigest {
        &self.cause_evidence_digest
    }
}

/// Binds an incident cause to resolved authority. A generic
/// `authority_sufficient = true` verdict cannot verify an arbitrary
/// incident: the binding names the exact incident, evidence identity,
/// source authority and run/epoch.
///
/// # Errors
/// PBV-018 on an unresolved verdict or incomplete binding.
#[allow(clippy::too_many_arguments)]
pub fn bind_incident_cause(
    incident_identity: &str,
    evidence: &IncidentEvidence,
    source_authority: &str,
    run_id: &str,
    execution_epoch: u64,
    verdict: &crate::resolver::EvidenceAuthorityVerdict,
) -> Result<IncidentCauseBinding, crate::binding::ProofBindingError> {
    use crate::binding::ProofBindingError;
    if !verdict.level.authority_sufficient() || verdict.error_code.is_some() {
        return Err(ProofBindingError::IncidentCauseProofMismatch {
            detail: "incident cause verification requires an authority-sufficient verdict"
                .to_string(),
        });
    }
    if incident_identity.is_empty()
        || evidence.source.is_empty()
        || source_authority.is_empty()
        || run_id.is_empty()
    {
        return Err(ProofBindingError::IncidentCauseProofMismatch {
            detail: "incident cause binding requires complete identity fields".to_string(),
        });
    }
    Ok(IncidentCauseBinding {
        incident_identity: incident_identity.to_string(),
        cause_evidence_identity: evidence.source.clone(),
        cause_evidence_digest: evidence.evidence_digest.clone(),
        source_authority: source_authority.to_string(),
        run_id: run_id.to_string(),
        execution_epoch,
    })
}

/// The four separately queryable projection views (P18 task §13.6).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IncidentProjection {
    /// Business outcomes.
    pub outcomes: Vec<String>,
    /// Operational conditions.
    pub conditions: Vec<String>,
    /// Incident records (kind tokens).
    pub incidents: Vec<String>,
    /// Recovery status/cause.
    pub recovery_status: Vec<String>,
}

impl IncidentProjection {
    /// Builds the four disjoint views from incident records and conditions;
    /// they are never merged into one generic error list.
    #[must_use]
    pub fn from_records(
        records: &[IncidentRecord],
        conditions: &[OperationalConditionKind],
    ) -> Self {
        Self {
            outcomes: Vec::new(),
            conditions: conditions
                .iter()
                .map(|kind| kind.as_str().to_string())
                .collect(),
            incidents: records
                .iter()
                .map(|record| record.kind.as_str().to_string())
                .collect(),
            recovery_status: records
                .iter()
                .map(|record| record.disposition.as_str().to_string())
                .collect(),
        }
    }
}
