//! AF-B19 Loop Iteration Budget Closure — dedicated acceptance target.
//!
//! Contract under test: one `loop_iterations` unit is exactly one entered loop
//! body identity `(full loop Occurrence, iteration index)`. Outer and inner
//! iterations count separately, the same index under different parent paths
//! never collapses, iteration 0 is counted, guard evaluations are not body
//! entries, and the pre-dispatch gate admits at most N body entries for cap N
//! before any business handler call of the refused entry.
//!
//! The historical `distinct_iter_path_segments` observation is retained only
//! as a documented legacy diagnostic; it is not the enforcement metric.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    CompileWorld, InstanceView, IterationAccounting, RunReport, RunRepository, WorkflowDocument,
};
use serde_json::{Value, json};

const WORKSPACE: &str = env!("CARGO_MANIFEST_DIR");

struct Case {
    report: RunReport,
    accounting: IterationAccounting,
    views: Vec<InstanceView>,
}

fn assemble(document: &Value) -> WorkflowDocument {
    let assembled = assemble_user_harness(&document.to_string()).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn run_document(document: &WorkflowDocument, inputs: &[(&str, &str)], run_id: &str) -> Case {
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let inputs = inputs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    let handle = repo
        .run_document(document, &inputs, Some(run_id))
        .unwrap_or_else(|error| panic!("run {run_id}: {error}"));
    Case {
        report: repo.report(&handle.run_id).expect("report").clone(),
        accounting: repo
            .iteration_accounting(&handle.run_id)
            .expect("accounting"),
        views: repo.instances(&handle.run_id).expect("instances"),
    }
}

fn write_evidence(tag: &str, value: &Value) {
    let dir = PathBuf::from(WORKSPACE)
        .join("../..")
        .join(".af-b18-b19-fix/evidence");
    std::fs::create_dir_all(&dir).expect("evidence dir");
    let path = dir.join(format!("af-b19-{tag}.json"));
    std::fs::write(&path, serde_json::to_string_pretty(value).expect("json")).expect("write");
}

fn loop_path(occurrence: &str) -> &str {
    occurrence
        .split_once(':')
        .map_or(occurrence, |(_, path)| path)
}

fn entry_has_handler_call(loop_occurrence: &str, iteration: u64, report: &RunReport) -> bool {
    let loop_segment = loop_path(loop_occurrence);
    let needle = if loop_segment.is_empty() {
        format!("iter.{iteration}")
    } else {
        format!("{loop_segment}/iter.{iteration}")
    };
    report.invocations.iter().any(|call| {
        let path = loop_path(&call.occurrence);
        path == needle || path.starts_with(&format!("{needle}/"))
    })
}

fn case_record(case: &Case, configured_limit: Option<usize>) -> Value {
    let entries = case
        .accounting
        .entries
        .iter()
        .map(|entry| {
            json!({
                "loop_occurrence": entry.loop_occurrence,
                "iteration": entry.iteration,
                "handler_call": entry_has_handler_call(
                    &entry.loop_occurrence,
                    entry.iteration,
                    &case.report,
                ),
            })
        })
        .collect::<Vec<_>>();
    let admitted = entries
        .iter()
        .filter(|entry| entry["handler_call"] == true)
        .count();
    let refusal = case
        .report
        .budget_refusals
        .iter()
        .find(|refusal| refusal.budget == "loop_iterations")
        .map(|refusal| {
            json!({
                "occurrence": refusal.occurrence,
                "limit": refusal.limit,
                "observed": refusal.observed,
                "stage": refusal.stage,
            })
        });
    let terminal_rows = case
        .views
        .iter()
        .filter(|view| view.opcode == "invoke" && view.lifecycle == "terminal")
        .count();
    json!({
        "configured_limit": configured_limit,
        "metric": "loop_iteration_entries",
        "unit": "full loop occurrence + iteration index",
        "admitted_iteration_count": admitted,
        "structurally_entered_count": case.accounting.entered(),
        "entries": entries,
        "successful_retirements": case.accounting.successful_retirements,
        "guard_evaluations": case.accounting.guard_evaluations,
        "actual_handler_calls": case.report.invocations.len(),
        "terminal_invocation_rows": terminal_rows,
        "refused_occurrence": refusal,
        "budget_observed": case.report.budget_observation.loop_iterations,
        "budget_refusals": case.report.budget_refusals.len(),
        "terminal": case.report.workflow_outcome,
    })
}

fn flat_document(tag: &str, items: &[&str], limit: usize) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("{tag}-harness"),
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "leaf", "kind": "tool", "component": "leaf-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "outer", "kind": "foreach", "body": "leaf", "items": items}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "leaf", "to_port": "in"}
        ],
        "budgets": {"loop_iterations": limit, "tool_calls": 32, "invocations": 64, "advance_turns": 256}
    })
}

