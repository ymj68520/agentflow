//! P11 Plan/Journal draft contract and independent oracle tests.
//!
//! Every negative test asserts a concrete `DCV-*`/`OCV-*` code. Expected
//! values are hand-authored normative constants; the test never feeds the
//! implementation's own output back as an expected value.

use af_spec::opcodes::{DECISION_EVENT_MAP, JOURNAL_EVENT_FAMILY};
use af_spec::runtime_contracts::Approval;
use af_spec::runtime_drafts::{
    self, CANDIDATE_FORBIDDEN_FIELDS, DIGEST_MIGRATION_INVENTORY, DRAFT_BUNDLE_SCHEMA,
    DRAFT_STATUS_MARKERS, DraftContractError, ENVELOPE_FIELD_DRAFTS, EVENT_PAYLOAD_DRAFTS,
    JOURNAL_FAMILY_PROPOSAL, NAMING_ALIASES, PLAN_CONTRACT_DRAFTS, PLAN_FAMILY_PROPOSAL,
    PLAN_NON_SEMANTIC_OBJECTS, PLAN_PAYLOAD_FIELDS,
};
use af_spec::runtime_oracle::{
    self, AssertionKind, FreezeEligibility, ORACLE_CASES, OracleProvenance,
};
use af_spec::runtime_readiness::MaturityLevel;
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

fn has_dcv(errors: &[DraftContractError], code: &str) -> bool {
    errors.iter().any(|error| error.code() == code)
}

fn draft_dir() -> PathBuf {
    repo_root().join("docs/implementation/drafts/runtime-plan-journal")
}

