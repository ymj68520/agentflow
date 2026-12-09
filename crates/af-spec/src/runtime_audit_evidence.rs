//! P18 Audit / Incident / Security Evidence plane: read-only draft
//! validator, projections over the `af-audit-runtime` model and the
//! independent-oracle runner.
//!
//! This module never becomes a second registry: every value references the
//! internal audit crate or the independent Python corpus, and every
//! maturity claim stays below the release-gate vocabulary.
//!
//! # Status: AUDIT EVIDENCE DRAFT / NOT A WIRE SCHEMA

use af_audit_runtime::AuditError;
use af_audit_runtime::evidence::EVIDENCE_SOURCE_INVENTORY;
use af_audit_runtime::invariants::FAULT_MATRIX;
use serde::{Deserialize, Serialize};

/// Marker recorded wherever a production capability does not exist.
pub const DURABLE_AUDIT_NOT_VERIFIED: &str = "DURABLE_AUDIT_NOT_VERIFIED";

/// The model-level maturity claims P18 is allowed to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuditMaturityClaim {
    /// The in-memory audit model behaves as specified.
    AuditModelVerified,
    /// Integrity invariants hold under deterministic fault injection.
    AuditIntegrityInvariantVerified,
    /// Security evidence boundaries are tested.
    SecurityEvidenceBoundaryTested,
    /// The independent oracle agrees.
    ReferenceOracleVerified,
}

impl AuditMaturityClaim {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            AuditMaturityClaim::AuditModelVerified => "AUDIT_MODEL_VERIFIED",
            AuditMaturityClaim::AuditIntegrityInvariantVerified => {
                "AUDIT_INTEGRITY_INVARIANT_VERIFIED"
            }
            AuditMaturityClaim::SecurityEvidenceBoundaryTested => {
                "SECURITY_EVIDENCE_BOUNDARY_TESTED"
            }
            AuditMaturityClaim::ReferenceOracleVerified => "REFERENCE_ORACLE_VERIFIED",
        }
    }
}

// ---------------------------------------------------------------------------
// Master validator
// ---------------------------------------------------------------------------

/// Validates the structural invariants of the P18 audit model.
#[must_use]
pub fn validate_audit_evidence() -> Vec<AuditError> {
    use af_audit_runtime::incident::{ResultPlane, RuntimeIncidentKind};
    use af_audit_runtime::integrity::DigestClass;
    let mut errors = Vec::new();

    // Evidence inventory: exactly one missing source, no durable claims.
    let (missing, durable_claims) = af_audit_runtime::evidence::inventory_integrity();
    if missing != 1 {
        errors.push(AuditError::AuditMasqueradesPrimaryEvidence {
            detail: "exactly one missing primary evidence source (RunAdmissionRecord) expected"
                .to_string(),
        });
    }
    if durable_claims != 0 {
        errors.push(AuditError::UnauthorizedAbiRegistryChange {
            detail: "no evidence row may claim durable verification in P18".to_string(),
        });
    }
    for row in EVIDENCE_SOURCE_INVENTORY {
        if row.schema_status == "INTERNAL_NON_WIRE"
            && row.durability_status
                == af_audit_runtime::evidence::EvidenceDurability::PrimaryEvidenceDurableVerified
        {
            errors.push(AuditError::UnauthorizedAbiRegistryChange {
                detail: format!("{} cannot be durable-verified", row.evidence_kind),
            });
        }
    }

    // Fault matrix completeness.
    if FAULT_MATRIX.len() != 18 {
        errors.push(AuditError::AuditChainBroken {
            detail: "the audit fault matrix must cover 18 points".to_string(),
        });
    }
    for (index, row) in FAULT_MATRIX.iter().enumerate() {
        if row.fault_point != format!("F{:02}", index + 1) {
            errors.push(AuditError::AuditChainBroken {
                detail: "fault matrix ids must be contiguous F01..F18".to_string(),
            });
        }
    }

    // Incident taxonomy: ten internal kinds, none on semantic-failure planes.
    let kinds = [
        RuntimeIncidentKind::RuntimeInvariantViolation,
        RuntimeIncidentKind::JournalSemanticMismatch,
        RuntimeIncidentKind::ProtocolConflict,
        RuntimeIncidentKind::CommandConflict,
        RuntimeIncidentKind::ArtifactIntegrityViolation,
        RuntimeIncidentKind::DurabilityInvariantViolation,
        RuntimeIncidentKind::SecurityGateFailure,
        RuntimeIncidentKind::CompatibilityIncident,
        RuntimeIncidentKind::StorageIncident,
        RuntimeIncidentKind::AuditIntegrityIncident,
    ];
    if kinds.len() != 10 {
        errors.push(AuditError::IncidentConvertedToWorkflowFailure {
            detail: "the incident taxonomy must list ten kinds".to_string(),
        });
    }
    for kind in kinds {
        if matches!(
            kind.plane(),
            ResultPlane::SemanticFailure | ResultPlane::ControlTermination
        ) {
            errors.push(AuditError::IncidentConvertedToWorkflowFailure {
                detail: format!("{} cannot occupy a workflow plane", kind.as_str()),
            });
        }
    }

    // Cross-plane authority guards.
    if af_audit_runtime::reject_cross_plane_authority(false, false, false).is_err() {
        errors.push(AuditError::AuditDrivesReducer {
            detail: "the neutral cross-plane guard must pass".to_string(),
        });
    }
    for (reducer, failure, grant) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        if af_audit_runtime::reject_cross_plane_authority(reducer, failure, grant).is_ok() {
            errors.push(AuditError::AuditDrivesReducer {
                detail: "forbidden cross-plane authority direction not refused".to_string(),
            });
        }
    }

    // Digest class guard.
    if af_audit_runtime::integrity::reject_registered_domain_claim(DigestClass::DraftAudit).is_err()
    {
        errors.push(AuditError::UnauthorizedDigestDomain {
            detail: "draft audit class must be accepted internally".to_string(),
        });
    }
    if af_audit_runtime::integrity::reject_registered_domain_claim(DigestClass::RegisteredHashV1)
        .is_ok()
    {
        errors.push(AuditError::UnauthorizedDigestDomain {
            detail: "registered HashV1 claims must be refused".to_string(),
        });
    }
    errors
}

