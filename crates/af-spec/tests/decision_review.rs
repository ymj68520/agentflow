//! P14 decision adjudication preflight tests.
//!
//! Positive cases assert the embedded inventories validate clean; negative
//! cases assert concrete ADV codes through the small predicate/guard
//! functions and tampered copies of the independent Python oracle corpus.
//! Expected bytes/invariants come from `tools/decision-review-oracle.py`,
//! never from the Rust implementation under test.

use af_spec::runtime_adjudication::{
    self, AdjudicationCandidate, ApprovalPacket, CompatibilityAssessment, DecisionDependencyEdge,
    DedupeVerdict, Executability, IdentitySlot, PacketStatus, ReviewState, ShapeProfile,
    SplittabilityVerdict, UpcasterNeed,
};
use af_spec::runtime_decisions::DecisionStatus;
use af_spec::runtime_drafts::{CANDIDATE_FORBIDDEN_FIELDS, EVENT_PAYLOAD_DRAFTS};
use af_spec::runtime_preflight::{
    EXPERIMENTAL_DRAFT_VERSION, ExperimentalDraftShape, ExperimentalField, encode_experimental,
};
use af_spec::runtime_readiness::MaturityLevel;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn context() -> af_spec::runtime_validation::ValidationContext {
    af_spec::runtime_validation::ValidationContext::repo(&repo_root()).expect("repo context")
}

static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("af-spec-p14-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-decision-review/decision-counterexamples.draft.json",
    )
}

fn load_corpus() -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(corpus_path(&repo_root())).unwrap()).unwrap()
}

fn write_corpus(dir: &Path, corpus: &serde_json::Value) {
    let target = corpus_path(dir);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(target, serde_json::to_string_pretty(corpus).unwrap()).unwrap();
}

// ---------------------------------------------------------------------------
// A. Decision review (task §14 A)
// ---------------------------------------------------------------------------

#[test]
fn status_audit_covers_all_twelve_decisions_with_nd08_discrepancy() {
    use af_spec::runtime_adjudication::STATUS_AUDIT;
    assert_eq!(STATUS_AUDIT.len(), 12);
    let nd08 = STATUS_AUDIT
        .iter()
        .find(|row| row.decision_id == "ND-08")
        .unwrap();
    assert!(nd08.discrepancy);
    assert_eq!(nd08.draft_json_status, "BLOCKED_MISSING_SOURCE");
    assert_eq!(nd08.p13_report_status, "READY_FOR_NORMATIVE_REVIEW");
    assert_eq!(nd08.reconciled, ReviewState::BlockedMissingSource);
    assert!(!nd08.resolution_note.trim().is_empty());
    let other_discrepancies = STATUS_AUDIT.iter().filter(|row| row.discrepancy).count();
    assert_eq!(
        other_discrepancies, 1,
        "only ND-08 disagrees across P13 surfaces"
    );
}

#[test]
fn reconciled_audit_states_match_the_dossier_projection() {
    use af_spec::runtime_adjudication::{STATUS_AUDIT, map_p13_status};
    use af_spec::runtime_decisions::NORMATIVE_DECISIONS;
    for row in STATUS_AUDIT {
        let dossier = NORMATIVE_DECISIONS
            .iter()
            .find(|decision| decision.decision_id == row.decision_id)
            .unwrap();
        assert_eq!(map_p13_status(dossier.status), row.reconciled);
        assert_eq!(dossier.status.as_str(), row.draft_json_status);
    }
}

#[test]
fn review_state_transitions_are_legal_or_explicitly_blocked() {
    use af_spec::runtime_adjudication::ReviewState::*;
    assert!(ReviewState::legal_transition(Open, Reviewable));
    assert!(ReviewState::legal_transition(
        Reviewable,
        RecommendedForApproval
    ));
    assert!(ReviewState::legal_transition(
        RecommendedForApproval,
        ApprovalRequired
    ));
    assert!(ReviewState::legal_transition(ApprovalRequired, Ratified));
    assert!(ReviewState::legal_transition(
        BlockedMissingSource,
        Reviewable
    ));
    // Illegal jumps.
    assert!(!ReviewState::legal_transition(Open, Ratified));
    assert!(!ReviewState::legal_transition(Ratified, Reviewable));
    assert!(!ReviewState::legal_transition(Open, RecommendedForApproval));
}