fn nested_document(tag: &str, outer: &[&str], inner: &[&str], limit: usize) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("{tag}-harness"),
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "leaf", "kind": "tool", "component": "leaf-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "inner", "kind": "foreach", "body": "leaf", "items": inner},
            {"id": "outer", "kind": "foreach", "body": "inner", "items": outer}
        ],
        "edges": [
            {"from": "inner", "from_port": "item", "to": "leaf", "to_port": "in"}
        ],
        "budgets": {"loop_iterations": limit, "tool_calls": 32, "invocations": 64, "advance_turns": 256}
    })
}

#[test]
fn flat_foreach_budget_admits_exactly_the_cap() {
    let items = ["a", "b", "c", "d"];
    let mut records = Vec::new();
    for limit in 0..=5usize {
        let document = assemble(&flat_document(&format!("flat-{limit}"), &items, limit));
        let case = run_document(&document, &[], &format!("flat-{limit}"));
        let record = case_record(&case, Some(limit));
        records.push(record.clone());
        let calls = limit.min(4);
        assert_eq!(
            case.report.invocations.len(),
            calls,
            "cap {limit} executes at most {calls} iterations: {record}"
        );
        assert_eq!(record["admitted_iteration_count"], calls, "{record}");
        let entered = if limit < 4 { limit + 1 } else { 4 };
        assert_eq!(record["structurally_entered_count"], entered, "{record}");
        assert_eq!(record["budget_observed"], entered, "{record}");
        if limit < 4 {
            assert_eq!(record["terminal"], "failed", "{record}");
            assert_eq!(record["refused_occurrence"]["limit"], limit, "{record}");
            assert_eq!(
                record["refused_occurrence"]["observed"],
                limit + 1,
                "{record}"
            );
        } else {
            assert_eq!(record["terminal"], "succeeded", "{record}");
            assert!(record["refused_occurrence"].is_null(), "{record}");
        }
    }
    write_evidence("flat-matrix", &json!({"cases": records}));
}

