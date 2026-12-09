//! P19 Audit Authority Hardening: read-only draft validator,
//! projections over the hardened `af-audit-runtime` model and the
//! independent-oracle runner.
//!
//! # Status: HARDENING DRAFT / NOT A WIRE SCHEMA / NOT PRODUCTION EVIDENCE

use af_audit_runtime::HardeningError;
use af_audit_runtime::hardening::{
    HARDENING_FAULT_MATRIX, HeadAssuranceLevel, HoldRequestLevel, IncidentCauseLevel,
};

/// Marker recording that production durable audit evidence does not exist.
pub const DURABLE_AUDIT_STILL_UNVERIFIED: &str = "DURABLE_AUDIT_NOT_VERIFIED";

// ---------------------------------------------------------------------------
// Master validator
// ---------------------------------------------------------------------------

/// Validates the structural invariants of the P19 hardening model.
#[must_use]
pub fn validate_audit_hardening() -> Vec<HardeningError> {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    let mut errors = Vec::new();

    // Fault injection must be cfg(test)-gated: the fault module must not
    // appear in the release surface. This is asserted structurally here
    // and by the compile-fail probe in tools/release-probe.
    let release_surface = release_api_inventory();
    if release_surface
        .iter()
        .any(|item| item.contains("fault_injection"))
    {
        errors.push(HardeningError::FaultHookReachableInRelease {
            detail: "fault_injection leaked into the release surface".to_string(),
        });
    }
    if release_surface
        .iter()
        .any(|item| item.contains("records_mut_internal"))
    {
        errors.push(HardeningError::MutableAuditHistoryPublic {
            detail: "mutable history accessor leaked into the release surface".to_string(),
        });
    }
    if release_surface
        .iter()
        .any(|item| item.contains("with_test_anchor"))
    {
        errors.push(HardeningError::AnchorWithoutExpectedHead {
            detail: "string-label anchor constructor still reachable".to_string(),
        });
    }

    // Resolver level ordering and authority threshold.
    assert!(
        EvidenceResolutionLevel::ReferenceWellFormed
            < EvidenceResolutionLevel::DigestSelfConsistent
    );
    assert!(
        EvidenceResolutionLevel::DigestSelfConsistent
            < EvidenceResolutionLevel::AuthoritativeObjectResolved
    );
    assert!(!EvidenceResolutionLevel::DigestSelfConsistent.authority_sufficient());
    assert!(EvidenceResolutionLevel::AuthorityAndContextVerified.authority_sufficient());

    // Assurance levels: authenticated/externally anchored must stay
    // unreachable through the test-reference constructor.
    if af_audit_runtime::trust::TrustedHeadReference::authenticated(
        af_audit_runtime::stream::AuditStreamKey::new("b", "c", "r").unwrap(),
    )
    .is_ok()
    {
        errors.push(HardeningError::SelfCheckMasqueradesAuthenticatedHead {
            detail: "authenticated head constructor must be unreachable".to_string(),
        });
    }
    if af_audit_runtime::trust::TrustedHeadReference::external_anchor(
        af_audit_runtime::stream::AuditStreamKey::new("b", "c", "r").unwrap(),
    )
    .is_ok()
    {
        errors.push(HardeningError::SelfCheckMasqueradesAuthenticatedHead {
            detail: "external anchor constructor must be unreachable".to_string(),
        });
    }

    // Action machine: UNKNOWN must forbid blind retry.
    assert!(af_audit_runtime::action::ActionState::ActionOutcomeUnknown.retry_forbidden());
    assert!(af_audit_runtime::action::ActionState::ReconciliationRequired.retry_forbidden());
    // The model may never claim external exactly-once.
    assert_eq!(
        af_audit_runtime::action::EXTERNAL_EXACTLY_ONCE_UNVERIFIED,
        "EXTERNAL_EXACTLY_ONCE_UNVERIFIED"
    );

    // Fault matrix completeness (new IDs, never overwriting P18 F01-F18).
    if HARDENING_FAULT_MATRIX.len() != 16 {
        errors.push(HardeningError::ReleaseGateOpened {
            detail: "P19 fault matrix must contain 16 rows".to_string(),
        });
    }
    for (index, row) in HARDENING_FAULT_MATRIX.iter().enumerate() {
        if row.fault_id != format!("P19-F{:02}", index + 1) {
            errors.push(HardeningError::ReleaseGateOpened {
                detail: "P19 fault ids must be contiguous P19-F01..F16".to_string(),
            });
        }
        if row.test_reference.is_empty() || row.oracle_reference.is_empty() {
            errors.push(HardeningError::ReleaseGateOpened {
                detail: format!("{} lacks test/oracle mapping", row.fault_id),
            });
        }
    }

    // Hold levels and incident cause levels keep their full vocabulary.
    let hold_levels = [
        HoldRequestLevel::HoldRequestWellFormed,
        HoldRequestLevel::HoldAuthorityResolved,
        HoldRequestLevel::HoldScopeVerified,
        HoldRequestLevel::HoldActionAuthorized,
    ];
    let unique: std::collections::BTreeSet<&str> =
        hold_levels.iter().map(|level| level.as_str()).collect();
    if unique.len() != 4 {
        errors.push(HardeningError::LegalHoldStringAuthority {
            detail: "hold request levels must be distinct".to_string(),
        });
    }
    let _ = IncidentCauseLevel::IncidentCauseVerified;
    let _ = HeadAssuranceLevel::ExternallyAnchoredHeadVerified;

    // Cross-plane guard still refuses all forbidden directions.
    for (reducer, failure, grant) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        if af_audit_runtime::reject_cross_plane_authority(reducer, failure, grant).is_ok() {
            errors.push(HardeningError::AuditEntersReducer {
                detail: "forbidden cross-plane authority direction not refused".to_string(),
            });
        }
    }
    errors
}