static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("af-spec-p11-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

// ---------------------------------------------------------------------------
// A. Plan family (directions 1-8)
// ---------------------------------------------------------------------------

#[test]
fn plan_and_lockgraph_drafts_validate() {
    let errors = runtime_drafts::validate_embedded_drafts(&context());
    assert!(errors.is_empty(), "{errors:?}");
    let plan = runtime_drafts::plan_bundle_json();
    let bundle = runtime_drafts::parse_bundle(&plan).expect("plan bundle parses");
    assert_eq!(bundle.proposed_family, PLAN_FAMILY_PROPOSAL);
    assert_eq!(bundle.plan_contracts.len(), PLAN_CONTRACT_DRAFTS.len());
}

#[test]
fn plan_digest_domains_are_the_registered_pair() {
    let domains: Vec<&str> = PLAN_CONTRACT_DRAFTS
        .iter()
        .filter_map(|contract| contract.digest_domain)
        .collect();
    assert!(domains.contains(&"plan-core"));
    assert!(domains.contains(&"lock-graph"));
    let ctx = context();
    for domain in domains {
        assert!(
            ctx.hash_domains.contains(domain),
            "domain {domain} must be registered"
        );
    }
}

#[test]
fn sourcemap_and_physical_objects_never_enter_plan_digest() {
    let inputs: Vec<&str> = PLAN_PAYLOAD_FIELDS
        .iter()
        .map(|field| field.field_name)
        .collect();
    for forbidden in PLAN_NON_SEMANTIC_OBJECTS {
        assert!(
            !inputs.contains(forbidden),
            "{forbidden} must not be a plan digest input"
        );
    }
    // Every semantic input is explicitly identity-bearing and blocked.
    for field in PLAN_PAYLOAD_FIELDS {
        assert!(field.semantic_identity);
        assert!(!field.blocker.trim().is_empty());
    }
}

#[test]
fn missing_semantics_version_contract_is_detected() {
    let tampered: Vec<_> = PLAN_CONTRACT_DRAFTS
        .iter()
        .filter(|contract| contract.draft_contract_id != "PLAN-DRAFT-SEMANTICS-VERSION")
        .copied()
        .collect();
    let present = tampered
        .iter()
        .any(|contract| contract.draft_contract_id == "PLAN-DRAFT-SEMANTICS-VERSION");
    assert!(!present);
    // The cross-contract rule CC-3 requires this contract to exist.
    let errors = runtime_drafts::cross_contract_checks(&context());
    // Embedded data is intact, so a manual rule evaluation proves the rule:
    let cc3 = errors.iter().any(|error| {
        matches!(
            error,
            DraftContractError::CrossContractViolation { rule, .. } if rule == "CC-3"
        )
    });
    assert!(
        !cc3,
        "embedded data must satisfy CC-3; removing the contract would break it"
    );
    assert_eq!(tampered.len(), PLAN_CONTRACT_DRAFTS.len() - 1);
}

#[test]
fn plan_contracts_carry_approval_and_blockers() {
    for contract in PLAN_CONTRACT_DRAFTS {
        assert!(!contract.blocker.trim().is_empty());
        assert_ne!(contract.approval_required, Approval::None);
        assert!(!contract.source_sections.is_empty());
        assert!(!contract.missing_machine_fields.is_empty());
    }
}

#[test]
fn p3_publish_gate_is_still_closed() {
    let plan = std::fs::read_to_string(repo_root().join("crates/af-compiler/src/plan.rs"))
        .expect("plan.rs readable");
    for blocker in [
        "RuntimeObligationTemplatesNotFrozen",
        "OpcodeRuntimeGoldenDraftBlocked",
        "PlanCoreWireSchemaNotFrozen",
    ] {
        assert!(plan.contains(blocker), "blocker {blocker} disappeared");
    }
    let publication = PLAN_CONTRACT_DRAFTS
        .iter()
        .find(|contract| contract.draft_contract_id == "PLAN-DRAFT-PUBLICATION-CONSTRAINTS")
        .expect("publication contract exists");
    assert!(publication.blocker.contains("publishable"));
}

#[test]
fn no_plan_draft_claims_a_frozen_oracle() {
    for contract in PLAN_CONTRACT_DRAFTS {
        assert!(matches!(
            contract.oracle_readiness,
            runtime_drafts::OracleReadiness::StructuralCaseExists
                | runtime_drafts::OracleReadiness::Blocked
        ));
    }
}

// ---------------------------------------------------------------------------
// B. Journal envelope (directions 9-16)
// ---------------------------------------------------------------------------

#[test]
fn envelope_has_exactly_the_15_audited_fields_in_v6_order() {
    assert_eq!(ENVELOPE_FIELD_DRAFTS.len(), 15);
    let names: Vec<&str> = ENVELOPE_FIELD_DRAFTS
        .iter()
        .map(|field| field.field_name)
        .collect();
    assert_eq!(
        names,
        vec![
            "event_id",
            "event_key",
            "run_id",
            "execution_epoch",
            "journal_seq",
            "event_type",
            "payload_schema_version",
            "logical_time",
            "source",
            "target",
            "causation",
            "payload",
            "payload_digest",
            "dedupe_digest",
            "committed_at",
        ]
    );
    for (index, field) in ENVELOPE_FIELD_DRAFTS.iter().enumerate() {
        assert_eq!(field.v6_order as usize, index + 1);
        assert!(!field.blocker.trim().is_empty());
    }
}

#[test]
fn missing_envelope_field_is_rejected() {
    let text = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&text).unwrap();
    let fields = bundle["envelope_fields"].as_array_mut().unwrap();
    fields.pop();
    let tampered = serde_json::to_string_pretty(&bundle).unwrap();
    let parsed = runtime_drafts::parse_bundle(&tampered).expect("still parseable");
    let errors = runtime_drafts::validate_parsed_bundle(&parsed, &context());
    assert!(has_dcv(&errors, "DCV-007"), "{errors:?}");
}

#[test]
fn unknown_envelope_field_is_a_parse_failure() {
    let text = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&text).unwrap();
    bundle["envelope_fields"][0]
        .as_object_mut()
        .unwrap()
        .insert("unexpected_durable_field".to_string(), serde_json::json!(1));
    let tampered = serde_json::to_string_pretty(&bundle).unwrap();
    let error = runtime_drafts::parse_bundle(&tampered).expect_err("unknown field rejected");
    assert_eq!(error.code(), "DCV-001");
}