#[test]
fn p13_status_mapping_covers_every_dossier_status() {
    use af_spec::runtime_adjudication::map_p13_status;
    assert_eq!(map_p13_status(DecisionStatus::Open), ReviewState::Open);
    assert_eq!(
        map_p13_status(DecisionStatus::ReadyForNormativeReview),
        ReviewState::Reviewable
    );
    assert_eq!(
        map_p13_status(DecisionStatus::BlockedMissingSource),
        ReviewState::BlockedMissingSource
    );
    assert_eq!(
        map_p13_status(DecisionStatus::ApprovalRequired),
        ReviewState::ApprovalRequired
    );
}

#[test]
fn candidate_inventory_is_complete_unique_and_grounded() {
    use af_spec::runtime_adjudication::{ADJUDICATION_CANDIDATES, source_or_design_option};
    assert_eq!(ADJUDICATION_CANDIDATES.len(), 22);
    let mut ids = std::collections::BTreeSet::new();
    for candidate in ADJUDICATION_CANDIDATES {
        assert!(ids.insert(candidate.candidate_id));
        assert!(source_or_design_option(candidate));
        assert_ne!(
            candidate.authority,
            af_spec::runtime_adjudication::DecisionAuthority::Ratified
        );
        assert!(!candidate.security_consequences.trim().is_empty());
    }
}

#[test]
fn every_multi_candidate_decision_has_an_executed_semantic_comparison() {
    use af_spec::runtime_adjudication::comparisons;
    let comparisons = comparisons();
    assert_eq!(comparisons.len(), 11);
    for comparison in &comparisons {
        assert!(
            !comparison.differences.is_empty(),
            "{} has no axis difference",
            comparison.decision_id
        );
        // Semantic comparison: every difference carries a structured axis.
        for difference in &comparison.differences {
            assert!(
                !difference.candidate_a.starts_with('{')
                    || difference.axis.as_str().contains("MATERIAL")
            );
        }
    }
}

#[test]
fn plan_candidates_differ_on_semantic_axes() {
    use af_spec::runtime_adjudication::{
        ADJUDICATION_CANDIDATES, ComparisonAxis, compare_candidates,
    };
    let a = ADJUDICATION_CANDIDATES
        .iter()
        .find(|candidate| candidate.candidate_id == "ND-01/C-A")
        .unwrap();
    let b = ADJUDICATION_CANDIDATES
        .iter()
        .find(|candidate| candidate.candidate_id == "ND-01/C-B")
        .unwrap();
    let comparison = compare_candidates(a, b);
    let axes: Vec<_> = comparison
        .differences
        .iter()
        .map(|difference| difference.axis)
        .collect();
    assert!(axes.contains(&ComparisonAxis::RecordShape));
    assert!(axes.contains(&ComparisonAxis::VersionEncoding));
    assert!(axes.contains(&ComparisonAxis::UnknownFieldPolicy));
    assert!(!comparison.blocking_questions.is_empty());
}

#[test]
fn review_states_match_the_dossier_without_promotion() {
    use af_spec::runtime_adjudication::{ADJUDICATION_CANDIDATES, decision_review_state};
    let context = context();
    assert_eq!(
        decision_review_state("ND-11", &context),
        ReviewState::Reviewable
    );
    assert_eq!(
        decision_review_state("ND-07", &context),
        ReviewState::BlockedMissingSource
    );
    assert_eq!(
        decision_review_state("ND-08", &context),
        ReviewState::BlockedMissingSource
    );
    assert_eq!(decision_review_state("ND-10", &context), ReviewState::Open);
    assert_eq!(
        decision_review_state("ND-01", &context),
        ReviewState::ApprovalRequired
    );
    // No decision can ever be reported ratified.
    for candidate in ADJUDICATION_CANDIDATES {
        assert_ne!(candidate.authority.as_str(), "RATIFIED");
    }
}

#[test]
fn full_adjudication_validates_clean() {
    let errors = runtime_adjudication::validate_adjudication(&context());
    assert!(errors.is_empty(), "{errors:?}");
}

// ---------------------------------------------------------------------------
// B. Plan / Journal mechanics and counterexamples (task §14 B)
// ---------------------------------------------------------------------------