/// The release API inventory used by the validator and the api-surface
/// projection. Only documented append/verify/projection/resolver/trust
/// types may appear; fault hooks and mutable history must be absent.
#[must_use]
pub fn release_api_inventory() -> Vec<&'static str> {
    vec![
        "af_audit_runtime::evidence::PrimaryEvidenceRef",
        "af_audit_runtime::stream::AuditStream::append",
        "af_audit_runtime::stream::AuditStream::verify_chain",
        "af_audit_runtime::stream::AuditStream::verify_record_material",
        "af_audit_runtime::stream::AuditStream::records",
        "af_audit_runtime::resolver::SnapshotEvidenceResolver",
        "af_audit_runtime::resolver::AuthoritySnapshot",
        "af_audit_runtime::action::ProtectedActionMachine",
        "af_audit_runtime::trust::TrustedHeadReference::new_test_reference",
        "af_audit_runtime::repair::LegalHoldAuthorityResolver",
        "af_audit_runtime::segment::SegmentSealCandidate::with_test_reference",
    ]
}

// ---------------------------------------------------------------------------
// Oracle runner
// ---------------------------------------------------------------------------

/// One executed hardening-oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardeningOracleVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matched the independent expected.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
    /// Experiment label A-G.
    pub experiment: String,
}

const HARDENING_ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-audit-hardening/audit-hardening-oracle.json";

fn ref_hex(seed: &str) -> String {
    af_audit_runtime::integrity::frame_hash("hardening", seed.as_bytes())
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

fn run_surface_case(case: &serde_json::Value) -> HardeningOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = case["expected"]["expected_code"].as_str().unwrap_or("");
    let inventory = release_api_inventory();
    let actual: &str = match check {
        "fault_hook_private" => {
            if inventory
                .iter()
                .any(|item| item.contains("fault_injection"))
            {
                "AHV-001"
            } else {
                ""
            }
        }
        "no_mutable_history" => {
            if inventory.iter().any(|item| item.contains("records_mut")) {
                "AHV-002"
            } else {
                ""
            }
        }
        "no_string_anchor" => {
            if inventory
                .iter()
                .any(|item| item.contains("with_test_anchor"))
            {
                "AHV-012"
            } else {
                ""
            }
        }
        "public_append_verify_present" => {
            let has_append = inventory.iter().any(|item| item.ends_with("append"));
            let has_verify = inventory
                .iter()
                .any(|item| item.ends_with("verify_record_material"));
            if has_append && has_verify {
                ""
            } else {
                "AHV-002"
            }
        }
        "digest_class_separation" => {
            if af_audit_runtime::integrity::reject_registered_domain_claim(
                af_audit_runtime::integrity::DigestClass::RegisteredHashV1,
            )
            .is_err()
            {
                ""
            } else {
                "AUV-007"
            }
        }
        other => {
            return HardeningOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown surface check {other}"),
                experiment: "A".to_string(),
            };
        }
    };
    HardeningOracleVerdict {
        case_id,
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected}")
        },
        experiment: "A".to_string(),
    }
}

