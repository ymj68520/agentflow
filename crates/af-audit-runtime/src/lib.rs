//! `af-audit-runtime` — the P18 internal Audit / Incident / Security
//! Evidence plane (v6 §24.20).
//!
//! Authority separation is the whole point of this crate:
//!
//! ```text
//! Canonical Journal          = Workflow Semantic Truth
//! Primary Security Evidence  = Authorization / Execution-Security Truth
//! Audit                      = Security / Compliance History
//! Trace                      = Observability
//! Incident                   = Runtime / Platform Anomaly Truth
//! Provenance                 = Data Lineage
//! Usage Ledger               = Accounting Truth
//! ```
//!
//! Hard boundaries enforced by construction and by tests:
//! - Audit is never a second workflow journal: per-stream [`AuditSeq`] has no
//!   global order and is a different type from the journal sequence.
//! - Audit records only *reference* primary evidence; they cannot issue
//!   grants, replace policy decisions or feed the reducer.
//! - Integrity uses an explicitly internal draft SHA-256 material
//!   ([`DraftAuditDigest`], `INTERNAL_AUDIT_SHA256_DRAFT`), never the frozen
//!   14-domain HashV1 registry and never a claimed digital signature.
//! - Everything here is INTERNAL / NON-WIRE / NOT-FROZEN: in-memory
//!   deterministic simulation, no durable backend, signing service or
//!   external anchor.
//!
//! [`AuditError`] carries the stable `AUV-###` diagnostic vocabulary shared
//! with the `af-spec` draft validator.
//!
//! # P19 release-surface compile-fail evidence
//!
//! Doctests compile as external crates, so these `compile_fail` blocks prove
//! the dangerous mutation paths are invisible to release dependents (E0603
//! visibility), not merely hidden from documentation.
//!
//! The private fault-injection module cannot be named externally:
//!
//! ```compile_fail
//! af_audit_runtime::fault_injection::delete_record;
//! ```
//!
//! Appended records expose no mutable accessor:
//!
//! ```compile_fail
//! use af_audit_runtime::stream::AuditStream;
//! fn x(stream: &mut AuditStream) {
//!     stream.records_mut_internal();
//! }
//! ```
//!
//! Trusted anchors cannot be self-declared from a string label:
//!
//! ```compile_fail
//! use af_audit_runtime::segment::SegmentSealCandidate;
//! fn x(seal: SegmentSealCandidate) -> SegmentSealCandidate {
//!     seal.with_test_anchor("self-declared")
//! }
//! ```
//!
//! P20 sealed proofs cannot be forged by a release dependent (E0451:
//! private fields, no public constructor):
//!
//! ```compile_fail
//! use af_audit_runtime::binding::{ActionBoundAuthorityProof, OperationAuthorizationLevel};
//! fn x() -> ActionBoundAuthorityProof {
//!     ActionBoundAuthorityProof {
//!         proof_id: "forged".to_string(),
//!         evidence_kind: String::new(),
//!         evidence_identity: String::new(),
//!         authority_object_identity: String::new(),
//!         authority_revision: 0,
//!         run_id: String::new(),
//!         execution_epoch: 0,
//!         required_scope: String::new(),
//!         action_id: "any".to_string(),
//!         exact_intent_digest: todo!(),
//!         operation_kind: String::new(),
//!         target_resource: String::new(),
//!         owner_generation: 0,
//!         policy_grant_reference: String::new(),
//!         issuance_snapshot_revision: 0,
//!         level: OperationAuthorizationLevel::ActionAuthorizationVerified,
//!         provenance: "forged",
//!     }
//! }
//! ```
//!
//! P20 commit witnesses have the same sealed construction:
//!
//! ```compile_fail
//! use af_audit_runtime::witness::{AuditCommitWitness, CommitStatusLevel};
//! fn x() -> AuditCommitWitness {
//!     AuditCommitWitness {
//!         stream: todo!(),
//!         seq: todo!(),
//!         record_digest: todo!(),
//!         audit_append_identity: String::new(),
//!         action_id: "any".to_string(),
//!         exact_intent_digest: todo!(),
//!         authority_proof_reference: String::new(),
//!         authority_revision: 0,
//!         run_id: String::new(),
//!         execution_epoch: 0,
//!         commit_generation: 0,
//!         status: CommitStatusLevel::ProductionDurableCommitVerified,
//!         provenance: "forged",
//!     }
//! }
//! ```
//!
//! P20 internal commit-support helpers are private to the crate:
//!
//! ```compile_fail
//! af_audit_runtime::witness::witness_private_support::fact_label;
//! ```
//!
//! P21 admission permits have the same sealed construction (E0616):
//!
//! ```compile_fail
//! use af_audit_runtime::admission::ActionAdmissionPermit;
//! fn x() -> ActionAdmissionPermit {
//!     ActionAdmissionPermit {
//!         permit_id: "forged".to_string(),
//!         action_id: "any".to_string(),
//!         delivery_id: String::new(),
//!         exact_intent_digest: todo!(),
//!         run_id: String::new(),
//!         execution_epoch: 0,
//!         required_scope: String::new(),
//!         authority_revision: 0,
//!         owner_generation: 0,
//!         proof_id: String::new(),
//!         commit_generation: None,
//!         bound_commitment: String::new(),
//!         cas_version: 0,
//!         provenance: "forged",
//!     }
//! }
//! ```
//!
//! P21 the free-form legacy start entry no longer exists (E0599):
//!
//! ```compile_fail
//! use af_audit_runtime::action::{DualGateVerdict, ProtectedActionIdentity, ProtectedActionMachine};
//! fn x(machine: &mut ProtectedActionMachine) {
//!     let identity = ProtectedActionIdentity::new("a", "d");
//!     let gates = DualGateVerdict {
//!         authority_sufficient: true,
//!         pre_action_durability_satisfied: true,
//!     };
//!     machine.request_start(identity, "audit-a", gates, Some(1));
//! }
//! ```

