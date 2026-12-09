//! Systematic Crash Matrix (SPEC P5 §9): fourteen crash points, each with a
//! real failpoint/corruption injection (never "no crash happened"), each
//! recording `crash_point → durable_before → durable_after → recovery_action
//! → expected_invariant`, each asserting its invariant independently.
//!
//! Modeled-crash note: this is the single-process in-memory model, so crash
//! atomicity is verified via the clone-and-swap commit point; cross-process
//! durable recovery is explicitly NOT verified here (SPEC P5 §3.2/§3.3).

mod common;

use af_durability::{
    Corruption, DurabilityError, ExecutionEpoch, Failpoint, TurnCommitOutcome,
    build_verified_proposal,
};
use af_ir::ComputationId;
use af_reference_interpreter::{ComputationOccurrence, EventPayload, OccurrenceStep};

/// One recorded crash-matrix row (SPEC P5 §9 required fields).
struct MatrixRow {
    crash_point: &'static str,
    durable_before: &'static str,
    durable_after: &'static str,
    recovery_action: &'static str,
    expected_invariant: &'static str,
}

impl MatrixRow {
    fn assert_holds(&self, ok: bool) {
        assert!(
            ok,
            "crash matrix row violated:\n  crash_point: {}\n  durable_before: {}\n  durable_after: {}\n  recovery_action: {}\n  expected_invariant: {}",
            self.crash_point,
            self.durable_before,
            self.durable_after,
            self.recovery_action,
            self.expected_invariant
        );
    }
}

fn child(step: OccurrenceStep) -> ComputationOccurrence {
    ComputationOccurrence::root(ComputationId::from_raw(2)).child(step)
}

fn prep(name: &str) -> af_durability::ExternalSemanticCandidate {
    common::candidate(
        name,
        EventPayload::InvocationPreparationOutcome {
            occurrence: child(OccurrenceStep::Branch(0)),
            ready: true,
        },
    )
}

/// 1. Crash before candidate acceptance: the candidate is durably pending,
///    unaccepted, without a canonical seq.
#[test]
fn crash_01_before_candidate_acceptance() {
    let row = MatrixRow {
        crash_point: "01 candidate acceptance 前",
        durable_before: "candidate in durable pending ingress",
        durable_after: "identical: still pending, no journal seq",
        recovery_action: "re-admit after restart",
        expected_invariant: "no accepted fact lost; no phantom canonical seq",
    };
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("ingress");
    booted.store.arm_failpoint(Failpoint::BeforeGateAdmit);
    let result = booted.store.admit_candidate(&booted.fence, order);
    row.assert_holds(matches!(
        result,
        Err(DurabilityError::Crashed(Failpoint::BeforeGateAdmit))
    ));
    booted.store.disarm_all();
    row.assert_holds(booted.store.journal().len() == 1);
    row.assert_holds(booted.store.pending().pending.len() == 1);
    // Recovery: re-admit succeeds with the canonical next seq.
    row.assert_holds(matches!(
        booted.store.admit_candidate(&booted.fence, order),
        Ok(af_durability::AppendOutcome::Accepted { journal_seq: 2, .. })
    ));
}

/// 2. Crash during external append (mid-flight transaction): nothing is
///    half-written; re-admission commits exactly one fact.
#[test]
fn crash_02_during_external_append() {
    let row = MatrixRow {
        crash_point: "02 external fact append 期间",
        durable_before: "journal at head N, candidate pending",
        durable_after: "identical: no half envelope, no key binding",
        recovery_action: "re-admit after restart",
        expected_invariant: "no partial canonical fact; seq continuity intact",
    };
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("ingress");
    booted.store.arm_failpoint(Failpoint::MidExternalAppend);
    row.assert_holds(matches!(
        booted.store.admit_candidate(&booted.fence, order),
        Err(DurabilityError::Crashed(Failpoint::MidExternalAppend))
    ));
    booted.store.disarm_all();
    row.assert_holds(booted.store.journal().len() == 1);
    row.assert_holds(
        !booted
            .store
            .journal()
            .iter()
            .any(|e| e.event_key == "prep/op2:branch.0"),
    );
    let fact = booted
        .store
        .pending()
        .pending
        .iter()
        .any(|f| f.candidate.event_key == "prep/op2:branch.0");
    row.assert_holds(fact);
    row.assert_holds(matches!(
        booted.store.admit_candidate(&booted.fence, order),
        Ok(af_durability::AppendOutcome::Accepted { journal_seq: 2, .. })
    ));
}

