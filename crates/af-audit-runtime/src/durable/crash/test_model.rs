//! P34 shared TEST_ONLY model builder.
//!
//! Both the dedicated crash child binary and the integration tests need to
//! construct an identical one-record [`ProtectedAppendState`] through the
//! public, single-owner P32 path. This helper never bypasses the protected
//! commit contract, and everything it mints stays TEST_ONLY/LOCAL_PROTOTYPE.

use crate::authority_source::TestAuthoritySourceRegistry;
use crate::consumption::{
    ProtectedAppendRequest, ProtectedOperationContext, record_material_fingerprint,
};
use crate::evidence::PrimaryEvidenceRef;
use crate::integrity::frame_hash;
use crate::protected_transaction::ProtectedAppendState;
use crate::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use crate::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};

fn test_authority_snapshot() -> AuthoritySnapshot {
    let digest = frame_hash("p34-ref", b"g1").as_hex().to_string();
    let object = AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: digest,
        run_id: "run-p34".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    };
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(object);
    snapshot
}

fn record_for(run_id: &str) -> AuditRecordCore {
    let digest = frame_hash("p34-ref", b"g1").as_hex().to_string();
    let reference = PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", "g1", &digest)
        .expect("test evidence ref");
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![reference],
        narrative_category: "p34-crash".to_string(),
        idempotency_key: format!("{run_id}-1"),
    }
}

fn request_for(record: AuditRecordCore, run_id: &str) -> ProtectedAppendRequest<'static> {
    let append_identity = record.idempotency_key.clone();
    ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: format!("p34-op-{run_id}"),
        authority_reference: "test-only:p34".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    }
}

/// Builds a committed one-record protected state via the single owner.
///
/// # Errors
/// Forwards any model-layer error (all inputs are fixed test fixtures).
pub fn build_test_model_state(label: &str, run_id: &str) -> Result<ProtectedAppendState, String> {
    let mut source = TestAuthoritySourceRegistry::new(label);
    source.publish(test_authority_snapshot());
    let handle = source
        .issue_handle(None)
        .map_err(|error| format!("handle: {error:?}"))?;
    let key = AuditStreamKey::new("boundary-p34", run_id, "retain-standard")
        .map_err(|error| format!("key: {error:?}"))?;
    let mut state = ProtectedAppendState::new(
        AuditStream::new(key),
        crate::consumption::PermitConsumptionLedger::new(),
    );
    let record = record_for(run_id);
    let material = record_material_fingerprint(&record);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        &format!("p34-op-{run_id}"),
        "test-only:p34",
        &state.stream().key().identity_material(),
        source.current_revision().raw(),
        &material,
        &handle,
    );
    let identity = state.stream().key().identity_material();
    let context =
        ProtectedOperationContext::for_test_model(&source, &handle, &identity, None, None)
            .map_err(|error| format!("context: {error:?}"))?;
    state
        .commit(
            "p34-writer",
            &request_for(record, run_id),
            &context,
            &permit,
            None,
        )
        .map_err(|error| format!("commit: {error:?}"))?;
    Ok(state)
}