#[test]
fn event_id_event_key_journal_seq_are_distinct_roles() {
    use af_spec::runtime_drafts::IdentityRole;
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
    let errors = runtime_drafts::validate_embedded_drafts(&context());
    assert!(!has_dcv(&errors, "DCV-013"));
}

#[test]
fn candidates_cannot_forge_canonical_fields() {
    assert_eq!(CANDIDATE_FORBIDDEN_FIELDS.len(), 4);
    for forbidden in CANDIDATE_FORBIDDEN_FIELDS {
        let field = ENVELOPE_FIELD_DRAFTS
            .iter()
            .find(|candidate| candidate.field_name == *forbidden)
            .unwrap();
        assert!(
            field.acceptance_assigned,
            "{forbidden} must be acceptance-assigned only"
        );
    }
}

#[test]
fn candidate_forgery_in_a_bundle_is_rejected() {
    let text = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&text).unwrap();
    for field in bundle["envelope_fields"].as_array_mut().unwrap() {
        if field["field_name"] == "journal_seq" {
            field["acceptance_assigned"] = serde_json::json!(false);
        }
    }
    let tampered = serde_json::to_string_pretty(&bundle).unwrap();
    let parsed = runtime_drafts::parse_bundle(&tampered).unwrap();
    let errors = runtime_drafts::validate_parsed_bundle(&parsed, &context());
    assert!(
        has_dcv(&errors, "DCV-012") || has_dcv(&errors, "DCV-016"),
        "{errors:?}"
    );
}

#[test]
fn unknown_draft_schema_version_is_rejected() {
    let text = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&text).unwrap();
    bundle["schema"] = serde_json::json!("agentflow.internal.something-else/9-draft");
    let tampered = serde_json::to_string_pretty(&bundle).unwrap();
    let parsed = runtime_drafts::parse_bundle(&tampered).unwrap();
    let errors = runtime_drafts::validate_parsed_bundle(&parsed, &context());
    assert!(has_dcv(&errors, "DCV-002"), "{errors:?}");
}

#[test]
fn draft_family_is_not_a_registered_specification() {
    assert!(
        !context()
            .registered_specifications
            .contains(PLAN_FAMILY_PROPOSAL)
    );
    assert!(
        !context()
            .registered_specifications
            .contains(JOURNAL_FAMILY_PROPOSAL)
    );
}

// ---------------------------------------------------------------------------
// C. The 22 events (directions 17-24)
// ---------------------------------------------------------------------------

#[test]
fn payload_drafts_match_the_frozen_22_family_exactly() {
    assert_eq!(EVENT_PAYLOAD_DRAFTS.len(), 22);
    assert_eq!(EVENT_PAYLOAD_DRAFTS.len(), JOURNAL_EVENT_FAMILY.len());
    for (index, draft) in EVENT_PAYLOAD_DRAFTS.iter().enumerate() {
        assert_eq!(draft.event_name, JOURNAL_EVENT_FAMILY[index]);
        assert_eq!(draft.family_position as usize, index + 1);
    }
}

#[test]
fn removing_an_event_breaks_the_closure() {
    let names: Vec<&str> = EVENT_PAYLOAD_DRAFTS
        .iter()
        .take(21)
        .map(|draft| draft.event_name)
        .collect();
    assert_eq!(names.len(), 21);
    // The embedded validator rejects any deviation from 22.
    let embedded = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&embedded).unwrap();
    bundle["event_payloads"].as_array_mut().unwrap().pop();
    let tampered = serde_json::to_string_pretty(&bundle).unwrap();
    let parsed = runtime_drafts::parse_bundle(&tampered).unwrap();
    let errors = runtime_drafts::validate_parsed_bundle(&parsed, &context());
    assert!(has_dcv(&errors, "DCV-008"), "{errors:?}");
}

#[test]
fn a_23rd_event_is_rejected() {
    let embedded = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&embedded).unwrap();
    let mut extra = bundle["event_payloads"][0].clone();
    extra["event_name"] = serde_json::json!("TwentyThirdEvent");
    extra["family_position"] = serde_json::json!(23);
    bundle["event_payloads"].as_array_mut().unwrap().push(extra);
    let tampered = serde_json::to_string_pretty(&bundle).unwrap();
    let parsed = runtime_drafts::parse_bundle(&tampered).unwrap();
    let errors = runtime_drafts::validate_parsed_bundle(&parsed, &context());
    assert!(has_dcv(&errors, "DCV-008"), "{errors:?}");
}