#[test]
fn duplicate_edge_policies_are_observably_distinct() {
    let outcomes = runtime_adjudication::duplicate_edge_policy_outcomes();
    assert_eq!(outcomes.normalized_count, 2);
    assert_eq!(outcomes.preserved_count, 3);
    assert!(outcomes.observably_distinct);
    assert_ne!(outcomes.normalized_bytes, outcomes.preserved_bytes);
    assert_eq!(outcomes.reject_outcome, "REJECTED_DUPLICATE_EDGE");
}

#[test]
fn lockgraph_preserve_vs_plan_closure_normalize_is_a_real_semantic_question() {
    // The three policies yield different observable outcomes, so P3 must
    // not be changed to suit a candidate before a normative ruling.
    let outcomes = runtime_adjudication::duplicate_edge_policy_outcomes();
    // Reject produces no digest, normalize one digest, preserve a third.
    assert!(outcomes.observably_distinct);
    assert!(outcomes.normalized_bytes.windows(1).any(|w| w == b"\x00"));
}

#[test]
fn candidate_material_cannot_carry_assigned_fields() {
    // Positive: the allowed set validates.
    assert!(
        runtime_adjudication::verify_candidate_material_boundary(&[
            "event_key",
            "payload",
            "run_id",
        ])
        .is_ok()
    );
    // Negative: each forbidden field triggers ADV-008.
    for field in CANDIDATE_FORBIDDEN_FIELDS {
        let error = runtime_adjudication::verify_candidate_material_boundary(&[field]).unwrap_err();
        assert_eq!(error.code(), "ADV-008");
    }
    // Outside the allowed set is also rejected.
    let error =
        runtime_adjudication::verify_candidate_material_boundary(&["surprise_field"]).unwrap_err();
    assert_eq!(error.code(), "ADV-008");
}

#[test]
fn frozen_event_family_remains_twenty_two() {
    assert_eq!(EVENT_PAYLOAD_DRAFTS.len(), 22);
}

#[test]
fn dedupe_verdict_duplicate_conflict_independent() {
    assert_eq!(
        runtime_adjudication::dedupe_verdict(true, true),
        DedupeVerdict::Duplicate
    );
    assert_eq!(
        runtime_adjudication::dedupe_verdict(true, false),
        DedupeVerdict::Conflict
    );
    assert_eq!(
        runtime_adjudication::dedupe_verdict(false, true),
        DedupeVerdict::IndependentlyEvaluated
    );
    assert_eq!(
        runtime_adjudication::dedupe_verdict(false, false),
        DedupeVerdict::IndependentlyEvaluated
    );
}

#[test]
fn identity_slot_confusion_is_detected() {
    assert!(
        runtime_adjudication::identity_slot_guard(IdentitySlot::EventKey, IdentitySlot::EventKey)
            .is_ok()
    );
    let error =
        runtime_adjudication::identity_slot_guard(IdentitySlot::EventId, IdentitySlot::EventKey)
            .unwrap_err();
    assert_eq!(error.code(), "ADV-008");
    let error =
        runtime_adjudication::identity_slot_guard(IdentitySlot::JournalSeq, IdentitySlot::EventId)
            .unwrap_err();
    assert_eq!(error.code(), "ADV-008");
}

#[test]
fn naive_concat_prefix_admits_collision() {
    let (naive_collides, tagged_distinct) = runtime_adjudication::concat_collision_demo();
    assert!(naive_collides);
    assert!(tagged_distinct);
}

#[test]
fn tagged_material_is_collision_free_for_the_collision_pair() {
    use runtime_adjudication::tagged_material;
    assert_ne!(tagged_material(b"ab", b"c"), tagged_material(b"a", b"bc"));
    // Deterministic.
    assert_eq!(tagged_material(b"ab", b"c"), tagged_material(b"ab", b"c"));
}

#[test]
fn prefix_separation_probe_produces_distinct_hashes() {
    let probe = runtime_adjudication::prefix_separation_probe();
    assert_eq!(probe.domain, "journal-event-payload");
    assert!(probe.distinct);
    assert_ne!(probe.hex_prefix_a, probe.hex_prefix_b);
}

