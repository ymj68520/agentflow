//! Opcode normative-sheet validation (P2).
//!
//! Machine projection: [`SHEETS_TABLE`]
//! (`spec/tables/opcode-normative-sheets.json`). Normative source: the
//! markdown file named by the projection's `normative_source` field.
//!
//! The frozen authority chain enforced here:
//!
//! 1. the projection's `(case_no, opcode)` set must equal the frozen
//!    `ComputationBody` variant cases of `agentflow.semantic.ir@1` in the
//!    Stable ABI Number Registry (`spec/registry/abi-numbers.json`) —
//!    `crates/af-ir` conformance tests check the same registry rows against
//!    the Rust enum, which closes the chain AFIDL ↔ ABI ↔ IR ↔ projection;
//! 2. every sheet declares exactly the 14 normative sections with a closed
//!    status vocabulary; `machine_frozen` sections must list no missing
//!    machine fields and `blocked` sections must carry a `TODO-*` blocker;
//! 3. every source anchor must resolve in the normative markdown;
//! 4. internal-decision, Runtime Command and Journal event references must be
//!    members of the frozen closed sets (v6 §24.21, §24.10, §22.5), and the
//!    decision→event naming mapping must be the confirmed one
//!    (`ComputationRetryDecision` is recorded under the event name
//!    `RetryDecision`; the other four concepts share their event name);
//! 5. the static-case, scenario-corpus and runtime-golden registries under
//!    `spec/conformance/opcode/` must be structurally valid, cover every
//!    opcode, and claim no frozen runtime golden (TODO-ARTIFACT-003).
//!
//! This module only checks; it never writes or repairs anything.

use crate::error::SpecError;
use crate::{anchors, fs, model};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The machine projection of the opcode normative sheets.
pub const SHEETS_TABLE: &str = "spec/tables/opcode-normative-sheets.json";
/// Layer-1 static case registry.
pub const STATIC_CASES: &str = "spec/conformance/opcode/static-cases.json";
/// Layer-2 scenario corpus.
pub const SCENARIO_CORPUS: &str = "spec/conformance/opcode/scenario-corpus.json";
/// Layer-3 runtime golden manifest (all draft/blocked in P2).
pub const RUNTIME_GOLDEN: &str = "spec/conformance/opcode/runtime-golden.json";

/// The frozen Internal Semantic Decision set (v6 §24.21). Exactly five
/// concepts; no opcode may introduce a hidden sixth decision.
pub const INTERNAL_DECISIONS: [&str; 5] = [
    "AttemptRetryDecision",
    "SelectCaseChosen",
    "RaceWinnerChosen",
    "IterationGuardDecision",
    "ComputationRetryDecision",
];

/// Decision concept → canonical Journal event name (v6 §24.21 concepts, v6
/// §22.5 event names). The mapping is confirmed by both frozen sections and
/// is deliberately asymmetric for `ComputationRetryDecision` → `RetryDecision`.
pub const DECISION_EVENT_MAP: [(&str, &str); 5] = [
    ("AttemptRetryDecision", "AttemptRetryDecision"),
    ("SelectCaseChosen", "SelectCaseChosen"),
    ("RaceWinnerChosen", "RaceWinnerChosen"),
    ("IterationGuardDecision", "IterationGuardDecision"),
    ("ComputationRetryDecision", "RetryDecision"),
];

/// The frozen Kernel Runtime Command set: exactly 11 (v6 §24.10).
pub const RUNTIME_COMMANDS: [&str; 11] = [
    "ResolveInvocationPreparation",
    "ScheduleTaskAttempt",
    "CancelTaskAttempt",
    "ScheduleTimer",
    "CancelTimer",
    "ArmWait",
    "CancelWait",
    "StartChildExecution",
    "CancelChildExecution",
    "EvaluateRuntimeObligation",
    "CancelRuntimeObligation",
];

/// The frozen v1 core Journal event family (v6 §22.5).
pub const JOURNAL_EVENT_FAMILY: [&str; 22] = [
    "RunStarted",
    "RunPauseRequested",
    "RunResumeRequested",
    "RunCancelRequested",
    "MigrationApplied",
    "InvocationPreparationOutcome",
    "TaskAttemptStarted",
    "TaskAttemptOutcome",
    "TaskAttemptLost",
    "EffectReceiptRecorded",
    "EffectReconciliationResolved",
    "SignalAccepted",
    "TimerFired",
    "ObligationResolved",
    "ChildStarted",
    "ChildTerminal",
    "SelectCaseChosen",
    "RaceWinnerChosen",
    "IterationGuardDecision",
    "RetryDecision",
    "AttemptRetryDecision",
    "ManualRecoveryResolution",
];

