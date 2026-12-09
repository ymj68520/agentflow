//! P21 mandatory security gate validator, entry-surface inventory and
//! independent-oracle runner (task §3/§13/§14).
//!
//! The module documents every authority-sensitive entry with twelve
//! attributes, proves the single mandatory admission boundary and runs
//! the independently generated 70-case oracle. All material is internal
//! draft; no release gate is opened.

use af_audit_runtime::admission::MandatoryGateError;
use std::collections::BTreeSet;

/// The six entry classifications (task §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryDisposition {
    /// A release-reachable entry that enforces the mandatory gate.
    AuthorizedEntry,
    /// A pure query/check with no state-mutating capability.
    ReadOnlyDiagnostic,
    /// A retained legacy entry with no authorizing power.
    LegacyNonAuthorizing,
    /// Only reachable under test builds.
    TestOnly,
    /// An internal state transition behind the sealed permit path.
    InternalTransition,
    /// An entry whose authority is not yet machine-contractable.
    Unverified,
}

impl EntryDisposition {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            EntryDisposition::AuthorizedEntry => "AUTHORIZED_ENTRY",
            EntryDisposition::ReadOnlyDiagnostic => "READ_ONLY_DIAGNOSTIC",
            EntryDisposition::LegacyNonAuthorizing => "LEGACY_NON_AUTHORIZING",
            EntryDisposition::TestOnly => "TEST_ONLY",
            EntryDisposition::InternalTransition => "INTERNAL_TRANSITION",
            EntryDisposition::Unverified => "UNVERIFIED",
        }
    }
}

/// One row of the entry-surface inventory (twelve attributes, task §3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySurfaceRow {
    /// Stable entry id.
    pub entry_id: &'static str,
    /// Qualified symbol.
    pub symbol: &'static str,
    /// Rust visibility.
    pub visibility: &'static str,
    /// Reachable from a normal release build.
    pub release_reachable: bool,
    /// Expected caller class.
    pub caller: &'static str,
    /// Authority requirement.
    pub authority_requirement: &'static str,
    /// Commit requirement.
    pub commit_requirement: &'static str,
    /// State transition performed.
    pub state_transition: &'static str,
    /// Side-effect capability.
    pub side_effect_capability: &'static str,
    /// Whether the mandatory gate is enforced.
    pub mandatory_gate_enforced: bool,
    /// Residual bypass risk.
    pub bypass_risk: &'static str,
    /// Final classification.
    pub disposition: EntryDisposition,
}