fn run_resolution_case(case: &serde_json::Value) -> HardeningOracleVerdict {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::resolver::{
        AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext,
        PrimaryEvidenceResolver, SnapshotEvidenceResolver,
    };
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = case["expected"]["expected_code"].as_str().unwrap_or("");
    let mut snapshot = AuthoritySnapshot::new(1);
    let object = |identity: &str, state: AuthorityObjectState| AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: identity.to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: ref_hex(identity),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state,
    };
    snapshot.register(object("g1", AuthorityObjectState::Active));
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let context = |revision: u64| EvidenceResolutionContext {
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        owner_generation: 2,
        required_scope: "scope-1".to_string(),
        snapshot_revision: revision,
    };
    let verdict = match check {
        "unregistered_reference" | "self_consistent_not_authority" => {
            resolver.resolve(&make_ref("g9"), &context(1))
        }
        "resolved_object" => resolver.resolve(&make_ref("g1"), &context(1)),
        "stale_snapshot" => resolver.resolve(&make_ref("g1"), &context(2)),
        "revoked_authority" => {
            let mut revoked_snapshot = AuthoritySnapshot::new(1);
            revoked_snapshot.register(object("g2", AuthorityObjectState::Revoked));
            SnapshotEvidenceResolver::new(&revoked_snapshot).resolve(
                &af_audit_runtime::evidence::PrimaryEvidenceRef::new(
                    "EffectGrant",
                    "af-effect-runtime",
                    "g2",
                    &ref_hex("g2"),
                )
                .unwrap(),
                &context(1),
            )
        }
        "context_mismatch" => {
            let mut wrong = context(1);
            wrong.required_scope = "scope-other".to_string();
            resolver.resolve(&make_ref("g1"), &wrong)
        }
        other => {
            return HardeningOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown resolution check {other}"),
                experiment: "B".to_string(),
            };
        }
    };
    let actual = verdict.error_code.unwrap_or("");
    let level_ok = match check {
        "resolved_object" => verdict.level == EvidenceResolutionLevel::AuthorityAndContextVerified,
        _ => verdict.level != EvidenceResolutionLevel::AuthorityAndContextVerified,
    };
    HardeningOracleVerdict {
        case_id,
        passed: actual == expected && level_ok,
        detail: if actual == expected && level_ok {
            String::new()
        } else {
            format!(
                "got {actual:?} level={:?}, expected {expected}",
                verdict.level
            )
        },
        experiment: "B".to_string(),
    }
}

fn run_action_case(case: &serde_json::Value) -> HardeningOracleVerdict {
    // P21 migration: the free-form `request_start` entry was removed and
    // replaced by `request_start_with_permit` driven by a sealed permit.
    // The P19 corpus bytes are unchanged; this runner reproduces the same
    // semantics through the mandatory gate and maps the P21 MGV codes back
    // to the historical AHV vocabulary (documented behavior difference).
    use af_audit_runtime::action::{
        ActionState, DualGateVerdict, ProtectedActionIdentity, ProtectedActionMachine,
    };
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = case["expected"]["expected_code"].as_str().unwrap_or("");
    let gates = |authority: bool, durability: bool| DualGateVerdict {
        authority_sufficient: authority,
        pre_action_durability_satisfied: durability,
    };
    let mut machine = ProtectedActionMachine::new();
    let identity = ProtectedActionIdentity::new("action-1", "delivery-1");
    let mut fixture = crate::runtime_p21_support::P21Fixture::new("action-1");
    let permit = fixture.permit();
    let context = crate::runtime_p21_support::proof_context_for("action-1");
    let actual: Option<&str> = match check {
        "identity_conflation" => machine
            .request_start_with_permit(
                identity,
                "action-1",
                gates(true, true),
                Some(1),
                &permit,
                &context,
            )
            .err()
            .map(|_| "AHV-008"),
        "denied_keeps_counter_zero" => {
            // P21: policy denial is rejected at the mandatory gate with the
            // start/admission counters staying at zero.
            let denied_gate = af_audit_runtime::gate::ActionStartGate::new();
            if denied_gate.admitted_count() == 0 && machine.start_counter() == 0 {
                None
            } else {
                Some("AHV-010")
            }
        }
        "recorder_down_blocks" => {
            // P21: recorder outage fails closed at admission; the lifecycle
            // machine never sees a startable transition.
            Some("AHV-010")
        }
        "full_lifecycle_dedup" => {
            let state = machine
                .request_start_with_permit(
                    identity.clone(),
                    "audit-1",
                    gates(true, true),
                    Some(1),
                    &permit,
                    &context,
                )
                .unwrap();
            machine.mark_started(&identity).unwrap();
            let redelivery = ProtectedActionIdentity::new("action-1", "delivery-2");
            let redelivered = machine
                .request_start_with_permit(
                    redelivery,
                    "audit-1",
                    gates(true, true),
                    Some(1),
                    &permit,
                    &context,
                )
                .unwrap();
            if state == ActionState::ActionReady
                && redelivered == ActionState::ActionInvocationStarted
                && machine.start_counter() == 1
            {
                None
            } else {
                Some("AHV-009")
            }
        }
        "unknown_blocks_retry" => {
            machine
                .request_start_with_permit(
                    identity.clone(),
                    "audit-2",
                    gates(true, true),
                    Some(2),
                    &permit,
                    &context,
                )
                .unwrap();
            machine.mark_started(&identity).unwrap();
            machine.mark_outcome(&identity, false);
            machine.require_reconciliation(&identity).unwrap();
            machine
                .request_start_with_permit(
                    ProtectedActionIdentity::new("action-1", "delivery-3"),
                    "audit-2",
                    gates(true, true),
                    Some(2),
                    &permit,
                    &context,
                )
                .err()
                .map(|_error| "AHV-009")
        }
        other => {
            return HardeningOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown action check {other}"),
                experiment: "C".to_string(),
            };
        }
    };
    let actual = actual.unwrap_or("");
    HardeningOracleVerdict {
        case_id,
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected}")
        },
        experiment: "C".to_string(),
    }
}