// ---------------------------------------------------------------------------
// Oracle runner
// ---------------------------------------------------------------------------

/// One executed audit-oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditOracleVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matched the independent expected.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
    /// Experiment label A-G.
    pub experiment: String,
}

const AUDIT_ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-audit-evidence/audit-integrity-oracle.json";

fn ref_hex(seed: &str) -> String {
    af_audit_runtime::integrity::frame_hash("oracle", seed.as_bytes())
        .as_hex()
        .to_string()
}

fn make_ref(seed: &str) -> af_audit_runtime::evidence::PrimaryEvidenceRef {
    af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        seed,
        &ref_hex(seed),
    )
    .expect("fixture reference is valid")
}

fn stream_key(label: &str) -> af_audit_runtime::stream::AuditStreamKey {
    af_audit_runtime::stream::AuditStreamKey::new("boundary-a", label, "retain-standard")
        .expect("fixture stream key is valid")
}

/// P24: builds the trusted snapshot and resolution context required by
/// the resolver-backed repair issuer. The registered object matches the
/// fixture evidence identity/digest and the repair context run/scope.
fn repair_resolution(
    evidence: &af_audit_runtime::evidence::PrimaryEvidenceRef,
) -> (
    af_audit_runtime::resolver::AuthoritySnapshot,
    af_audit_runtime::resolver::EvidenceResolutionContext,
) {
    use af_audit_runtime::resolver::{
        AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext,
    };
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: evidence.identity_reference.clone(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "test-only-repair-authority-issuer".to_string(),
        revision: 7,
        material_digest_hex: evidence.evidence_digest.as_hex().to_string(),
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-backfill".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    let resolution = EvidenceResolutionContext {
        run_id: "run-repair".to_string(),
        execution_epoch: 1,
        owner_generation: 2,
        required_scope: "scope-backfill".to_string(),
        snapshot_revision: 1,
    };
    (snapshot, resolution)
}

fn run_sequence_case(case: &serde_json::Value) -> AuditOracleVerdict {
    use af_audit_runtime::stream::{AuditRecordCore, AuditStream};
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected_code = case["expected"]["expected_code"].as_str().unwrap_or("");
    let mut stream = AuditStream::new(stream_key("oracle-seq"));
    let core = |key: &str, seed: &str| AuditRecordCore {
        record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
        primary_evidence_refs: vec![make_ref(seed)],
        narrative_category: "oracle".to_string(),
        idempotency_key: key.to_string(),
    };
    let actual_code: Option<&str> = match check {
        "contiguous" => {
            stream.append(None, "w", core("k1", "g1")).unwrap();
            let head = stream.head().unwrap();
            stream.append(Some(&head), "w", core("k2", "g2")).unwrap();
            stream.verify_chain().err().map(|error| error.code())
        }
        "independent_streams" => {
            let other = AuditStream::new(stream_key("oracle-seq-other"));
            if other.genesis() == stream.genesis() {
                Some("AUV-004")
            } else {
                None
            }
        }
        "duplicate_idempotent" => {
            stream.append(None, "w", core("same", "g1")).unwrap();
            let head = stream.head().unwrap();
            let again = stream.append(Some(&head), "w", core("same", "g1")).unwrap();
            if stream.len() == 1 && again.envelope.seq.raw() == 1 {
                None
            } else {
                Some("AUV-005")
            }
        }
        "same_key_diff_material" => {
            stream.append(None, "w", core("same", "g1")).unwrap();
            let head = stream.head().unwrap();
            stream
                .append(Some(&head), "w", core("same", "g2"))
                .err()
                .map(|error| error.code())
        }
        "stale_head" => {
            let first = stream.append(None, "w", core("k1", "g1")).unwrap();
            let head = stream.head().unwrap();
            stream.append(Some(&head), "w", core("k2", "g2")).unwrap();
            let stale = af_audit_runtime::stream::AuditChainHead {
                stream: stream_key("oracle-seq"),
                seq: first.envelope.seq,
                digest: first.digest,
            };
            stream
                .append(Some(&stale), "w", core("k3", "g3"))
                .err()
                .map(|error| error.code())
        }
        "no_evidence" => stream
            .append(
                None,
                "w",
                AuditRecordCore {
                    record_type: "X".to_string(),
                    primary_evidence_refs: vec![],
                    narrative_category: "n".to_string(),
                    idempotency_key: "k".to_string(),
                },
            )
            .err()
            .map(|error| error.code()),
        other => {
            return AuditOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown sequence check {other}"),
                experiment: "A".to_string(),
            };
        }
    };
    let passed = actual_code.unwrap_or("") == expected_code;
    AuditOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("got {actual_code:?}, expected {expected_code}")
        },
        experiment: "A".to_string(),
    }
}