/// The full entry-surface inventory. Every action-starting entry either
/// enforces the mandatory gate or cannot start an action.
#[must_use]
#[allow(clippy::enum_glob_use)]
pub fn entry_surface_inventory() -> Vec<EntrySurfaceRow> {
    use EntryDisposition::*;
    vec![
        EntrySurfaceRow {
            entry_id: "ES-01",
            symbol: "MandatoryActionGate::admit",
            visibility: "pub",
            release_reachable: true,
            caller: "protected-action coordinator",
            authority_requirement: "ActionBoundAuthorityProof revalidated",
            commit_requirement: "bound AuditCommitWitness on durable path",
            state_transition: "CAS START_AUTHORIZED + sealed permit",
            side_effect_capability: "model admission only",
            mandatory_gate_enforced: true,
            bypass_risk: "in-process memory tampering out of scope",
            disposition: AuthorizedEntry,
        },
        EntrySurfaceRow {
            entry_id: "ES-02",
            symbol: "ProtectedActionMachine::request_start_with_permit",
            visibility: "pub",
            release_reachable: true,
            caller: "coordinator holding a permit",
            authority_requirement: "sealed ActionAdmissionPermit bound to the action",
            commit_requirement: "audit seq recorded on the track",
            state_transition: "lifecycle track to ActionReady",
            side_effect_capability: "in-memory lifecycle only",
            mandatory_gate_enforced: true,
            bypass_risk: "permit forgery blocked by private fields (E0616)",
            disposition: InternalTransition,
        },
        EntrySurfaceRow {
            entry_id: "ES-03",
            symbol: "DualGateVerdict::evaluate_gates",
            visibility: "pub",
            release_reachable: true,
            caller: "diagnostics",
            authority_requirement: "none: pure boolean evaluation",
            commit_requirement: "none",
            state_transition: "none",
            side_effect_capability: "none",
            mandatory_gate_enforced: false,
            bypass_risk: "cannot produce a permit; type system blocks substitution",
            disposition: ReadOnlyDiagnostic,
        },
        EntrySurfaceRow {
            entry_id: "ES-04",
            symbol: "AuditRecorder::pre_action_durable_permitted",
            visibility: "pub",
            release_reachable: true,
            caller: "coordinator holding a permit",
            authority_requirement: "permit action_id equals protected_action",
            commit_requirement: "durable append before counter increase",
            state_transition: "protected_action_count increment",
            side_effect_capability: "in-memory audit append",
            mandatory_gate_enforced: true,
            bypass_risk: "permit mismatch rejected before any counter move",
            disposition: AuthorizedEntry,
        },
        EntrySurfaceRow {
            entry_id: "ES-05",
            symbol: "AuditRecorder::record_projection",
            visibility: "pub",
            release_reachable: true,
            caller: "evidence projection",
            authority_requirement: "evidence refs present (AUV-002)",
            commit_requirement: "none for action start",
            state_transition: "audit append or deferred repair",
            side_effect_capability: "audit history only",
            mandatory_gate_enforced: false,
            bypass_risk: "cannot start a protected action",
            disposition: InternalTransition,
        },
        EntrySurfaceRow {
            entry_id: "ES-06",
            symbol: "LegalHoldAuthorityCandidate::place_hold/release_hold",
            visibility: "pub",
            release_reachable: true,
            caller: "retention coordinator",
            authority_requirement: "internally routed through HoldOperationProof",
            commit_requirement: "n/a",
            state_transition: "hold set mutation",
            side_effect_capability: "legal-hold bookkeeping",
            mandatory_gate_enforced: true,
            bypass_risk: "legacy signature retained; proof issued internally",
            disposition: LegacyNonAuthorizing,
        },
        EntrySurfaceRow {
            entry_id: "ES-07",
            symbol: "LegalHoldAuthorityCandidate::place_hold_authorized/release_hold_authorized",
            visibility: "pub",
            release_reachable: true,
            caller: "coordinator holding HoldOperationProof",
            authority_requirement: "operation/hold/revision-bound proof",
            commit_requirement: "n/a",
            state_transition: "hold set mutation",
            side_effect_capability: "legal-hold bookkeeping",
            mandatory_gate_enforced: true,
            bypass_risk: "cross-operation reuse rejected (PBV-016)",
            disposition: AuthorizedEntry,
        },
        EntrySurfaceRow {
            entry_id: "ES-08",
            symbol: "append_correction",
            visibility: "pub",
            release_reachable: true,
            caller: "audit correction (legacy)",
            authority_requirement: "authorized: label is format auxiliary only",
            commit_requirement: "append-only history",
            state_transition: "new audit record",
            side_effect_capability: "audit history only",
            mandatory_gate_enforced: false,
            bypass_risk: "cannot authorize actions; structural path preferred (MGV-015)",
            disposition: LegacyNonAuthorizing,
        },
        EntrySurfaceRow {
            entry_id: "ES-09",
            symbol: "append_correction_authorized",
            visibility: "pub",
            release_reachable: true,
            caller: "coordinator holding CorrectionAuthority",
            authority_requirement: "stream/seq/evidence-bound authority",
            commit_requirement: "append-only history",
            state_transition: "new audit record",
            side_effect_capability: "audit history only",
            mandatory_gate_enforced: true,
            bypass_risk: "cross-stream reuse rejected (PBV-017)",
            disposition: AuthorizedEntry,
        },
        EntrySurfaceRow {
            entry_id: "ES-10",
            symbol: "IncidentRecord::verify_cause",
            visibility: "pub",
            release_reachable: true,
            caller: "legacy diagnostics",
            authority_requirement: "closed: generic verdict always MGV-016",
            commit_requirement: "n/a",
            state_transition: "none (always errors)",
            side_effect_capability: "none",
            mandatory_gate_enforced: true,
            bypass_risk: "identity-bound verify_cause_bound is the only success path",
            disposition: LegacyNonAuthorizing,
        },
        EntrySurfaceRow {
            entry_id: "ES-11",
            symbol: "IncidentRecord::verify_cause_bound",
            visibility: "pub",
            release_reachable: true,
            caller: "incident coordinator",
            authority_requirement: "IncidentCauseBinding identity match",
            commit_requirement: "n/a",
            state_transition: "cause level to verified",
            side_effect_capability: "incident metadata only",
            mandatory_gate_enforced: true,
            bypass_risk: "generic verdict cannot verify (PBV-018)",
            disposition: AuthorizedEntry,
        },
        EntrySurfaceRow {
            entry_id: "ES-12",
            symbol: "execute_repair",
            visibility: "pub",
            release_reachable: true,
            caller: "repair coordinator",
            authority_requirement: "authority-sufficient verdict (AHV-016 guard)",
            commit_requirement: "append-only backfill",
            state_transition: "new backfill record",
            side_effect_capability: "audit history only",
            mandatory_gate_enforced: false,
            bypass_risk: "cannot start protected actions",
            disposition: LegacyNonAuthorizing,
        },
        EntrySurfaceRow {
            entry_id: "ES-13",
            symbol: "TestCommitAuthority::issue_test_witness/issue_bound_test_witness",
            visibility: "pub",
            release_reachable: true,
            caller: "test/model coordinator",
            authority_requirement: "queryable commit fact; bound path checks commitment",
            commit_requirement: "model commit only",
            state_transition: "sealed witness issuance",
            side_effect_capability: "test-only evidence",
            mandatory_gate_enforced: true,
            bypass_risk: "production level unreachable (MGV-018)",
            disposition: TestOnly,
        },
        EntrySurfaceRow {
            entry_id: "ES-14",
            symbol: "TestCommitAuthority::verify_witness/verify_bound_witness",
            visibility: "pub",
            release_reachable: true,
            caller: "admission gate",
            authority_requirement: "fact/record/binding reconciliation",
            commit_requirement: "read-only verification",
            state_transition: "none",
            side_effect_capability: "none",
            mandatory_gate_enforced: true,
            bypass_risk: "mismatch fails closed",
            disposition: ReadOnlyDiagnostic,
        },
        EntrySurfaceRow {
            entry_id: "ES-15",
            symbol: "consume_permit_for_start/record_outcome",
            visibility: "pub",
            release_reachable: true,
            caller: "coordinator after admission",
            authority_requirement: "permit bound to the action track",
            commit_requirement: "CAS transition record",
            state_transition: "INVOCATION_STARTED / OUTCOME_*",
            side_effect_capability: "in-memory state only",
            mandatory_gate_enforced: true,
            bypass_risk: "double consumption rejected (MGV-005)",
            disposition: InternalTransition,
        },
        EntrySurfaceRow {
            entry_id: "ES-16",
            symbol: "fault_injection::* / AuditStream::records_mut_internal",
            visibility: "cfg(test) private",
            release_reachable: false,
            caller: "crate tests only",
            authority_requirement: "absent from release artifacts",
            commit_requirement: "n/a",
            state_transition: "test mutation",
            side_effect_capability: "test only",
            mandatory_gate_enforced: true,
            bypass_risk: "E0433/E0599 in release probe",
            disposition: TestOnly,
        },
    ]
}