#[test]
fn unknown_payload_version_and_unsupported_variant_fail_closed() {
    let bad_version = ExperimentalDraftShape {
        shape_id: "DR-VER-TEST".to_string(),
        version: "experimental-draft/9".to_string(),
        fields: vec![ExperimentalField {
            name: "v".to_string(),
            shape_token: "uint32".to_string(),
            value: serde_json::json!("1"),
        }],
    };
    assert_eq!(
        encode_experimental(&bad_version).unwrap_err().code(),
        "EPV-005"
    );
    let bad_variant = ExperimentalDraftShape {
        shape_id: "DR-VAR-TEST".to_string(),
        version: EXPERIMENTAL_DRAFT_VERSION.to_string(),
        fields: vec![ExperimentalField {
            name: "event".to_string(),
            shape_token: "TaskAttemptStarted".to_string(),
            value: serde_json::json!("x"),
        }],
    };
    assert_eq!(
        encode_experimental(&bad_variant).unwrap_err().code(),
        "EPV-003"
    );
}

#[test]
fn nonsemantic_metadata_is_absent_from_identity_material() {
    use af_spec::runtime_adjudication::ADJUDICATION_CANDIDATES;
    use af_spec::runtime_drafts::PLAN_NON_SEMANTIC_OBJECTS;
    let plan_b = ADJUDICATION_CANDIDATES
        .iter()
        .find(|candidate| candidate.candidate_id == "ND-01/C-B")
        .unwrap();
    for token in plan_b.profile.identity_material {
        for excluded in PLAN_NON_SEMANTIC_OBJECTS {
            assert_ne!(
                token, excluded,
                "non-semantic object {excluded} leaked into identity material"
            );
        }
    }
}