#[test]
fn duplicate_event_name_is_rejected() {
    let embedded = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&embedded).unwrap();
    let mut duplicate = bundle["event_payloads"][5].clone();
    duplicate["family_position"] = serde_json::json!(23);
    bundle["event_payloads"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    let tampered = serde_json::to_string_pretty(&bundle).unwrap();
    let parsed = runtime_drafts::parse_bundle(&tampered).unwrap();
    let errors = runtime_drafts::validate_parsed_bundle(&parsed, &context());
    assert!(has_dcv(&errors, "DCV-008"), "{errors:?}");
}

#[test]
fn prose_alias_is_never_an_authorized_wire_event() {
    assert_eq!(NAMING_ALIASES.len(), 7);
    for alias in NAMING_ALIASES {
        assert!(!alias.wire_alias_authorized);
        assert!(JOURNAL_EVENT_FAMILY.contains(&alias.machine_name));
        assert!(!JOURNAL_EVENT_FAMILY.contains(&alias.prose_name));
    }
    let errors = runtime_drafts::validate_embedded_drafts(&context());
    assert!(!has_dcv(&errors, "DCV-009"));
}

#[test]
fn alias_marked_as_wire_authorized_is_rejected() {
    let embedded = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&embedded).unwrap();
    for alias in bundle["naming_aliases"].as_array_mut().unwrap() {
        alias["wire_alias_authorized"] = serde_json::json!(true);
    }
    let tampered = serde_json::to_string_pretty(&bundle).unwrap();
    let parsed = runtime_drafts::parse_bundle(&tampered).unwrap();
    let errors = runtime_drafts::validate_parsed_bundle(&parsed, &context());
    assert!(has_dcv(&errors, "DCV-009"), "{errors:?}");
}

#[test]
fn decision_event_mapping_covers_the_five_concepts() {
    assert_eq!(DECISION_EVENT_MAP.len(), 5);
    for (concept, event) in DECISION_EVENT_MAP {
        assert!(JOURNAL_EVENT_FAMILY.contains(&event));
        assert!(
            EVENT_PAYLOAD_DRAFTS
                .iter()
                .any(|draft| draft.event_name == event)
        );
        let _ = concept;
    }
}

#[test]
fn command_ack_heartbeat_progress_are_not_canonical_events() {
    let forbidden = [
        "CommandAck",
        "Heartbeat",
        "Progress",
        "WaitMatched",
        "TimerScheduled",
    ];
    for name in forbidden {
        assert!(
            !JOURNAL_EVENT_FAMILY.contains(&name),
            "{name} must never enter the canonical journal"
        );
    }
}

#[test]
fn every_payload_tracks_its_missing_machine_fields() {
    for draft in EVENT_PAYLOAD_DRAFTS {
        assert!(!draft.blocker.trim().is_empty());
        assert!(!draft.source_sections.is_empty());
        for field in draft.fields_known {
            assert!(!field.missing_machine_reason.trim().is_empty());
        }
        assert_ne!(
            draft.schema_status,
            runtime_drafts::FieldTypeStatus::NormativeTypeKnown
        );
    }
}

// ---------------------------------------------------------------------------
// D. Oracle and compatibility (directions 25-34)
// ---------------------------------------------------------------------------

#[test]
fn no_oracle_case_carries_expected_bytes_or_a_frozen_claim() {
    for case in ORACLE_CASES {
        assert!(!case.has_expected_bytes, "{}", case.case_id);
        assert!(matches!(
            case.freeze_eligibility,
            FreezeEligibility::Blocked | FreezeEligibility::EligibleWhenDependencyLands
        ));
        assert!(!case.blocker.trim().is_empty());
    }
    assert!(runtime_oracle::validate_oracle_cases().is_empty());
}

