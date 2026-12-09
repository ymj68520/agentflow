//! Round 16 trusted Context encoding, full Snapshot identity, and user-driven
//! Proposal lifecycle. New target only; no workspace or existing target sweep.

use std::collections::BTreeMap;

use af_composition::context_compose::{
    CONTEXT_ENVELOPE_VERSION, ContextSegment, ContextSourceKind, MAX_CONTEXT_ENCODED_BYTES,
    MemoryProposal, MemoryProposalBook, ProposalDecision, ProposalResolutionStatus, SelectPolicy,
    StateExpr, TrimPolicy, accept_proposal, admit_snapshot, admit_snapshot_digest,
    bind_proposal_invocation, bind_proposal_output, compose, eval_state, parse_proposal,
    parse_segments, proposal_text, propose, propose_snapshot, read_key, seal_snapshot,
    simulate_context, snapshot_text,
};
use af_composition::user_harness::assemble_user_harness;
use af_composition::{CompileWorld, ModelRequest, RunReport, RunRepository, WorkflowDocument};
use serde_json::{Value, json};

fn segment(source: ContextSourceKind, reference: &str, role: &str, body: &str) -> ContextSegment {
    ContextSegment {
        source,
        reference: reference.to_owned(),
        role: role.to_owned(),
        body: body.to_owned(),
    }
}

fn base_snapshot(value: &str) -> af_composition::MemorySnapshot {
    seal_snapshot(
        "run_input",
        "1",
        "session:s1",
        4,
        BTreeMap::from([("topic".to_owned(), value.to_owned())]),
    )
    .expect("base snapshot")
}

fn harness(identity: &str, next_version: &str, with_proposal: bool) -> WorkflowDocument {
    let mut nodes = vec![
        json!({"id": "snap", "kind": "input", "name": "snap", "value_type": "string"}),
        json!({"id": "read", "kind": "context", "component": "mem-read", "behavior": "memory_read",
               "prefix": format!("key=topic;scope=session:s1;identity={identity}"), "version": "1.0.0"}),
        json!({"id": "model", "kind": "model", "component": "decider", "behavior": "prefix", "prefix": "decision", "version": "1.0.0"}),
    ];
    let mut edges = vec![
        json!({"from": "snap", "from_port": "out", "to": "read", "to_port": "in"}),
        json!({"from": "read", "from_port": "out", "to": "model", "to_port": "in"}),
    ];
    let mut children = vec!["read", "model"];
    if with_proposal {
        nodes.push(json!({"id": "next", "kind": "input", "name": "next", "value_type": "string"}));
        nodes.push(json!({"id": "proposal", "kind": "context", "component": "mem-proposal", "behavior": "memory_propose",
            "prefix": format!("key=topic;scope=session:s1;identity={identity};next_version={next_version}"), "version": "1.0.0"}));
        edges.push(json!({"from": "next", "from_port": "out", "to": "proposal", "to_port": "in"}));
        edges.push(
            json!({"from": "snap", "from_port": "out", "to": "proposal", "to_port": "context"}),
        );
        children.push("proposal");
    }
    nodes.push(json!({"id": "main", "kind": "sequence", "children": children}));
    let document = json!({
        "format": "agentflow.user-harness.experimental", "id": "memory-lifecycle", "version": "1.0.0",
        "root": "main", "nodes": nodes, "edges": edges,
    });
    let assembled = assemble_user_harness(&document.to_string()).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn run(document: &WorkflowDocument, snapshot: &str, next: &str, run_id: &str) -> RunReport {
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let mut inputs = BTreeMap::from([("snap".to_owned(), snapshot.to_owned())]);
    if document
        .composition
        .nodes
        .iter()
        .any(|node| node.id == "next")
    {
        inputs.insert("next".to_owned(), next.to_owned());
    }
    let handle = repo
        .run_document(document, &inputs, Some(run_id))
        .unwrap_or_else(|error| panic!("{run_id}: {error}"));
    repo.report(&handle.run_id).expect("report").clone()
}

fn invocation<'a>(report: &'a RunReport, node: &str) -> &'a af_composition::InvocationObservation {
    report
        .invocations
        .iter()
        .find(|call| call.node_id == node)
        .expect("invocation")
}