#[test]
fn blocked_schemas_list_missing_inputs_instead_of_synthetic_numbers() {
    use af_spec::runtime_adjudication::ADJUDICATION_CANDIDATES;
    let blocked: Vec<&AdjudicationCandidate> = ADJUDICATION_CANDIDATES
        .iter()
        .filter(|candidate| {
            matches!(
                candidate.executability,
                Executability::NotExecutableMissingSchema { .. }
            )
        })
        .collect();
    assert!(!blocked.is_empty());
    for candidate in blocked {
        let Executability::NotExecutableMissingSchema { missing } = candidate.executability else {
            unreachable!()
        };
        assert!(
            !missing.is_empty(),
            "{} must list concrete missing inputs",
            candidate.candidate_id
        );
        for item in missing {
            assert!(
                item.contains("field_no")
                    || item.contains("case_no")
                    || item.contains("schema")
                    || item.contains("vocabulary")
                    || item.contains("version")
                    || item.contains("domain")
                    || item.contains("upcaster")
                    || item.contains("encoding")
                    || item.contains("number")
                    || item.contains("rule"),
                "unexpected missing-input token {item}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// C. Compatibility (task §14 C)
// ---------------------------------------------------------------------------

#[test]
fn every_candidate_has_a_compatibility_proof_without_overstatement() {
    use af_spec::runtime_adjudication::{
        ADJUDICATION_CANDIDATES, COMPATIBILITY_ASSESSMENTS, CONSUMER_FACTS,
        overstates_production_change,
    };
    assert_eq!(
        COMPATIBILITY_ASSESSMENTS.len(),
        ADJUDICATION_CANDIDATES.len()
    );
    for candidate in ADJUDICATION_CANDIDATES {
        let assessment = COMPATIBILITY_ASSESSMENTS
            .iter()
            .find(|assessment| assessment.candidate_id == candidate.candidate_id)
            .unwrap();
        assert!(!overstates_production_change(assessment));
    }
    assert!(!CONSUMER_FACTS.is_empty());
}

#[test]
fn no_present_tense_production_upcaster_is_claimed() {
    use af_spec::runtime_adjudication::COMPATIBILITY_ASSESSMENTS;
    for assessment in COMPATIBILITY_ASSESSMENTS {
        assert!(matches!(
            assessment.upcaster_need,
            UpcasterNeed::NotRequired | UpcasterNeed::FutureCompatibilityEdge
        ));
        assert!(!assessment.golden_corpus_change);
        assert!(!assessment.published_abi_change);
    }
}

#[test]
fn overstatement_predicate_detects_forbidden_claims() {
    let mut assessment = CompatibilityAssessment {
        candidate_id: "SYNTHETIC",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: false,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::NotRequired,
        note: "synthetic",
    };
    assert!(!runtime_adjudication::overstates_production_change(
        &assessment
    ));
    assessment.formal_wire_encoding_change = true;
    assert!(runtime_adjudication::overstates_production_change(
        &assessment
    ));
}

// ---------------------------------------------------------------------------
// D. Approval / release (task §14 D)
// ---------------------------------------------------------------------------

#[test]
fn six_packets_partition_the_twelve_decisions() {
    use af_spec::runtime_adjudication::APPROVAL_PACKETS;
    assert_eq!(APPROVAL_PACKETS.len(), 6);
    let mut membership = std::collections::BTreeMap::new();
    for packet in APPROVAL_PACKETS {
        assert!(runtime_adjudication::packet_is_complete(packet));
        for decision in packet.decision_ids {
            *membership.entry(decision).or_insert(0) += 1;
        }
    }
    assert_eq!(membership.len(), 12);
    assert!(membership.values().all(|count| *count == 1));
}

#[test]
fn reviewable_packets_contain_no_unresolved_decision() {
    use af_spec::runtime_adjudication::{APPROVAL_PACKETS, decision_review_state};
    let context = context();
    for packet in APPROVAL_PACKETS {
        if packet.packet_status == PacketStatus::Reviewable {
            for decision in packet.decision_ids {
                assert!(matches!(
                    decision_review_state(decision, &context),
                    ReviewState::Reviewable | ReviewState::ApprovalRequired
                ));
            }
        }
    }
}

#[test]
fn incomplete_packet_predicate_flags_missing_fields() {
    let synthetic = ApprovalPacket {
        packet_id: "AP-X",
        title: "synthetic",
        decision_ids: &[],
        recommended_candidates: &[],
        alternatives: &[],
        source_evidence: &[],
        test_evidence: &[],
        compatibility_effects: "",
        unresolved_blockers: &[],
        required_approval_type: "AFIDL_NUMBERING",
        consequences_of_approval: "",
        consequences_of_rejection: "",
        subsequent_implementation_tasks: &[],
        packet_status: PacketStatus::Reviewable,
    };
    assert!(!runtime_adjudication::packet_is_complete(&synthetic));
}

#[test]
fn formal_encoding_is_blocked_while_dependencies_are_unresolved() {
    let context = context();
    // ND-09 hard-waits ND-04 (blocked missing source).
    let error = runtime_adjudication::formal_encoding_readiness("ND-09", &context).unwrap_err();
    assert_eq!(error.code(), "ADV-007");
    // ND-10 waits on ND-06 which is still approval-required.
    let error = runtime_adjudication::formal_encoding_readiness("ND-10", &context).unwrap_err();
    assert_eq!(error.code(), "ADV-007");
    // ND-01 has only external gate dependencies and passes the internal gates.
    runtime_adjudication::formal_encoding_readiness("ND-01", &context)
        .expect("plan batch is internally ready, pending external authorization");
}

#[test]
fn dependency_graph_is_acyclic_and_synthetic_cycles_are_detected() {
    assert!(runtime_adjudication::dependency_cycle().is_none());
    let synthetic = [
        DecisionDependencyEdge {
            from: "ND-X",
            to: "ND-Y",
            reason: "synthetic",
            blocking: true,
        },
        DecisionDependencyEdge {
            from: "ND-Y",
            to: "ND-X",
            reason: "synthetic back edge",
            blocking: true,
        },
    ];
    assert!(runtime_adjudication::detect_cycle(&synthetic).is_some());
}

#[test]
fn splittability_answers_the_six_batching_questions() {
    use af_spec::runtime_adjudication::BATCH_SPLITTABILITY;
    assert_eq!(BATCH_SPLITTABILITY.len(), 6);
    let find = |items: &[&str]| -> SplittabilityVerdict {
        BATCH_SPLITTABILITY
            .iter()
            .find(|row| row.items == items)
            .map(|row| row.verdict)
            .expect("splittability row exists")
    };
    assert_eq!(
        find(&["ND-01", "ND-02"]),
        SplittabilityVerdict::JointBatchRecommended
    );
    assert_eq!(find(&["ND-09", "ND-04"]), SplittabilityVerdict::MustWait);
    assert_eq!(find(&["ND-10", "ND-06"]), SplittabilityVerdict::MustWait);
    assert_eq!(find(&["ND-08", "ND-07"]), SplittabilityVerdict::MustWait);
    let naming = BATCH_SPLITTABILITY
        .iter()
        .find(|row| row.items == ["ND-12"])
        .unwrap();
    assert_eq!(naming.verdict, SplittabilityVerdict::ExternalGateFirst);
}

#[test]
fn release_gate_stays_closed() {
    let context = context();
    runtime_adjudication::verify_release_gate(&repo_root(), &context)
        .expect("release gate must remain closed and verifiable");
    let summary = af_spec::runtime_readiness::ReadinessSummary::evaluate(
        af_spec::runtime_contracts::CONTRACT_INVENTORY,
        &context,
    );
    assert_eq!(summary.aggregate, MaturityLevel::ReleaseBlocked);
    assert_eq!(summary.count(MaturityLevel::MachineRegistered), 0);
    let closure = af_spec::runtime_closure::closure_counts();
    assert_eq!(
        closure
            .get(&af_spec::runtime_closure::FieldClosureState::FieldClosed)
            .copied()
            .unwrap_or(0),
        0
    );
}

#[test]
fn naming_aliases_never_enter_the_wire() {
    use af_spec::runtime_drafts::NAMING_ALIASES;
    assert_eq!(NAMING_ALIASES.len(), 7);
    assert!(
        NAMING_ALIASES
            .iter()
            .all(|alias| !alias.wire_alias_authorized)
    );
}

#[test]
fn domain_table_stays_at_fourteen_and_rejects_invented_domains() {
    assert_eq!(af_core::DigestDomain::ALL.len(), 14);
    assert!(af_core::DigestDomain::from_registry_name("dedupe-material").is_err());
    assert!(af_core::DigestDomain::from_registry_name("journal-event-payload").is_ok());
}

#[test]
fn nd10_domain_analysis_records_six_questions_without_selection() {
    use af_spec::runtime_adjudication::{
        DEDUPE_DOMAIN_ANALYSIS, DedupeConclusion, decision_review_state,
    };
    assert_eq!(DEDUPE_DOMAIN_ANALYSIS.len(), 6);
    assert!(
        DEDUPE_DOMAIN_ANALYSIS
            .iter()
            .any(|row| row.conclusion == DedupeConclusion::RiskIdentified)
    );
    assert!(
        DEDUPE_DOMAIN_ANALYSIS
            .iter()
            .any(|row| row.conclusion == DedupeConclusion::RequiresNormativeRuling)
    );
    // ND-10 remains OPEN: no candidate is auto-selected.
    assert_eq!(
        decision_review_state("ND-10", &context()),
        ReviewState::Open
    );
}

#[test]
fn time_semantics_cannot_be_promoted_from_implementation_guess() {
    let context = context();
    for decision in ["ND-07", "ND-08"] {
        // Any promotion away from blocked-missing-source is an ADV-009
        // condition, enforced centrally by validate_adjudication.
        assert_eq!(
            runtime_adjudication::decision_review_state(decision, &context),
            ReviewState::BlockedMissingSource
        );
    }
    let errors = runtime_adjudication::validate_adjudication(&context);
    assert!(
        !errors.iter().any(|error| error.code() == "ADV-009"),
        "the embedded inventory must not trigger the time-semantics guard: {errors:?}"
    );
}

// ---------------------------------------------------------------------------
// E. Independent oracle and tamper resistance
// ---------------------------------------------------------------------------

#[test]
fn python_expected_matches_rust_actual_for_every_review_case() {
    let verdicts = runtime_adjudication::run_decision_review_oracle(&repo_root())
        .expect("decision review corpus loads");
    assert_eq!(verdicts.len(), 14, "12 cases + 2 hash prefix probes");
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
fn mutation_pair_produces_distinct_expected_bytes() {
    let corpus = load_corpus();
    let cases = corpus["cases"].as_array().unwrap();
    let base = cases
        .iter()
        .find(|case| case["case_id"] == "DR-MUT-01")
        .unwrap();
    let mutant = cases
        .iter()
        .find(|case| case["case_id"] == "DR-MUT-02")
        .unwrap();
    assert_ne!(
        base["expected_ace1_utf8"], mutant["expected_ace1_utf8"],
        "semantic field mutation must change canonical bytes"
    );
}

#[test]
fn tampered_expected_bytes_are_detected() {
    let dir = unique_temp_dir("tamper");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "DR-MUT-01" {
            case["expected_ace1_utf8"] = serde_json::json!("{\"tampered\":true}");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_adjudication::run_decision_review_oracle(&dir)
        .expect("corpus parses but comparison runs");
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn removed_status_marker_is_rejected_with_adv_014() {
    let dir = unique_temp_dir("marker");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["NOT_GOLDEN_FROZEN"]);
    write_corpus(&dir, &corpus);
    let error = runtime_adjudication::run_decision_review_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ADV-014");
}

#[test]
fn golden_impersonation_marker_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_adjudication::run_decision_review_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ADV-014");
}

#[test]
fn self_generated_provenance_is_structurally_blocked() {
    let dir = unique_temp_dir("selfgen");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] = serde_json::json!("af-spec-rust-adjudication (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_adjudication::run_decision_review_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ADV-014");
}

#[test]
fn non_blocked_freeze_eligibility_is_rejected() {
    let dir = unique_temp_dir("freeze");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        case["provenance"]["freeze_eligibility"] = serde_json::json!("FROZEN");
    }
    write_corpus(&dir, &corpus);
    let error = runtime_adjudication::run_decision_review_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ADV-014");
}

#[test]
fn tampered_dedupe_expectation_is_detected() {
    let dir = unique_temp_dir("dedupe");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "DR-DEDUP-02" {
            case["expected_verdict"] = serde_json::json!("DUPLICATE");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_adjudication::run_decision_review_oracle(&dir).unwrap();
    assert!(
        verdicts
            .iter()
            .any(|verdict| verdict.case_id == "DR-DEDUP-02" && !verdict.passed)
    );
}

#[test]
fn tampered_hash_probe_is_detected() {
    let dir = unique_temp_dir("hash");
    let mut corpus = load_corpus();
    corpus["hashv1_prefix_probe"]["expected"]["a"] = serde_json::json!("00".repeat(32));
    write_corpus(&dir, &corpus);
    let verdicts = runtime_adjudication::run_decision_review_oracle(&dir).unwrap();
    assert!(
        verdicts
            .iter()
            .any(|verdict| verdict.case_id == "DR-HASH-A" && !verdict.passed)
    );
}

#[test]
fn committed_projections_match_embedded_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-decision-review");
    let context = context();
    assert_eq!(
        std::fs::read_to_string(dir.join("candidate-comparison.draft.json")).unwrap(),
        runtime_adjudication::comparison_json(&context)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("approval-packets.draft.json")).unwrap(),
        runtime_adjudication::packets_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("approval-dependency.draft.json")).unwrap(),
        runtime_adjudication::dependency_json()
    );
}

#[test]
fn counterexample_inventory_covers_the_ten_required_comparisons() {
    use af_spec::runtime_adjudication::COUNTEREXAMPLES;
    assert_eq!(COUNTEREXAMPLES.len(), 10);
    let mut numbers: Vec<u8> = COUNTEREXAMPLES
        .iter()
        .map(|counterexample| counterexample.required_comparison)
        .collect();
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=10).collect::<Vec<u8>>());
}

