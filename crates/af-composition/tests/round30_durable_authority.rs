//! Round30 authoritative durable commit & semantic recovery: targeted
//! acceptance for the full interpretable fact records, the per-turn
//! authoritative commit boundary, commit-blocked run retention, store path
//! authority, runtime effect authority, the framed canonical encodings, the
//! strict reopen verification and the in-process checkpoint+tail evidence.
//!
//! Every run goes through the existing compiler → admission → RunDriver →
//! reference reducer path. Real file I/O is confined to gitignored `target/`
//! sandboxes. Zero real providers, zero real MCP calls, no network.
//!
//! Explicit non-claims under test: observed local persistence is not
//! power-loss durability; cross-process execution restore stays BLOCKED;
//! cross-process semantic replay stays BLOCKED (no frozen payload AFIDL and
//! the existing bundle admission refuses the upgraded marker); reopening a
//! store never re-executes business logic.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use af_composition::{
    CompileWorld, OwnerCompletion, RunRepository, SessionManager, WorkflowDocument,
    durable_run::{
        DURABLE_FORMAT_AUTHORITATIVE, DURABLE_FORMAT_REFERENCE_ONLY, DurableCheckpointBindingV2,
        DurableFullTurnFact, DurableJournalEnvelopeMaterial, DurableRunBinding, DurableRunStore,
        FACT_KIND_CHECKPOINT_V2, FACT_KIND_RUN_BINDING, FACT_KIND_STORE_FORMAT,
        FACT_KIND_TURN_FULL, bytes_digest_hex, frame_part, parse_frame_parts,
        parse_framed_material, parse_full_turn_fact, verify_recovered_facts,
    },
    execute::{
        DeferredOutcome, InvocationHandler, InvocationImplementation, InvocationReply,
        InvocationRequest, PollOutcome,
    },
};
use serde_json::json;

const SANDBOX_BASE: &str = "target/r30-durable-authority-tests";

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("workflow file");
    WorkflowDocument::parse(&text).expect("parse")
}

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox created");
    root
}

fn binding_with_inputs(run_id: &str, inputs: &BTreeMap<String, String>) -> DurableRunBinding {
    let document = load("workflow-output");
    let world = CompileWorld::load().expect("world");
    let admission = af_composition::inspect_document(&world, &document).expect("admission");
    DurableRunBinding {
        run_id: run_id.to_owned(),
        plan_digest_hex: admission.plan_digest_hex().to_owned(),
        ir_digest_hex: admission.ir_digest_hex().to_owned(),
        lock_graph_digest_hex: admission.lock_graph_digest_hex().to_owned(),
        reducer_revision: admission.reducer_revision().to_owned(),
        semantics_version: admission.semantics_version().to_owned(),
        workflow: "workflow-output".to_owned(),
        max_task_attempts: admission.max_task_attempts(),
        component_contract_pins: admission.component_contract_pins().to_vec(),
        resolution_snapshot: admission.resolution_snapshot().to_owned(),
        invocation_policy_digest: admission.invocation_policy_digest().to_owned(),
        inputs_digest_hex: DurableRunBinding::inputs_digest(inputs),
    }
}

/// A deferred handler: every attempt parks as Pending, the adapter seal is
/// explicit, and the completion is released only through an explicit owner
/// delivery (deterministic-test source). No real provider, no real MCP.
struct DeferredHandler {
    adapter_id: String,
    implementation_digest: String,
    reply: Option<InvocationReply>,
}

impl InvocationHandler for DeferredHandler {
    fn complete(&mut self, _request: &InvocationRequest) -> InvocationReply {
        self.reply.take().unwrap_or(InvocationReply::Succeeded {
            output: "deferred-ok".to_owned(),
        })
    }

    fn submit(&mut self, _request: &InvocationRequest) -> DeferredOutcome {
        DeferredOutcome::Pending {
            deadline_turns: Some(16),
        }
    }

    fn poll(&mut self, _request: &InvocationRequest) -> PollOutcome {
        match self.reply.take() {
            Some(reply) => PollOutcome::Delivered(reply),
            None => PollOutcome::StillPending,
        }
    }

    fn has_pending_dispatches(&self) -> bool {
        true
    }

    fn implementation(&self, _request: &InvocationRequest) -> InvocationImplementation {
        InvocationImplementation {
            adapter_id: self.adapter_id.clone(),
            implementation_digest: self.implementation_digest.clone(),
            profile_digest: None,
        }
    }

    fn accepts_owner_source(&self, _source: af_composition::OwnerCompletionSource) -> bool {
        true
    }
}

/// 1.: a repository run produces an authoritative Round30 store (format fact
/// first, full framed turn facts); a store opened directly without the
/// format fact stays REFERENCE_ONLY and is refused full-fact appends.
#[test]
fn r30_store_format_fact_and_reference_only_views() {
    let root = sandbox("format");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let document = load("workflow-output");
    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("r30-format"))
        .expect("prepare");
    repo.start_run(&prepared.run_id).expect("start");
    let status = repo.durable_status(&prepared.run_id).expect("status");
    assert_eq!(status.format, DURABLE_FORMAT_AUTHORITATIVE);
    assert!(status.authoritative);
    assert!(!status.reference_only);
    let facts = repo.durable_facts(&prepared.run_id).expect("facts");
    assert_eq!(
        facts[0].fact_kind, FACT_KIND_STORE_FORMAT,
        "format fact first"
    );
    let (marker, fields) = parse_framed_material(&facts[0].material).expect("format fact parses");
    assert_eq!(marker, "r30format");
    assert_eq!(fields[1], format!("af-r29-store-{}", prepared.run_id));

    // A directly opened store without the format fact is REFERENCE_ONLY.
    let legacy_root = sandbox("format-legacy");
    let legacy_binding = binding_with_inputs("r30-format-legacy", &inputs(&[]));
    let mut legacy = DurableRunStore::open(&legacy_root, &legacy_binding).expect("open");
    legacy.record_binding().expect("binding");
    assert!(!legacy.authoritative());
    let legacy_status = legacy.status();
    assert_eq!(legacy_status.format, DURABLE_FORMAT_REFERENCE_ONLY);
    assert!(legacy_status.reference_only);
    assert!(
        legacy_status
            .blocks
            .iter()
            .any(|block| block.code == "REFERENCE_ONLY_HISTORY")
    );
    // It cannot adopt the authoritative format retroactively and cannot
    // carry full turn facts.
    let error = legacy
        .ensure_store_format()
        .expect_err("legacy store stays reference-only");
    assert_eq!(error.code(), "durable_fact_continuity_rejected");
    let view = DurableRunStore::open_view(&legacy_root, &legacy_binding).expect("view");
    assert_eq!(view.status().format, DURABLE_FORMAT_REFERENCE_ONLY);
}