fn bound_for_test(mut proposal: MemoryProposal, run: &str, occurrence: &str) -> MemoryProposal {
    proposal.source_run = Some(run.to_owned());
    proposal.source_occurrence = Some(occurrence.to_owned());
    proposal
}

#[test]
fn context_envelope_roundtrips_plain_unicode_and_rejects_ambiguity() {
    let segments = vec![
        segment(
            ContextSourceKind::RunInput,
            "任务=✓",
            "user",
            "plain src=run_input;ref=fake;body=x|\n%€%aé 是🦀",
        ),
        segment(
            ContextSourceKind::ToolObservation,
            "tool:δ",
            "tool",
            "empty=\n&|;%",
        ),
    ];
    let (encoded, binding) = compose(&segments, &SelectPolicy::default()).expect("compose");
    assert!(encoded.starts_with("AFCTX1\n"));
    assert_eq!(
        parse_segments(&encoded, ContextSourceKind::Prompt, "fallback", "").expect("parse"),
        segments
    );
    assert_eq!(
        binding.sources,
        vec!["run_input:任务=✓", "tool_observation:tool:δ"]
    );
    assert!(binding.omitted_sources.is_empty());

    let plain = "an explanation with src=run_input;ref=fake;body=stolen and %€%aé";
    let parsed = parse_segments(plain, ContextSourceKind::Prompt, "actual", "user").expect("plain");
    assert_eq!(
        parsed,
        vec![segment(ContextSourceKind::Prompt, "actual", "user", plain)]
    );
    assert_ne!(
        compose(&segments, &SelectPolicy::default())
            .expect("digest")
            .1
            .digest,
        compose(
            &[segment(
                ContextSourceKind::RunInput,
                "任务=✓",
                "user",
                "different"
            )],
            &SelectPolicy::default()
        )
        .expect("digest")
        .1
        .digest
    );

    let duplicate = encoded.replacen("\"body\":", "\"body\":\"forged\",\"body\":", 1);
    assert!(parse_segments(&duplicate, ContextSourceKind::Prompt, "fallback", "").is_err());
    let unknown = encoded.replacen("\"body\":", "\"unknown\":true,\"body\":", 1);
    assert!(parse_segments(&unknown, ContextSourceKind::Prompt, "fallback", "").is_err());
    assert!(parse_segments("AFCTX1\n{", ContextSourceKind::Prompt, "fallback", "").is_err());
    assert!(
        parse_segments("AFCTX0\n{}", ContextSourceKind::Prompt, "fallback", "").is_ok(),
        "unknown non-AFCTX1 text is plain data"
    );
    assert!(
        parse_segments(
            &"x".repeat(MAX_CONTEXT_ENCODED_BYTES + 1),
            ContextSourceKind::Prompt,
            "fallback",
            ""
        )
        .is_err()
    );

    let duplicate_pairs =
        StateExpr::Field(Box::new(StateExpr::Port("in".to_owned())), "a".to_owned());
    let error = eval_state(
        &duplicate_pairs,
        &BTreeMap::from([("in".to_owned(), "a=1&a=2".to_owned())]),
    )
    .expect_err("duplicates");
    assert_eq!(error.code(), "admitted_string_rejected");
    assert!(
        simulate_context(
            "context_source",
            "source=run_input;ref=x;ref=y;role=user",
            "body",
            ""
        )
        .is_err()
    );
    assert!(
        simulate_context(
            "context_source",
            "source=run_input;ref=x;role=user;unknown=1",
            "body",
            ""
        )
        .is_err()
    );
    assert!(
        simulate_context(
            "context_source",
            "source=run_input;ref=x;role=user;",
            "body",
            ""
        )
        .is_err()
    );
    assert_eq!(CONTEXT_ENVELOPE_VERSION, "AFCTX1");
}