#[test]
fn shape_profiles_are_structured_not_text() {
    // A profile constructed with different enum values must compare unequal
    // even when no prose description is involved.
    let profile_a = ShapeProfile {
        record_shape: runtime_adjudication::RecordShape::EditionTagByteLayout,
        variant_shape: runtime_adjudication::VariantShape::FixedRecordOnly,
        field_type_policy: runtime_adjudication::FieldTypePolicy::AdHocReferenceTypes,
        requiredness: runtime_adjudication::RequirednessPolicy::ImplicitReferenceEnum,
        ordering: runtime_adjudication::OrderingPolicy::FixedByteLayout,
        version_encoding: runtime_adjudication::VersionEncoding::EditionTag,
        identity_material: &["a"],
        digest_material: &["a"],
        replay: runtime_adjudication::ReplayPolicy::InternalOnly,
        upcaster: runtime_adjudication::UpcasterPolicy::NoneInternalOnly,
        unknown_field: runtime_adjudication::UnknownFieldPolicy::Unspecified,
    };
    let mut profile_b = profile_a;
    profile_b.version_encoding = runtime_adjudication::VersionEncoding::U32FailClosed;
    assert_ne!(profile_a, profile_b);
}

#[test]
fn batch_splittability_is_machine_readable_and_complete() {
    for row in runtime_adjudication::BATCH_SPLITTABILITY {
        assert!(!row.basis.trim().is_empty());
        assert!(!row.items.is_empty());
        assert!(matches!(
            row.verdict,
            SplittabilityVerdict::IndependentlyApprovable
                | SplittabilityVerdict::JointBatchRecommended
                | SplittabilityVerdict::MustWait
                | SplittabilityVerdict::ExternalGateFirst
        ));
    }
}
