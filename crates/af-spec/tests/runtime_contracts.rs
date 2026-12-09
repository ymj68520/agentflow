//! P10 Runtime Machine Contract Validator tests.
//!
//! Every negative test asserts a concrete `RCV-*` error code, never just
//! "some error". Expected values are hand-authored constants here; the
//! validator under test never generates its own expectations.

use af_spec::opcodes::{
    FROZEN_OPCODES, INTERNAL_DECISIONS, JOURNAL_EVENT_FAMILY, RUNTIME_COMMANDS,
};
use af_spec::runtime_contracts::{
    Approval, AuthorityPlane, CONTRACT_INVENTORY, CompatibilityStatus, ContractGroup,
    ContractRecord, DigestStatus, E2E_COVERAGE, E2eClass, EXPECTED_CONTRACT_COUNT, FieldStatus,
    GoldenStatus, INVARIANT_CHAINS, IdentityStatus, KNOWN_CONFLICTS, NormativeStatus, SchemaSource,
    VOCABULARY_BINDINGS, VocabularyKind,
};
use af_spec::runtime_readiness as readiness;
use af_spec::runtime_readiness::{MaturityLevel, P3_PUBLISH_BLOCKERS, ReadinessSummary};
use af_spec::runtime_validation::{
    EvidenceSurface, RuntimeContractError, ValidationContext, ValidationReport, vocabulary_errors,
};
use readiness::readiness_of;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn repo_context() -> ValidationContext {
    ValidationContext::repo(&repo_root()).expect("repo context loads")
}

/// A copy of a real internal-model record, used as the fault-injection base.
fn base_record() -> ContractRecord {
    CONTRACT_INVENTORY
        .iter()
        .find(|record| record.contract_id == "M4-SLOT-KEY")
        .copied()
        .expect("base record exists")
}

fn has_code(report: &ValidationReport, code: &str) -> bool {
    report.errors.iter().any(|error| error.code() == code)
}

fn validate_one(record: ContractRecord, context: &ValidationContext) -> ValidationReport {
    af_spec::runtime_validation::validate(&[record], context, None)
}

// ---------------------------------------------------------------------------
// §10.1 / §10.15 — the real inventory and frozen corpus validate cleanly
// ---------------------------------------------------------------------------

#[test]
fn real_inventory_validates_cleanly_over_the_repo() {
    let report =
        af_spec::runtime_validation::validate_repo(&repo_root()).expect("repo validation runs");
    assert!(
        report.is_ok(),
        "the embedded inventory must validate: {:#?}",
        report.errors
    );
    assert_eq!(report.contracts_checked, EXPECTED_CONTRACT_COUNT);
    assert_eq!(report.chains_checked, INVARIANT_CHAINS.len());
}

#[test]
fn inventory_shape_is_pinned() {
    assert_eq!(CONTRACT_INVENTORY.len(), 52);
    let groups = af_spec::runtime_contracts::inventory_groups();
    let counts: Vec<usize> = groups.iter().map(|(_, count)| *count).collect();
    assert_eq!(counts, vec![9, 10, 12, 12, 9]);
    for (group, _) in groups {
        assert!(matches!(
            group,
            ContractGroup::M1
                | ContractGroup::M2
                | ContractGroup::M3
                | ContractGroup::M4
                | ContractGroup::M5
        ));
    }
}

#[test]
fn no_runtime_contract_claims_frozen_machine_definition() {
    for record in CONTRACT_INVENTORY {
        assert_ne!(
            record.normative_status,
            NormativeStatus::FrozenMachineDefined,
            "{} cannot claim FROZEN_MACHINE_DEFINED without a registered AFIDL",
            record.contract_id
        );
    }
}

#[test]
fn frozen_corpus_and_registry_guards_are_unchanged() {
    let context = repo_context();
    assert_eq!(FROZEN_OPCODES.len(), 13);
    assert_eq!(JOURNAL_EVENT_FAMILY.len(), 22);
    assert_eq!(RUNTIME_COMMANDS.len(), 11);
    assert_eq!(INTERNAL_DECISIONS.len(), 5);
    assert!(!context.opcode_area_registered, "C-4 must stay blocked");
    assert!(context.runtime_golden_draft_blocked);
    assert!(context.unauthorized_runtime_families.is_empty());
    assert_eq!(context.hash_domains.len(), 14);
    assert!(!context.durable_backend_verified);
}

// ---------------------------------------------------------------------------
// §10.2 — duplicate contract ids
// ---------------------------------------------------------------------------