/// 2.: full turn facts carry the complete interpretable content — every
/// envelope with its payload material (digest recomputes), decision
/// identities and outbox command identities — never a summary.
#[test]
fn r30_full_turn_fact_carries_envelope_payloads_decisions_and_commands() {
    let root = sandbox("full-facts");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let path = format!(
        "{}/examples/dynamic-select.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let document =
        WorkflowDocument::parse(&std::fs::read_to_string(path).expect("select")).expect("parse");
    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "2")]), Some("r30-full"))
        .expect("prepare");
    let handle = repo.start_run(&prepared.run_id).expect("select run");
    assert_eq!(handle.status, "terminal");
    let report = repo.report(&prepared.run_id).expect("report");
    let facts = repo.durable_facts(&prepared.run_id).expect("facts");
    let turn_facts = facts
        .iter()
        .filter(|fact| fact.fact_kind == FACT_KIND_TURN_FULL)
        .collect::<Vec<_>>();
    assert_eq!(turn_facts.len() as u64, report.turns, "every turn mirrored");
    // Parse every full fact and verify the content integrity end to end.
    let mut max_commands = 0usize;
    for fact in &turn_facts {
        let parsed = parse_full_turn_fact(&fact.material).expect("full fact parses");
        for envelope in &parsed.envelopes {
            let recomputed =
                af_durability::journal::internal_sha2(envelope.payload_material.as_bytes());
            assert_eq!(
                bytes_digest_hex(&recomputed),
                envelope.payload_digest_hex,
                "payload digest recomputes from carried material (seq {})",
                envelope.journal_seq
            );
        }
        for (seq, _key) in &parsed.decisions {
            assert!(
                parsed
                    .envelopes
                    .iter()
                    .any(|envelope| envelope.journal_seq == *seq),
                "decision seq {seq} is among the turn envelopes"
            );
        }
        max_commands = max_commands.max(parsed.commands.len());
        for command in &parsed.commands {
            assert_eq!(command.command_id_hex.len(), 64, "derived command id hex");
        }
    }
    // The select workflow commits decisions; at least one turn carries them.
    let decisions_total: usize = turn_facts
        .iter()
        .map(|fact| {
            parse_full_turn_fact(&fact.material)
                .expect("parse")
                .decisions
                .len()
        })
        .sum();
    assert!(decisions_total >= 1, "select decisions are mirrored");
    // At least one envelope per turn beyond the bootstrap (RunStarted).
    let bootstrap = parse_full_turn_fact(&turn_facts[0].material).expect("bootstrap");
    assert!(!bootstrap.envelopes.is_empty());
    let _ = max_commands;
}

/// 3.: the separator-ambiguity counterexamples are structurally impossible —
/// different field splits never produce the same framed material or digest.
#[test]
fn r30_framed_material_separator_counterexamples() {
    // Inputs: `a = "x|b=y"` versus `{"a": "x", "b": "y"}` — the Round29
    // `key=value|` join collided; the framed encoding must not.
    let single = BTreeMap::from([("a".to_owned(), "x|b=y".to_owned())]);
    let split = BTreeMap::from([
        ("a".to_owned(), "x".to_owned()),
        ("b".to_owned(), "y".to_owned()),
    ]);
    let single_digest = DurableRunBinding::inputs_digest(&single);
    let split_digest = DurableRunBinding::inputs_digest(&split);
    assert_ne!(single_digest, split_digest, "the collision is fixed");

    // Framing round-trips arbitrary separator-laden values.
    let material = [
        "x|b=y".to_owned(),
        "a:b;c".to_owned(),
        "12:34".to_owned(),
        String::new(),
        "trailing|".to_owned(),
    ]
    .iter()
    .map(|value| frame_part(value))
    .collect::<String>();
    let parsed = parse_frame_parts(&material).expect("frames parse");
    assert_eq!(parsed.len(), 5);
    assert_eq!(parsed[0], "x|b=y");
    assert_eq!(parsed[4], "trailing|");
    assert!(parse_frame_parts("not-a-frame").is_none());
    assert!(parse_frame_parts("999:short").is_none());
    // Two bindings that differ only inside separator-laden fields differ.
    let mut left = binding_with_inputs("r30-frames", &single);
    let mut right = binding_with_inputs("r30-frames", &split);
    assert_ne!(left.canonical_material(), right.canonical_material());
    left.inputs_digest_hex = single_digest;
    right.inputs_digest_hex = split_digest;
    assert_ne!(left.canonical_material(), right.canonical_material());
}

