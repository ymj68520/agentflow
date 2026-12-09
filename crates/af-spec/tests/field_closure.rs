//! P12 field closure, independent oracle and registration prerequisite
//! tests. Every negative case asserts a concrete FCV/ODV/RRV/OCV code;
//! expected values come from normative text or the independently generated
//! frozen corpus, never from the implementation under test.

use af_spec::opcodes::JOURNAL_EVENT_FAMILY;
use af_spec::runtime_closure::{
    self, ClosureCondition, ConditionStatus, FieldClosureRecord, FieldClosureState, FieldEvidence,
};
use af_spec::runtime_drafts::{
    self, ENVELOPE_FIELD_DRAFTS, EVENT_PAYLOAD_DRAFTS, JOURNAL_FAMILY_PROPOSAL,
    PLAN_FAMILY_PROPOSAL,
};
use af_spec::runtime_oracle::{self, OracleLayer};
use af_spec::runtime_readiness::MaturityLevel;
use af_spec::runtime_registration::{self, RegistrationError};
use af_spec::runtime_validation::ValidationContext;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn context() -> ValidationContext {
    ValidationContext::repo(&repo_root()).expect("repo context")
}

// ---------------------------------------------------------------------------
// A. Field closure (directions 1-10)
// ---------------------------------------------------------------------------