pub mod action;
pub mod admission;
pub mod aev;
pub mod atomicity;
pub mod authority_source;
pub mod binding;
pub mod bov;
pub mod capability;
pub mod closure;
pub mod cmv;
pub mod commit_binding;
pub mod commitment_canonical;
pub mod commitment_producer;
pub mod consumption;
pub mod cpc;
pub mod cpv;
pub mod dlv;
pub mod dti;
pub mod durable;
pub mod durable_decision;
pub mod durable_prototype;
pub mod ebv;
pub mod ecv;
pub mod eev;
pub mod enforcement;
pub mod evidence;
pub mod evidence_epoch;
pub mod evidence_epoch_matrix;
pub mod fact_separation;
#[cfg(test)]
mod fault_injection;
pub mod freshness;
pub mod ftv;
pub mod gate;
pub mod gav;
pub mod ghv;
pub mod gnv;
pub mod hardening;
pub mod hrv;
pub mod incident;
pub mod integrity;
pub mod invariants;
pub mod kernel_reader;
pub mod kernel_writer;
pub mod klv;
pub mod lcr;
pub mod liv;
pub mod lsv;
pub mod msv;
pub mod p24_matrix;
pub mod p25_matrix;
pub mod p26_matrix;
pub mod p27_matrix;
pub mod p28_matrix;
pub mod p29_matrix;
pub mod p30_matrix;
pub mod p31_matrix;
pub mod p32_matrix;
pub mod p33_matrix;
pub mod p34_matrix;
pub mod p35_matrix;
pub mod p36_matrix;
pub mod p37_matrix;
pub mod p38_matrix;
pub mod p39_matrix;
pub mod p40_matrix;
pub mod p41_matrix;
pub mod p42_matrix;
pub mod p43_matrix;
pub mod p44_matrix;
pub mod p45_matrix;
pub mod p46_matrix;
pub mod pav;
pub mod pcv;
pub mod platform;
pub mod platform_authority;
pub mod precommit;
pub mod precommit_gate;
pub mod projection;
pub mod protected_transaction;
pub mod recorder;
pub mod recovery;
pub mod recovery_lineage;
pub mod repair;
pub mod repair_authority;
pub mod repair_transaction;
pub mod resolver;
pub mod rrv;
pub mod sav;
pub mod segment;
pub mod storage_contract;
pub mod store_authority;
pub mod stream;
pub mod tbv;
pub mod tiv;
pub mod transaction;
pub mod trust;
pub mod witness;

