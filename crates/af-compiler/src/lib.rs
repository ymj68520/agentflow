//! `af-compiler` — the static compiler / plan closure layer (P3).
//!
//! This crate organizes the already-frozen static stages into one
//! identifiable pipeline and adds the parts that were missing above them:
//!
//! ```text
//! AuthoringIR                          (absent by design: the plan_lowering
//!                                       semantic role stays model_missing /
//!                                       not_formalized; nothing here lowers)
//! → CanonicalIR      af-ir             SemanticIrDocument + check (Phase 3B)
//! → ResolvedIR       af-ir + af-computation
//!                    dataflow (Phase 3C), leaf resolution, control derivation
//! → CheckedIR        af-ir             CheckedIrDocument
//! → ExecutablePlan   af-compiler       PlanCore (this crate, PARTIAL)
//! ```
//!
//! Responsibilities — exactly:
//!
//! 1. [`plan::compile_static`]: one executed static validation path over
//!    explicit frozen inputs (`CanonicalIR + ResolutionSnapshot + semantics
//!    version`), per v6 §14.5 / §24.2. No mutable registry pointer is read
//!    anywhere.
//! 2. [`sheets`]: the P2 opcode normative sheets (`spec/tables/
//!    opcode-normative-sheets.json` via `af-spec`, the single machine
//!    authority) cross-checked against every compiled computation, with
//!    sheet invariant ids bound to compiler diagnostics.
//! 3. [`verdict`]: the frozen three-state analysis vocabulary
//!    (`PROVEN_SAFE` / `PROVEN_INVALID` / `RUNTIME_OBLIGATION`, v6 §14.6)
//!    mapped from the existing four-state proof verdicts, plus
//!    [`RuntimeObligationTemplate`] entries for everything a runtime must
//!    enforce. Compiler success is never runtime authorization.
//! 4. [`lockgraph`]: the content-addressed static LockGraph over the
//!    subflow dependency closure (v6 §24.2: fresh resolution and locked
//!    rebuild are separate; locked rebuild allows no silent substitution;
//!    the v1 dependency graph is acyclic).
//! 5. [`plan`]: the PlanCore builder over frozen types — semantic closure
//!    digests, the LockGraph digest, the semantics version and exported
//!    contract pins — with an explicit publish gate that stays closed while
//!    machine definitions are missing.
//!
//! Deliberately absent: journal, reducer, runtime commands, workers,
//! regions, leases, credentials, endpoints, any opcode state machine, any
//! authoring lowering, any 14th opcode, any new HashV1 domain. The
//! `plan-core` and `lock-graph` digest domains were already registered in
//! the frozen 14-domain registry; this crate is the first production
//! consumer of both, and nothing else.

pub mod diagnostic;
pub mod lockgraph;
pub mod plan;
pub mod sheets;
pub mod verdict;

pub use diagnostic::{CompilerDiagnostic, SemanticLocation, Severity, code};
pub use lockgraph::{LockGraph, LockGraphEdge, LockGraphFailure};
pub use plan::{
    ClosureEvidence, CompileReport, CompilerInput, PlanBlocked, PlanBuild, PlanClosureCondition,
    PlanCore, PlanCoreMismatch, PublishBlocker, compile_static,
};
pub use sheets::{OpcodeClosureOutcome, VerifiedOpcodeBinding, opcode_sheet_closure};
pub use verdict::{ObligationSource, RuntimeObligationTemplate, StaticVerdict};

/// The identifiable pipeline stages, in execution order (SPEC task §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// The semantics version must parse as an exact pinned SpecificationId;
    /// `latest` and unpinned strings fail closed.
    SemanticsIdentity,
    /// Authoritative `SemanticIrDocument::check` (af-ir Phase 3B).
    CanonicalValidation,
    /// Scoped typed dataflow (af-ir Phase 3C).
    ScopedDataflow,
    /// Leaf resolution + control derivation (af-computation).
    Resolution,
    /// P2 opcode normative sheet cross-check.
    OpcodeSheets,
    /// LockGraph construction + PlanCore identity.
    PlanIdentity,
}

impl Stage {
    /// Stage name used in diagnostics and the coverage matrix.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SemanticsIdentity => "semantics_identity",
            Self::CanonicalValidation => "canonical_validation",
            Self::ScopedDataflow => "scoped_dataflow",
            Self::Resolution => "resolution",
            Self::OpcodeSheets => "opcode_sheets",
            Self::PlanIdentity => "plan_identity",
        }
    }
}