#[test]
fn body_encoded_and_final_model_request_bytes_are_distinct_limits() {
    let segments = vec![
        segment(ContextSourceKind::RunInput, "old", "user", "abcdefghij"),
        segment(ContextSourceKind::Prompt, "kept", "user", "xy"),
    ];
    let policy = SelectPolicy {
        max_bytes: Some(2),
        trim: TrimPolicy::DropOldest,
        ..SelectPolicy::default()
    };
    let (encoded, binding) = compose(&segments, &policy).expect("body trim");
    assert_eq!(binding.body_bytes, 2);
    assert!(binding.encoded_bytes > binding.body_bytes);
    assert_eq!(binding.omitted_sources, vec!["run_input:old"]);
    assert!(parse_segments(&encoded, ContextSourceKind::Prompt, "fallback", "").is_ok());

    let exact = compose(&segments, &SelectPolicy::default()).expect("untrimmed");
    let encoded_cap = exact.1.encoded_bytes - 1;
    let capped = compose(
        &segments,
        &SelectPolicy {
            max_encoded_bytes: Some(encoded_cap),
            trim: TrimPolicy::DropOldest,
            ..SelectPolicy::default()
        },
    )
    .expect("encoded trim");
    assert!(capped.1.encoded_bytes <= encoded_cap);
    assert!(
        capped
            .1
            .omitted_sources
            .contains(&"run_input:old".to_owned())
    );
    let failed = compose(
        &segments,
        &SelectPolicy {
            max_encoded_bytes: Some(encoded_cap),
            trim: TrimPolicy::Fail,
            ..SelectPolicy::default()
        },
    )
    .expect_err("fail policy");
    assert_eq!(failed.code(), "context_encoded_byte_cap");

    let request = ModelRequest {
        invocation_id: "node#1".to_owned(),
        component: "model".to_owned(),
        agent_id: "node".to_owned(),
        task: "task".to_owned(),
        context: encoded,
        current_observation: None,
        historical_result: None,
        attempt: 1,
        occurrence: "occ-test".to_owned(),
        capabilities: vec!["local".to_owned()],
        conversation: String::new(),
    };
    let bytes = request.byte_observation();
    assert_eq!(bytes.context_bytes, binding.encoded_bytes);
    assert!(bytes.model_request_bytes > bytes.context_bytes + bytes.task_bytes);
}

#[test]
fn snapshot_full_identity_survives_special_values_and_refuses_replacement() {
    let entries = BTreeMap::from([
        ("k:=\n✓".to_owned(), "x\nk:b=y".to_owned()),
        ("unicode-🦀".to_owned(), "src=fake;body=x|%\r\n".to_owned()),
    ]);
    let snapshot = seal_snapshot("run_input", "1", "session:s1", 4, entries.clone()).expect("seal");
    let text = snapshot_text(&snapshot);
    assert!(text.starts_with("AFMEM1\n"));
    assert_eq!(
        admit_snapshot(&text, Some("session:s1"))
            .expect("admit")
            .entries,
        entries
    );
    assert_eq!(
        admit_snapshot(&text, None)
            .expect_err("scope required")
            .code(),
        "memory_scope_rejected"
    );
    assert_eq!(
        admit_snapshot("source=run_input\nversion=1", Some("session:s1"))
            .expect_err("legacy")
            .code(),
        "memory_snapshot_encoding_rejected"
    );

    for field in ["source", "version", "scope", "capacity"] {
        let mut value: Value =
            serde_json::from_str(text.strip_prefix("AFMEM1\n").expect("prefix")).expect("json");
        value[field] = if field == "capacity" {
            json!(99)
        } else {
            json!("replacement")
        };
        let replaced = format!("AFMEM1\n{}", value);
        assert_eq!(
            admit_snapshot(&replaced, Some("session:s1"))
                .expect_err(field)
                .code(),
            "memory_snapshot_replaced"
        );
    }
    let content = text.replace("x\\nk:b=y", "forged");
    assert_eq!(
        admit_snapshot(&content, Some("session:s1"))
            .expect_err("content")
            .code(),
        "memory_snapshot_replaced"
    );
    let duplicate = text.replacen(
        "\"version\":\"1\"",
        "\"version\":\"2\",\"version\":\"1\"",
        1,
    );
    assert_eq!(
        admit_snapshot(&duplicate, Some("session:s1"))
            .expect_err("duplicate")
            .code(),
        "memory_snapshot_rejected"
    );
    assert_eq!(
        admit_snapshot(&text, Some("session:s2"))
            .expect_err("scope")
            .code(),
        "memory_scope_rejected"
    );

    let replacement = seal_snapshot(
        "run_input",
        "1",
        "session:s1",
        4,
        BTreeMap::from([("topic".to_owned(), "changed".to_owned())]),
    )
    .expect("replacement");
    assert_eq!(
        replacement.identity().snapshot_id,
        snapshot.identity().snapshot_id
    );
    assert_ne!(
        replacement.identity().identity_digest,
        snapshot.identity().identity_digest
    );
    assert_eq!(
        admit_snapshot_digest(
            &snapshot_text(&replacement),
            &snapshot.identity().identity_digest,
            "session:s1"
        )
        .expect_err("same version different content")
        .code(),
        "memory_snapshot_replaced"
    );
    let next = seal_snapshot(
        "run_input",
        "2",
        "session:s1",
        4,
        BTreeMap::from([("topic".to_owned(), "next".to_owned())]),
    )
    .expect("next");
    assert_eq!(next.identity().snapshot_id, snapshot.identity().snapshot_id);
    assert_ne!(
        next.identity().identity_digest,
        snapshot.identity().identity_digest
    );

    let mut book = MemoryProposalBook::default();
    book.register_snapshot(&snapshot).expect("register");
    assert_eq!(
        book.register_snapshot(&replacement)
            .expect_err("asset conflict")
            .code(),
        "memory_snapshot_conflict"
    );
}