pub use admission::MandatoryGateError;
pub use binding::ProofBindingError;
pub use hardening::HardeningError;
pub use integrity::{DigestClass, IntegrityVerificationLevel};
pub use invariants::reject_cross_plane_authority;

use std::fmt;

// ---------------------------------------------------------------------------
// AUV stable diagnostic vocabulary (P18 task §17.1)
// ---------------------------------------------------------------------------

/// All errors raised by the internal audit plane. Codes are stable machine
/// tokens; the af-spec validator reuses the same `AUV-###` family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditError {
    /// AUV-001: audit material is presented as canonical journal truth.
    AuditMasqueradesJournal {
        /// Detail.
        detail: String,
    },
    /// AUV-002: an audit record is presented as primary security evidence.
    AuditMasqueradesPrimaryEvidence {
        /// Detail.
        detail: String,
    },
    /// AUV-003: audit sequence and journal sequence are mixed.
    AuditSeqJournalSeqMix {
        /// Detail.
        detail: String,
    },
    /// AUV-004: a sequence/record crosses stream boundaries.
    CrossStreamSequence {
        /// Detail.
        detail: String,
    },
    /// AUV-005: the audit hash chain is broken (head/link/order mismatch).
    AuditChainBroken {
        /// Detail.
        detail: String,
    },
    /// AUV-006: audit hash material does not verify.
    HashMaterialMismatch {
        /// Detail.
        detail: String,
    },
    /// AUV-007: an unauthorized digest domain is claimed for audit hashes.
    UnauthorizedDigestDomain {
        /// Detail.
        detail: String,
    },
    /// AUV-008: full tamper detection is claimed without a trusted anchor.
    IntegrityClaimWithoutAnchor {
        /// Detail.
        detail: String,
    },
    /// AUV-009: a segment seq range is discontinuous.
    SegmentRangeDiscontinuous {
        /// Detail.
        detail: String,
    },
    /// AUV-010: a Merkle root or proof does not verify.
    MerkleRootMismatch {
        /// Detail.
        detail: String,
    },
    /// AUV-011: a protected action runs while the recorder is unavailable.
    ProtectedActionWithRecorderDown {
        /// Detail.
        detail: String,
    },
    /// AUV-012: a policy denial is misclassified as recorder unavailability.
    PolicyDeniedMisclassified {
        /// Detail.
        detail: String,
    },
    /// AUV-013: repair fabricates or invents primary evidence.
    RepairFabricatesPrimaryEvidence {
        /// Detail.
        detail: String,
    },
    /// SAV-010 (P23): a repair proceeds without an operation-scoped proof.
    RepairOperationAuthorizationRequired {
        /// Detail.
        detail: String,
    },
    /// AUV-014: a correction modifies an existing record instead of appending.
    CorrectionModifiesRecord {
        /// Detail.
        detail: String,
    },
    /// AUV-015: a legal hold is bypassed by cleanup or projection rebuild.
    LegalHoldBypassed {
        /// Detail.
        detail: String,
    },
    /// AUV-016: a runtime incident is converted into a workflow failure.
    IncidentConvertedToWorkflowFailure {
        /// Detail.
        detail: String,
    },
    /// AUV-017: audit material is offered as a reducer semantic input.
    AuditDrivesReducer {
        /// Detail.
        detail: String,
    },
    /// AUV-018: oracle provenance/golden markers are tampered.
    ProvenanceOrGoldenTamper {
        /// Detail.
        detail: String,
    },
    /// AUV-019: an unauthorized ABI/registry maturity change is implied.
    UnauthorizedAbiRegistryChange {
        /// Detail.
        detail: String,
    },
    /// AUV-020: a release gate is reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
    /// TBV-018 (P27): a protected-category audit record (repair/correction/
    /// pre-action) was appended through the general entry without the sealed
    /// category permit.
    ProtectedAppendRequiresPermit {
        /// Detail.
        detail: String,
    },
}

