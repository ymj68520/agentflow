//! P10 Runtime Contract Validator.
//!
//! Validates the hand-authored [`crate::runtime_contracts`] inventory against
//! the frozen registries, the closed vocabularies and (in repo mode) the
//! on-disk code/test evidence. The validator only checks: it never writes a
//! registry, allocates an ABI number or rematerializes a staging snapshot.
//!
//! Every failure is a typed [`RuntimeContractError`] with a stable
//! [`RuntimeContractError::code`]; negative tests assert on those codes,
//! never on prose.

use crate::fs;
use crate::runtime_contracts::{
    Approval, AuthorityPlane, CompatibilityStatus, ContractGroup, ContractRecord, DigestStatus,
    E2E_COVERAGE, E2eClass, EXPECTED_CONTRACT_COUNT, FAIL_CLOSED_DUTY, FieldStatus, GoldenStatus,
    INVARIANT_CHAINS, IdentityStatus, InvariantChain, KNOWN_CONFLICTS, NormativeStatus,
    ORACLE_GAPS, OracleStatus, SchemaSource, VOCABULARY_BINDINGS, VocabularyBinding,
    VocabularyKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Error vocabulary
// ---------------------------------------------------------------------------

/// Typed validation failures. Codes are stable machine identifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeContractError {
    /// RCV-001: contract id appears twice.
    DuplicateContractId {
        /// The duplicated id.
        contract_id: String,
    },
    /// RCV-002: source citation missing or malformed.
    SourceNotTraceable {
        /// Contract id.
        contract_id: String,
        /// Offending citation.
        source: String,
    },
    /// RCV-003: inventory count/coverage drifted from the pinned baseline.
    InventoryDrift {
        /// Human detail.
        detail: String,
    },
    /// RCV-004: frozen status claimed without a registered machine source.
    FrozenSchemaWithoutRegistration {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-005: a draft/internal artifact is presented as frozen.
    DraftPretendsFrozen {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-006: machine-field gap without an explicit blocking reason.
    FieldGapUnacknowledged {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-007: unknown durable variant lacks fail-closed evidence.
    UnknownDurableVariantGuard {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-008: a closed vocabulary (13/22/11/5) drifted.
    ClosedVocabularyDrift {
        /// Vocabulary kind token.
        vocabulary: String,
        /// Human detail.
        detail: String,
    },
    /// RCV-009: digest domain is not in the frozen registry.
    UnregisteredDigestDomain {
        /// Contract id.
        contract_id: String,
        /// Offending domain.
        domain: String,
    },
    /// RCV-010: internal SHA-256 is presented as a formal canonical digest.
    InternalSha2MarkedCanonical {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-011: an internal Rust type is declared as a registered AFIDL.
    InternalTypeDeclaredAfidl {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-012: a draft/blocked golden is presented as frozen.
    DraftGoldenMarkedFrozen {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-013: release evidence (code/test/compatibility) is missing.
    MissingEvidence {
        /// Contract id.
        contract_id: String,
        /// What is missing.
        expected: String,
    },
    /// RCV-014: an unauthorized registry/staging mutation is visible.
    UnauthorizedRegistryMutation {
        /// Human detail.
        detail: String,
    },
    /// RCV-015: a conflicted contract is not linked to the conflict register.
    ConflictNotTracked {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-016: an invariant chain is broken or lacks evidence.
    BrokenInvariantChain {
        /// Chain id.
        chain_id: String,
        /// Human detail.
        detail: String,
    },
    /// RCV-017: the referenced AFIDL family is not registered.
    UnknownAfidlReference {
        /// Contract id.
        contract_id: String,
        /// Offending family.
        family: String,
    },
    /// RCV-018: the referenced RuleId is not in the frozen registry.
    UnknownRuleReference {
        /// Contract id.
        contract_id: String,
        /// Offending rule.
        rule_id: String,
    },
    /// RCV-019: a frozen contract has no golden oracle.
    GoldenOracleMissing {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-020: compatibility evidence is missing for a frozen contract.
    CompatibilityEvidenceMissing {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-021: a frozen contract declares no schema source.
    MissingSchemaSource {
        /// Contract id.
        contract_id: String,
    },
    /// RCV-022: the JSON projection drifted from the embedded inventory.
    ProjectionDrift {
        /// Human detail.
        detail: String,
    },
    /// RCV-023: the P3 PlanCore publish gate is being bypassed.
    PublishGateBypass {
        /// Human detail.
        detail: String,
    },
    /// RCV-024: a runtime dependency does not resolve to a contract id.
    DependencyMissing {
        /// Contract id.
        contract_id: String,
        /// Missing dependency id.
        missing: String,
    },
    /// RCV-025: a DURABLE/PRODUCTION verification is claimed without a backend.
    UnverifiedProductionClaim {
        /// Chain id.
        chain_id: String,
    },
}

impl RuntimeContractError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            RuntimeContractError::DuplicateContractId { .. } => "RCV-001",
            RuntimeContractError::SourceNotTraceable { .. } => "RCV-002",
            RuntimeContractError::InventoryDrift { .. } => "RCV-003",
            RuntimeContractError::FrozenSchemaWithoutRegistration { .. } => "RCV-004",
            RuntimeContractError::DraftPretendsFrozen { .. } => "RCV-005",
            RuntimeContractError::FieldGapUnacknowledged { .. } => "RCV-006",
            RuntimeContractError::UnknownDurableVariantGuard { .. } => "RCV-007",
            RuntimeContractError::ClosedVocabularyDrift { .. } => "RCV-008",
            RuntimeContractError::UnregisteredDigestDomain { .. } => "RCV-009",
            RuntimeContractError::InternalSha2MarkedCanonical { .. } => "RCV-010",
            RuntimeContractError::InternalTypeDeclaredAfidl { .. } => "RCV-011",
            RuntimeContractError::DraftGoldenMarkedFrozen { .. } => "RCV-012",
            RuntimeContractError::MissingEvidence { .. } => "RCV-013",
            RuntimeContractError::UnauthorizedRegistryMutation { .. } => "RCV-014",
            RuntimeContractError::ConflictNotTracked { .. } => "RCV-015",
            RuntimeContractError::BrokenInvariantChain { .. } => "RCV-016",
            RuntimeContractError::UnknownAfidlReference { .. } => "RCV-017",
            RuntimeContractError::UnknownRuleReference { .. } => "RCV-018",
            RuntimeContractError::GoldenOracleMissing { .. } => "RCV-019",
            RuntimeContractError::CompatibilityEvidenceMissing { .. } => "RCV-020",
            RuntimeContractError::MissingSchemaSource { .. } => "RCV-021",
            RuntimeContractError::ProjectionDrift { .. } => "RCV-022",
            RuntimeContractError::PublishGateBypass { .. } => "RCV-023",
            RuntimeContractError::DependencyMissing { .. } => "RCV-024",
            RuntimeContractError::UnverifiedProductionClaim { .. } => "RCV-025",
        }
    }

    /// Snake-case kind, parallel to [`crate::SpecError::kind`].
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            RuntimeContractError::DuplicateContractId { .. } => "duplicate_contract_id",
            RuntimeContractError::SourceNotTraceable { .. } => "source_not_traceable",
            RuntimeContractError::InventoryDrift { .. } => "inventory_drift",
            RuntimeContractError::FrozenSchemaWithoutRegistration { .. } => {
                "frozen_schema_without_registration"
            }
            RuntimeContractError::DraftPretendsFrozen { .. } => "draft_pretends_frozen",
            RuntimeContractError::FieldGapUnacknowledged { .. } => "field_gap_unacknowledged",
            RuntimeContractError::UnknownDurableVariantGuard { .. } => {
                "unknown_durable_variant_guard"
            }
            RuntimeContractError::ClosedVocabularyDrift { .. } => "closed_vocabulary_drift",
            RuntimeContractError::UnregisteredDigestDomain { .. } => "unregistered_digest_domain",
            RuntimeContractError::InternalSha2MarkedCanonical { .. } => {
                "internal_sha2_marked_canonical"
            }
            RuntimeContractError::InternalTypeDeclaredAfidl { .. } => {
                "internal_type_declared_afidl"
            }
            RuntimeContractError::DraftGoldenMarkedFrozen { .. } => "draft_golden_marked_frozen",
            RuntimeContractError::MissingEvidence { .. } => "missing_evidence",
            RuntimeContractError::UnauthorizedRegistryMutation { .. } => {
                "unauthorized_registry_mutation"
            }
            RuntimeContractError::ConflictNotTracked { .. } => "conflict_not_tracked",
            RuntimeContractError::BrokenInvariantChain { .. } => "broken_invariant_chain",
            RuntimeContractError::UnknownAfidlReference { .. } => "unknown_afidl_reference",
            RuntimeContractError::UnknownRuleReference { .. } => "unknown_rule_reference",
            RuntimeContractError::GoldenOracleMissing { .. } => "golden_oracle_missing",
            RuntimeContractError::CompatibilityEvidenceMissing { .. } => {
                "compatibility_evidence_missing"
            }
            RuntimeContractError::MissingSchemaSource { .. } => "missing_schema_source",
            RuntimeContractError::ProjectionDrift { .. } => "projection_drift",
            RuntimeContractError::PublishGateBypass { .. } => "publish_gate_bypass",
            RuntimeContractError::DependencyMissing { .. } => "dependency_missing",
            RuntimeContractError::UnverifiedProductionClaim { .. } => "unverified_production_claim",
        }
    }
}

impl std::fmt::Display for RuntimeContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for RuntimeContractError {}

// ---------------------------------------------------------------------------
// Validation context
// ---------------------------------------------------------------------------

/// Prefixes that would indicate an unauthorized runtime-wire AFIDL family.
/// No such family may be registered without an explicit artifact phase.
pub const RUNTIME_WIRE_PREFIXES: &[&str] = &[
    "agentflow.runtime.",
    "agentflow.journal.",
    "agentflow.turn.",
    "agentflow.outbox.",
    "agentflow.appendturn.",
    "agentflow.runmanifest.",
];

/// The frozen inputs a validation run is checked against.
#[derive(Debug, Clone, Default)]
pub struct ValidationContext {
    /// All registered SpecificationIds.
    pub registered_specifications: BTreeSet<String>,
    /// All registered RuleIds.
    pub registered_rules: BTreeSet<String>,
    /// All frozen hash-domain registry names.
    pub hash_domains: BTreeSet<String>,
    /// Whether an OPCODE rule area was registered (must stay false: C-4).
    pub opcode_area_registered: bool,
    /// Whether every runtime-golden entry is still `draft_blocked`.
    pub runtime_golden_draft_blocked: bool,
    /// Runtime-wire families that appeared in the registry (must stay empty).
    pub unauthorized_runtime_families: Vec<String>,
    /// Whether a real durable backend has been verified (always false today).
    pub durable_backend_verified: bool,
}

impl ValidationContext {
    /// Loads the context from the real repository registries.
    ///
    /// # Errors
    /// Propagates registry read/parse errors as [`crate::SpecError`].
    pub fn repo(root: &Path) -> Result<Self, crate::SpecError> {
        let specs_value = fs::load_canonical_json(root, "spec/registry/specifications.json")?;
        let specs_file: crate::model::SpecificationsFile =
            fs::from_value(specs_value, "spec/registry/specifications.json")?;
        let mut registered_specifications = BTreeSet::new();
        let mut unauthorized_runtime_families = Vec::new();
        for entry in &specs_file.specifications {
            registered_specifications.insert(entry.specification_id.clone());
            if RUNTIME_WIRE_PREFIXES
                .iter()
                .any(|prefix| entry.specification_id.starts_with(prefix))
            {
                unauthorized_runtime_families.push(entry.specification_id.clone());
            }
        }

        let rules_value = fs::load_canonical_json(root, "spec/registry/rules.json")?;
        let rules_file: crate::model::RulesFile =
            fs::from_value(rules_value, "spec/registry/rules.json")?;
        let registered_rules = rules_file
            .rules
            .iter()
            .map(|rule| rule.rule_id.clone())
            .collect();

        let domains_value = fs::load_plain_json(root, "spec/tables/hash-domains.json")?;
        let mut hash_domains = BTreeSet::new();
        if let Some(array) = domains_value.get("domains").and_then(|d| d.as_array()) {
            for entry in array {
                if let Some(domain) = entry.get("domain").and_then(|d| d.as_str()) {
                    hash_domains.insert(domain.to_string());
                }
            }
        }

        let areas_value = fs::load_plain_json(root, "spec/tables/rule-areas.json")?;
        let opcode_area_registered = areas_value
            .get("areas")
            .and_then(|a| a.as_array())
            .is_some_and(|areas| {
                areas
                    .iter()
                    .filter_map(|a| a.get("area").and_then(|x| x.as_str()))
                    .any(|area| area == "OPCODE")
            });

        let golden_value =
            fs::load_plain_json(root, "spec/conformance/opcode/runtime-golden.json")?;
        let runtime_golden_draft_blocked = golden_value
            .get("cases")
            .and_then(|c| c.as_array())
            .is_some_and(|cases| {
                !cases.is_empty()
                    && cases
                        .iter()
                        .filter_map(|c| c.get("status").and_then(|s| s.as_str()))
                        .all(|status| status == "draft_blocked")
            });

        Ok(ValidationContext {
            registered_specifications,
            registered_rules,
            hash_domains,
            opcode_area_registered,
            runtime_golden_draft_blocked,
            unauthorized_runtime_families,
            durable_backend_verified: false,
        })
    }

    /// A permissive fixture for structural unit tests: every cited family,
    /// rule and domain resolves, and no registry guard is tripped.
    #[must_use]
    pub fn permissive_fixture() -> Self {
        ValidationContext {
            runtime_golden_draft_blocked: true,
            hash_domains: af_core::DigestDomain::ALL
                .iter()
                .map(|domain| domain.as_str().to_string())
                .collect(),
            ..ValidationContext::default()
        }
    }
}

// ---------------------------------------------------------------------------
// Evidence surface (repo mode)
// ---------------------------------------------------------------------------

/// On-disk code and test evidence, gathered once per repo validation run.
#[derive(Debug, Clone)]
pub struct EvidenceSurface {
    /// Repository root, used to read test files by repo-relative path.
    root: PathBuf,
    /// Crate directory name (`af-durability`) -> concatenated Rust source.
    crate_sources: BTreeMap<String, String>,
    /// Repo-relative test file paths.
    test_files: BTreeSet<String>,
}

impl EvidenceSurface {
    /// Walks `crates/*/src` and `crates/*/tests` under `root`.
    #[must_use]
    pub fn repo(root: &Path) -> Self {
        let mut surface = EvidenceSurface {
            root: root.to_path_buf(),
            crate_sources: BTreeMap::new(),
            test_files: BTreeSet::new(),
        };
        let workspace_crates = root.join("crates");
        let Ok(entries) = std::fs::read_dir(&workspace_crates) else {
            return surface;
        };
        for entry in entries.flatten() {
            let crate_dir = entry.path();
            if !crate_dir.is_dir() {
                continue;
            }
            let Some(crate_name) = crate_dir.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let mut source = String::new();
            collect_rust(&crate_dir.join("src"), &mut source);
            surface.crate_sources.insert(crate_name.to_string(), source);
            collect_test_files(&crate_dir.join("tests"), root, &mut surface.test_files);
        }
        surface
    }

    /// Whether a `crate::Symbol` string has a defining occurrence in src.
    #[must_use]
    pub fn symbol_exists(&self, symbol: &str) -> bool {
        let Some((crate_token, tail)) = symbol.split_once("::") else {
            return false;
        };
        let crate_dir = crate_token.replace('_', "-");
        let Some(needle) = tail.rsplit("::").next() else {
            return false;
        };
        self.crate_sources
            .get(&crate_dir)
            .is_some_and(|source| source.contains(needle))
    }

    /// Whether the repo-relative test file exists.
    #[must_use]
    pub fn test_exists(&self, repo_relative: &str) -> bool {
        self.test_files.contains(repo_relative)
    }

    /// Whether a test file contains a textual needle (e.g. `nknown`).
    #[must_use]
    pub fn test_mentions(&self, repo_relative: &str, needle: &str) -> bool {
        std::fs::read_to_string(self.root.join(repo_relative))
            .is_ok_and(|text| text.contains(needle))
    }
}

fn collect_rust(dir: &Path, out: &mut String) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rust(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            if let Ok(text) = std::fs::read_to_string(&path) {
                out.push_str(&text);
                out.push('\n');
            }
        }
    }
}

fn collect_test_files(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_test_files(&path, root, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
            && let Ok(relative) = path.strip_prefix(root)
        {
            out.insert(
                relative
                    .iter()
                    .map(|part| part.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Report and entry point
// ---------------------------------------------------------------------------

/// Collected findings of one validator run.
#[derive(Debug, Clone, Default)]
pub struct ValidationReport {
    /// Typed errors; empty means the inventory is valid.
    pub errors: Vec<RuntimeContractError>,
    /// Non-blocking observations.
    pub warnings: Vec<String>,
    /// Number of contracts checked.
    pub contracts_checked: usize,
    /// Number of invariant chains checked.
    pub chains_checked: usize,
}

impl ValidationReport {
    /// Whether no error was found.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Validates an arbitrary inventory slice against the context and optional
/// evidence surface.
#[must_use]
pub fn validate(
    records: &[ContractRecord],
    context: &ValidationContext,
    surface: Option<&EvidenceSurface>,
) -> ValidationReport {
    let mut report = ValidationReport {
        contracts_checked: records.len(),
        chains_checked: INVARIANT_CHAINS.len(),
        ..ValidationReport::default()
    };

    validate_inventory_shape(records, &mut report);
    let ids: BTreeSet<&str> = records.iter().map(|r| r.contract_id).collect();

    for record in records {
        validate_record(record, context, surface, &ids, &mut report);
    }

    validate_vocabulary(&mut report);
    validate_fail_closed_duty(records, surface, &mut report);
    validate_chains(surface, &ids, &mut report);
    validate_conflicts(records, &mut report);
    validate_context_guards(context, &mut report);
    validate_e2e_claims(context, &mut report);
    validate_oracle_gaps(&ids, &mut report);

    report
}

/// Full repo-mode validation over the embedded inventory.
///
/// # Errors
/// Propagates registry read errors.
pub fn validate_repo(root: &Path) -> Result<ValidationReport, crate::SpecError> {
    let context = ValidationContext::repo(root)?;
    let surface = EvidenceSurface::repo(root);
    Ok(validate(
        crate::runtime_contracts::CONTRACT_INVENTORY,
        &context,
        Some(&surface),
    ))
}

// ---------------------------------------------------------------------------
// Checks
// ---------------------------------------------------------------------------

fn validate_inventory_shape(records: &[ContractRecord], report: &mut ValidationReport) {
    if records.is_empty() {
        report.errors.push(RuntimeContractError::InventoryDrift {
            detail: "contract inventory is empty".to_string(),
        });
        return;
    }
    if records.len() != EXPECTED_CONTRACT_COUNT {
        report.errors.push(RuntimeContractError::InventoryDrift {
            detail: format!(
                "inventory holds {} contracts, pinned baseline is {}",
                records.len(),
                EXPECTED_CONTRACT_COUNT
            ),
        });
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for record in records {
        if !seen.insert(record.contract_id) {
            report
                .errors
                .push(RuntimeContractError::DuplicateContractId {
                    contract_id: record.contract_id.to_string(),
                });
        }
    }
    let groups = crate::runtime_contracts::inventory_groups();
    for (group, count) in groups {
        if count == 0 {
            report.errors.push(RuntimeContractError::InventoryDrift {
                detail: format!("group {} has no contracts", group.as_str()),
            });
        }
    }
}

fn validate_record(
    record: &ContractRecord,
    context: &ValidationContext,
    surface: Option<&EvidenceSurface>,
    ids: &BTreeSet<&str>,
    report: &mut ValidationReport,
) {
    let id = record.contract_id;

    // RCV-002: every source citation must be present and well-formed.
    if record.source_sections.is_empty() {
        report
            .errors
            .push(RuntimeContractError::SourceNotTraceable {
                contract_id: id.to_string(),
                source: "<empty>".to_string(),
            });
    } else {
        for source in record.source_sections {
            if !is_well_formed_citation(source) {
                report
                    .errors
                    .push(RuntimeContractError::SourceNotTraceable {
                        contract_id: id.to_string(),
                        source: (*source).to_string(),
                    });
            }
        }
    }

    validate_schema(record, context, report);
    validate_digest(record, context, report);
    validate_gaps_and_golden(record, report);
    validate_conflict_link(record, report);

    // RCV-018: rule references must resolve.
    for rule_id in record.rule_refs {
        if !context.registered_rules.contains(*rule_id) {
            report
                .errors
                .push(RuntimeContractError::UnknownRuleReference {
                    contract_id: id.to_string(),
                    rule_id: (*rule_id).to_string(),
                });
        }
    }

    // RCV-024: dependency ids must resolve inside the inventory.
    for dependency in record.runtime_dependencies {
        if !ids.contains(dependency) {
            report.errors.push(RuntimeContractError::DependencyMissing {
                contract_id: id.to_string(),
                missing: (*dependency).to_string(),
            });
        }
    }

    // RCV-013: implemented contracts must carry code and test evidence.
    match record.normative_status {
        NormativeStatus::InternalModel | NormativeStatus::ReferenceOnly => {
            if record.code_symbols.is_empty() {
                report.errors.push(RuntimeContractError::MissingEvidence {
                    contract_id: id.to_string(),
                    expected: "code_symbols".to_string(),
                });
            }
            if record.tests.is_empty() {
                report.errors.push(RuntimeContractError::MissingEvidence {
                    contract_id: id.to_string(),
                    expected: "tests".to_string(),
                });
            }
        }
        NormativeStatus::Missing => {
            if !record.code_symbols.is_empty() {
                report.warnings.push(format!(
                    "contract {id} is MISSING but lists code symbols; downgrade to INTERNAL_MODEL"
                ));
            }
        }
        NormativeStatus::FrozenMachineDefined
        | NormativeStatus::NormativeSemanticsOnly
        | NormativeStatus::Conflicted => {}
    }

    if let Some(surface) = surface {
        for symbol in record.code_symbols {
            if !surface.symbol_exists(symbol) {
                report.errors.push(RuntimeContractError::MissingEvidence {
                    contract_id: id.to_string(),
                    expected: format!("symbol {symbol} not found in crate sources"),
                });
            }
        }
        for test in record.tests {
            if !surface.test_exists(test) {
                report.errors.push(RuntimeContractError::MissingEvidence {
                    contract_id: id.to_string(),
                    expected: format!("test file {test} not found"),
                });
            }
        }
    }
}

fn validate_schema(
    record: &ContractRecord,
    context: &ValidationContext,
    report: &mut ValidationReport,
) {
    let id = record.contract_id;
    match record.schema_source {
        SchemaSource::RegisteredAfidl(family) => {
            if !context.registered_specifications.contains(family) {
                report
                    .errors
                    .push(RuntimeContractError::UnknownAfidlReference {
                        contract_id: id.to_string(),
                        family: family.to_string(),
                    });
            }
            if record.field_status != FieldStatus::FieldLevelAfidlFrozen {
                report
                    .errors
                    .push(RuntimeContractError::InternalTypeDeclaredAfidl {
                        contract_id: id.to_string(),
                    });
            }
            if record.normative_status != NormativeStatus::FrozenMachineDefined {
                report
                    .errors
                    .push(RuntimeContractError::DraftPretendsFrozen {
                        contract_id: id.to_string(),
                    });
            }
        }
        SchemaSource::NonNormativeDraft => {
            if record.normative_status == NormativeStatus::FrozenMachineDefined
                || record.field_status == FieldStatus::FieldLevelAfidlFrozen
            {
                report
                    .errors
                    .push(RuntimeContractError::DraftPretendsFrozen {
                        contract_id: id.to_string(),
                    });
            }
        }
        SchemaSource::None => {
            if record.normative_status == NormativeStatus::FrozenMachineDefined {
                report
                    .errors
                    .push(RuntimeContractError::MissingSchemaSource {
                        contract_id: id.to_string(),
                    });
            }
            if record.field_status == FieldStatus::FieldLevelAfidlFrozen {
                report
                    .errors
                    .push(RuntimeContractError::FrozenSchemaWithoutRegistration {
                        contract_id: id.to_string(),
                    });
            }
        }
    }

    // Full frozen gate: a FROZEN_MACHINE_DEFINED contract must clear every
    // machine-evidence condition. Nothing in the current inventory may pass.
    if record.normative_status == NormativeStatus::FrozenMachineDefined {
        if !matches!(record.schema_source, SchemaSource::RegisteredAfidl(_)) {
            report
                .errors
                .push(RuntimeContractError::FrozenSchemaWithoutRegistration {
                    contract_id: id.to_string(),
                });
        }
        if record.golden_status != GoldenStatus::GoldenFrozen {
            report
                .errors
                .push(RuntimeContractError::GoldenOracleMissing {
                    contract_id: id.to_string(),
                });
        }
        if record.compatibility_status != CompatibilityStatus::FrozenCompatible {
            report
                .errors
                .push(RuntimeContractError::CompatibilityEvidenceMissing {
                    contract_id: id.to_string(),
                });
        }
        if !record.blocking_reason.is_empty() {
            report
                .errors
                .push(RuntimeContractError::FrozenSchemaWithoutRegistration {
                    contract_id: id.to_string(),
                });
        }
    }
}

fn validate_digest(
    record: &ContractRecord,
    context: &ValidationContext,
    report: &mut ValidationReport,
) {
    let id = record.contract_id;
    if let Some(domain) = record.formal_digest_domain {
        if !context.hash_domains.contains(domain) {
            report
                .errors
                .push(RuntimeContractError::UnregisteredDigestDomain {
                    contract_id: id.to_string(),
                    domain: domain.to_string(),
                });
        }
    }
    if record.digest_status == DigestStatus::FormalHashV1 && record.formal_digest_domain.is_none() {
        report
            .errors
            .push(RuntimeContractError::InternalSha2MarkedCanonical {
                contract_id: id.to_string(),
            });
    }
    if record.digest_status == DigestStatus::InternalSha256Only
        && record.golden_status == GoldenStatus::GoldenFrozen
    {
        report
            .errors
            .push(RuntimeContractError::InternalSha2MarkedCanonical {
                contract_id: id.to_string(),
            });
    }
    if record.golden_status == GoldenStatus::GoldenFrozen
        && record.normative_status != NormativeStatus::FrozenMachineDefined
    {
        report
            .errors
            .push(RuntimeContractError::DraftGoldenMarkedFrozen {
                contract_id: id.to_string(),
            });
    }
}

fn validate_gaps_and_golden(record: &ContractRecord, report: &mut ValidationReport) {
    let id = record.contract_id;
    if record.field_status != FieldStatus::FieldLevelAfidlFrozen
        && record.blocking_reason.trim().is_empty()
        && record.normative_status != NormativeStatus::FrozenMachineDefined
    {
        report
            .errors
            .push(RuntimeContractError::FieldGapUnacknowledged {
                contract_id: id.to_string(),
            });
    }
    if record.identity_status == IdentityStatus::Missing
        && record.normative_status == NormativeStatus::FrozenMachineDefined
    {
        report
            .errors
            .push(RuntimeContractError::FrozenSchemaWithoutRegistration {
                contract_id: id.to_string(),
            });
    }
    if record.plane == AuthorityPlane::CrossCutting && record.group != ContractGroup::M1 {
        report.warnings.push(format!(
            "contract {id} uses the CROSS_CUTTING plane outside the tooling group"
        ));
    }
}

fn validate_conflict_link(record: &ContractRecord, report: &mut ValidationReport) {
    if record.normative_status != NormativeStatus::Conflicted {
        return;
    }
    let tracked = KNOWN_CONFLICTS
        .iter()
        .any(|conflict| record.blocking_reason.contains(conflict.conflict_id));
    if !tracked {
        report
            .errors
            .push(RuntimeContractError::ConflictNotTracked {
                contract_id: record.contract_id.to_string(),
            });
    }
}

fn validate_vocabulary(report: &mut ValidationReport) {
    report.errors.extend(vocabulary_errors(VOCABULARY_BINDINGS));
}

/// Pure closed-vocabulary drift check, exposed for fault-injection tests.
#[must_use]
pub fn vocabulary_errors(bindings: &[VocabularyBinding]) -> Vec<RuntimeContractError> {
    let expected: [(VocabularyKind, &[&str]); 4] = [
        (
            VocabularyKind::Opcode,
            &crate::opcodes::FROZEN_OPCODES as &[&str],
        ),
        (
            VocabularyKind::JournalEvent,
            &crate::opcodes::JOURNAL_EVENT_FAMILY as &[&str],
        ),
        (
            VocabularyKind::RuntimeCommand,
            &crate::opcodes::RUNTIME_COMMANDS as &[&str],
        ),
        (
            VocabularyKind::InternalDecision,
            &crate::opcodes::INTERNAL_DECISIONS as &[&str],
        ),
    ];
    let mut errors = Vec::new();
    let mut kinds_seen: BTreeSet<VocabularyKind> = BTreeSet::new();
    for VocabularyBinding {
        contract_id,
        kind,
        members,
    } in bindings
    {
        if !kinds_seen.insert(*kind) {
            errors.push(RuntimeContractError::ClosedVocabularyDrift {
                vocabulary: kind.as_str().to_string(),
                detail: format!("vocabulary has multiple owners; first contract {contract_id}"),
            });
            continue;
        }
        let Some((_, frozen)) = expected.iter().find(|(k, _)| k == kind) else {
            continue;
        };
        if members != frozen {
            errors.push(RuntimeContractError::ClosedVocabularyDrift {
                vocabulary: kind.as_str().to_string(),
                detail: format!(
                    "contract {contract_id} members {} != frozen set {}",
                    members.len(),
                    frozen.len()
                ),
            });
        }
    }
    for (kind, _) in &expected {
        if !kinds_seen.contains(kind) {
            errors.push(RuntimeContractError::ClosedVocabularyDrift {
                vocabulary: kind.as_str().to_string(),
                detail: "no contract owns this frozen vocabulary".to_string(),
            });
        }
    }
    errors
}

fn validate_fail_closed_duty(
    records: &[ContractRecord],
    surface: Option<&EvidenceSurface>,
    report: &mut ValidationReport,
) {
    let ids: BTreeSet<&str> = records.iter().map(|r| r.contract_id).collect();
    for (contract_id, test_file) in FAIL_CLOSED_DUTY {
        if !ids.contains(contract_id) {
            report
                .errors
                .push(RuntimeContractError::UnknownDurableVariantGuard {
                    contract_id: (*contract_id).to_string(),
                });
            continue;
        }
        if let Some(surface) = surface {
            if !surface.test_exists(test_file) || !surface.test_mentions(test_file, "nknown") {
                report
                    .errors
                    .push(RuntimeContractError::UnknownDurableVariantGuard {
                        contract_id: (*contract_id).to_string(),
                    });
            }
        }
    }
}

fn validate_chains(
    surface: Option<&EvidenceSurface>,
    ids: &BTreeSet<&str>,
    report: &mut ValidationReport,
) {
    let mut chain_ids: BTreeSet<&str> = BTreeSet::new();
    for InvariantChain {
        chain_id,
        statement,
        links,
        evidence_tests,
    } in INVARIANT_CHAINS
    {
        if !chain_ids.insert(chain_id) {
            report
                .errors
                .push(RuntimeContractError::BrokenInvariantChain {
                    chain_id: (*chain_id).to_string(),
                    detail: "duplicate chain id".to_string(),
                });
        }
        if statement.trim().is_empty() || links.len() < 3 {
            report
                .errors
                .push(RuntimeContractError::BrokenInvariantChain {
                    chain_id: (*chain_id).to_string(),
                    detail: "chain needs a statement and at least three links".to_string(),
                });
        }
        for link in *links {
            if !ids.contains(link) {
                report
                    .errors
                    .push(RuntimeContractError::BrokenInvariantChain {
                        chain_id: (*chain_id).to_string(),
                        detail: format!("link {link} is not an inventory contract"),
                    });
            }
        }
        if let Some(surface) = surface {
            for test in *evidence_tests {
                if !surface.test_exists(test) {
                    report
                        .errors
                        .push(RuntimeContractError::BrokenInvariantChain {
                            chain_id: (*chain_id).to_string(),
                            detail: format!("evidence test {test} not found"),
                        });
                }
            }
        }
    }
}

fn validate_conflicts(records: &[ContractRecord], report: &mut ValidationReport) {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for conflict in KNOWN_CONFLICTS {
        if !seen.insert(conflict.conflict_id) {
            report
                .errors
                .push(RuntimeContractError::ConflictNotTracked {
                    contract_id: conflict.conflict_id.to_string(),
                });
        }
        if conflict.status == crate::runtime_contracts::ConflictStatus::Blocked
            && conflict.approval_required == Approval::None
        {
            report
                .errors
                .push(RuntimeContractError::ConflictNotTracked {
                    contract_id: conflict.conflict_id.to_string(),
                });
        }
    }
    let conflicted: Vec<&ContractRecord> = records
        .iter()
        .filter(|r| r.normative_status == NormativeStatus::Conflicted)
        .collect();
    if conflicted.is_empty() {
        report.warnings.push(
            "no contract carries CONFLICTED status; known conflicts would then be invisible"
                .to_string(),
        );
    }
}

fn validate_context_guards(context: &ValidationContext, report: &mut ValidationReport) {
    if context.opcode_area_registered {
        report
            .errors
            .push(RuntimeContractError::UnauthorizedRegistryMutation {
                detail: "OPCODE rule area is registered; conflict C-4 requires an authorized \
                         Analysis8 staging rematerialization first"
                    .to_string(),
            });
    }
    if !context.runtime_golden_draft_blocked {
        report
            .errors
            .push(RuntimeContractError::UnauthorizedRegistryMutation {
                detail: "the opcode runtime-golden manifest is no longer entirely draft_blocked"
                    .to_string(),
            });
    }
    for family in &context.unauthorized_runtime_families {
        report
            .errors
            .push(RuntimeContractError::UnauthorizedRegistryMutation {
                detail: format!(
                    "runtime-wire AFIDL family {family} registered without authorization"
                ),
            });
    }
}

fn validate_e2e_claims(context: &ValidationContext, report: &mut ValidationReport) {
    for coverage in E2E_COVERAGE {
        match coverage.class {
            E2eClass::DurableVerified | E2eClass::ProductionVerified
                if !context.durable_backend_verified =>
            {
                report
                    .errors
                    .push(RuntimeContractError::UnverifiedProductionClaim {
                        chain_id: coverage.chain_id.to_string(),
                    });
            }
            _ => {}
        }
    }
}

fn validate_oracle_gaps(ids: &BTreeSet<&str>, report: &mut ValidationReport) {
    for gap in ORACLE_GAPS {
        if !ids.contains(gap.contract_id) {
            report.errors.push(RuntimeContractError::InventoryDrift {
                detail: format!(
                    "oracle gap {:?} references unknown contract {}",
                    gap.expected_artifact, gap.contract_id
                ),
            });
        }
        if gap.reason.trim().is_empty() {
            report.errors.push(RuntimeContractError::ProjectionDrift {
                detail: format!(
                    "oracle gap for {} must explain why the artifact is missing",
                    gap.contract_id
                ),
            });
        }
        if gap.status == OracleStatus::Frozen {
            report.errors.push(RuntimeContractError::ProjectionDrift {
                detail: format!(
                    "oracle gap {} cannot self-declare FROZEN; frozen oracles live in the conformance corpus",
                    gap.contract_id
                ),
            });
        }
    }
}

/// Source citation grammar: `v6 §..`, `SPEC §..` or a phase tag `P<n> §..` /
/// `P<n> C-..`.
fn is_well_formed_citation(source: &str) -> bool {
    if source.starts_with("v6 ") || source.starts_with("SPEC ") {
        return source.contains('§');
    }
    if let Some(rest) = source.strip_prefix('P') {
        let mut chars = rest.chars();
        return chars.next().is_some_and(|c| c.is_ascii_digit()) && source.contains('§');
    }
    false
}
