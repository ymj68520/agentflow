//! Compiler diagnostics: severity, semantic location and stable codes.
//!
//! The four severities are the frozen §14.8 vocabulary
//! (`ERROR` / `WARNING` / `ADVISORY` / `RUNTIME_OBLIGATION`). The codes and
//! the [`SemanticLocation`] are compiler-local stable kind strings — they are
//! deliberately **not** new public error ABI numbers: no registry row is
//! allocated, no wire format is claimed, and every diagnosis that maps to an
//! existing frozen vocabulary carries that vocabulary instead (af-ir error
//! kinds in `message`, `AF-*` rule ids in `related_rule`, P2 sheet invariant
//! ids in `related_sheet_invariant`).
//!
//! The SourceMap requirement (v6 §14.8: a failure must locate the original
//! semantic object) is satisfied at the semantic-node level by
//! [`SemanticLocation`]. The authoring-construct leg of the chain stays
//! absent on purpose: the authoring layer does not exist yet and the
//! `plan_lowering` semantic role is frozen as `model_missing` /
//! `not_formalized` (af-portable support.rs orders, af-computation
//! input_source.rs role tables).

use af_ir::ComputationId;

/// Diagnostic severity — the frozen §14.8 four-value vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Advisory,
    RuntimeObligation,
}

impl Severity {
    /// Stable severity token (`error` / `warning` / `advisory` /
    /// `runtime_obligation`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Advisory => "advisory",
            Self::RuntimeObligation => "runtime_obligation",
        }
    }
}

/// Where a diagnosis happened, at the granularity the Canonical Semantic IR
/// actually has: a computation node and its opcode case. `DOCUMENT_ROOT`
/// marks document-level findings (table errors, header errors) for which the
/// IR model has no finer coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticLocation {
    pub computation: Option<ComputationId>,
    pub opcode: Option<&'static str>,
}

impl SemanticLocation {
    pub const DOCUMENT_ROOT: Self = Self {
        computation: None,
        opcode: None,
    };

    #[must_use]
    pub const fn computation(id: ComputationId, opcode: &'static str) -> Self {
        Self {
            computation: Some(id),
            opcode: Some(opcode),
        }
    }
}

/// Stable compiler-local diagnostic codes. These are kind strings, not
/// registry-allocated error numbers; renaming would only break this crate's
/// own tests.
pub mod code {
    pub const SEMANTICS_VERSION_REJECTED: &str = "semantics_version_rejected";
    pub const IR_VALIDATION_FAILED: &str = "ir_validation_failed";
    pub const DATAFLOW_FAILED: &str = "dataflow_analysis_failed";
    pub const LEAF_RESOLUTION_FAILED: &str = "leaf_resolution_failed";
    pub const CONTROL_DERIVATION_FAILED: &str = "control_derivation_failed";
    pub const OPCODE_SHEET_IDENTITY_MISMATCH: &str = "opcode_sheet_identity_mismatch";
    pub const LOCK_GRAPH_FAILED: &str = "lock_graph_construction_failed";
    pub const PLAN_BLOCKED: &str = "plan_blocked";
    pub const RUNTIME_OBLIGATIONS_PRESENT: &str = "runtime_obligations_present";
}

/// One compiler diagnosis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerDiagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub location: SemanticLocation,
    pub message: String,
    /// The existing frozen rule this diagnosis relates to (`AF-SEMANTIC-*`,
    /// `AF-CONTRACT-*`, …) when one applies. No new rule ids are minted.
    pub related_rule: Option<&'static str>,
    /// The P2 opcode sheet invariant id this diagnosis relates to, when the
    /// finding maps onto the machine sheets.
    pub related_sheet_invariant: Option<String>,
    pub notes: Vec<String>,
}

impl CompilerDiagnostic {
    #[must_use]
    pub fn error(code: &'static str, location: SemanticLocation, message: String) -> Self {
        Self {
            code,
            severity: Severity::Error,
            location,
            message,
            related_rule: None,
            related_sheet_invariant: None,
            notes: Vec::new(),
        }
    }

    #[must_use]
    pub fn obligation(code: &'static str, location: SemanticLocation, message: String) -> Self {
        Self {
            code,
            severity: Severity::RuntimeObligation,
            location,
            message,
            related_rule: None,
            related_sheet_invariant: None,
            notes: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_rule(mut self, rule: &'static str) -> Self {
        self.related_rule = Some(rule);
        self
    }

    #[must_use]
    pub fn with_invariant(mut self, invariant: impl Into<String>) -> Self {
        self.related_sheet_invariant = Some(invariant.into());
        self
    }

    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }
}