impl AuditError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            AuditError::AuditMasqueradesJournal { .. } => "AUV-001",
            AuditError::AuditMasqueradesPrimaryEvidence { .. } => "AUV-002",
            AuditError::AuditSeqJournalSeqMix { .. } => "AUV-003",
            AuditError::CrossStreamSequence { .. } => "AUV-004",
            AuditError::AuditChainBroken { .. } => "AUV-005",
            AuditError::HashMaterialMismatch { .. } => "AUV-006",
            AuditError::UnauthorizedDigestDomain { .. } => "AUV-007",
            AuditError::IntegrityClaimWithoutAnchor { .. } => "AUV-008",
            AuditError::SegmentRangeDiscontinuous { .. } => "AUV-009",
            AuditError::MerkleRootMismatch { .. } => "AUV-010",
            AuditError::ProtectedActionWithRecorderDown { .. } => "AUV-011",
            AuditError::PolicyDeniedMisclassified { .. } => "AUV-012",
            AuditError::RepairFabricatesPrimaryEvidence { .. } => "AUV-013",
            AuditError::RepairOperationAuthorizationRequired { .. } => "SAV-010",
            AuditError::CorrectionModifiesRecord { .. } => "AUV-014",
            AuditError::LegalHoldBypassed { .. } => "AUV-015",
            AuditError::IncidentConvertedToWorkflowFailure { .. } => "AUV-016",
            AuditError::AuditDrivesReducer { .. } => "AUV-017",
            AuditError::ProvenanceOrGoldenTamper { .. } => "AUV-018",
            AuditError::UnauthorizedAbiRegistryChange { .. } => "AUV-019",
            AuditError::ReleaseGateOpened { .. } => "AUV-020",
            AuditError::ProtectedAppendRequiresPermit { .. } => "TBV-018",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            AuditError::AuditMasqueradesJournal { .. } => "audit_masquerades_journal",
            AuditError::AuditMasqueradesPrimaryEvidence { .. } => {
                "audit_masquerades_primary_evidence"
            }
            AuditError::AuditSeqJournalSeqMix { .. } => "audit_seq_journal_seq_mix",
            AuditError::CrossStreamSequence { .. } => "cross_stream_sequence",
            AuditError::AuditChainBroken { .. } => "audit_chain_broken",
            AuditError::HashMaterialMismatch { .. } => "hash_material_mismatch",
            AuditError::UnauthorizedDigestDomain { .. } => "unauthorized_digest_domain",
            AuditError::IntegrityClaimWithoutAnchor { .. } => "integrity_claim_without_anchor",
            AuditError::SegmentRangeDiscontinuous { .. } => "segment_range_discontinuous",
            AuditError::MerkleRootMismatch { .. } => "merkle_root_mismatch",
            AuditError::ProtectedActionWithRecorderDown { .. } => {
                "protected_action_with_recorder_down"
            }
            AuditError::PolicyDeniedMisclassified { .. } => "policy_denied_misclassified",
            AuditError::RepairFabricatesPrimaryEvidence { .. } => {
                "repair_fabricates_primary_evidence"
            }
            AuditError::RepairOperationAuthorizationRequired { .. } => {
                "repair_operation_authorization_required"
            }
            AuditError::CorrectionModifiesRecord { .. } => "correction_modifies_record",
            AuditError::LegalHoldBypassed { .. } => "legal_hold_bypassed",
            AuditError::IncidentConvertedToWorkflowFailure { .. } => {
                "incident_converted_to_workflow_failure"
            }
            AuditError::AuditDrivesReducer { .. } => "audit_drives_reducer",
            AuditError::ProvenanceOrGoldenTamper { .. } => "provenance_or_golden_tamper",
            AuditError::UnauthorizedAbiRegistryChange { .. } => "unauthorized_abi_registry_change",
            AuditError::ReleaseGateOpened { .. } => "release_gate_opened",
            AuditError::ProtectedAppendRequiresPermit { .. } => "protected_append_requires_permit",
        }
    }
}

impl fmt::Display for AuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for AuditError {}