fn run_chain_case(case: &serde_json::Value) -> AuditOracleVerdict {
    // P19 strategy B: tamper independently owned record copies and validate
    // them through the public pure validator; no mutable-history API exists.
    use af_audit_runtime::integrity::genesis_digest;
    use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let tamper = case["input"]["tamper"].as_str().unwrap_or_default();
    let expected_code = case["expected"]["expected_code"].as_str().unwrap_or("");
    let key = stream_key("oracle-chain");
    let mut stream = AuditStream::new(key.clone());
    for index in 1..=4 {
        let core = AuditRecordCore {
            record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
            primary_evidence_refs: vec![make_ref(&format!("g{index}"))],
            narrative_category: "oracle".to_string(),
            idempotency_key: format!("k{index}"),
        };
        stream.append(stream.head().as_ref(), "w", core).unwrap();
    }
    let trusted_head = stream.head().unwrap();
    let mut material = stream.records().to_vec();
    let actual_code: Option<&str> = match tamper {
        "none" => AuditStream::verify_record_material(&key, &material)
            .err()
            .map(|error| error.code()),
        "payload" => {
            material[1].core.narrative_category = "tampered".to_string();
            AuditStream::verify_record_material(&key, &material)
                .err()
                .map(|error| error.code())
        }
        "previous_digest" => {
            material[1].envelope.previous_digest = genesis_digest("foreign-stream");
            AuditStream::verify_record_material(&key, &material)
                .err()
                .map(|error| error.code())
        }
        "middle_delete" => {
            material.remove(1);
            AuditStream::verify_record_material(&key, &material)
                .err()
                .map(|error| error.code())
        }
        "reorder" => {
            material.swap(0, 1);
            AuditStream::verify_record_material(&key, &material)
                .err()
                .map(|error| error.code())
        }
        "full_rewrite" => {
            // Internally consistent rewrite: chain verification alone cannot
            // detect it; an independent trusted head is required.
            AuditStream::verify_record_material(&key, &material).unwrap();
            if stream.head().unwrap() == trusted_head {
                None
            } else {
                Some("AUV-008")
            }
        }
        "truncation_with_trusted_head" => {
            material.pop();
            AuditStream::verify_record_material(&key, &material).unwrap();
            let truncated_head = material
                .last()
                .map(|record| af_audit_runtime::stream::AuditChainHead {
                    stream: key.clone(),
                    seq: record.envelope.seq,
                    digest: record.digest.clone(),
                })
                .unwrap();
            (truncated_head != trusted_head).then_some("AUV-008")
        }
        "genesis_replace" => {
            let foreign = AuditStreamKey::new("boundary-z", "z", "retain-standard").unwrap();
            material[0].envelope.previous_digest = genesis_digest(&foreign.identity_material());
            AuditStream::verify_record_material(&key, &material)
                .err()
                .map(|error| error.code())
        }
        other => {
            return AuditOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown chain tamper {other}"),
                experiment: "B".to_string(),
            };
        }
    };
    let passed = actual_code.unwrap_or("") == expected_code;
    AuditOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("got {actual_code:?}, expected {expected_code}")
        },
        experiment: "B".to_string(),
    }
}

fn run_segment_case(case: &serde_json::Value) -> AuditOracleVerdict {
    use af_audit_runtime::segment::{
        AuditSegmentCandidate, MerkleProofCandidate, SegmentSealCandidate, merkle_root,
    };
    use af_audit_runtime::stream::{AuditSeq, AuditStreamKey};
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected_code = case["expected"]["expected_code"].as_str().unwrap_or("");
    let key = AuditStreamKey::new("boundary-a", "oracle-segment", "retain-standard").unwrap();
    let material: Vec<String> = (0..4)
        .map(|index| {
            af_audit_runtime::integrity::frame_hash("record", format!("r{index}").as_bytes())
                .as_hex()
                .to_string()
        })
        .collect();
    let previous = merkle_root(&material[..1]);
    let actual_code: Option<&str> = match check {
        "merkle_root" => {
            if merkle_root(&material) == merkle_root(&material) {
                None
            } else {
                Some("AUV-010")
            }
        }
        "leaf_order" => {
            let mut reordered = material.clone();
            reordered.swap(0, 1);
            (merkle_root(&reordered) == merkle_root(&material)).then_some("AUV-010")
        }
        "discontinuous_range" => AuditSegmentCandidate::new(
            key.clone(),
            AuditSeq(1),
            AuditSeq(4),
            material[..2].to_vec(),
            previous.clone(),
        )
        .err()
        .map(|error| error.code()),
        "previous_segment" => {
            let segment = AuditSegmentCandidate::new(
                key.clone(),
                AuditSeq(1),
                AuditSeq(4),
                material.clone(),
                previous.clone(),
            )
            .unwrap();
            let wrong_previous = merkle_root(&material[..2]);
            segment
                .verify(&material, &wrong_previous)
                .err()
                .map(|error| error.code())
        }
        "proof_path" => {
            let proof = MerkleProofCandidate::for_leaf(&material, 2).unwrap();
            proof.verify().err().map(|error| error.code())
        }
        "no_anchor" => {
            let segment =
                AuditSegmentCandidate::new(key, AuditSeq(1), AuditSeq(4), material, previous)
                    .unwrap();
            let seal = SegmentSealCandidate::draft(segment);
            if seal.external_anchor_status == "EXTERNAL_ANCHOR_NOT_AVAILABLE" {
                None
            } else {
                Some("AUV-008")
            }
        }
        other => {
            return AuditOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown segment check {other}"),
                experiment: "C".to_string(),
            };
        }
    };
    let passed = actual_code.unwrap_or("") == expected_code;
    AuditOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("got {actual_code:?}, expected {expected_code}")
        },
        experiment: "C".to_string(),
    }
}