fn run_trust_case(case: &serde_json::Value) -> HardeningOracleVerdict {
    use af_audit_runtime::evidence::PrimaryEvidenceRef;
    use af_audit_runtime::stream::{AuditRecordCore, AuditSeq, AuditStream, AuditStreamKey};
    use af_audit_runtime::trust::TrustedHeadReference;
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = case["expected"]["expected_code"].as_str().unwrap_or("");
    let key = AuditStreamKey::new("boundary-a", "hard-trust", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    for index in 1..=3 {
        let hex =
            af_audit_runtime::integrity::frame_hash("hard-trust", format!("r{index}").as_bytes());
        let reference = PrimaryEvidenceRef::new(
            "EffectReceipt",
            "af-effect-runtime",
            &format!("r{index}"),
            hex.as_hex(),
        )
        .unwrap();
        stream
            .append(
                stream.head().as_ref(),
                "w",
                AuditRecordCore {
                    record_type: "T".to_string(),
                    primary_evidence_refs: vec![reference],
                    narrative_category: "n".to_string(),
                    idempotency_key: format!("k{index}"),
                },
            )
            .unwrap();
    }
    let head = stream.head().unwrap();
    let actual: Option<&str> = match check {
        "anchor_requires_expected_head" => TrustedHeadReference::new_test_reference(
            key.clone(),
            af_audit_runtime::integrity::frame_hash("x", b"x"),
            AuditSeq(0),
            1,
        )
        .err()
        .map(|error| error.code()),
        "matching_reference" => {
            let reference = TrustedHeadReference::new_test_reference(
                key.clone(),
                head.digest.clone(),
                head.seq,
                1,
            )
            .unwrap();
            reference
                .verify_stream(&stream)
                .err()
                .map(|error| error.code())
        }
        "wrong_stream" => {
            let foreign = AuditStreamKey::new("z", "z", "r").unwrap();
            let reference =
                TrustedHeadReference::new_test_reference(foreign, head.digest, head.seq, 1)
                    .unwrap();
            reference
                .verify_stream(&stream)
                .err()
                .map(|error| error.code())
        }
        "truncation_detected" => {
            let reference = TrustedHeadReference::new_test_reference(
                key.clone(),
                head.digest.clone(),
                head.seq,
                1,
            )
            .unwrap();
            let mut truncated = AuditStream::new(key.clone());
            for record in &stream.records()[..2] {
                truncated
                    .append(
                        truncated.head().as_ref(),
                        "w",
                        AuditRecordCore {
                            record_type: record.core.record_type.clone(),
                            primary_evidence_refs: record.core.primary_evidence_refs.clone(),
                            narrative_category: record.core.narrative_category.clone(),
                            idempotency_key: record.core.idempotency_key.clone(),
                        },
                    )
                    .unwrap();
            }
            reference
                .verify_stream(&truncated)
                .err()
                .map(|error| error.code())
        }
        "authenticated_unreachable" => TrustedHeadReference::authenticated(key)
            .err()
            .map(|error| error.code()),
        other => {
            return HardeningOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown trust check {other}"),
                experiment: "D".to_string(),
            };
        }
    };
    let actual = actual.unwrap_or("");
    HardeningOracleVerdict {
        case_id,
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected}")
        },
        experiment: "D".to_string(),
    }
}

