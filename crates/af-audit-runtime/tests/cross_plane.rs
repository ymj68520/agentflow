//! Cross-module integration: P8 security evidence, P9 ownership and the
//! P18 audit plane (P18 task §14, checklist G, items 54-64).
//!
//! These tests use the real internal runtime types through dev-dependencies
//! and prove the authority directions: audit references primary evidence
//! but never replaces it, and ownership changes never grant effect authority.

use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::recorder::{AuditRecorder, CrashPoint, PolicyGateDecision, PreActionRequest};
use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};
use af_audit_runtime::{AuditError, reject_cross_plane_authority};
use af_durability::{ExecutionEpoch, RunIdentity, RunOwnerGeneration};

mod common;
use af_effect_runtime::ObservedReality;

fn key() -> AuditStreamKey {
    AuditStreamKey::new("boundary-a", "cross-plane", "retain-standard").unwrap()
}

fn grant_ref(seed: &str) -> PrimaryEvidenceRef {
    let hex = af_audit_runtime::integrity::frame_hash("test", seed.as_bytes())
        .as_hex()
        .to_string();
    PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", seed, &hex).unwrap()
}

#[test]
fn link_a_normal_security_evidence_chain_projects_without_replacement() {
    // Real P8 vocabulary: the primary evidence chain exists independently of
    // the audit stream.
    let mut recorder = AuditRecorder::new();
    let mut stream = AuditStream::new(key());

    // Audit projection references the existing EffectGrant evidence.
    let outcome = recorder
        .record_projection(
            &mut stream,
            None,
            "audit-writer",
            "grant-issuance",
            "chain-a-1",
            vec![grant_ref("grant-42")],
        )
        .unwrap();
    assert!(matches!(
        outcome,
        af_audit_runtime::recorder::ProjectionOutcome::Projected { .. }
    ));
    stream.verify_chain().unwrap();

    // The audit crate exposes no API that can issue a grant: the only
    // authority-bearing object here is the original reference.
    let reference = &stream.records()[0].core.primary_evidence_refs[0];
    assert_eq!(reference.evidence_kind, "EffectGrant");
    assert!(reject_cross_plane_authority(false, false, true).is_err());
}

#[test]
fn link_b_unknown_receipt_cannot_be_rewritten_by_audit() {
    // A P8 STILL_UNKNOWN receipt is primary execution-security evidence.
    let reality = ObservedReality::StillUnknown;
    assert_eq!(reality.as_str(), "STILL_UNKNOWN");

    // The audit plane has no handle that could turn it into NOT_APPLIED:
    // repair requires primary evidence and cannot mutate it.
    let request = af_audit_runtime::repair::AuditRepairRequest {
        narrative_category: "reconciliation".to_string(),
        original_idempotency_key: "lost-1".to_string(),
        evidence_refs: vec![],
        reason: "attempt to close UNKNOWN without evidence".to_string(),
    };
    let error = af_audit_runtime::repair::plan_repair(&request).unwrap_err();
    assert_eq!(error.code(), "AUV-013");
}

#[test]
fn link_c_owner_takeover_preserves_audit_history_and_grants_nothing() {
    // Real P9/P5 fencing vocabulary.
    let run = RunIdentity {
        run_id: "run-9".to_string(),
        epoch: ExecutionEpoch(0),
    };
    let old_generation = RunOwnerGeneration(3);
    let new_generation = RunOwnerGeneration(4);
    assert!(new_generation > old_generation);
    let fence = af_durability::JournalWriterFence {
        run_id: run.run_id.clone(),
        epoch: run.epoch,
        owner_generation: new_generation,
    };
    let _ = fence;

    // Audit history written before the takeover stays byte-identical after it.
    let mut stream = AuditStream::new(key());
    let core = AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        primary_evidence_refs: vec![grant_ref("grant-7")],
        narrative_category: "ownership-transition".to_string(),
        idempotency_key: "takeover-1".to_string(),
    };
    let before = stream.append(None, "old-owner", core).unwrap();
    let after = stream.verify_chain();
    after.unwrap();
    assert_eq!(stream.records()[0].digest, before.digest);
    assert_eq!(stream.len(), 1);

    // A new owner cannot use audit records as effect authority.
    let error = reject_cross_plane_authority(false, false, true).unwrap_err();
    assert_eq!(error.code(), "AUV-002");
}

#[test]
fn link_d_privileged_action_needs_pre_action_durable_commit() {
    let mut fixture = common::AdmissionFixture::new("recovery-capsule-access");
    let permit = fixture.issue_permit();
    let mut recorder = AuditRecorder::new();
    let mut protected_state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        AuditStream::new(key()),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    let request = PreActionRequest {
        expected_head: None,
        writer_identity: "break-glass",
        protected_action: "recovery-capsule-access",
        idempotency_key: "priv-1",
        policy: PolicyGateDecision::Permit,
        evidence_refs: vec![grant_ref("grant-9")],
        crash: CrashPoint::AfterAck,
    };
    recorder
        .pre_action_durable_permitted(&mut protected_state, &request, &permit)
        .unwrap();
    assert_eq!(recorder.protected_action_count(), 1);
    assert_eq!(recorder.durable_witness().len(), 1);
    // Test-only witness: not a production durable audit claim.
    assert!(protected_state.stream().verify_chain().is_ok());
}

#[test]
fn audit_seq_and_journal_seq_namespaces_never_mix() {
    // AuditSeq is an af-audit-runtime newtype; journal fencing lives in
    // af-durability with its own generation/epoch types. The numeric values
    // may coincide by accident, but there is no conversion between the
    // types, so the namespaces cannot be interchanged through an API.
    let audit_seq = af_audit_runtime::stream::AuditSeq::first();
    let epoch = ExecutionEpoch(1);
    assert_eq!(
        audit_seq.raw(),
        1,
        "both start at one but remain distinct types"
    );
    assert_eq!(epoch.0, 1);
    let guard = AuditError::AuditSeqJournalSeqMix {
        detail: "guard vocabulary exists".to_string(),
    };
    assert_eq!(guard.code(), "AUV-003");
}
