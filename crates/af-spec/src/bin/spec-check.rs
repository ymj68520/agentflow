//! `spec-check` — validates the AgentFlow specification registries, the
//! P10 runtime machine closure register, the P11 Plan/Journal drafts,
//! the P12 field-closure/independent-oracle/registration review, the
//! P13 canonical-material preflight and the P14 decision adjudication.
//!
//! `cargo run -p af-spec --bin spec-check -- check`
//! `cargo run -p af-spec --bin spec-check -- runtime-contracts`
//! `cargo run -p af-spec --bin spec-check -- runtime-contracts export`
//! `cargo run -p af-spec --bin spec-check -- runtime-drafts`
//! `cargo run -p af-spec --bin spec-check -- runtime-drafts export`
//! `cargo run -p af-spec --bin spec-check -- field-closure`
//! `cargo run -p af-spec --bin spec-check -- field-closure export`
//! `cargo run -p af-spec --bin spec-check -- canonical-material [export]`
//! `cargo run -p af-spec --bin spec-check -- decision-review [export]`
//!
//! Check-only: never writes, rewrites or "fixs" anything. Any validation
//! error exits non-zero so CI can gate on it.

use af_spec::SpecCheck;
use af_spec::runtime_closure;
use af_spec::runtime_contracts::CONTRACT_INVENTORY;
use af_spec::runtime_drafts::{self, JOURNAL_FAMILY_PROPOSAL, PLAN_FAMILY_PROPOSAL};
use af_spec::runtime_oracle;
use af_spec::runtime_readiness::{self, MaturityLevel};
use af_spec::runtime_registration;
use af_spec::runtime_validation::{self, ValidationContext};
use std::path::PathBuf;
use std::process::ExitCode;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") | None => registry_check(),
        Some("runtime-contracts") => match args.get(1).map(String::as_str) {
            Some("export") => export_projection(),
            None => runtime_contracts_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check runtime-contracts [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("runtime-drafts") => match args.get(1).map(String::as_str) {
            Some("export") => export_drafts(),
            None => runtime_drafts_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check runtime-drafts [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("field-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_field_closure(),
            None => field_closure_check(),
            Some(other) => {
                eprintln!("unknown subcommand {other:?}; usage: spec-check field-closure [export]");
                ExitCode::from(2)
            }
        },
        Some("canonical-material") => match args.get(1).map(String::as_str) {
            Some("export") => export_canonical_material(),
            None => canonical_material_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check canonical-material [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("decision-review") => match args.get(1).map(String::as_str) {
            Some("export") => export_decision_review(),
            None => decision_review_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check decision-review [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("schema-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_schema_closure(),
            None => schema_closure_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check schema-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("contract-alignment") => match args.get(1).map(String::as_str) {
            Some("export") => export_contract_alignment(),
            None => contract_alignment_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check contract-alignment [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("lockgraph-version-preflight") => match args.get(1).map(String::as_str) {
            Some("export") => export_lockgraph_preflight(),
            None => lockgraph_preflight_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check lockgraph-version-preflight [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("audit-evidence") => match args.get(1).map(String::as_str) {
            Some("export") => export_audit_evidence(),
            None => audit_evidence_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check audit-evidence [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("audit-hardening") => match args.get(1).map(String::as_str) {
            Some("export") => export_audit_hardening(),
            None => audit_hardening_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check audit-hardening [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("audit-proof-binding") => match args.get(1).map(String::as_str) {
            Some("export") => export_audit_proof_binding(),
            None => audit_proof_binding_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check audit-proof-binding [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("mandatory-security-gate") => match args.get(1).map(String::as_str) {
            Some("export") => export_mandatory_security_gate(),
            None => mandatory_security_gate_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check mandatory-security-gate [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("commitment-permit-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_commitment_permit_closure(),
            None => commitment_permit_closure_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check commitment-permit-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("store-authority-durable-preflight") => match args.get(1).map(String::as_str) {
            Some("export") => export_store_authority_preflight(),
            None => store_authority_preflight_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check store-authority-durable-preflight [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("authority-enforcement-transaction") => match args.get(1).map(String::as_str) {
            Some("export") => export_authority_enforcement_transaction(),
            None => authority_enforcement_transaction_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check authority-enforcement-transaction [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("authority-freshness-repair-transaction") => match args.get(1).map(String::as_str) {
            Some("export") => export_authority_freshness_repair_transaction(),
            None => authority_freshness_repair_transaction_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check authority-freshness-repair-transaction [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("execution-security-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_execution_security_closure(),
            None => execution_security_closure_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check execution-security-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("trusted-boundary-transaction") => match args.get(1).map(String::as_str) {
            Some("export") => export_trusted_boundary_transaction(),
            None => trusted_boundary_transaction_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check trusted-boundary-transaction [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("protected-append-binding-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_protected_append_binding_closure(),
            None => protected_append_binding_closure_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check protected-append-binding-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("capability-domain-consumption-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_capability_domain_consumption(),
            None => capability_domain_consumption_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check capability-domain-consumption-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("transaction-integrity-recovery-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_transaction_integrity_recovery(),
            None => transaction_integrity_recovery_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check transaction-integrity-recovery-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("release-transaction-authority-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_release_transaction_authority(),
            None => release_transaction_authority_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check release-transaction-authority-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("legacy-state-ownership-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_legacy_state_ownership(),
            None => legacy_state_ownership_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check legacy-state-ownership-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("local-durable-prototype-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_local_durable_prototype(),
            None => local_durable_prototype_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check local-durable-prototype-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("local-crash-recovery-fencing") => match args.get(1).map(String::as_str) {
            Some("export") => export_local_crash_recovery(),
            None => local_crash_recovery_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check local-crash-recovery-fencing [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("kernel-local-writer-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_kernel_local_writer(),
            None => kernel_local_writer_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check kernel-local-writer-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("durable-transaction-identity-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_durable_transaction_identity(),
            None => durable_transaction_identity_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check durable-transaction-identity-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("durable-history-retention-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_durable_history_retention(),
            None => durable_history_retention_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check durable-history-retention-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("reader-reclamation-coordination-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_reader_reclamation_coordination(),
            None => reader_reclamation_coordination_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check reader-reclamation-coordination-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("bootstrap-read-consistency-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_bootstrap_read_consistency(),
            None => bootstrap_read_consistency_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check bootstrap-read-consistency-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("release-bootstrap-entry-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_release_bootstrap_entry_closure(),
            None => release_bootstrap_entry_closure_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check release-bootstrap-entry-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("store-genesis-admission") => match args.get(1).map(String::as_str) {
            Some("export") => export_store_genesis_admission(),
            None => store_genesis_admission_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check store-genesis-admission [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("genesis-authority-continuity-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_genesis_authority_continuity(),
            None => genesis_authority_continuity_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check genesis-authority-continuity-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("global-store-authority-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_global_store_authority(),
            None => global_store_authority_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check global-store-authority-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("release-mutation-surface-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_release_mutation_surface(),
            None => release_mutation_surface_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check release-mutation-surface-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("cleanup-provenance-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_cleanup_provenance(),
            None => cleanup_provenance_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check cleanup-provenance-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("mutation-linearization-evidence-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_mutation_linearization(),
            None => mutation_linearization_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check mutation-linearization-evidence-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("authority-boundary-evaluation") => match args.get(1).map(String::as_str) {
            Some("export") => export_authority_boundary(),
            None => authority_boundary_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check authority-boundary-evaluation [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("cross-uid-isolation-evaluation") => match args.get(1).map(String::as_str) {
            Some("export") => export_cross_uid_isolation(),
            None => cross_uid_isolation_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check cross-uid-isolation-evaluation [export]"
                );
                ExitCode::from(2)
            }
        },
        Some("evidence-epoch-publication-closure") => match args.get(1).map(String::as_str) {
            Some("export") => export_evidence_epoch(),
            None => evidence_epoch_check(),
            Some(other) => {
                eprintln!(
                    "unknown subcommand {other:?}; usage: spec-check evidence-epoch-publication-closure [export]"
                );
                ExitCode::from(2)
            }
        },
        Some(other) => {
            eprintln!(
                "unknown command {other:?}; usage: spec-check [check|runtime-contracts [export]|runtime-drafts [export]|field-closure [export]|canonical-material [export]|decision-review [export]|schema-closure [export]|contract-alignment [export]|lockgraph-version-preflight [export]|audit-evidence [export]|audit-hardening [export]|audit-proof-binding [export]|mandatory-security-gate [export]|commitment-permit-closure [export]|store-authority-durable-preflight [export]|authority-enforcement-transaction [export]|authority-freshness-repair-transaction [export]|execution-security-closure [export]|trusted-boundary-transaction [export]|kernel-local-writer-closure [export]|durable-transaction-identity-closure [export]|durable-history-retention-closure [export]|mutation-linearization-evidence-closure [export]|authority-boundary-evaluation [export]|cross-uid-isolation-evaluation [export]]"
            );
            ExitCode::from(2)
        }
    }
}

fn registry_check() -> ExitCode {
    let root = repo_root();
    let report = SpecCheck::repo(root).run();

    println!("specifications: {}", report.specifications);
    println!("normative rules: {}", report.rules);
    println!("rules covered: {}", report.covered);
    println!(
        "rules intentionally uncovered: {}",
        report.intentionally_uncovered
    );
    println!("rules missing coverage: {}", report.missing_coverage);
    println!("ABI assignments:");
    println!("  active: {}", report.abi_active);
    println!("  retired: {}", report.abi_retired);
    println!("  reserved: {}", report.abi_reserved);
    println!("AFIDL modules checked: {}", report.modules_checked);
    println!("cross-reference errors: {}", report.errors.len());
    for warning in &report.warnings {
        println!("warning: {warning}");
    }
    for error in &report.errors {
        eprintln!("error [{}]: {error}", error.kind());
    }
    if report.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn runtime_contracts_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };
    let report = match runtime_validation::validate_repo(&root) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);

    println!("runtime contracts checked: {}", report.contracts_checked);
    println!("invariant chains checked: {}", report.chains_checked);
    println!("contract validation errors: {}", report.errors.len());
    for warning in &report.warnings {
        println!("warning: {warning}");
    }
    for error in &report.errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    println!("readiness aggregate: {}", readiness.aggregate.as_str());
    for level in [
        MaturityLevel::ReleaseBlocked,
        MaturityLevel::SourceVerified,
        MaturityLevel::DraftArtifact,
        MaturityLevel::MachineRegistered,
        MaturityLevel::ConformanceFrozen,
        MaturityLevel::RuntimeVerified,
    ] {
        println!("  {}: {}", level.as_str(), readiness.count(level));
    }

    if let Err(error) = runtime_readiness::verify_publish_gate_source(&root) {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
        return ExitCode::FAILURE;
    }
    println!("P3 publish gate: closed (three blockers present)");

    if let Err(error) = runtime_readiness::verify_committed_projection(&root, &context) {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
        return ExitCode::FAILURE;
    }
    println!("JSON projection: in sync with the embedded inventory");

    if report.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_projection() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };
    print!(
        "{}",
        runtime_readiness::projection_json(CONTRACT_INVENTORY, &context)
    );
    ExitCode::SUCCESS
}

fn runtime_drafts_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. Embedded draft constants validate against the frozen vocabularies.
    let draft_errors = runtime_drafts::validate_embedded_drafts(&context);
    println!("embedded draft validation errors: {}", draft_errors.len());
    for error in &draft_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    // 2. Independent oracle cases validate and stay freeze-blocked.
    let oracle_errors = runtime_oracle::validate_oracle_cases();
    println!("oracle case validation errors: {}", oracle_errors.len());
    for error in &oracle_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }
    let counts = runtime_oracle::case_counts();
    for (kind, count) in counts {
        println!("  oracle {}: {}", kind.as_str(), count);
    }

    // 3. Committed draft bundles parse and match the embedded inventory.
    let files = [
        "docs/implementation/drafts/runtime-plan-journal/plan-family.draft.json",
        "docs/implementation/drafts/runtime-plan-journal/journal-family.draft.json",
        "docs/implementation/drafts/runtime-plan-journal/oracle-cases.draft.json",
    ];
    let mut sync_errors = Vec::new();
    for relative in files {
        if let Err(error) = verify_draft_file(&root, relative, &context) {
            sync_errors.push(error);
        }
    }
    println!("draft bundle sync errors: {}", sync_errors.len());
    for error in &sync_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    // 4. Drafts must never appear as registered specifications.
    if context
        .registered_specifications
        .contains(PLAN_FAMILY_PROPOSAL)
        || context
            .registered_specifications
            .contains(JOURNAL_FAMILY_PROPOSAL)
    {
        let error = runtime_drafts::DraftContractError::FamilyAlreadyRegistered {
            family: "runtime draft family".to_string(),
        };
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
        return ExitCode::FAILURE;
    }
    println!("draft families: unregistered (proposal ids only)");

    // 5. P10 readiness remains fail-closed.
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "drafts cannot allocate machine registration"
    );

    let demand = runtime_drafts::journal_numbering_demand();
    println!(
        "journal numbering demand: {} (envelope {} + event cases {} + payload fields {})",
        demand.total, demand.envelope_field_nos, demand.event_case_nos, demand.payload_field_nos
    );
    println!(
        "plan numbering demand: {} draft contract records",
        runtime_drafts::plan_numbering_demand()
    );

    if draft_errors.is_empty()
        && oracle_errors.is_empty()
        && sync_errors.is_empty()
        && readiness.aggregate == MaturityLevel::ReleaseBlocked
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn verify_draft_file(
    root: &std::path::Path,
    relative: &str,
    context: &ValidationContext,
) -> Result<(), runtime_drafts::DraftContractError> {
    let text = std::fs::read_to_string(root.join(relative)).map_err(|error| {
        runtime_drafts::DraftContractError::ParseFailed {
            detail: format!("{relative}: {error}"),
        }
    })?;
    if relative.ends_with("oracle-cases.draft.json") {
        let parsed = runtime_oracle::parse_oracle_bundle(&text).map_err(|error| {
            runtime_drafts::DraftContractError::ParseFailed {
                detail: format!("{relative}: {error:?}"),
            }
        })?;
        let exported = runtime_oracle::oracle_bundle_json();
        if text != exported {
            return Err(runtime_drafts::DraftContractError::StatusMarkersInvalid {
                detail: format!("{relative} differs from the embedded oracle export"),
            });
        }
        if parsed.len() != runtime_oracle::ORACLE_CASES.len() {
            return Err(runtime_drafts::DraftContractError::StatusMarkersInvalid {
                detail: format!("{relative} case count drift"),
            });
        }
        return Ok(());
    }
    let bundle = runtime_drafts::parse_bundle(&text)?;
    let errors = runtime_drafts::validate_parsed_bundle(&bundle, context);
    if !errors.is_empty() {
        return Err(errors.into_iter().next().expect("non-empty error list"));
    }
    let exported = if bundle.proposed_family == PLAN_FAMILY_PROPOSAL {
        runtime_drafts::plan_bundle_json()
    } else {
        runtime_drafts::journal_bundle_json()
    };
    if text != exported {
        return Err(runtime_drafts::DraftContractError::StatusMarkersInvalid {
            detail: format!("{relative} differs from the embedded draft export"),
        });
    }
    Ok(())
}

fn export_drafts() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };
    // The export subcommand renders one named bundle per argument; default
    // is the journal bundle. No file is ever written by spec-check itself.
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "journal".to_string());
    match kind.as_str() {
        "journal" => print!("{}", runtime_drafts::journal_bundle_json()),
        "plan" => print!("{}", runtime_drafts::plan_bundle_json()),
        "oracle" => print!("{}", runtime_oracle::oracle_bundle_json()),
        other => {
            eprintln!("unknown draft bundle {other:?}; expected journal|plan|oracle");
            return ExitCode::from(2);
        }
    }
    let _ = context;
    ExitCode::SUCCESS
}

fn field_closure_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. Field closure inventory.
    let closure_errors = runtime_closure::validate_closure_inventory();
    println!("field closure validation errors: {}", closure_errors.len());
    for error in &closure_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }
    let counts = runtime_closure::closure_counts();
    for state in [
        runtime_closure::FieldClosureState::FieldClosed,
        runtime_closure::FieldClosureState::FieldPartial,
        runtime_closure::FieldClosureState::FieldBlocked,
        runtime_closure::FieldClosureState::FieldConflicted,
    ] {
        println!(
            "  {}: {}",
            state.as_str(),
            counts.get(&state).copied().unwrap_or(0)
        );
    }

    // 2. Independent executable oracle.
    let frozen = match runtime_oracle::run_frozen_hash_v1_oracle(&root) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error [oracle]: {error:?}");
            return ExitCode::FAILURE;
        }
    };
    let structural = runtime_oracle::run_structural_oracle(&context);
    let mut all_verdicts = frozen;
    all_verdicts.extend(structural);
    let stats = runtime_oracle::summarize(&all_verdicts);
    println!(
        "oracle verdicts: total={} passed={} failed={} (frozen_static={} structural={} runtime_wire={})",
        stats.total,
        stats.passed,
        stats.failed,
        stats.frozen_static,
        stats.structural,
        stats.runtime_wire
    );
    for verdict in all_verdicts.iter().filter(|verdict| !verdict.passed) {
        eprintln!(
            "oracle failure [{}] {}: {}",
            verdict.layer.as_str(),
            verdict.case_id,
            verdict.detail
        );
    }

    // 3. Registration prerequisites.
    let registration_errors =
        runtime_registration::validate_prerequisites(&context.registered_specifications);
    println!(
        "registration prerequisite errors: {}",
        registration_errors.len()
    );
    for error in &registration_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }
    let demand = runtime_drafts::journal_numbering_demand();
    println!(
        "computed journal demand: {} (envelope {} + cases {} + payload fields {})",
        demand.total, demand.envelope_field_nos, demand.event_case_nos, demand.payload_field_nos
    );
    println!(
        "computed plan demand: {} records",
        runtime_registration::plan_record_count()
    );

    // 4. Committed projections stay byte-identical to the embedded data.
    let closure_path =
        root.join("docs/implementation/drafts/runtime-plan-journal/field-closure.draft.json");
    let request_path = root
        .join("docs/implementation/drafts/runtime-plan-journal/registration-request.draft.json");
    let closure_ok = matches!(
        std::fs::read_to_string(&closure_path),
        Ok(text) if text == runtime_closure::field_closure_json()
    );
    let request_ok = matches!(
        std::fs::read_to_string(&request_path),
        Ok(text) if text == runtime_registration::registration_request_json()
    );
    if !closure_ok {
        eprintln!("error [projection]: field-closure.draft.json drift (regenerate via export)");
    }
    if !request_ok {
        eprintln!("error [projection]: registration-request.draft.json drift");
    }

    // 5. P10 gate stays fail-closed; field closure is not registration.
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());

    let success = closure_errors.is_empty()
        && registration_errors.is_empty()
        && stats.failed == 0
        && closure_ok
        && request_ok
        && readiness.aggregate == MaturityLevel::ReleaseBlocked;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_field_closure() -> ExitCode {
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "closure".to_string());
    match kind.as_str() {
        "closure" => print!("{}", runtime_closure::field_closure_json()),
        "registration" => print!("{}", runtime_registration::registration_request_json()),
        other => {
            eprintln!("unknown field-closure export {other:?}; expected closure|registration");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn canonical_material_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. C10/C11 preflight and participation matrix.
    let preflight_errors = af_spec::runtime_preflight::validate_preflight();
    println!("preflight validation errors: {}", preflight_errors.len());
    for error in &preflight_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }
    let participation = af_spec::runtime_preflight::participation_counts();
    for (axis, (included, excluded, undecided)) in &participation {
        println!("  {axis}: included={included} excluded={excluded} undecided={undecided}");
    }

    // 2. Normative decisions and dependency DAG.
    let decision_errors = af_spec::runtime_decisions::validate_decisions();
    println!("decision dossier errors: {}", decision_errors.len());
    for error in &decision_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }
    println!(
        "normative decisions: {} (ratified: 0)",
        af_spec::runtime_decisions::NORMATIVE_DECISIONS.len()
    );

    // 3. Independent cross-implementation draft oracle.
    let oracle = match af_spec::runtime_preflight::run_draft_encoding_oracle(&root) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "draft encoding oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
        eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
    }

    // 4. Committed projections stay byte-identical to the embedded data.
    let dir = root.join("docs/implementation/drafts/runtime-canonical-material");
    let preflight_ok = matches!(
        std::fs::read_to_string(dir.join("preflight.draft.json")),
        Ok(text) if text == af_spec::runtime_preflight::preflight_json()
    );
    let decisions_ok = matches!(
        std::fs::read_to_string(dir.join("normative-decisions.draft.json")),
        Ok(text) if text == af_spec::runtime_decisions::decisions_json()
    );
    if !preflight_ok {
        eprintln!("error [projection]: preflight.draft.json drift");
    }
    if !decisions_ok {
        eprintln!("error [projection]: normative-decisions.draft.json drift");
    }

    // 5. Experimental success never changes the P10 release verdict.
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());

    let success = preflight_errors.is_empty()
        && decision_errors.is_empty()
        && failed == 0
        && preflight_ok
        && decisions_ok
        && readiness.aggregate == MaturityLevel::ReleaseBlocked;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_canonical_material() -> ExitCode {
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "preflight".to_string());
    match kind.as_str() {
        "preflight" => print!("{}", af_spec::runtime_preflight::preflight_json()),
        "decisions" => print!("{}", af_spec::runtime_decisions::decisions_json()),
        other => {
            eprintln!("unknown canonical-material export {other:?}; expected preflight|decisions");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn decision_review_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. Adjudication inventory, comparisons, gates, packets, graph.
    let adjudication_errors = af_spec::runtime_adjudication::validate_adjudication(&context);
    println!(
        "adjudication validation errors: {}",
        adjudication_errors.len()
    );
    for error in &adjudication_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }
    println!(
        "adjudication candidates: {}; comparisons: {}; approval packets: {}",
        af_spec::runtime_adjudication::ADJUDICATION_CANDIDATES.len(),
        af_spec::runtime_adjudication::comparisons().len(),
        af_spec::runtime_adjudication::APPROVAL_PACKETS.len()
    );

    // 2. Independent decision-review oracle (Python-generated corpus).
    let oracle = match af_spec::runtime_adjudication::run_decision_review_oracle(&root) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "decision-review oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
        eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
    }

    // 3. Release/publish gates stay closed (ADV-015).
    if let Err(error) = af_spec::runtime_adjudication::verify_release_gate(&root, &context) {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
        return ExitCode::FAILURE;
    }
    println!("release gate: closed (P10 RELEASE_BLOCKED; P3 blockers present)");

    // 4. Committed projections stay byte-identical to the embedded data.
    let dir = root.join("docs/implementation/drafts/runtime-decision-review");
    let comparison_ok = matches!(
        std::fs::read_to_string(dir.join("candidate-comparison.draft.json")),
        Ok(text) if text == af_spec::runtime_adjudication::comparison_json(&context)
    );
    let packets_ok = matches!(
        std::fs::read_to_string(dir.join("approval-packets.draft.json")),
        Ok(text) if text == af_spec::runtime_adjudication::packets_json()
    );
    let dependency_ok = matches!(
        std::fs::read_to_string(dir.join("approval-dependency.draft.json")),
        Ok(text) if text == af_spec::runtime_adjudication::dependency_json()
    );
    if !comparison_ok {
        eprintln!("error [projection]: candidate-comparison.draft.json drift");
    }
    if !packets_ok {
        eprintln!("error [projection]: approval-packets.draft.json drift");
    }
    if !dependency_ok {
        eprintln!("error [projection]: approval-dependency.draft.json drift");
    }

    // 5. Ratification stays impossible inside this repository: the dossier
    //    has no RATIFIED state reachable (ADV-004), and every projection
    //    reports ratified_decisions/ratified_packets = 0.
    let comparison = af_spec::runtime_adjudication::comparison_json(&context);
    if !comparison.contains("\"ratified_decisions\": 0") {
        eprintln!("error [ratification]: comparison projection lost the zero-ratified invariant");
        return ExitCode::FAILURE;
    }

    let success = adjudication_errors.is_empty()
        && failed == 0
        && comparison_ok
        && packets_ok
        && dependency_ok;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_decision_review() -> ExitCode {
    let root = repo_root();
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "comparison".to_string());
    match kind.as_str() {
        "comparison" => {
            let context = match ValidationContext::repo(&root) {
                Ok(context) => context,
                Err(error) => {
                    eprintln!("error [context]: {error}");
                    return ExitCode::FAILURE;
                }
            };
            print!(
                "{}",
                af_spec::runtime_adjudication::comparison_json(&context)
            );
        }
        "packets" => print!("{}", af_spec::runtime_adjudication::packets_json()),
        "dependency" => print!("{}", af_spec::runtime_adjudication::dependency_json()),
        "counterexamples" => {
            let path = root.join(
                "docs/implementation/drafts/runtime-decision-review/decision-counterexamples.draft.json",
            );
            match std::fs::read_to_string(&path) {
                Ok(text) => print!("{text}"),
                Err(error) => {
                    eprintln!("error [counterexamples]: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!(
                "unknown decision-review export {other:?}; expected comparison|packets|dependency|counterexamples"
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn schema_closure_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. SCV validation over the new P15 modules.
    let scv_errors = af_spec::runtime_schema_closure::validate_schema_closure(&root, &context);
    println!("schema-closure validation errors: {}", scv_errors.len());
    for error in &scv_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    // 2. Independent schema-closure oracle (Python-generated corpus).
    let oracle = match af_spec::runtime_schema_closure::run_schema_closure_oracle(&root) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "schema-closure oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
        eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
    }

    // 3. Committed projections stay byte-identical to the embedded exports.
    let dir = root.join("docs/implementation/drafts/runtime-schema-closure");
    let plan_ok = matches!(
        std::fs::read_to_string(dir.join("plan-candidate-schema.draft.json")),
        Ok(text) if text == af_spec::runtime_schema_closure::plan_candidate_json()
    );
    let duplicate_ok = matches!(
        std::fs::read_to_string(dir.join("duplicate-edge-policy.draft.json")),
        Ok(text) if text == af_spec::runtime_schema_closure::duplicate_edge_json()
    );
    let envelope_ok = matches!(
        std::fs::read_to_string(dir.join("envelope-dual-type.draft.json")),
        Ok(text) if text == af_spec::runtime_schema_closure::envelope_matrix_json()
    );
    let version_ok = matches!(
        std::fs::read_to_string(dir.join("version-scope.draft.json")),
        Ok(text) if text == af_spec::runtime_version_scope::version_scope_json()
    );
    let packets_ok = matches!(
        std::fs::read_to_string(dir.join("approval-packets-p15.draft.json")),
        Ok(text) if text == af_spec::runtime_approval_evidence::approval_packets_p15_json()
    );
    for (name, ok) in [
        ("plan-candidate-schema", plan_ok),
        ("duplicate-edge-policy", duplicate_ok),
        ("envelope-dual-type", envelope_ok),
        ("version-scope", version_ok),
        ("approval-packets-p15", packets_ok),
    ] {
        if !ok {
            eprintln!("error [projection]: {name}.draft.json drift");
        }
    }

    // 4. Release gate stays closed (SCV-014 is also checked inside validate).
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "schema closure cannot allocate machine registration"
    );

    let success = scv_errors.is_empty()
        && failed == 0
        && plan_ok
        && duplicate_ok
        && envelope_ok
        && version_ok
        && packets_ok
        && readiness.aggregate == MaturityLevel::ReleaseBlocked;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_schema_closure() -> ExitCode {
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "plan".to_string());
    match kind.as_str() {
        "plan" => print!("{}", af_spec::runtime_schema_closure::plan_candidate_json()),
        "duplicate-edge" => print!("{}", af_spec::runtime_schema_closure::duplicate_edge_json()),
        "envelope" => print!(
            "{}",
            af_spec::runtime_schema_closure::envelope_matrix_json()
        ),
        "version" => print!("{}", af_spec::runtime_version_scope::version_scope_json()),
        "packets" => print!(
            "{}",
            af_spec::runtime_approval_evidence::approval_packets_p15_json()
        ),
        "counterexamples" => {
            let root = repo_root();
            let path = root.join(
                "docs/implementation/drafts/runtime-schema-closure/schema-closure-oracle.json",
            );
            match std::fs::read_to_string(&path) {
                Ok(text) => print!("{text}"),
                Err(error) => {
                    eprintln!("error [counterexamples]: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!(
                "unknown schema-closure export {other:?}; expected plan|duplicate-edge|envelope|version|packets|counterexamples"
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn contract_alignment_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. ACV validation over the P16 modules.
    let acv_errors =
        af_spec::runtime_contract_alignment::validate_contract_alignment(&root, &context);
    println!("contract-alignment validation errors: {}", acv_errors.len());
    for error in &acv_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    // 2. Independent contract-alignment oracle (Python corpus).
    let oracle = match af_spec::runtime_contract_alignment::run_contract_alignment_oracle(&root) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "contract-alignment oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
        eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
    }

    // 3. Committed projections stay byte-identical to embedded exports.
    let dir = root.join("docs/implementation/drafts/runtime-contract-alignment");
    let normalization_ok = matches!(
        std::fs::read_to_string(dir.join("duplicate-normalization.draft.json")),
        Ok(text) if text == af_spec::runtime_contract_alignment::duplicate_normalization_json()
    );
    let propagation_ok = matches!(
        std::fs::read_to_string(dir.join("digest-propagation.draft.json")),
        Ok(text) if text == af_spec::runtime_contract_alignment::digest_propagation_json()
    );
    let eventkey_ok = matches!(
        std::fs::read_to_string(dir.join("event-key-boundary.draft.json")),
        Ok(text) if text == af_spec::runtime_contract_alignment::event_key_boundary_json()
    );
    let alignment_ok = matches!(
        std::fs::read_to_string(dir.join("contract-alignment.draft.json")),
        Ok(text) if text == af_spec::runtime_contract_alignment::contract_alignment_json()
    );
    let replay_ok = matches!(
        std::fs::read_to_string(dir.join("replay-safety.draft.json")),
        Ok(text) if text == af_spec::runtime_version_replay::version_replay_json()
    );
    for (name, ok) in [
        ("duplicate-normalization", normalization_ok),
        ("digest-propagation", propagation_ok),
        ("event-key-boundary", eventkey_ok),
        ("contract-alignment", alignment_ok),
        ("replay-safety", replay_ok),
    ] {
        if !ok {
            eprintln!("error [projection]: {name}.draft.json drift");
        }
    }

    // 4. Release gate stays closed.
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "contract alignment cannot allocate machine registration"
    );

    let success = acv_errors.is_empty()
        && failed == 0
        && normalization_ok
        && propagation_ok
        && eventkey_ok
        && alignment_ok
        && replay_ok
        && readiness.aggregate == MaturityLevel::ReleaseBlocked;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_contract_alignment() -> ExitCode {
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "normalization".to_string());
    match kind.as_str() {
        "duplicate-normalization" => print!(
            "{}",
            af_spec::runtime_contract_alignment::duplicate_normalization_json()
        ),
        "digest-propagation" => print!(
            "{}",
            af_spec::runtime_contract_alignment::digest_propagation_json()
        ),
        "event-key-boundary" => print!(
            "{}",
            af_spec::runtime_contract_alignment::event_key_boundary_json()
        ),
        "replay-safety" => print!("{}", af_spec::runtime_version_replay::version_replay_json()),
        "approval-evidence" | "version-binding" => print!(
            "{}",
            af_spec::runtime_contract_alignment::contract_alignment_json()
        ),
        "counterexamples" => {
            let root = repo_root();
            let path = root.join(
                "docs/implementation/drafts/runtime-contract-alignment/contract-alignment-oracle.json",
            );
            match std::fs::read_to_string(&path) {
                Ok(text) => print!("{text}"),
                Err(error) => {
                    eprintln!("error [counterexamples]: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!(
                "unknown contract-alignment export {other:?}; expected duplicate-normalization|digest-propagation|event-key-boundary|replay-safety|approval-evidence|counterexamples"
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// P17 lockgraph/version preflight gate
// ---------------------------------------------------------------------------

fn lockgraph_preflight_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. LEV validation over the P17 modules.
    let lev_errors = af_spec::runtime_version_wire_binding::validate_lockgraph_preflight();
    println!(
        "lockgraph-version-preflight validation errors: {}",
        lev_errors.len()
    );
    for error in &lev_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    // 2. Independent preflight oracle (Python corpus, 55 cases).
    let oracle = match af_spec::runtime_version_wire_binding::run_lockgraph_preflight_oracle(&root)
    {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "lockgraph-version-preflight oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
        eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
    }

    // 3. Committed projections stay byte-identical to embedded exports.
    let dir = root.join("docs/implementation/drafts/runtime-lockgraph-preflight");
    let checks: [(&str, bool); 7] = [
        (
            "entry-surfaces",
            matches!(
                std::fs::read_to_string(dir.join("entry-surfaces.draft.json")),
                Ok(text) if text == af_spec::runtime_lockgraph_entry_audit::entry_surfaces_json()
            ),
        ),
        (
            "edge-identity",
            matches!(
                std::fs::read_to_string(dir.join("edge-identity.draft.json")),
                Ok(text) if text == af_spec::runtime_lockgraph_entry_audit::edge_identity_json()
            ),
        ),
        (
            "patch-impact",
            matches!(
                std::fs::read_to_string(dir.join("patch-impact.draft.json")),
                Ok(text) if text == af_spec::runtime_contract_preflight::patch_impact_json()
            ),
        ),
        (
            "version-wire-binding",
            matches!(
                std::fs::read_to_string(dir.join("version-wire-binding.draft.json")),
                Ok(text) if text == af_spec::runtime_version_wire_binding::version_wire_binding_json()
            ),
        ),
        (
            "baseline-replay",
            matches!(
                std::fs::read_to_string(dir.join("baseline-replay.draft.json")),
                Ok(text) if text == af_spec::runtime_version_wire_binding::baseline_replay_json()
            ),
        ),
        (
            "eventkey-review",
            matches!(
                std::fs::read_to_string(dir.join("eventkey-review.draft.json")),
                Ok(text) if text == af_spec::runtime_version_wire_binding::eventkey_review_json()
            ),
        ),
        (
            "approval-evidence",
            matches!(
                std::fs::read_to_string(dir.join("approval-evidence-p17.draft.json")),
                Ok(text) if text == af_spec::runtime_version_wire_binding::approval_evidence_p17_json()
            ),
        ),
    ];
    for (name, ok) in &checks {
        if !ok {
            eprintln!("error [projection]: {name}.draft.json drift");
        }
    }

    // 4. Release gate stays closed.
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "lockgraph preflight cannot allocate machine registration"
    );

    let projections_ok = checks.iter().all(|(_, ok)| *ok);
    let success = lev_errors.is_empty()
        && failed == 0
        && projections_ok
        && readiness.aggregate == MaturityLevel::ReleaseBlocked;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_lockgraph_preflight() -> ExitCode {
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "entry-surfaces".to_string());
    match kind.as_str() {
        "entry-surfaces" => print!(
            "{}",
            af_spec::runtime_lockgraph_entry_audit::entry_surfaces_json()
        ),
        "edge-identity" => print!(
            "{}",
            af_spec::runtime_lockgraph_entry_audit::edge_identity_json()
        ),
        "patch-impact" => print!(
            "{}",
            af_spec::runtime_contract_preflight::patch_impact_json()
        ),
        "version-wire-binding" => print!(
            "{}",
            af_spec::runtime_version_wire_binding::version_wire_binding_json()
        ),
        "baseline-replay" => print!(
            "{}",
            af_spec::runtime_version_wire_binding::baseline_replay_json()
        ),
        "eventkey-review" => print!(
            "{}",
            af_spec::runtime_version_wire_binding::eventkey_review_json()
        ),
        "approval-evidence" => print!(
            "{}",
            af_spec::runtime_version_wire_binding::approval_evidence_p17_json()
        ),
        "counterexamples" => {
            let root = repo_root();
            let path = root.join(
                "docs/implementation/drafts/runtime-lockgraph-preflight/lockgraph-preflight-oracle.json",
            );
            match std::fs::read_to_string(&path) {
                Ok(text) => print!("{text}"),
                Err(error) => {
                    eprintln!("error [counterexamples]: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!(
                "unknown lockgraph-version-preflight export {other:?}; expected entry-surfaces|edge-identity|patch-impact|version-wire-binding|baseline-replay|eventkey-review|approval-evidence|counterexamples"
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// P18 audit / incident / security evidence gate
// ---------------------------------------------------------------------------

fn audit_evidence_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. Structural validation over the audit model (AUV family).
    let model_errors = af_spec::runtime_audit_evidence::validate_audit_evidence();
    println!(
        "audit-evidence model validation errors: {}",
        model_errors.len()
    );
    for error in &model_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    // 2. Independent audit oracle (Python corpus).
    let oracle = match af_spec::runtime_audit_evidence::run_audit_integrity_oracle(&root) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "audit-evidence oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
        eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
    }

    // 3. Committed projections stay byte-identical to embedded exports.
    let dir = root.join("docs/implementation/drafts/runtime-audit-evidence");
    let checks: [(&str, bool); 8] = [
        (
            "evidence-inventory",
            matches!(
                std::fs::read_to_string(dir.join("evidence-inventory.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_evidence::evidence_inventory_json()
            ),
        ),
        (
            "audit-stream",
            matches!(
                std::fs::read_to_string(dir.join("audit-stream.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_evidence::audit_stream_json()
            ),
        ),
        (
            "integrity-chain",
            matches!(
                std::fs::read_to_string(dir.join("integrity-chain.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_evidence::integrity_chain_json()
            ),
        ),
        (
            "segment-seal",
            matches!(
                std::fs::read_to_string(dir.join("segment-seal.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_evidence::segment_seal_json()
            ),
        ),
        (
            "recorder-gates",
            matches!(
                std::fs::read_to_string(dir.join("recorder-gates.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_evidence::recorder_gates_json()
            ),
        ),
        (
            "incident-taxonomy",
            matches!(
                std::fs::read_to_string(dir.join("incident-taxonomy.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_evidence::incident_taxonomy_json()
            ),
        ),
        (
            "repair-retention",
            matches!(
                std::fs::read_to_string(dir.join("repair-retention.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_evidence::repair_retention_json()
            ),
        ),
        (
            "approval-readiness",
            matches!(
                std::fs::read_to_string(dir.join("approval-readiness.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_evidence::approval_readiness_json()
            ),
        ),
    ];
    for (name, ok) in &checks {
        if !ok {
            eprintln!("error [projection]: {name}.draft.json drift");
        }
    }

    // 4. Release gate stays closed.
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "audit evidence cannot allocate machine registration"
    );

    let projections_ok = checks.iter().all(|(_, ok)| *ok);
    let success = model_errors.is_empty()
        && failed == 0
        && projections_ok
        && readiness.aggregate == MaturityLevel::ReleaseBlocked;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_audit_evidence() -> ExitCode {
    use af_spec::runtime_audit_evidence as audit;
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "evidence-inventory".to_string());
    match kind.as_str() {
        "evidence-inventory" => print!("{}", audit::evidence_inventory_json()),
        "audit-stream" => print!("{}", audit::audit_stream_json()),
        "integrity-chain" => print!("{}", audit::integrity_chain_json()),
        "segment-seal" => print!("{}", audit::segment_seal_json()),
        "recorder-gates" => print!("{}", audit::recorder_gates_json()),
        "incident-taxonomy" => print!("{}", audit::incident_taxonomy_json()),
        "repair-retention" => print!("{}", audit::repair_retention_json()),
        "approval-readiness" => print!("{}", audit::approval_readiness_json()),
        "counterexamples" => {
            let root = repo_root();
            let path = root.join(
                "docs/implementation/drafts/runtime-audit-evidence/audit-integrity-oracle.json",
            );
            match std::fs::read_to_string(&path) {
                Ok(text) => print!("{text}"),
                Err(error) => {
                    eprintln!("error [counterexamples]: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!(
                "unknown audit-evidence export {other:?}; expected evidence-inventory|audit-stream|integrity-chain|segment-seal|recorder-gates|incident-taxonomy|repair-retention|approval-readiness|counterexamples"
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// P19 audit authority hardening gate
// ---------------------------------------------------------------------------

fn audit_hardening_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. Structural hardening validation (AHV family).
    let model_errors = af_spec::runtime_audit_hardening::validate_audit_hardening();
    println!(
        "audit-hardening model validation errors: {}",
        model_errors.len()
    );
    for error in &model_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    // 2. Independent hardening oracle.
    let oracle = match af_spec::runtime_audit_hardening::run_audit_hardening_oracle(&root) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "audit-hardening oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
        eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
    }

    // 3. Committed projections stay byte-identical to embedded exports.
    let dir = root.join("docs/implementation/drafts/runtime-audit-hardening");
    let checks: [(&str, bool); 8] = [
        (
            "api-surface",
            matches!(
                std::fs::read_to_string(dir.join("api-surface.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_hardening::api_surface_json()
            ),
        ),
        (
            "evidence-resolution",
            matches!(
                std::fs::read_to_string(dir.join("evidence-resolution.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_hardening::evidence_resolution_json()
            ),
        ),
        (
            "action-state-machine",
            matches!(
                std::fs::read_to_string(dir.join("action-state-machine.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_hardening::action_state_machine_json()
            ),
        ),
        (
            "crash-safety",
            matches!(
                std::fs::read_to_string(dir.join("crash-safety.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_hardening::crash_safety_json()
            ),
        ),
        (
            "trusted-head",
            matches!(
                std::fs::read_to_string(dir.join("trusted-head.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_hardening::trusted_head_json()
            ),
        ),
        (
            "authority-hardening",
            matches!(
                std::fs::read_to_string(dir.join("authority-hardening.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_hardening::authority_hardening_json()
            ),
        ),
        (
            "incident-boundary",
            matches!(
                std::fs::read_to_string(dir.join("incident-boundary.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_hardening::incident_boundary_json()
            ),
        ),
        (
            "approval-readiness",
            matches!(
                std::fs::read_to_string(dir.join("approval-readiness.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_hardening::approval_readiness_json()
            ),
        ),
    ];
    for (name, ok) in &checks {
        if !ok {
            eprintln!("error [projection]: {name}.draft.json drift");
        }
    }

    // 4. Release gate stays closed.
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "hardening cannot allocate machine registration"
    );

    let projections_ok = checks.iter().all(|(_, ok)| *ok);
    let success = model_errors.is_empty()
        && failed == 0
        && projections_ok
        && readiness.aggregate == MaturityLevel::ReleaseBlocked;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_audit_hardening() -> ExitCode {
    use af_spec::runtime_audit_hardening as hardening;
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "api-surface".to_string());
    match kind.as_str() {
        "api-surface" => print!("{}", hardening::api_surface_json()),
        "evidence-resolution" => print!("{}", hardening::evidence_resolution_json()),
        "action-state-machine" => print!("{}", hardening::action_state_machine_json()),
        "crash-safety" => print!("{}", hardening::crash_safety_json()),
        "trusted-head" => print!("{}", hardening::trusted_head_json()),
        "authority-hardening" => print!("{}", hardening::authority_hardening_json()),
        "incident-boundary" => print!("{}", hardening::incident_boundary_json()),
        "approval-readiness" => print!("{}", hardening::approval_readiness_json()),
        "counterexamples" => {
            let root = repo_root();
            let path = root.join(
                "docs/implementation/drafts/runtime-audit-hardening/audit-hardening-oracle.json",
            );
            match std::fs::read_to_string(&path) {
                Ok(text) => print!("{text}"),
                Err(error) => {
                    eprintln!("error [counterexamples]: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!(
                "unknown audit-hardening export {other:?}; expected api-surface|evidence-resolution|action-state-machine|crash-safety|trusted-head|authority-hardening|incident-boundary|approval-readiness|counterexamples"
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// P20 authority proof binding gate
// ---------------------------------------------------------------------------

fn audit_proof_binding_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };

    // 1. Structural proof-binding validation (PBV family).
    let model_errors = af_spec::runtime_audit_proof_binding::validate_audit_proof_binding();
    println!(
        "audit-proof-binding model validation errors: {}",
        model_errors.len()
    );
    for error in &model_errors {
        eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
    }

    // 2. Independent proof-binding oracle.
    let oracle = match af_spec::runtime_audit_proof_binding::run_audit_proof_binding_oracle(&root) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            eprintln!("error {} [{}]: {error:?}", error.code(), error.kind());
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "audit-proof-binding oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
        eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
    }

    // 3. Committed projections stay byte-identical to embedded exports.
    let dir = root.join("docs/implementation/drafts/runtime-audit-proof-binding");
    let checks: [(&str, bool); 8] = [
        (
            "authority-proof",
            matches!(
                std::fs::read_to_string(dir.join("authority-proof.draft.json")),
                Ok(text) if text
                    == af_spec::runtime_audit_proof_binding::authority_proof_json()
            ),
        ),
        (
            "evidence-context",
            matches!(
                std::fs::read_to_string(dir.join("evidence-context.draft.json")),
                Ok(text) if text
                    == af_spec::runtime_audit_proof_binding::evidence_context_json()
            ),
        ),
        (
            "commit-witness",
            matches!(
                std::fs::read_to_string(dir.join("commit-witness.draft.json")),
                Ok(text) if text
                    == af_spec::runtime_audit_proof_binding::commit_witness_json()
            ),
        ),
        (
            "action-gate",
            matches!(
                std::fs::read_to_string(dir.join("action-gate.draft.json")),
                Ok(text) if text == af_spec::runtime_audit_proof_binding::action_gate_json()
            ),
        ),
        (
            "crash-recovery",
            matches!(
                std::fs::read_to_string(dir.join("crash-recovery.draft.json")),
                Ok(text) if text
                    == af_spec::runtime_audit_proof_binding::crash_recovery_json()
            ),
        ),
        (
            "trust-boundary",
            matches!(
                std::fs::read_to_string(dir.join("trust-boundary.draft.json")),
                Ok(text) if text
                    == af_spec::runtime_audit_proof_binding::trust_boundary_json()
            ),
        ),
        (
            "cross-plane-proof",
            matches!(
                std::fs::read_to_string(dir.join("cross-plane-proof.draft.json")),
                Ok(text) if text
                    == af_spec::runtime_audit_proof_binding::cross_plane_proof_json()
            ),
        ),
        (
            "approval-readiness",
            matches!(
                std::fs::read_to_string(dir.join("approval-readiness.draft.json")),
                Ok(text) if text
                    == af_spec::runtime_audit_proof_binding::approval_readiness_json()
            ),
        ),
    ];
    for (name, ok) in &checks {
        if !ok {
            eprintln!("error [projection]: {name}.draft.json drift");
        }
    }

    // 4. Release gate stays closed.
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "proof binding cannot allocate machine registration"
    );

    let projections_ok = checks.iter().all(|(_, ok)| *ok);
    let success = model_errors.is_empty()
        && failed == 0
        && projections_ok
        && readiness.aggregate == MaturityLevel::ReleaseBlocked;
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export_audit_proof_binding() -> ExitCode {
    use af_spec::runtime_audit_proof_binding as binding;
    let kind = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "authority-proof".to_string());
    match kind.as_str() {
        "authority-proof" => print!("{}", binding::authority_proof_json()),
        "evidence-context" => print!("{}", binding::evidence_context_json()),
        "commit-witness" => print!("{}", binding::commit_witness_json()),
        "action-gate" => print!("{}", binding::action_gate_json()),
        "crash-recovery" => print!("{}", binding::crash_recovery_json()),
        "trust-boundary" => print!("{}", binding::trust_boundary_json()),
        "cross-plane-proof" => print!("{}", binding::cross_plane_proof_json()),
        "approval-readiness" => print!("{}", binding::approval_readiness_json()),
        "counterexamples" => {
            let root = repo_root();
            let path = root.join(
                "docs/implementation/drafts/runtime-audit-proof-binding/audit-proof-binding-oracle.json",
            );
            match std::fs::read_to_string(&path) {
                Ok(text) => print!("{text}"),
                Err(error) => {
                    eprintln!("error [counterexamples]: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!(
                "unknown audit-proof-binding export {other:?}; expected authority-proof|evidence-context|commit-witness|action-gate|crash-recovery|trust-boundary|cross-plane-proof|approval-readiness|counterexamples"
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// P21 mandatory security gate (thirteenth gate)
// ---------------------------------------------------------------------------

fn mandatory_security_gate_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };
    let model_errors = af_spec::runtime_mandatory_security_gate::validate_mandatory_security_gate();
    println!(
        "mandatory-security-gate model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_mandatory_security_gate::run_mandatory_security_gate_oracle(&root) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "mandatory-security-gate oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let checks: [(&str, bool); 8] = [
        (
            "entry-surfaces",
            std::fs::read_to_string(
                root.join("docs/implementation/drafts/runtime-mandatory-security-gate/entry-surfaces.draft.json"),
            )
            .is_ok_and(|text| {
                text == af_spec::runtime_mandatory_security_gate::entry_surfaces_json()
            }),
        ),
        (
            "legacy-migration",
            std::fs::read_to_string(
                root.join("docs/implementation/drafts/runtime-mandatory-security-gate/legacy-migration.draft.json"),
            )
            .is_ok_and(|text| {
                text == af_spec::runtime_mandatory_security_gate::legacy_migration_json()
            }),
        ),
        (
            "precommit-binding",
            std::fs::read_to_string(
                root.join("docs/implementation/drafts/runtime-mandatory-security-gate/precommit-binding.draft.json"),
            )
            .is_ok_and(|text| {
                text == af_spec::runtime_mandatory_security_gate::precommit_binding_json()
            }),
        ),
        (
            "admission-protocol",
            std::fs::read_to_string(
                root.join("docs/implementation/drafts/runtime-mandatory-security-gate/admission-protocol.draft.json"),
            )
            .is_ok_and(|text| {
                text == af_spec::runtime_mandatory_security_gate::admission_protocol_json()
            }),
        ),
        (
            "crash-atomicity",
            std::fs::read_to_string(
                root.join("docs/implementation/drafts/runtime-mandatory-security-gate/crash-atomicity.draft.json"),
            )
            .is_ok_and(|text| {
                text == af_spec::runtime_mandatory_security_gate::crash_atomicity_json()
            }),
        ),
        (
            "durable-contract",
            std::fs::read_to_string(
                root.join("docs/implementation/drafts/runtime-mandatory-security-gate/durable-contract.draft.json"),
            )
            .is_ok_and(|text| {
                text == af_spec::runtime_mandatory_security_gate::durable_contract_json()
            }),
        ),
        (
            "cross-plane-enforcement",
            std::fs::read_to_string(
                root.join("docs/implementation/drafts/runtime-mandatory-security-gate/cross-plane-enforcement.draft.json"),
            )
            .is_ok_and(|text| {
                text == af_spec::runtime_mandatory_security_gate::cross_plane_enforcement_json()
            }),
        ),
        (
            "approval-readiness",
            std::fs::read_to_string(
                root.join("docs/implementation/drafts/runtime-mandatory-security-gate/approval-readiness.draft.json"),
            )
            .is_ok_and(|text| {
                text == af_spec::runtime_mandatory_security_gate::approval_readiness_json()
            }),
        ),
    ];
    for (name, ok) in &checks {
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "mandatory gate cannot allocate machine registration"
    );
    if readiness.aggregate != MaturityLevel::ReleaseBlocked {
        eprintln!("error [readiness]: readiness changed outside the mandatory gate");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_mandatory_security_gate() -> ExitCode {
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "entry-surfaces" => af_spec::runtime_mandatory_security_gate::entry_surfaces_json(),
        "legacy-migration" => af_spec::runtime_mandatory_security_gate::legacy_migration_json(),
        "precommit-binding" => af_spec::runtime_mandatory_security_gate::precommit_binding_json(),
        "admission-protocol" => af_spec::runtime_mandatory_security_gate::admission_protocol_json(),
        "crash-atomicity" => af_spec::runtime_mandatory_security_gate::crash_atomicity_json(),
        "durable-contract" => af_spec::runtime_mandatory_security_gate::durable_contract_json(),
        "cross-plane-enforcement" => {
            af_spec::runtime_mandatory_security_gate::cross_plane_enforcement_json()
        }
        "approval-readiness" => af_spec::runtime_mandatory_security_gate::approval_readiness_json(),
        other => {
            eprintln!(
                "unknown mandatory-security-gate export {other:?}; expected entry-surfaces|legacy-migration|precommit-binding|admission-protocol|crash-atomicity|durable-contract|cross-plane-enforcement|approval-readiness"
            );
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// P22 commitment/permit closure (fourteenth gate)
// ---------------------------------------------------------------------------

type ClosureProjectionFn = fn() -> String;

fn commitment_permit_closure_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };
    let model_errors =
        af_spec::runtime_commitment_permit_closure::validate_commitment_permit_closure();
    println!(
        "commitment-permit-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_commitment_permit_closure::run_commitment_permit_closure_oracle(
            &root,
        ) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "commitment-permit-closure oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-commitment-permit-closure");
    let checks: [(&str, ClosureProjectionFn); 8] = [
        (
            "commitment-integrity",
            af_spec::runtime_commitment_permit_closure::commitment_integrity_json,
        ),
        (
            "commitment-compatibility",
            af_spec::runtime_commitment_permit_closure::commitment_compatibility_json,
        ),
        (
            "permit-consumption",
            af_spec::runtime_commitment_permit_closure::permit_consumption_json,
        ),
        (
            "legacy-authority",
            af_spec::runtime_commitment_permit_closure::legacy_authority_json,
        ),
        (
            "recovery-classification",
            af_spec::runtime_commitment_permit_closure::recovery_classification_json,
        ),
        (
            "durable-candidates",
            af_spec::runtime_commitment_permit_closure::durable_candidates_json,
        ),
        (
            "security-threats",
            af_spec::runtime_commitment_permit_closure::security_threats_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_commitment_permit_closure::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "closure gate cannot allocate machine registration"
    );
    if readiness.aggregate != MaturityLevel::ReleaseBlocked {
        eprintln!("error [readiness]: readiness changed outside the closure gate");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_commitment_permit_closure() -> ExitCode {
    use af_spec::runtime_commitment_permit_closure as cpc;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "commitment-integrity" => cpc::commitment_integrity_json(),
        "commitment-compatibility" => cpc::commitment_compatibility_json(),
        "permit-consumption" => cpc::permit_consumption_json(),
        "legacy-authority" => cpc::legacy_authority_json(),
        "recovery-classification" => cpc::recovery_classification_json(),
        "durable-candidates" => cpc::durable_candidates_json(),
        "security-threats" => cpc::security_threats_json(),
        "approval-readiness" => cpc::approval_readiness_json(),
        other => {
            eprintln!(
                "unknown commitment-permit-closure export {other:?}; expected commitment-integrity|commitment-compatibility|permit-consumption|legacy-authority|recovery-classification|durable-candidates|security-threats|approval-readiness"
            );
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// P23 store authority / durable decision (fifteenth gate)
// ---------------------------------------------------------------------------

type PreflightProjectionFn = fn() -> String;

fn store_authority_preflight_check() -> ExitCode {
    let root = repo_root();
    let context = match ValidationContext::repo(&root) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("error [context]: {error}");
            return ExitCode::FAILURE;
        }
    };
    let model_errors =
        af_spec::runtime_store_authority_preflight::validate_store_authority_preflight();
    println!(
        "store-authority-durable-preflight model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle = match af_spec::runtime_store_authority_preflight::run_store_authority_oracle(&root)
    {
        Ok(oracle) => oracle,
        Err(error) => {
            eprintln!("error {}: {}", error.code(), error);
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "store-authority-durable-preflight oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-store-authority-durable-preflight");
    let checks: [(&str, PreflightProjectionFn); 8] = [
        (
            "store-authority",
            af_spec::runtime_store_authority_preflight::store_authority_json,
        ),
        (
            "store-lifecycle",
            af_spec::runtime_store_authority_preflight::store_lifecycle_json,
        ),
        (
            "consumption-ownership",
            af_spec::runtime_store_authority_preflight::consumption_ownership_json,
        ),
        (
            "repair-authorization",
            af_spec::runtime_store_authority_preflight::repair_authorization_json,
        ),
        (
            "legal-hold-trust",
            af_spec::runtime_store_authority_preflight::legal_hold_trust_json,
        ),
        (
            "commitment-canonicalization",
            af_spec::runtime_store_authority_preflight::commitment_canonicalization_json,
        ),
        (
            "durable-decision",
            af_spec::runtime_store_authority_preflight::durable_decision_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_store_authority_preflight::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    let readiness = runtime_readiness::ReadinessSummary::evaluate(CONTRACT_INVENTORY, &context);
    println!("P10 readiness aggregate: {}", readiness.aggregate.as_str());
    assert_eq!(
        readiness.count(MaturityLevel::MachineRegistered),
        0,
        "preflight gate cannot allocate machine registration"
    );
    if readiness.aggregate != MaturityLevel::ReleaseBlocked {
        eprintln!("error [readiness]: readiness changed outside the preflight gate");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_store_authority_preflight() -> ExitCode {
    use af_spec::runtime_store_authority_preflight as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "store-authority" => p::store_authority_json(),
        "store-lifecycle" => p::store_lifecycle_json(),
        "consumption-ownership" => p::consumption_ownership_json(),
        "repair-authorization" => p::repair_authorization_json(),
        "legal-hold-trust" => p::legal_hold_trust_json(),
        "commitment-canonicalization" => p::commitment_canonicalization_json(),
        "durable-decision" => p::durable_decision_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown store-authority-durable-preflight export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type EnforcementProjectionFn = fn() -> String;

fn authority_enforcement_transaction_check() -> ExitCode {
    let root = repo_root();
    let model_errors =
        af_spec::runtime_authority_enforcement_transaction::validate_authority_enforcement_transaction();
    println!(
        "authority-enforcement-transaction model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_authority_enforcement_transaction::run_authority_enforcement_oracle(
            &root,
        ) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "authority-enforcement-transaction oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-authority-enforcement-transaction");
    let checks: [(&str, EnforcementProjectionFn); 8] = [
        (
            "store-enforcement",
            af_spec::runtime_authority_enforcement_transaction::store_enforcement_json,
        ),
        (
            "repair-issuer-provenance",
            af_spec::runtime_authority_enforcement_transaction::repair_issuer_provenance_json,
        ),
        (
            "commitment-compatibility",
            af_spec::runtime_authority_enforcement_transaction::commitment_compatibility_json,
        ),
        (
            "oracle-independence",
            af_spec::runtime_authority_enforcement_transaction::oracle_independence_json,
        ),
        (
            "transaction-model",
            af_spec::runtime_authority_enforcement_transaction::transaction_model_json,
        ),
        (
            "crash-recovery",
            af_spec::runtime_authority_enforcement_transaction::crash_recovery_json,
        ),
        (
            "db-dc-compatibility",
            af_spec::runtime_authority_enforcement_transaction::db_dc_compatibility_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_authority_enforcement_transaction::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn export_authority_enforcement_transaction() -> ExitCode {
    use af_spec::runtime_authority_enforcement_transaction as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "store-enforcement" => p::store_enforcement_json(),
        "repair-issuer-provenance" => p::repair_issuer_provenance_json(),
        "commitment-compatibility" => p::commitment_compatibility_json(),
        "oracle-independence" => p::oracle_independence_json(),
        "transaction-model" => p::transaction_model_json(),
        "crash-recovery" => p::crash_recovery_json(),
        "db-dc-compatibility" => p::db_dc_compatibility_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown authority-enforcement-transaction export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type FreshnessProjectionFn = fn() -> String;

fn authority_freshness_repair_transaction_check() -> ExitCode {
    let root = repo_root();
    let model_errors = af_spec::runtime_authority_freshness_repair_transaction::validate_authority_freshness_repair_transaction();
    println!(
        "authority-freshness-repair-transaction model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle = match af_spec::runtime_authority_freshness_repair_transaction::run_authority_freshness_oracle(
        &root,
    ) {
        Ok(oracle) => oracle,
        Err(error) => {
            eprintln!("error {}: {}", error.code(), error);
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "authority-freshness-repair-transaction oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir =
        root.join("docs/implementation/drafts/runtime-authority-freshness-repair-transaction");
    let checks: [(&str, FreshnessProjectionFn); 8] = [
        (
            "authority-freshness",
            af_spec::runtime_authority_freshness_repair_transaction::authority_freshness_json,
        ),
        (
            "commit-preconditions",
            af_spec::runtime_authority_freshness_repair_transaction::commit_preconditions_json,
        ),
        (
            "repair-transaction",
            af_spec::runtime_authority_freshness_repair_transaction::repair_transaction_json,
        ),
        (
            "repair-recovery",
            af_spec::runtime_authority_freshness_repair_transaction::repair_recovery_json,
        ),
        (
            "commitment-producer",
            af_spec::runtime_authority_freshness_repair_transaction::commitment_producer_json,
        ),
        (
            "transaction-recovery",
            af_spec::runtime_authority_freshness_repair_transaction::transaction_recovery_json,
        ),
        (
            "durable-prototype-preflight",
            af_spec::runtime_authority_freshness_repair_transaction::durable_prototype_preflight_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_authority_freshness_repair_transaction::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn export_authority_freshness_repair_transaction() -> ExitCode {
    use af_spec::runtime_authority_freshness_repair_transaction as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "authority-freshness" => p::authority_freshness_json(),
        "commit-preconditions" => p::commit_preconditions_json(),
        "repair-transaction" => p::repair_transaction_json(),
        "repair-recovery" => p::repair_recovery_json(),
        "commitment-producer" => p::commitment_producer_json(),
        "transaction-recovery" => p::transaction_recovery_json(),
        "durable-prototype-preflight" => p::durable_prototype_preflight_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown authority-freshness-repair-transaction export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type ExecutionClosureProjectionFn = fn() -> String;

fn execution_security_closure_check() -> ExitCode {
    let root = repo_root();
    let model_errors =
        af_spec::runtime_execution_security_closure::validate_execution_security_closure();
    println!(
        "execution-security-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_execution_security_closure::run_execution_closure_oracle(&root) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "execution-security-closure oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-execution-security-closure");
    let checks: [(&str, ExecutionClosureProjectionFn); 8] = [
        (
            "execution-entry-surfaces",
            af_spec::runtime_execution_security_closure::execution_entry_surfaces_json,
        ),
        (
            "mandatory-commit-freshness",
            af_spec::runtime_execution_security_closure::mandatory_commit_freshness_json,
        ),
        (
            "grant-policy-authority",
            af_spec::runtime_execution_security_closure::grant_policy_authority_json,
        ),
        (
            "repair-path-closure",
            af_spec::runtime_execution_security_closure::repair_path_closure_json,
        ),
        (
            "crash-recovery",
            af_spec::runtime_execution_security_closure::crash_recovery_json,
        ),
        (
            "canonical-commitment-enforcement",
            af_spec::runtime_execution_security_closure::canonical_commitment_enforcement_json,
        ),
        (
            "security-threats",
            af_spec::runtime_execution_security_closure::security_threats_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_execution_security_closure::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn export_execution_security_closure() -> ExitCode {
    use af_spec::runtime_execution_security_closure as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "execution-entry-surfaces" => p::execution_entry_surfaces_json(),
        "mandatory-commit-freshness" => p::mandatory_commit_freshness_json(),
        "grant-policy-authority" => p::grant_policy_authority_json(),
        "repair-path-closure" => p::repair_path_closure_json(),
        "crash-recovery" => p::crash_recovery_json(),
        "canonical-commitment-enforcement" => p::canonical_commitment_enforcement_json(),
        "security-threats" => p::security_threats_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown execution-security-closure export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type TrustedBoundaryProjectionFn = fn() -> String;

fn trusted_boundary_transaction_check() -> ExitCode {
    let root = repo_root();
    let model_errors = af_spec::runtime_trusted_boundary_transaction::validate_trusted_boundary();
    println!(
        "trusted-boundary-transaction model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_trusted_boundary_transaction::run_trusted_boundary_oracle(&root) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "trusted-boundary-transaction oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-trusted-boundary-transaction");
    let checks: [(&str, TrustedBoundaryProjectionFn); 8] = [
        (
            "authority-provenance",
            af_spec::runtime_trusted_boundary_transaction::authority_provenance_json,
        ),
        (
            "commit-authority-boundary",
            af_spec::runtime_trusted_boundary_transaction::commit_authority_boundary_json,
        ),
        (
            "repair-transaction-identity",
            af_spec::runtime_trusted_boundary_transaction::repair_transaction_identity_json,
        ),
        (
            "repair-ledger-ownership",
            af_spec::runtime_trusted_boundary_transaction::repair_ledger_ownership_json,
        ),
        (
            "canonical-precommit",
            af_spec::runtime_trusted_boundary_transaction::canonical_precommit_json,
        ),
        (
            "security-fact-separation",
            af_spec::runtime_trusted_boundary_transaction::security_fact_separation_json,
        ),
        (
            "durable-prototype-admission",
            af_spec::runtime_trusted_boundary_transaction::durable_prototype_admission_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_trusted_boundary_transaction::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn export_trusted_boundary_transaction() -> ExitCode {
    use af_spec::runtime_trusted_boundary_transaction as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "authority-provenance" => p::authority_provenance_json(),
        "commit-authority-boundary" => p::commit_authority_boundary_json(),
        "repair-transaction-identity" => p::repair_transaction_identity_json(),
        "repair-ledger-ownership" => p::repair_ledger_ownership_json(),
        "canonical-precommit" => p::canonical_precommit_json(),
        "security-fact-separation" => p::security_fact_separation_json(),
        "durable-prototype-admission" => p::durable_prototype_admission_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown trusted-boundary-transaction export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type ProtectedClosureProjectionFn = fn() -> String;
type CapabilityClosureProjectionFn = fn() -> String;

fn protected_append_binding_closure_check() -> ExitCode {
    let root = repo_root();
    let model_errors =
        af_spec::runtime_protected_append_binding_closure::validate_protected_append_closure();
    println!(
        "protected-append-binding-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_protected_append_binding_closure::run_protected_closure_oracle(&root)
        {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "protected-append-binding-closure oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-protected-append-binding-closure");
    let checks: [(&str, ProtectedClosureProjectionFn); 8] = [
        (
            "protected-permit-provenance",
            af_spec::runtime_protected_append_binding_closure::protected_permit_provenance_json,
        ),
        (
            "protected-entry-surfaces",
            af_spec::runtime_protected_append_binding_closure::protected_entry_surfaces_json,
        ),
        (
            "operation-binding",
            af_spec::runtime_protected_append_binding_closure::operation_binding_json,
        ),
        (
            "full-binding-commit",
            af_spec::runtime_protected_append_binding_closure::full_binding_commit_json,
        ),
        (
            "commit-witness-admission",
            af_spec::runtime_protected_append_binding_closure::commit_witness_admission_json,
        ),
        (
            "recovery-facts",
            af_spec::runtime_protected_append_binding_closure::recovery_facts_json,
        ),
        (
            "durable-readiness",
            af_spec::runtime_protected_append_binding_closure::durable_readiness_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_protected_append_binding_closure::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn export_protected_append_binding_closure() -> ExitCode {
    use af_spec::runtime_protected_append_binding_closure as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "protected-permit-provenance" => p::protected_permit_provenance_json(),
        "protected-entry-surfaces" => p::protected_entry_surfaces_json(),
        "operation-binding" => p::operation_binding_json(),
        "full-binding-commit" => p::full_binding_commit_json(),
        "commit-witness-admission" => p::commit_witness_admission_json(),
        "recovery-facts" => p::recovery_facts_json(),
        "durable-readiness" => p::durable_readiness_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown protected-append-binding-closure export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn capability_domain_consumption_check() -> ExitCode {
    let root = repo_root();
    let model_errors =
        af_spec::runtime_capability_domain_consumption::validate_capability_domain_consumption();
    println!(
        "capability-domain-consumption-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle = match af_spec::runtime_capability_domain_consumption::run_capability_closure_oracle(
        &root,
    ) {
        Ok(oracle) => oracle,
        Err(error) => {
            eprintln!("error {}: {}", error.code(), error);
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "capability-domain-consumption-closure oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-capability-domain-consumption");
    let checks: [(&str, CapabilityClosureProjectionFn); 8] = [
        (
            "capability-domain",
            af_spec::runtime_capability_domain_consumption::capability_domain_json,
        ),
        (
            "permit-provenance",
            af_spec::runtime_capability_domain_consumption::permit_provenance_json,
        ),
        (
            "operation-consumption",
            af_spec::runtime_capability_domain_consumption::operation_consumption_json,
        ),
        (
            "protected-entry-surfaces",
            af_spec::runtime_capability_domain_consumption::protected_entry_surfaces_json,
        ),
        (
            "commit-target-freshness",
            af_spec::runtime_capability_domain_consumption::commit_target_freshness_json,
        ),
        (
            "permit-recovery",
            af_spec::runtime_capability_domain_consumption::permit_recovery_json,
        ),
        (
            "durable-preflight",
            af_spec::runtime_capability_domain_consumption::durable_preflight_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_capability_domain_consumption::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn export_capability_domain_consumption() -> ExitCode {
    use af_spec::runtime_capability_domain_consumption as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "capability-domain" => p::capability_domain_json(),
        "permit-provenance" => p::permit_provenance_json(),
        "operation-consumption" => p::operation_consumption_json(),
        "protected-entry-surfaces" => p::protected_entry_surfaces_json(),
        "commit-target-freshness" => p::commit_target_freshness_json(),
        "permit-recovery" => p::permit_recovery_json(),
        "durable-preflight" => p::durable_preflight_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown capability-domain-consumption export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type TransactionIntegrityProjectionFn = fn() -> String;

fn transaction_integrity_recovery_check() -> ExitCode {
    let root = repo_root();
    let model_errors =
        af_spec::runtime_transaction_integrity_recovery::validate_transaction_integrity_recovery();
    println!(
        "transaction-integrity-recovery-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_transaction_integrity_recovery::run_transaction_integrity_oracle(
            &root,
        ) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "transaction-integrity-recovery-closure oracle verdicts: total={} failed={failed}",
        oracle.len()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-transaction-integrity-recovery");
    let checks: [(&str, TransactionIntegrityProjectionFn); 8] = [
        (
            "transaction-state-ownership",
            af_spec::runtime_transaction_integrity_recovery::transaction_state_ownership_json,
        ),
        (
            "protected-append-atomicity",
            af_spec::runtime_transaction_integrity_recovery::protected_append_atomicity_json,
        ),
        (
            "commit-fact-integrity",
            af_spec::runtime_transaction_integrity_recovery::commit_fact_integrity_json,
        ),
        (
            "authority-revision-freshness",
            af_spec::runtime_transaction_integrity_recovery::authority_revision_freshness_json,
        ),
        (
            "recovery-lineage",
            af_spec::runtime_transaction_integrity_recovery::recovery_lineage_json,
        ),
        (
            "fault-injection",
            af_spec::runtime_transaction_integrity_recovery::fault_injection_json,
        ),
        (
            "storage-contract",
            af_spec::runtime_transaction_integrity_recovery::storage_contract_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_transaction_integrity_recovery::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    println!("transaction-integrity-recovery-closure: EXIT=0");
    ExitCode::SUCCESS
}

fn export_transaction_integrity_recovery() -> ExitCode {
    use af_spec::runtime_transaction_integrity_recovery as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "transaction-state-ownership" => p::transaction_state_ownership_json(),
        "protected-append-atomicity" => p::protected_append_atomicity_json(),
        "commit-fact-integrity" => p::commit_fact_integrity_json(),
        "authority-revision-freshness" => p::authority_revision_freshness_json(),
        "recovery-lineage" => p::recovery_lineage_json(),
        "fault-injection" => p::fault_injection_json(),
        "storage-contract" => p::storage_contract_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown transaction-integrity-recovery export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type ReleaseTransactionAuthorityProjectionFn = fn() -> String;

fn release_transaction_authority_check() -> ExitCode {
    let root = repo_root();
    let model_errors =
        af_spec::runtime_release_transaction_authority::validate_release_transaction_authority();
    println!(
        "release-transaction-authority-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle = match af_spec::runtime_release_transaction_authority::run_release_transaction_authority_oracle(
        &root,
    ) {
        Ok(oracle) => oracle,
        Err(error) => {
            eprintln!("error {}: {}", error.code(), error);
            return ExitCode::FAILURE;
        }
    };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    println!(
        "release-transaction-authority-closure oracle verdicts: total={} failed={failed} runtime={runtime} structural={}",
        oracle.len(),
        oracle.len() - runtime
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-release-transaction-authority");
    let checks: [(&str, ReleaseTransactionAuthorityProjectionFn); 8] = [
        (
            "release-entry-surfaces",
            af_spec::runtime_release_transaction_authority::release_entry_surfaces_json,
        ),
        (
            "single-publication",
            af_spec::runtime_release_transaction_authority::single_publication_json,
        ),
        (
            "witness-authority",
            af_spec::runtime_release_transaction_authority::witness_authority_json,
        ),
        (
            "commit-freshness",
            af_spec::runtime_release_transaction_authority::commit_freshness_json,
        ),
        (
            "transaction-identity",
            af_spec::runtime_release_transaction_authority::transaction_identity_json,
        ),
        (
            "recovery-lineage",
            af_spec::runtime_release_transaction_authority::recovery_lineage_json,
        ),
        (
            "durable-admission",
            af_spec::runtime_release_transaction_authority::durable_admission_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_release_transaction_authority::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    println!("release-transaction-authority-closure: EXIT=0");
    ExitCode::SUCCESS
}

fn export_release_transaction_authority() -> ExitCode {
    use af_spec::runtime_release_transaction_authority as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "release-entry-surfaces" => p::release_entry_surfaces_json(),
        "single-publication" => p::single_publication_json(),
        "witness-authority" => p::witness_authority_json(),
        "commit-freshness" => p::commit_freshness_json(),
        "transaction-identity" => p::transaction_identity_json(),
        "recovery-lineage" => p::recovery_lineage_json(),
        "durable-admission" => p::durable_admission_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown release-transaction-authority export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type LegacyStateOwnershipProjectionFn = fn() -> String;

fn legacy_state_ownership_check() -> ExitCode {
    let root = repo_root();
    let model_errors = af_spec::runtime_legacy_state_ownership::validate_legacy_state_ownership();
    println!(
        "legacy-state-ownership-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_legacy_state_ownership::run_legacy_state_ownership_oracle(&root) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    println!(
        "legacy-state-ownership-closure oracle verdicts: total={} failed={failed} runtime={runtime} structural={}",
        oracle.len(),
        oracle.len() - runtime
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-legacy-state-ownership-closure");
    let checks: [(&str, LegacyStateOwnershipProjectionFn); 8] = [
        (
            "legacy-entry-migration",
            af_spec::runtime_legacy_state_ownership::legacy_entry_migration_json,
        ),
        (
            "protected-state-ownership",
            af_spec::runtime_legacy_state_ownership::protected_state_ownership_json,
        ),
        (
            "single-publication",
            af_spec::runtime_legacy_state_ownership::single_publication_json,
        ),
        (
            "protected-fact-classification",
            af_spec::runtime_legacy_state_ownership::protected_fact_classification_json,
        ),
        (
            "witness-fail-closed",
            af_spec::runtime_legacy_state_ownership::witness_fail_closed_json,
        ),
        (
            "unwind-recovery",
            af_spec::runtime_legacy_state_ownership::unwind_recovery_json,
        ),
        (
            "durable-prototype-admission",
            af_spec::runtime_legacy_state_ownership::durable_prototype_admission_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_legacy_state_ownership::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    println!("legacy-state-ownership-closure: EXIT=0");
    ExitCode::SUCCESS
}

fn export_legacy_state_ownership() -> ExitCode {
    use af_spec::runtime_legacy_state_ownership as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "legacy-entry-migration" => p::legacy_entry_migration_json(),
        "protected-state-ownership" => p::protected_state_ownership_json(),
        "single-publication" => p::single_publication_json(),
        "protected-fact-classification" => p::protected_fact_classification_json(),
        "witness-fail-closed" => p::witness_fail_closed_json(),
        "unwind-recovery" => p::unwind_recovery_json(),
        "durable-prototype-admission" => p::durable_prototype_admission_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown legacy-state-ownership export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type LocalDurableProjectionFn = fn() -> String;

fn local_durable_prototype_check() -> ExitCode {
    let root = repo_root();
    let model_errors = af_spec::runtime_local_durable_prototype::validate_local_durable_prototype();
    println!(
        "local-durable-prototype-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_local_durable_prototype::run_local_durable_prototype_oracle(&root) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    println!(
        "local-durable-prototype-closure oracle verdicts: total={} failed={failed} runtime={runtime} structural={}",
        oracle.len(),
        oracle.len() - runtime
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-local-durable-prototype");
    let checks: [(&str, LocalDurableProjectionFn); 8] = [
        (
            "machine-admission",
            af_spec::runtime_local_durable_prototype::machine_admission_json,
        ),
        (
            "sandbox-isolation",
            af_spec::runtime_local_durable_prototype::sandbox_isolation_json,
        ),
        (
            "snapshot-format",
            af_spec::runtime_local_durable_prototype::snapshot_format_json,
        ),
        (
            "commit-protocol",
            af_spec::runtime_local_durable_prototype::commit_protocol_json,
        ),
        (
            "recovery-evidence",
            af_spec::runtime_local_durable_prototype::recovery_evidence_json,
        ),
        (
            "fault-injection",
            af_spec::runtime_local_durable_prototype::fault_injection_json,
        ),
        (
            "durability-capabilities",
            af_spec::runtime_local_durable_prototype::durability_capabilities_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_local_durable_prototype::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    println!("local-durable-prototype-closure: EXIT=0");
    ExitCode::SUCCESS
}

fn export_local_durable_prototype() -> ExitCode {
    use af_spec::runtime_local_durable_prototype as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "machine-admission" => p::machine_admission_json(),
        "sandbox-isolation" => p::sandbox_isolation_json(),
        "snapshot-format" => p::snapshot_format_json(),
        "commit-protocol" => p::commit_protocol_json(),
        "recovery-evidence" => p::recovery_evidence_json(),
        "fault-injection" => p::fault_injection_json(),
        "durability-capabilities" => p::durability_capabilities_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown local-durable export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

type LocalCrashProjectionFn = fn() -> String;
type KernelProjectionFn = fn() -> String;
type DurableProjectionFn = fn() -> String;

fn local_crash_recovery_check() -> ExitCode {
    let root = repo_root();
    // The gate is the explicit experiment driver: real child termination runs
    // only when this dedicated gate process requests it; the mode is passed
    // explicitly rather than mutating process state (the workspace forbids
    // unsafe), and generic test environments keep the NOT_RUN contract.
    let model_errors = af_spec::runtime_local_crash_recovery::validate_local_crash_recovery();
    println!(
        "local-crash-recovery-fencing model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error {}: {}", error.code(), error);
        }
        return ExitCode::FAILURE;
    }
    let oracle =
        match af_spec::runtime_local_crash_recovery::run_local_crash_recovery_oracle(&root, true) {
            Ok(oracle) => oracle,
            Err(error) => {
                eprintln!("error {}: {}", error.code(), error);
                return ExitCode::FAILURE;
            }
        };
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    let termination = oracle
        .iter()
        .filter(|verdict| verdict.experiment == "child_termination")
        .count();
    println!(
        "local-crash-recovery-fencing oracle verdicts: total={} failed={failed} runtime={runtime} structural={} child_termination={termination}",
        oracle.len(),
        oracle.len() - runtime
    );
    if oracle.len() != 168 || runtime < 96 || termination < 24 {
        eprintln!("error: oracle coverage contract unmet (168/96/24)");
        return ExitCode::FAILURE;
    }
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }
    let dir = root.join("docs/implementation/drafts/runtime-local-crash-recovery");
    let checks: [(&str, LocalCrashProjectionFn); 8] = [
        (
            "crash-machine-admission",
            af_spec::runtime_local_crash_recovery::crash_machine_admission_json,
        ),
        (
            "child-process-isolation",
            af_spec::runtime_local_crash_recovery::child_process_isolation_json,
        ),
        (
            "commit-pointer-windows",
            af_spec::runtime_local_crash_recovery::commit_pointer_windows_json,
        ),
        (
            "ack-recovery",
            af_spec::runtime_local_crash_recovery::ack_recovery_json,
        ),
        (
            "single-writer-fencing",
            af_spec::runtime_local_crash_recovery::single_writer_fencing_json,
        ),
        (
            "recovery-lineage",
            af_spec::runtime_local_crash_recovery::recovery_lineage_json,
        ),
        (
            "durability-evidence",
            af_spec::runtime_local_crash_recovery::durability_evidence_json,
        ),
        (
            "approval-readiness",
            af_spec::runtime_local_crash_recovery::approval_readiness_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft drift");
            return ExitCode::FAILURE;
        }
    }
    println!("local-crash-recovery-fencing: EXIT=0");
    ExitCode::SUCCESS
}

fn export_local_crash_recovery() -> ExitCode {
    use af_spec::runtime_local_crash_recovery as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "crash-machine-admission" => p::crash_machine_admission_json(),
        "child-process-isolation" => p::child_process_isolation_json(),
        "commit-pointer-windows" => p::commit_pointer_windows_json(),
        "ack-recovery" => p::ack_recovery_json(),
        "single-writer-fencing" => p::single_writer_fencing_json(),
        "recovery-lineage" => p::recovery_lineage_json(),
        "durability-evidence" => p::durability_evidence_json(),
        "approval-readiness" => p::approval_readiness_json(),
        other => {
            eprintln!("unknown local-crash export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn kernel_local_writer_check() -> ExitCode {
    use af_spec::runtime_kernel_local_writer as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_kernel_local_writer(&root);
    println!(
        "kernel-local-writer-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded runtime/structural oracle + independent artifact
    // reports (probe verifier, semantic inventory, takeover records and the
    // 176-case standalone Python oracle consumed as evidence).
    let oracle = p::run_kernel_writer_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    let evidence = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "EVIDENCE")
        .count();
    println!(
        "kernel-local-writer-closure oracle verdicts: total={} failed={failed} runtime={runtime} evidence={evidence} structural={}",
        oracle.len(),
        oracle
            .iter()
            .filter(|v| v.verification_type == "STRUCTURAL")
            .count()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Decisive machine fields derived from the executed verdicts.
    let fields = p::machine_fields(&oracle);
    println!("kernel-local-writer-closure decisive fields:");
    println!(
        "  guardless_protected_commit_success_entries = {}",
        fields.guardless_protected_commit_success_entries
    );
    println!(
        "  kernel_guard_required_for_success = {}",
        fields.kernel_guard_required_for_success
    );
    println!(
        "  released_guard_cannot_commit = {}",
        fields.released_guard_cannot_commit
    );
    println!(
        "  lock_identity_checked_at_commit = {}",
        fields.lock_identity_checked_at_commit
    );
    println!(
        "  writer_epoch_fence_checked = {}",
        fields.writer_epoch_fence_checked
    );
    println!(
        "  pointer_revision_checked = {}",
        fields.pointer_revision_checked
    );
    println!(
        "  two_writer_success_conflicts = {}",
        fields.two_writer_success_conflicts
    );
    println!(
        "  ack_unknown_not_inferred_not_applied = {}",
        fields.ack_unknown_not_inferred_not_applied
    );
    println!(
        "  independent_release_probe_coverage = {}",
        fields.independent_release_probe_coverage
    );
    println!("  msrv_contract = {}", fields.msrv_contract);
    println!("  power_loss_durability = {}", fields.power_loss_durability);
    println!(
        "  production_authority_linearization = {}",
        fields.production_authority_linearization
    );
    println!("  release_readiness = {}", fields.release_readiness);

    // Source-driven invariants: the observed facts must match the non-claims.
    if fields.guardless_protected_commit_success_entries != 0
        || fields.two_writer_success_conflicts != 0
        || !fields.kernel_guard_required_for_success
        || !fields.released_guard_cannot_commit
        || !fields.lock_identity_checked_at_commit
        || !fields.writer_epoch_fence_checked
        || !fields.pointer_revision_checked
        || !fields.ack_unknown_not_inferred_not_applied
        || fields.independent_release_probe_coverage != "COMPLETE"
        || fields.msrv_contract != "DECLARED_AND_TESTED_ABOVE_MINIMUM"
        || fields.power_loss_durability != "UNVERIFIED"
        || fields.production_authority_linearization != "BLOCKED"
        || fields.release_readiness != "RELEASE_BLOCKED"
    {
        eprintln!("error: decisive kernel-writer invariants unmet");
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-kernel-local-writer-closure");
    let checks: [(&str, KernelProjectionFn); 8] = [
        ("kernel-lock-admission", p::kernel_lock_admission_json),
        ("writer-ownership", p::writer_ownership_json),
        ("commit-linearization", p::commit_linearization_json),
        ("takeover-recovery", p::takeover_recovery_json),
        ("ack-idempotency", p::ack_idempotency_json),
        ("release-probe-integrity", p::release_probe_integrity_json),
        ("sandbox-evidence", p::sandbox_evidence_json),
        ("approval-readiness", p::approval_readiness_json),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft missing or drifted");
            return ExitCode::FAILURE;
        }
    }

    println!("kernel-local-writer-closure: EXIT=0");
    ExitCode::SUCCESS
}

fn export_kernel_local_writer() -> ExitCode {
    use af_spec::runtime_kernel_local_writer as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "kernel-lock-admission" => p::kernel_lock_admission_json(),
        "writer-ownership" => p::writer_ownership_json(),
        "commit-linearization" => p::commit_linearization_json(),
        "takeover-recovery" => p::takeover_recovery_json(),
        "ack-idempotency" => p::ack_idempotency_json(),
        "release-probe-integrity" => p::release_probe_integrity_json(),
        "sandbox-evidence" => p::sandbox_evidence_json(),
        "approval-readiness" => p::approval_readiness_json(),
        "oracle-actual" => {
            let verdicts = p::run_kernel_writer_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown kernel-local-writer export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn durable_transaction_identity_check() -> ExitCode {
    use af_spec::runtime_durable_transaction_identity as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_durable_transaction_identity(&root);
    println!(
        "durable-transaction-identity-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded runtime/process/structural oracle plus the
    // independent 184-case Python oracle consumed as an evidence artifact.
    let oracle = p::run_durable_transaction_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    let process = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "EVIDENCE")
        .count();
    println!(
        "durable-transaction-identity-closure oracle verdicts: total={} failed={failed} runtime={runtime} runtime_process={process} evidence={evidence} structural={}",
        oracle.len(),
        oracle
            .iter()
            .filter(|v| v.verification_type == "STRUCTURAL")
            .count()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Decisive machine fields derived from the executed verdicts.
    let fields = p::machine_fields(&oracle);
    println!("durable-transaction-identity-closure decisive fields:");
    println!(
        "  physical_generation_distinct_from_logical_tx = {}",
        fields.physical_generation_distinct_from_logical_tx
    );
    println!(
        "  durable_transaction_identity_present = {}",
        fields.durable_transaction_identity_present
    );
    println!(
        "  same_tx_same_material_duplicate_facts = {}",
        fields.same_tx_same_material_duplicate_facts
    );
    println!(
        "  same_tx_different_material_successes = {}",
        fields.same_tx_different_material_successes
    );
    println!(
        "  disk_head_revalidated_under_kernel_lock = {}",
        fields.disk_head_revalidated_under_kernel_lock
    );
    println!(
        "  stale_memory_handle_successes = {}",
        fields.stale_memory_handle_successes
    );
    println!(
        "  ack_unknown_not_inferred_not_applied = {}",
        fields.ack_unknown_not_inferred_not_applied
    );
    println!(
        "  transaction_index_atomic_with_snapshot = {}",
        fields.transaction_index_atomic_with_snapshot
    );
    println!(
        "  corrupt_history_fails_closed = {}",
        fields.corrupt_history_fails_closed
    );
    println!(
        "  legacy_v0_replay_assumption = {}",
        fields.legacy_v0_replay_assumption
    );
    println!(
        "  external_exactly_once_verified = {}",
        fields.external_exactly_once_verified
    );
    println!(
        "  power_loss_durability_verified = {}",
        fields.power_loss_durability_verified
    );
    println!("  release_readiness = {}", fields.release_readiness);

    // Source-driven invariants: the observed facts must match every §12.2
    // requirement, including the non-claims.
    if !fields.physical_generation_distinct_from_logical_tx
        || !fields.durable_transaction_identity_present
        || fields.same_tx_same_material_duplicate_facts != 0
        || fields.same_tx_different_material_successes != 0
        || !fields.disk_head_revalidated_under_kernel_lock
        || fields.stale_memory_handle_successes != 0
        || !fields.ack_unknown_not_inferred_not_applied
        || !fields.transaction_index_atomic_with_snapshot
        || !fields.corrupt_history_fails_closed
        || fields.legacy_v0_replay_assumption != "RESTRICTED_OR_REJECTED"
        || fields.external_exactly_once_verified
        || fields.power_loss_durability_verified
        || fields.release_readiness != "RELEASE_BLOCKED"
    {
        eprintln!("error: decisive durable-transaction invariants unmet");
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-durable-transaction-identity");
    let checks: [(&str, DurableProjectionFn); 8] = [
        ("transaction-identity", p::transaction_identity_json),
        ("replay-classification", p::replay_classification_json),
        ("disk-head-cas", p::disk_head_cas_json),
        ("writer-takeover", p::writer_takeover_json),
        ("ack-unknown-recovery", p::ack_unknown_recovery_json),
        (
            "protected-fact-consistency",
            p::protected_fact_consistency_json,
        ),
        ("fault-and-corruption", p::fault_and_corruption_json),
        ("approval-readiness", p::approval_readiness_json),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft missing or drifted");
            return ExitCode::FAILURE;
        }
    }

    println!("durable-transaction-identity-closure: EXIT=0");
    ExitCode::SUCCESS
}

fn export_durable_transaction_identity() -> ExitCode {
    use af_spec::runtime_durable_transaction_identity as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "transaction-identity" => p::transaction_identity_json(),
        "replay-classification" => p::replay_classification_json(),
        "disk-head-cas" => p::disk_head_cas_json(),
        "writer-takeover" => p::writer_takeover_json(),
        "ack-unknown-recovery" => p::ack_unknown_recovery_json(),
        "protected-fact-consistency" => p::protected_fact_consistency_json(),
        "fault-and-corruption" => p::fault_and_corruption_json(),
        "approval-readiness" => p::approval_readiness_json(),
        "oracle-actual" => {
            let verdicts = p::run_durable_transaction_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown durable-transaction-identity export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn durable_history_retention_check() -> ExitCode {
    use af_spec::runtime_durable_history_retention as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_durable_history_retention(&root);
    println!(
        "durable-history-retention-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded runtime/process/structural oracle plus the
    // independent 192-case Python oracle consumed as an evidence artifact.
    let oracle = p::run_history_retention_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    let process = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "EVIDENCE")
        .count();
    println!(
        "durable-history-retention-closure oracle verdicts: total={} failed={failed} runtime={runtime} runtime_process={process} evidence={evidence} structural={}",
        oracle.len(),
        oracle
            .iter()
            .filter(|v| v.verification_type == "STRUCTURAL")
            .count()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Decisive machine fields derived from the executed verdicts.
    let fields = p::machine_fields(&oracle);
    println!("durable-history-retention-closure decisive fields:");
    println!(
        "  current_generation_reclaimable = {}",
        fields.current_generation_reclaimable
    );
    println!(
        "  retention_root_set_verified = {}",
        fields.retention_root_set_verified
    );
    println!(
        "  reclamation_requires_kernel_guard = {}",
        fields.reclamation_requires_kernel_guard
    );
    println!(
        "  reclamation_revalidates_disk_head = {}",
        fields.reclamation_revalidates_disk_head
    );
    println!(
        "  transaction_history_pruned_unsafely = {}",
        fields.transaction_history_pruned_unsafely
    );
    println!(
        "  same_tx_same_material_duplicate_facts_after_gc = {}",
        fields.same_tx_same_material_duplicate_facts_after_gc
    );
    println!(
        "  same_tx_different_material_successes_after_gc = {}",
        fields.same_tx_different_material_successes_after_gc
    );
    println!(
        "  ack_unknown_inferred_not_applied_after_gc = {}",
        fields.ack_unknown_inferred_not_applied_after_gc
    );
    println!(
        "  capacity_exhaustion_fails_closed = {}",
        fields.capacity_exhaustion_fails_closed
    );
    println!(
        "  partial_maintenance_recovery_verified = {}",
        fields.partial_maintenance_recovery_verified
    );
    println!(
        "  valid_old_snapshot_authenticity_proven = {}",
        fields.valid_old_snapshot_authenticity_proven
    );
    println!(
        "  hostile_rollback_protection_verified = {}",
        fields.hostile_rollback_protection_verified
    );
    println!(
        "  power_loss_durability_verified = {}",
        fields.power_loss_durability_verified
    );
    println!("  release_readiness = {}", fields.release_readiness);

    // Source-driven invariants: observed facts plus the governance non-claims.
    if fields.current_generation_reclaimable
        || !fields.retention_root_set_verified
        || !fields.reclamation_requires_kernel_guard
        || !fields.reclamation_revalidates_disk_head
        || fields.transaction_history_pruned_unsafely != 0
        || fields.same_tx_same_material_duplicate_facts_after_gc != 0
        || fields.same_tx_different_material_successes_after_gc != 0
        || !fields.ack_unknown_inferred_not_applied_after_gc
        || !fields.capacity_exhaustion_fails_closed
        || !fields.partial_maintenance_recovery_verified
        || fields.valid_old_snapshot_authenticity_proven
        || fields.hostile_rollback_protection_verified
        || fields.power_loss_durability_verified
        || fields.release_readiness != "RELEASE_BLOCKED"
    {
        eprintln!("error: decisive history-retention invariants unmet");
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-durable-history-retention");
    let checks: [(&str, DurableProjectionFn); 8] = [
        ("file-reference-roots", p::file_reference_roots_json),
        ("generation-reclamation", p::generation_reclamation_json),
        ("history-preservation", p::history_preservation_json),
        ("compaction-contract", p::compaction_contract_json),
        ("capacity-budget", p::capacity_budget_json),
        ("maintenance-recovery", p::maintenance_recovery_json),
        ("rollback-evidence", p::rollback_evidence_json),
        ("approval-readiness", p::approval_readiness_json),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft missing or drifted");
            return ExitCode::FAILURE;
        }
    }
    println!("durable-history-retention-closure projection byte comparison: 8/8");
    ExitCode::SUCCESS
}

fn export_durable_history_retention() -> ExitCode {
    use af_spec::runtime_durable_history_retention as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "file-reference-roots" => p::file_reference_roots_json(),
        "generation-reclamation" => p::generation_reclamation_json(),
        "history-preservation" => p::history_preservation_json(),
        "compaction-contract" => p::compaction_contract_json(),
        "capacity-budget" => p::capacity_budget_json(),
        "maintenance-recovery" => p::maintenance_recovery_json(),
        "rollback-evidence" => p::rollback_evidence_json(),
        "approval-readiness" => p::approval_readiness_json(),
        "oracle-actual" => {
            let verdicts = p::run_history_retention_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown durable-history-retention export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn reader_reclamation_coordination_check() -> ExitCode {
    use af_spec::runtime_reader_reclamation_coordination as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_reader_reclamation_coordination(&root);
    println!(
        "reader-reclamation-coordination-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded runtime/process/structural/evidence oracle.
    let oracle = p::run_reader_reclamation_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    let process = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "EVIDENCE")
        .count();
    println!(
        "reader-reclamation-coordination-closure oracle verdicts: total={} failed={failed} runtime={runtime} runtime_process={process} evidence={evidence} structural={}",
        oracle.len(),
        oracle
            .iter()
            .filter(|v| v.verification_type == "STRUCTURAL")
            .count()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Decisive machine fields derived from the executed verdicts.
    let fields = p::machine_fields(&oracle);
    println!("reader-reclamation-coordination-closure decisive fields:");
    println!(
        "  unprotected_release_reader_success_entries = {}",
        fields.unprotected_release_reader_success_entries
    );
    println!("  reader_guard_required = {}", fields.reader_guard_required);
    println!(
        "  reader_lock_identity_matches_writer = {}",
        fields.reader_lock_identity_matches_writer
    );
    println!(
        "  reader_lifetime_covers_protected_read = {}",
        fields.reader_lifetime_covers_protected_read
    );
    println!(
        "  maintenance_excluded_by_active_reader = {}",
        fields.maintenance_excluded_by_active_reader
    );
    println!(
        "  reader_quiescence_verified = {}",
        fields.reader_quiescence_verified
    );
    println!(
        "  unsafe_generation_reclamation_successes = {}",
        fields.unsafe_generation_reclamation_successes
    );
    println!(
        "  capacity_pressure_bypasses_reader_guard = {}",
        fields.capacity_pressure_bypasses_reader_guard
    );
    println!(
        "  replay_duplicate_facts_after_gc = {}",
        fields.replay_duplicate_facts_after_gc
    );
    println!(
        "  ack_unknown_stays_unknown = {}",
        fields.ack_unknown_stays_unknown
    );
    println!(
        "  reader_termination_lifecycle_verified = {}",
        fields.reader_termination_lifecycle_verified
    );
    println!(
        "  hostile_reader_isolation_verified = {}",
        fields.hostile_reader_isolation_verified
    );
    println!(
        "  power_loss_durability_verified = {}",
        fields.power_loss_durability_verified
    );
    println!(
        "  production_authority_linearization_verified = {}",
        fields.production_authority_linearization_verified
    );
    println!("  release_readiness = {}", fields.release_readiness);

    // Source-driven invariants: observed facts plus the governance non-claims.
    if fields.unprotected_release_reader_success_entries != 0
        || !fields.reader_guard_required
        || !fields.reader_lock_identity_matches_writer
        || !fields.reader_lifetime_covers_protected_read
        || !fields.maintenance_excluded_by_active_reader
        || !fields.reader_quiescence_verified
        || fields.unsafe_generation_reclamation_successes != 0
        || fields.capacity_pressure_bypasses_reader_guard
        || fields.replay_duplicate_facts_after_gc != 0
        || !fields.ack_unknown_stays_unknown
        || !fields.reader_termination_lifecycle_verified
        || fields.hostile_reader_isolation_verified
        || fields.power_loss_durability_verified
        || fields.production_authority_linearization_verified
        || fields.release_readiness != "RELEASE_BLOCKED"
    {
        eprintln!("error: decisive reader-coordination invariants unmet");
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-reader-reclamation-coordination");
    let checks: [(&str, DurableProjectionFn); 8] = [
        ("reader-entry-surfaces", p::reader_entry_surfaces_json),
        ("reader-lock-identity", p::reader_lock_identity_json),
        ("read-session-lifetime", p::read_session_lifetime_json),
        ("maintenance-quiescence", p::maintenance_quiescence_json),
        ("reader-writer-exclusion", p::reader_writer_exclusion_json),
        ("capacity-and-recovery", p::capacity_and_recovery_json),
        (
            "fault-and-threat-evidence",
            p::fault_and_threat_evidence_json,
        ),
        ("approval-readiness", p::approval_readiness_json),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft missing or drifted");
            return ExitCode::FAILURE;
        }
    }
    println!("reader-reclamation-coordination-closure projection byte comparison: 8/8");
    ExitCode::SUCCESS
}

fn export_reader_reclamation_coordination() -> ExitCode {
    use af_spec::runtime_reader_reclamation_coordination as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "reader-entry-surfaces" => p::reader_entry_surfaces_json(),
        "reader-lock-identity" => p::reader_lock_identity_json(),
        "read-session-lifetime" => p::read_session_lifetime_json(),
        "maintenance-quiescence" => p::maintenance_quiescence_json(),
        "reader-writer-exclusion" => p::reader_writer_exclusion_json(),
        "capacity-and-recovery" => p::capacity_and_recovery_json(),
        "fault-and-threat-evidence" => p::fault_and_threat_evidence_json(),
        "approval-readiness" => p::approval_readiness_json(),
        "oracle-actual" => {
            let verdicts = p::run_reader_reclamation_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown reader-reclamation-coordination export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn bootstrap_read_consistency_check() -> ExitCode {
    use af_spec::runtime_bootstrap_read_consistency as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_bootstrap_read_consistency(&root);
    println!(
        "bootstrap-read-consistency-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded runtime/process/structural/evidence oracle.
    let oracle = p::run_bootstrap_consistency_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    let process = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|verdict| verdict.verification_type == "EVIDENCE")
        .count();
    println!(
        "bootstrap-read-consistency-closure oracle verdicts: total={} failed={failed} runtime={runtime} runtime_process={process} evidence={evidence} structural={}",
        oracle.len(),
        oracle
            .iter()
            .filter(|v| v.verification_type == "STRUCTURAL")
            .count()
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|verdict| !verdict.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Decisive machine fields derived from the executed verdicts.
    let fields = p::machine_fields(&oracle);
    println!("bootstrap-read-consistency-closure decisive fields:");
    println!(
        "  unprotected_mutable_bootstrap_success_entries = {}",
        fields.unprotected_mutable_bootstrap_success_entries
    );
    println!(
        "  pointer_read_before_guard_successes = {}",
        fields.pointer_read_before_guard_successes
    );
    println!(
        "  bootstrap_lock_identity_matches_writer = {}",
        fields.bootstrap_lock_identity_matches_writer
    );
    println!(
        "  bootstrap_guard_covers_snapshot_decode = {}",
        fields.bootstrap_guard_covers_snapshot_decode
    );
    println!(
        "  missing_lock_identity_fails_closed = {}",
        fields.missing_lock_identity_fails_closed
    );
    println!(
        "  stale_bootstrap_handle_commit_successes = {}",
        fields.stale_bootstrap_handle_commit_successes
    );
    println!(
        "  bootstrap_result_has_unprotected_file_escape = {}",
        fields.bootstrap_result_has_unprotected_file_escape
    );
    println!(
        "  read_only_lock_admission_verified = {}",
        fields.read_only_lock_admission_verified
    );
    println!(
        "  same_tx_replay_duplicate_facts = {}",
        fields.same_tx_replay_duplicate_facts
    );
    // Polarity note: the bad ACK-UNKNOWN inference must never occur, so the
    // field naming the bad behavior is required to stay false.
    println!(
        "  ack_unknown_inferred_not_applied = {}",
        fields.ack_unknown_inferred_not_applied
    );
    println!(
        "  reader_gc_race_unsafe_successes = {}",
        fields.reader_gc_race_unsafe_successes
    );
    println!(
        "  bootstrap_lock_upgrade_deadlock_path = {}",
        fields.bootstrap_lock_upgrade_deadlock_path
    );
    println!(
        "  hostile_same_uid_protection_verified = {}",
        fields.hostile_same_uid_protection_verified
    );
    println!(
        "  power_loss_durability_verified = {}",
        fields.power_loss_durability_verified
    );
    println!(
        "  production_read_linearization_verified = {}",
        fields.production_read_linearization_verified
    );
    println!("  release_readiness = {}", fields.release_readiness);

    if fields.unprotected_mutable_bootstrap_success_entries != 0
        || fields.pointer_read_before_guard_successes != 0
        || !fields.bootstrap_lock_identity_matches_writer
        || !fields.bootstrap_guard_covers_snapshot_decode
        || !fields.missing_lock_identity_fails_closed
        || fields.stale_bootstrap_handle_commit_successes != 0
        || fields.bootstrap_result_has_unprotected_file_escape
        || !fields.read_only_lock_admission_verified
        || fields.same_tx_replay_duplicate_facts != 0
        || fields.ack_unknown_inferred_not_applied
        || fields.reader_gc_race_unsafe_successes != 0
        || fields.bootstrap_lock_upgrade_deadlock_path
        || fields.hostile_same_uid_protection_verified
        || fields.power_loss_durability_verified
        || fields.production_read_linearization_verified
        || fields.release_readiness != "RELEASE_BLOCKED"
    {
        eprintln!("error: decisive bootstrap-consistency invariants unmet");
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-bootstrap-read-consistency");
    let checks: [(&str, DurableProjectionFn); 8] = [
        ("bootstrap-entry-surfaces", p::bootstrap_entry_surfaces_json),
        ("current-head-observation", p::current_head_observation_json),
        ("bootstrap-lock-identity", p::bootstrap_lock_identity_json),
        ("snapshot-read-lifetime", p::snapshot_read_lifetime_json),
        ("readonly-admission", p::readonly_admission_json),
        (
            "bootstrap-writer-gc-races",
            p::bootstrap_writer_gc_races_json,
        ),
        ("recovery-and-liveness", p::recovery_and_liveness_json),
        ("approval-readiness", p::approval_readiness_json),
    ];
    for (name, producer) in &checks {
        let path = dir.join(format!("{name}.draft.json"));
        let ok = std::fs::read_to_string(&path).is_ok_and(|text| text == producer());
        if !ok {
            eprintln!("error [projection]: {name} draft missing or drifted");
            return ExitCode::FAILURE;
        }
    }
    println!("bootstrap-read-consistency-closure projection byte comparison: 8/8");
    ExitCode::SUCCESS
}

fn export_bootstrap_read_consistency() -> ExitCode {
    use af_spec::runtime_bootstrap_read_consistency as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "bootstrap-entry-surfaces" => p::bootstrap_entry_surfaces_json(),
        "current-head-observation" => p::current_head_observation_json(),
        "bootstrap-lock-identity" => p::bootstrap_lock_identity_json(),
        "snapshot-read-lifetime" => p::snapshot_read_lifetime_json(),
        "readonly-admission" => p::readonly_admission_json(),
        "bootstrap-writer-gc-races" => p::bootstrap_writer_gc_races_json(),
        "recovery-and-liveness" => p::recovery_and_liveness_json(),
        "approval-readiness" => p::approval_readiness_json(),
        "oracle-actual" => {
            let verdicts = p::run_bootstrap_consistency_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown bootstrap-read-consistency export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn release_bootstrap_entry_closure_check() -> ExitCode {
    use af_spec::runtime_release_bootstrap_entry_closure as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_release_bootstrap_entry_closure(&root);
    println!(
        "release-bootstrap-entry-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded oracle (runtime/process/structural/evidence).
    let oracle = p::run_entry_closure_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME" || v.verification_type == "RUNTIME_PROCESS")
        .count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "release-bootstrap-entry-closure oracle verdicts: total={} failed={} runtime={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        runtime,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-release-bootstrap-entry-closure");
    let checks: [(&str, DurableProjectionFn); 8] = [
        (
            "legacy-entry-inventory.draft.json",
            p::legacy_entry_inventory_json,
        ),
        (
            "compatibility-contracts.draft.json",
            p::compatibility_contracts_json,
        ),
        (
            "protected-observation-boundary.draft.json",
            p::protected_observation_boundary_json,
        ),
        (
            "classifier-authority.draft.json",
            p::classifier_authority_json,
        ),
        (
            "error-fallback-closure.draft.json",
            p::error_fallback_closure_json,
        ),
        (
            "release-surface-coverage.draft.json",
            p::release_surface_coverage_json,
        ),
        (
            "historical-compatibility.draft.json",
            p::historical_compatibility_json,
        ),
        ("approval-readiness.draft.json", p::approval_readiness_json),
    ];
    for (name, producer) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = draft == producer();
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("release-bootstrap-entry-closure projection byte comparison: 8/8");

    let fields = p::machine_fields(&oracle);
    println!("release-bootstrap-entry-closure decisive fields:");
    println!(
        "  legacy_unguarded_protected_success_entries = {}",
        fields.legacy_unguarded_protected_success_entries
    );
    println!(
        "  unexplained_bootstrap_success_entries = {}",
        fields.unexplained_bootstrap_success_entries
    );
    println!(
        "  normative_legacy_success_contract_conflicts = {}",
        fields.normative_legacy_success_contract_conflicts
    );
    println!(
        "  protected_bootstrap_requires_reader_guard = {}",
        fields.protected_bootstrap_requires_reader_guard
    );
    println!(
        "  pointer_before_guard_successes = {}",
        fields.pointer_before_guard_successes
    );
    println!(
        "  generation_open_without_guard_successes = {}",
        fields.generation_open_without_guard_successes
    );
    println!(
        "  snapshot_decode_after_guard_release_successes = {}",
        fields.snapshot_decode_after_guard_release_successes
    );
    println!(
        "  classifier_result_grants_write_authority = {}",
        fields.classifier_result_grants_write_authority
    );
    println!(
        "  classifier_result_grants_recovery_authority = {}",
        fields.classifier_result_grants_recovery_authority
    );
    println!(
        "  legacy_error_fallback_to_empty = {}",
        fields.legacy_error_fallback_to_empty
    );
    println!("  v0_implicit_upgrade = {}", fields.v0_implicit_upgrade);
    println!(
        "  release_feature_reopens_legacy_success = {}",
        fields.release_feature_reopens_legacy_success
    );
    println!(
        "  hostile_same_uid_protection_verified = {}",
        fields.hostile_same_uid_protection_verified
    );
    println!(
        "  power_loss_durability_verified = {}",
        fields.power_loss_durability_verified
    );
    println!(
        "  production_read_linearization_verified = {}",
        fields.production_read_linearization_verified
    );
    println!("  release_readiness = {}", fields.release_readiness);
    if fields.legacy_unguarded_protected_success_entries != 0
        || fields.unexplained_bootstrap_success_entries != 0
        || !fields.protected_bootstrap_requires_reader_guard
        || fields.pointer_before_guard_successes != 0
        || fields.generation_open_without_guard_successes != 0
        || fields.snapshot_decode_after_guard_release_successes != 0
        || fields.classifier_result_grants_write_authority
        || fields.classifier_result_grants_recovery_authority
        || fields.legacy_error_fallback_to_empty != "REJECT"
        || fields.v0_implicit_upgrade != "REJECT"
        || fields.release_feature_reopens_legacy_success
        || fields.hostile_same_uid_protection_verified
        || fields.power_loss_durability_verified
        || fields.production_read_linearization_verified
        || fields.release_readiness != "RELEASE_BLOCKED"
    {
        eprintln!("error: decisive entry-closure invariants unmet");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_release_bootstrap_entry_closure() -> ExitCode {
    use af_spec::runtime_release_bootstrap_entry_closure as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "legacy-entry-inventory" => p::legacy_entry_inventory_json(),
        "compatibility-contracts" => p::compatibility_contracts_json(),
        "protected-observation-boundary" => p::protected_observation_boundary_json(),
        "classifier-authority" => p::classifier_authority_json(),
        "error-fallback-closure" => p::error_fallback_closure_json(),
        "release-surface-coverage" => p::release_surface_coverage_json(),
        "historical-compatibility" => p::historical_compatibility_json(),
        "approval-readiness" => p::approval_readiness_json(),
        "oracle-actual" => {
            let verdicts = p::run_entry_closure_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown release-bootstrap-entry-closure export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn store_genesis_admission_check() -> ExitCode {
    use af_spec::runtime_store_genesis_admission as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_store_genesis_admission(&root);
    println!(
        "store-genesis-admission model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded oracle (runtime/process/structural/evidence).
    let oracle = p::run_store_genesis_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME" || v.verification_type == "RUNTIME_PROCESS")
        .count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "store-genesis-admission oracle verdicts: total={} failed={} runtime={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        runtime,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-store-genesis-admission");
    let checks: [(&str, DurableProjectionFn); 8] = [
        (
            "genesis-entry-inventory.draft.json",
            p::genesis_entry_inventory_json,
        ),
        (
            "fresh-namespace-admission.draft.json",
            p::fresh_namespace_admission_json,
        ),
        (
            "lock-and-owner-identity.draft.json",
            p::lock_and_owner_identity_json,
        ),
        (
            "publication-and-ack.draft.json",
            p::publication_and_ack_json,
        ),
        (
            "partial-genesis-recovery.draft.json",
            p::partial_genesis_recovery_json,
        ),
        ("replay-conflict.draft.json", p::replay_conflict_json),
        (
            "legacy-and-evidence.draft.json",
            p::legacy_and_evidence_json,
        ),
        (
            "sandbox-and-surface.draft.json",
            p::sandbox_and_surface_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = draft == producer();
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("store-genesis-admission projection byte comparison: 8/8");

    let fields = p::machine_fields(&oracle);
    println!("store-genesis-admission decisive fields:");
    println!(
        "  empty_observation_grants_genesis_authority = {}",
        fields.empty_observation_grants_genesis_authority
    );
    println!(
        "  unapproved_genesis_successes = {}",
        fields.unapproved_genesis_successes
    );
    println!(
        "  duplicate_genesis_facts = {}",
        fields.duplicate_genesis_facts
    );
    println!(
        "  stable_lock_object_verified = {}",
        fields.stable_lock_object_verified
    );
    println!(
        "  owner_store_identity_binding_verified = {}",
        fields.owner_store_identity_binding_verified
    );
    println!(
        "  genesis_publication_atomic_scope_verified = {}",
        fields.genesis_publication_atomic_scope_verified
    );
    println!(
        "  genesis_ack_after_required_sync = {}",
        fields.genesis_ack_after_required_sync
    );
    println!(
        "  partial_genesis_inferred_fresh = {}",
        fields.partial_genesis_inferred_fresh
    );
    println!(
        "  missing_pointer_inferred_never_initialized = {}",
        fields.missing_pointer_inferred_never_initialized
    );
    println!(
        "  same_genesis_different_material_successes = {}",
        fields.same_genesis_different_material_successes
    );
    println!(
        "  legacy_v0_genesis_fabrication = {}",
        fields.legacy_v0_genesis_fabrication
    );
    println!(
        "  legacy_v1_genesis_fabrication = {}",
        fields.legacy_v1_genesis_fabrication
    );
    println!(
        "  genesis_history_corruption_fails_closed = {}",
        fields.genesis_history_corruption_fails_closed
    );
    println!(
        "  hostile_same_uid_protection_verified = {}",
        fields.hostile_same_uid_protection_verified
    );
    println!(
        "  power_loss_genesis_durability_verified = {}",
        fields.power_loss_genesis_durability_verified
    );
    println!("  release_readiness = {}", fields.release_readiness);
    if fields.empty_observation_grants_genesis_authority
        || fields.unapproved_genesis_successes != 0
        || fields.duplicate_genesis_facts != 0
        || !fields.stable_lock_object_verified
        || !fields.owner_store_identity_binding_verified
        || !fields.genesis_publication_atomic_scope_verified
        || !fields.genesis_ack_after_required_sync
        || fields.partial_genesis_inferred_fresh != 0
        || fields.missing_pointer_inferred_never_initialized != 0
        || fields.same_genesis_different_material_successes != 0
        || fields.legacy_v0_genesis_fabrication != 0
        || fields.legacy_v1_genesis_fabrication != 0
        || !fields.genesis_history_corruption_fails_closed
        || fields.hostile_same_uid_protection_verified
        || fields.power_loss_genesis_durability_verified
        || fields.release_readiness != "RELEASE_BLOCKED"
    {
        eprintln!("error: decisive genesis invariants unmet");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_store_genesis_admission() -> ExitCode {
    use af_spec::runtime_store_genesis_admission as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "genesis-entry-inventory" => p::genesis_entry_inventory_json(),
        "fresh-namespace-admission" => p::fresh_namespace_admission_json(),
        "lock-and-owner-identity" => p::lock_and_owner_identity_json(),
        "publication-and-ack" => p::publication_and_ack_json(),
        "partial-genesis-recovery" => p::partial_genesis_recovery_json(),
        "replay-conflict" => p::replay_conflict_json(),
        "legacy-and-evidence" => p::legacy_and_evidence_json(),
        "sandbox-and-surface" => p::sandbox_and_surface_json(),
        "gnv-registry" => p::gnv_registry_json(),
        "oracle-actual" => {
            let verdicts = p::run_store_genesis_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown store-genesis-admission export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn genesis_authority_continuity_check() -> ExitCode {
    use af_spec::runtime_genesis_authority_continuity as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_genesis_authority_continuity(&root);
    println!(
        "genesis-authority-continuity-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded oracle (runtime/process/structural/evidence).
    let oracle = p::run_genesis_continuity_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME" || v.verification_type == "RUNTIME_PROCESS")
        .count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "genesis-authority-continuity-closure oracle verdicts: total={} failed={} runtime={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        runtime,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-genesis-authority-continuity");
    let checks: [(&str, DurableProjectionFn); 8] = [
        (
            "first-commit-entry-inventory.draft.json",
            p::first_commit_entry_inventory_json,
        ),
        ("genesis-handoff.draft.json", p::genesis_handoff_json),
        ("genesis-lineage.draft.json", p::genesis_lineage_json),
        ("gc-retention-roots.draft.json", p::gc_retention_root_json),
        (
            "partial-genesis-resolution.draft.json",
            p::partial_genesis_resolution_json,
        ),
        ("replay-ack-receipt.draft.json", p::replay_ack_receipt_json),
        (
            "cross-process-continuity.draft.json",
            p::cross_process_continuity_json,
        ),
        (
            "continuity-sandbox-surface.draft.json",
            p::continuity_sandbox_surface_json,
        ),
    ];
    for (name, producer) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = draft == producer();
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("genesis-authority-continuity-closure projection byte comparison: 8/8");

    let fields = p::machine_fields(&oracle);
    println!("genesis-authority-continuity-closure decisive fields:");
    println!(
        "  new_store_commit_without_genesis_authority = {}",
        fields.new_store_commit_without_genesis_authority
    );
    println!(
        "  legacy_admit_to_unverified_first_commit_on_genesis_plane = {}",
        fields.legacy_admit_to_unverified_first_commit_on_genesis_plane
    );
    println!(
        "  genesis_handoff_verified = {}",
        fields.genesis_handoff_verified
    );
    println!(
        "  genesis_identity_preserved = {}",
        fields.genesis_identity_preserved
    );
    println!(
        "  lock_identity_preserved = {}",
        fields.lock_identity_preserved
    );
    println!(
        "  genesis_proof_survives_permitted_gc = {}",
        fields.genesis_proof_survives_permitted_gc
    );
    println!(
        "  genesis_receipt_survives_gc = {}",
        fields.genesis_receipt_survives_gc
    );
    println!(
        "  partial_genesis_inferred_fresh = {}",
        fields.partial_genesis_inferred_fresh
    );
    println!(
        "  genesis_only_root_reclaimable = {}",
        fields.genesis_only_root_reclaimable
    );
    println!(
        "  same_genesis_different_material_successes = {}",
        fields.same_genesis_different_material_successes
    );
    println!(
        "  genesis_replay_duplicate_facts = {}",
        fields.genesis_replay_duplicate_facts
    );
    println!(
        "  genesis_replay_permit_reconsumptions = {}",
        fields.genesis_replay_permit_reconsumptions
    );
    println!(
        "  transaction_replay_duplicate_fact_blocked = {}",
        fields.transaction_replay_duplicate_fact_blocked
    );
    println!(
        "  cross_process_genesis_identity_continuous = {}",
        fields.cross_process_genesis_identity_continuous
    );
    println!(
        "  hostile_same_uid_protection_verified = {}",
        fields.hostile_same_uid_protection_verified
    );
    println!(
        "  power_loss_durability_verified = {}",
        fields.power_loss_durability_verified
    );
    println!(
        "  production_durable_commit_verified = {}",
        fields.production_durable_commit_verified
    );
    println!("  release_readiness = {}", fields.release_readiness);
    if fields.new_store_commit_without_genesis_authority != 0
        || fields.legacy_admit_to_unverified_first_commit_on_genesis_plane != 0
        || !fields.genesis_handoff_verified
        || !fields.genesis_identity_preserved
        || !fields.lock_identity_preserved
        || !fields.genesis_proof_survives_permitted_gc
        || !fields.genesis_receipt_survives_gc
        || fields.partial_genesis_inferred_fresh
        || fields.genesis_only_root_reclaimable
        || fields.same_genesis_different_material_successes != 0
        || fields.genesis_replay_duplicate_facts != 0
        || fields.genesis_replay_permit_reconsumptions != 0
        || !fields.transaction_replay_duplicate_fact_blocked
        || !fields.cross_process_genesis_identity_continuous
        || fields.hostile_same_uid_protection_verified
        || fields.power_loss_durability_verified
        || fields.production_durable_commit_verified
        || fields.release_readiness != "RELEASE_BLOCKED"
    {
        eprintln!("error: decisive genesis continuity invariants unmet");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn global_store_authority_check() -> ExitCode {
    use af_spec::runtime_global_store_authority as p;
    let root = repo_root();

    // Phase 1: model/implementation contract validation.
    let model_errors = p::validate_global_store_authority(&root);
    println!(
        "global-store-authority-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    // Phase 2: embedded oracle (runtime/process/structural/evidence).
    let oracle = p::run_global_authority_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME")
        .count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "global-store-authority-closure oracle verdicts: total={} failed={} runtime={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        runtime,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    // Phase 3: byte comparison of the eight draft projections.
    let dir = root.join("docs/implementation/drafts/runtime-global-store-authority");
    let pretty =
        |value: serde_json::Value| serde_json::to_string(&value).expect("projection serializes");
    let checks: [(&str, String); 8] = [
        (
            "write-entry-inventory.draft.json",
            pretty(p::write_entry_inventory_json()),
        ),
        (
            "legacy-commit-closure.draft.json",
            pretty(p::legacy_commit_closure_json()),
        ),
        (
            "authority-lineage-enforcement.draft.json",
            pretty(p::authority_lineage_enforcement_json()),
        ),
        (
            "genesis-retention-boundary.draft.json",
            pretty(p::genesis_retention_boundary_json()),
        ),
        (
            "global-reclamation-entry.draft.json",
            pretty(p::global_reclamation_entry_json()),
        ),
        (
            "cross-process-authority.draft.json",
            pretty(p::cross_process_authority_json()),
        ),
        ("gav-registry.draft.json", pretty(p::gav_registry_json())),
        (
            "release-readiness.draft.json",
            pretty(p::release_readiness_json()),
        ),
    ];
    for (name, produced) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = &draft == produced;
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("global-store-authority-closure projection byte comparison: 8/8");
    println!("  release_readiness = {}", p::release_readiness());
    if p::release_readiness() != "RELEASE_BLOCKED" {
        eprintln!("error: release readiness must remain blocked");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_global_store_authority() -> ExitCode {
    use af_spec::runtime_global_store_authority as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "write-entry-inventory" => p::write_entry_inventory_json(),
        "legacy-commit-closure" => p::legacy_commit_closure_json(),
        "authority-lineage-enforcement" => p::authority_lineage_enforcement_json(),
        "genesis-retention-boundary" => p::genesis_retention_boundary_json(),
        "global-reclamation-entry" => p::global_reclamation_entry_json(),
        "cross-process-authority" => p::cross_process_authority_json(),
        "gav-registry" => p::gav_registry_json(),
        "release-readiness" => p::release_readiness_json(),
        "oracle-actual" => {
            let verdicts = p::run_global_authority_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown global-store-authority export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn release_mutation_surface_check() -> ExitCode {
    use af_spec::runtime_release_mutation_surface as p;
    let root = repo_root();

    let model_errors = p::validate_release_mutation_surface(&root);
    println!(
        "release-mutation-surface-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    let oracle = p::run_release_mutation_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME")
        .count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "release-mutation-surface-closure oracle verdicts: total={} failed={} runtime={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        runtime,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    let dir = root.join("docs/implementation/drafts/runtime-release-mutation-surface");
    let pretty =
        |value: serde_json::Value| serde_json::to_string(&value).expect("projection serializes");
    let checks: [(&str, String); 8] = [
        (
            "release-entry-inventory.draft.json",
            pretty(p::release_entry_inventory_json(&root)),
        ),
        (
            "fixture-compilation-boundary.draft.json",
            pretty(p::fixture_compilation_boundary_json()),
        ),
        (
            "genesis-publication-authority.draft.json",
            pretty(p::genesis_publication_authority_json()),
        ),
        (
            "protected-commit-authority.draft.json",
            pretty(p::protected_commit_authority_json()),
        ),
        (
            "maintenance-cleanup-boundary.draft.json",
            pretty(p::maintenance_cleanup_boundary_json()),
        ),
        (
            "store-provenance.draft.json",
            pretty(p::store_provenance_json()),
        ),
        (
            "cross-process-mutation.draft.json",
            pretty(p::cross_process_mutation_json()),
        ),
        (
            "release-readiness.draft.json",
            pretty(p::release_readiness_json()),
        ),
    ];
    for (name, produced) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = &draft == produced;
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("release-mutation-surface-closure projection byte comparison: 8/8");
    println!("  release_readiness = {}", p::release_readiness());
    if p::release_readiness() != "RELEASE_BLOCKED" {
        eprintln!("error: release readiness must remain blocked");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_release_mutation_surface() -> ExitCode {
    use af_spec::runtime_release_mutation_surface as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "release-entry-inventory" => p::release_entry_inventory_json(&repo_root()),
        "fixture-compilation-boundary" => p::fixture_compilation_boundary_json(),
        "genesis-publication-authority" => p::genesis_publication_authority_json(),
        "protected-commit-authority" => p::protected_commit_authority_json(),
        "maintenance-cleanup-boundary" => p::maintenance_cleanup_boundary_json(),
        "store-provenance" => p::store_provenance_json(),
        "cross-process-mutation" => p::cross_process_mutation_json(),
        "release-readiness" => p::release_readiness_json(),
        "oracle-actual" => {
            let verdicts = p::run_release_mutation_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown release-mutation-surface export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

fn cleanup_provenance_check() -> ExitCode {
    use af_spec::runtime_cleanup_provenance as p;
    let root = repo_root();

    let model_errors = p::validate_cleanup_provenance(&root);
    println!(
        "cleanup-provenance-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    let oracle = p::run_cleanup_provenance_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME")
        .count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "cleanup-provenance-closure oracle verdicts: total={} failed={} runtime={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        runtime,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    let dir = root.join("docs/implementation/drafts/runtime-cleanup-provenance");
    let pretty =
        |value: serde_json::Value| serde_json::to_string(&value).expect("projection serializes");
    let checks: [(&str, String); 8] = [
        (
            "mutation-inventory-accounting.draft.json",
            pretty(p::mutation_inventory_accounting_json(&root)),
        ),
        (
            "store-provenance-classification.draft.json",
            pretty(p::store_provenance_classification_json()),
        ),
        (
            "legacy-genesis-cleanup-boundary.draft.json",
            pretty(p::legacy_genesis_boundary_json()),
        ),
        (
            "unlink-revalidation.draft.json",
            pretty(p::unlink_revalidation_json()),
        ),
        (
            "cleanup-authority.draft.json",
            pretty(p::cleanup_authority_json()),
        ),
        (
            "evidence-compatibility.draft.json",
            pretty(p::evidence_compatibility_json(&root)),
        ),
        (
            "testkit-dependency-graph.draft.json",
            pretty(p::testkit_dependency_graph_json(&root)),
        ),
        (
            "release-readiness.draft.json",
            pretty(p::release_readiness_json()),
        ),
    ];
    for (name, produced) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = &draft == produced;
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("cleanup-provenance-closure projection byte comparison: 8/8");
    println!("  release_readiness = {}", p::release_readiness());
    if p::release_readiness() != "RELEASE_BLOCKED" {
        eprintln!("error: release readiness must remain blocked");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_cleanup_provenance() -> ExitCode {
    use af_spec::runtime_cleanup_provenance as p;
    let root = repo_root();
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "mutation-inventory-accounting" => p::mutation_inventory_accounting_json(&root),
        "store-provenance-classification" => p::store_provenance_classification_json(),
        "legacy-genesis-cleanup-boundary" => p::legacy_genesis_boundary_json(),
        "unlink-revalidation" => p::unlink_revalidation_json(),
        "cleanup-authority" => p::cleanup_authority_json(),
        "evidence-compatibility" => p::evidence_compatibility_json(&root),
        "testkit-dependency-graph" => p::testkit_dependency_graph_json(&root),
        "release-readiness" => p::release_readiness_json(),
        "process-ledger" => p::process_observation_ledger_json(&root),
        "oracle-actual" => {
            let verdicts = p::run_cleanup_provenance_oracle(&root);
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown cleanup-provenance export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!(
        "{}",
        serde_json::to_string(&text).expect("projection serializes")
    );
    ExitCode::SUCCESS
}

fn mutation_linearization_check() -> ExitCode {
    use af_spec::runtime_mutation_linearization_evidence as p;
    let root = repo_root();

    let model_errors = p::validate_mutation_linearization(&root);
    println!(
        "mutation-linearization-evidence-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    let oracle = p::run_mutation_linearization_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let runtime = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME")
        .count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "mutation-linearization-evidence-closure oracle verdicts: total={} failed={} runtime={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        runtime,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    let dir = root.join("docs/implementation/drafts/runtime-mutation-linearization-evidence");
    let pretty =
        |value: serde_json::Value| serde_json::to_string(&value).expect("projection serializes");
    let checks: [(&str, String); 8] = [
        (
            "case-execution-provenance.draft.json",
            pretty(p::case_execution_provenance_json(&root)),
        ),
        (
            "process-launch-accounting.draft.json",
            pretty(p::process_launch_accounting_json(&root)),
        ),
        (
            "mutation-source-sites.draft.json",
            pretty(p::mutation_source_sites_json(&root)),
        ),
        (
            "release-reachability.draft.json",
            pretty(p::release_reachability_json(&root)),
        ),
        (
            "cleanup-commit-exclusion.draft.json",
            pretty(p::cleanup_commit_exclusion_json(&root)),
        ),
        (
            "file-identity-and-noop.draft.json",
            pretty(p::file_identity_noop_json(&root)),
        ),
        (
            "evidence-compatibility.draft.json",
            pretty(p::evidence_compatibility_json(&root)),
        ),
        (
            "approval-readiness.draft.json",
            pretty(p::approval_readiness_json(&root)),
        ),
    ];
    for (name, produced) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = &draft == produced;
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("mutation-linearization-evidence-closure projection byte comparison: 8/8");
    println!("  release_readiness = {}", p::release_readiness());
    if p::release_readiness() != "RELEASE_BLOCKED" {
        eprintln!("error: release readiness must remain blocked");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_mutation_linearization() -> ExitCode {
    use af_spec::runtime_mutation_linearization_evidence as p;
    let root = repo_root();
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "case-execution-provenance" => p::case_execution_provenance_json(&root),
        "process-launch-accounting" => p::process_launch_accounting_json(&root),
        "mutation-source-sites" => p::mutation_source_sites_json(&root),
        "release-reachability" => p::release_reachability_json(&root),
        "cleanup-commit-exclusion" => p::cleanup_commit_exclusion_json(&root),
        "file-identity-and-noop" => p::file_identity_noop_json(&root),
        "evidence-compatibility" => p::evidence_compatibility_json(&root),
        "approval-readiness" => p::approval_readiness_json(&root),
        "oracle-actual" => {
            let verdicts = p::run_mutation_linearization_oracle(&root);
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown mutation-linearization export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!(
        "{}",
        serde_json::to_string(&text).expect("projection serializes")
    );
    ExitCode::SUCCESS
}

/// Gate 39: P47 production authority / hostile same-UID boundary evidence.
fn authority_boundary_check() -> ExitCode {
    use af_spec::runtime_authority_boundary_evaluation as p;
    let root = repo_root();

    let model_errors = p::validate_authority_boundary(&root);
    println!(
        "authority-boundary-evaluation model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    let oracle = p::run_authority_boundary_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "authority-boundary-evaluation oracle verdicts: total={} failed={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    let dir = root.join("docs/implementation/drafts/runtime-authority-boundary-evaluation");
    let pretty =
        |value: serde_json::Value| serde_json::to_string(&value).expect("projection serializes");
    let checks: [(&str, String); 6] = [
        (
            "authority-boundary-summary.draft.json",
            pretty(p::projection::authority_boundary_summary_json(&root)),
        ),
        (
            "process-launch-accounting.draft.json",
            pretty(p::projection::process_launch_accounting_json(&root)),
        ),
        (
            "attack-case-inventory.draft.json",
            pretty(p::projection::attack_case_inventory_json(&root)),
        ),
        (
            "host-isolation-capability.draft.json",
            pretty(p::projection::host_isolation_capability_json(&root)),
        ),
        (
            "counterexample-attribution.draft.json",
            pretty(p::projection::counterexample_attribution_json(&root)),
        ),
        (
            "approval-readiness.draft.json",
            pretty(p::projection::approval_readiness_json(&root)),
        ),
    ];
    for (name, produced) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = &draft == produced;
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("authority-boundary-evaluation projection byte comparison: 6/6");
    println!("  release_readiness = {}", p::release_readiness());
    if p::release_readiness() != "RELEASE_BLOCKED" {
        eprintln!("error: release readiness must remain blocked");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_authority_boundary() -> ExitCode {
    use af_spec::runtime_authority_boundary_evaluation::projection as p;
    let root = repo_root();
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "authority-boundary-summary" => p::authority_boundary_summary_json(&root),
        "process-launch-accounting" => p::process_launch_accounting_json(&root),
        "attack-case-inventory" => p::attack_case_inventory_json(&root),
        "host-isolation-capability" => p::host_isolation_capability_json(&root),
        "counterexample-attribution" => p::counterexample_attribution_json(&root),
        "approval-readiness" => p::approval_readiness_json(&root),
        other => {
            eprintln!("unknown authority-boundary export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!(
        "{}",
        serde_json::to_string(&text).expect("projection serializes")
    );
    ExitCode::SUCCESS
}

fn cross_uid_isolation_check() -> ExitCode {
    use af_spec::runtime_cross_uid_isolation_evaluation as p;
    let root = repo_root();

    let model_errors = p::validate_cross_uid_isolation(&root);
    println!(
        "cross-uid-isolation-evaluation model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }

    let oracle = p::run_cross_uid_isolation_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    let process = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME_PROCESS")
        .count();
    let evidence = oracle
        .iter()
        .filter(|v| v.verification_type == "EVIDENCE")
        .count();
    let structural = oracle
        .iter()
        .filter(|v| v.verification_type == "STRUCTURAL")
        .count();
    println!(
        "cross-uid-isolation-evaluation oracle verdicts: total={} failed={} runtime_process={} evidence={} structural={}",
        oracle.len(),
        failed,
        process,
        evidence,
        structural
    );
    if failed != 0 {
        for verdict in oracle.iter().filter(|v| !v.passed) {
            eprintln!("oracle failure {}: {}", verdict.case_id, verdict.detail);
        }
        return ExitCode::FAILURE;
    }

    let dir = root.join("docs/implementation/drafts/runtime-cross-uid-isolation-evaluation");
    let pretty =
        |value: serde_json::Value| serde_json::to_string(&value).expect("projection serializes");
    let checks: [(&str, String); 6] = [
        (
            "cross-uid-isolation-summary.draft.json",
            pretty(p::projection::cross_uid_isolation_summary_json(&root)),
        ),
        (
            "process-launch-accounting.draft.json",
            pretty(p::projection::process_launch_accounting_json(&root)),
        ),
        (
            "condition-case-inventory.draft.json",
            pretty(p::projection::condition_case_inventory_json(&root)),
        ),
        (
            "current-layout-object-inventory.draft.json",
            pretty(p::projection::current_layout_object_inventory_json(&root)),
        ),
        (
            "permission-gate-status.draft.json",
            pretty(p::projection::permission_gate_status_json(&root)),
        ),
        (
            "approval-readiness.draft.json",
            pretty(p::projection::approval_readiness_json(&root)),
        ),
    ];
    for (name, produced) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        let ok = &draft == produced;
        println!("{}: {}", name, if ok { "byte match" } else { "DRIFT" });
        if !ok {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
    }
    println!("cross-uid-isolation-evaluation projection byte comparison: 6/6");
    println!("  release_readiness = {}", p::release_readiness());
    if p::release_readiness() != "RELEASE_BLOCKED" {
        eprintln!("error: release readiness must remain blocked");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_cross_uid_isolation() -> ExitCode {
    use af_spec::runtime_cross_uid_isolation_evaluation::projection as p;
    let root = repo_root();
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "cross-uid-isolation-summary" => p::cross_uid_isolation_summary_json(&root),
        "process-launch-accounting" => p::process_launch_accounting_json(&root),
        "condition-case-inventory" => p::condition_case_inventory_json(&root),
        "current-layout-object-inventory" => p::current_layout_object_inventory_json(&root),
        "permission-gate-status" => p::permission_gate_status_json(&root),
        "approval-readiness" => p::approval_readiness_json(&root),
        other => {
            eprintln!("unknown cross-uid-isolation export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!(
        "{}",
        serde_json::to_string(&text).expect("projection serializes")
    );
    ExitCode::SUCCESS
}

fn export_genesis_authority_continuity() -> ExitCode {
    use af_spec::runtime_genesis_authority_continuity as p;
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "first-commit-entry-inventory" => p::first_commit_entry_inventory_json(),
        "genesis-handoff" => p::genesis_handoff_json(),
        "genesis-lineage" => p::genesis_lineage_json(),
        "gc-retention-roots" => p::gc_retention_root_json(),
        "partial-genesis-resolution" => p::partial_genesis_resolution_json(),
        "replay-ack-receipt" => p::replay_ack_receipt_json(),
        "cross-process-continuity" => p::cross_process_continuity_json(),
        "continuity-sandbox-surface" => p::continuity_sandbox_surface_json(),
        "ghv-registry" => p::ghv_registry_json(),
        "oracle-actual" => {
            let verdicts = p::run_genesis_continuity_oracle(&repo_root());
            match serde_json::to_string_pretty(&verdicts) {
                Ok(json) => {
                    print!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("oracle-actual serialization failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        other => {
            eprintln!("unknown genesis-authority-continuity export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!("{text}");
    ExitCode::SUCCESS
}

/// Gate 41: development-acceptance evidence epoch publication.
fn evidence_epoch_check() -> ExitCode {
    use af_spec::runtime_evidence_epoch_publication as p;
    let root = repo_root();
    let model_errors = p::validate_evidence_epoch(&root);
    println!(
        "evidence-epoch-publication-closure model validation errors: {}",
        model_errors.len()
    );
    if !model_errors.is_empty() {
        for error in &model_errors {
            eprintln!("error: {error}");
        }
        return ExitCode::FAILURE;
    }
    let oracle = p::run_evidence_epoch_oracle(&root);
    let failed = oracle.iter().filter(|verdict| !verdict.passed).count();
    println!(
        "evidence-epoch-publication-closure oracle verdicts: total={} failed={}",
        oracle.len(),
        failed
    );
    if failed != 0 {
        return ExitCode::FAILURE;
    }
    let loaded = af_audit_runtime::evidence_epoch::PublishedGeneration::load(
        &root.join(p::EVIDENCE_RELATIVE),
        p::GENERATION_ID,
    );
    let Ok(loaded) = loaded else {
        eprintln!("error: canonical generation is not loadable");
        return ExitCode::FAILURE;
    };
    println!(
        "logical_launch_ids_scheduling_independent = true\nassertions_minting_launches = 0\nduplicate_launch_id_conflicts = 0\norphan_assertions = 0\ngeneration_identity_verified = true\nledger_sidecar_same_generation = true\noracle_bindings_same_generation = true\nmixed_generation_acceptances = 0\npartial_publication_acceptances = 0\npublished_artifact_digest_mismatches = 0\nsource_tree_binding_verified = true\nconcurrent_generation_collisions = 0\nprocess_launch_count = {}\nprocess_assertion_count = {}\nruntime_cases_without_actual = 0\nprocess_cases_without_launch = 0\nhistorical_frozen_artifact_changes = 0\ntestkit_release_dependency = false\npower_loss_durability_verified = false\nhostile_same_uid_protection_verified = false\nrelease_readiness = {}",
        loaded.launch_count(),
        loaded.assertion_count(),
        p::release_readiness()
    );
    let dir = root.join("docs/implementation/drafts/runtime-evidence-epoch-publication");
    let pretty =
        |value: serde_json::Value| serde_json::to_string(&value).expect("projection serializes");
    let checks: [(&str, String); 8] = [
        (
            "logical-launch-identity.draft.json",
            pretty(p::projection::logical_launch_identity_json(&root)),
        ),
        (
            "case-execution-binding.draft.json",
            pretty(p::projection::case_execution_binding_json(&root)),
        ),
        (
            "generation-manifest.draft.json",
            pretty(p::projection::generation_manifest_json(&root)),
        ),
        (
            "artifact-publication.draft.json",
            pretty(p::projection::artifact_publication_json(&root)),
        ),
        (
            "mixed-generation-rejection.draft.json",
            pretty(p::projection::mixed_generation_rejection_json(&root)),
        ),
        (
            "concurrent-regeneration.draft.json",
            pretty(p::projection::concurrent_regeneration_json(&root)),
        ),
        (
            "historical-compatibility.draft.json",
            pretty(p::projection::historical_compatibility_json(&root)),
        ),
        (
            "approval-readiness.draft.json",
            pretty(p::projection::approval_readiness_json(&root)),
        ),
    ];
    for (name, produced) in &checks {
        let path = dir.join(name);
        let Ok(draft) = std::fs::read_to_string(&path) else {
            eprintln!("error [projection]: draft missing at {}", path.display());
            return ExitCode::FAILURE;
        };
        if &draft != produced {
            eprintln!("error [projection]: {name} draft differs from generated output");
            return ExitCode::FAILURE;
        }
        println!("{name}: byte match");
    }
    println!("evidence-epoch-publication-closure projection byte comparison: 8/8");
    if p::release_readiness() != "RELEASE_BLOCKED" {
        eprintln!("error: release readiness must remain blocked");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn export_evidence_epoch() -> ExitCode {
    use af_spec::runtime_evidence_epoch_publication::projection as p;
    let root = repo_root();
    let kind = std::env::args().nth(3).unwrap_or_else(|| {
        eprintln!("missing export kind");
        std::process::exit(2);
    });
    let text = match kind.as_str() {
        "logical-launch-identity" => p::logical_launch_identity_json(&root),
        "case-execution-binding" => p::case_execution_binding_json(&root),
        "generation-manifest" => p::generation_manifest_json(&root),
        "artifact-publication" => p::artifact_publication_json(&root),
        "mixed-generation-rejection" => p::mixed_generation_rejection_json(&root),
        "concurrent-regeneration" => p::concurrent_regeneration_json(&root),
        "historical-compatibility" => p::historical_compatibility_json(&root),
        "approval-readiness" => p::approval_readiness_json(&root),
        other => {
            eprintln!("unknown evidence-epoch export {other:?}");
            return ExitCode::from(2);
        }
    };
    print!(
        "{}",
        serde_json::to_string(&text).expect("projection serializes")
    );
    ExitCode::SUCCESS
}
