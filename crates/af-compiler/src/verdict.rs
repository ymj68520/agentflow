//! The frozen three-state analysis vocabulary and runtime obligations.
//!
//! v6 §14.6 freezes the compiler analysis outcome as a three-state concept:
//! `PROVEN_SAFE` / `PROVEN_INVALID` / `RUNTIME_OBLIGATION`. The proof layers
//! underneath (af-contract `ProofVerdict`, af-computation `LeafVerdict`) use
//! the four states `Proven` / `Violation` / `Unproven` / `RequiresEvidence`;
//! the mapping here is explicit and lossless in direction:
//!
//! ```text
//! Proven                        → PROVEN_SAFE
//! Violation                     → PROVEN_INVALID
//! Unproven | RequiresEvidence   → RUNTIME_OBLIGATION
//! ```
//!
//! A condition that can only be decided with run-time input is never forged
//! into a static verdict here: it becomes a [`RuntimeObligationTemplate`] —
//! an explicit, machine-referenced obligation for the runtime stage. The
//! template is an in-memory compiler object, **not** a wire ABI: the
//! obligation machine schema is not frozen, so nothing here serializes one
//! or claims public stability (SPEC task §7).

use crate::diagnostic::SemanticLocation;
use af_computation::{InheritedControlObligation, LeafDimensionProof, LeafVerdict};
use af_ir::ComputationId;

/// The frozen three-state analysis outcome (v6 §14.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StaticVerdict {
    ProvenSafe,
    ProvenInvalid,
    RuntimeObligation,
}

impl StaticVerdict {
    /// The explicit mapping from the underlying four-state proof verdict.
    #[must_use]
    pub const fn from_leaf_verdict(verdict: LeafVerdict) -> Self {
        match verdict {
            LeafVerdict::Proven => Self::ProvenSafe,
            LeafVerdict::Violation => Self::ProvenInvalid,
            LeafVerdict::Unproven | LeafVerdict::RequiresEvidence => Self::RuntimeObligation,
        }
    }

    /// Stable token (`proven_safe` / `proven_invalid` / `runtime_obligation`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProvenSafe => "proven_safe",
            Self::ProvenInvalid => "proven_invalid",
            Self::RuntimeObligation => "runtime_obligation",
        }
    }
}

/// What a runtime obligation template is owed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObligationSource {
    /// A runtime invariant of the P2 opcode normative sheets: the invariant
    /// is real and frozen as *specification*, but its enforcement belongs to
    /// the durable runtime (Journal / Reducer / Worker stages), not to the
    /// static compiler. `spec_source` carries the sheet's own v6 citation.
    OpcodeSheetInvariant {
        opcode: String,
        invariant_id: String,
        spec_source: String,
    },
    /// A contract dimension the static proof could not close
    /// (`Unproven` / `RequiresEvidence`), with its existing frozen rule id.
    ContractDimension {
        dimension: &'static str,
        rule_id: &'static str,
        verdict: LeafVerdict,
    },
}

/// One explicit obligation the runtime must enforce for this plan. The
/// compiler asserts nothing about how the runtime will satisfy it; it only
/// refuses to pretend the obligation is statically settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeObligationTemplate {
    pub subject: SemanticLocation,
    pub source: ObligationSource,
    pub statement: String,
}

impl RuntimeObligationTemplate {
    #[must_use]
    pub fn from_sheet_invariant(
        subject: SemanticLocation,
        opcode: &str,
        invariant_id: &str,
        spec_source: &str,
        statement: &str,
    ) -> Self {
        Self {
            subject,
            source: ObligationSource::OpcodeSheetInvariant {
                opcode: opcode.to_owned(),
                invariant_id: invariant_id.to_owned(),
                spec_source: spec_source.to_owned(),
            },
            statement: statement.to_owned(),
        }
    }

    /// Wraps an existing inherited control obligation — no second obligation
    /// model is created; the af-computation object is carried by reference.
    #[must_use]
    pub fn from_inherited_control(
        inherited: &InheritedControlObligation,
        subject: SemanticLocation,
    ) -> Self {
        Self {
            subject,
            source: ObligationSource::ContractDimension {
                dimension: inherited.dimension(),
                rule_id: inherited.rule_id(),
                verdict: inherited.verdict(),
            },
            statement: inherited.reason().to_owned(),
        }
    }

    /// A leaf proof dimension left `Unproven` / `RequiresEvidence`.
    #[must_use]
    pub fn from_leaf_dimension(
        proof: &LeafDimensionProof,
        subject: SemanticLocation,
    ) -> Option<Self> {
        match proof.verdict() {
            LeafVerdict::Proven | LeafVerdict::Violation => None,
            LeafVerdict::Unproven | LeafVerdict::RequiresEvidence => Some(Self {
                subject,
                source: ObligationSource::ContractDimension {
                    dimension: proof.dimension(),
                    rule_id: proof.rule_id(),
                    verdict: proof.verdict(),
                },
                statement: proof.reason().to_owned(),
            }),
        }
    }
}

/// Every static-verdict role a computation can end up with after the
/// resolution stage, keyed by computation id.
pub type VerdictTable = Vec<(ComputationId, StaticVerdict)>;