#[test]
fn proposal_book_enforces_reject_accept_conflict_and_duplicate() {
    let base = base_snapshot("alpha-first");
    let proposal = propose_snapshot(&base, "topic", "beta-first", "2").expect("proposal");
    let encoded = proposal_text(&proposal);
    assert!(encoded.contains("accepted\":false"));
    assert!(encoded.contains("memory_proposal"));
    assert_eq!(parse_proposal(&encoded).expect("roundtrip"), proposal);
    let accepted_tamper = encoded.replace("accepted\":false", "accepted\":true");
    assert!(parse_proposal(&accepted_tamper).is_err());
    let mut book = MemoryProposalBook::default();
    assert!(
        book.resolve(&base, &proposal, ProposalDecision::Accept)
            .is_err(),
        "unbound proposal is not trusted"
    );

    let rejected_proposal = bound_for_test(proposal.clone(), "run-r", "op9:iter.0");
    let rejected = book
        .resolve(&base, &rejected_proposal, ProposalDecision::Reject)
        .expect("reject");
    assert_eq!(rejected.status, ProposalResolutionStatus::Rejected);
    assert_eq!(rejected.snapshot.identity(), base.identity());
    let duplicate = book
        .resolve(&base, &rejected_proposal, ProposalDecision::Reject)
        .expect("duplicate reject");
    assert_eq!(duplicate.status, ProposalResolutionStatus::Duplicate);
    assert_eq!(duplicate.snapshot.identity(), base.identity());
    assert!(
        book.resolve(&base, &rejected_proposal, ProposalDecision::Accept)
            .is_err()
    );

    let mut accepted_book = MemoryProposalBook::default();
    let accepted_proposal = bound_for_test(proposal.clone(), "run-a", "op8:iter.0");
    let accepted = accepted_book
        .resolve(&base, &accepted_proposal, ProposalDecision::Accept)
        .expect("accept");
    assert_eq!(accepted.status, ProposalResolutionStatus::Accepted);
    assert_eq!(accepted.snapshot.version, "2");
    assert_eq!(
        read_key(&accepted.snapshot, "topic").expect("key"),
        "beta-first"
    );
    assert_ne!(accepted.snapshot.identity(), base.identity());
    for old in [&base, &accepted.snapshot] {
        let duplicate = accepted_book
            .resolve(old, &accepted_proposal, ProposalDecision::Accept)
            .expect("idempotent");
        assert_eq!(duplicate.status, ProposalResolutionStatus::Duplicate);
        assert_eq!(duplicate.snapshot.identity(), accepted.snapshot.identity());
    }
    let stale =
        seal_snapshot("run_input", "0", "session:s1", 4, base.entries.clone()).expect("stale");
    let mut stale_book = MemoryProposalBook::default();
    assert_eq!(
        stale_book
            .resolve(&stale, &accepted_proposal, ProposalDecision::Accept)
            .expect_err("stale")
            .code(),
        "memory_proposal_conflict"
    );

    let conflicting = bound_for_test(
        propose_snapshot(&base, "topic", "gamma", "2").expect("other"),
        "run-b",
        "op8:iter.0",
    );
    assert_eq!(
        accepted_book
            .resolve(&base, &conflicting, ProposalDecision::Accept)
            .expect_err("version conflict")
            .code(),
        "memory_snapshot_conflict"
    );

    let legacy = accept_proposal(
        &base,
        &propose("topic", "legacy", "session:s1").expect("legacy"),
        true,
    )
    .expect("compat");
    assert_eq!(legacy.version, "2");
    assert_eq!(
        accept_proposal(
            &base,
            &propose("topic", "legacy", "session:s1").expect("legacy"),
            false
        )
        .expect("ignore")
        .identity(),
        base.identity()
    );
}