#[test]
fn nested_foreach_counts_each_parent_path_entry() {
    let outer = ["o0", "o1", "o2"];
    let inner = ["i0", "i1"];
    let mut records = Vec::new();
    for limit in [0usize, 1, 2, 8, 9, 10] {
        let document = assemble(&nested_document(
            &format!("nested-{limit}"),
            &outer,
            &inner,
            limit,
        ));
        let case = run_document(&document, &[], &format!("nested-{limit}"));
        let record = case_record(&case, Some(limit));
        records.push(record.clone());
        let expected_calls = match limit {
            0 | 1 => 0,
            2 => 1,
            8 => 5,
            _ => 6,
        };
        let expected_admitted = match limit {
            0 | 1 => 0,
            2 => 2,
            8 => 8,
            _ => 9,
        };
        assert_eq!(
            case.report.invocations.len(),
            expected_calls,
            "nested cap {limit}: {record}"
        );
        assert_eq!(
            record["admitted_iteration_count"], expected_admitted,
            "nested cap {limit}: {record}"
        );
        let entered = match limit {
            0 | 1 => 2,
            2 => 3,
            8 => 9,
            _ => 9,
        };
        assert_eq!(record["structurally_entered_count"], entered, "{record}");
        assert_eq!(record["budget_observed"], entered, "{record}");
        if limit < 9 {
            assert_eq!(record["terminal"], "failed", "{record}");
            let refused_at = if limit == 0 { 2 } else { limit + 1 };
            assert_eq!(
                record["refused_occurrence"]["observed"], refused_at,
                "{record}"
            );
        } else {
            assert_eq!(record["terminal"], "succeeded", "{record}");
            let entries = case.accounting.entries.as_slice();
            assert_eq!(entries.len(), 9, "outer 3 + inner 3×2: {entries:?}");
            let repeated_zero = entries
                .iter()
                .filter(|entry| entry.iteration == 0)
                .map(|entry| entry.loop_occurrence.as_str())
                .collect::<BTreeSet<_>>();
            assert!(
                repeated_zero.len() >= 4,
                "iteration 0 must not collapse across parent paths: {entries:?}"
            );
            let mut identities = BTreeSet::new();
            for entry in entries {
                assert!(
                    identities.insert((entry.loop_occurrence.clone(), entry.iteration)),
                    "duplicate entry identity: {entries:?}"
                );
            }
        }
    }
    write_evidence("nested-matrix", &json!({"cases": records}));
}

fn while_literal_document(tag: &str, guard: bool, max_iterations: u32, limit: usize) -> Value {
    let body = format!("{tag}-body");
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("{tag}-harness"),
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": body, "kind": "tool", "component": format!("{tag}-leaf"), "behavior": "echo", "version": "1.0.0"},
            {
                "id": "loop", "kind": "bounded_while",
                "body": body,
                "max_iterations": max_iterations,
                "initial_carry": "go",
                "continue_token": "unused",
                "guard": {"literal": {"type": "bool", "value": guard}}
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": body, "to_port": "in"}
        ],
        "budgets": {"loop_iterations": limit, "tool_calls": 32, "invocations": 64, "advance_turns": 256}
    })
}

fn while_once_document(tag: &str, limit: usize) -> Value {
    let body = format!("{tag}-body");
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("{tag}-harness"),
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": "dummy", "kind": "input", "name": "dummy", "value_type": "string"},
            {"id": body, "kind": "tool", "component": format!("{tag}-flip"), "behavior": "state_not", "version": "1.0.0"},
            {
                "id": "loop", "kind": "bounded_while",
                "body": body,
                "max_iterations": 4,
                "initial_carry": "true",
                "continue_token": "unused",
                "carry_type": "bool",
                "guard": {"port": "local"}
            }
        ],
        "edges": [
            {"from": "dummy", "from_port": "out", "to": body, "to_port": "in"},
            {"from": "loop", "from_port": "local", "to": body, "to_port": "flag"}
        ],
        "budgets": {"loop_iterations": limit, "tool_calls": 32, "invocations": 64, "advance_turns": 256}
    })
}

