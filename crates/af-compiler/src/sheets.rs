//! P2 opcode normative sheets → compiler static closure (SPEC task §6).
//!
//! The single machine authority for opcode identity and invariants is the
//! P2 artifact `spec/tables/opcode-normative-sheets.json`, modeled by
//! `af_spec::opcodes::SheetsFile`. This module never re-models opcode
//! semantics and never embeds a second opcode registry: it consumes the
//! validated sheets projection and cross-checks every compiled computation
//! against it.
//!
//! Sheet invariants split honestly into two classes:
//!
//! - **Statically verifiable** — the typed model or an af-ir/af-ir-check
//!   kind already enforces the invariant's static counterpart. Each such
//!   binding names that enforcement point (`ClosureEvidence`), so the
//!   compiler can record a `PROVEN_SAFE` result that is traceable to a real
//!   check, not a claim.
//! - **Runtime obligations** — the invariant is frozen as *specification*
//!   but only the durable runtime (Journal / Reducer / Worker / Barrier
//!   stages) can uphold it. Each becomes an explicit
//!   [`RuntimeObligationTemplate`]; nothing here pretends it is statically
//!   settled.
//!
//! Every sheet invariant of every used opcode lands in exactly one of the
//! two classes; a test in this crate walks all 13 sheets and asserts the
//! partition is total and the ids resolve against the real artifact.

use crate::diagnostic::{CompilerDiagnostic, SemanticLocation, code};
use crate::verdict::RuntimeObligationTemplate;
use af_ir::{ComputationBody, ComputationId, SemanticIrDocument};
use af_spec::opcodes::{FROZEN_OPCODES, SheetsFile};

/// How a statically bound sheet invariant is actually enforced. Every
/// variant names an enforcement point that exists in frozen code — the
/// `AfIrKind` / `DataflowKind` variants reference `af_ir::error::kind`
/// constants directly, so a renamed kind fails to compile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosureEvidence {
    /// Rejected by the named af-ir Phase 3B validation kind.
    AfIrKind(&'static str),
    /// Rejected by the named af-ir Phase 3C dataflow analysis kind.
    DataflowKind(&'static str),
    /// Structurally inexpressible in the typed Canonical IR model
    /// (`#[serde(deny_unknown_fields)]` on a body with no such field).
    ModelStructure(&'static str),
}

/// One static binding: a sheet invariant whose static counterpart the
/// compiler enforces through the named evidence.
#[derive(Debug, Clone, Copy)]
pub struct StaticBinding {
    pub opcode: &'static str,
    pub invariant_id: &'static str,
    pub evidence: ClosureEvidence,
}

/// The static invariant bindings. Runtime-only invariants are deliberately
/// absent — they become obligations in [`opcode_sheet_closure`].
static STATIC_INVARIANT_BINDINGS: &[StaticBinding] = &[
    StaticBinding {
        opcode: "await",
        invariant_id: "await.inv.no-implicit-timeout",
        evidence: ClosureEvidence::ModelStructure("await_body_has_no_timeout_field"),
    },
    StaticBinding {
        opcode: "sequence",
        invariant_id: "sequence.inv.order-not-resorted",
        evidence: ClosureEvidence::ModelStructure("sequence_children_order_is_semantics"),
    },
    StaticBinding {
        opcode: "select",
        invariant_id: "select.inv.closed-case-set",
        evidence: ClosureEvidence::AfIrKind(af_ir::error::kind::SELECTOR_NOT_INT64),
    },
    StaticBinding {
        opcode: "parallel",
        invariant_id: "parallel.inv.max-inflight-bound",
        evidence: ClosureEvidence::AfIrKind(af_ir::error::kind::INVALID_MAX_INFLIGHT),
    },
    StaticBinding {
        opcode: "iterate",
        invariant_id: "iterate.inv.while-guard-pure",
        evidence: ClosureEvidence::AfIrKind(af_ir::error::kind::WHILE_GUARD_NOT_BOOL),
    },
    StaticBinding {
        opcode: "iterate",
        invariant_id: "iterate.inv.explicit-bound",
        evidence: ClosureEvidence::AfIrKind(af_ir::error::kind::INVALID_MAX_ITERATIONS),
    },
    StaticBinding {
        opcode: "retry",
        invariant_id: "retry.inv.occurrence-budget",
        evidence: ClosureEvidence::ModelStructure("retry_occurrences_are_one_plus_delays"),
    },
    StaticBinding {
        opcode: "handle",
        invariant_id: "handle.inv.closed-disjoint-matcher",
        evidence: ClosureEvidence::AfIrKind(af_ir::error::kind::DUPLICATE_FAILURE_MATCH),
    },
    StaticBinding {
        opcode: "handle",
        invariant_id: "handle.inv.ordered-clauses",
        evidence: ClosureEvidence::AfIrKind(af_ir::error::kind::DUPLICATE_HANDLER_ORDINAL),
    },
    StaticBinding {
        opcode: "scope",
        invariant_id: "scope.inv.attenuation-only",
        evidence: ClosureEvidence::DataflowKind(af_ir::error::kind::RESOURCE_NOT_VISIBLE),
    },
    StaticBinding {
        opcode: "scope",
        invariant_id: "scope.inv.no-detach",
        evidence: ClosureEvidence::ModelStructure("scope_body_has_no_detach_field"),
    },
    StaticBinding {
        opcode: "call_subflow",
        invariant_id: "call_subflow.inv.owned-child-no-detach",
        evidence: ClosureEvidence::ModelStructure("call_subflow_body_has_no_detach_field"),
    },
];

/// All statically bound invariant ids, for the totality test.
#[must_use]
pub fn static_invariant_bindings() -> &'static [StaticBinding] {
    STATIC_INVARIANT_BINDINGS
}

/// One statically verified opcode invariant for one computation occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedOpcodeBinding {
    pub computation: ComputationId,
    pub opcode: &'static str,
    pub invariant_id: &'static str,
    pub evidence: ClosureEvidence,
}