/// 4.: strict reopen verification is sequential — gaps, repeats, out-of-order
/// ordinals, foreign kinds and digest failures are refused (never skipped,
/// never `max()` shortcuts).
#[test]
fn r30_reopen_strict_continuity_rejects_gaps_and_foreign_facts() {
    let run_id = "r30-continuity";
    let binding_fact = || {
        let mut binding = binding_with_inputs(run_id, &base_empty_inputs());
        binding.run_id = run_id.to_owned();
        af_composition::durable_run::RecoveredFact {
            stream_seq: 0,
            fact_kind: FACT_KIND_RUN_BINDING.to_owned(),
            identity: format!("r29/{run_id}/binding"),
            material: binding.canonical_material(),
            record_digest_hex: "ee".repeat(32),
        }
    };
    let fact = |turn_no: u64| af_composition::durable_run::RecoveredFact {
        stream_seq: turn_no,
        fact_kind: FACT_KIND_TURN_FULL.to_owned(),
        identity: format!("r30/{run_id}/turn/{turn_no}"),
        material: DurableFullTurnFact {
            turn_no,
            epoch: 0,
            commit_digest_hex: "aa".repeat(32),
            external_seq: None,
            processed_seq: 0,
            projection_digest_hex: "bb".repeat(32),
            envelopes: Vec::new(),
            decisions: Vec::new(),
            commands: Vec::new(),
        }
        .canonical_material(),
        record_digest_hex: "cc".repeat(32),
    };
    let format = af_composition::durable_run::RecoveredFact {
        stream_seq: 0,
        fact_kind: FACT_KIND_STORE_FORMAT.to_owned(),
        identity: format!("r30/{run_id}/format"),
        material: af_composition::durable_run::DurableStoreFormatFact::for_run(run_id)
            .canonical_material(),
        record_digest_hex: "dd".repeat(32),
    };
    // 1, 2, 3 verifies.
    let audit = verify_recovered_facts(
        run_id,
        &[format.clone(), binding_fact(), fact(1), fact(2), fact(3)],
    )
    .expect("contiguous facts verify");
    assert!(audit.authoritative);
    assert_eq!(audit.mirrored_turns, 3);
    // A gap (1, 3) is refused — a max() shortcut would pass here.
    let error = verify_recovered_facts(run_id, &[format.clone(), binding_fact(), fact(1), fact(3)])
        .expect_err("gap refused");
    assert!(
        error.detail().contains("expected turn 2"),
        "{}",
        error.detail()
    );
    // An out-of-order stream is refused.
    let error = verify_recovered_facts(run_id, &[format.clone(), binding_fact(), fact(2), fact(1)])
        .expect_err("out-of-order refused");
    assert!(error.detail().contains("expected turn 1"));
    // A repeated ordinal is refused.
    let error = verify_recovered_facts(run_id, &[format.clone(), binding_fact(), fact(1), fact(1)])
        .expect_err("repeat refused");
    assert!(error.detail().contains("expected turn 2"));
    // A format fact that is not first is refused.
    let error = verify_recovered_facts(run_id, &[fact(1), format.clone(), binding_fact()])
        .expect_err("format fact must be first");
    assert!(
        error
            .detail()
            .contains("full turn fact in a store without a format fact")
    );
    // A format fact binding a different store identity is refused.
    let mut foreign_format = format.clone();
    foreign_format.material = af_composition::durable_run::DurableStoreFormatFact {
        format_version: 1,
        store_identity: "af-r29-store-other-run".to_owned(),
    }
    .canonical_material();
    let error = verify_recovered_facts(run_id, &[foreign_format, binding_fact(), fact(1)])
        .expect_err("foreign store identity refused");
    assert!(error.detail().contains("different store identity"));
    // A legacy turn fact inside an authoritative store is refused.
    let mut legacy = fact(1);
    legacy.fact_kind = "r29.turn_commit".to_owned();
    legacy.material = "turn|1|aa|none||1||bb".replace("aa", &"aa".repeat(16));
    let error = verify_recovered_facts(run_id, &[format.clone(), binding_fact(), legacy])
        .expect_err("legacy turn fact in an authoritative store refused");
    assert!(error.detail().contains("legacy turn fact"));
    // A foreign narrative kind is refused outright.
    let mut foreign = fact(1);
    foreign.fact_kind = "someone.elses.fact".to_owned();
    let error = verify_recovered_facts(run_id, &[format.clone(), binding_fact(), foreign])
        .expect_err("foreign kind refused");
    assert!(error.detail().contains("unverified fact kind"));
}