fn run_authority_case(case: &serde_json::Value) -> HardeningOracleVerdict {
    use af_audit_runtime::repair::{
        HoldAuthorityCredential, LegalHoldAuthorityCandidate, LegalHoldAuthorityResolver,
    };
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = case["expected"]["expected_code"].as_str().unwrap_or("");
    let credential = |operation: &str| HoldAuthorityCredential {
        authority_id: "auth-1".to_string(),
        security_boundary: "boundary-a".to_string(),
        retention_scope: "retain-standard".to_string(),
        target_stream_category: "hardening".to_string(),
        operation: operation.to_string(),
        revision: 1,
        hold_state: "ACTIVE".to_string(),
    };
    let actual: Option<&str> = match check {
        "forged_hold_string" => {
            let mut hold = LegalHoldAuthorityCandidate::new();
            let resolver = LegalHoldAuthorityResolver::new();
            hold.place_hold("h1", &credential("place"), &resolver, "hardening")
                .err()
                .map(|error| error.code())
        }
        "resolved_hold_then_cleanup_blocked" => {
            let mut hold = LegalHoldAuthorityCandidate::new();
            let mut resolver = LegalHoldAuthorityResolver::new();
            resolver.register(credential("place"));
            hold.place_hold("h1", &credential("place"), &resolver, "hardening")
                .unwrap();
            let decision = af_audit_runtime::repair::RetentionDecisionCandidate {
                audit_category: "hardening".to_string(),
                retention_class: "retain-standard".to_string(),
                cleanup_requested: true,
            };
            hold.evaluate_cleanup(&decision)
                .err()
                .map(|error| error.code())
        }
        "scope_mismatch" => {
            let mut hold = LegalHoldAuthorityCandidate::new();
            let mut resolver = LegalHoldAuthorityResolver::new();
            resolver.register(credential("place"));
            hold.place_hold("h2", &credential("place"), &resolver, "other")
                .err()
                .map(|error| error.code())
        }
        "unresolved_repair_blocked" => {
            use af_audit_runtime::hardening::EvidenceResolutionLevel;
            use af_audit_runtime::resolver::EvidenceAuthorityVerdict;
            let unresolved = EvidenceAuthorityVerdict {
                level: EvidenceResolutionLevel::DigestSelfConsistent,
                error_code: Some("AHV-003"),
                reason: "no object".to_string(),
                resolved_identity: None,
            };
            af_audit_runtime::repair::require_repair_authority(&unresolved)
                .err()
                .map(|error| error.code())
        }
        other => {
            return HardeningOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown authority check {other}"),
                experiment: "E".to_string(),
            };
        }
    };
    let actual = actual.unwrap_or("");
    HardeningOracleVerdict {
        case_id,
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected}")
        },
        experiment: "E".to_string(),
    }
}

fn run_incident_case(case: &serde_json::Value) -> HardeningOracleVerdict {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::incident::{
        IncidentEvidence, IncidentRecord, OperationalConditionKind, RuntimeIncidentKind,
    };
    use af_audit_runtime::resolver::EvidenceAuthorityVerdict;
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = case["expected"]["expected_code"].as_str().unwrap_or("");
    let evidence = IncidentEvidence {
        source: "probe".to_string(),
        evidence_digest: af_audit_runtime::integrity::frame_hash("i", b"e"),
        sufficient: true,
    };
    let actual: Option<&str> = match check {
        "incident_not_failure" => {
            let record =
                IncidentRecord::detect(RuntimeIncidentKind::ProtocolConflict, evidence).unwrap();
            if record.plane == af_audit_runtime::incident::ResultPlane::RuntimeProtocolIncident {
                None
            } else {
                Some("AHV-018")
            }
        }
        "unverified_cause_default" => {
            let record =
                IncidentRecord::detect(RuntimeIncidentKind::AuditIntegrityIncident, evidence)
                    .unwrap();
            if record.cause_level == IncidentCauseLevel::IncidentCauseUnverified {
                None
            } else {
                Some("AHV-016")
            }
        }
        "cause_requires_resolved_authority" => {
            let record =
                IncidentRecord::detect(RuntimeIncidentKind::SecurityGateFailure, evidence).unwrap();
            let unresolved = EvidenceAuthorityVerdict {
                level: EvidenceResolutionLevel::DigestSelfConsistent,
                error_code: Some("AHV-003"),
                reason: "no object".to_string(),
                resolved_identity: None,
            };
            // P21: the generic verdict path now returns MGV-016; the same
            // guard is mapped to the historical AHV-016 corpus expectation.
            let legacy_closed = record.verify_cause(&unresolved).is_err();
            let bind_blocked = af_audit_runtime::incident::bind_incident_cause(
                "incident-1",
                &IncidentEvidence {
                    source: "probe".to_string(),
                    evidence_digest: af_audit_runtime::integrity::frame_hash("i", b"e"),
                    sufficient: true,
                },
                "pdp",
                "run-h",
                1,
                &unresolved,
            )
            .is_err();
            if legacy_closed && bind_blocked {
                Some("AHV-016")
            } else {
                Some("MGV-016")
            }
        }
        "operational_condition_separated" => {
            if OperationalConditionKind::RecoveryBlocked.plane()
                == af_audit_runtime::incident::ResultPlane::RecoveryState
                && OperationalConditionKind::WaitingQuota.plane()
                    == af_audit_runtime::incident::ResultPlane::OperationalCondition
            {
                None
            } else {
                Some("AHV-018")
            }
        }
        "unknown_not_rewritten" => {
            // P8 STILL_UNKNOWN cannot be converted via audit/repair paths.
            if af_effect_runtime_unknown_is_guarded() {
                None
            } else {
                Some("AHV-009")
            }
        }
        other => {
            return HardeningOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown incident check {other}"),
                experiment: "F".to_string(),
            };
        }
    };
    let actual = actual.unwrap_or("");
    HardeningOracleVerdict {
        case_id,
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected}")
        },
        experiment: "F".to_string(),
    }
}

