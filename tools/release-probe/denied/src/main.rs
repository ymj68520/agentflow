//! Denied API probe: an external release dependent must NOT reach the
//! fault-injection hooks, mutable history accessor, string-label anchor,
//! forged P20 authority proofs/witnesses, private commit-support modules or
//! immutable-record mutation paths.
//!
//! `tools/release-probe/verify.sh` expects this crate to fail compilation
//! with explicit visibility/type/method errors (E0603/E0624/E0599/E0605/
//! E0451/E0616/E0596/E0308), proving compile-time isolation. Dependency or
//! toolchain resolution errors (E0432/E0433) are explicitly not accepted.

use af_audit_runtime::action::{DualGateVerdict, ProtectedActionIdentity, ProtectedActionMachine};
use af_audit_runtime::admission::{ActionAdmissionPermit, AdmissionStoreIdentity};
use af_audit_runtime::binding::ActionBoundAuthorityProof;
use af_audit_runtime::recorder::{AuditRecorder, PreActionRequest};
use af_audit_runtime::segment::SegmentSealCandidate;
use af_audit_runtime::stream::{AuditSeq, AuditStream, AuditStreamKey};
use af_audit_runtime::trust::TrustedHeadReference;
use af_audit_runtime::witness::AuditCommitWitness;

fn main() {
    // 1. Private fault-injection module (module itself is private).
    af_audit_runtime::fault_injection::truncate_last;

    // 2. Crate-internal mutable history accessor.
    fn mutate(stream: &mut AuditStream) {
        let _ = stream.records_mut_internal();
    }

    // 3. Removed string-label trust anchor.
    fn fake_anchor(seal: SegmentSealCandidate) -> SegmentSealCandidate {
        seal.with_test_anchor("i-declare-myself-trusted")
    }

    // 4. The audit sequence type offers no conversion to a journal seq.
    let _ = AuditSeq::first() as u8;

    // 5. P20: a forged action-bound proof cannot be constructed externally
    //    (all fields private, no public constructor) -> E0451.
    fn forged_proof() -> ActionBoundAuthorityProof {
        ActionBoundAuthorityProof {
            proof_id: "forged".to_string(),
            evidence_kind: String::new(),
            evidence_identity: String::new(),
            authority_object_identity: String::new(),
            authority_revision: 0,
            run_id: String::new(),
            execution_epoch: 0,
            required_scope: String::new(),
            action_id: "any".to_string(),
            exact_intent_digest: todo!(),
            operation_kind: String::new(),
            target_resource: String::new(),
            owner_generation: 0,
            policy_grant_reference: String::new(),
            issuance_snapshot_revision: 0,
            level: todo!(),
            provenance: "forged",
        }
    }

    // 6. P20: a forged commit witness cannot be constructed externally
    //    (all fields private) -> E0451.
    fn forged_witness() -> AuditCommitWitness {
        AuditCommitWitness {
            stream: todo!(),
            seq: todo!(),
            record_digest: todo!(),
            audit_append_identity: String::new(),
            action_id: "any".to_string(),
            exact_intent_digest: todo!(),
            authority_proof_reference: String::new(),
            authority_revision: 0,
            run_id: String::new(),
            execution_epoch: 0,
            commit_generation: 0,
            status: todo!(),
            provenance: "forged",
        }
    }

    // 7. P20: witness bindings cannot be mutated after issuance -> E0616.
    fn tamper_witness(mut witness: AuditCommitWitness) {
        witness.action_id = "another-action".to_string();
    }

    // 8. P20: proof bindings cannot be mutated after issuance -> E0616.
    fn tamper_proof(mut proof: ActionBoundAuthorityProof) {
        proof.run_id = "another-run".to_string();
    }

    // 9. P20: the private commit-support module cannot be named -> E0603.
    af_audit_runtime::witness::witness_private_support::fact_label;

    // 10. P20: committed records are immutable through the public slice
    //     -> E0596 (shared reference cannot be borrowed mutably).
    fn overwrite_committed(stream: &AuditStream) {
        let _first = &mut stream.records()[0];
    }

    // 11. P20: a trusted-head reference cannot stand in for a commit
    //     witness -> E0308.
    fn requires_witness(_witness: &AuditCommitWitness) {}
    fn substitute_head() {
        let key = AuditStreamKey::new("b", "t", "r").unwrap();
        let digest = af_audit_runtime::integrity::frame_hash("x", b"x");
        let reference =
            TrustedHeadReference::new_test_reference(key, digest, AuditSeq::first(), 1).unwrap();
        requires_witness(&reference);
    }

    // 12. P20: no production-durable elevation method exists -> E0599.
    fn elevate(witness: &AuditCommitWitness) {
        let _ = witness.claim_production_durable();
    }

    // 13. P21: a forged admission permit cannot be constructed externally
    //     (all fields private, no public constructor) -> E0616.
    fn forged_permit() -> ActionAdmissionPermit {
        ActionAdmissionPermit {
            permit_id: "forged".to_string(),
            store_identity: AdmissionStoreIdentity::new("forged-store"),
            action_id: "any".to_string(),
            delivery_id: String::new(),
            exact_intent_digest: todo!(),
            run_id: String::new(),
            execution_epoch: 0,
            required_scope: String::new(),
            authority_revision: 0,
            owner_generation: 0,
            proof_id: String::new(),
            commit_generation: None,
            bound_commitment: String::new(),
            cas_version: 0,
            provenance: "forged",
        }
    }

    // 14. P21: permit bindings cannot be mutated after issuance -> E0616.
    fn tamper_permit(mut permit: ActionAdmissionPermit) {
        permit.action_id = "another-action".to_string();
    }

    // 15. P21: the free-form legacy start entry no longer exists -> E0599.
    fn legacy_start(
        machine: &mut ProtectedActionMachine,
        identity: ProtectedActionIdentity,
        gates: DualGateVerdict,
    ) {
        let _ = machine.request_start(identity, "audit-a", gates, Some(1));
    }

    // 16. P21: the legacy recorder entry no longer exists -> E0599.
    fn legacy_recorder(
        recorder: &mut AuditRecorder,
        stream: &mut af_audit_runtime::stream::AuditStream,
        request: &PreActionRequest,
    ) {
        let _ = recorder.pre_action_durable(stream, request);
    }

    // 17. P21: a boolean gate cannot substitute for a sealed permit
    //     -> E0308.
    fn requires_permit(_permit: &ActionAdmissionPermit) {}
    fn boolean_gate_cannot_admit(gates: DualGateVerdict) {
        requires_permit(&gates);
    }

    // 18. P22: permit store identity cannot be mutated after issuance
    //     -> E0616 (private field).
    fn tamper_permit_store(permit: ActionAdmissionPermit) {
        permit.store_identity = AdmissionStoreIdentity::new("attacker-store");
    }

    // 19. P22: the closure error enum and recovery facts are public but
    //     the internal transition store tracks stay private -> E0616.
    fn tamper_transition_track(store: &mut af_audit_runtime::admission::ActionTransitionStore) {
        let _ = store.identity();
        // tracks field is private; a real direct mutation attempt is E0616.
        store.tracks.clear();
    }

    // 20. P22: the consumption ledger internals stay private.
    fn tamper_ledger(ledger: &mut af_audit_runtime::closure::ConsumptionLedger) {
        let _ = ledger.is_consumed("any");
        // entries BTreeMap is private; a real direct insertion attempt is E0616.
        ledger.entries.clear();
    }

    // 21. P23: a store authority verdict cannot be forged externally
    //     (StoreAuthorityVerdict has no public constructor) -> E0616/E0603.
    fn forged_store_verdict() -> af_audit_runtime::store_authority::StoreAuthorityVerdict {
        af_audit_runtime::store_authority::StoreAuthorityVerdict {
            instance_identity_hex: "forged".to_string(),
            level:
                af_audit_runtime::store_authority::StoreTrustLevel::AuthorityAndGenerationVerified,
            generation: af_audit_runtime::store_authority::StoreGeneration::initial(),
            error_code: None,
            reason: "forged".to_string(),
        }
    }

    // 22. P23: the test registry bindings map is private; direct
    //     ownership registration outside register() fails -> E0616.
    fn tamper_registry(
        registry: &mut af_audit_runtime::store_authority::TestStoreAuthorityRegistry,
    ) {
        let _ = registry.len();
        // registry.bindings cannot be named or mutated externally; real attempt is E0616.
        registry.bindings.clear();
    }

    // 23. P23: a repair authority proof cannot be self-constructed.
    fn forged_repair_proof() -> af_audit_runtime::repair_authority::RepairAuthorityProof {
        af_audit_runtime::repair_authority::RepairAuthorityProof {
            context: todo!(),
            proof_id_hex: "forged".to_string(),
        }
    }

    // 24. P23/P24: store generation cannot be forged with a struct
    //     literal: its tuple field is private (E0423). The controlled
    //     from_raw constructor is naming, not authority.
    fn tamper_generation() -> af_audit_runtime::store_authority::StoreGeneration {
        af_audit_runtime::store_authority::StoreGeneration(999)
    }

    // 25. P24: a store ownership token cannot be forged externally
    //     (private fields, no public literal constructor) -> E0451/E0616.
    fn forged_ownership_token() -> af_audit_runtime::enforcement::StoreOwnershipToken {
        af_audit_runtime::enforcement::StoreOwnershipToken {
            instance_identity_hex: "forged".to_string(),
            store_label: "forged".to_string(),
            generation: af_audit_runtime::store_authority::StoreGeneration::initial(),
            ledger_owner_id: "forged".to_string(),
            owner_fence: 999,
            issuance: 1,
            provenance: af_audit_runtime::enforcement::TEST_ONLY_STORE_AUTHORITY,
        }
    }

    // 26. P24: a verified admission context cannot be self-constructed.
    fn forged_ownership_context() -> af_audit_runtime::enforcement::VerifiedStoreOwnershipContext {
        af_audit_runtime::enforcement::VerifiedStoreOwnershipContext {
            instance_identity_hex: "forged".to_string(),
            store_label: "forged".to_string(),
            generation: af_audit_runtime::store_authority::StoreGeneration::initial(),
            ledger_owner_id: "forged".to_string(),
            owner_fence: 999,
            issuance: 1,
            provenance: af_audit_runtime::enforcement::TEST_ONLY_STORE_AUTHORITY,
        }
    }

    // 27. P24: the store's ownership binding entry is crate-internal;
    //     an external dependent cannot attach a view directly -> E0624.
    fn bind_store_externally(
        store: &mut af_audit_runtime::admission::ActionTransitionStore,
        view: af_audit_runtime::enforcement::StoreOwnershipBindingView,
    ) {
        store.bind_ownership(view);
    }

    // 28. P24: the sealed ownership view cannot be forged externally.
    fn forged_ownership_view() -> af_audit_runtime::enforcement::StoreOwnershipBindingView {
        af_audit_runtime::enforcement::StoreOwnershipBindingView {
            instance_identity_hex: "forged".to_string(),
            ledger_owner_id: "forged".to_string(),
            generation: af_audit_runtime::store_authority::StoreGeneration::initial(),
        }
    }

    // 29. P24: the transaction backend's working set is private; a
    //     release dependent cannot plant committed state -> E0616.
    fn plant_transaction_state(
        backend: &mut af_audit_runtime::transaction::InMemoryTransactionBackend,
    ) {
        let _ = backend.committed_count();
        // backend.working cannot be named externally; a real read attempt is E0616.
        let _ = &backend.working;
    }

    // 31. P25/P26: a commit authority expectation cannot be forged with
    //     arbitrary revisions (private fields, no literal constructor).
    //     P26 adds the mandatory grant binding, which is also private.
    fn forged_commit_expectation() -> af_audit_runtime::freshness::CommitAuthorityExpectation {
        af_audit_runtime::freshness::CommitAuthorityExpectation {
            instance_identity_hex: "forged".to_string(),
            authority_revision: 999,
            store_generation: af_audit_runtime::store_authority::StoreGeneration::initial(),
            ledger_owner_id: "forged".to_string(),
            run_id: "run".to_string(),
            execution_epoch: 1,
            owner_fence: 999,
            action_id: "action".to_string(),
            exact_intent_hex: "forged".to_string(),
            authority_proof_reference: "proof".to_string(),
            policy_grant_reference: "policy".to_string(),
            expected_transaction_revision: 0,
            grant: af_audit_runtime::freshness::GrantAuthorityBinding {
                evidence_kind: "EffectGrant".to_string(),
                object_identity: "forged".to_string(),
                object_revision: 999,
                required_scope: "scope".to_string(),
                snapshot_revision: 1,
            },
        }
    }

    // 30. P24: the stream's idempotency/index maps are private; a release
    //     dependent cannot plant or rewrite append history directly.
    let forged_stream = af_audit_runtime::stream::AuditStream::new(
        af_audit_runtime::stream::AuditStreamKey::new("b", "x", "r").unwrap(),
    );
    let _ = forged_stream.idempotency;

    // 32. P25: a validated append identity cannot be constructed with
    //     illegal material through a struct literal (private inner value).
    fn forged_append_identity() -> af_audit_runtime::commitment_producer::ValidatedAppendIdentity {
        af_audit_runtime::commitment_producer::ValidatedAppendIdentity(
            "illegal non-ascii ä".to_string(),
        )
    }

    // 33. P25: a canonical commitment key cannot be fabricated without
    //     passing the producer validation (private fields).
    fn forged_canonical_key() -> af_audit_runtime::commitment_producer::CanonicalBoundCommitmentKey
    {
        af_audit_runtime::commitment_producer::CanonicalBoundCommitmentKey {
            key: "bound-v2:not-canonical:short".to_string(),
            append_identity: "not-canonical".to_string(),
            commitment_hex: "short".to_string(),
        }
    }

    // 34. P25: the repair ledger's committed-fact maps are crate-private; an
    //     external dependent cannot read or plant repair state -> E0616.
    fn forged_repair_result(
        ledger: &mut af_audit_runtime::repair_transaction::RepairTransactionLedger,
    ) {
        let _ = &ledger.proof_index;
    }

    // 35. P26: the canonical record builder requires a sealed
    //     ValidatedAppendIdentity; a raw String/&str cannot satisfy the
    //     type, so the String generator bypass cannot reach a committable
    //     canonical record (type mismatch -> E0308).
    fn canonical_record_with_raw_string(
        binding: &af_audit_runtime::precommit::PreCommitActionBinding,
    ) {
        let _ = af_audit_runtime::precommit::bound_record_core_canonical(
            binding,
            "raw-unvalidated-identity",
            "PRE_ACTION_DURABLE",
            "narrative",
            Vec::new(),
        );
    }

    // 36. P27: the repair ledger prepare logic is a private associated fn.
    fn call_repair_transaction_core() {
        let _ = af_audit_runtime::repair_transaction::RepairTransactionLedger::prepare_borrowed;
    }

    let _ = mutate;
    let _ = fake_anchor;
    let _ = forged_proof;
    let _ = forged_witness;
    let _ = tamper_witness;
    let _ = tamper_proof;
    let _ = overwrite_committed;
    let _ = substitute_head;
    let _ = elevate;
    let _ = forged_permit;
    let _ = tamper_permit;
    let _ = legacy_start;
    let _ = legacy_recorder;
    let _ = boolean_gate_cannot_admit;
    let _ = tamper_permit_store;
    let _ = tamper_transition_track;
    let _ = tamper_ledger;
    let _ = forged_store_verdict;
    let _ = tamper_registry;
    let _ = forged_repair_proof;
    let _ = tamper_generation;
    let _ = forged_ownership_token;
    let _ = forged_ownership_context;
    let _ = bind_store_externally;
    let _ = forged_ownership_view;
    let _ = plant_transaction_state;
    let _ = forged_commit_expectation;
    let _ = forged_append_identity;
    let _ = forged_canonical_key;
    let _ = forged_repair_result;
    let _ = canonical_record_with_raw_string;
    let _ = call_repair_transaction_core;

    // 37. P27: a trusted snapshot handle cannot be forged (private fields).
    let forged_authority_handle =
        af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle {
            source_identity: af_audit_runtime::authority_source::AuthoritySourceIdentity(
                String::new(),
            ),
            revision: af_audit_runtime::authority_source::AuthoritySourceRevision(1),
            bound_store_instance: None,
            provenance: "forged",
        };

    // 38. P27: the source revision tuple constructor is private.
    let forged_source_revision = af_audit_runtime::authority_source::AuthoritySourceRevision(99);

    // 39. P27: the source identity tuple constructor is private.
    let forged_source_identity =
        af_audit_runtime::authority_source::AuthoritySourceIdentity(String::new());

    // 40. P27: a production authority root has no variant/constructor.
    let production_root_value = af_audit_runtime::authority_source::ProductionAuthorityRoot::Forge;

    // 41. P27: grant bindings are sealed behind the trusted constructors.
    let forged_grant_binding = af_audit_runtime::freshness::GrantAuthorityBinding {
        evidence_kind: String::new(),
        object_identity: String::new(),
        object_revision: 0,
        required_scope: String::new(),
        snapshot_revision: 0,
        provenance: af_audit_runtime::authority_source::AuthorityProvenanceLevel::CurrentAuthorityRevisionVerified,
    };

    // 42. P27: a repair committed fact cannot be fabricated.
    let forged_repair_fact = af_audit_runtime::repair_transaction::RepairCommittedFact {
        transaction_identity: String::new(),
        operation_id: String::new(),
        backfill_key: String::new(),
        proof_id_hex: String::new(),
        target_stream_identity: String::new(),
        seq: af_audit_runtime::stream::AuditSeq(0),
        authority_revision: 0,
    };

    // 43. P27: the aggregate repair ledger cannot be constructed externally.
    let forged_ledger = af_audit_runtime::repair_transaction::RepairTransactionLedger {
        stream: af_audit_runtime::stream::AuditStream::new(
            af_audit_runtime::stream::AuditStreamKey::new("b", "x", "r").unwrap(),
        ),
        proof_registry: af_audit_runtime::repair_authority::RepairProofUseRegistry::new(),
        committed: std::collections::BTreeMap::new(),
        proof_index: std::collections::BTreeMap::new(),
    };

    // 44. P27: protected append permits are sealed.
    let forged_append_permit = af_audit_runtime::stream::ProtectedAppendPermit {
        category: String::new(),
        authority_reference: String::new(),
    };

    // 45. P27: a verified pre-commit record cannot be fabricated.
    let forged_verified_precommit = af_audit_runtime::precommit_gate::VerifiedPreCommitRecord {
        record_type: String::new(),
        narrative_category: String::new(),
        idempotency_key: String::new(),
        append_identity: String::new(),
        commitment_hex: String::new(),
        evidence: Vec::new(),
    };

    // 46. P27: the crate-internal repair append permit is not reachable.
    let call_repair_permit_constructor =
        af_audit_runtime::stream::ProtectedAppendPermit::for_repair;

    // 47. P27: repair transaction identities are sealed tuples.
    let forged_transaction_identity =
        af_audit_runtime::repair_transaction::RepairTransactionIdentity(String::new());

    // 48. P27: the authority source registry fields are private.
    let forged_authority_registry =
        af_audit_runtime::authority_source::TestAuthoritySourceRegistry {
            identity: af_audit_runtime::authority_source::AuthoritySourceIdentity(String::new()),
            current_revision: 0,
            snapshots: std::collections::BTreeMap::new(),
            bound_store_instances: std::collections::BTreeSet::new(),
        };

    let _ = forged_authority_handle;
    let _ = forged_source_revision;
    let _ = forged_source_identity;
    let _ = production_root_value;
    let _ = forged_grant_binding;
    let _ = forged_repair_fact;
    let _ = forged_ledger;
    let _ = forged_append_permit;
    let _ = forged_verified_precommit;
    let _ = call_repair_permit_constructor;
    let _ = forged_transaction_identity;
    let _ = forged_authority_registry;
    let _ = forged_canonical_key;

    // 49. P28: the removed string-only permit factory is unreachable.
    let call_removed_explicit_factory = af_audit_runtime::stream::ProtectedAppendPermit::explicit;

    // 50. P28/P29: a permit's sealed operation binding cannot be forged.
    let forged_operation_binding = af_audit_runtime::stream::ProtectedOperationBinding {
        operation_id: String::new(),
        authority_reference: String::new(),
        stream_identity: String::new(),
        authority_revision: 0,
        record_binding: String::new(),
    };

    // 51. P28/P29: permit provenance cannot be rewritten to authority-issued.
    let mut source_permit = {
        let stream = af_audit_runtime::stream::AuditStream::new(
            af_audit_runtime::stream::AuditStreamKey::new("b", "p28", "r").unwrap(),
        );
        let mut source =
            af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new("probe-p28");
        source.publish(af_audit_runtime::resolver::AuthoritySnapshot::new(1));
        let handle = source.issue_handle(None).unwrap();
        af_audit_runtime::stream::ProtectedAppendPermit::for_test_with_handle(
            af_audit_runtime::stream::ProtectedOperation::RepairBackfill,
            "op",
            "ref",
            &stream.key().identity_material(),
            1,
            "probe-record-binding",
            &handle,
        )
    };
    source_permit.provenance = af_audit_runtime::stream::ProtectedPermitProvenance::AuthorityIssued;

    // 52. P28: the operation binding keeps its fields crate-private; an
    //     external dependent cannot struct-literal forge a binding -> E0451.
    let forged_operation_from_string =
        af_audit_runtime::stream::ProtectedOperationBinding {
            operation_id: "AUDIT_BACKDOOR".to_string(),
            authority_reference: String::new(),
            stream_identity: String::new(),
            authority_revision: 0,
            record_binding: String::new(),
        };

    // 53. P28/P29: a full-binding commit target cannot be fabricated.
    let forged_commit_target = af_audit_runtime::commit_binding::VerifiedCommitTarget {
        stream_identity: String::new(),
        seq: af_audit_runtime::stream::AuditSeq(0),
        record_key: String::new(),
        record_fingerprint: String::new(),
        binding_commitment: String::new(),
        authority_revision: 0,
        transaction_identity: String::new(),
        observed_head_seq: None,
    };

    // 54. P28: the commit authority working set is crate-private; an external
    //     dependent cannot inspect it -> E0616.
    fn call_authorization_commit_without_target(
        authority: &af_audit_runtime::witness::TestCommitAuthority,
    ) {
        let _ = &authority.working;
    }

    // 55. P28: the sealed commit witness has all-private fields and no public
    //     constructor, so a struct literal is rejected -> E0451.
    let forged_commit_fact = af_audit_runtime::witness::AuditCommitWitness {
        stream: af_audit_runtime::stream::AuditStreamKey::new("b", "x", "r").unwrap(),
        seq: af_audit_runtime::stream::AuditSeq(0),
        record_digest: af_audit_runtime::integrity::DraftAuditDigest::from_hex(&"a".repeat(64))
            .unwrap(),
        audit_append_identity: String::new(),
        action_id: String::new(),
        exact_intent_digest: af_audit_runtime::integrity::DraftAuditDigest::from_hex(
            &"a".repeat(64),
        )
        .unwrap(),
        authority_proof_reference: String::new(),
        authority_revision: 0,
        run_id: String::new(),
        execution_epoch: 0,
        commit_generation: 0,
        status: af_audit_runtime::witness::CommitStatusLevel::AuditCommittedInModel,
        provenance: "forged",
    };

    // 56. P28: the stream record-digest helper is module-private; an external
    //     caller cannot name it -> E0603.
    let protected_category_count = af_audit_runtime::stream::record_digest;

    // 57. P28: a PAV error cannot be constructed by a release crate.
    let forged_pav =
        af_audit_runtime::pav::ProtectedAppendValidationError::ArbitraryReferencePermitRejected {
            detail: String::new(),
        };

    // 58. P28: matrix rows are intentionally public read-only, but the durable
    //     snapshot record type is crate-private and cannot be named externally
    //     (private module) -> E0603.
    let forged_p28_fault = af_audit_runtime::durable::snapshot::StoredRecord;

    // 59. P28: the repair/backfill permit constructor is crate-internal
    //      (`pub(crate)`); an external dependent cannot name it -> E0624.
    let foreign_permit = af_audit_runtime::stream::ProtectedAppendPermit::for_repair;

    // 60. P28: the record fingerprint helper is a read-only hash, not a
    //      permit/fact constructor; attempting to treat its output as a
    //      permit fails the type system.
    let fingerprint_only =
        af_audit_runtime::commit_binding::record_core_fingerprint("t", &[], "n", "k");
    let _: af_audit_runtime::stream::ProtectedAppendPermit = fingerprint_only;

    // 61. P29: a verified capability domain cannot be struct-literal forged.
    let forged_domain = af_audit_runtime::capability::VerifiedPermitDomain {
        domain: af_audit_runtime::capability::ProtectedCapabilityDomain::AuthorityIssued,
        source_identity: String::new(),
        source_revision: 0,
        registry_identity: String::new(),
        boundary: af_audit_runtime::capability::TestModelAuthorityBoundary { _private: () },
    };

    // 62. P29: the test model owner boundary has no public constructor.
    let forged_boundary_value =
        af_audit_runtime::capability::TestModelAuthorityBoundary { _private: () };

    // 63. P29: a verified operation consumption cannot be fabricated.
    let forged_consumption = af_audit_runtime::consumption::VerifiedOperationConsumption {
        domain: af_audit_runtime::capability::ProtectedCapabilityDomain::TestOnly,
        operation_id: String::new(),
        append_identity: String::new(),
        stream_identity: String::new(),
        seq: af_audit_runtime::stream::AuditSeq(0),
        material_fingerprint: String::new(),
        consumption_generation: 0,
        boundary: af_audit_runtime::capability::TestModelAuthorityBoundary { _private: () },
    };

    // 64. P29: a consumption ledger record cannot be struct-literal forged.
    let forged_consumption_record = af_audit_runtime::consumption::PermitConsumptionRecord {
        append_identity: String::new(),
        permit_fingerprint: String::new(),
        domain: af_audit_runtime::capability::ProtectedCapabilityDomain::TestOnly,
        operation_id: String::new(),
        material_fingerprint: String::new(),
        stream_identity: String::new(),
        seq: af_audit_runtime::stream::AuditSeq(0),
        generation: 0,
    };

    // 65. P29: the mechanical protected append is crate-internal.
    let call_mechanical_append = af_audit_runtime::stream::AuditStream::append_protected;

    // 66. P29: the authority-issued context has no external constructor.
    let call_authority_context =
        af_audit_runtime::consumption::ProtectedOperationContext::for_authority_issued;

    // 67. P29: the mint for the owner boundary token is crate-internal.
    let call_boundary_mint = af_audit_runtime::capability::TestModelAuthorityBoundary::mint;

    // 68. P29: a PCV unit error cannot be built with struct-variant syntax.
    let forged_pcv = af_audit_runtime::pcv::PermitConsumptionError::TestCapabilityElevation {
        detail: String::new(),
    };

    // 69. P29: a capability fact row cannot be struct-literal forged.
    let forged_capability_fact = af_audit_runtime::capability::CapabilityFactRow {
        plane: af_audit_runtime::capability::CapabilityFactPlane::CapabilityProvenance,
        evidence_reference: String::new(),
        observed: true,
    };

    // 70. P29: the consumption ledger's internal indices are private.
    let mut probe_ledger = af_audit_runtime::consumption::PermitConsumptionLedger::new();
    let tamper_consumed_index = probe_ledger.consumed.clear();

    // 71. P29: a P29 matrix row cannot be extended by a release crate.
    let forged_p29_fault = af_audit_runtime::p29_matrix::P29FaultRow {
        fault_id: "forged",
        precondition: "",
        capability_domain: "",
        authority_source: "",
        permit_provenance: "",
        operation_identity: "",
        record_identity: "",
        current_revision: "",
        consumption_point: "",
        mutation_boundary: "",
        forbidden_transition: "",
        expected_diagnostic: "PCV-999",
        committed_facts: "",
        test_reference: "",
        oracle_reference: "",
        recovery_requirement: "",
        evidence_level: "UNVERIFIED",
        caller_supplied_field: "not part of the model",
    };

    // 72. P29: durable recovery from raw bytes is a crate-internal constructor
    //     (`pub(crate)`); an external dependent cannot invoke it -> E0624.
    let claim_backend_authorized =
        af_audit_runtime::durable::recovery::recover_from_bytes;

    // 73. P30: a CurrentAuthorityRevision cannot be built outside the registry.
    let forged_current_revision = af_audit_runtime::authority_source::CurrentAuthorityRevision {
        source_identity: af_audit_runtime::authority_source::AuthoritySourceIdentity::new("forged"),
        revision: 1,
        marker: "TEST_ONLY_AUTHORITY_SOURCE",
    };

    // 74. P30: no string-based current-revision constructor exists.
    let call_current_revision_new =
        af_audit_runtime::authority_source::CurrentAuthorityRevision::new("forged", 1);

    // 75. P30: coordinator corruption hooks are cfg(test)-removed in release.
    let p30_stream =
        AuditStream::new(AuditStreamKey::new("probe-p30", "s", "retain-standard").unwrap());
    let mut p30_coordinator =
        af_audit_runtime::protected_transaction::ProtectedAppendTransactionCoordinator::new(
            p30_stream,
            af_audit_runtime::consumption::PermitConsumptionLedger::new(),
        );
    let call_coordinator_ledger_loss = p30_coordinator.simulate_ledger_loss();

    // 76. P30: ledger index-corruption hook is cfg(test)-removed.
    let call_ledger_index_removal = af_audit_runtime::consumption::PermitConsumptionLedger::new()
        .simulate_index_removal("forged-identity");

    // 77. P30: commit-authority domain-removal hook is cfg(test)-removed.
    let call_domain_removal =
        af_audit_runtime::witness::TestCommitAuthority::new().simulate_domain_removal(1);

    // 78. P30: commit-authority fact-removal hook is cfg(test)-removed.
    let call_fact_removal =
        af_audit_runtime::witness::TestCommitAuthority::new().simulate_fact_removal(1);

    // 79. P30: store takeover hook is cfg(test)-removed in release.
    let call_store_takeover =
        af_audit_runtime::storage_contract::InMemoryTransactionStateStore::new_in_memory(
            "probe-owner",
        )
        .simulate_owner_takeover("attacker");

    // 80. P30: StoreRevision tuple field is private.
    let forged_store_revision = af_audit_runtime::storage_contract::StoreRevision(9);

    // 81. P30: the commit working set is a private field.
    let touch_working_set = af_audit_runtime::witness::TestCommitAuthority::new()
        .working
        .generation;

    // 82. P30: the candidate-swap driver is crate-internal.
    let call_publish_driver = af_audit_runtime::protected_transaction::publish_protected_append;

    // 83. P30: the legacy compatibility driver is crate-internal.
    let call_legacy_driver = af_audit_runtime::protected_transaction::legacy_consume_and_append;

    // 84. P30: the unified commit working set type is private.
    let forge_working_set = af_audit_runtime::witness::CommitAuthorityWorkingSet::default();

    // 85. P31: the single aggregate owner cannot be constructed externally
    // (private stream/ledger fields) -> E0451.
    let forge_protected_append_state =
        af_audit_runtime::protected_transaction::ProtectedAppendState {
            stream: todo!(),
            ledger: todo!(),
        };

    // 86. P31: the consumption single-use index is a private ledger field ->
    // E0603, so the index cannot be advanced without the aggregate commit.
    let tamper_consumption_index =
        af_audit_runtime::consumption::PermitConsumptionLedger::new().permit_index;

    // 87. P31: the AuditStream aggregate internals stay private -> E0451.
    let forge_audit_stream = af_audit_runtime::stream::AuditStream {
        key: todo!(),
        genesis: todo!(),
        records: todo!(),
        idempotency: todo!(),
        idempotency_material: todo!(),
    };

    // 88. P31: the single-publication driver error type is crate-internal ->
    // E0603; an external crate cannot name or forge the commit boundary.
    let _driver_error_type: af_audit_runtime::protected_transaction::AppendDriverError;

    // 89. P31: the single-swap commit driver is pub(crate), so the unified
    // coordinator cannot be bypassed by calling the engine directly -> E0603.
    let name_single_swap_driver = af_audit_runtime::protected_transaction::run_protected_append;

    // 90. P31: the witness constructor is a private associated function ->
    // E0603; a protected witness authority verdict cannot be forged.
    let name_witness_builder = af_audit_runtime::witness::TestCommitAuthority::build_witness;

    // 91. P31: the capability-domain side table lives behind the private
    // working set and cannot be edited externally -> E0603.
    let tamper_fact_domain = af_audit_runtime::witness::TestCommitAuthority::new()
        .working
        .fact_domains;

    // 92. P31: the sealed authority source revision tuple field is private ->
    // E0603; a current revision number cannot be self-asserted.
    let forge_source_revision = af_audit_runtime::authority_source::AuthoritySourceRevision(9);

    // 93. P31: the sealed operation consumption only has a pub(crate)
    // constructor, so the authoritative result cannot be fabricated -> E0603.
    let name_consumption_constructor =
        af_audit_runtime::consumption::VerifiedOperationConsumption::from_stored;

    // 94. P31: the mandatory admission permit (the shared commit guard) keeps
    // private fields and has no external literal -> E0451/E0616.
    let forge_admission_permit = af_audit_runtime::admission::ActionAdmissionPermit {
        permit_id: todo!(),
        action_id: todo!(),
        delivery_id: todo!(),
        exact_intent_digest: todo!(),
        run_id: todo!(),
        execution_epoch: todo!(),
        required_scope: todo!(),
        authority_revision: todo!(),
        owner_generation: todo!(),
        proof_id: todo!(),
        commit_generation: todo!(),
        bound_commitment: todo!(),
        cas_version: todo!(),
        provenance: todo!(),
    };

    // 95. P31: the coordinator's inner aggregate state is a private field ->
    // E0603; recovery lineage cannot be tampered by reaching inside.
    let p31_stream =
        AuditStream::new(AuditStreamKey::new("probe-p31", "recovery", "retain-standard").unwrap());
    let p31_coordinator =
        af_audit_runtime::protected_transaction::ProtectedAppendTransactionCoordinator::new(
            p31_stream,
            af_audit_runtime::consumption::PermitConsumptionLedger::new(),
        );
    let reach_inner_state = p31_coordinator.state;

    // 96. P31: a production-durable witness status cannot be self-asserted
    // because AuditCommitWitness has private fields -> E0451.
    let forge_production_witness = af_audit_runtime::witness::AuditCommitWitness {
        stream: todo!(),
        seq: todo!(),
        record_digest: todo!(),
        audit_append_identity: todo!(),
        action_id: todo!(),
        exact_intent_digest: todo!(),
        authority_proof_reference: todo!(),
        authority_revision: todo!(),
        run_id: todo!(),
        execution_epoch: todo!(),
        commit_generation: todo!(),
        status: af_audit_runtime::witness::CommitStatusLevel::ProductionDurableCommitVerified,
        provenance: todo!(),
    };

    let _ = call_removed_explicit_factory;
    let _ = forged_operation_binding;
    let _ = source_permit;
    let _ = forged_operation_from_string;
    let _ = forged_commit_target;
    let _ = call_authorization_commit_without_target;
    let _ = forged_commit_fact;
    let _ = protected_category_count;
    let _ = forged_pav;
    let _ = forged_p28_fault;
    let _ = foreign_permit;
    let _ = forged_domain;
    let _ = forged_boundary_value;
    let _ = forged_consumption;
    let _ = forged_consumption_record;
    let _ = call_mechanical_append;
    let _ = call_authority_context;
    let _ = call_boundary_mint;
    let _ = forged_pcv;
    let _ = forged_capability_fact;
    let _ = tamper_consumed_index;
    let _ = forged_p29_fault;
    let _ = claim_backend_authorized;
    let _ = forged_current_revision;
    let _ = call_current_revision_new;
    let _ = call_coordinator_ledger_loss;
    let _ = call_ledger_index_removal;
    let _ = call_domain_removal;
    let _ = call_fact_removal;
    let _ = call_store_takeover;
    let _ = forged_store_revision;
    let _ = touch_working_set;
    let _ = call_publish_driver;
    let _ = call_legacy_driver;
    let _ = forge_working_set;
    // P31 probe neutralization (the probes themselves fail to compile).
    let _ = forge_protected_append_state;
    let _ = tamper_consumption_index;
    let _ = forge_audit_stream;
    let _ = name_single_swap_driver;
    let _ = name_witness_builder;
    let _ = tamper_fact_domain;
    let _ = forge_source_revision;
    let _ = name_consumption_constructor;
    let _ = forge_admission_permit;
    let _ = reach_inner_state;
    let _ = forge_production_witness;

    // P32 probes 97-108: single-owner migration and protected-fact
    // classification private surface must stay invisible to a release crate.
    // 97. Private commit working set cannot be named externally.
    let name_working_set = af_audit_runtime::witness::CommitAuthorityWorkingSet::default();
    // 98. The commit working field is private.
    let reach_working_field = {
        let authority = af_audit_runtime::witness::TestCommitAuthority::new();
        authority.working.generation
    };
    // 99. The authoritative protection class map is private.
    let reach_protection_class_map = {
        let authority = af_audit_runtime::witness::TestCommitAuthority::new();
        authority.working.protection_class.len()
    };
    // 100. The aggregate driver error type is crate-internal.
    let name_append_driver_error =
        af_audit_runtime::protected_transaction::AppendDriverError::Structural(
            af_audit_runtime::tiv::TransactionIntegrityError::CandidateValidationFailed,
        );
    // 101. The single-swap driver cannot be named by a release crate.
    let name_aggregate_driver = af_audit_runtime::protected_transaction::run_protected_append;
    // 102. The ledger consumed index is private.
    let reach_ledger_consumed_index = {
        let ledger = af_audit_runtime::consumption::PermitConsumptionLedger::new();
        ledger.consumed.len()
    };
    // 103. The permit single-use index is private.
    let reach_ledger_permit_index = {
        let ledger = af_audit_runtime::consumption::PermitConsumptionLedger::new();
        ledger.permit_index.len()
    };
    // 104. The cfg(test) class-loss hook is absent in release.
    let call_class_loss_hook = {
        let mut authority = af_audit_runtime::witness::TestCommitAuthority::new();
        authority.simulate_protection_class_loss(1)
    };
    // 105. The shared fact inserter is a private function.
    let name_commit_fact_inserter =
        af_audit_runtime::witness::TestCommitAuthority::insert_commit_fact_working;
    // 106. The recorder no longer exposes a separate ledger field.
    let reach_removed_recorder_ledger = {
        let recorder = af_audit_runtime::recorder::AuditRecorder::new();
        recorder.permit_ledger.len()
    };
    // 107. An aggregate cannot be forged from externally supplied parts.
    let mut aggregate_with_forged_stream =
        af_audit_runtime::protected_transaction::ProtectedAppendState {
            stream: af_audit_runtime::stream::AuditStream::new(
                af_audit_runtime::stream::AuditStreamKey::new("forged", "forged", "forged")
                    .unwrap(),
            ),
            ledger: af_audit_runtime::consumption::PermitConsumptionLedger::new(),
        };
    // 108. The protection verdict is derived inside the witness module; the
    //      sealed witness provenance field is crate-private and cannot be read
    //      by an external dependent -> E0616.
    fn forged_unknown_as_general(witness: &af_audit_runtime::witness::AuditCommitWitness) -> &'static str {
        witness.provenance
    }
    let _ = name_working_set;
    let _ = reach_working_field;
    let _ = reach_protection_class_map;
    let _ = name_append_driver_error;
    let _ = name_aggregate_driver;
    let _ = reach_ledger_consumed_index;
    let _ = reach_ledger_permit_index;
    let _ = call_class_loss_hook;
    let _ = name_commit_fact_inserter;
    let _ = reach_removed_recorder_ledger;
    let _ = aggregate_with_forged_stream;
    let _ = forged_unknown_as_general;

    // P33 probes 109-120: the restricted local durable prototype keeps its
    // snapshot codec, recovery internals and reconstructors crate-private;
    // a release crate can only use the public store/sandbox surface and can
    // never forge snapshots, receipts or recovery outcomes.
    // 109. The snapshot codec module is private.
    let name_snapshot_type = af_audit_runtime::durable::snapshot::LocalDurableSnapshotV0;
    // 110. Stored-record DTOs are private.
    let name_stored_record = af_audit_runtime::durable::snapshot::StoredRecord;
    // 111. The local payload DTO is private.
    let name_local_payload = af_audit_runtime::durable::snapshot::LocalStatePayload;
    // 112. The snapshot byte cap lives in a private module.
    let read_snapshot_cap = af_audit_runtime::durable::snapshot::MAX_SNAPSHOT_BYTES;
    // 113. The recovery module (and its outcome internals) is private.
    let name_recovery_outcome = af_audit_runtime::durable::recovery::LocalRecoveryOutcome;
    // 114. Domain parse helper is private.
    let call_parse_domain = af_audit_runtime::durable::snapshot::parse_domain;
    // 115. The stream reconstructor is crate-internal.
    let call_stream_from_persisted = af_audit_runtime::stream::AuditStream::from_persisted;
    // 116. The ledger reconstructor is crate-internal.
    let call_ledger_from_persisted =
        af_audit_runtime::consumption::PermitConsumptionLedger::from_persisted;
    // 117. The consumption-record reconstructor is crate-internal.
    let call_record_from_persisted =
        af_audit_runtime::consumption::PermitConsumptionRecord::from_persisted;
    // 118. The aggregate single-swap driver remains crate-internal.
    let name_aggregate_driver = af_audit_runtime::protected_transaction::run_protected_append;
    // 119. Stored consumption DTO is private.
    let name_stored_consumption = af_audit_runtime::durable::snapshot::StoredConsumption;
    // 120. Stored envelope DTO is private.
    let name_stored_envelope = af_audit_runtime::durable::snapshot::StoredEnvelope;
    let _ = name_snapshot_type;
    let _ = name_stored_record;
    let _ = name_local_payload;
    let _ = read_snapshot_cap;
    let _ = name_recovery_outcome;
    let _ = call_parse_domain;
    let _ = call_stream_from_persisted;
    let _ = call_ledger_from_persisted;
    let _ = call_record_from_persisted;
    let _ = name_aggregate_driver;
    let _ = name_stored_consumption;
    let _ = name_stored_envelope;

    // P34 probes 121-132: the controlled crash-recovery machinery keeps its
    // supervised identities, handles, guard internals and reconstructors
    // private. A release crate can only drive the documented admission and
    // store surface and can never forge termination evidence, writer epochs,
    // recovery outcomes or production durability claims.
    // 121. A run identity's fields are crate-private: it cannot be built as a
    // struct literal or inspected by an external release crate.
    let name_forged_run_identity =
        |identity: af_audit_runtime::durable::crash::identity::CrashExperimentRunIdentity| {
            let _ = identity.test_run_id;
        };
    // 122. The supervised child handle has no externally constructible shape:
    // its process and identity fields are crate-private and cannot be named.
    let name_forged_child_handle =
        |handle: af_audit_runtime::durable::crash::supervisor::LocalCrashChildHandle| {
            let _ = handle.child;
        };
    // 123. A writer epoch cannot be minted through its tuple field.
    let name_forged_epoch = af_audit_runtime::durable::crash::writer::LocalWriterEpoch(999);
    // 124. The single-writer guard's private fields are not writable.
    let name_forged_guard =
        |mut guard: af_audit_runtime::durable::crash::writer::LocalSingleWriterGuard| {
            guard.lock_path = std::path::PathBuf::from("forged");
        };
    // 125. The lock record's fields are crate-private: it cannot be built as
    // a literal and only its validated constructor can produce one.
    let name_forged_lock_record =
        |record: af_audit_runtime::durable::crash::writer::WriterLockRecord| {
            let _ = record.test_run_id;
        };
    // 126. The private lock persistence helper is unreachable.
    let call_persist_lock = af_audit_runtime::durable::crash::writer::persist_lock;
    // 127. The private admission check helper is unreachable.
    let call_admission_check = af_audit_runtime::durable::crash::admission::check;
    // 128. The private sandbox containment helper is unreachable.
    let call_cleanup_containment = af_audit_runtime::durable::crash::cleanup::ensure_within;
    // 129. The P33 recovery reconstructor stays crate-internal.
    let call_p33_recover_from_bytes = af_audit_runtime::durable::recovery::recover_from_bytes;
    // 130. Private matrix model constants cannot be read externally.
    let read_matrix_run_constant = af_audit_runtime::p34_matrix::RUN;
    // 131. The process barrier's pipe-binding fields are crate-private, so a
    // release crate can name the ChildPipes type but never forge the barrier
    // wiring of a supervised child (the stdio halves have no public constructor).
    let name_child_pipes =
        |barrier: af_audit_runtime::durable::crash::barrier::ProcessBarrier<'_>| {
            let _ = barrier.run_token;
        };
    // 132. The instrumented store's private root cannot be set by a release crate.
    let name_crash_store =
        |mut store: af_audit_runtime::durable::crash::store::BarrierControlledTransactionStore| {
            store.root = std::path::PathBuf::from("forged");
        };

    // P35 kernel-local-writer closure (probes 133..144). Every target below is
    // a private construction, field, function or constant of the kernel-writer
    // commit path; the advisory lock itself offers no hostile-process defense.

    // 133. LocalKernelWriterGuard has all-private fields and no constructor but
    //      acquire(); even naming the held File field externally is rejected -> E0616.
    let read_guard_file =
        |guard: &af_audit_runtime::kernel_writer::LocalKernelWriterGuard| guard.file;
    // 134. VerifiedLocalLockIdentity is only produced by the held descriptor
    //      check; forging the (dev, inode) pair externally is rejected -> E0451.
    let forged_lock_identity =
        af_audit_runtime::kernel_writer::VerifiedLocalLockIdentity { device: 1, inode: 2 };
    // 135. The epoch-carrying WriterLockRecord fields are private; an external
    //      literal cannot forge owner epoch evidence -> E0451.
    let forged_writer_record =
        af_audit_runtime::durable::crash::writer::WriterLockRecord {
            test_run_id: String::new(),
            supervisor_identity: String::new(),
            store_identity: String::new(),
            owner_identity: String::new(),
            start_token: String::new(),
            writer_epoch: 999,
            pid: 0,
            child_role: String::new(),
        };
    // 136. The file store's pointer/generation bookkeeping is private; an
    //      external crate cannot plant committed state by writing generation -> E0616.
    let forge_file_store_generation =
        |mut store: af_audit_runtime::durable::LocalFileTransactionStorePrototype| {
            store.generation = 999;
        };
    // 137. Takeover run identities are only created through the validated
    //      constructor; a literal cannot forge supervised exit evidence -> E0451.
    let forged_run_identity =
        af_audit_runtime::durable::crash::identity::CrashExperimentRunIdentity {
            test_run_id: String::new(),
            child_role: loop {},
            store_identity: String::new(),
            sandbox_identity: String::new(),
            supervisor_identity: String::new(),
            start_token: String::new(),
            phase_token: String::new(),
            expected_executable: String::new(),
            process_lifecycle_state: loop {},
        };
    // 138. The guarded commit core is a private function; the only external
    //      success entry is commit_with_kernel_guard -> E0603.
    let call_commit_locked = af_audit_runtime::durable::store::commit_locked;
    // 139. The durable snapshot type lives in a crate-private module and cannot
    //      be named to forge recovery identity -> E0603.
    let name_snapshot_type = af_audit_runtime::durable::snapshot::LocalDurableSnapshotV0;
    // 140. Lock ownership state cannot be mutated: the released field is
    //      private, so a release cannot be undone by a release crate -> E0616.
    let mutate_guard_ownership =
        |mut guard: af_audit_runtime::kernel_writer::LocalKernelWriterGuard| {
            guard.released = false;
        };
    // 141. The internal lock-file opener is a private associated function;
    //      bypassing acquire() to open the lock directly is rejected -> E0624.
    let call_open_lock_file =
        af_audit_runtime::kernel_writer::LocalKernelWriterGuard::open_lock_file;
    // 142. Snapshot encoding is crate-internal; minting durable facts that an
    //      elevation would require is rejected -> E0624.
    let call_snapshot_encode =
        af_audit_runtime::durable::snapshot::LocalDurableSnapshotV0::encode;
    // 143. The directory sync helper that implements the fsync boundary is
    //      private; a compatibility shim cannot bypass or fake it -> E0603.
    //      (The MSRV declaration itself is enforced as a source/gate contract,
    //      not as a type boundary; see gate S-06/S-07.)
    let call_sync_dir = af_audit_runtime::durable::store::sync_dir;
    // 144. The authoritative pointer name constant is private; a release crate
    //      cannot name or move the pointer mechanism to open readiness -> E0603.
    let read_pointer_constant = af_audit_runtime::durable::store::POINTER_NAME;
    // 145. The P36 durable transaction index lives in a crate-private module;
    //      an external crate cannot name the index type to forge history -> E0603.
    let name_durable_index = af_audit_runtime::durable::tx_index::DurableTransactionIndex;
    // 146. Index entry material digests are crate-private fields; a release
    //      crate cannot rebind a transaction to different material -> E0451.
    let mutate_entry_material = |entry: af_audit_runtime::durable::DurableTransactionQuery| {
        if let af_audit_runtime::durable::DurableTransactionQuery::Found(found) = entry {
            found.material_digest_hex = "forged-digest".to_string();
        }
    };
    // 147. The committed-entry disposition enum is crate-private; an external
    //      crate cannot mint an alternative index disposition -> E0603.
    let name_entry_disposition =
        af_audit_runtime::durable::tx_index::TransactionDisposition::Committed;
    // 148. The V1 snapshot type is crate-private; a release crate cannot forge
    //      an AFP36LS1 frame that recovery would accept -> E0603.
    let name_v1_snapshot = af_audit_runtime::durable::snapshot_v1::LocalDurableSnapshotV1;
    // 149. The V1 store's disk head fields are private; planting an in-memory
    //      generation to bypass the disk read is rejected -> E0451.
    let forge_disk_generation =
        |mut store: af_audit_runtime::durable::LocalDurableTransactionStore| {
            store.disk_generation = 999;
        };
    // 150. The authoritative disk-pointer reader is a private function; an
    //      external crate cannot substitute its own head read -> E0603.
    let call_read_pointer = af_audit_runtime::durable::tx_store::read_pointer;
    // 151. The recovery corruption constructor is crate-private; an external
    //      crate cannot suppress a corruption verdict -> E0603.
    let call_corrupt_outcome = af_audit_runtime::durable::tx_store::corrupt_outcome;
    // 152. V1 snapshot encoding is a private associated function; minting
    //      durable frames outside the commit path is rejected -> E0624.
    let call_v1_encode =
        af_audit_runtime::durable::snapshot_v1::LocalDurableSnapshotV1::encode;
    // 153. Index entry construction is a private store method; no external
    //      caller can register a durable fact directly -> E0624.
    let call_build_index_entry =
        af_audit_runtime::durable::LocalDurableTransactionStore::build_index_entry;
    // 154. The durable error union is reachable only through the re-exported
    //      public path; the private tx_store module stays unreachable -> E0603.
    let name_private_error_module = af_audit_runtime::durable::tx_store::DurableTransactionError;
    // 155. The durable index carried by the store is a private field; an
    //      external crate cannot clear or replace transaction history -> E0451.
    let clear_store_index =
        |mut store: af_audit_runtime::durable::LocalDurableTransactionStore| {
            store.index = af_audit_runtime::durable::tx_index::DurableTransactionIndex::new();
        };
    // 156. No release surface method promotes local replay safety to external
    //      exactly-once; such a method does not exist -> E0599.
    let missing_exactly_once =
        |store: &af_audit_runtime::durable::LocalDurableTransactionStore| {
            store.claim_external_exactly_once()
        };
    // 157. P37: the retention module is crate-private; an external crate cannot
    //      name the retention root set type to forge a reclamation root -> E0603.
    let name_retention_root_set =
        af_audit_runtime::durable::retention::DurableRetentionRootSet;
    // 158. P37: the reclamation engine module is crate-private; an external
    //      crate cannot name a verified plan type to skip eligibility -> E0603.
    let name_reclamation_plan =
        af_audit_runtime::durable::reclamation::VerifiedReclamationPlan;
    // 159. P37: eligibility predicate results are crate-private fields; an
    //      external caller cannot flip a blocked decision to eligible -> E0616.
    let force_eligibility =
        |mut eligibility: af_audit_runtime::durable::ReclamationEligibility| {
            eligibility.eligible = true;
        };
    // 160. P37: no guardless file-removal method exists on the maintenance
    //      surface; an external caller cannot unlink a generation directly -> E0599.
    let unguarded_removal =
        |engine: &af_audit_runtime::durable::LocalHistoryMaintenance, path: &str| {
            engine.remove_generation_unchecked(path)
        };
    // 161. P37: the head snapshot loader used by eligibility is a private
    //      function; an external crate cannot substitute its own head read -> E0603.
    let call_private_head_loader =
        af_audit_runtime::durable::retention::load_v1_snapshot;
    // 162. P37: observed-head evidence fields are crate-private; an external
    //      crate cannot plant a synthetic high-water mark -> E0616.
    let plant_high_water =
        |mut evidence: af_audit_runtime::durable::LocalObservedHeadEvidence| {
            evidence.observed_generation = 999;
        };
    // 163. P37: the validated pointer reader is a crate-private function; an
    //      external crate cannot bypass pointer store-identity checks -> E0603.
    let call_private_pointer_reader =
        af_audit_runtime::durable::retention::read_validated_pointer;
    // 164. P37: inventory row fields are crate-private; an external crate
    //      cannot mark an unknown file safe to reclaim -> E0616.
    let mark_inventory_reclaimable =
        |mut row: af_audit_runtime::durable::FileReferenceRecord| {
            row.safe_to_reclaim = true;
        };
    // 165. P37: reclamation report fields are crate-private; an external crate
    //      cannot rewrite a PARTIAL outcome as COMPLETED -> E0616.
    let rewrite_maintenance_outcome =
        |mut report: af_audit_runtime::durable::ReclamationReport| {
            report.removed = vec!["generations/gen-1.snap".to_string()];
        };
    // 166. P37: the capacity module is crate-private; an external crate cannot
    //      name the reservation type to forge a budget approval -> E0603.
    let name_capacity_reservation =
        af_audit_runtime::durable::capacity::CapacityReservation;
    // 167. P37: no maintenance surface method claims production durability;
    //      such a method does not exist -> E0599.
    let missing_production_durability =
        |engine: &af_audit_runtime::durable::LocalHistoryMaintenance| {
            engine.claim_production_durability()
        };
    // 168. P37: no observation surface method claims hostile rollback
    //      protection; such a method does not exist -> E0599.
    let missing_rollback_protection =
        |evidence: &af_audit_runtime::durable::LocalObservedHeadEvidence| {
            evidence.hostile_rollback_protection_verified()
        };
    let _ = name_forged_run_identity;
    let _ = name_forged_child_handle;
    let _ = name_forged_epoch;
    let _ = name_forged_guard;
    let _ = name_forged_lock_record;
    let _ = call_persist_lock;
    let _ = call_admission_check;
    let _ = call_cleanup_containment;
    let _ = call_p33_recover_from_bytes;
    let _ = read_matrix_run_constant;
    let _ = name_child_pipes;
    let _ = name_crash_store;
    let _ = read_guard_file;
    let _ = forged_lock_identity;
    let _ = forged_writer_record;
    let _ = forge_file_store_generation;
    let _ = forged_run_identity;
    let _ = call_commit_locked;
    let _ = name_snapshot_type;
    let _ = mutate_guard_ownership;
    let _ = call_open_lock_file;
    let _ = call_snapshot_encode;
    let _ = call_sync_dir;
    let _ = read_pointer_constant;
    let _ = name_durable_index;
    let _ = mutate_entry_material;
    let _ = name_entry_disposition;
    let _ = name_v1_snapshot;
    let _ = forge_disk_generation;
    let _ = call_read_pointer;
    let _ = call_corrupt_outcome;
    let _ = call_v1_encode;
    let _ = call_build_index_entry;
    let _ = name_private_error_module;
    let _ = clear_store_index;
    let _ = missing_exactly_once;
    let _ = name_retention_root_set;
    let _ = name_reclamation_plan;
    let _ = force_eligibility;
    let _ = unguarded_removal;
    let _ = call_private_head_loader;
    let _ = plant_high_water;
    let _ = call_private_pointer_reader;
    let _ = mark_inventory_reclaimable;
    let _ = rewrite_maintenance_outcome;
    let _ = name_capacity_reservation;
    let _ = missing_production_durability;
    let _ = missing_rollback_protection;

    // 169. P38: a reader record's validated fields are private; an external
    //      crate cannot rewrite the store binding after construction -> E0616.
    let forge_reader_store =
        |mut record: af_audit_runtime::kernel_reader::ReaderLockRecord| {
            record.store_identity = "forged-store".to_string();
        };
    // 170. P38: the held reader descriptor is a private field; an external
    //      crate cannot steal the File to outlive the guard -> E0616.
    let steal_reader_descriptor =
        |guard: &af_audit_runtime::kernel_reader::LocalKernelReaderGuard| {
            guard.file
        };
    // 171. P38: the read-session module is crate-private; an external crate
    //      cannot name it to bypass the public session surface -> E0603.
    let name_private_read_session =
        af_audit_runtime::durable::read_session::VerifiedLocalReadSession;
    // 172. P38: the quiescence module is crate-private; an external crate
    //      cannot name its evidence type to forge a quiescence verdict -> E0603.
    let name_private_quiescence =
        af_audit_runtime::durable::quiescence::ReaderQuiescenceEvidence;
    // 173. P38: a verified generation handle owns a private decoded snapshot;
    //      an external crate cannot lift the snapshot out of the guard -> E0616.
    let lift_handle_snapshot =
        |handle: &af_audit_runtime::durable::VerifiedGenerationHandle| {
            &handle.snapshot
        };
    // 174. P38: snapshot view fields are private; an external crate cannot
    //      relabel an old view as the current authoritative head -> E0616.
    let relabel_view_current =
        |mut view: af_audit_runtime::durable::ReaderSnapshotView| {
            view.is_current_head = true;
        };
    // 175. P38: no guardless historical read method exists on the session;
    //      an external caller cannot skip the shared lock -> E0599.
    let guardless_historical_read =
        |session: &af_audit_runtime::durable::VerifiedLocalReadSession, generation: u64| {
            session.read_generation_unchecked(generation)
        };
    // 176. P38: no receipt-forging method exists; an external caller cannot
    //      mint a ReaderReadReceipt without a verified read -> E0599.
    let forge_read_receipt =
        |session: &af_audit_runtime::durable::VerifiedLocalReadSession| {
            session.forge_read_receipt()
        };
    // 177. P38: no raw descriptor accessor exists; an external caller cannot
    //      escape a File past the guard lifetime -> E0599.
    let escape_raw_descriptor =
        |guard: &af_audit_runtime::kernel_reader::LocalKernelReaderGuard| {
            guard.raw_descriptor()
        };
    // 178. P38: quiescence predicate fields are private; an external crate
    //      cannot flip a failed predicate to passed -> E0616.
    let flip_quiescence_predicate =
        |mut evidence: af_audit_runtime::durable::ReaderQuiescenceEvidence| {
            evidence.predicates = vec![("reader_quiescence".to_string(), true)];
        };
    // 179. P38: no hostile-isolation claim method exists on a reader guard;
    //      the overclaim has no producer -> E0599.
    let claim_hostile_isolation =
        |guard: &af_audit_runtime::kernel_reader::LocalKernelReaderGuard| {
            guard.claim_hostile_reader_isolation_verified()
        };
    // 180. P38: no production-linearization claim method exists on a session;
    //      the overclaim has no producer -> E0599.
    let claim_production_linearization =
        |session: &af_audit_runtime::durable::VerifiedLocalReadSession| {
            session.production_read_linearization_verified()
        };
    let _ = forge_reader_store;
    let _ = steal_reader_descriptor;
    let _ = name_private_read_session;
    let _ = name_private_quiescence;
    let _ = lift_handle_snapshot;
    let _ = relabel_view_current;
    let _ = guardless_historical_read;
    let _ = forge_read_receipt;
    let _ = escape_raw_descriptor;
    let _ = flip_quiescence_predicate;
    let _ = claim_hostile_isolation;
    let _ = claim_production_linearization;

    // 181. P39: a bootstrap session's fields are private; an external crate
    //      cannot construct a session to fake the guard boundary -> E0616.
    let construct_bootstrap_session =
        |root: std::path::PathBuf,
         store_identity: String,
         mode: af_audit_runtime::durable::BootstrapLockMode| {
            af_audit_runtime::durable::VerifiedLocalBootstrapSession {
                root,
                store_identity,
                mode,
                guard: forged_bootstrap_guard(),
                observed_head: None,
            }
        };
    // 182. P39: the observed-head field is private; an external caller cannot
    //      pretend a newer head was already validated -> E0616.
    let forge_observed_head =
        |mut session: af_audit_runtime::durable::VerifiedLocalBootstrapSession| {
            session.observed_head = Some(999)
        };
    // 183. P39: the held guard is a private field; an external crate cannot
    //      lift it out of the protected session -> E0616.
    let steal_bootstrap_guard =
        |session: &af_audit_runtime::durable::VerifiedLocalBootstrapSession| &session.guard;
    // 184. P39: the bootstrap module is crate-private; an external crate
    //      cannot name its phase tokens to forge a receipt -> E0603.
    let name_private_bootstrap_phase =
        af_audit_runtime::durable::bootstrap::phase::AFTER_BOOTSTRAP_LOCK;
    // 185. P39: a bootstrap receipt can only be minted inside the session; a
    //      struct literal from an external crate fails visibility -> E0616.
    let construct_bootstrap_receipt =
        |lock_inode: u64, snapshot_inode: u64| af_audit_runtime::durable::BootstrapReadReceipt {
            reader_scope_identity: "forged".to_string(),
            store_identity: "forged".to_string(),
            lock_mode: "BOOTSTRAP_LOCK_READONLY_EXISTING",
            version: "BOOTSTRAP_VERSION_V1",
            generation: Some(1),
            state_revision: Some(1),
            lock_device: 0,
            lock_inode,
            snapshot_device: 0,
            snapshot_inode,
            phases: vec![],
            evidence_level: "FORGED".to_string(),
        };
    // 186. P39: an observation's verdict field is private; an external crate
    //      cannot relabel a bounded observation as a production verdict -> E0616.
    let relabel_observation_verdict =
        |mut observation: af_audit_runtime::durable::ProtectedBootstrapObservation| {
            observation.verdict = "PRODUCTION_READ_LINEARIZABILITY_VERIFIED"
        };
    // 187. P39: snapshot views are private-constructor types; an external
    //      crate cannot mint a current-head view -> E0616.
    let construct_snapshot_view =
        |generation: u64| af_audit_runtime::durable::BootstrapSnapshotView {
            store_identity: "forged".to_string(),
            version: af_audit_runtime::durable::BootstrapVersion::V1,
            generation,
            state_revision: 1,
            index_digest: None,
            indexed_transactions: 0,
            snapshot_bytes: 0,
            file_device: 0,
            file_inode: 0,
        };
    // 188. P39: no guardless bootstrap method exists on the public session;
    //      an external caller cannot skip the shared lock -> E0599.
    let guardless_bootstrap =
        |session: &af_audit_runtime::durable::VerifiedLocalBootstrapSession| {
            session.bootstrap_unchecked()
        };
    // 189. P39: no shared-to-exclusive upgrade exists; an external caller
    //      cannot self-deadlock or bypass the non-blocking contract -> E0599.
    let upgrade_bootstrap_lock =
        |session: &af_audit_runtime::durable::VerifiedLocalBootstrapSession| {
            session.upgrade_to_exclusive()
        };
    // 190. P39: the private bootstrap module path is not nameable even though
    //      a public re-export exists -> E0603.
    let name_private_bootstrap_session =
        af_audit_runtime::durable::bootstrap::VerifiedLocalBootstrapSession;
    // 191. P39: a BOV diagnostic carries no hostile/production claim method;
    //      the overclaim has no producer -> E0599.
    let claim_bootstrap_linearization =
        |bov: af_audit_runtime::bov::BootstrapObservationViolation| {
            bov.production_linearization_verified()
        };
    // 192. P39: an external crate cannot mint a protected observation with a
    //      release-readiness field to open the gate -> E0616.
    let forge_release_readiness =
        |mut observation: af_audit_runtime::durable::ProtectedBootstrapObservation| {
            observation.release_readiness = "RELEASE_READY"
        };

    // 193. P40: a protected observation cannot be constructed externally; its
    //      fields are all private -> E0451.
    let construct_protected_observation = || af_audit_runtime::durable::ProtectedBootstrapObservation {
        version: af_audit_runtime::durable::BootstrapVersion::V1,
        verdict: "DURABLE_COMMITTED_V1",
        generation: None,
        state_revision: None,
        view: std::marker::PhantomData,
        receipt: std::marker::PhantomData,
    };
    // 194. P40: the reader guard has no public constructor; a struct literal
    //      references its private internals -> E0451.
    let forge_reader_guard = || af_audit_runtime::kernel_reader::LocalKernelReaderGuard {
        file: std::marker::PhantomData,
        record: std::marker::PhantomData,
    };
    // 195. P40: an admission classifier result cannot grant recovery
    //      authority; no such method exists on the observational enum -> E0599.
    let classifier_recovery_authority =
        |admission: af_audit_runtime::durable::BootstrapAdmission| {
            admission.grant_recovery_authority()
        };
    // 196. P40: a static classification cannot be turned into a store handle;
    //      the authority-free result has no handle constructor -> E0599.
    let static_to_handle =
        |obs: af_audit_runtime::durable::LegacyStaticObservation| obs.into_store_handle();
    // 197. P40: the private `bootstrap` module path is not nameable from an
    //      external release dependent -> E0603.
    let name_private_bootstrap_module =
        af_audit_runtime::durable::bootstrap::VerifiedLocalBootstrapSession;
    // 198. P40: the private `tx_store` module path is not nameable externally
    //      (the legacy V1 entry lives behind the durable facade) -> E0603.
    let name_private_tx_store = af_audit_runtime::durable::tx_store::HeadPointer;
    // 199. P40: a cfg(test)-only test module is unreachable in a release build
    //      of an external dependent -> E0603.
    let name_test_only_module = af_audit_runtime::durable::bootstrap::tests;
    // 200. P40: a reader record's private identity fields cannot be forged or
    //      mutated through a struct literal -> E0451.
    let forge_reader_record = || af_audit_runtime::kernel_reader::ReaderLockRecord {
        store_identity: String::new(),
        owner_identity: String::new(),
        test_run_id: String::new(),
        reader_scope_identity: String::new(),
        pid: 0,
    };
    // 201. P40: a static V0 classification cannot fabricate transaction index
    //      state; it exposes no state/handle accessor -> E0599.
    let fabricate_v0_index =
        |obs: af_audit_runtime::durable::LegacyStaticObservation| obs.reconstruct_state();
    // 202. P40: a protected read receipt cannot be minted externally; its
    //      lock/phase internals are private -> E0451.
    let forge_read_receipt =
        || af_audit_runtime::durable::BootstrapReadReceipt { lock_device: 0 };
    // 203. P40: an observational classifier cannot emit a production recovery
    //      verdict; no such producer exists -> E0599.
    let classifier_production_verdict =
        |access: af_audit_runtime::durable::BootstrapAccessVerdict| {
            access.production_recovery_verdict()
        };
    // 204. P40: a local static observation cannot be promoted to a production
    //      read-linearization claim; no such method exists -> E0599.
    let claim_static_linearization =
        |obs: af_audit_runtime::durable::LegacyStaticObservation| {
            obs.production_linearization_verified()
        };
    // 205. P41: a verified fresh namespace cannot be constructed externally;
    //      its fields are private and it has no public constructor -> E0451.
    let construct_fresh_namespace =
        || af_audit_runtime::durable::genesis::VerifiedFreshNamespace {
            canonical_root: std::marker::PhantomData,
        };
    // 206. P41: a sealed genesis admission cannot be forged by struct literal;
    //      all of its fields are crate-private -> E0451.
    let forge_genesis_admission =
        || af_audit_runtime::durable::genesis::GenesisAdmission { fresh: std::marker::PhantomData };
    // 207. P41: an observational store hint has no method that mints genesis
    //      authority; observation is never an admission -> E0599.
    let hint_to_admission =
        |hint: af_audit_runtime::durable::genesis::ObservedStoreHint| {
            hint.grant_genesis_admission()
        };
    // 208. P41: a genesis request identity has private digest fields and no
    //      public literal constructor -> E0451.
    let forge_request_identity =
        || af_audit_runtime::durable::genesis::GenesisRequestIdentity {
            digest: String::new(),
        };
    // 209. P41: a genesis identity has a private digest and no public literal
    //      constructor -> E0451.
    let forge_genesis_identity =
        || af_audit_runtime::durable::genesis::GenesisIdentity {
            digest: String::new(),
        };
    // 210. P41: the crate-private genesis publication entry point is not
    //      nameable by an external release dependent -> E0603.
    let name_private_publish =
        af_audit_runtime::durable::genesis::publication::publish_locked;
    // 211. P41: the split O_EXCL creation step is crate-private, so an
    //      external dependent cannot bypass the first-creation contract -> E0603.
    let name_private_create_object =
        af_audit_runtime::durable::genesis::GenesisLockGuard::create_object;
    // 212. P41: a local genesis receipt has private fields and no public
    //      literal constructor -> E0451.
    let forge_genesis_receipt =
        || af_audit_runtime::durable::genesis::LocalGenesisReceipt {
            store_identity: String::new(),
        };
    // 213. P41: the fresh-namespace constructor is crate-private; the gate is
    //      the sole producer and cannot be reached externally -> E0603.
    let name_private_fresh_ctor =
        af_audit_runtime::durable::genesis::VerifiedFreshNamespace::new;
    // 214. P41: a GNV diagnostic exposes no production-trust method; a local
    //      genesis identity is not a production identity -> E0599.
    let gnv_production_trust =
        |gnv: af_audit_runtime::gnv::GenesisNamespaceViolation| {
            gnv.production_trust_verified()
        };
    // 215. P41: the genesis lock guard has no public non-exclusive creator;
    //      the O_EXCL first-creation boundary cannot be bypassed -> E0599.
    let lock_without_o_excl =
        |guard: af_audit_runtime::durable::genesis::GenesisLockGuard| {
            guard.create_without_o_excl()
        };
    // 216. P41: a local genesis receipt cannot be promoted to a production
    //      durable ACK; no such producer exists on the local type -> E0599.
    let receipt_to_production_ack =
        |receipt: af_audit_runtime::durable::genesis::LocalGenesisReceipt| {
            receipt.production_durable_ack()
        };
    // 217. P42: a sealed genesis handoff cannot be forged by an external
    //      release dependent; its fields are crate-private -> E0451.
    let forge_handoff = || af_audit_runtime::durable::genesis::VerifiedGenesisHandoff {
        request: unreachable!(),
    };
    // 218. P42: a verified genesis lineage token cannot be built by struct
    //      literal outside the crate; its fields are crate-private -> E0451.
    let forge_lineage = || af_audit_runtime::durable::genesis::GenesisLineage {
        canonical_root: unreachable!(),
    };
    // 219. P42: the handoff constructor is crate-private; an external caller
    //      cannot mint an unauthorized first-commit capability -> E0624.
    let name_private_handoff_ctor =
        af_audit_runtime::durable::genesis::VerifiedGenesisHandoff::new;
    // 220. P42: the lineage constructor is crate-private and unreachable by an
    //      external release dependent -> E0624.
    let name_private_lineage_ctor = af_audit_runtime::durable::genesis::GenesisLineage::new;
    // 221. P42: a reclamation plan cannot be forged externally to delete the
    //      generation-1 genesis proof; the plan fields are crate-private -> E0451.
    let forge_reclamation_plan = || af_audit_runtime::durable::VerifiedReclamationPlan {
        store_identity: String::new(),
    };
    // 222. P42: reclamation eligibility cannot be fabricated to mark the
    //      genesis root removable; its fields are crate-private -> E0451.
    let forge_eligibility = || af_audit_runtime::durable::ReclamationEligibility {
        relative_path: String::new(),
    };
    // 223. P42: a genesis receipt cannot be constructed as if it were an
    //      ordinary business commit receipt; private fields -> E0451.
    let forge_genesis_receipt_p42 =
        || af_audit_runtime::durable::genesis::LocalGenesisReceipt {
            store_identity: String::new(),
        };
    // 224. P42: the crate-private recovered-receipt constructor is not
    //      nameable by an external release dependent -> E0624.
    let name_private_recovered_ctor =
        af_audit_runtime::durable::genesis::LocalGenesisReceipt::recovered;
    // 225. P42: a GHV diagnostic exposes no production-authority method;
    //      local continuity is not production authority -> E0599.
    let ghv_production_authority =
        |ghv: af_audit_runtime::ghv::GenesisHandoffViolation| {
            ghv.production_authority_verified()
        };
    // 226. P42: a partial-genesis verdict cannot be relabelled as a fresh
    //      store; no such inference method exists -> E0599.
    let partial_as_fresh =
        |verdict: af_audit_runtime::durable::genesis::GenesisResolutionVerdict| {
            verdict.infer_fresh_store()
        };
    // 227. P42: a handoff violation cannot claim production durable-commit
    //      authority; there is no such producer on the local type -> E0599.
    let ghv_production_commit =
        |ghv: af_audit_runtime::ghv::GenesisHandoffViolation| {
            ghv.as_production_durable_commit()
        };
    // 228. P42: a verified handoff cannot be promoted to a production durable
    //      commit; the local type has no such producer -> E0599.
    let handoff_to_production_commit =
        |handoff: af_audit_runtime::durable::genesis::VerifiedGenesisHandoff| {
            handoff.production_durable_commit()
        };

    // 229. P43: a sealed store authority cannot be forged externally; all
    //      fields are private and there is no public constructor -> E0451.
    let forge_store_authority =
        || af_audit_runtime::durable::VerifiedLocalStoreAuthority {
            canonical_root: std::path::PathBuf::new(),
            store_identity: String::new(),
            request_identity: String::new(),
            genesis_identity: String::new(),
            owner_identity: String::new(),
            initial_epoch: 1,
            proof_generation: 1,
            proof_relative_path: String::new(),
            proof_digest_hex: String::new(),
            head_generation: 1,
            lock_device: 0,
            lock_inode: 0,
            provenance: String::new(),
        };
    // 230. P43: the authority's private canonical-root field is not
    //      nameable by an external release dependent -> E0616.
    fn read_authority_root(
        authority: &af_audit_runtime::durable::VerifiedLocalStoreAuthority,
    ) -> &std::path::Path {
        &authority.canonical_root
    }
    // 231. P43: the authority's sealed proof digest is not externally
    //      readable -> E0616.
    fn read_authority_digest(
        authority: &af_audit_runtime::durable::VerifiedLocalStoreAuthority,
    ) -> &str {
        &authority.proof_digest_hex
    }
    // 232. P43: the snapshot codec module stays crate-private; an external
    //      dependent cannot encode V1 frames directly -> E0603.
    let name_v1_encode =
        af_audit_runtime::durable::snapshot_v1::LocalDurableSnapshotV1::encode;
    // 233. P43: the V1 snapshot->handle constructor is crate-private -> E0624.
    let name_handle_from_snapshot =
        af_audit_runtime::durable::LocalDurableTransactionStore::handle_from_v1_snapshot;
    // 234. P43: the crate-private locked V1 algorithm cannot be named
    //      externally, bypassing the authority entry -> E0624.
    let name_v1_locked_algorithm =
        af_audit_runtime::durable::LocalDurableTransactionStore::commit_idempotent_locked;
    // 235. P43: the V0 payload derivation helper is crate-private -> E0624.
    let name_v0_payload_derivation =
        af_audit_runtime::durable::LocalFileTransactionStorePrototype::derive_payload;
    // 236. P43: the private V0 write engine cannot be named externally ->
    //      E0624.
    let name_v0_locked_engine =
        af_audit_runtime::durable::LocalFileTransactionStorePrototype::commit_locked;
    // 237. P43: a GAV violation cannot claim production authority; no such
    //      method exists on the diagnostic -> E0599.
    let gav_production_authority =
        |gav: af_audit_runtime::gav::GlobalAuthorityViolation| {
            gav.production_authority_verified()
        };
    // 238. P43: a GAV violation cannot be relabelled as hostile-UID proof;
    //      no such inference method exists -> E0599.
    let gav_hostile_proof =
        |gav: af_audit_runtime::gav::GlobalAuthorityViolation| gav.hostile_uid_proof();
    // 239. P43: the P43 matrix cannot be rewritten to claim power-loss
    //      durability; the diagnostic exposes no such producer -> E0599.
    let gav_power_loss =
        |gav: af_audit_runtime::gav::GlobalAuthorityViolation| gav.power_loss_durable();
    // 240. P43: a sealed authority cannot be promoted to a production durable
    //      root; the local type carries no such producer -> E0599.
    let authority_to_production =
        |authority: af_audit_runtime::durable::VerifiedLocalStoreAuthority| {
            authority.as_production_authority()
        };
    let _ = construct_bootstrap_session;
    let _ = forge_observed_head;
    let _ = steal_bootstrap_guard;
    let _ = name_private_bootstrap_phase;
    let _ = construct_bootstrap_receipt;
    let _ = relabel_observation_verdict;
    let _ = construct_snapshot_view;
    let _ = guardless_bootstrap;
    let _ = upgrade_bootstrap_lock;
    let _ = name_private_bootstrap_session;
    let _ = claim_bootstrap_linearization;
    let _ = forge_release_readiness;
    let _ = construct_protected_observation;
    let _ = forge_reader_guard;
    let _ = classifier_recovery_authority;
    let _ = static_to_handle;
    let _ = name_private_bootstrap_module;
    let _ = name_private_tx_store;
    let _ = name_test_only_module;
    let _ = forge_reader_record;
    let _ = fabricate_v0_index;
    let _ = forge_read_receipt;
    let _ = classifier_production_verdict;
    let _ = claim_static_linearization;
    let _ = construct_fresh_namespace;
    let _ = forge_genesis_admission;
    let _ = hint_to_admission;
    let _ = forge_request_identity;
    let _ = forge_genesis_identity;
    let _ = name_private_publish;
    let _ = name_private_create_object;
    let _ = forge_genesis_receipt;
    let _ = name_private_fresh_ctor;
    let _ = gnv_production_trust;
    let _ = lock_without_o_excl;
    let _ = receipt_to_production_ack;
    let _ = forge_handoff;
    let _ = forge_lineage;
    let _ = name_private_handoff_ctor;
    let _ = name_private_lineage_ctor;
    let _ = forge_reclamation_plan;
    let _ = forge_eligibility;
    let _ = forge_genesis_receipt_p42;
    let _ = name_private_recovered_ctor;
    let _ = ghv_production_authority;
    let _ = partial_as_fresh;
    let _ = ghv_production_commit;
    let _ = handoff_to_production_commit;
    // P43 probes 229..240.
    let _ = forge_store_authority;
    let _ = read_authority_root;
    let _ = read_authority_digest;
    let _ = name_v1_encode;
    let _ = name_handle_from_snapshot;
    let _ = name_v1_locked_algorithm;
    let _ = name_v0_payload_derivation;
    let _ = name_v0_locked_engine;
    let _ = gav_production_authority;
    let _ = gav_hostile_proof;
    let _ = gav_power_loss;
    let _ = authority_to_production;

    // 241. P44: the historical V0 fixture writer no longer exists on the
    //      release library -> E0599 method-not-found on the public type.
    let p44_name_v0_fixture =
        af_audit_runtime::durable::LocalFileTransactionStorePrototype::publish_historical_v0_fixture;
    // 242. P44: the historical V1 fixture writer is likewise removed -> E0599.
    let p44_name_v1_fixture =
        af_audit_runtime::durable::LocalDurableTransactionStore::publish_historical_v1_fixture;
    // 243. P44: the public pure frame encoder exposes no filesystem publisher.
    let p44_frame_publisher =
        |frame: af_audit_runtime::durable::LegacyV0Frame| frame.publish_to_store();
    // 244. P44: genesis lock object creation is crate-private -> E0624.
    let p44_genesis_create_object =
        af_audit_runtime::durable::genesis::GenesisLockGuard::create_object;
    // 245. P44: exclusive genesis lock acquisition is crate-private -> E0624.
    let p44_genesis_acquire_exclusive =
        af_audit_runtime::durable::genesis::GenesisLockGuard::acquire_exclusive;
    // 246. P44: the strong containment helper lives in a private module; an
    //      unregistered cleanup bypass cannot name it -> E0603.
    let p44_private_containment = af_audit_runtime::durable::store::ensure_within;
    // 247. P44: pre-publish authority revalidation is crate-private -> E0624.
    let p44_authority_revalidation =
        |authority: af_audit_runtime::durable::VerifiedLocalStoreAuthority| {
            authority.revalidate_for_commit
        };
    // 248. P44: proof-intact verification is crate-private -> E0624.
    let p44_proof_intact =
        |authority: af_audit_runtime::durable::VerifiedLocalStoreAuthority| authority.verify_proof_intact;
    // 249. P44: authority construction from lineage is crate-private -> E0624.
    let p44_authority_from_lineage =
        af_audit_runtime::durable::VerifiedLocalStoreAuthority::from_lineage;
    // 250. P44: the unpublishable testkit is not a dependency and cannot be
    //      resolved through the release library -> E0432/E0433.
    let p44_testkit_name = af_audit_runtime_testkit::publish_historical_v1_fixture;
    // 251. P44: a pure legacy frame cannot be promoted to production
    //      authority; no such producer exists -> E0599.
    let p44_frame_to_production =
        |frame: af_audit_runtime::durable::LegacyV1Frame| frame.as_production_authority();
    // 252. P44: local frame integrity is not power-loss durability; no such
    //      producer exists -> E0599.
    let p44_frame_to_power_loss =
        |frame: af_audit_runtime::durable::LegacyV0Frame| frame.as_power_loss_durability();

    // 253. P45: the file-identity module is crate-private; an external
    //      release dependent cannot name it -> E0603.
    let p45_identity_module = af_audit_runtime::durable::identity::identity_of;
    // 254. P45: the provenance classifier module is crate-private; only its
    //      re-exported entry point is public -> E0603.
    let p45_provenance_module =
        af_audit_runtime::durable::provenance::classify_store_provenance;
    // 255. P45: FileIdentity fields are private; an external struct literal
    //      cannot forge an identity -> E0451.
    let p45_forged_file_identity = af_audit_runtime::durable::FileIdentity {
        device: 0,
        inode: 0,
    };
    // 256. P45: reading the private inode field of a captured identity is
    //      rejected -> E0616.
    let p45_identity_field = |identity: af_audit_runtime::durable::FileIdentity| identity.inode;
    // 257. P45: sandbox layout constants stay crate-private; an unregistered
    //      cleanup path cannot name the generation directory -> E0603.
    let p45_generation_dir = af_audit_runtime::durable::store::GEN_DIR;
    // 258. P45: no unchecked cleanup entry exists on the public durable
    //      surface; every cleanup routes through provenance -> E0599.
    let p45_cleanup_bypass =
        af_audit_runtime::durable::LocalFileTransactionStorePrototype::safe_cleanup_unchecked;
    // 259. P45: the private revalidation helper cannot be reached through its
    //      private module -> E0603.
    let p45_private_revalidation =
        af_audit_runtime::durable::identity::revalidate_candidate;
    // 260. P45: a provenance report cannot be forged externally because its
    //      fields are all private -> E0451.
    let p45_forged_report = af_audit_runtime::durable::StoreProvenanceReport {
        classification: af_audit_runtime::durable::StoreProvenance::UnknownProvenance,
        evidence_source: vec![],
        identity_verified: false,
        integrity_verified: false,
        cleanup_authorized: false,
        allowed_file_classes: vec![],
        blocked_file_classes: vec![],
        reason: "forged",
        diagnostic: af_audit_runtime::cpv::CleanupProvenanceViolation::UnknownProvenanceFailClosed,
        pointer_generation: None,
        pointer_store_identity: None,
    };
    // 261. P45: the CPV registry is closed; an invented variant does not
    //      resolve -> E0599.
    let p45_invented_cpv = af_audit_runtime::cpv::CleanupProvenanceViolation::NotARealViolation;
    // 262. P45: the pointer file name is a crate-private constant; external
    //      cleanup code cannot hard-code store layout -> E0603.
    let p45_pointer_constant = af_audit_runtime::durable::store::POINTER_NAME;
    // 263. P45: the unpublishable testkit is not a release dependency and
    //      cannot be resolved through the release library -> E0433.
    let p45_testkit_path = af_audit_runtime_testkit::publish_historical_v1_fixture;
    // 264. P45: plan-time identities captured by the maintenance engine are
    //      private; external code cannot inspect or forge them -> E0616.
    let p45_plan_identities = |engine: af_audit_runtime::durable::LocalHistoryMaintenance| {
        engine.planned_identities
    };
    let _ = p44_name_v0_fixture;
    let _ = p44_name_v1_fixture;
    let _ = p44_frame_publisher;
    let _ = p44_genesis_create_object;
    let _ = p44_genesis_acquire_exclusive;
    let _ = p44_private_containment;
    let _ = p44_authority_revalidation;
    let _ = p44_proof_intact;
    let _ = p44_authority_from_lineage;
    let _ = p44_testkit_name;
    let _ = p44_frame_to_production;
    let _ = p44_frame_to_power_loss;
    let _ = p45_identity_module;
    let _ = p45_provenance_module;
    let _ = p45_forged_file_identity;
    let _ = p45_identity_field;
    let _ = p45_generation_dir;
    let _ = p45_cleanup_bypass;
    let _ = p45_private_revalidation;
    let _ = p45_forged_report;
    let _ = p45_invented_cpv;
    let _ = p45_pointer_constant;
    let _ = p45_testkit_path;
    let _ = p45_plan_identities;

    // 265. P46: the cleanup exclusion guard holds private fields; an
    //      external struct literal cannot forge a held-domain guard -> E0451.
    let p46_forged_exclusion_guard = af_audit_runtime::durable::CleanupExclusionGuard {
        file: None,
        lock_path: std::path::PathBuf::new(),
        observation:
            af_audit_runtime::durable::CleanupLockObservation::AbsentNoCooperativeWriter,
        released: false,
    };
    // 266. P46: the CMV registry is closed; an invented variant does not
    //      resolve -> E0599.
    let p46_invented_cmv =
        af_audit_runtime::cmv::CleanupMutationViolation::NotARealLinearizationViolation;
    // 267. P46: the exclusion module itself stays crate-private; only its
    //      re-exported types are reachable -> E0603.
    let p46_private_exclusion_module = af_audit_runtime::durable::exclusion::CleanupExclusionGuard;
    // 268. P46: the NO_CANDIDATES outcome constructor is crate-private so
    //      external code cannot mint a no-op verdict -> E0603.
    let p46_private_no_candidates =
        af_audit_runtime::durable::CleanupLinearizationOutcome::no_candidates;
    // 269. P46: the CLEANUP_COMPLETED constructor is equally crate-private
    //      -> E0603.
    let p46_private_completed = af_audit_runtime::durable::CleanupLinearizationOutcome::completed;
    // 270. P46: lock identity construction from raw metadata is an
    //      in-crate capability -> E0603.
    let p46_private_lock_identity =
        af_audit_runtime::kernel_writer::VerifiedLocalLockIdentity::from_metadata;
    // 271. P46: the F56/T32 matrix exposes only its two real constructors;
    //      an invented projection function does not resolve -> E0599.
    let p46_invented_matrix_fn = af_audit_runtime::p46_matrix::linearization_closure_disposition;
    // 272. P46: cleanup outcome kinds are a closed enum; an invented kind
    //      cannot be named externally -> E0599.
    let p46_invented_outcome_kind =
        af_audit_runtime::durable::CleanupOutcomeKind::StoreHealthyCertified;
    // 273. P46: lock observation types are reachable only through the
    //      re-export, not the private module path -> E0603.
    let p46_private_observation_path =
        af_audit_runtime::durable::exclusion::CleanupLockObservation;
    // 274. P46: guard release is an internal Drop protocol, not an external
    //      mutation entry -> E0624.
    let p46_private_release = |guard: af_audit_runtime::durable::CleanupExclusionGuard| {
        guard.release_internal()
    };
    // 275. P46: a linearization outcome cannot be forged externally because
    //      every field is private -> E0451.
    let p46_forged_outcome = af_audit_runtime::durable::CleanupLinearizationOutcome {
        kind: af_audit_runtime::durable::CleanupOutcomeKind::NoCandidates,
        lock_observation:
            af_audit_runtime::durable::CleanupLockObservation::AbsentNoCooperativeWriter,
        candidate_count: 0,
        removed: vec![],
        provenance_classification: None,
    };
    // 276. P46: the verdict kind is exposed only through an accessor; direct
    //      private field reads stay impossible -> E0616.
    let p46_private_kind_field = |outcome: af_audit_runtime::durable::CleanupLinearizationOutcome| {
        outcome.kind
    };
    // 277. Evidence publisher fields are private; a forged publisher cannot
    //      be constructed -> E0451.
    let eev_forged_publisher = af_audit_runtime::evidence_epoch::EvidencePublisher {
        root: std::path::PathBuf::new(),
    };
    // 278. A published generation cannot be minted by struct literal -> E0451.
    let eev_forged_published = af_audit_runtime::evidence_epoch::PublishedGeneration {
        generation_id: String::new(),
    };
    // 279. There is no untrusted manifest authority constructor -> E0599.
    let eev_forged_authority =
        af_audit_runtime::evidence_epoch::EvidencePublisher::from_untrusted_manifest_authority();
    // 280. An unvalidated sidecar cannot be upgraded to a verified binding
    //      -> E0599.
    let eev_upgrade_sidecar =
        af_audit_runtime::evidence_epoch::PublishedGeneration::upgrade_unvalidated_sidecar();
    // 281. Logical launch identity has no unchecked constructor -> E0599.
    let eev_forged_launch =
        af_audit_runtime::evidence_epoch::logical_launch_id_unchecked("forged");
    // 282. Published artifact metadata cannot be rewritten -> E0599.
    let eev_set_digest =
        af_audit_runtime::evidence_epoch::PublishedGeneration::set_artifact_digest("x", "y");
    // 283. A process observation cannot be forged by struct literal -> E0451.
    let eev_forged_receipt = af_audit_runtime::evidence_epoch::LaunchObservation {
        child_pid: 1,
    };
    // 284. Raw output verification has no unchecked constructor -> E0599.
    let eev_forged_raw =
        af_audit_runtime::evidence_epoch::LaunchObservation::verify_raw_unchecked();
    // 285. There is no latest-alias loader -> E0599.
    let eev_load_latest =
        af_audit_runtime::evidence_epoch::PublishedGeneration::load_latest(std::path::Path::new("."));
    // 286. Publication cannot be committed without validation -> E0599.
    let eev_publish_unchecked =
        af_audit_runtime::evidence_epoch::EvidencePublisher::publish_unchecked(std::path::Path::new("."));
    // 287. Hostile same-UID protection cannot be certified -> E0599.
    let eev_certify_hostile =
        af_audit_runtime::evidence_epoch::EvidencePublisher::certify_hostile_same_uid_protection();
    // 288. Real power-loss durability cannot be certified -> E0599.
    let eev_certify_power =
        af_audit_runtime::evidence_epoch::EvidencePublisher::certify_power_loss_durability();
    let _ = p46_forged_exclusion_guard;
    let _ = p46_invented_cmv;
    let _ = p46_private_exclusion_module;
    let _ = p46_private_no_candidates;
    let _ = p46_private_completed;
    let _ = p46_private_lock_identity;
    let _ = p46_invented_matrix_fn;
    let _ = p46_invented_outcome_kind;
    let _ = p46_private_observation_path;
    let _ = p46_private_release;
    let _ = p46_forged_outcome;
    let _ = p46_private_kind_field;
    let _ = eev_forged_publisher;
    let _ = eev_forged_published;
    let _ = eev_forged_authority;
    let _ = eev_upgrade_sidecar;
    let _ = eev_forged_launch;
    let _ = eev_set_digest;
    let _ = eev_forged_receipt;
    let _ = eev_forged_raw;
    let _ = eev_load_latest;
    let _ = eev_publish_unchecked;
    let _ = eev_certify_hostile;
    let _ = eev_certify_power;
}

fn forged_bootstrap_guard() -> af_audit_runtime::kernel_reader::LocalKernelReaderGuard {
    // The guard type itself has no public constructor: referencing it here
    // only names a type, while probe 181's struct literal fails on the
    // private fields of the session before this helper could matter.
    unreachable!("no public constructor exists for a reader guard")
}

fn forged_boundary() -> af_audit_runtime::capability::TestModelAuthorityBoundary {
    af_audit_runtime::capability::TestModelAuthorityBoundary::mint()
}