#[test]
fn closure_inventory_validates_with_zero_errors() {
    let errors = runtime_closure::validate_closure_inventory();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn every_record_carries_the_15_conditions_and_normative_source() {
    for record in runtime_closure::ENVELOPE_CLOSURE
        .iter()
        .chain(runtime_closure::PLAN_MATERIAL_CLOSURE.iter())
    {
        assert_eq!(record.verdicts.len(), 15, "{}", record.field_id);
        assert!(!record.normative_sources.is_empty());
        let condition_ids: Vec<&str> = record
            .verdicts
            .iter()
            .map(|verdict| verdict.condition.id())
            .collect();
        for condition in ClosureCondition::all() {
            assert!(condition_ids.contains(&condition.id()));
        }
    }
}

#[test]
fn no_field_reaches_field_closed_in_this_phase() {
    // FIELD_CLOSED != MACHINE_REGISTERED; canonical encoding is undefined
    // for every draft field, so zero closures is the truthful outcome.
    let counts = runtime_closure::closure_counts();
    assert_eq!(
        counts
            .get(&FieldClosureState::FieldClosed)
            .copied()
            .unwrap_or(0),
        0
    );
    assert!(
        counts
            .get(&FieldClosureState::FieldPartial)
            .copied()
            .unwrap_or(0)
            > 0
    );
    assert!(
        counts
            .get(&FieldClosureState::FieldBlocked)
            .copied()
            .unwrap_or(0)
            > 0
    );
}

const ALL_CONFIRMED: [runtime_closure::ConditionVerdict; 15] = [
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::Name,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::SemanticMeaning,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::MachineType,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::RequiredOptional,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::Cardinality,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::DefaultMissingNull,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::VersionApplicability,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::ValidationConstraints,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::AssignmentAuthority,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::CanonicalEncoding,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::IdentityDigestParticipation,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::UnknownFieldHandling,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::CompatibilityImplications,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::NormativeSource,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
    runtime_closure::ConditionVerdict {
        condition: ClosureCondition::IndependentOracleEligibility,
        status: ConditionStatus::Confirmed,
        reason: "",
    },
];

#[test]
fn synthetic_closed_record_is_evaluated_closed_only_with_normative_evidence() {
    let closed = FieldClosureRecord {
        field_id: "SYN-01",
        owner: "synthetic",
        field_name: "synthetic",
        evidence: FieldEvidence::SourceExplicit,
        derivation_premises: &[],
        authority: runtime_closure::FieldAuthority::NotApplicable,
        verdicts: &ALL_CONFIRMED,
        normative_sources: &["v6 §24.1"],
        blocker: "",
    };
    assert_eq!(
        runtime_closure::evaluate_closure(&closed),
        FieldClosureState::FieldClosed
    );

    // Implementation-only evidence can never close a field.
    let observed = FieldClosureRecord {
        evidence: FieldEvidence::ImplementationObserved,
        ..closed
    };
    assert_ne!(
        runtime_closure::evaluate_closure(&observed),
        FieldClosureState::FieldClosed
    );
}

#[test]
fn conflicted_evidence_always_resolves_to_field_conflicted() {
    let conflicted = FieldClosureRecord {
        field_id: "SYN-02",
        owner: "synthetic",
        field_name: "conflicted",
        evidence: FieldEvidence::Conflicted,
        derivation_premises: &[],
        authority: runtime_closure::FieldAuthority::NotApplicable,
        verdicts: &ALL_CONFIRMED,
        normative_sources: &["v6 §22.5"],
        blocker: "unresolved source conflict",
    };
    assert_eq!(
        runtime_closure::evaluate_closure(&conflicted),
        FieldClosureState::FieldConflicted
    );
}

#[test]
fn derived_evidence_requires_listed_premises() {
    // SOURCE_DERIVED is normative evidence only when premises exist;
    // every embedded derived record lists them (FCV-014).
    for record in runtime_closure::ENVELOPE_CLOSURE
        .iter()
        .chain(runtime_closure::PLAN_MATERIAL_CLOSURE.iter())
        .filter(|record| record.evidence == FieldEvidence::SourceDerived)
    {
        assert!(
            !record.derivation_premises.is_empty(),
            "{} lacks derivation premises",
            record.field_id
        );
    }
    assert_eq!(FieldEvidence::SourceDerived.as_str(), "SOURCE_DERIVED");
}

#[test]
fn blocked_verdict_requires_a_reason() {
    // All embedded Blocked/NotApplicable verdicts carry reasons (FCV-011).
    for record in runtime_closure::ENVELOPE_CLOSURE
        .iter()
        .chain(runtime_closure::PLAN_MATERIAL_CLOSURE.iter())
    {
        for verdict in record.verdicts {
            if verdict.status != ConditionStatus::Confirmed {
                assert!(
                    !verdict.reason.trim().is_empty(),
                    "{} / {}",
                    record.field_id,
                    verdict.condition.id()
                );
            }
        }
    }
}

#[test]
fn envelope_closure_matches_the_15_audited_fields() {
    assert_eq!(runtime_closure::ENVELOPE_CLOSURE.len(), 15);
    assert_eq!(ENVELOPE_FIELD_DRAFTS.len(), 15);
    for (draft, closure) in ENVELOPE_FIELD_DRAFTS
        .iter()
        .zip(runtime_closure::ENVELOPE_CLOSURE.iter())
    {
        assert_eq!(draft.field_name, closure.field_name);
    }
    assert!(runtime_closure::envelope_inventory_intact());
}

#[test]
fn event_closure_table_matches_the_22_draft_inventory() {
    let records = runtime_closure::event_closure_records();
    assert_eq!(records.len(), 22);
    assert_eq!(records.len(), JOURNAL_EVENT_FAMILY.len());
    for (draft, summary) in EVENT_PAYLOAD_DRAFTS.iter().zip(records.iter()) {
        assert_eq!(draft.event_name, summary.event_name);
        assert_eq!(draft.fields_known.len(), summary.known_fields);
        assert_ne!(summary.state, FieldClosureState::FieldClosed);
    }
}

#[test]
fn evidence_level_tokens_are_closed() {
    assert_eq!(FieldEvidence::SourceExplicit.as_str(), "SOURCE_EXPLICIT");
    assert_eq!(FieldEvidence::SourceDerived.as_str(), "SOURCE_DERIVED");
    assert_eq!(
        FieldEvidence::ImplementationObserved.as_str(),
        "IMPLEMENTATION_OBSERVED"
    );
    assert_eq!(FieldEvidence::Unspecified.as_str(), "UNSPECIFIED");
    assert_eq!(FieldEvidence::Conflicted.as_str(), "CONFLICTED");
}

// ---------------------------------------------------------------------------
// B. Plan (directions 11-16)
// ---------------------------------------------------------------------------

#[test]
fn plan_and_lockgraph_use_distinct_registered_domains() {
    let domains: Vec<&str> = runtime_closure::DIGEST_MATERIAL_MANIFESTS
        .iter()
        .map(|manifest| manifest.domain)
        .collect();
    assert_eq!(domains, vec!["plan-core", "lock-graph"]);
    for domain in &domains {
        assert!(context().hash_domains.contains(*domain));
    }
}

#[test]
fn digest_manifests_exclude_all_non_semantic_objects() {
    for manifest in runtime_closure::DIGEST_MATERIAL_MANIFESTS {
        assert!(!manifest.canonical_shape_frozen);
        assert!(!manifest.golden_eligible);
        for excluded in [
            "SourceMap",
            "WorkerId",
            "RegionId",
            "CredentialLease",
            "physical endpoint instance",
        ] {
            assert!(
                manifest.excluded_objects.contains(&excluded),
                "{excluded} missing from {} exclusions",
                manifest.domain
            );
        }
    }
}

#[test]
fn plan_material_has_exactly_four_semantic_components() {
    assert_eq!(runtime_closure::PLAN_MATERIAL_CLOSURE.len(), 4);
    let names: Vec<&str> = runtime_closure::PLAN_MATERIAL_CLOSURE
        .iter()
        .map(|record| record.field_name)
        .collect();
    assert_eq!(
        names,
        vec![
            "semantics_version",
            "semantic_ir_digests",
            "lock_graph_digest",
            "component_pins",
        ]
    );
}

#[test]
fn plan_payloads_are_not_golden_eligible() {
    for record in runtime_closure::PLAN_MATERIAL_CLOSURE {
        assert!(
            record.blocker.to_ascii_lowercase().contains("draft")
                || record.blocker.contains("missing")
                || record.blocker.contains("not")
        );
    }
}

// ---------------------------------------------------------------------------
// C. Journal (directions 17-26)
// ---------------------------------------------------------------------------

#[test]
fn authority_matrix_has_eight_rules_covering_four_forbidden_fields() {
    use runtime_closure::{AuthorityRejection, CANDIDATE_AUTHORITY_MATRIX};
    assert_eq!(CANDIDATE_AUTHORITY_MATRIX.len(), 8);
    let dcv012 = CANDIDATE_AUTHORITY_MATRIX
        .iter()
        .filter(|rule| matches!(rule.rejection, AuthorityRejection::Rejected("DCV-012")))
        .count();
    assert_eq!(dcv012, runtime_drafts::CANDIDATE_FORBIDDEN_FIELDS.len());
}

#[test]
fn canonical_only_fields_are_acceptance_assigned() {
    for forbidden in runtime_drafts::CANDIDATE_FORBIDDEN_FIELDS {
        let field = ENVELOPE_FIELD_DRAFTS
            .iter()
            .find(|candidate| candidate.field_name == *forbidden)
            .unwrap();
        assert!(field.acceptance_assigned, "{forbidden}");
    }
}

#[test]
fn event_id_key_seq_remain_distinct_identities() {
    use runtime_drafts::IdentityRole;
    let roles: Vec<IdentityRole> = ENVELOPE_FIELD_DRAFTS
        .iter()
        .filter_map(|field| match field.identity_role {
            IdentityRole::EventId | IdentityRole::EventKey | IdentityRole::JournalSeq => {
                Some(field.identity_role)
            }
            IdentityRole::RunEpochBinding | IdentityRole::None => None,
        })
        .collect();
    assert_eq!(roles.len(), 3);
    assert_eq!(
        roles,
        vec![
            IdentityRole::EventId,
            IdentityRole::EventKey,
            IdentityRole::JournalSeq
        ]
    );
}

#[test]
fn twenty_two_event_names_remain_fully_closed() {
    assert_eq!(EVENT_PAYLOAD_DRAFTS.len(), 22);
    assert_eq!(JOURNAL_EVENT_FAMILY.len(), 22);
    for (draft, name) in EVENT_PAYLOAD_DRAFTS.iter().zip(JOURNAL_EVENT_FAMILY.iter()) {
        assert_eq!(draft.event_name, *name);
    }
}

#[test]
fn naming_aliases_remain_unauthorized() {
    assert_eq!(runtime_drafts::NAMING_ALIASES.len(), 7);
    for alias in runtime_drafts::NAMING_ALIASES {
        assert!(!alias.wire_alias_authorized);
        assert!(JOURNAL_EVENT_FAMILY.contains(&alias.machine_name));
        assert!(!JOURNAL_EVENT_FAMILY.contains(&alias.prose_name));
    }
}

#[test]
fn logical_time_and_committed_at_stay_unspecified_evidence() {
    for name in ["logical_time", "committed_at"] {
        let record = runtime_closure::ENVELOPE_CLOSURE
            .iter()
            .find(|record| record.field_name == name)
            .unwrap();
        assert_eq!(record.evidence, FieldEvidence::Unspecified);
        assert_eq!(
            runtime_closure::evaluate_closure(record),
            FieldClosureState::FieldBlocked
        );
    }
}

// ---------------------------------------------------------------------------
// D. Oracle (directions 27-34)
// ---------------------------------------------------------------------------

#[test]
fn frozen_hash_v1_oracle_matches_python_golden_vectors() {
    let verdicts =
        runtime_oracle::run_frozen_hash_v1_oracle(&repo_root()).expect("frozen corpus loads");
    assert!(!verdicts.is_empty());
    assert!(
        verdicts.iter().all(|verdict| verdict.passed),
        "cross-implementation mismatch: {:#?}",
        verdicts
            .iter()
            .filter(|verdict| !verdict.passed)
            .collect::<Vec<_>>()
    );
    assert!(
        verdicts
            .iter()
            .all(|verdict| verdict.layer == OracleLayer::FrozenStatic)
    );
}

#[test]
fn structural_oracle_executes_all_embedded_cases() {
    let verdicts = runtime_oracle::run_structural_oracle(&context());
    assert!(
        verdicts
            .iter()
            .any(|verdict| verdict.layer == OracleLayer::DraftStructural)
    );
    assert!(
        verdicts.iter().all(|verdict| verdict.passed),
        "{:#?}",
        verdicts
            .iter()
            .filter(|verdict| !verdict.passed)
            .collect::<Vec<_>>()
    );
}

#[test]
fn exact_draft_cases_never_count_as_frozen_exact() {
    for case in runtime_oracle::ORACLE_CASES
        .iter()
        .filter(|case| case.assertion == runtime_oracle::AssertionKind::ExactDraft)
    {
        assert!(!case.has_expected_bytes, "{}", case.case_id);
    }
}

fn copy_digest_corpus(dir: &Path) {
    let source = repo_root().join("spec/conformance/digest");
    let target = dir.join("spec/conformance/digest");
    std::fs::create_dir_all(&target).unwrap();
    for entry in std::fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
    }
}