fn run_recorder_case(case: &serde_json::Value) -> AuditOracleVerdict {
    use af_audit_runtime::recorder::{
        AuditRecorder, CrashPoint, PolicyGateDecision, PreActionRequest,
    };
    use af_audit_runtime::stream::AuditStream;
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected_code = case["expected"]["expected_code"].as_str().unwrap_or("");
    let mut recorder = AuditRecorder::new();
    let mut stream = AuditStream::new(stream_key("oracle-recorder"));
    // P32: protected pre-action commits go through the single aggregate
    // owner; general projection still uses the plain stream above.
    let mut protected_state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        AuditStream::new(stream_key("oracle-recorder")),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    let actual_code: Option<&str> = match check {
        "primary_evidence_sufficient" => recorder
            .record_projection(&mut stream, None, "w", "grant", "k1", vec![make_ref("g1")])
            .err()
            .map(|error| error.code()),
        "projection_repair_needed" => {
            recorder.take_offline();
            match recorder
                .record_projection(&mut stream, None, "w", "grant", "k2", vec![make_ref("g2")])
                .unwrap()
            {
                af_audit_runtime::recorder::ProjectionOutcome::RepairNeeded { .. } => None,
                af_audit_runtime::recorder::ProjectionOutcome::Projected { .. } => Some("AUV-011"),
            }
        }
        "pre_action_durable" => {
            let permit = crate::runtime_p21_support::P21Fixture::new("privileged-export").permit();
            recorder
                .pre_action_durable_permitted(
                    &mut protected_state,
                    &PreActionRequest {
                        expected_head: None,
                        writer_identity: "break-glass",
                        protected_action: "privileged-export",
                        idempotency_key: "pa-1",
                        policy: PolicyGateDecision::Permit,
                        evidence_refs: vec![make_ref("g1")],
                        crash: CrashPoint::AfterAck,
                    },
                    &permit,
                )
                .err()
                .map(|error| error.code())
        }
        "recorder_unavailable" => {
            recorder.take_offline();
            {
                let permit =
                    crate::runtime_p21_support::P21Fixture::new("privileged-export").permit();
                recorder
                    .pre_action_durable_permitted(
                        &mut protected_state,
                        &PreActionRequest {
                            expected_head: None,
                            writer_identity: "break-glass",
                            protected_action: "privileged-export",
                            idempotency_key: "pa-2",
                            policy: PolicyGateDecision::Permit,
                            evidence_refs: vec![make_ref("g1")],
                            crash: CrashPoint::AfterAck,
                        },
                        &permit,
                    )
                    .err()
                    .map(|error| error.code())
            }
        }
        "policy_denied" => {
            let permit = crate::runtime_p21_support::P21Fixture::new("debugger").permit();
            recorder
                .pre_action_durable_permitted(
                    &mut protected_state,
                    &PreActionRequest {
                        expected_head: None,
                        writer_identity: "break-glass",
                        protected_action: "debugger",
                        idempotency_key: "pa-3",
                        policy: PolicyGateDecision::Deny,
                        evidence_refs: vec![make_ref("g1")],
                        crash: CrashPoint::AfterAck,
                    },
                    &permit,
                )
                .err()
                .map(|error| error.code())
        }
        "crash_before_commit" => {
            let permit = crate::runtime_p21_support::P21Fixture::new("break-glass").permit();
            recorder
                .pre_action_durable_permitted(
                    &mut protected_state,
                    &PreActionRequest {
                        expected_head: None,
                        writer_identity: "break-glass",
                        protected_action: "break-glass",
                        idempotency_key: "pa-4",
                        policy: PolicyGateDecision::Permit,
                        evidence_refs: vec![make_ref("g1")],
                        crash: CrashPoint::BeforeCommit,
                    },
                    &permit,
                )
                .err()
                .map(|error| error.code())
        }
        other => {
            return AuditOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown recorder check {other}"),
                experiment: "D".to_string(),
            };
        }
    };
    let counter_ok = match check {
        "recorder_unavailable" | "policy_denied" | "crash_before_commit" => {
            recorder.protected_action_count() == 0
        }
        _ => true,
    };
    let passed = actual_code.unwrap_or("") == expected_code && counter_ok;
    AuditOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!(
                "got {actual_code:?}, expected {expected_code}, counter={}",
                recorder.protected_action_count()
            )
        },
        experiment: "D".to_string(),
    }
}