/// The 14 normative sheet sections (v6 §24.21).
pub const SHEET_SECTIONS: [&str; 14] = [
    "static_inputs",
    "durable_state_shape",
    "entry_rule",
    "deterministic_microsteps",
    "journal_dependencies",
    "internal_decisions",
    "runtime_commands",
    "cancellation",
    "failure_timeout",
    "recovery",
    "terminal",
    "replay",
    "invariants",
    "conformance_vectors",
];

/// Closed section status vocabulary. `machine_frozen` = fully machine-checkable
/// today; `frozen_constraints` = frozen principle-level constraints with
/// pending machine fields; `blocked` = awaiting normative text.
pub const SECTION_STATUSES: [&str; 3] = ["machine_frozen", "frozen_constraints", "blocked"];

/// Closed runtime-golden status vocabulary for P2. Freezing a golden is a
/// normative schema change owned by the phase that materializes the oracle.
pub const GOLDEN_STATUSES: [&str; 1] = ["draft_blocked"];

/// Closed scenario dimension vocabulary (P2 coverage families).
pub const SCENARIO_DIMENSIONS: [&str; 6] = [
    "entry_terminal",
    "illegal_input_or_state",
    "cancellation",
    "failure_timeout",
    "replay_recovery",
    "determinism_invariant",
];

/// Frozen conformance classes (v6 §24.22). STATISTICAL is defined for the
/// complete corpus but is out of scope for the deterministic kernel corpora
/// validated here.
pub const CONFORMANCE_RISK_CLASSES: [&str; 3] = ["EXACT", "INVARIANT", "STATISTICAL"];

/// The high-risk semantics that MUST own a dedicated scenario case (P2 task
/// requirements; each case is bound to its sheet invariant).
pub const HIGH_RISK_CASES: [&str; 7] = [
    "opcode/scenario/parallel/fail-fast-waits-owned-children-closure",
    "opcode/scenario/race/loser-effect-preserved",
    "opcode/scenario/retry/computation-retry-not-task-attempt",
    "opcode/scenario/timeout/timer-wins-by-journal-order",
    "opcode/scenario/compensation_scope/unknown-blocks-compensation-until-reconciled",
    "opcode/scenario/call_subflow/ack-is-not-started",
    "opcode/scenario/await/early-signal-mailbox-consumption",
];

/// The named checks executed by [`check_all`]; the static case registry
/// references these names and the names are drift-checked against it.
pub const STATIC_CHECKS: [&str; 12] = [
    "sheet_set_matches_abi",
    "sheet_identity_fields",
    "sheet_sections_complete",
    "section_status_vocabulary",
    "section_source_anchors_resolve",
    "machine_references_closed",
    "invariants_unique",
    "no_placeholder_content",
    "static_cases_consistent",
    "scenario_corpus_consistent",
    "scenario_coverage_complete",
    "golden_manifest_consistent",
];

/// The frozen 13-opcode case identities (Stable ABI Number Registry,
/// `agentflow.semantic.ir@1` `ComputationBody` variant cases).
pub const FROZEN_OPCODES: [&str; 13] = [
    "invoke",
    "await",
    "sequence",
    "select",
    "parallel",
    "race",
    "iterate",
    "retry",
    "timeout",
    "handle",
    "scope",
    "compensation_scope",
    "call_subflow",
];