/// 5.: reopen verifies payload digests from the carried material and the
/// checkpoint bindings against the verified turns — a forged checkpoint or a
/// tampered payload digest is refused.
#[test]
fn r30_reopen_verifies_payload_digests_and_checkpoint_bindings() {
    let root = sandbox("reopen-verify");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let document = load("workflow-output");
    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("r30-reopen"))
        .expect("prepare");
    repo.start_run(&prepared.run_id).expect("start");
    let report = repo.report(&prepared.run_id).expect("report");
    let facts = repo.durable_facts(&prepared.run_id).expect("facts");

    // Full audit passes on the real stream.
    let audit = verify_recovered_facts(&prepared.run_id, &facts).expect("real stream verifies");
    assert_eq!(audit.mirrored_turns, report.turns);
    assert!(audit.binding_present);
    assert!(audit.checkpoint_count >= 1);

    // Checkpoint binding: binds run/epoch/turn/cursor/anchor/projection and
    // the anchored projection equals the live terminal projection.
    let checkpoint = facts
        .iter()
        .find(|fact| fact.fact_kind == FACT_KIND_CHECKPOINT_V2)
        .expect("terminal run mirrors a v2 checkpoint binding");
    let parsed = af_composition::durable_run::parse_checkpoint_v2(&checkpoint.material)
        .expect("checkpoint parses");
    assert_eq!(parsed.run_id, prepared.run_id);
    assert_eq!(parsed.journal_cursor, audit.journal_cursor);
    assert!(
        parsed.turn_no >= 1 && parsed.turn_no <= audit.mirrored_turns,
        "checkpoint anchors a verified turn"
    );
    assert_eq!(
        parsed.state_projection_digest_hex, report.live_projection_hex,
        "checkpoint projection equals the live projection"
    );
    assert_eq!(
        parsed.reducer_revision,
        audit_binding_revision(&repo, &prepared.run_id)
    );

    // A forged checkpoint whose projection claims a state no verified turn
    // produced is refused by the strict audit.
    let mut forged_facts = facts.clone();
    let forged_binding = DurableCheckpointBindingV2 {
        run_id: prepared.run_id.clone(),
        epoch: 0,
        turn_no: 1,
        journal_cursor: parsed.journal_cursor,
        journal_anchor_hex: parsed.journal_anchor_hex.clone(),
        plan_ir_digest_hex: parsed.plan_ir_digest_hex.clone(),
        reducer_revision: parsed.reducer_revision.clone(),
        semantics_version: parsed.semantics_version.clone(),
        max_task_attempts: parsed.max_task_attempts,
        state_projection_digest_hex: "ee".repeat(32),
    };
    forged_facts.push(af_composition::durable_run::RecoveredFact {
        stream_seq: u64::try_from(forged_facts.len()).unwrap_or(0) + 1,
        fact_kind: FACT_KIND_CHECKPOINT_V2.to_owned(),
        identity: forged_binding.identity(),
        material: forged_binding.canonical_material(),
        record_digest_hex: "ff".repeat(32),
    });
    let error = verify_recovered_facts(&prepared.run_id, &forged_facts)
        .expect_err("forged checkpoint projection refused");
    assert!(
        error
            .detail()
            .contains("does not match the verified turn state")
    );

    // A tampered payload digest inside a turn fact is refused on reopen.
    let tampered_source = facts
        .iter()
        .find(|fact| fact.fact_kind == FACT_KIND_TURN_FULL)
        .expect("turn fact exists");
    let mut tampered = parse_full_turn_fact(&tampered_source.material).expect("turn parses");
    let tampered_identity = tampered_source.identity.clone();
    if let Some(envelope) = tampered.envelopes.first_mut() {
        envelope.payload_digest_hex = "00".repeat(32);
    }
    let error = verify_recovered_facts(
        &prepared.run_id,
        &facts[..2]
            .iter()
            .cloned()
            .chain(std::iter::once(
                af_composition::durable_run::RecoveredFact {
                    stream_seq: 3,
                    fact_kind: FACT_KIND_TURN_FULL.to_owned(),
                    identity: tampered_identity,
                    material: tampered.canonical_material(),
                    record_digest_hex: "11".repeat(32),
                },
            ))
            .collect::<Vec<_>>(),
    )
    .expect_err("tampered payload digest refused");
    assert!(error.detail().contains("payload digest does not recompute"));
}

fn audit_binding_revision(repo: &RunRepository, run_id: &str) -> String {
    repo.admission_snapshot(run_id)
        .expect("snapshot")
        .reducer_revision
}