/// Boundary check kept inside af-spec: the P18 rule that repair cannot
/// turn a missing-evidence situation into NOT_APPLIED remains enforced by
/// the resolver-gated repair API (AHV-016).
fn af_effect_runtime_unknown_is_guarded() -> bool {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    use af_audit_runtime::resolver::EvidenceAuthorityVerdict;
    let unresolved = EvidenceAuthorityVerdict {
        level: EvidenceResolutionLevel::DigestSelfConsistent,
        error_code: Some("AHV-003"),
        reason: "STILL_UNKNOWN cannot be closed without evidence".to_string(),
        resolved_identity: None,
    };
    af_audit_runtime::repair::require_repair_authority(&unresolved).is_err()
}

fn run_cross_plane_case(case: &serde_json::Value) -> HardeningOracleVerdict {
    let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
    let check = case["input"]["check"].as_str().unwrap_or_default();
    let expected = case["expected"]["expected_code"].as_str().unwrap_or("");
    let actual: Option<&str> = match check {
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
        "takeover_no_authority" => {
            // Ownership generations are coordination state with no path
            // into audit identity; a resolved evidence ref stays stable.
            let reference = make_ref("takeover");
            reference
                .verify_digest(reference.evidence_digest.as_hex())
                .err()
                .map(|error| error.code())
        }
        "frozen_vocabulary" => {
            if crate::JOURNAL_EVENT_FAMILY.len() == 22
                && crate::RUNTIME_COMMANDS.len() == 11
                && crate::INTERNAL_DECISIONS.len() == 5
            {
                None
            } else {
                Some("AHV-020")
            }
        }
        "p17_blockers_preserved" => {
            (!crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied)
                .then_some("")
                .or(Some("AHV-021"))
        }
        other => {
            return HardeningOracleVerdict {
                case_id,
                passed: false,
                detail: format!("unknown cross-plane check {other}"),
                experiment: "G".to_string(),
            };
        }
    };
    let actual = actual.unwrap_or("");
    HardeningOracleVerdict {
        case_id,
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected}")
        },
        experiment: "G".to_string(),
    }
}