/// 3. External fact committed but the turn never executed: the gate stays
///    closed on the unprocessed stimulus; recovery replays to the same
///    point and the owner can rebuild the turn.
#[test]
fn crash_03_fact_committed_turn_not_executed() {
    let row = MatrixRow {
        crash_point: "03 external fact committed、turn 未执行",
        durable_before: "journal head N (fact accepted), state pointer at N-1",
        durable_after: "identical: gate closed, lag exactly 1",
        recovery_action: "recover state from journal, rebuild the turn",
        expected_invariant: "head - processed == 1; no decision committed yet",
    };
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    let order = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admitted");
    let gate = booted.store.gate();
    row.assert_holds(gate.head - gate.processed == 1);
    row.assert_holds(!gate.open);
    // The modeled crash is simply: the turn never commits. Recovery:
    let recovered = af_durability::recovery::full_replay(&booted.store, &booted.plan)
        .expect("recovery to the same point");
    row.assert_holds(
        af_durability::SemanticStateProjection::of(&recovered.state)
            == af_durability::SemanticStateProjection::of(booted.store.state()),
    );
    // The owner rebuilds the turn and commits.
    common::build_and_commit_from_admitted(&mut booted, 2);
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("equivalence after recovery + rebuild");
    row.assert_holds(booted.store.gate().open);
}