/// 6.: the per-turn authoritative commit boundary — every turn's durable
/// fact lands before the next turn's business execution; runtime dispatch
/// and receipt facts derive from the real pending/completion evidence with
/// the full adapter seal and the causative outbox command.
#[test]
fn r30_authoritative_per_turn_commit_and_runtime_effect_facts() {
    let root = sandbox("per-turn");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let document = load("retry-handle-exhaust");
    let prepared = repo
        .prepare_run(
            &document,
            &inputs(&[("topic", "storm")]),
            Some("r30-per-turn"),
        )
        .expect("prepare");
    repo.start_driver_with_handler(
        &prepared.run_id,
        Box::new(DeferredHandler {
            adapter_id: "r30-fixture-adapter".to_owned(),
            implementation_digest: "ab".repeat(32),
            reply: None,
        }),
    )
    .expect("start driver");

    // Drive one turn at a time: after every advance the durable mirror
    // exactly equals the committed turns (the authoritative commit boundary),
    // until the first attempt is dispatched and pending.
    let mut pending = Vec::new();
    for _ in 0..8 {
        let view = repo.advance_run(&prepared.run_id, 1).expect("advance 1");
        let status = repo.durable_status(&prepared.run_id).expect("status");
        let report_turns = turns_of(&repo, &prepared.run_id);
        assert_eq!(
            status.mirrored_turns, report_turns,
            "durable mirror never lags the committed turns after an advance returns"
        );
        pending = repo.pending_effects(&prepared.run_id).expect("pending");
        if pending.len() == 1 {
            break;
        }
        assert_eq!(view.turns_driven, 1);
    }
    assert_eq!(pending.len(), 1, "one deferred attempt is pending");
    let facts = repo.durable_facts(&prepared.run_id).expect("facts");
    let dispatch_facts = facts
        .iter()
        .filter(|fact| fact.fact_kind == "r30.effect_dispatch")
        .count();
    assert_eq!(dispatch_facts, 1, "the real dispatch is durable");
    let dispatch = parse_runtime_effect(
        facts
            .iter()
            .find(|fact| fact.fact_kind == "r30.effect_dispatch")
            .expect("dispatch fact")
            .material
            .as_str(),
    );
    assert_eq!(dispatch.occurrence, pending[0].occurrence);
    assert_eq!(dispatch.attempt, pending[0].attempt);
    assert_eq!(dispatch.request_digest_hex, pending[0].request_digest);
    assert_eq!(dispatch.adapter_id, "r30-fixture-adapter");
    assert_eq!(dispatch.implementation_digest, "ab".repeat(32));
    assert_eq!(dispatch.outcome, "PENDING");
    assert_eq!(
        dispatch.outbox_command_hex.len(),
        64,
        "outbox command bound"
    );
    let expected_command = af_durability::CommandId::derive(
        &af_durability::RunIdentity {
            run_id: prepared.run_id.clone(),
            epoch: af_durability::ExecutionEpoch(0),
        },
        &af_durability::CommandSlotKey(format!(
            "{}/attempt.{}",
            pending[0].occurrence, pending[0].attempt
        )),
    )
    .hex();
    assert_eq!(
        dispatch.outbox_command_hex, expected_command,
        "the bound command is the causative ScheduleTaskAttempt"
    );

    // Deliver the completion through the checked owner contract, advance one
    // turn: the receipt fact binds the same identity with the real outcome.
    let receipt = repo
        .deliver_effect_completion_checked(
            &prepared.run_id,
            &pending[0].invocation_id,
            &pending[0].request_digest,
            &pending[0].completion_token,
            OwnerCompletion::test(Some("completed-output".to_owned()), None),
        )
        .expect("delivery call");
    assert!(
        matches!(receipt, af_composition::CompletionReceipt::Queued),
        "the checked delivery must be queued, got {receipt:?}"
    );
    repo.advance_run(&prepared.run_id, 4)
        .expect("advance to close");
    let facts = repo.durable_facts(&prepared.run_id).expect("facts");
    let receipts = facts
        .iter()
        .filter(|fact| fact.fact_kind == "r30.effect_receipt")
        .count();
    assert_eq!(receipts, 1, "exactly one real receipt fact");
    let receipt = parse_runtime_effect(
        facts
            .iter()
            .find(|fact| fact.fact_kind == "r30.effect_receipt")
            .expect("receipt fact")
            .material
            .as_str(),
    );
    assert_eq!(receipt.invocation_id, dispatch.invocation_id);
    assert_eq!(receipt.occurrence, dispatch.occurrence);
    assert_eq!(receipt.attempt, dispatch.attempt);
    assert_eq!(receipt.request_digest_hex, dispatch.request_digest_hex);
    assert_eq!(receipt.outcome, "SUCCEEDED");
    // The dispatch fact was never duplicated and never rewritten.
    let dispatch_facts = facts
        .iter()
        .filter(|fact| fact.fact_kind == "r30.effect_dispatch")
        .count();
    assert_eq!(dispatch_facts, 1);
    let dispatch_after = parse_runtime_effect(
        facts
            .iter()
            .find(|fact| fact.fact_kind == "r30.effect_dispatch")
            .expect("dispatch fact")
            .material
            .as_str(),
    );
    assert_eq!(dispatch_after.outcome, "PENDING", "dispatch stays PENDING");

    // Drive to terminal; every turn stays mirrored.
    if repo.status_of(&prepared.run_id).expect("status") == "running" {
        repo.advance_run(&prepared.run_id, 64)
            .expect("advance rest");
    }
    assert_eq!(
        repo.status_of(&prepared.run_id).expect("status"),
        "terminal"
    );
    let status = repo.durable_status(&prepared.run_id).expect("status");
    let report = repo.report(&prepared.run_id).expect("report");
    assert_eq!(status.mirrored_turns, report.turns);
    let audit = verify_recovered_facts(
        &prepared.run_id,
        &repo.durable_facts(&prepared.run_id).expect("facts"),
    )
    .expect("stream verifies after the full run");
    assert_eq!(audit.mirrored_turns, report.turns);
}

/// 7.: a real durable commit failure at the repository boundary — a second
/// writer advances the disk head, the repository's mirror is refused by the
/// disk-head CAS, and the run is retained as CommitBlocked: queryable,
/// identity and history kept, further advance refused, disk untouched.
#[test]
fn r30_commit_blocked_run_retained_queryable_and_refuses_advance() {
    let root = sandbox("blocked");
    let run_inputs = inputs(&[("topic", "tide")]);
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let document = load("workflow-output");
    let prepared = repo
        .prepare_run(&document, &run_inputs, Some("r30-blocked"))
        .expect("prepare");
    repo.start_driver(&prepared.run_id).expect("start driver");
    let live_status = repo.durable_status(&prepared.run_id).expect("status");

    // A second independent writer on the same sandbox commits the next turn
    // fact (a legitimately-shaped turn 2 with its own envelope).
    let binding = binding_with_inputs("r30-blocked", &run_inputs);
    let mut foreign = DurableRunStore::open(&root, &binding).expect("second writer");
    assert!(foreign.authoritative());
    let cursor = foreign.status().journal_cursor;
    let payload_material = format!("{:?}", vec!["foreign", "turn", "two"]);
    let payload_digest = bytes_digest_hex(&af_durability::journal::internal_sha2(
        payload_material.as_bytes(),
    ));
    let foreign_turn = DurableFullTurnFact {
        turn_no: 2,
        epoch: 0,
        commit_digest_hex: "77".repeat(32),
        external_seq: Some(cursor + 1),
        processed_seq: cursor + 1,
        projection_digest_hex: "88".repeat(32),
        envelopes: vec![DurableJournalEnvelopeMaterial {
            journal_seq: cursor + 1,
            event_type: "RunPauseRequested".to_owned(),
            event_key: "foreign/turn".to_owned(),
            event_id: format!("evt/r30-blocked/0/{}", cursor + 1),
            source: "platform".to_owned(),
            target: String::new(),
            dedupe_digest_hex: payload_digest.clone(),
            payload_digest_hex: payload_digest,
            payload_material,
        }],
        decisions: Vec::new(),
        commands: Vec::new(),
    };
    foreign
        .record_turn_full(&foreign_turn)
        .expect("foreign turn commits");
    let foreign_generation = foreign.status().generation;

    // The repository's handle is now stale: its next mirror is refused by
    // the authoritative disk-head CAS and the run becomes CommitBlocked.
    let error = repo
        .advance_run(&prepared.run_id, 1)
        .expect_err("the stale mirror must refuse");
    assert_eq!(
        error.code(),
        "durable_backend_refused",
        "{}",
        error.message()
    );
    // The run record is retained and queryable — never lost.
    assert_eq!(
        repo.status_of(&prepared.run_id).expect("status"),
        "commit_blocked"
    );
    let block = repo
        .commit_block_of(&prepared.run_id)
        .expect("block query")
        .expect("commit blocked carries a reason");
    assert!(block.0.starts_with("durable_backend"), "{}", block.0);
    assert_eq!(repo.list_runs().len(), 1);
    assert_eq!(repo.list_runs()[0].status, "commit_blocked");
    // The blocked handle's memory is unchanged (the refused write left no
    // trace there), and the DISK head is exactly the foreign commit: a fresh
    // read-only view sees it with no partial write from the refusal.
    let status = repo
        .durable_status(&prepared.run_id)
        .expect("blocked status readable");
    assert!(status.binding_verified);
    assert_eq!(
        status.generation, live_status.generation,
        "the stale handle's memory never advanced past its last verified head"
    );
    let disk_view_root = std::path::Path::new(SANDBOX_BASE).join("blocked");
    let disk_view = DurableRunStore::open_view(&disk_view_root, &binding)
        .expect("fresh read-only view of the disk head");
    assert_eq!(
        disk_view.status().generation,
        foreign_generation,
        "the disk head is the foreign commit; the refusal left no partial write"
    );
    // No further business execution is authorized.
    let error = repo
        .advance_run(&prepared.run_id, 1)
        .expect_err("a commit-blocked run refuses to advance");
    assert_eq!(error.code(), "run_not_running");
    assert!(
        error.message().contains("commit_blocked"),
        "{}",
        error.message()
    );
    let error = repo
        .pending_effects(&prepared.run_id)
        .expect_err("a commit-blocked run has no authorized pending effects");
    assert_eq!(error.code(), "run_not_running");
}