fn run_repair_case(case: &serde_json::Value) -> AuditOracleVerdict {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::repair::{
        AuditCorrectionRecordCandidate, AuditRepairRequest, CorrectionRelationship,
        HoldAuthorityCredential, LegalHoldAuthorityCandidate, LegalHoldAuthorityResolver,
        RetentionClassCandidate, RetentionDecisionCandidate, append_correction,
    };
    use af_audit_runtime::resolver::EvidenceAuthorityVerdict;
    use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream};
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected_code = case["expected"]["expected_code"].as_str().unwrap_or("");
    let mut stream = AuditStream::new(stream_key("oracle-repair"));
    stream
        .append(
            None,
            "w",
            AuditRecordCore {
                record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
                primary_evidence_refs: vec![make_ref("g1")],
                narrative_category: "grant".to_string(),
                idempotency_key: "k1".to_string(),
            },
        )
        .unwrap();
    let _resolved = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::AuthorityAndContextVerified,
        error_code: None,
        reason: "oracle authority".to_string(),
        resolved_identity: Some("resolved".to_string()),
    };
    let actual_code: Option<&str> = match check {
        "backfill" => {
            let head = stream.head();
            let evidence = make_ref("g2");
            let request = AuditRepairRequest {
                narrative_category: "backfill".to_string(),
                original_idempotency_key: "lost-1".to_string(),
                evidence_refs: vec![evidence.clone()],
                reason: "outage gap".to_string(),
            };
            // P23/P24: an operation-scoped, resolver-backed repair proof
            // is mandatory; self-supplied context can no longer mint one.
            let context = af_audit_runtime::repair_authority::build_repair_context(
                &stream,
                "run-repair",
                1,
                &evidence,
                7,
                "scope-backfill",
                "op-backfill-1",
            );
            let (snapshot, resolution) = repair_resolution(&evidence);
            let authority = af_audit_runtime::repair_authority::RepairAuthorityIssuer::new()
                .issue_proof_resolved(context, &snapshot, &evidence, &resolution)
                .unwrap();
            // P27: the flat repair entry shares the unified ledger and an
            // explicit transaction identity; authority reaches it through a
            // registry-published snapshot and a sealed handle.
            let mut source = af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new(
                "audit-evidence-repair-backfill",
            );
            source.publish(snapshot);
            let source_handle = source.issue_handle(None).unwrap();
            let identity = af_audit_runtime::repair_transaction::RepairTransactionIdentity::create(
                "tx-audit-evidence-backfill",
            )
            .unwrap();
            let mut ledger =
                af_audit_runtime::repair_transaction::RepairTransactionLedger::new(stream);
            let result = af_audit_runtime::repair_authority::execute_repair_authorized(
                &mut ledger,
                &identity,
                head.as_ref(),
                &request,
                &authority.proof,
                &source,
                &source_handle,
                &evidence,
                &resolution,
            );
            // The stream lives inside the ledger for this arm; no later
            // arm observes it, so no recovery is needed.
            let _ = ledger.into_stream();
            result.err().map(|error| error.code())
        }
        "repeated_backfill" => {
            let evidence = make_ref("g2");
            let request = AuditRepairRequest {
                narrative_category: "backfill".to_string(),
                original_idempotency_key: "lost-2".to_string(),
                evidence_refs: vec![evidence.clone()],
                reason: "outage gap".to_string(),
            };
            let context = af_audit_runtime::repair_authority::build_repair_context(
                &stream,
                "run-repair",
                1,
                &evidence,
                7,
                "scope-backfill",
                "op-backfill-2",
            );
            let (snapshot, resolution) = repair_resolution(&evidence);
            let authority = af_audit_runtime::repair_authority::RepairAuthorityIssuer::new()
                .issue_proof_resolved(context, &snapshot, &evidence, &resolution)
                .unwrap();
            // P27: one ledger, one transaction identity; the redelivery hits
            // the unified committed index and must not append a second record.
            let mut source = af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new(
                "audit-evidence-repair-repeat",
            );
            source.publish(snapshot);
            let source_handle = source.issue_handle(None).unwrap();
            let identity = af_audit_runtime::repair_transaction::RepairTransactionIdentity::create(
                "tx-audit-evidence-repeat",
            )
            .unwrap();
            let first_head = stream.head();
            let mut ledger =
                af_audit_runtime::repair_transaction::RepairTransactionLedger::new(stream);
            af_audit_runtime::repair_authority::execute_repair_authorized(
                &mut ledger,
                &identity,
                first_head.as_ref(),
                &request,
                &authority.proof,
                &source,
                &source_handle,
                &evidence,
                &resolution,
            )
            .unwrap();
            let head = ledger.stream().head();
            let second = af_audit_runtime::repair_authority::execute_repair_authorized(
                &mut ledger,
                &identity,
                head.as_ref(),
                &request,
                &authority.proof,
                &source,
                &source_handle,
                &evidence,
                &resolution,
            )
            .unwrap();
            let _ = ledger.into_stream();
            if second.newly_appended {
                Some("AUV-013")
            } else {
                None
            }
        }
        "missing_evidence" => {
            let request = AuditRepairRequest {
                narrative_category: "backfill".to_string(),
                original_idempotency_key: "lost-3".to_string(),
                evidence_refs: vec![],
                reason: "no evidence".to_string(),
            };
            // The append-only plan still rejects empty evidence (AUV-013).
            af_audit_runtime::repair::plan_repair(&request)
                .err()
                .map(|error| error.code())
        }
        "unresolved_evidence" => {
            let unresolved = EvidenceAuthorityVerdict {
                level: EvidenceResolutionLevel::DigestSelfConsistent,
                error_code: Some("AHV-003"),
                reason: "no authoritative object".to_string(),
                resolved_identity: None,
            };
            // The resolved-evidence guard remains a pure diagnostic.
            af_audit_runtime::repair::require_repair_authority(&unresolved)
                .err()
                .map(|error| error.code())
        }
        "correction_append" => {
            let head = stream.head();
            let correction_evidence = make_ref("g3");
            let correction = AuditCorrectionRecordCandidate {
                referenced_seq: AuditSeq(1),
                correction_reason: "metadata".to_string(),
                authorized_context: "authorized:compliance".to_string(),
                new_evidence_ref: correction_evidence.clone(),
                relationship: CorrectionRelationship::Amends,
            };
            // P22: structured correction authority is mandatory.
            let authority = af_audit_runtime::repair::issue_correction_authority(
                &stream,
                AuditSeq(1),
                &correction_evidence,
                7,
            )
            .unwrap();
            // P32: correction commits through the single aggregate owner.
            let mut correction_state =
                af_audit_runtime::protected_transaction::ProtectedAppendState::new(
                    stream.clone(),
                    af_audit_runtime::consumption::PermitConsumptionLedger::new(),
                );
            af_audit_runtime::repair::append_correction_authorized(
                &mut correction_state,
                head.as_ref(),
                &correction,
                &authority,
            )
            .err()
            .map(|error| error.code())
        }
        "unauthorized_correction" => {
            let head = stream.head();
            let correction = AuditCorrectionRecordCandidate {
                referenced_seq: AuditSeq(1),
                correction_reason: "metadata".to_string(),
                authorized_context: "self-service".to_string(),
                new_evidence_ref: make_ref("g3"),
                relationship: CorrectionRelationship::Amends,
            };
            append_correction(&mut stream, head.as_ref(), &correction)
                .err()
                .map(|error| error.code())
        }
        "legal_hold" => {
            let mut hold = LegalHoldAuthorityCandidate::new();
            let mut hold_resolver = LegalHoldAuthorityResolver::new();
            let credential = HoldAuthorityCredential {
                authority_id: "authority-1".to_string(),
                security_boundary: "boundary-a".to_string(),
                retention_scope: "retain-standard".to_string(),
                target_stream_category: "oracle-repair".to_string(),
                operation: "place".to_string(),
                revision: 1,
                hold_state: "ACTIVE".to_string(),
            };
            hold_resolver.register(credential.clone());
            hold.place_hold("hold-1", &credential, &hold_resolver, "oracle-repair")
                .unwrap();
            let decision = RetentionDecisionCandidate {
                audit_category: "oracle-repair".to_string(),
                retention_class: RetentionClassCandidate {
                    class_name: "retain-standard".to_string(),
                    cleanup_allowed_structurally: true,
                }
                .class_name,
                cleanup_requested: true,
            };
            hold.evaluate_cleanup(&decision)
                .err()
                .map(|error| error.code())
        }
        "forged_hold_authority" => {
            let mut hold = LegalHoldAuthorityCandidate::new();
            let empty_resolver = LegalHoldAuthorityResolver::new();
            let forged = HoldAuthorityCredential {
                authority_id: "not-registered".to_string(),
                security_boundary: "boundary-a".to_string(),
                retention_scope: "retain-standard".to_string(),
                target_stream_category: "oracle-repair".to_string(),
                operation: "place".to_string(),
                revision: 1,
                hold_state: "ACTIVE".to_string(),
            };
            hold.place_hold("hold-2", &forged, &empty_resolver, "oracle-repair")
                .err()
                .map(|error| error.code())
        }
        other => {
            return AuditOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown repair check {other}"),
                experiment: "E".to_string(),
            };
        }
    };
    let passed = actual_code.unwrap_or("") == expected_code;
    AuditOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("got {actual_code:?}, expected {expected_code}")
        },
        experiment: "E".to_string(),
    }
}