#[test]
fn actual_run_proposal_acceptance_changes_only_the_followup_run() {
    let base = base_snapshot("alpha-first");
    let document = harness(&base.identity().identity_digest, "2", true);
    let first = run(
        &document,
        &snapshot_text(&base),
        "beta-first",
        "proposal-run-a",
    );
    assert_eq!(
        first.workflow_outcome.as_deref(),
        Some("succeeded"),
        "{:?}",
        first.invocations
    );
    assert_eq!(
        invocation(&first, "model").handler_output.as_deref(),
        Some("decision:alpha-first")
    );
    assert_eq!(first.live_projection_hex, first.replay_projection_hex);
    let output = first
        .outputs
        .iter()
        .find(|output| output.node_id == "proposal")
        .expect("bound proposal")
        .clone();
    let bound = bind_proposal_output(&first, &output).expect("bind output");
    assert_eq!(bound.source_run.as_deref(), Some("proposal-run-a"));
    assert_eq!(
        bound.source_occurrence.as_deref(),
        Some(output.occurrence.as_str())
    );
    let bound_invocation = bind_proposal_invocation(&first, "proposal", &output.occurrence)
        .expect("read-only invocation");
    assert_eq!(bound_invocation.proposal_id, bound.proposal_id);

    let second_independent = run(&document, &snapshot_text(&base), "gamma", "proposal-run-b");
    assert_eq!(
        bind_proposal_output(&second_independent, &output)
            .expect_err("cross-run output")
            .code(),
        "memory_proposal_conflict"
    );

    let mut book = MemoryProposalBook::default();
    let accepted = book
        .resolve(&base, &bound, ProposalDecision::Accept)
        .expect("user accept");
    assert_eq!(accepted.status, ProposalResolutionStatus::Accepted);
    let next = accepted.snapshot;
    assert_eq!(next.version, "2");
    assert_eq!(
        book.resolve(&base, &bound, ProposalDecision::Accept)
            .expect("duplicate")
            .status,
        ProposalResolutionStatus::Duplicate
    );
    assert_eq!(first.live_projection_hex, first.replay_projection_hex);
    assert_eq!(
        invocation(&first, "model").handler_output.as_deref(),
        Some("decision:alpha-first")
    );

    let followup_document = harness(&next.identity().identity_digest, "3", false);
    let second = run(
        &followup_document,
        &snapshot_text(&next),
        "ignored",
        "proposal-followup-new-snapshot",
    );
    assert_eq!(second.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        invocation(&second, "model").handler_output.as_deref(),
        Some("decision:beta-first")
    );
    assert_eq!(second.live_projection_hex, second.replay_projection_hex);
    let stale = run(
        &followup_document,
        &snapshot_text(&base),
        "ignored",
        "proposal-followup-stale",
    );
    assert_eq!(stale.workflow_outcome.as_deref(), Some("failed"));
    assert!(stale.invocations.iter().all(|call| call.node_id != "model"));
}