/// 8.: durable failures during start keep the run record — a corrupted
/// sandbox turns the run into CommitBlocked with the reason queryable,
/// instead of dropping the id.
#[test]
fn r30_start_failure_paths_keep_run_record() {
    let root = sandbox("start-fail");
    let run_inputs = inputs(&[("topic", "tide")]);
    // Pre-create a store for the run id, then corrupt its head snapshot so
    // the repository's durable open fails at start.
    let binding = binding_with_inputs("r30-startfail", &run_inputs);
    {
        let mut store = DurableRunStore::open(&root, &binding).expect("seed store");
        store.ensure_store_format().expect("format");
        store.record_binding().expect("binding");
    }
    let run_dir = root.join("r30-startfail");
    let head_generation = std::fs::read_dir(run_dir.join("generations"))
        .expect("generations dir")
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.strip_prefix("gen-")
                .and_then(|rest| rest.strip_suffix(".snap"))
                .and_then(|number| number.parse::<u64>().ok())
        })
        .max()
        .expect("head generation file present");
    let gen_path = run_dir
        .join("generations")
        .join(format!("gen-{head_generation}.snap"));
    let original = std::fs::read(&gen_path).expect("head generation file exists");
    std::fs::write(&gen_path, &original[..original.len() / 2]).expect("truncated head");

    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let document = load("workflow-output");
    let prepared = repo
        .prepare_run(&document, &run_inputs, Some("r30-startfail"))
        .expect("prepare");
    let error = repo
        .start_driver(&prepared.run_id)
        .expect_err("the corrupted store must refuse the start");
    assert_eq!(
        error.code(),
        "durable_backend_refused",
        "{}",
        error.message()
    );
    // The run identity and its admission history are retained, queryable,
    // and clearly blocked.
    assert_eq!(
        repo.status_of(&prepared.run_id).expect("status"),
        "commit_blocked"
    );
    let block = repo
        .commit_block_of(&prepared.run_id)
        .expect("query")
        .expect("reason recorded");
    assert!(block.0.starts_with("durable_backend"));
    assert_eq!(repo.list_runs().len(), 1);
    assert_eq!(repo.list_runs()[0].status, "commit_blocked");
    let snapshot = repo
        .admission_snapshot(&prepared.run_id)
        .expect("snapshot kept");
    assert!(!snapshot.plan_digest_hex.is_empty());
    // Refuses to advance.
    let error = repo
        .advance_run(&prepared.run_id, 1)
        .expect_err("blocked run refuses advance");
    assert_eq!(error.code(), "run_not_running");
}