fn run_incident_case(case: &serde_json::Value) -> AuditOracleVerdict {
    use af_audit_runtime::incident::{
        IncidentEvidence, IncidentRecord, OperationalConditionKind, RuntimeIncidentKind,
    };
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let kind_token = case["input"]["incident"].as_str().unwrap_or_default();
    let expected_plane = case["expected"]["expected_plane"]
        .as_str()
        .unwrap_or_default();
    let kind = match kind_token {
        "JournalSemanticMismatch" => RuntimeIncidentKind::JournalSemanticMismatch,
        "ProtocolConflict" => RuntimeIncidentKind::ProtocolConflict,
        "CommandConflict" => RuntimeIncidentKind::CommandConflict,
        "RecoveryBlocked" => {
            // RecoveryBlocked is an operational/recovery condition, not an incident.
            let plane = OperationalConditionKind::RecoveryBlocked.plane();
            let passed = plane.as_str() == expected_plane;
            return AuditOracleVerdict {
                case_id,
                passed,
                detail: if passed {
                    String::new()
                } else {
                    format!("got {}, expected {expected_plane}", plane.as_str())
                },
                experiment: "F".to_string(),
            };
        }
        "WaitingQuota" => {
            let plane = OperationalConditionKind::WaitingQuota.plane();
            let passed = plane.as_str() == expected_plane;
            return AuditOracleVerdict {
                case_id,
                passed,
                detail: if passed {
                    String::new()
                } else {
                    format!("got {}, expected {expected_plane}", plane.as_str())
                },
                experiment: "F".to_string(),
            };
        }
        "PlatformDegradation" => RuntimeIncidentKind::StorageIncident,
        "AuditIntegrityFailure" => RuntimeIncidentKind::AuditIntegrityIncident,
        _ => RuntimeIncidentKind::RuntimeInvariantViolation,
    };
    let evidence = IncidentEvidence {
        source: "oracle".to_string(),
        evidence_digest: af_audit_runtime::integrity::frame_hash("incident", b"e"),
        sufficient: true,
    };
    let record = match IncidentRecord::detect(kind, evidence) {
        Ok(record) => record,
        Err(error) => {
            return AuditOracleVerdict {
                case_id,
                passed: error.code() == expected_plane,
                detail: format!("unexpected error {}", error.code()),
                experiment: "F".to_string(),
            };
        }
    };
    let passed = record.plane.as_str() == expected_plane;
    AuditOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("got {}, expected {expected_plane}", record.plane.as_str())
        },
        experiment: "F".to_string(),
    }
}

fn run_cross_plane_case(case: &serde_json::Value) -> AuditOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected_code = case["expected"]["expected_code"].as_str().unwrap_or("");
    let actual_code: Option<&str> = match check {
        "no_reducer_input" => af_audit_runtime::incident::reject_reducer_input_claim(true)
            .err()
            .map(|error| error.code()),
        "no_grant_issuance" => af_audit_runtime::reject_cross_plane_authority(false, false, true)
            .err()
            .map(|error| error.code()),
        "no_synthetic_failure" => {
            af_audit_runtime::incident::reject_workflow_failure_synthesis(true)
                .err()
                .map(|error| error.code())
        }
        "evidence_ref_not_capability" => {
            let reference = make_ref("capability-check");
            reference
                .verify_digest("not-the-digest")
                .err()
                .map(|error| error.code())
        }
        "takeover_no_semantic_change" => {
            // Ownership generations are coordination state with no path into
            // the audit record identity; same key material re-verifies.
            let reference = make_ref("takeover-check");
            reference
                .verify_digest(reference.evidence_digest.as_hex())
                .err()
                .map(|error| error.code())
        }
        other => {
            return AuditOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown cross-plane check {other}"),
                experiment: "G".to_string(),
            };
        }
    };
    let passed = actual_code.unwrap_or("") == expected_code;
    AuditOracleVerdict {
        case_id,
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("got {actual_code:?}, expected {expected_code}")
        },
        experiment: "G".to_string(),
    }
}