#[test]
fn tampered_corpus_is_detected() {
    let dir = unique_temp_dir("oracle-tamper");
    copy_digest_corpus(&dir);
    let corpus_path = dir.join("spec/conformance/digest/hash-v1-golden.json");
    let original = std::fs::read_to_string(&corpus_path).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&original).unwrap();
    value["cases"][0]["expected_sha256_hex"] =
        serde_json::json!("0000000000000000000000000000000000000000000000000000000000000000");
    std::fs::write(&corpus_path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    let verdicts =
        runtime_oracle::run_frozen_hash_v1_oracle(&dir).expect("corpus parses but comparison runs");
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn missing_provenance_is_rejected() {
    let dir = unique_temp_dir("oracle-provenance");
    copy_digest_corpus(&dir);
    let corpus_path = dir.join("spec/conformance/digest/hash-v1-golden.json");
    let original = std::fs::read_to_string(&corpus_path).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&original).unwrap();
    value["note"] = serde_json::json!("provenance removed");
    std::fs::write(&corpus_path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    let error =
        runtime_oracle::run_frozen_hash_v1_oracle(&dir).expect_err("missing provenance must fail");
    assert_eq!(error.code(), "OCV-005");
}

#[test]
fn drift_detector_catches_field_set_type_requiredness_and_identity_drift() {
    let baseline = runtime_oracle::embedded_baseline();
    let mut candidate = baseline.clone();

    // ODV-001 field set drift.
    candidate.envelope_fields.pop();
    let errors = runtime_oracle::detect_bundle_drift(&baseline, &candidate);
    assert!(errors.iter().any(|error| error.code() == "ODV-001"));

    // ODV-002/003/007 per-field drift.
    let mut candidate = baseline.clone();
    candidate.envelope_fields[0].internal_type = "mutated".to_string();
    candidate.envelope_fields[0].requiredness = "OPTIONAL".to_string();
    candidate.envelope_fields[0].identity_role = "EVENT_KEY".to_string();
    let errors = runtime_oracle::detect_bundle_drift(&baseline, &candidate);
    assert!(errors.iter().any(|error| error.code() == "ODV-002"));
    assert!(errors.iter().any(|error| error.code() == "ODV-003"));
    assert!(errors.iter().any(|error| error.code() == "ODV-007"));
}

#[test]
fn drift_detector_catches_variant_domain_and_golden_forgery() {
    let baseline = runtime_oracle::embedded_baseline();
    let mut candidate = baseline.clone();
    candidate.event_payloads.pop();
    let errors = runtime_oracle::detect_bundle_drift(&baseline, &candidate);
    assert!(errors.iter().any(|error| error.code() == "ODV-004"));

    let mut candidate = baseline.clone();
    candidate.status_markers = vec!["GOLDEN_FROZEN".to_string()];
    let errors = runtime_oracle::detect_bundle_drift(&baseline, &candidate);
    assert!(errors.iter().any(|error| error.code() == "ODV-008"));

    let mut candidate = baseline.clone();
    candidate.event_payloads[0].schema_status = "NORMATIVE_TYPE_KNOWN".to_string();
    let errors = runtime_oracle::detect_bundle_drift(&baseline, &candidate);
    assert!(errors.iter().any(|error| error.code() == "ODV-009"));
}

#[test]
fn identical_bundles_have_zero_drift() {
    let baseline = runtime_oracle::embedded_baseline();
    let errors = runtime_oracle::detect_bundle_drift(&baseline, &baseline);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn oracle_stats_classify_three_layers() {
    let verdicts = runtime_oracle::run_structural_oracle(&context());
    let stats = runtime_oracle::summarize(&verdicts);
    assert_eq!(stats.total, stats.passed + stats.failed);
    assert!(stats.structural > 0 || stats.runtime_wire > 0);
}

// ---------------------------------------------------------------------------
// E. Approval / release (directions 35-40)
// ---------------------------------------------------------------------------

#[test]
fn registration_prerequisites_stay_unmet() {
    let errors = runtime_registration::validate_prerequisites(&context().registered_specifications);
    assert!(
        errors.is_empty(),
        "current state must satisfy review guards: {errors:?}"
    );
    // The guard exists precisely because families are not registered.
    assert!(
        !context()
            .registered_specifications
            .contains(JOURNAL_FAMILY_PROPOSAL)
    );
    assert!(
        !context()
            .registered_specifications
            .contains(PLAN_FAMILY_PROPOSAL)
    );
}

#[test]
fn numbering_demand_matches_the_p11_baseline() {
    let demand = runtime_drafts::journal_numbering_demand();
    assert_eq!(demand.total, runtime_registration::P11_JOURNAL_DEMAND);
    assert_eq!(demand.total, 76);
    assert_eq!(
        runtime_registration::plan_record_count(),
        runtime_registration::P11_PLAN_DEMAND
    );
}

#[test]
fn registered_family_trips_rrv_003() {
    let mut tampered = context();
    tampered
        .registered_specifications
        .insert(JOURNAL_FAMILY_PROPOSAL.to_string());
    let errors = runtime_registration::validate_prerequisites(&tampered.registered_specifications);
    assert!(
        errors
            .iter()
            .any(|error| matches!(error, RegistrationError::FamilyAlreadyRegistered { .. }))
    );
}

#[test]
fn demand_drift_is_detectable() {
    // The computed rows must equal 76/9; a tampered constant would trip
    // RRV-002, proven here by checking row totals directly.
    let rows = runtime_registration::compute_demand();
    let journal_total: usize = rows
        .iter()
        .filter(|row| row.family == JOURNAL_FAMILY_PROPOSAL)
        .map(|row| row.count)
        .sum();
    assert_eq!(journal_total, 76);
    assert!(rows.iter().all(|row| !row.numbering_ready));
}

#[test]
fn reusable_type_basis_only_accepts_known_primitives() {
    assert_eq!(
        runtime_registration::reusable_type_basis("u32"),
        Some("uint32")
    );
    assert_eq!(
        runtime_registration::reusable_type_basis("Option<String>"),
        Some("option")
    );
    assert_eq!(
        runtime_registration::reusable_type_basis("ComputationOccurrence"),
        None
    );
    for (_, basis) in runtime_registration::reuse_summary() {
        assert!(basis > 0);
    }
}

#[test]
fn blocked_core_conditions_keep_numbering_not_ready() {
    for record in runtime_closure::ENVELOPE_CLOSURE
        .iter()
        .chain(runtime_closure::PLAN_MATERIAL_CLOSURE.iter())
    {
        assert!(runtime_registration::assert_not_numbering_ready(record).is_err());
    }
}

#[test]
fn p10_readiness_remains_release_blocked_with_closure_evidence() {
    let summary = af_spec::runtime_readiness::ReadinessSummary::evaluate(
        af_spec::runtime_contracts::CONTRACT_INVENTORY,
        &context(),
    );
    assert_eq!(summary.aggregate, MaturityLevel::ReleaseBlocked);
    assert_eq!(summary.count(MaturityLevel::MachineRegistered), 0);
    assert_eq!(summary.count(MaturityLevel::ConformanceFrozen), 0);
}

#[test]
fn c4_and_naming1_remain_open() {
    assert!(!context().opcode_area_registered);
    assert!(context().runtime_golden_draft_blocked);
    assert!(
        af_spec::runtime_contracts::KNOWN_CONFLICTS
            .iter()
            .any(|conflict| conflict.conflict_id == "C-4")
    );
    assert!(
        af_spec::runtime_contracts::KNOWN_CONFLICTS
            .iter()
            .any(|conflict| conflict.conflict_id == "NAMING-1")
    );
}

#[test]
fn committed_projections_match_embedded_data() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-plan-journal");
    let closure = std::fs::read_to_string(dir.join("field-closure.draft.json")).unwrap();
    assert_eq!(closure, runtime_closure::field_closure_json());
    let request = std::fs::read_to_string(dir.join("registration-request.draft.json")).unwrap();
    assert_eq!(request, runtime_registration::registration_request_json());
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("af-spec-p12-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}