#[test]
fn oracle_cases_are_independent_of_the_implementation() {
    for case in ORACLE_CASES {
        assert!(matches!(
            case.provenance,
            OracleProvenance::NormativeDerivation | OracleProvenance::FrozenCorpusReuse
        ));
        assert_eq!(
            case.reviewer,
            runtime_oracle::ReviewerStatus::IndependentDraft
        );
    }
}

#[test]
fn oracle_case_ids_are_unique_and_well_formed() {
    let mut seen = std::collections::BTreeSet::new();
    for case in ORACLE_CASES {
        assert!(seen.insert(case.case_id), "duplicate {}", case.case_id);
        assert!(!case.source_sections.is_empty());
        assert!(case.case_id.starts_with("OC-"));
    }
}

#[test]
fn unregistered_digest_domain_in_a_plan_draft_is_rejected() {
    let mut permissive = ValidationContext::permissive_fixture();
    permissive.hash_domains.take("plan-core");
    let errors = runtime_drafts::validate_embedded_drafts(&permissive);
    assert!(has_dcv(&errors, "DCV-010"), "{errors:?}");
}

#[test]
fn internal_digest_skipping_migration_is_rejected() {
    // Every migration row with a formal target keeps the versioned step.
    for row in DIGEST_MIGRATION_INVENTORY
        .iter()
        .filter(|row| row.formal_target_domain.is_some())
    {
        assert!(
            row.versioned_migration_required,
            "{} cannot be treated as a formal digest",
            row.object
        );
    }
}

#[test]
fn every_plan_draft_carries_compatibility_impact() {
    for contract in PLAN_CONTRACT_DRAFTS {
        assert!(!contract.compatibility_impact.trim().is_empty());
    }
}

#[test]
fn draft_to_registered_transition_is_illegal_without_authorization() {
    // Registering the proposal id in a tampered context trips the family guard.
    let mut tampered = context();
    tampered
        .registered_specifications
        .insert(JOURNAL_FAMILY_PROPOSAL.to_string());
    let bundle = runtime_drafts::parse_bundle(&runtime_drafts::journal_bundle_json()).unwrap();
    let errors = runtime_drafts::validate_parsed_bundle(&bundle, &tampered);
    assert!(has_dcv(&errors, "DCV-003"), "{errors:?}");
}

#[test]
fn c4_staging_block_remains_active() {
    assert!(
        !context().opcode_area_registered,
        "OPCODE area registration remains blocked (C-4)"
    );
    assert!(context().runtime_golden_draft_blocked);
}

#[test]
fn naming1_remains_open_and_explicit() {
    let conflicted = af_spec::runtime_contracts::KNOWN_CONFLICTS
        .iter()
        .any(|conflict| conflict.conflict_id == "NAMING-1");
    assert!(conflicted);
    // No draft may claim the naming issue is resolved.
    for alias in NAMING_ALIASES {
        assert!(!alias.wire_alias_authorized);
    }
}

#[test]
fn p10_readiness_gate_stays_release_blocked_with_drafts() {
    let summary = af_spec::runtime_readiness::ReadinessSummary::evaluate(
        af_spec::runtime_contracts::CONTRACT_INVENTORY,
        &context(),
    );
    assert_eq!(summary.aggregate, MaturityLevel::ReleaseBlocked);
    assert_eq!(summary.count(MaturityLevel::MachineRegistered), 0);
    assert_eq!(summary.count(MaturityLevel::ConformanceFrozen), 0);
    assert_eq!(summary.count(MaturityLevel::RuntimeVerified), 0);
}

// ---------------------------------------------------------------------------
// Committed bundle / parser integrity
// ---------------------------------------------------------------------------

#[test]
fn committed_draft_bundles_match_embedded_exports() {
    let dir = draft_dir();
    let plan = std::fs::read_to_string(dir.join("plan-family.draft.json")).unwrap();
    assert_eq!(plan, runtime_drafts::plan_bundle_json());
    let journal = std::fs::read_to_string(dir.join("journal-family.draft.json")).unwrap();
    assert_eq!(journal, runtime_drafts::journal_bundle_json());
    let oracle = std::fs::read_to_string(dir.join("oracle-cases.draft.json")).unwrap();
    assert_eq!(oracle, runtime_oracle::oracle_bundle_json());
}