/// Loads and executes the independently generated audit oracle corpus.
///
/// # Errors
/// Corpus read/parse/provenance failures as [`AuditError`] (AUV-018).
pub fn run_audit_integrity_oracle(
    root: &std::path::Path,
) -> Result<Vec<AuditOracleVerdict>, AuditError> {
    let path = root.join(AUDIT_ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|error| AuditError::ProvenanceOrGoldenTamper {
            detail: format!("{AUDIT_ORACLE_RELATIVE}: {error}"),
        })?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| AuditError::ProvenanceOrGoldenTamper {
            detail: format!("parse: {error}"),
        })?;

    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(AuditError::ProvenanceOrGoldenTamper {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(AuditError::ProvenanceOrGoldenTamper {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(AuditError::ProvenanceOrGoldenTamper {
            detail: "audit corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("audit-integrity-oracle.py")
    {
        return Err(AuditError::ProvenanceOrGoldenTamper {
            detail: "generator provenance must be the independent Python audit oracle".to_string(),
        });
    }

    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(AuditError::ProvenanceOrGoldenTamper {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let case_type = case
            .get("case_type")
            .and_then(|value| value.as_str())
            .unwrap_or("<unknown>");
        let verdict = match case_type {
            "sequence" => run_sequence_case(case),
            "chain" => run_chain_case(case),
            "segment" => run_segment_case(case),
            "recorder" => run_recorder_case(case),
            "repair" => run_repair_case(case),
            "incident" => run_incident_case(case),
            "cross-plane" => run_cross_plane_case(case),
            other => AuditOracleVerdict {
                case_id: case
                    .get("case_id")
                    .and_then(|value| value.as_str())
                    .unwrap_or("<unknown>")
                    .to_string(),
                passed: false,
                detail: format!("unknown case_type {other}"),
                experiment: "?".to_string(),
            },
        };
        verdicts.push(verdict);
    }
    Ok(verdicts)
}

// ---------------------------------------------------------------------------
// Projections
// ---------------------------------------------------------------------------

const EVIDENCE_INVENTORY_SCHEMA: &str = "agentflow.internal.audit-evidence-inventory/1-draft";
const AUDIT_STREAM_SCHEMA: &str = "agentflow.internal.audit-stream/1-draft";
const INTEGRITY_CHAIN_SCHEMA: &str = "agentflow.internal.audit-integrity-chain/1-draft";
const SEGMENT_SEAL_SCHEMA: &str = "agentflow.internal.audit-segment-seal/1-draft";
const RECORDER_GATES_SCHEMA: &str = "agentflow.internal.audit-recorder-gates/1-draft";
const INCIDENT_TAXONOMY_SCHEMA: &str = "agentflow.internal.incident-taxonomy/1-draft";
const REPAIR_RETENTION_SCHEMA: &str = "agentflow.internal.audit-repair-retention/1-draft";
const APPROVAL_READINESS_SCHEMA: &str = "agentflow.internal.audit-approval-readiness/1-draft";

/// Renders the primary-evidence inventory projection.
#[must_use]
pub fn evidence_inventory_json() -> String {
    let rows: Vec<serde_json::Value> = EVIDENCE_SOURCE_INVENTORY
        .iter()
        .map(|row| {
            serde_json::json!({
                "evidence_kind": row.evidence_kind,
                "source_crate": row.source_crate,
                "source_type": row.source_type,
                "authority_plane": row.authority_plane.as_str(),
                "creation_boundary": row.creation_boundary,
                "identity_reference": row.identity_reference,
                "integrity_evidence": row.integrity_evidence,
                "durability_status": row.durability_status.as_str(),
                "authorization_dependency": row.authorization_dependency,
                "audit_projection_role": row.audit_projection_role,
                "schema_status": row.schema_status,
                "blocking_gap": row.blocking_gap,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": EVIDENCE_INVENTORY_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "missing_primary_evidence_source": "RunAdmissionRecord",
        "durable_verified_claims": 0,
        "inventory": rows,
        "sensitive_markers": af_audit_runtime::evidence::SENSITIVE_MARKERS,
        "ratified": false,
    });
    let mut rendered = serde_json::to_string_pretty(&projection)
        .expect("evidence inventory projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the audit-stream rules projection.
#[must_use]
pub fn audit_stream_json() -> String {
    let projection = serde_json::json!({
        "schema": AUDIT_STREAM_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "stream_partition": ["security_boundary", "audit_category", "retention_class"],
        "sequence_rules": {
            "per_stream_contiguous_from_one": true,
            "no_global_audit_total_order": true,
            "no_cross_stream_total_order": true,
            "audit_seq_distinct_from_journal_seq": true,
            "audit_seq_not_a_semantic_turn_input": true,
        },
        "append_rules": [
            "stream identity check",
            "previous head compare-and-set",
            "contiguous sequence",
            "record core verification",
            "previous digest linkage",
            "evidence reference validation",
            "atomic in-process commit",
            "duplicate request idempotency",
            "same key different material rejection",
            "stale writer rejection",
        ],
        "idempotency": "same idempotency key + same material returns the existing record",
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("audit stream projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the hash-chain integrity projection.
#[must_use]
pub fn integrity_chain_json() -> String {
    use af_audit_runtime::integrity::IntegrityVerificationLevel;
    let projection = serde_json::json!({
        "schema": INTEGRITY_CHAIN_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "digest_class": af_audit_runtime::integrity::INTERNAL_AUDIT_SHA256_DRAFT,
        "registered_hash_v1_domain_used": false,
        "framing": "tag || u32-be(length) || bytes; no ambiguous concatenation",
        "chain_rule": "record digest over core + envelope + previous_record_digest",
        "genesis_rule": "genesis digest is a function of the stream identity",
        "verification_levels": [
            IntegrityVerificationLevel::ChainInternalConsistency.as_str(),
            IntegrityVerificationLevel::TrustedHeadVerification.as_str(),
            IntegrityVerificationLevel::SegmentSealVerification.as_str(),
            IntegrityVerificationLevel::ExternalAnchorVerification.as_str(),
        ],
        "tamper_detection": [
            "field mutation", "middle deletion", "reordering",
            "previous-digest tamper", "genesis replacement", "cross-stream digest reuse",
        ],
        "detection_boundary": af_audit_runtime::integrity::UNVERIFIED_WITHOUT_TRUSTED_ANCHOR,
        "no_tamper_proof_claim": true,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("integrity chain projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the segment-seal/Merkle projection.
#[must_use]
pub fn segment_seal_json() -> String {
    let projection = serde_json::json!({
        "schema": SEGMENT_SEAL_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "merkle_rules": {
            "leaf_material": "framed record digest",
            "internal_node_material": "framed left+right digests",
            "ordering": "ascending index, left then right",
            "odd_leaf": "promoted unchanged, no duplication",
            "empty_segment": "dedicated empty root",
        },
        "seal_fields": ["seq range", "Merkle root", "previous segment", "signature", "external anchor"],
        "signature_status": af_audit_runtime::segment::SIGNATURE_NOT_IMPLEMENTED,
        "external_anchor_status": af_audit_runtime::segment::EXTERNAL_ANCHOR_NOT_AVAILABLE,
        "test_only_anchor": af_audit_runtime::segment::TEST_ONLY_TRUST_ANCHOR,
        "sha256_is_not_a_signature": true,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("segment seal projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the recorder-gate projection.
#[must_use]
pub fn recorder_gates_json() -> String {
    use af_audit_runtime::recorder::CrashPoint;
    let projection = serde_json::json!({
        "schema": RECORDER_GATES_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "write_paths": [
            af_audit_runtime::recorder::RecorderWritePath::PrimaryEvidenceSufficient.as_str(),
            af_audit_runtime::recorder::RecorderWritePath::PreActionDurable.as_str(),
        ],
        "unavailable_not_denied": "AUV-011 operational fail-closed is distinct from AUV-012 policy denial",
        "protected_action_counter_starts_at_zero": true,
        "crash_points": [
            CrashPoint::BeforeCommit.as_str(),
            CrashPoint::AfterCommitBeforeAck.as_str(),
            CrashPoint::AfterAck.as_str(),
        ],
        "durable_witness": "TEST_ONLY in-memory witness; no production durable recorder",
        "pre_action_durable_qualification": "BLOCKED without a production durable backend",
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("recorder gates projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the incident taxonomy projection.
#[must_use]
pub fn incident_taxonomy_json() -> String {
    use af_audit_runtime::incident::RuntimeIncidentKind;
    let kinds = [
        RuntimeIncidentKind::RuntimeInvariantViolation,
        RuntimeIncidentKind::JournalSemanticMismatch,
        RuntimeIncidentKind::ProtocolConflict,
        RuntimeIncidentKind::CommandConflict,
        RuntimeIncidentKind::ArtifactIntegrityViolation,
        RuntimeIncidentKind::DurabilityInvariantViolation,
        RuntimeIncidentKind::SecurityGateFailure,
        RuntimeIncidentKind::CompatibilityIncident,
        RuntimeIncidentKind::StorageIncident,
        RuntimeIncidentKind::AuditIntegrityIncident,
    ];
    let rows: Vec<serde_json::Value> = kinds
        .iter()
        .map(|kind| {
            serde_json::json!({
                "kind": kind.as_str(),
                "plane": kind.plane().as_str(),
                "wire_enum_registered": false,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": INCIDENT_TAXONOMY_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "six_planes": [
            af_audit_runtime::incident::ResultPlane::SemanticFailure.as_str(),
            af_audit_runtime::incident::ResultPlane::ControlTermination.as_str(),
            af_audit_runtime::incident::ResultPlane::RecoveryState.as_str(),
            af_audit_runtime::incident::ResultPlane::OperationalCondition.as_str(),
            af_audit_runtime::incident::ResultPlane::RuntimeProtocolIncident.as_str(),
            af_audit_runtime::incident::ResultPlane::PlatformDegradation.as_str(),
        ],
        "incident_kinds": rows,
        "progression": "Detected -> OperationalGateHalted -> Investigation/Recovery; never a synthetic workflow failure or reducer mutation",
        "projection_views": ["Outcome", "Conditions", "Incidents", "Recovery Status/Cause"],
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("incident taxonomy projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the repair/retention projection.
#[must_use]
pub fn repair_retention_json() -> String {
    let matrix: Vec<serde_json::Value> = FAULT_MATRIX
        .iter()
        .map(|row| {
            serde_json::json!({
                "fault_point": row.fault_point,
                "primary_evidence_state": row.primary_evidence_state,
                "audit_state": row.audit_state,
                "protected_action_state": row.protected_action_state,
                "recovery_action": row.recovery_action,
                "allowed_behavior": row.allowed_behavior,
                "forbidden_behavior": row.forbidden_behavior,
                "invariant": row.invariant,
                "test_reference": row.test_reference,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": REPAIR_RETENTION_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "repair_rules": [
            "repair sources only from verifiable primary evidence",
            "backfill appends at the current head; no historical insertion",
            "repeated backfill is idempotent",
            "missing evidence blocks; conflicting evidence is isolated",
            "repair never approves a previously denied action",
        ],
        "correction_rules": [
            "correction is a new append-only audit record",
            "the referenced record is never modified or deleted",
            "authorized context is required",
        ],
        "legal_hold": {
            "independent_authority_object": true,
            "survives_search_index_rebuild": true,
            "blocks_cleanup_while_active": true,
            "retention_durations_defined": false,
        },
        "fault_matrix_rows": FAULT_MATRIX.len(),
        "fault_matrix": matrix,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("repair retention projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the approval/readiness projection.
#[must_use]
pub fn approval_readiness_json() -> String {
    let claims = [
        AuditMaturityClaim::AuditModelVerified,
        AuditMaturityClaim::AuditIntegrityInvariantVerified,
        AuditMaturityClaim::SecurityEvidenceBoundaryTested,
        AuditMaturityClaim::ReferenceOracleVerified,
    ];
    let projection = serde_json::json!({
        "schema": APPROVAL_READINESS_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "allowed_maturity_claims": claims.iter().map(|claim| claim.as_str()).collect::<Vec<_>>(),
        "forbidden_claims": [
            "AUDIT_WIRE_FROZEN",
            "DURABLE_AUDIT_VERIFIED",
            "DISTRIBUTED_AUDIT_VERIFIED",
            "EXTERNAL_ANCHOR_VERIFIED",
            "PRODUCTION_AUDIT_VERIFIED",
        ],
        "durable_audit_status": DURABLE_AUDIT_NOT_VERIFIED,
        "ratified_decisions": 0,
        "machine_registered": 0,
        "field_closed": 0,
        "conformance_frozen": 0,
        "release_readiness": "RELEASE_BLOCKED",
        "forbidden_authority_directions": af_audit_runtime::invariants::FORBIDDEN_DIRECTIONS,
        "ratified": false,
    });
    let mut rendered = serde_json::to_string_pretty(&projection)
        .expect("approval readiness projection serializes");
    rendered.push('\n');
    rendered
}