/// The outcome of the opcode sheet closure for one document.
#[derive(Debug, Clone, Default)]
pub struct OpcodeClosureOutcome {
    pub verified: Vec<VerifiedOpcodeBinding>,
    pub obligations: Vec<RuntimeObligationTemplate>,
    pub diagnostics: Vec<CompilerDiagnostic>,
}

/// Cross-checks every computation of `document` against the P2 sheets and
/// partitions each used opcode's invariants into statically verified
/// bindings and explicit runtime obligations.
///
/// `dataflow_ok` must report whether the Phase 3C dataflow stage succeeded
/// for this document: the `scope.inv.attenuation-only` binding is only
/// recorded when that stage actually ran clean.
pub fn opcode_sheet_closure(
    document: &SemanticIrDocument,
    sheets: &SheetsFile,
    dataflow_ok: bool,
) -> OpcodeClosureOutcome {
    let mut outcome = OpcodeClosureOutcome::default();
    let mut used = std::collections::BTreeSet::new();
    for computation in &document.computations {
        let opcode = computation.body.case_name();
        used.insert(opcode);
        let Some(sheet) = sheets.sheets.iter().find(|sheet| sheet.opcode == opcode) else {
            outcome.diagnostics.push(
                CompilerDiagnostic::error(
                    code::OPCODE_SHEET_IDENTITY_MISMATCH,
                    SemanticLocation::computation(computation.id, opcode),
                    format!("opcode {opcode:?} has no normative sheet"),
                )
                .with_note(format!(
                    "the sheet set must be exactly the frozen {} opcodes",
                    FROZEN_OPCODES.len()
                )),
            );
            continue;
        };
        // Identity cross-check: the compiled object and the machine sheet
        // must agree on the frozen coordinates.
        let symbolic = format!("{}@1", opcode.to_ascii_uppercase());
        if sheet.case_no != computation.body.case_no()
            || sheet.symbolic_name != symbolic
            || sheet.ir_variant != format!("ComputationBody/{opcode}")
        {
            outcome.diagnostics.push(CompilerDiagnostic::error(
                code::OPCODE_SHEET_IDENTITY_MISMATCH,
                SemanticLocation::computation(computation.id, opcode),
                format!(
                    "sheet identity drift for {opcode:?}: sheet says case_no={} \
                         symbolic={} variant={}; the compiled ComputationBody says \
                         case_no={} symbolic={} variant=ComputationBody/{opcode}",
                    sheet.case_no,
                    sheet.symbolic_name,
                    computation.body.case_no(),
                    symbolic,
                    symbolic,
                ),
            ));
            continue;
        }
        for invariant in &sheet.invariants {
            let binding = STATIC_INVARIANT_BINDINGS.iter().find(|binding| {
                binding.opcode == opcode && binding.invariant_id == invariant.invariant_id
            });
            match binding {
                Some(binding) => {
                    // The dataflow-backed evidence only counts when the
                    // dataflow stage actually ran clean for this document.
                    if matches!(binding.evidence, ClosureEvidence::DataflowKind(_)) && !dataflow_ok
                    {
                        continue;
                    }
                    outcome.verified.push(VerifiedOpcodeBinding {
                        computation: computation.id,
                        opcode: binding.opcode,
                        invariant_id: binding.invariant_id,
                        evidence: binding.evidence,
                    });
                }
                None => outcome
                    .obligations
                    .push(RuntimeObligationTemplate::from_sheet_invariant(
                        SemanticLocation::computation(computation.id, opcode),
                        opcode,
                        &invariant.invariant_id,
                        &invariant.source,
                        &invariant.statement,
                    )),
            }
        }
    }
    outcome
}

/// The computation bodies whose sheet identity cross-check runs per
/// document — exposed for tests so the negative fixtures stay in sync with
/// the real matcher.
#[must_use]
pub fn body_case(body: &ComputationBody) -> (&'static str, u32) {
    (body.case_name(), body.case_no())
}