#[test]
fn bounded_while_budget_uses_guard_facts_and_body_entries() {
    let mut records = Vec::new();
    // Initial guard false: zero body entries even with a zero budget.
    let document = assemble(&while_literal_document("while-false", false, 4, 0));
    let case = run_document(&document, &[], "while-false");
    let record = case_record(&case, Some(0));
    records.push(record.clone());
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(record["structurally_entered_count"], 0, "{record}");
    assert_eq!(record["guard_evaluations"], 1, "{record}");
    assert_eq!(record["actual_handler_calls"], 0, "{record}");

    // First entry then exit: one entry, two guard evaluations.
    let document = assemble(&while_once_document("while-once", 1));
    let case = run_document(&document, &[("dummy", "seed")], "while-once");
    let record = case_record(&case, Some(1));
    records.push(record.clone());
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(record["structurally_entered_count"], 1, "{record}");
    assert_eq!(record["actual_handler_calls"], 1, "{record}");
    assert_eq!(record["successful_retirements"], 1, "{record}");

    // Always-true guard at max_iterations=3: exactly three entries, three calls.
    let document = assemble(&while_literal_document("while-max", true, 3, 3));
    let case = run_document(&document, &[], "while-max");
    let record = case_record(&case, Some(3));
    records.push(record.clone());
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(record["structurally_entered_count"], 3, "{record}");
    assert_eq!(record["actual_handler_calls"], 3, "{record}");
    assert_eq!(record["guard_evaluations"], 3, "{record}");

    // Always-true guard with cap 2: the third body entry is refused before
    // its handler call.
    let document = assemble(&while_literal_document("while-cap", true, 4, 2));
    let case = run_document(&document, &[], "while-cap");
    let record = case_record(&case, Some(2));
    records.push(record.clone());
    assert_eq!(record["terminal"], "failed", "{record}");
    assert_eq!(record["actual_handler_calls"], 2, "{record}");
    assert_eq!(record["structurally_entered_count"], 3, "{record}");
    assert_eq!(record["refused_occurrence"]["observed"], 3, "{record}");

    // Always-true guard with zero budget: the first body entry is refused.
    let document = assemble(&while_literal_document("while-zero", true, 4, 0));
    let case = run_document(&document, &[], "while-zero");
    let record = case_record(&case, Some(0));
    records.push(record.clone());
    assert_eq!(record["terminal"], "failed", "{record}");
    assert_eq!(record["actual_handler_calls"], 0, "{record}");
    assert_eq!(record["structurally_entered_count"], 1, "{record}");
    assert_eq!(record["refused_occurrence"]["observed"], 1, "{record}");

    write_evidence("while-matrix", &json!({"cases": records}));
}

#[test]
fn nested_while_inside_foreach_counts_both_entries() {
    let document_for = |limit: usize| {
        json!({
            "format": "agentflow.user-harness.experimental",
            "id": format!("nested-while-{limit}"),
            "version": "1.0.0",
            "root": "outer",
            "nodes": [
                    {"id": "leaf", "kind": "tool", "component": "nested-leaf", "behavior": "echo", "version": "1.0.0"},
                {"id": "inner", "kind": "bounded_while", "body": "leaf", "max_iterations": 1,
                 "initial_carry": "go", "continue_token": "unused",
                 "guard": {"literal": {"type": "bool", "value": true}}},
                {"id": "outer", "kind": "foreach", "body": "inner", "items": ["a", "b"]}
            ],
            "edges": [
                {"from": "inner", "from_port": "local", "to": "leaf", "to_port": "in"}
            ],
            "budgets": {"loop_iterations": limit, "tool_calls": 16, "invocations": 32, "advance_turns": 128}
        })
    };
    let case = run_document(&assemble(&document_for(4)), &[], "nested-while-4");
    let record = case_record(&case, Some(4));
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(record["structurally_entered_count"], 4, "{record}");
    assert_eq!(record["actual_handler_calls"], 2, "{record}");
    assert_eq!(record["admitted_iteration_count"], 4, "{record}");
    assert_eq!(case.accounting.guard_evaluations, 2, "{record}");

    let case = run_document(&assemble(&document_for(3)), &[], "nested-while-3");
    let record = case_record(&case, Some(3));
    assert_eq!(record["terminal"], "failed", "{record}");
    assert_eq!(record["structurally_entered_count"], 4, "{record}");
    assert_eq!(record["actual_handler_calls"], 1, "{record}");
    assert_eq!(record["admitted_iteration_count"], 2, "{record}");
    assert_eq!(record["refused_occurrence"]["observed"], 4, "{record}");
    write_evidence("nested-while", &json!({"cap3": record}));
}