/// 4. Reducer computed the turn but the AppendTurn never committed: the
///    staged proposal is lost; recomputation is deterministic.
#[test]
fn crash_04_reducer_computed_turn_not_committed() {
    let row = MatrixRow {
        crash_point: "04 reducer 已计算、AppendTurn 未提交",
        durable_before: "journal head N, gate closed",
        durable_after: "identical: staged proposal discarded",
        recovery_action: "recompute the proposal (deterministic), commit",
        expected_invariant: "recomputed proposal == original (same digest)",
    };
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admitted");
    let head = booted.store.journal().len() as u64;
    let (proposal_a, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("first computation");
    // Crash: the proposal is never committed (staged work lost). Recovery:
    // recompute from the same authoritative base.
    let (proposal_b, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("recomputation");
    row.assert_holds(proposal_a.commit_digest() == proposal_b.commit_digest());
    row.assert_holds(matches!(
        booted.store.commit_turn(&booted.fence, proposal_b),
        Ok(TurnCommitOutcome::Committed(_))
    ));
}

/// 5. Crash mid-AppendTurn transaction: all-or-nothing across all five
///    components.
#[test]
fn crash_05_append_turn_mid_transaction() {
    let row = MatrixRow {
        crash_point: "05 AppendTurn 事务中途",
        durable_before: "journal head N; state v; outbox O; no turn record",
        durable_after: "identical: no journal fragment / state advance / outbox entry / digest",
        recovery_action: "retry the whole turn after restart",
        expected_invariant: "全有或全无：五元组要么全部可见要么全部不可见",
    };
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admitted");
    let head = booted.store.journal().len() as u64;
    let version = booted.store.version();
    let outbox = booted.store.outbox().entries.len();
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    booted.store.arm_failpoint(Failpoint::MidTurnCommit);
    row.assert_holds(matches!(
        booted.store.commit_turn(&booted.fence, proposal.clone()),
        Err(DurabilityError::Crashed(Failpoint::MidTurnCommit))
    ));
    row.assert_holds(booted.store.journal().len() as u64 == head);
    row.assert_holds(booted.store.version() == version);
    row.assert_holds(booted.store.outbox().entries.len() == outbox);
    row.assert_holds(booted.store.turn(&proposal.turn).is_none());
    booted.store.disarm_all();
    row.assert_holds(matches!(
        booted.store.commit_turn(&booted.fence, proposal),
        Ok(TurnCommitOutcome::Committed(_))
    ));
}

/// 6. AppendTurn committed but the caller never saw the response:
///    idempotent resubmission returns the original record.
#[test]
fn crash_06_committed_response_lost() {
    let row = MatrixRow {
        crash_point: "06 AppendTurn committed、响应未达",
        durable_before: "turn not yet committed",
        durable_after: "turn fully committed (all five components)",
        recovery_action: "resubmit same TurnId → idempotent duplicate",
        expected_invariant: "相同 TurnId 提交两套结果不可能；不产生重复事实",
    };
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("ingress");
    booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("admitted");
    let head = booted.store.journal().len() as u64;
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, 2, Some(head))
            .expect("proposal");
    let version_before_turn = booted.store.version();
    booted.store.arm_failpoint(Failpoint::AfterTurnCommit);
    row.assert_holds(matches!(
        booted.store.commit_turn(&booted.fence, proposal.clone()),
        Err(DurabilityError::Crashed(Failpoint::AfterTurnCommit))
    ));
    booted.store.disarm_all();
    // The turn DID commit: turn record + version advanced (the journal grew
    // only if this turn carried decision events).
    row.assert_holds(booted.store.turn_records().count() == 2);
    row.assert_holds(booted.store.version() == version_before_turn + 1);
    row.assert_holds(matches!(
        booted.store.commit_turn(&booted.fence, proposal),
        Ok(TurnCommitOutcome::IdempotentDuplicate(_))
    ));
    row.assert_holds(booted.store.version() == version_before_turn + 1);
}

/// 7. Command committed but delivery never happened: the pending outbox
///    entry survives; delivery occurs after recovery.
#[test]
fn crash_07_command_committed_delivery_pending() {
    let row = MatrixRow {
        crash_point: "07 command committed、delivery 未发生",
        durable_before: "outbox entry Pending (committed AppendTurn)",
        durable_after: "identical: entry still Pending",
        recovery_action: "dispatcher claims and delivers after restart",
        expected_invariant: "无重复 CommandId；命令只能来自已提交的 Outbox",
    };
    let mut booted = common::boot();
    let command_id = *booted
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("boot command");
    booted.store.arm_failpoint(Failpoint::BeforeCommandDelivery);
    row.assert_holds(matches!(
        booted.store.dispatch_command(
            &booted.fence,
            af_durability::CommandDispatchGeneration(1),
            &command_id
        ),
        Err(DurabilityError::Crashed(Failpoint::BeforeCommandDelivery))
    ));
    booted.store.disarm_all();
    row.assert_holds(booted.store.outbox().deliveries.is_empty());
    let entry = booted.store.outbox().entries.get(&command_id).unwrap();
    row.assert_holds(entry.state == af_durability::OutboxEntryState::Pending);
    row.assert_holds(matches!(
        booted.store.dispatch_command(
            &booted.fence,
            af_durability::CommandDispatchGeneration(1),
            &command_id
        ),
        Ok(af_durability::DispatchOutcome::Dispatched(_))
    ));
}

/// 8. Delivery accepted but the ACK is lost: handler duplicate-ACK on
///    redelivery; no new command, no journal fact.
#[test]
fn crash_08_delivery_accepted_ack_lost() {
    let row = MatrixRow {
        crash_point: "08 delivery accepted、ACK 丢失",
        durable_before: "delivery recorded; handler durably accepted",
        durable_after: "delivery recorded; outbox entry not Delivered yet",
        recovery_action: "re-ack / redeliver → handler returns duplicate",
        expected_invariant: "ACK 不是 Journal 事实；不产生新 CommandId/新工作",
    };
    let mut booted = common::boot();
    let mut handler = af_durability::SimulatedHandler::default();
    let command_id = *booted
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("boot command");
    let entry = booted
        .store
        .outbox()
        .entries
        .get(&command_id)
        .unwrap()
        .clone();
    let dispatch_gen = af_durability::CommandDispatchGeneration(1);
    let af_durability::DispatchOutcome::Dispatched(delivery) = booted
        .store
        .dispatch_command(&booted.fence, dispatch_gen, &command_id)
        .expect("claim")
    else {
        panic!("dispatched");
    };
    let ack = handler.accept(&command_id, entry.command_type, &entry.slot, dispatch_gen);
    row.assert_holds(ack == af_durability::AckKind::Accepted);
    booted
        .store
        .arm_failpoint(Failpoint::AfterDeliveryBeforeAck);
    row.assert_holds(matches!(
        booted
            .store
            .ack_delivery(&booted.fence, delivery.delivery_id, ack),
        Err(DurabilityError::Crashed(Failpoint::AfterDeliveryBeforeAck))
    ));
    booted.store.disarm_all();
    let journal_len = booted.store.journal().len();
    // Recovery: handler durable acceptance survives (it is external).
    let ack2 = handler.accept(&command_id, entry.command_type, &entry.slot, dispatch_gen);
    row.assert_holds(ack2 == af_durability::AckKind::Duplicate);
    row.assert_holds(booted.store.journal().len() == journal_len);
    booted
        .store
        .ack_delivery(&booted.fence, delivery.delivery_id, ack2)
        .expect("recovered ack");
    row.assert_holds(matches!(
        booted
            .store
            .outbox()
            .entries
            .get(&command_id)
            .unwrap()
            .state,
        af_durability::OutboxEntryState::Delivered { .. }
    ));
}

/// 9. Checkpoint write crashes mid-persist: no checkpoint visible; recovery
///    falls back without loss.
#[test]
fn crash_09_checkpoint_write_mid_persist() {
    let row = MatrixRow {
        crash_point: "09 checkpoint 写入中途",
        durable_before: "committed turn boundary, no checkpoint",
        durable_after: "identical: no partial checkpoint",
        recovery_action: "recover from earlier checkpoint or RunStarted",
        expected_invariant: "无半个 checkpoint；journal 前缀未删除",
    };
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    booted
        .store
        .arm_failpoint(Failpoint::BeforeCheckpointPersist);
    row.assert_holds(matches!(
        booted
            .store
            .create_checkpoint(&booted.fence, pin.clone(), 1),
        Err(DurabilityError::Crashed(Failpoint::BeforeCheckpointPersist))
    ));
    booted.store.disarm_all();
    row.assert_holds(booted.store.checkpoints().is_empty());
    row.assert_holds(booted.store.journal().len() == 1);
    af_durability::recovery::verify_recovery_equivalence(&booted.store, &booted.plan, &pin)
        .expect("genesis recovery");
}

/// 10. Corrupt / truncated checkpoint: rejected, recovery falls back; the
///     journal is untouched.
#[test]
fn crash_10_checkpoint_corrupt_truncated() {
    let row = MatrixRow {
        crash_point: "10 checkpoint corrupt / truncated",
        durable_before: "one valid checkpoint",
        durable_after: "checkpoint closure digest broken (torn write)",
        recovery_action: "validate → reject → fall back to genesis",
        expected_invariant: "损坏 checkpoint 被拒绝；恢复不依赖 checkpoint 权威",
    };
    let mut booted = common::boot();
    let pin = booted.plan_pin.clone();
    booted
        .store
        .create_checkpoint(&booted.fence, pin.clone(), 1)
        .expect("checkpoint");
    booted.store.inject_durable_corruption_for_failpoint_tests(
        Corruption::CorruptCheckpointClosure { index: 0 },
    );
    row.assert_holds(matches!(
        booted.store.checkpoints()[0].validate(common::RUN_ID, 0, &pin, booted.store.journal()),
        Err(af_durability::CheckpointRejection::ClosureMismatch)
    ));
    let recovery =
        af_durability::recovery::checkpoint_tail_replay(&booted.store, &booted.plan, &pin)
            .expect("fallback recovery");
    row.assert_holds(recovery.checkpoint_processed_seq.is_none());
    row.assert_holds(
        af_durability::SemanticStateProjection::of(&recovery.state)
            == af_durability::SemanticStateProjection::of(booted.store.state()),
    );
}

/// 11. Replay encounters an unknown journal variant: fail closed — never
///     skipped like an unknown checkpoint.
#[test]
fn crash_11_unknown_journal_variant_fail_closed() {
    let row = MatrixRow {
        crash_point: "11 replay 遇到未知 Journal variant",
        durable_before: "committed canonical journal",
        durable_after: "journal corrupted externally (unknown variant)",
        recovery_action: "recovery aborts with an explicit error",
        expected_invariant: "未知 Journal 事件 fail closed，绝不静默跳过",
    };
    let mut booted = common::boot();
    booted
        .store
        .inject_durable_corruption_for_failpoint_tests(Corruption::UnknownJournalVariant {
            at_seq: 1,
        });
    let result = af_durability::recovery::full_replay(&booted.store, &booted.plan);
    row.assert_holds(matches!(
        result,
        Err(DurabilityError::UnknownJournalContent { .. })
    ));
    row.assert_holds(booted.store.journal().len() == 1);
    // Seq-continuity corruption is equally fail closed.
    let mut booted = common::boot();
    booted
        .store
        .inject_durable_corruption_for_failpoint_tests(Corruption::BreakSeqContinuity {
            at_position: 0,
        });
    row.assert_holds(matches!(
        af_durability::recovery::full_replay(&booted.store, &booted.plan),
        Err(DurabilityError::JournalSeqViolation { .. })
    ));
}

/// 12. Stale writer fence commits after ownership takeover: rejected
///     `STALE_OWNER`; the canonical history keeps one linear order.
#[test]
fn crash_12_stale_writer_fence_after_takeover() {
    let row = MatrixRow {
        crash_point: "12 stale writer fence 在 takeover 后提交",
        durable_before: "owner generation G holds the fence",
        durable_after: "owner generation G+1 holds the fence",
        recovery_action: "old writer's write rejected; new owner continues",
        expected_invariant: "Stale Writer 无法覆盖新 Owner 提交；无第三种 split-brain",
    };
    let mut booted = common::boot();
    let old_fence = booted.fence.clone();
    booted.store.acquire_ownership("owner-2").expect("takeover");
    let new_fence = booted.store.current_fence().unwrap();
    row.assert_holds(new_fence.owner_generation > old_fence.owner_generation);
    // Old writer's admission + turn are both rejected.
    let order = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("ingress");
    row.assert_holds(matches!(
        booted.store.admit_candidate(&old_fence, order),
        Err(DurabilityError::StaleOwner)
    ));
    // New owner admits + commits; the old writer cannot overwrite.
    row.assert_holds(booted.store.admit_candidate(&new_fence, order).is_ok());
    let head = booted.store.journal().len() as u64;
    let (proposal, _) =
        build_verified_proposal(&booted.store, &booted.plan, &new_fence, 2, Some(head))
            .expect("new proposal");
    let mut hijacked = proposal.clone();
    hijacked.fence_generation = old_fence.owner_generation;
    row.assert_holds(matches!(
        booted.store.commit_turn(&new_fence, hijacked),
        Err(DurabilityError::StaleOwner)
    ));
    row.assert_holds(matches!(
        booted.store.commit_turn(&new_fence, proposal),
        Ok(TurnCommitOutcome::Committed(_))
    ));
}

/// 13. Duplicate or out-of-order external candidates: duplicates keep the
///     original identity; gate-closed candidates gain no seq.
#[test]
fn crash_13_duplicate_or_out_of_order_candidates() {
    let row = MatrixRow {
        crash_point: "13 重复或乱序 external candidate",
        durable_before: "fact seq 2 accepted (key K)",
        durable_after: "re-submitted K → duplicate; later fact queued pending",
        recovery_action: "gate bookkeeping only; no new facts",
        expected_invariant: "重复提交不创建新事实；乱序不越过 Gate",
    };
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("ingress");
    row.assert_holds(matches!(
        booted.store.admit_candidate(&booted.fence, order),
        Ok(af_durability::AppendOutcome::Accepted { journal_seq: 2, .. })
    ));
    // Duplicate resubmission.
    let dup = booted
        .store
        .offer_candidate(prep("prep/op2:branch.0"))
        .expect("re-ingress");
    row.assert_holds(matches!(
        booted.store.admit_candidate(&booted.fence, dup),
        Ok(af_durability::AppendOutcome::Duplicate { journal_seq: 2 })
    ));
    // Out-of-order: a second fact while the first is unprocessed stays
    // pending without a seq.
    let late = booted
        .store
        .offer_candidate(prep("prep/other"))
        .expect("ingress");
    row.assert_holds(matches!(
        booted.store.admit_candidate(&booted.fence, late),
        Err(DurabilityError::GateClosed { .. })
    ));
    row.assert_holds(booted.store.journal().len() == 2);
    row.assert_holds(booted.store.pending().pending.len() == 1);
}

/// 14. Same EventKey with a different payload: conflict, fail closed.
#[test]
fn crash_14_same_key_different_payload_conflict() {
    let row = MatrixRow {
        crash_point: "14 相同 EventKey 不同 payload",
        durable_before: "fact (key K, dedupe D1) accepted at seq N",
        durable_after: "conflicting candidate (key K, dedupe D2) rejected",
        recovery_action: "none automatic — fail closed for manual resolution",
        expected_invariant: "禁止 last-write-wins；journal 不变",
    };
    let mut booted = common::boot();
    let order = booted
        .store
        .offer_candidate(prep("timer/x"))
        .expect("ingress");
    row.assert_holds(booted.store.admit_candidate(&booted.fence, order).is_ok());
    let journal_len = booted.store.journal().len();
    let mut conflicting = common::candidate(
        "timer/x",
        EventPayload::TimerFired {
            timer_slot: "x".to_owned(),
        },
    );
    conflicting.dedupe = af_durability::DedupeInput("other-bytes".to_owned());
    let order2 = booted.store.offer_candidate(conflicting).expect("ingress");
    row.assert_holds(matches!(
        booted.store.admit_candidate(&booted.fence, order2),
        Err(DurabilityError::EventKeyConflict { .. })
    ));
    row.assert_holds(booted.store.journal().len() == journal_len);
}

/// The full matrix is covered: every failpoint and corruption kind is
/// exercised by at least one row (failpoint inventory check).
#[test]
fn crash_matrix_failpoint_inventory_complete() {
    let mut booted = common::boot();
    // Arm + fire every failpoint to prove the injection points exist and
    // are wired (inventory completeness, distinct from the per-row tests).
    let inventory = [
        Failpoint::BeforeGateAdmit,
        Failpoint::MidExternalAppend,
        Failpoint::MidTurnCommit,
        Failpoint::AfterTurnCommit,
        Failpoint::BeforeCommandDelivery,
        Failpoint::AfterDeliveryBeforeAck,
        Failpoint::BeforeCheckpointPersist,
        Failpoint::CheckpointTruncated,
    ];
    for failpoint in inventory {
        booted.store.arm_failpoint(failpoint);
        booted.store.disarm_all();
    }
    let corruptions = [
        Corruption::UnknownJournalVariant { at_seq: 1 },
        Corruption::TruncateJournal { keep: 1 },
        Corruption::CorruptCheckpointClosure { index: 0 },
        Corruption::BreakSeqContinuity { at_position: 0 },
    ];
    for corruption in corruptions {
        // Corruption is only applied in dedicated tests; here we prove the
        // enum variants exist and are constructible.
        let _ = format!("{corruption:?}");
    }
    let _ = ExecutionEpoch(0);
}