/// 9.: store path and access authority — illegal run ids are rejected, a
/// symlinked sandbox that escapes the approved root is refused, and the
/// session RPC cannot select an arbitrary durable root.
#[test]
fn r30_run_identity_and_root_authority() {
    let root = sandbox("authority");
    let base_inputs = inputs(&[]);
    // Illegal run ids: empty, dot forms, separators, control characters.
    for illegal in ["", ".", "..", "a/b", "a\\b", "a\nb"] {
        let mut forged = binding_with_inputs("placeholder", &base_inputs);
        forged.run_id = illegal.to_owned();
        let error = DurableRunStore::open(&root, &forged).expect_err("illegal run id rejected");
        assert_eq!(error.code(), "durable_run_identity_rejected", "{illegal:?}");
        let error = DurableRunStore::open_view_from_store(&root, illegal)
            .expect_err("illegal run id rejected on the view path");
        assert_eq!(error.code(), "durable_run_identity_rejected", "{illegal:?}");
    }

    // Symlink escape: the run directory resolves outside the approved root.
    let outside = sandbox("authority-outside-target");
    let outside_absolute = std::fs::canonicalize(&outside).expect("outside canonical");
    let escape_root = root.join("escape");
    std::fs::create_dir_all(&escape_root).expect("escape root");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside_absolute, escape_root.join("esc-run"))
        .expect("symlink created");
    let forged = binding_with_inputs("esc-run", &base_inputs);
    #[cfg(unix)]
    {
        let error =
            DurableRunStore::open(&escape_root, &forged).expect_err("symlink escape refused");
        assert!(
            error.detail().contains("symlink escape refused"),
            "{}",
            error.detail()
        );
        let error = DurableRunStore::open_view_from_store(&escape_root, "esc-run")
            .expect_err("symlink escape refused on the view path");
        assert!(error.detail().contains("symlink escape refused"));
        // A broken symlink at the run path is refused as an identity error,
        // never turned into a mkdir target.
        let broken = escape_root.join("broken-run");
        #[cfg(unix)]
        std::os::unix::fs::symlink("/definitely/absent/r30-target", &broken)
            .expect("broken symlink created");
        let error = DurableRunStore::open_view_from_store(&escape_root, "broken-run")
            .expect_err("broken symlink refused");
        assert_eq!(error.code(), "durable_run_identity_rejected");
    }

    // Session RPC: a caller-supplied root is refused; the sandbox stays on
    // the governance-approved directory.
    let mut manager = SessionManager::load().expect("manager");
    let create = manager.dispatch(
        &json!({"request_id": "s", "op": "session.create", "params": {"session_id": "r30"}}),
    );
    assert_eq!(create["ok"], json!(true), "{create}");
    let refused = manager.dispatch(&json!({
        "request_id": "r",
        "op": "run.durable.enable",
        "params": {"session_id": "r30", "root": "/tmp/attacker-chosen-root"}
    }));
    assert_eq!(refused["ok"], json!(false));
    assert_eq!(refused["error"]["code"], json!("durable_root_not_approved"));
    let enabled = manager.dispatch(&json!({
        "request_id": "e",
        "op": "run.durable.enable",
        "params": {"session_id": "r30"}
    }));
    assert_eq!(enabled["ok"], json!(true), "{enabled}");
    assert!(
        enabled["data"]["root"]
            .as_str()
            .expect("root")
            .contains("agentflow-durable-studio-r30")
    );
    // Illegal run ids are refused on every durable read path.
    for op in ["run.durable", "run.durable.facts", "run.durable.view"] {
        let refused = manager.dispatch(&json!({
            "request_id": "v",
            "op": op,
            "params": {"session_id": "r30", "run_id": "../escape"}
        }));
        assert_eq!(refused["ok"], json!(false), "{op}");
        assert_eq!(
            refused["error"]["code"],
            json!("durable_run_identity_rejected"),
            "{op}"
        );
    }
}

/// 10.: the experimental resource ledger keeps its fail-closed rules under
/// the checked arithmetic: duplicate grants are refused, reopen never
/// refreshes quota, and an overflow-sized batch is refused instead of
/// wrapping.
#[test]
fn r30_ledger_overflow_and_duplicate_grant_rules() {
    use af_composition::durable_run::{
        DurableResourceEntry, RESOURCE_KIND_BATCH, RESOURCE_KIND_GRANT, RESOURCE_KIND_RESERVATION,
        RESOURCE_KIND_SETTLEMENT,
    };
    let entry =
        |kind: &str, ledger: &str, reference: Option<&str>, units: u64| DurableResourceEntry {
            kind: kind.to_owned(),
            ledger_id: ledger.to_owned(),
            reference: reference.map(str::to_owned),
            units,
            scope: "r30-ledger".to_owned(),
        };
    let root = sandbox("ledger");
    let binding = binding_with_inputs("r30-ledger", &base_empty_inputs());
    let mut store = DurableRunStore::open(&root, &binding).expect("open");
    // Without the format fact this stays a reference-only experimental
    // ledger; the ledger rules themselves are store-bound and identical.
    store.record_binding().expect("binding");
    store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-x", None, 2))
        .expect("grant");
    let error = store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-x", None, 2))
        .expect_err("duplicate grant refused");
    assert_eq!(error.static_code(), "durable_ledger_refused");
    // Overflow: a batch of u64::MAX units on the existing grant must be
    // refused by the checked accounting, never wrapped.
    store
        .record_resource(&entry(
            RESOURCE_KIND_BATCH,
            "batch-overflow",
            Some("grant-x"),
            u64::MAX,
        ))
        .expect_err("overflow batch refused");
    store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-x", None, 2))
        .expect("reservation exactly once");
    drop(store);
    let mut store = DurableRunStore::open(&root, &binding).expect("reopen");
    let error = store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-x", None, 1))
        .expect_err("reopen never refreshes quota");
    assert_eq!(error.static_code(), "durable_ledger_refused");
    // A settlement beyond the sent units stays refused.
    let error = store
        .record_resource(&entry(
            RESOURCE_KIND_SETTLEMENT,
            "grant-x",
            Some("r29/r30-ledger/resource/reservation/1"),
            1,
        ))
        .expect_err("settlement overdraw refused");
    assert_eq!(error.static_code(), "durable_ledger_refused");
}