#[test]
fn multiple_tools_in_one_iteration_charge_one_entry() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "multi-leaf",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "first", "kind": "tool", "component": "first-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "second", "kind": "tool", "component": "second-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "body", "kind": "sequence", "children": ["first", "second"]},
            {"id": "outer", "kind": "foreach", "body": "body", "items": ["only"]}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "first", "to_port": "in"},
            {"from": "first", "from_port": "out", "to": "second", "to_port": "in"}
        ],
        "budgets": {"loop_iterations": 1, "tool_calls": 8, "invocations": 16, "advance_turns": 64}
    });
    let case = run_document(&assemble(&document), &[], "multi-leaf");
    let record = case_record(&case, Some(1));
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(record["actual_handler_calls"], 2, "{record}");
    assert_eq!(record["structurally_entered_count"], 1, "{record}");
    write_evidence("multi-leaf", &record);
}

#[test]
fn model_tool_model_in_one_iteration_charges_one_entry() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "mtm-one-entry",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "m1", "kind": "model", "component": "mtm-model", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "mtm-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "1.0.0"},
            {"id": "m2", "kind": "model", "component": "mtm-model", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "body", "kind": "sequence", "children": ["m1", "t1", "m2"]},
            {"id": "outer", "kind": "foreach", "body": "body", "items": ["tide"]}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"},
            {"from": "outer", "from_port": "item", "to": "m2", "to_port": "in"}
        ],
        "budgets": {"loop_iterations": 1, "model_calls": 8, "tool_calls": 8, "invocations": 16, "advance_turns": 64}
    });
    let case = run_document(&assemble(&document), &[], "mtm-one-entry");
    let record = case_record(&case, Some(1));
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(record["actual_handler_calls"], 3, "{record}");
    assert_eq!(record["structurally_entered_count"], 1, "{record}");
    assert!(case.report.invocations.iter().any(|call| {
        call.handler_output
            .as_deref()
            .is_some_and(|output| output.starts_with("action=final&"))
    }));
    write_evidence("model-tool-model", &record);
}

#[test]
fn conditional_branch_keeps_one_entry_and_zero_unselected_calls() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "branch-one-entry",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "m1", "kind": "model", "component": "branch-model", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "parse", "kind": "parser", "component": "branch-parser", "behavior": "react_parser", "version": "1.0.0"},
            {"id": "chosen", "kind": "tool", "component": "chosen-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "1.0.0"},
            {"id": "other", "kind": "tool", "component": "other-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "1.0.0"},
            {"id": "decision", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "chosen"},
                {"ordinal": 2, "child": "other"}
            ]},
            {"id": "body", "kind": "sequence", "children": ["m1", "parse", "decision"]},
            {"id": "outer", "kind": "foreach", "body": "body", "items": ["tide"]}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "parse", "to_port": "in"},
            {"from": "parse", "from_port": "code", "to": "decision", "to_port": "selector"},
            {"from": "m1", "from_port": "out", "to": "chosen", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "other", "to_port": "in"}
        ],
        "budgets": {"loop_iterations": 1, "model_calls": 8, "tool_calls": 8, "invocations": 16, "advance_turns": 64}
    });
    let case = run_document(&assemble(&document), &[], "branch-one-entry");
    let record = case_record(&case, Some(1));
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(record["structurally_entered_count"], 1, "{record}");
    assert!(
        case.report
            .invocations
            .iter()
            .any(|call| call.node_id == "chosen")
    );
    assert!(
        !case
            .report
            .invocations
            .iter()
            .any(|call| call.node_id == "other"),
        "unselected branch must not execute: {record}"
    );
    write_evidence("conditional-branch", &record);
}