#[test]
fn duplicate_contract_id_is_rejected() {
    let mut first = base_record();
    first.contract_id = "DUP-1";
    let mut second = base_record();
    second.contract_id = "DUP-1";
    let report = af_spec::runtime_validation::validate(
        &[first, second],
        &ValidationContext::permissive_fixture(),
        None,
    );
    assert!(has_code(&report, "RCV-001"));
    assert!(
        report
            .errors
            .iter()
            .any(|e| matches!(e, RuntimeContractError::DuplicateContractId { .. }))
    );
}

// ---------------------------------------------------------------------------
// §10.3 / §10.4 / §10.19 / §10.20 — forged frozen status
// ---------------------------------------------------------------------------

#[test]
fn forged_frozen_contract_without_schema_is_rejected() {
    let mut record = base_record();
    record.contract_id = "FORGE-FROZEN";
    record.normative_status = NormativeStatus::FrozenMachineDefined;
    record.schema_source = SchemaSource::None;
    record.golden_status = GoldenStatus::DraftBlocked;
    record.compatibility_status = CompatibilityStatus::Missing;
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-021"), "missing schema source");
    assert!(has_code(&report, "RCV-004"), "frozen without registration");
    assert!(has_code(&report, "RCV-019"), "missing golden oracle");
    assert!(
        has_code(&report, "RCV-020"),
        "missing compatibility evidence"
    );
}

#[test]
fn draft_marked_field_frozen_without_registration_is_rejected() {
    let mut record = base_record();
    record.contract_id = "FORGE-FIELD";
    record.field_status = FieldStatus::FieldLevelAfidlFrozen;
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-004"));
}

// ---------------------------------------------------------------------------
// §10.5 — unknown AFIDL reference
// ---------------------------------------------------------------------------

#[test]
fn unknown_afidl_reference_is_rejected() {
    let mut record = base_record();
    record.contract_id = "BAD-AFIDL";
    record.normative_status = NormativeStatus::FrozenMachineDefined;
    record.schema_source = SchemaSource::RegisteredAfidl("agentflow.fake.missing@1");
    record.field_status = FieldStatus::FieldLevelAfidlFrozen;
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-017"));
}

// ---------------------------------------------------------------------------
// §10.6 — unknown RuleId reference
// ---------------------------------------------------------------------------

#[test]
fn unknown_rule_reference_is_rejected() {
    let mut record = base_record();
    record.contract_id = "BAD-RULE";
    record.rule_refs = &["AF-NOPE-9999"];
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-018"));
}

// ---------------------------------------------------------------------------
// §10.7 / §10.10 — digest domain discipline
// ---------------------------------------------------------------------------

#[test]
fn unregistered_digest_domain_is_rejected() {
    let mut record = base_record();
    record.contract_id = "BAD-DOMAIN";
    record.formal_digest_domain = Some("not-a-frozen-domain");
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-009"));
}

#[test]
fn internal_sha2_cannot_be_marked_formal_canonical_digest() {
    let mut record = base_record();
    record.contract_id = "BAD-CANONICAL";
    record.digest_status = DigestStatus::FormalHashV1;
    record.formal_digest_domain = None;
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-010"));
}

// ---------------------------------------------------------------------------
// §10.8 — closed vocabulary drift (13/22/11/5)
// ---------------------------------------------------------------------------