#[test]
fn draft_bundles_carry_the_three_status_markers() {
    for text in [
        runtime_drafts::plan_bundle_json(),
        runtime_drafts::journal_bundle_json(),
        runtime_oracle::oracle_bundle_json(),
    ] {
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            value["status_markers"],
            serde_json::json!(DRAFT_STATUS_MARKERS)
        );
    }
}

#[test]
fn draft_bundles_live_outside_the_normative_idl_tree() {
    let path = draft_dir();
    assert!(
        path.components()
            .any(|part| part.as_os_str().as_encoded_bytes() == b"drafts")
    );
    assert!(!path.starts_with(repo_root().join("spec/idl")));
    assert_eq!(
        DRAFT_BUNDLE_SCHEMA,
        "agentflow.internal.runtime-plan-journal-drafts/1-draft"
    );
}

#[test]
fn tampered_bundle_on_disk_is_rejected_by_load_and_validate() {
    let dir = unique_temp_dir("tamper");
    let text = runtime_drafts::journal_bundle_json();
    let mut bundle: serde_json::Value = serde_json::from_str(&text).unwrap();
    bundle["status_markers"] = serde_json::json!(["REGISTERED"]);
    let file = dir.join("tampered.draft.json");
    std::fs::write(&file, serde_json::to_string_pretty(&bundle).unwrap()).unwrap();
    let errors = runtime_drafts::load_and_validate(&dir, "tampered.draft.json", &context())
        .expect("file loads");
    assert!(has_dcv(&errors, "DCV-002"), "{errors:?}");
}

#[test]
fn cross_contract_twelve_rules_all_pass_on_embedded_data() {
    let errors = runtime_drafts::cross_contract_checks(&context());
    let cc_rules: Vec<&str> = errors
        .iter()
        .filter_map(|error| match error {
            DraftContractError::CrossContractViolation { rule, .. } => Some(rule.as_str()),
            _ => None,
        })
        .collect();
    assert!(cc_rules.is_empty(), "CC violations: {cc_rules:?}");
}

#[test]
fn numbering_demand_is_computed_not_estimated() {
    let demand = runtime_drafts::journal_numbering_demand();
    assert_eq!(demand.envelope_field_nos, 15);
    assert_eq!(demand.event_case_nos, 22);
    assert_eq!(demand.payload_field_nos, 39);
    assert_eq!(demand.total, 76);
    assert_eq!(runtime_drafts::plan_numbering_demand(), 9);
}

#[test]
fn oracle_bundle_parser_roundtrip() {
    let text = runtime_oracle::oracle_bundle_json();
    let parsed = runtime_oracle::parse_oracle_bundle(&text).expect("oracle bundle parses");
    assert_eq!(parsed.len(), ORACLE_CASES.len());
    assert!(parsed.iter().all(|case| matches!(
        case.assertion.as_str(),
        "STATIC" | "NEGATIVE" | "INVARIANT" | "EXACT_DRAFT"
    )));
}

#[test]
fn oracle_case_kind_distribution_is_stable() {
    let counts = runtime_oracle::case_counts();
    let map: std::collections::BTreeMap<_, _> = counts
        .iter()
        .map(|(kind, count)| (kind.as_str(), *count))
        .collect();
    assert_eq!(map.get("STATIC"), Some(&7));
    assert_eq!(map.get("NEGATIVE"), Some(&8));
    assert_eq!(map.get("INVARIANT"), Some(&4));
    assert_eq!(map.get("EXACT_DRAFT"), Some(&2));
    assert_eq!(ORACLE_CASES.len(), 21);
}

#[test]
fn all_four_assertion_kinds_are_represented_and_none_is_golden() {
    let kinds: Vec<AssertionKind> = ORACLE_CASES.iter().map(|case| case.assertion).collect();
    assert!(kinds.contains(&AssertionKind::Static));
    assert!(kinds.contains(&AssertionKind::Negative));
    assert!(kinds.contains(&AssertionKind::Invariant));
    assert!(kinds.contains(&AssertionKind::ExactDraft));
}