#[test]
fn tool_call_budget_stays_independent_of_iteration_budget() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "tool-loop-independent",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "leaf", "kind": "tool", "component": "independent-leaf", "behavior": "echo", "version": "1.0.0"},
            {"id": "outer", "kind": "foreach", "body": "leaf", "items": ["a", "b", "c", "d"]}
        ],
        "edges": [{"from": "outer", "from_port": "item", "to": "leaf", "to_port": "in"}],
        "budgets": {"loop_iterations": 4, "tool_calls": 2, "invocations": 16, "advance_turns": 128}
    });
    let case = run_document(&assemble(&document), &[], "tool-loop-independent");
    let record = case_record(&case, Some(4));
    assert_eq!(record["terminal"], "failed", "{record}");
    assert_eq!(record["actual_handler_calls"], 2, "{record}");
    assert!(
        case.report
            .budget_refusals
            .iter()
            .any(|refusal| refusal.budget == "tool_calls"),
        "{record}"
    );
    assert!(
        !case
            .report
            .budget_refusals
            .iter()
            .any(|refusal| refusal.budget == "loop_iterations"),
        "{record}"
    );
    write_evidence("tool-call-independent", &record);
}

#[test]
fn ordinary_non_loop_task_is_unaffected_by_zero_loop_budget() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "no-loop",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "leaf", "kind": "tool", "component": "no-loop-leaf", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["leaf"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "leaf", "to_port": "in"}],
        "budgets": {"loop_iterations": 0, "tool_calls": 8, "invocations": 8, "advance_turns": 32}
    });
    let case = run_document(&assemble(&document), &[("task", "tide")], "no-loop");
    let record = case_record(&case, Some(0));
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(case.report.invocations.len(), 1, "{record}");
    assert_eq!(case.accounting.entered(), 0, "{record}");
    write_evidence("no-loop", &record);
}

#[test]
fn empty_dynamic_source_loop_enters_zero_iterations() {
    let path = PathBuf::from(WORKSPACE).join("examples/dynamic-foreach.workflow.json");
    let text = std::fs::read_to_string(path).expect("example");
    let mut value: Value = serde_json::from_str(&text).expect("json");
    value["budgets"] =
        json!({"loop_iterations": 0, "tool_calls": 8, "invocations": 8, "advance_turns": 64});
    let document = WorkflowDocument::parse(&value.to_string()).expect("parse");
    let case = run_document(&document, &[("topic", "")], "empty-source");
    let record = case_record(&case, Some(0));
    assert_eq!(record["terminal"], "succeeded", "{record}");
    assert_eq!(case.accounting.entered(), 0, "{record}");
    assert_eq!(
        case.report.invocations.len(),
        1,
        "only the splitter: {record}"
    );
    write_evidence("empty-source", &record);
}

#[test]
fn cancel_and_finite_advance_do_not_reset_or_double_count() {
    let document = assemble(&flat_document("cancel-count", &["a", "b", "c", "d"], 4));
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .prepare_run(&document, &BTreeMap::new(), Some("cancel-count"))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    let mut before_cancel = None;
    for _ in 0..64 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        let budget = repo.budget_view(&handle.run_id).expect("budget");
        if budget.observation.tool_calls >= 1 || view.terminal.is_some() {
            before_cancel = Some(budget.observation.loop_iterations);
            break;
        }
    }
    let observed = before_cancel.expect("one handler call before cancel");
    assert!(observed >= 1, "the first iteration is counted");
    let cancelled = repo.cancel_run(&handle.run_id).expect("cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));
    let report = repo.report(&handle.run_id).expect("report").clone();
    let accounting = repo
        .iteration_accounting(&handle.run_id)
        .expect("accounting");
    assert_eq!(
        report.budget_observation.loop_iterations,
        accounting.entered(),
        "report and exact entries use one metric"
    );
    assert!(
        report.invocations.len() <= 1,
        "cancel adds no handler call: {:?}",
        report.invocations
    );
    write_evidence(
        "cancel-finite-advance",
        &json!({
            "observed_before_cancel": observed,
            "budget_observed": report.budget_observation.loop_iterations,
            "structurally_entered": accounting.entered(),
            "handler_calls": report.invocations.len(),
            "terminal": report.workflow_outcome,
        }),
    );
}