/// Structural validation of the mandatory-gate model (task §13 rules).
#[must_use]
pub fn validate_mandatory_security_gate() -> Vec<MandatoryGateError> {
    let mut errors = Vec::new();
    let inventory = entry_surface_inventory();

    // Rule 1: every action-starting release entry enforces the gate.
    for row in &inventory {
        if row.release_reachable
            && row.state_transition.contains("counter")
            && !row.mandatory_gate_enforced
        {
            errors.push(MandatoryGateError::LegacyStartBypass {
                detail: format!("{} can move a start counter without the gate", row.symbol),
            });
        }
    }

    // Rule 2: unique permit-issuing boundary.
    let permit_sources: Vec<&EntrySurfaceRow> = inventory
        .iter()
        .filter(|row| row.symbol.contains("MandatoryActionGate::admit"))
        .collect();
    if permit_sources.len() != 1 {
        errors.push(MandatoryGateError::UnauthorizedAdmission {
            detail: "exactly one mandatory admission boundary must exist".to_string(),
        });
    }

    // Rule 3: no UNVERIFIED disposition remains in the release inventory.
    if inventory
        .iter()
        .any(|row| row.disposition == EntryDisposition::Unverified)
    {
        errors.push(MandatoryGateError::ReleaseGateOpened {
            detail: "unverified entry present in the release inventory".to_string(),
        });
    }

    // Rule 4: the 21-code MGV vocabulary is complete.
    let codes: BTreeSet<&str> = (1..=21)
        .map(|index| match index {
            1 => MandatoryGateError::LegacyStartBypass {
                detail: String::new(),
            }
            .code(),
            2 => MandatoryGateError::UnauthorizedAdmission {
                detail: String::new(),
            }
            .code(),
            3 => MandatoryGateError::PermitForged {
                detail: String::new(),
            }
            .code(),
            4 => MandatoryGateError::PermitCrossAction {
                detail: String::new(),
            }
            .code(),
            5 => MandatoryGateError::PermitDoubleConsumption {
                detail: String::new(),
            }
            .code(),
            6 => MandatoryGateError::IncompletePreCommitBinding {
                detail: String::new(),
            }
            .code(),
            7 => MandatoryGateError::PostCommitRebinding {
                detail: String::new(),
            }
            .code(),
            8 => MandatoryGateError::CommitWitnessBindingMismatch {
                detail: String::new(),
            }
            .code(),
            9 => MandatoryGateError::ConsumptionAdmissionInconsistency {
                detail: String::new(),
            }
            .code(),
            10 => MandatoryGateError::AdmissionMachineInconsistency {
                detail: String::new(),
            }
            .code(),
            11 => MandatoryGateError::StaleOwnerFence {
                detail: String::new(),
            }
            .code(),
            12 => MandatoryGateError::UnknownAutoRetried {
                detail: String::new(),
            }
            .code(),
            13 => MandatoryGateError::CommitAckLossMisclassified {
                detail: String::new(),
            }
            .code(),
            14 => MandatoryGateError::UntrustedRecoveryState {
                detail: String::new(),
            }
            .code(),
            15 => MandatoryGateError::LegacyCorrectionBypass {
                detail: String::new(),
            }
            .code(),
            16 => MandatoryGateError::LegacyIncidentBypass {
                detail: String::new(),
            }
            .code(),
            17 => MandatoryGateError::LegacyHoldBypass {
                detail: String::new(),
            }
            .code(),
            18 => MandatoryGateError::TestCommitMasqueradesDurable {
                detail: String::new(),
            }
            .code(),
            19 => MandatoryGateError::ModelAtomicityMasqueradesDurable {
                detail: String::new(),
            }
            .code(),
            20 => MandatoryGateError::UnauthorizedMaturityClaim {
                detail: String::new(),
            }
            .code(),
            _ => MandatoryGateError::ReleaseGateOpened {
                detail: String::new(),
            }
            .code(),
        })
        .collect();
    if codes.len() != 21 {
        errors.push(MandatoryGateError::UnauthorizedMaturityClaim {
            detail: "MGV vocabulary must cover 21 stable codes".to_string(),
        });
    }

    // Rule 5: crash atomicity model covers 18 fault points and 16 threats.
    if af_audit_runtime::atomicity::AtomicityFault::ALL.len() != 18 {
        errors.push(MandatoryGateError::UntrustedRecoveryState {
            detail: "the crash model must cover C01-C18".to_string(),
        });
    }
    if af_audit_runtime::atomicity::threat_matrix().len() != 16 {
        errors.push(MandatoryGateError::ReleaseGateOpened {
            detail: "the threat matrix must contain 16 rows".to_string(),
        });
    }

    // Rule 6: durable and production claims stay blocked.
    if af_audit_runtime::admission::reject_durable_atomicity_claim(true).is_ok() {
        errors.push(MandatoryGateError::ModelAtomicityMasqueradesDurable {
            detail: "durable atomicity claim must be rejected".to_string(),
        });
    }
    if af_audit_runtime::admission::reject_test_commit_as_production(true).is_ok() {
        errors.push(MandatoryGateError::TestCommitMasqueradesDurable {
            detail: "production commit claim must be rejected".to_string(),
        });
    }

    // Rule 7: frozen protocol vocabulary and the P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::FROZEN_OPCODES.len() != 13
    {
        errors.push(MandatoryGateError::UnauthorizedMaturityClaim {
            detail: "frozen protocol vocabulary changed".to_string(),
        });
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(MandatoryGateError::ReleaseGateOpened {
            detail: "the P17 alignment patch must stay review-only".to_string(),
        });
    }
    errors
}

// The oracle runner and projections live in the following submodules.
mod oracle;
mod projection;
pub use oracle::*;
pub use projection::*;