#[test]
fn frozen_vocabulary_bindings_have_no_drift() {
    let errors = vocabulary_errors(VOCABULARY_BINDINGS);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn vocabulary_drift_is_detected_for_every_closed_set() {
    // Tamper each of the four bindings in turn: opcode, journal event,
    // runtime command and internal decision. None may drift silently.
    for index in 0..VOCABULARY_BINDINGS.len() {
        let mut tampered = Vec::from(VOCABULARY_BINDINGS);
        tampered[index].members = &["not-a-frozen-member"];
        let errors = vocabulary_errors(&tampered);
        assert!(
            errors.iter().any(|e| e.code() == "RCV-008"
                && matches!(e, RuntimeContractError::ClosedVocabularyDrift { .. })),
            "binding {index} drift was not rejected"
        );
    }
}

#[test]
fn vocabulary_kind_tokens_are_the_frozen_four() {
    let kinds: Vec<VocabularyKind> = VOCABULARY_BINDINGS.iter().map(|b| b.kind).collect();
    assert_eq!(kinds.len(), 4);
    assert!(kinds.contains(&VocabularyKind::Opcode));
    assert!(kinds.contains(&VocabularyKind::JournalEvent));
    assert!(kinds.contains(&VocabularyKind::RuntimeCommand));
    assert!(kinds.contains(&VocabularyKind::InternalDecision));
}

// ---------------------------------------------------------------------------
// §10.9 / §10.11 / §10.16 — readiness never promotes internal models
// ---------------------------------------------------------------------------

#[test]
fn internal_models_never_exceed_draft_artifact() {
    let context = ValidationContext::permissive_fixture();
    for record in CONTRACT_INVENTORY {
        let level = readiness_of(record, &context);
        if record.normative_status == NormativeStatus::InternalModel
            || record.normative_status == NormativeStatus::ReferenceOnly
        {
            assert!(
                level <= MaturityLevel::DraftArtifact,
                "{} reached {:?}",
                record.contract_id,
                level
            );
        }
    }
}

#[test]
fn readiness_aggregate_is_release_blocked_today() {
    let summary = ReadinessSummary::evaluate(CONTRACT_INVENTORY, &repo_context());
    assert_eq!(summary.aggregate, MaturityLevel::ReleaseBlocked);
    assert_eq!(summary.count(MaturityLevel::ReleaseBlocked), 3);
    assert_eq!(summary.count(MaturityLevel::SourceVerified), 2);
    assert_eq!(summary.count(MaturityLevel::DraftArtifact), 47);
    assert_eq!(summary.count(MaturityLevel::MachineRegistered), 0);
    assert_eq!(summary.count(MaturityLevel::ConformanceFrozen), 0);
    assert_eq!(summary.count(MaturityLevel::RuntimeVerified), 0);
}

#[test]
fn frozen_contract_without_golden_is_release_blocked() {
    let mut context = ValidationContext::permissive_fixture();
    context
        .registered_specifications
        .insert("agentflow.test.frozen@1".to_string());
    let mut record = base_record();
    record.contract_id = "FROZEN-NO-GOLDEN";
    record.normative_status = NormativeStatus::FrozenMachineDefined;
    record.schema_source = SchemaSource::RegisteredAfidl("agentflow.test.frozen@1");
    record.field_status = FieldStatus::FieldLevelAfidlFrozen;
    record.golden_status = GoldenStatus::DraftBlocked;
    record.compatibility_status = CompatibilityStatus::FrozenCompatible;
    record.blocking_reason = "";
    let level = readiness_of(&record, &context);
    assert_eq!(level, MaturityLevel::ReleaseBlocked);
    let blockers = readiness::release_blockers(&record, &context);
    assert!(blockers.iter().any(|b| b.contains("golden oracle")));
}

#[test]
fn durable_backend_flag_does_not_promote_internal_models() {
    let mut context = ValidationContext::permissive_fixture();
    context.durable_backend_verified = true;
    let record = base_record();
    assert_eq!(
        readiness_of(&record, &context),
        MaturityLevel::DraftArtifact
    );
}

// ---------------------------------------------------------------------------
// §10.12 — conflicts stay explicit
// ---------------------------------------------------------------------------

#[test]
fn conflicted_contract_without_register_link_is_rejected() {
    let mut record = base_record();
    record.contract_id = "UNTRACKED-CONFLICT";
    record.normative_status = NormativeStatus::Conflicted;
    record.blocking_reason = "something vague with no conflict id";
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-015"));
}

#[test]
fn known_conflicts_remain_explicit_and_authorized() {
    let c4 = KNOWN_CONFLICTS
        .iter()
        .find(|c| c.conflict_id == "C-4")
        .unwrap();
    assert_eq!(c4.status.as_str(), "BLOCKED");
    assert_eq!(c4.approval_required, Approval::StagingRematerialization);
    let naming = KNOWN_CONFLICTS
        .iter()
        .find(|c| c.conflict_id == "NAMING-1")
        .unwrap();
    assert_eq!(naming.status.as_str(), "MAPPED");
}

// ---------------------------------------------------------------------------
// §10.13 — the P3 publish gate cannot be bypassed
// ---------------------------------------------------------------------------

#[test]
fn p3_publish_gate_keeps_its_three_blockers() {
    readiness::verify_publish_gate_source(&repo_root())
        .expect("the lexical publish-gate guard must pass on the current source");
    let plan = std::fs::read_to_string(repo_root().join("crates/af-compiler/src/plan.rs")).unwrap();
    for blocker in P3_PUBLISH_BLOCKERS {
        assert!(plan.contains(blocker), "missing blocker {blocker}");
    }
    let gate = CONTRACT_INVENTORY
        .iter()
        .find(|r| r.contract_id == "M1-PUBLISH-GATE")
        .unwrap();
    assert_eq!(
        readiness_of(gate, &repo_context()),
        MaturityLevel::DraftArtifact
    );
}

// ---------------------------------------------------------------------------
// §10.14 — registry/staging mutation guards
// ---------------------------------------------------------------------------

#[test]
fn opcode_area_registration_is_an_unauthorized_mutation() {
    let mut context = repo_context();
    context.opcode_area_registered = true;
    let report = af_spec::runtime_validation::validate(CONTRACT_INVENTORY, &context, None);
    assert!(has_code(&report, "RCV-014"));
}

#[test]
fn runtime_wire_family_registration_is_an_unauthorized_mutation() {
    let mut context = repo_context();
    context
        .unauthorized_runtime_families
        .push("agentflow.journal.envelope@1".to_string());
    let report = af_spec::runtime_validation::validate(CONTRACT_INVENTORY, &context, None);
    assert!(has_code(&report, "RCV-014"));
}

#[test]
fn unfreezing_runtime_golden_is_an_unauthorized_mutation() {
    let mut context = repo_context();
    context.runtime_golden_draft_blocked = false;
    let report = af_spec::runtime_validation::validate(CONTRACT_INVENTORY, &context, None);
    assert!(has_code(&report, "RCV-014"));
}

// ---------------------------------------------------------------------------
// §10.7 — fail-closed unknown-variant duty
// ---------------------------------------------------------------------------

#[test]
fn unknown_variant_fail_closed_duty_is_evidenced() {
    let report = af_spec::runtime_validation::validate_repo(&repo_root()).expect("validation runs");
    assert!(
        !report.errors.iter().any(|e| e.code() == "RCV-007"),
        "every variant-owning contract must carry fail-closed evidence"
    );
}

#[test]
fn missing_fail_closed_evidence_is_rejected() {
    // A vocabulary-owning contract absent from the inventory trips RCV-007.
    let mut records: Vec<ContractRecord> = CONTRACT_INVENTORY
        .iter()
        .filter(|r| r.contract_id != "M5-CHECKPOINT")
        .copied()
        .collect();
    records[0].contract_id = "RENAMED-TO-AVOID-DUP";
    let surface = EvidenceSurface::repo(&repo_root());
    let report = af_spec::runtime_validation::validate(&records, &repo_context(), Some(&surface));
    assert!(has_code(&report, "RCV-007"));
}

// ---------------------------------------------------------------------------
// Evidence surface and projection
// ---------------------------------------------------------------------------

#[test]
fn evidence_surface_resolves_real_symbols_and_tests() {
    let surface = EvidenceSurface::repo(&repo_root());
    assert!(surface.symbol_exists("af_durability::JournalEventEnvelope"));
    assert!(surface.symbol_exists("af_compiler::PlanCore"));
    assert!(!surface.symbol_exists("af_durability::DoesNotExist"));
    assert!(surface.test_exists("crates/af-durability/tests/journal_gate.rs"));
    assert!(surface.test_mentions(
        "crates/af-durability/tests/crash_matrix.rs",
        "unknown_journal_variant_fail_closed"
    ));
}

#[test]
fn committed_json_projection_matches_the_embedded_inventory() {
    readiness::verify_committed_projection(&repo_root(), &repo_context())
        .expect("the committed projection must equal the embedded export");
}

#[test]
fn projection_is_explicitly_non_normative() {
    let json = readiness::projection_json(CONTRACT_INVENTORY, &repo_context());
    assert!(json.contains("NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE"));
    assert!(json.contains("agentflow.internal.runtime-machine-closure-register/1-draft"));
    assert!(json.contains("\"contract_count\": 52"));
}

// ---------------------------------------------------------------------------
// Structural negative tests
// ---------------------------------------------------------------------------

#[test]
fn malformed_source_citation_is_rejected() {
    let mut record = base_record();
    record.contract_id = "BAD-CITATION";
    record.source_sections = &["not-a-real-citation"];
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-002"));
}

#[test]
fn unacknowledged_field_gap_is_rejected() {
    let mut record = base_record();
    record.contract_id = "NO-REASON";
    record.blocking_reason = "";
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-006"));
}

#[test]
fn missing_dependency_contract_is_rejected() {
    let mut record = base_record();
    record.contract_id = "BAD-DEP";
    record.runtime_dependencies = &["M9-DOES-NOT-EXIST"];
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-024"));
}

#[test]
fn frozen_golden_on_internal_model_is_rejected() {
    let mut record = base_record();
    record.contract_id = "GOLDEN-FORGE";
    record.golden_status = GoldenStatus::GoldenFrozen;
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-012"));
}

#[test]
fn internal_type_declared_as_afidl_is_rejected() {
    let mut context = ValidationContext::permissive_fixture();
    context
        .registered_specifications
        .insert("agentflow.encoding.ace1@1".to_string());
    let mut record = base_record();
    record.contract_id = "INTERNAL-AS-AFIDL";
    record.normative_status = NormativeStatus::FrozenMachineDefined;
    record.schema_source = SchemaSource::RegisteredAfidl("agentflow.encoding.ace1@1");
    // field_status stays internal, not FieldLevelAfidlFrozen.
    let report = validate_one(record, &context);
    assert!(has_code(&report, "RCV-011"));
}

#[test]
fn implemented_contract_without_test_evidence_is_rejected() {
    let mut record = base_record();
    record.contract_id = "NO-TESTS";
    record.tests = &[];
    let report = validate_one(record, &ValidationContext::permissive_fixture());
    assert!(has_code(&report, "RCV-013"));
}

#[test]
fn invariant_chains_resolve_and_cover_six_flows() {
    assert_eq!(INVARIANT_CHAINS.len(), 6);
    let ids: Vec<&str> = CONTRACT_INVENTORY.iter().map(|r| r.contract_id).collect();
    for chain in INVARIANT_CHAINS {
        assert!(chain.links.len() >= 3, "{} needs >=3 links", chain.chain_id);
        for link in chain.links {
            assert!(
                ids.contains(link),
                "{} dangling link {link}",
                chain.chain_id
            );
        }
        assert!(!chain.evidence_tests.is_empty());
    }
    let report = af_spec::runtime_validation::validate_repo(&repo_root()).expect("validation runs");
    assert!(!report.errors.iter().any(|e| e.code() == "RCV-016"));
}

// ---------------------------------------------------------------------------
// §9 — P9 E2E coverage is honestly classified
// ---------------------------------------------------------------------------

#[test]
fn p9_chain_a_is_a_coordination_segment_not_full_e2e() {
    let class = readiness::e2e_chain_class("P9-CHAIN-A").expect("P9 chain A is registered");
    assert_eq!(class, E2eClass::CoordinationSegmentVerified);
}

#[test]
fn no_chain_claims_durable_or_production_verification() {
    for coverage in E2E_COVERAGE {
        assert_ne!(coverage.class, E2eClass::DurableVerified);
        assert_ne!(coverage.class, E2eClass::ProductionVerified);
    }
    let report = af_spec::runtime_validation::validate_repo(&repo_root()).expect("validation runs");
    assert!(!report.errors.iter().any(|e| e.code() == "RCV-025"));
}

#[test]
fn golden_corpus_class_is_used_only_for_frozen_static_evidence() {
    let golden = E2E_COVERAGE
        .iter()
        .filter(|c| c.class == E2eClass::GoldenFrozen)
        .map(|c| c.chain_id)
        .collect::<Vec<_>>();
    assert_eq!(golden, vec!["STATIC-CORPUS"]);
}

// ---------------------------------------------------------------------------
// Sanity: enum token vocabulary stays closed and stable
// ---------------------------------------------------------------------------

#[test]
fn status_tokens_match_the_task_vocabulary() {
    assert_eq!(
        NormativeStatus::FrozenMachineDefined.as_str(),
        "FROZEN_MACHINE_DEFINED"
    );
    assert_eq!(
        NormativeStatus::NormativeSemanticsOnly.as_str(),
        "NORMATIVE_SEMANTICS_ONLY"
    );
    assert_eq!(NormativeStatus::InternalModel.as_str(), "INTERNAL_MODEL");
    assert_eq!(NormativeStatus::ReferenceOnly.as_str(), "REFERENCE_ONLY");
    assert_eq!(NormativeStatus::Missing.as_str(), "MISSING");
    assert_eq!(NormativeStatus::Conflicted.as_str(), "CONFLICTED");
    assert_eq!(IdentityStatus::NotApplicable.as_str(), "NOT_APPLICABLE");
    assert_eq!(AuthorityPlane::CrossCutting.as_str(), "CROSS_CUTTING");
    assert_eq!(
        CompatibilityStatus::ConflictTracked.as_str(),
        "CONFLICT_TRACKED"
    );
    assert_eq!(MaturityLevel::ReleaseBlocked.as_str(), "RELEASE_BLOCKED");
}