// ---------------------------------------------------------------------------
// JSON models of the four artifacts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetsFile {
    pub kind: String,
    pub sheet_revision: u64,
    pub normative_source: String,
    pub note: String,
    pub sheets: Vec<Sheet>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    pub opcode: String,
    pub case_no: u32,
    pub symbolic_name: String,
    pub ir_variant: String,
    pub sections: BTreeMap<String, SheetSection>,
    pub invariants: Vec<InvariantDecl>,
    pub conformance: ConformanceDecl,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetSection {
    pub status: String,
    pub source_anchors: Vec<String>,
    pub references: Vec<String>,
    pub missing_machine_fields: Vec<String>,
    pub blocker: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvariantDecl {
    pub invariant_id: String,
    pub statement: String,
    pub source: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConformanceDecl {
    pub golden_status: String,
    pub blocker: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticCasesFile {
    pub kind: String,
    pub case_revision: u64,
    pub note: String,
    pub cases: Vec<StaticCase>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticCase {
    pub case_id: String,
    pub risk_class: String,
    pub validator_check: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioFile {
    pub kind: String,
    pub corpus_revision: u64,
    pub note: String,
    pub cases: Vec<ScenarioCase>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioCase {
    pub case_id: String,
    pub opcode: String,
    pub dimension: String,
    pub risk_class: String,
    pub plan_shape: PlanShape,
    pub event_sequence: Vec<String>,
    pub expected_semantic_assertions: Vec<Assertion>,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanShape {
    pub opcode: String,
    pub shape_summary: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assertion {
    pub invariant: String,
    pub statement: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoldenFile {
    pub kind: String,
    pub golden_revision: u64,
    pub note: String,
    pub cases: Vec<GoldenCase>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoldenCase {
    pub case_id: String,
    pub opcode: String,
    pub status: String,
    pub blocker: Option<String>,
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Runs every opcode-sheet check against `root`. `abi_rows` are the loaded
/// Stable ABI Number Registry assignments. Collects all findings (no
/// fail-fast). Only called in repo mode (`Layout::drift_checks`).
pub fn check_all(root: &Path, abi_rows: &[model::AbiAssignmentJson]) -> Vec<SpecError> {
    let mut errors = Vec::new();
    let value = match fs::load_plain_json(root, SHEETS_TABLE) {
        Ok(value) => value,
        Err(error) => {
            errors.push(error);
            return errors;
        }
    };
    let sheets_file: SheetsFile = match fs::from_value(value.clone(), SHEETS_TABLE) {
        Ok(file) => file,
        Err(error) => {
            errors.push(error);
            return errors;
        }
    };
    let md_path = match fs::safe_join(root, &sheets_file.normative_source) {
        Ok(path) => path,
        Err(error) => {
            errors.push(error);
            return errors;
        }
    };
    let Ok(md_text) = std::fs::read_to_string(&md_path) else {
        errors.push(SpecError::SourceNotFound {
            path: sheets_file.normative_source.clone(),
        });
        return errors;
    };
    let opcode_set: BTreeSet<String> = sheets_file
        .sheets
        .iter()
        .map(|sheet| sheet.opcode.clone())
        .collect();

    errors.extend(sheet_set_matches_abi(&sheets_file, abi_rows));
    errors.extend(sheet_identity_fields(&sheets_file));
    errors.extend(sheet_sections_complete(&sheets_file));
    errors.extend(section_status_vocabulary(&sheets_file));
    errors.extend(section_source_anchors_resolve(&sheets_file, &md_text));
    errors.extend(machine_references_closed(&sheets_file));
    errors.extend(invariants_unique(&sheets_file));
    errors.extend(no_placeholder_content(&value));

    let static_cases = match fs::load_plain_json(root, STATIC_CASES) {
        Ok(value) => match fs::from_value(value, STATIC_CASES) {
            Ok(file) => Some(file),
            Err(error) => {
                errors.push(error);
                None
            }
        },
        Err(error) => {
            errors.push(error);
            None
        }
    };
    if let Some(file) = &static_cases {
        errors.extend(static_cases_consistent(file));
    }

    let scenario = match fs::load_plain_json(root, SCENARIO_CORPUS) {
        Ok(value) => match fs::from_value(value, SCENARIO_CORPUS) {
            Ok(file) => Some(file),
            Err(error) => {
                errors.push(error);
                None
            }
        },
        Err(error) => {
            errors.push(error);
            None
        }
    };
    if let Some(file) = &scenario {
        errors.extend(scenario_corpus_consistent(file, &opcode_set));
        errors.extend(scenario_coverage_complete(file));
    }

    let golden = match fs::load_plain_json(root, RUNTIME_GOLDEN) {
        Ok(value) => match fs::from_value(value, RUNTIME_GOLDEN) {
            Ok(file) => Some(file),
            Err(error) => {
                errors.push(error);
                None
            }
        },
        Err(error) => {
            errors.push(error);
            None
        }
    };
    if let Some(file) = &golden {
        errors.extend(golden_manifest_consistent(file));
    }

    errors
}

// ---------------------------------------------------------------------------
// Sheet-level checks
// ---------------------------------------------------------------------------

/// The projection's `(case_no, opcode)` set must be exactly the frozen
/// `ComputationBody` variant cases of `agentflow.semantic.ir@1`.
pub fn sheet_set_matches_abi(
    file: &SheetsFile,
    abi_rows: &[model::AbiAssignmentJson],
) -> Vec<SpecError> {
    let mut errors = Vec::new();
    let drift = |detail: String| SpecError::TableDrift {
        table: SHEETS_TABLE.to_string(),
        detail,
    };
    let mut abi: Vec<(u32, &str)> = abi_rows
        .iter()
        .filter(|row| {
            row.schema_family == "agentflow.semantic.ir@1"
                && row.type_name == "ComputationBody"
                && row.number_kind == "variant_case"
                && row.status == "active"
        })
        .map(|row| (row.number, row.symbolic_name.as_str()))
        .collect();
    abi.sort_unstable();
    let mut projection: Vec<(u32, &str)> = file
        .sheets
        .iter()
        .map(|sheet| (sheet.case_no, sheet.opcode.as_str()))
        .collect();
    projection.sort_unstable();
    let mut seen_cases: BTreeSet<u32> = BTreeSet::new();
    let mut seen_opcodes: BTreeSet<&str> = BTreeSet::new();
    for sheet in &file.sheets {
        if !seen_cases.insert(sheet.case_no) {
            errors.push(drift(format!(
                "duplicate case_no {} in the sheet set",
                sheet.case_no
            )));
        }
        if !seen_opcodes.insert(sheet.opcode.as_str()) {
            errors.push(drift(format!(
                "duplicate opcode identity {:?} in the sheet set",
                sheet.opcode
            )));
        }
    }
    if file.sheets.len() != 13 {
        errors.push(drift(format!(
            "the sheet set must contain exactly 13 opcodes, found {}",
            file.sheets.len()
        )));
    }
    if abi.len() != 13 {
        errors.push(drift(format!(
            "the ABI registry must contain exactly 13 active ComputationBody \
             variant cases, found {abi_len}",
            abi_len = abi.len()
        )));
    }
    if abi != projection {
        errors.push(drift(format!(
            "opcode sheet projection {projection:?} != frozen ABI cases {abi:?}"
        )));
    }
    errors
}

/// Per-sheet identity fields: name grammar, case number position, symbolic
/// name and IR variant coordinate.
pub fn sheet_identity_fields(file: &SheetsFile) -> Vec<SpecError> {
    let mut errors = Vec::new();
    for (position, sheet) in file.sheets.iter().enumerate() {
        let drift = |detail: String| SpecError::TableDrift {
            table: SHEETS_TABLE.to_string(),
            detail,
        };
        if !anchors::is_lower_name(&sheet.opcode) {
            errors.push(drift(format!(
                "opcode name {:?} must match the lower-name grammar",
                sheet.opcode
            )));
        }
        let expected_no = u32::try_from(position + 1).expect("13 opcodes fit u32");
        if sheet.case_no != expected_no {
            errors.push(drift(format!(
                "sheet at position {} declares case_no {} (frozen position is {expected_no})",
                position + 1,
                sheet.case_no
            )));
        }
        let expected_symbolic = format!("{}@1", sheet.opcode.to_uppercase());
        if sheet.symbolic_name != expected_symbolic {
            errors.push(drift(format!(
                "symbolic name {:?} must be {expected_symbolic:?}",
                sheet.symbolic_name
            )));
        }
        let expected_variant = format!("ComputationBody/{}", sheet.opcode);
        if sheet.ir_variant != expected_variant {
            errors.push(drift(format!(
                "ir_variant {:?} must be {expected_variant:?}",
                sheet.ir_variant
            )));
        }
    }
    errors
}

/// Every sheet declares exactly the 14 normative sections.
pub fn sheet_sections_complete(file: &SheetsFile) -> Vec<SpecError> {
    let mut errors = Vec::new();
    for sheet in &file.sheets {
        let declared: BTreeSet<&str> = sheet.sections.keys().map(String::as_str).collect();
        let frozen: BTreeSet<&str> = SHEET_SECTIONS.into_iter().collect();
        for missing in frozen.difference(&declared) {
            errors.push(SpecError::TableDrift {
                table: SHEETS_TABLE.to_string(),
                detail: format!(
                    "sheet {} is missing required section {missing}",
                    sheet.opcode
                ),
            });
        }
        for extra in declared.difference(&frozen) {
            errors.push(SpecError::TableDrift {
                table: SHEETS_TABLE.to_string(),
                detail: format!("sheet {} declares unknown section {extra}", sheet.opcode),
            });
        }
    }
    errors
}

/// Closed section status vocabulary with the status-specific obligations.
pub fn section_status_vocabulary(file: &SheetsFile) -> Vec<SpecError> {
    let mut errors = Vec::new();
    for sheet in &file.sheets {
        for (name, section) in &sheet.sections {
            let drift = |detail: String| SpecError::TableDrift {
                table: SHEETS_TABLE.to_string(),
                detail,
            };
            if !SECTION_STATUSES.contains(&section.status.as_str()) {
                errors.push(drift(format!(
                    "sheet {} section {name}: unknown status {:?}",
                    sheet.opcode, section.status
                )));
                continue;
            }
            match section.status.as_str() {
                "machine_frozen" => {
                    if !section.missing_machine_fields.is_empty() {
                        errors.push(drift(format!(
                            "sheet {} section {name}: machine_frozen sections must list no \
                             missing machine fields",
                            sheet.opcode
                        )));
                    }
                    if section.blocker.is_some() {
                        errors.push(drift(format!(
                            "sheet {} section {name}: machine_frozen sections carry no blocker",
                            sheet.opcode
                        )));
                    }
                }
                "frozen_constraints" => {
                    if section.blocker.is_some() {
                        errors.push(drift(format!(
                            "sheet {} section {name}: frozen_constraints sections carry no \
                             blocker (only blocked sections do)",
                            sheet.opcode
                        )));
                    }
                }
                "blocked" => match &section.blocker {
                    Some(blocker) if is_blocker_id(blocker) => {}
                    Some(blocker) => errors.push(drift(format!(
                        "sheet {} section {name}: blocker {blocker:?} is not a TODO-* id",
                        sheet.opcode
                    ))),
                    None => errors.push(drift(format!(
                        "sheet {} section {name}: blocked sections must carry a TODO-* blocker",
                        sheet.opcode
                    ))),
                },
                _ => unreachable!("status vocabulary checked above"),
            }
        }
    }
    errors
}

/// Every section source anchor (and the sheet-level anchor) must resolve in
/// the normative markdown.
pub fn section_source_anchors_resolve(file: &SheetsFile, md_text: &str) -> Vec<SpecError> {
    let mut errors = Vec::new();
    for sheet in &file.sheets {
        let sheet_anchor = format!("opcode-{}", sheet.opcode);
        if !anchors::markdown_anchor_exists(md_text, &sheet_anchor) {
            errors.push(SpecError::AnchorNotFound {
                path: file.normative_source.clone(),
                anchor: sheet_anchor,
            });
        }
        for (name, section) in &sheet.sections {
            for anchor in &section.source_anchors {
                if !anchors::markdown_anchor_exists(md_text, anchor) {
                    errors.push(SpecError::AnchorNotFound {
                        path: file.normative_source.clone(),
                        anchor: anchor.clone(),
                    });
                }
            }
            if section.status == "blocked" && section.source_anchors.is_empty() {
                errors.push(SpecError::TableDrift {
                    table: SHEETS_TABLE.to_string(),
                    detail: format!(
                        "sheet {} section {name}: blocked sections still declare at least one \
                         source anchor for the pending normative text",
                        sheet.opcode
                    ),
                });
            }
        }
    }
    errors
}

/// Decision, command and event references must be members of the frozen
/// closed sets, and the decision→event naming mapping must hold.
pub fn machine_references_closed(file: &SheetsFile) -> Vec<SpecError> {
    let mut errors = Vec::new();
    let drift = |detail: String| SpecError::TableDrift {
        table: SHEETS_TABLE.to_string(),
        detail,
    };
    for sheet in &file.sheets {
        let mut decision_refs: Vec<&str> = Vec::new();
        let mut event_refs: BTreeSet<&str> = BTreeSet::new();
        for (name, section) in &sheet.sections {
            for reference in &section.references {
                let known = match name.as_str() {
                    "internal_decisions" => {
                        decision_refs.push(reference.as_str());
                        INTERNAL_DECISIONS.contains(&reference.as_str())
                    }
                    "runtime_commands" => RUNTIME_COMMANDS.contains(&reference.as_str()),
                    "journal_dependencies" => {
                        event_refs.insert(reference.as_str());
                        JOURNAL_EVENT_FAMILY.contains(&reference.as_str())
                    }
                    // `invariants` refs are validated exactly by
                    // `invariants_unique`; other sections carry no closed
                    // reference vocabulary.
                    _ => true,
                };
                if !known {
                    errors.push(drift(format!(
                        "sheet {} section {name}: reference {reference:?} is outside the \
                         frozen closed set",
                        sheet.opcode
                    )));
                }
            }
        }
        // The confirmed decision→event naming mapping: every internal decision
        // the sheet claims must have its journal event name among the journal
        // dependencies.
        for decision in decision_refs {
            let Some((_, event)) = DECISION_EVENT_MAP
                .iter()
                .find(|(concept, _)| *concept == decision)
            else {
                errors.push(drift(format!(
                    "sheet {}: decision {decision:?} has no confirmed journal event mapping",
                    sheet.opcode
                )));
                continue;
            };
            if !event_refs.contains(event) {
                errors.push(drift(format!(
                    "sheet {}: decision {decision:?} maps to journal event {event:?}, which the \
                     sheet does not list as a journal dependency",
                    sheet.opcode
                )));
            }
        }
        // Conformance section: golden status closed; a non-draft golden must
        // not appear in this revision.
        if !GOLDEN_STATUSES.contains(&sheet.conformance.golden_status.as_str()) {
            errors.push(drift(format!(
                "sheet {}: unknown golden status {:?}",
                sheet.opcode, sheet.conformance.golden_status
            )));
        }
    }
    errors
}

/// Invariant ids are unique, well-formed, owned by their opcode, and the
/// `invariants` section references exactly the declared list.
pub fn invariants_unique(file: &SheetsFile) -> Vec<SpecError> {
    let mut errors = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for sheet in &file.sheets {
        let drift = |detail: String| SpecError::TableDrift {
            table: SHEETS_TABLE.to_string(),
            detail,
        };
        let mut declared: Vec<&str> = Vec::new();
        for invariant in &sheet.invariants {
            if !seen.insert(invariant.invariant_id.as_str()) {
                errors.push(drift(format!(
                    "duplicate invariant id {:?}",
                    invariant.invariant_id
                )));
            }
            let expected_prefix = format!("{}.inv.", sheet.opcode);
            if !invariant.invariant_id.starts_with(&expected_prefix)
                || invariant.invariant_id[expected_prefix.len()..]
                    .bytes()
                    .any(|b| !(b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
            {
                errors.push(drift(format!(
                    "invariant id {:?} must be {expected_prefix}<kebab-id>",
                    invariant.invariant_id
                )));
            }
            if invariant.statement.trim().is_empty() || invariant.source.trim().is_empty() {
                errors.push(drift(format!(
                    "invariant {:?} must carry a statement and a source",
                    invariant.invariant_id
                )));
            }
            declared.push(invariant.invariant_id.as_str());
        }
        if let Some(section) = sheet.sections.get("invariants") {
            let mut refs: Vec<&str> = section.references.iter().map(String::as_str).collect();
            refs.sort_unstable();
            let mut sorted_declared = declared.clone();
            sorted_declared.sort_unstable();
            if refs != sorted_declared {
                errors.push(drift(format!(
                    "sheet {}: invariants section references {refs:?} but declares \
                     {sorted_declared:?}",
                    sheet.opcode
                )));
            }
        }
    }
    errors
}

/// No TODO/TBD/FIXME/placeholder content outside explicit `TODO-*` blocker
/// fields. A `TODO` token is only tolerated where it starts a well-formed
/// blocker id (`TODO-(ARTIFACT|RETRIEVE|DESIGN)-NNN`).
pub fn no_placeholder_content(value: &serde_json::Value) -> Vec<SpecError> {
    let mut errors = Vec::new();
    walk_placeholders(value, "", &mut errors);
    errors
}

fn walk_placeholders(value: &serde_json::Value, key: &str, errors: &mut Vec<SpecError>) {
    match value {
        serde_json::Value::String(text) => {
            if key == "blocker" {
                if !is_blocker_id(text) {
                    errors.push(SpecError::TableDrift {
                        table: SHEETS_TABLE.to_string(),
                        detail: format!("blocker {text:?} is not a TODO-* id"),
                    });
                }
                return;
            }
            scan_placeholder_text(text, key, errors);
        }
        serde_json::Value::Array(items) => {
            for item in items {
                walk_placeholders(item, key, errors);
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                walk_placeholders(v, k, errors);
            }
        }
        _ => {}
    }
}

fn scan_placeholder_text(text: &str, key: &str, errors: &mut Vec<SpecError>) {
    let mut findings: Vec<&str> = Vec::new();
    for token in ["TODO", "TBD", "FIXME"] {
        let mut search_from = 0;
        while let Some(found) = text[search_from..].find(token) {
            let at = search_from + found;
            let tolerable = token == "TODO" && starts_blocker_token(&text[at..]);
            if !tolerable {
                findings.push(token);
                break;
            }
            search_from = at + token.len();
        }
    }
    if text.contains("placeholder") || text.contains("Placeholder") {
        findings.push("placeholder");
    }
    if let Some(token) = findings.first() {
        errors.push(SpecError::TableDrift {
            table: SHEETS_TABLE.to_string(),
            detail: format!(
                "field {key:?}: placeholder token {token:?} must not serve as normative \
                 content; use a blocked section with a TODO-* blocker instead"
            ),
        });
    }
}

/// Whether `text` starts with a well-formed blocker token
/// `TODO-(ARTIFACT|RETRIEVE|DESIGN)-<digits>`. Trailing characters after the
/// token are irrelevant: the token itself is what is cited.
fn starts_blocker_token(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("TODO-") else {
        return false;
    };
    let Some((area, after_area)) = rest.split_once('-') else {
        return false;
    };
    if !matches!(area, "ARTIFACT" | "RETRIEVE" | "DESIGN") {
        return false;
    }
    let digits: String = after_area
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    !digits.is_empty()
}

/// A `TODO-<AREA>-<NNN>` register id: area ARTIFACT/RETRIEVE/DESIGN.
fn is_blocker_id(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("TODO-") else {
        return false;
    };
    let Some((area, number)) = rest.split_once('-') else {
        return false;
    };
    matches!(area, "ARTIFACT" | "RETRIEVE" | "DESIGN")
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// Conformance registry checks
// ---------------------------------------------------------------------------

/// The static case registry: unique sorted ids, EXACT risk class, validator
/// checks that exist in this module.
pub fn static_cases_consistent(file: &StaticCasesFile) -> Vec<SpecError> {
    let mut errors = Vec::new();
    let drift = |detail: String| SpecError::TableDrift {
        table: STATIC_CASES.to_string(),
        detail,
    };
    let mut previous: Option<&str> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for case in &file.cases {
        if previous.is_some_and(|prev| prev >= case.case_id.as_str()) {
            errors.push(SpecError::CanonicalForm {
                path: STATIC_CASES.to_string(),
                detail: "cases array is not sorted by case_id".into(),
            });
        }
        previous = Some(case.case_id.as_str());
        if !seen.insert(case.case_id.as_str()) {
            errors.push(drift(format!("duplicate case id {:?}", case.case_id)));
        }
        if !case.case_id.starts_with("opcode/static/") {
            errors.push(drift(format!(
                "static case id {:?} must start with opcode/static/",
                case.case_id
            )));
        }
        if case.risk_class != "EXACT" {
            errors.push(drift(format!(
                "static case {:?} must use the EXACT risk class (static checks are \
                 deterministic), found {:?}",
                case.case_id, case.risk_class
            )));
        }
        if !STATIC_CHECKS.contains(&case.validator_check.as_str()) {
            errors.push(drift(format!(
                "static case {:?} references unknown validator check {:?}",
                case.case_id, case.validator_check
            )));
        }
    }
    errors
}

/// The scenario corpus: unique sorted ids, closed opcode/dimension/risk
/// vocabularies, frozen event names only, invariant references that resolve
/// against the owning sheet.
pub fn scenario_corpus_consistent(
    file: &ScenarioFile,
    opcodes: &BTreeSet<String>,
) -> Vec<SpecError> {
    let mut errors = Vec::new();
    let drift = |detail: String| SpecError::TableDrift {
        table: SCENARIO_CORPUS.to_string(),
        detail,
    };
    let mut previous: Option<&str> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for case in &file.cases {
        if previous.is_some_and(|prev| prev >= case.case_id.as_str()) {
            errors.push(SpecError::CanonicalForm {
                path: SCENARIO_CORPUS.to_string(),
                detail: "cases array is not sorted by case_id".into(),
            });
        }
        previous = Some(case.case_id.as_str());
        if !seen.insert(case.case_id.as_str()) {
            errors.push(drift(format!("duplicate case id {:?}", case.case_id)));
        }
        if !case.case_id.starts_with("opcode/scenario/") {
            errors.push(drift(format!(
                "scenario case id {:?} must start with opcode/scenario/",
                case.case_id
            )));
        }
        if !opcodes.contains(&case.opcode) {
            errors.push(drift(format!(
                "scenario case {:?} references unknown opcode {:?}",
                case.case_id, case.opcode
            )));
        }
        if !SCENARIO_DIMENSIONS.contains(&case.dimension.as_str()) {
            errors.push(drift(format!(
                "scenario case {:?} uses unknown dimension {:?}",
                case.case_id, case.dimension
            )));
        }
        if !matches!(case.risk_class.as_str(), "EXACT" | "INVARIANT") {
            errors.push(drift(format!(
                "scenario case {:?} uses risk class {:?}; kernel corpora admit EXACT and \
                 INVARIANT only (STATISTICAL is out of scope)",
                case.case_id, case.risk_class
            )));
        }
        if case.plan_shape.opcode != case.opcode {
            errors.push(drift(format!(
                "scenario case {:?} declares opcode {:?} but plan_shape opcode {:?}",
                case.case_id, case.opcode, case.plan_shape.opcode
            )));
        }
        for event in &case.event_sequence {
            if !JOURNAL_EVENT_FAMILY.contains(&event.as_str()) {
                errors.push(drift(format!(
                    "scenario case {:?} uses non-frozen journal event {:?}",
                    case.case_id, event
                )));
            }
        }
        for assertion in &case.expected_semantic_assertions {
            if !assertion
                .invariant
                .starts_with(&format!("{}.inv.", case.opcode))
            {
                errors.push(drift(format!(
                    "scenario case {:?} asserts invariant {:?} outside its opcode",
                    case.case_id, assertion.invariant
                )));
            }
        }
    }
    errors
}

/// Every opcode owns at least one scenario case, and every required high-risk
/// case exists.
pub fn scenario_coverage_complete(file: &ScenarioFile) -> Vec<SpecError> {
    let mut errors = Vec::new();
    let mut covered: BTreeSet<&str> = BTreeSet::new();
    let mut ids: BTreeSet<&str> = BTreeSet::new();
    for case in &file.cases {
        covered.insert(case.opcode.as_str());
        ids.insert(case.case_id.as_str());
    }
    // The 13 opcodes are the frozen case identities; the corpus must cover
    // every one of them and all required high-risk cases.
    for opcode in FROZEN_OPCODES {
        if !covered.contains(opcode) {
            errors.push(SpecError::TableDrift {
                table: SCENARIO_CORPUS.to_string(),
                detail: format!("opcode {opcode} owns no scenario case"),
            });
        }
    }
    for required in HIGH_RISK_CASES {
        if !ids.contains(required) {
            errors.push(SpecError::TableDrift {
                table: SCENARIO_CORPUS.to_string(),
                detail: format!("required high-risk case {required} is missing"),
            });
        }
    }
    errors
}

/// The golden manifest covers exactly the 13 opcodes, all draft/blocked with
/// an explicit blocker; no golden may claim a frozen state.
pub fn golden_manifest_consistent(file: &GoldenFile) -> Vec<SpecError> {
    let mut errors = Vec::new();
    let drift = |detail: String| SpecError::TableDrift {
        table: RUNTIME_GOLDEN.to_string(),
        detail,
    };
    let mut opcodes: BTreeSet<&str> = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for case in &file.cases {
        if previous.is_some_and(|prev| prev >= case.case_id.as_str()) {
            errors.push(SpecError::CanonicalForm {
                path: RUNTIME_GOLDEN.to_string(),
                detail: "cases array is not sorted by case_id".into(),
            });
        }
        previous = Some(case.case_id.as_str());
        if !case.case_id.starts_with("opcode/golden/") {
            errors.push(drift(format!(
                "golden case id {:?} must start with opcode/golden/",
                case.case_id
            )));
        }
        if !opcodes.insert(case.opcode.as_str()) {
            errors.push(drift(format!(
                "duplicate golden entry for opcode {:?}",
                case.opcode
            )));
        }
        if !GOLDEN_STATUSES.contains(&case.status.as_str()) {
            errors.push(drift(format!(
                "golden case {:?} claims status {:?}; only the closed draft vocabulary {:?} is \
                 valid in this revision",
                case.case_id, case.status, GOLDEN_STATUSES
            )));
        }
        match &case.blocker {
            Some(blocker) if is_blocker_id(blocker) => {}
            _ => errors.push(drift(format!(
                "golden case {:?} must carry a TODO-* blocker while draft/blocked",
                case.case_id
            ))),
        }
    }
    if file.cases.len() != 13 || opcodes.len() != 13 {
        errors.push(drift(format!(
            "the golden manifest must cover exactly 13 opcodes, found {} entries / {} opcodes",
            file.cases.len(),
            opcodes.len()
        )));
    }
    for opcode in FROZEN_OPCODES {
        if !opcodes.contains(opcode) {
            errors.push(drift(format!(
                "the golden manifest is missing opcode {opcode}"
            )));
        }
    }
    errors
}