/// 11.: checkpoint+tail reconstruction evidence — every mirrored checkpoint
/// binding anchors a verified turn, the in-process checkpoint+tail replay
/// matches full replay, and the cross-process semantic replay admission
/// stays BLOCKED.
#[test]
fn r30_checkpoint_tail_equivalence_from_mirrored_bindings() {
    let root = sandbox("checkpoint");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let document = load("workflow-output");
    let prepared = repo
        .prepare_run(
            &document,
            &inputs(&[("topic", "tide")]),
            Some("r30-checkpoint"),
        )
        .expect("prepare");
    repo.start_run(&prepared.run_id).expect("start");
    let report = repo.report(&prepared.run_id).expect("report");
    // In-process checkpoint+tail evidence from the existing recovery path.
    assert!(
        report.tail_replay_verified,
        "checkpoint tail matches full replay"
    );
    assert!(
        report.tail_checkpoints_checked >= 1,
        "multiple checkpoints compared"
    );
    assert!(report.tail_idempotent);
    let replay = repo.replay_recorded(&prepared.run_id).expect("replay");
    assert!(replay.matches);
    assert_eq!(replay.handler_calls, 0);

    // Every mirrored v2 binding anchors a verified cursor/turn and the final
    // binding's projection equals the live terminal projection.
    let facts = repo.durable_facts(&prepared.run_id).expect("facts");
    let audit = verify_recovered_facts(&prepared.run_id, &facts).expect("audit");
    let bindings = facts
        .iter()
        .filter(|fact| fact.fact_kind == FACT_KIND_CHECKPOINT_V2)
        .map(|fact| {
            af_composition::durable_run::parse_checkpoint_v2(&fact.material).expect("parses")
        })
        .collect::<Vec<_>>();
    assert_eq!(bindings.len(), audit.checkpoint_count);
    for binding in &bindings {
        assert!(binding.journal_cursor <= audit.journal_cursor);
        assert!(binding.turn_no >= 1 && binding.turn_no <= audit.mirrored_turns);
        assert_eq!(binding.run_id, prepared.run_id);
    }
    let last = bindings.last().expect("terminal binding exists");
    assert_eq!(last.state_projection_digest_hex, report.live_projection_hex);
    assert_eq!(last.reducer_revision, "reference-reducer-closure@4");

    // The cross-process semantic replay admission stays BLOCKED: the bundle
    // verifier refuses an upgraded marker (the existing formal gate).
    let bundle_text = repo.export_replay_bundle(&prepared.run_id).expect("bundle");
    let mut bundle: serde_json::Value = serde_json::from_str(&bundle_text).expect("bundle json");
    assert_eq!(
        bundle["semantic_replay"],
        json!("SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED")
    );
    bundle["semantic_replay"] = json!("SEMANTIC_REPLAY_CROSS_PROCESS_VERIFIED");
    let error =
        af_composition::verify_bundle(&CompileWorld::load().expect("world"), &bundle.to_string())
            .expect_err("upgraded semantic replay marker refused");
    assert_eq!(error.code(), "bundle_claim_rejected");
}

/// 12.: manual experiment effect records stay in their separate r29 identity
/// space and are never conflated with the runtime authority facts.
#[test]
fn r30_manual_effect_records_are_separated_from_runtime_authority() {
    use af_composition::durable_run::DurableEffectEntry;
    let root = sandbox("manual-vs-runtime");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let document = load("workflow-output");
    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), Some("r30-manual"))
        .expect("prepare");
    repo.start_run(&prepared.run_id).expect("start");
    // A manual record with the same invocation text a runtime fact would
    // carry lands in the r29 manual space, not the r30 runtime space.
    repo.record_durable_effect(
        &prepared.run_id,
        &DurableEffectEntry {
            phase: "dispatch".to_owned(),
            invocation_id: "inv-op1-1".to_owned(),
            attempt: 1,
            occurrence: "op1:".to_owned(),
            request_digest_hex: "ab".repeat(32),
            implementation: "echo-adapter@1".to_owned(),
            outcome: "PENDING".to_owned(),
        },
    )
    .expect("manual record");
    let facts = repo.durable_facts(&prepared.run_id).expect("facts");
    assert!(
        facts
            .iter()
            .any(|fact| fact.fact_kind == "r29.effect_dispatch"),
        "manual record in the r29 experiment space"
    );
    // Runtime receipts exist only for the run's real completed attempts and
    // stay in the r30 space the manual record can never reach.
    let report = repo.report(&prepared.run_id).expect("report");
    let completed = report
        .invocations
        .iter()
        .filter(|call| call.outcome == "succeeded")
        .count();
    let runtime_receipts = facts
        .iter()
        .filter(|fact| fact.fact_kind == "r30.effect_receipt")
        .count();
    assert_eq!(
        runtime_receipts, completed,
        "every runtime receipt corresponds to a real completed attempt"
    );
    assert!(
        facts
            .iter()
            .all(|fact| fact.fact_kind != "r30.effect_dispatch"),
        "a terminal simulator run has no still-pending dispatch facts"
    );
    let status = repo.durable_status(&prepared.run_id).expect("status");
    assert!(status.authoritative);
}

// -- helpers ---------------------------------------------------------------

fn base_empty_inputs() -> BTreeMap<String, String> {
    BTreeMap::new()
}

fn turns_of(repo: &RunRepository, run_id: &str) -> u64 {
    repo.list_runs()
        .iter()
        .find(|row| row.run_id == run_id)
        .and_then(|row| row.turns)
        .expect("run is started")
}

struct ParsedRuntimeEffect {
    invocation_id: String,
    occurrence: String,
    attempt: u32,
    request_digest_hex: String,
    adapter_id: String,
    implementation_digest: String,
    outbox_command_hex: String,
    outcome: String,
}

fn parse_runtime_effect(material: &str) -> ParsedRuntimeEffect {
    let (marker, fields) = parse_framed_material(material).expect("framed effect");
    assert_eq!(marker, "r30effect");
    assert_eq!(fields.len(), 14);
    ParsedRuntimeEffect {
        invocation_id: fields[1].clone(),
        occurrence: fields[2].clone(),
        attempt: fields[4].parse().expect("attempt"),
        request_digest_hex: fields[5].clone(),
        adapter_id: fields[6].clone(),
        implementation_digest: fields[7].clone(),
        outbox_command_hex: fields[10].clone(),
        outcome: fields[12].clone(),
    }
}