#[test]
fn prepared_run_keeps_its_snapshot_when_authoring_assets_change() {
    let base = base_snapshot("alpha-first");
    let document = harness(&base.identity().identity_digest, "2", false);
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let inputs = BTreeMap::from([("snap".to_owned(), snapshot_text(&base))]);
    let handle = repo
        .prepare_run(&document, &inputs, Some("prepared-immutable-snapshot"))
        .expect("prepare");

    let mut assets = MemoryProposalBook::default();
    assets.register_snapshot(&base).expect("base");
    let next = seal_snapshot(
        "run_input",
        "2",
        "session:s1",
        4,
        BTreeMap::from([("topic".to_owned(), "later-asset".to_owned())]),
    )
    .expect("next");
    assets.register_snapshot(&next).expect("new asset");
    let replacement = seal_snapshot(
        "run_input",
        "1",
        "session:s1",
        4,
        BTreeMap::from([("topic".to_owned(), "replacement".to_owned())]),
    )
    .expect("replacement");
    assert!(assets.register_snapshot(&replacement).is_err());

    repo.start_driver(&handle.run_id).expect("start");
    for _ in 0..64 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        if view.terminal.is_some() {
            break;
        }
    }
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(
        invocation(report, "model").handler_output.as_deref(),
        Some("decision:alpha-first")
    );
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
}

#[test]
fn context_window_preserves_afctx1_and_legacy_plain_text() {
    let first = compose(
        &[segment(
            ContextSourceKind::RunInput,
            "first",
            "user",
            "one|✓",
        )],
        &SelectPolicy::default(),
    )
    .expect("first")
    .0;
    let second = compose(
        &[segment(
            ContextSourceKind::Prompt,
            "second",
            "user",
            "two\n✓",
        )],
        &SelectPolicy::default(),
    )
    .expect("second")
    .0;
    let windowed = simulate_context("context_window", "1", &second, &first).expect("window");
    let rows = parse_segments(&windowed, ContextSourceKind::RunInput, "fallback", "")
        .expect("AFCTX1 window");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].reference, "second");
    assert_eq!(rows[0].body, "two\n✓");
    assert_eq!(
        simulate_context("context_window", "1", "", "old|new").expect("legacy"),
        "new"
    );
}

#[test]
fn root_single_leaf_proposal_uses_existing_legal_workflow_output() {
    let base = base_snapshot("alpha-first");
    let identity = base.identity().identity_digest;
    let document = json!({
        "format": "agentflow.user-harness.experimental", "id": "root-proposal-output", "version": "1.0.0",
        "root": "proposal",
        "nodes": [
            {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
            {"id": "next", "kind": "input", "name": "next", "value_type": "string"},
            {"id": "proposal", "kind": "context", "component": "mem-proposal", "behavior": "memory_propose",
             "prefix": format!("key=topic;scope=session:s1;identity={identity};next_version=2"), "version": "1.0.0"},
            {"id": "out", "kind": "output", "name": "proposal"}
        ],
        "edges": [
            {"from": "snap", "from_port": "out", "to": "proposal", "to_port": "context"},
            {"from": "next", "from_port": "out", "to": "proposal", "to_port": "in"},
            {"from": "proposal", "from_port": "out", "to": "out", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&document.to_string()).expect("assemble");
    let document =
        WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow");
    let report = run(
        &document,
        &snapshot_text(&base),
        "beta-first",
        "root-proposal-output",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let result = report
        .workflow_results
        .iter()
        .find(|result| result.name == "proposal")
        .expect("formal workflow output");
    let text = result.value.as_deref().expect("proposal value");
    assert!(text.starts_with("AFPROP1\n"));
    assert_eq!(result.replay_value.as_deref(), Some(text));
    let output = report
        .outputs
        .iter()
        .find(|output| output.node_id == "proposal")
        .expect("bound output");
    let bound = bind_proposal_output(&report, output).expect("bind legal formal output");
    assert_eq!(bound.source_run.as_deref(), Some("root-proposal-output"));
}