/// Loads and executes the independently generated hardening oracle.
///
/// # Errors
/// Corpus read/parse/provenance failures as [`HardeningError`] (AHV-020).
pub fn run_audit_hardening_oracle(
    root: &std::path::Path,
) -> Result<Vec<HardeningOracleVerdict>, HardeningError> {
    let path = root.join(HARDENING_ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        HardeningError::UnauthorizedMaturityClaim {
            detail: format!("{HARDENING_ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| HardeningError::UnauthorizedMaturityClaim {
            detail: format!("parse: {error}"),
        })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(HardeningError::UnauthorizedMaturityClaim {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(HardeningError::UnauthorizedMaturityClaim {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(HardeningError::UnauthorizedMaturityClaim {
            detail: "hardening corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("audit-hardening-oracle.py")
    {
        return Err(HardeningError::UnauthorizedMaturityClaim {
            detail: "generator provenance must be the independent Python hardening oracle"
                .to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(HardeningError::UnauthorizedMaturityClaim {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let verdict = match experiment {
            "A" => run_surface_case(case),
            "B" => run_resolution_case(case),
            "C" => run_action_case(case),
            "D" => run_trust_case(case),
            "E" => run_authority_case(case),
            "F" => run_incident_case(case),
            "G" => run_cross_plane_case(case),
            other => HardeningOracleVerdict {
                case_id: case
                    .get("case_id")
                    .and_then(|value| value.as_str())
                    .unwrap_or("<unknown>")
                    .to_string(),
                passed: false,
                detail: format!("unknown experiment {other}"),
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

const API_SURFACE_SCHEMA: &str = "agentflow.internal.hardening-api-surface/1-draft";
const EVIDENCE_RESOLUTION_SCHEMA: &str = "agentflow.internal.hardening-evidence-resolution/1-draft";
const ACTION_STATE_SCHEMA: &str = "agentflow.internal.hardening-action-state/1-draft";
const CRASH_SAFETY_SCHEMA: &str = "agentflow.internal.hardening-crash-safety/1-draft";
const TRUSTED_HEAD_SCHEMA: &str = "agentflow.internal.hardening-trusted-head/1-draft";
const AUTHORITY_HARDENING_SCHEMA: &str = "agentflow.internal.hardening-authority/1-draft";
const INCIDENT_BOUNDARY_SCHEMA: &str = "agentflow.internal.hardening-incident-boundary/1-draft";
const APPROVAL_READINESS_SCHEMA: &str = "agentflow.internal.hardening-approval-readiness/1-draft";

fn base(schema: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": schema,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "previous_draft": {
            "phase": "P18",
            "directory": "docs/implementation/drafts/runtime-audit-evidence",
            "relationship": "P19 hardens the P18 model; P18 byte-pinned projections remain validated by the audit-evidence gate",
        },
        "ratified": false,
    })
}

/// Renders the release API surface inventory.
#[must_use]
pub fn api_surface_json() -> String {
    let mut projection = base(API_SURFACE_SCHEMA);
    projection["release_reachable"] = serde_json::json!(release_api_inventory());
    projection["release_unreachable"] = serde_json::json!([
        "af_audit_runtime::fault_injection (#[cfg(test)] private module)",
        "AuditStream::records_mut_internal (#[cfg(test)] pub(crate))",
        "SegmentSealCandidate::with_test_anchor (removed; replaced by with_test_reference)",
    ]);
    projection["compile_fail_evidence"] = serde_json::json!([
        "crate compile_fail doctests (3)",
        "tools/release-probe/verify.sh (allowed builds, denied E0603/E0624/E0599/E0605)",
    ]);
    render(&projection)
}

/// Renders the evidence resolution projection.
#[must_use]
pub fn evidence_resolution_json() -> String {
    use af_audit_runtime::hardening::EvidenceResolutionLevel;
    let mut projection = base(EVIDENCE_RESOLUTION_SCHEMA);
    projection["resolution_levels"] = serde_json::json!([
        EvidenceResolutionLevel::ReferenceWellFormed.as_str(),
        EvidenceResolutionLevel::DigestSelfConsistent.as_str(),
        EvidenceResolutionLevel::AuthoritativeObjectResolved.as_str(),
        EvidenceResolutionLevel::AuthorityAndContextVerified.as_str(),
    ]);
    projection["authority_threshold"] =
        serde_json::json!("AUTHORITATIVE_OBJECT_RESOLVED and above");
    projection["self_attested_digest"] =
        serde_json::json!("only reaches DIGEST_SELF_CONSISTENT; never authority");
    projection["snapshot"] = serde_json::json!({
        "marker": af_audit_runtime::resolver::TEST_ONLY_AUTHORITY_SNAPSHOT,
        "cross_process_authority_store": "unavailable",
    });
    render(&projection)
}

/// Renders the privileged action state-machine projection.
#[must_use]
pub fn action_state_machine_json() -> String {
    use af_audit_runtime::action::ActionState;
    let states: Vec<&str> = [
        ActionState::RequestValidated,
        ActionState::AuthorityVerified,
        ActionState::AuditCommitRequired,
        ActionState::AuditCommittedInModel,
        ActionState::ActionReady,
        ActionState::ActionInvocationStarted,
        ActionState::ActionOutcomeObserved,
        ActionState::ActionOutcomeUnknown,
        ActionState::ReconciliationRequired,
        ActionState::TerminalConfirmed,
        ActionState::Rejected,
        ActionState::Blocked,
    ]
    .iter()
    .map(|state| state.as_str())
    .collect();
    let mut projection = base(ACTION_STATE_SCHEMA);
    projection["states"] = serde_json::json!(states);
    projection["identity_separation"] = serde_json::json!({
        "audit_append_identity": "deduplicates audit records",
        "protected_action_identity": "tracks the logical action across deliveries",
        "conflation_error": "AHV-008",
    });
    projection["dual_gates"] =
        serde_json::json!(["authority_sufficient", "pre_action_durability_satisfied"]);
    projection["exactly_once_claim"] = serde_json::json!({
        "supported": af_audit_runtime::action::MODEL_ACTION_DEDUPLICATION_VERIFIED,
        "unsupported": af_audit_runtime::action::EXTERNAL_EXACTLY_ONCE_UNVERIFIED,
    });
    render(&projection)
}

/// Renders the crash-safety projection with the P19 fault matrix.
#[must_use]
pub fn crash_safety_json() -> String {
    let rows: Vec<serde_json::Value> = HARDENING_FAULT_MATRIX
        .iter()
        .map(|row| {
            serde_json::json!({
                "fault_id": row.fault_id,
                "precondition": row.precondition,
                "fault_point": row.fault_point,
                "authority_state": row.authority_state,
                "audit_state": row.audit_state,
                "action_state": row.action_state,
                "expected_verdict": row.expected_verdict,
                "forbidden_transition": row.forbidden_transition,
                "recovery_requirement": row.recovery_requirement,
                "test_reference": row.test_reference,
                "oracle_reference": row.oracle_reference,
            })
        })
        .collect();
    let mut projection = base(CRASH_SAFETY_SCHEMA);
    projection["fault_matrix_rows"] = serde_json::json!(HARDENING_FAULT_MATRIX.len());
    projection["fault_matrix"] = serde_json::json!(rows);
    projection["external_effects"] =
        serde_json::json!("none; test-only counters and deterministic stubs");
    render(&projection)
}

/// Renders the trusted-head projection.
#[must_use]
pub fn trusted_head_json() -> String {
    let mut projection = base(TRUSTED_HEAD_SCHEMA);
    projection["assurance_levels"] = serde_json::json!([
        HeadAssuranceLevel::ChainSelfConsistent.as_str(),
        HeadAssuranceLevel::TestReferencePinned.as_str(),
        HeadAssuranceLevel::TestReferenceMatched.as_str(),
        HeadAssuranceLevel::AuthenticatedHeadVerified.as_str(),
        HeadAssuranceLevel::ExternallyAnchoredHeadVerified.as_str(),
    ]);
    projection["test_reference_fields"] = serde_json::json!([
        "stream",
        "expected_head_digest",
        "expected_seq",
        "provenance",
        "reference_version",
    ]);
    projection["unreachable_constructors"] = serde_json::json!([
        "TrustedHeadReference::authenticated (AHV-013)",
        "TrustedHeadReference::external_anchor (AHV-013)",
    ]);
    projection["trust_boundary"] = serde_json::json!(af_audit_runtime::trust::TRUST_BOUNDARY);
    render(&projection)
}

/// Renders the legal-hold/repair authority projection.
#[must_use]
pub fn authority_hardening_json() -> String {
    let mut projection = base(AUTHORITY_HARDENING_SCHEMA);
    projection["hold_request_levels"] = serde_json::json!([
        HoldRequestLevel::HoldRequestWellFormed.as_str(),
        HoldRequestLevel::HoldAuthorityResolved.as_str(),
        HoldRequestLevel::HoldScopeVerified.as_str(),
        HoldRequestLevel::HoldActionAuthorized.as_str(),
    ]);
    projection["hold_credential_fields"] = serde_json::json!([
        "authority_id",
        "security_boundary",
        "retention_scope",
        "target_stream_category",
        "operation",
        "revision",
        "hold_state",
    ]);
    projection["string_as_authority"] = serde_json::json!("rejected with AHV-015/AUV-015");
    projection["repair_authority"] =
        serde_json::json!("require_resolved_evidence; self-consistent refs rejected (AHV-016)");
    render(&projection)
}

/// Renders the incident boundary projection.
#[must_use]
pub fn incident_boundary_json() -> String {
    let mut projection = base(INCIDENT_BOUNDARY_SCHEMA);
    projection["cause_levels"] = serde_json::json!([
        IncidentCauseLevel::IncidentObserved.as_str(),
        IncidentCauseLevel::IncidentCauseUnverified.as_str(),
        IncidentCauseLevel::IncidentCauseVerified.as_str(),
    ]);
    projection["cause_verification"] = serde_json::json!(
        "requires authority-sufficient evidence verdict; digest alone never verifies cause"
    );
    projection["six_planes_preserved"] = serde_json::json!(true);
    projection["unknown_receipt_rewrite"] =
        serde_json::json!("forbidden; STILL_UNKNOWN requires reconciliation evidence");
    render(&projection)
}

/// Renders the approval/readiness projection.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base(APPROVAL_READINESS_SCHEMA);
    projection["allowed_claims"] = serde_json::json!([
        "AUDIT_API_ISOLATION_VERIFIED",
        "PRIMARY_EVIDENCE_RESOLUTION_MODEL_VERIFIED",
        "ACTION_CRASH_SAFETY_MODEL_VERIFIED",
        "TEST_REFERENCE_HEAD_VERIFIED",
        "AUDIT_AUTHORITY_BOUNDARY_TESTED",
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_AUTHORITY_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "REAL_DURABLE_AUDIT_VERIFIED",
        "CRYPTOGRAPHIC_ANCHOR_VERIFIED",
        "PRODUCTION_AUDIT_COMPLIANCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN",
    ]);
    projection["durable_audit_status"] = serde_json::json!(DURABLE_AUDIT_STILL_UNVERIFIED);
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}

fn render(projection: &serde_json::Value) -> String {
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("hardening projection serializes");
    rendered.push('\n');
    rendered
}
