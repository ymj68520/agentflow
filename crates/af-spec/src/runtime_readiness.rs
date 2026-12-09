//! P10 fail-closed Release Readiness Evaluator and the machine-readable
//! projection of the closure register.
//!
//! The evaluator is deliberately conservative: passing the whole workspace
//! test suite can never make an internal model release-ready. Every
//! unmaterialized machine artifact, missing oracle or open conflict maps to
//! [`MaturityLevel::ReleaseBlocked`].

use crate::runtime_contracts::{
    AuthorityPlane, CompatibilityStatus, ContractGroup, ContractRecord, E2E_COVERAGE, E2eClass,
    FieldStatus, GoldenStatus, INVARIANT_CHAINS, KNOWN_CONFLICTS, NormativeStatus, ORACLE_GAPS,
    SchemaSource, VOCABULARY_BINDINGS,
};
use crate::runtime_validation::{RuntimeContractError, ValidationContext};
use std::path::Path;

/// Auxiliary maturity levels (P10 task §6.3). These never replace an
/// existing registry status; they only describe this register's evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MaturityLevel {
    /// Hard fail-closed state; the contract cannot ship in a release.
    ReleaseBlocked = 0,
    /// Normative sources located and cross-checked, no machine artifact.
    SourceVerified = 1,
    /// Internal/draft artifact with tests; explicitly non-wire.
    DraftArtifact = 2,
    /// Registered machine schema with allocated ids/field numbers.
    MachineRegistered = 3,
    /// Frozen schema plus frozen conformance/golden evidence.
    ConformanceFrozen = 4,
    /// Conformance frozen plus verified durable/runtime behavior.
    RuntimeVerified = 5,
}

impl MaturityLevel {
    /// Stable machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            MaturityLevel::ReleaseBlocked => "RELEASE_BLOCKED",
            MaturityLevel::SourceVerified => "SOURCE_VERIFIED",
            MaturityLevel::DraftArtifact => "DRAFT_ARTIFACT",
            MaturityLevel::MachineRegistered => "MACHINE_REGISTERED",
            MaturityLevel::ConformanceFrozen => "CONFORMANCE_FROZEN",
            MaturityLevel::RuntimeVerified => "RUNTIME_VERIFIED",
        }
    }
}

/// Hard release blockers for one contract. A non-empty result forces
/// [`MaturityLevel::ReleaseBlocked`]. Inherent gaps of an immature contract
/// (e.g. "no wire AFIDL yet") are recorded in the register itself and do not
/// downgrade the maturity the contract has actually achieved.
#[must_use]
pub fn release_blockers(record: &ContractRecord, context: &ValidationContext) -> Vec<String> {
    let mut reasons = Vec::new();
    match record.normative_status {
        NormativeStatus::Missing => {
            reasons.push("normative object has no machine materialization".to_string());
        }
        NormativeStatus::Conflicted => {
            reasons.push("open normative/compatibility conflict".to_string());
        }
        NormativeStatus::ReferenceOnly | NormativeStatus::InternalModel => {
            if record.code_symbols.is_empty() {
                reasons.push("implemented contract lacks code evidence".to_string());
            }
            if record.tests.is_empty() {
                reasons.push("implemented contract lacks test evidence".to_string());
            }
        }
        NormativeStatus::NormativeSemanticsOnly => {
            if record.source_sections.is_empty() {
                reasons.push("normative source sections missing".to_string());
            }
            if record.tests.is_empty() {
                reasons.push("no test evidence".to_string());
            }
        }
        NormativeStatus::FrozenMachineDefined => {
            match record.schema_source {
                SchemaSource::RegisteredAfidl(family)
                    if context.registered_specifications.contains(family) => {}
                SchemaSource::RegisteredAfidl(family) => {
                    reasons.push(format!("AFIDL family {family} is not registered"));
                }
                _ => {
                    reasons.push("frozen contract has no registered AFIDL source".to_string());
                }
            }
            if record.field_status != FieldStatus::FieldLevelAfidlFrozen {
                reasons.push("field-level numbers are not frozen".to_string());
            }
            if record.golden_status != GoldenStatus::GoldenFrozen {
                reasons.push("no frozen golden oracle".to_string());
            }
            if record.compatibility_status != CompatibilityStatus::FrozenCompatible {
                reasons.push("no frozen compatibility evidence".to_string());
            }
            if !context.durable_backend_verified {
                reasons.push("no verified durable backend".to_string());
            }
        }
    }
    if let Some(domain) = record.formal_digest_domain
        && !context.hash_domains.contains(domain)
    {
        reasons.push(format!("digest domain {domain} is not registered"));
    }
    reasons
}

/// Evaluates one contract. Fail-closed: any hard blocker yields
/// [`MaturityLevel::ReleaseBlocked`]; no contract can ever be promoted above
/// the maturity its evidence actually supports.
#[must_use]
pub fn readiness_of(record: &ContractRecord, context: &ValidationContext) -> MaturityLevel {
    if !release_blockers(record, context).is_empty() {
        return MaturityLevel::ReleaseBlocked;
    }
    match record.normative_status {
        NormativeStatus::Missing | NormativeStatus::Conflicted => MaturityLevel::ReleaseBlocked,
        NormativeStatus::ReferenceOnly | NormativeStatus::InternalModel => {
            MaturityLevel::DraftArtifact
        }
        NormativeStatus::NormativeSemanticsOnly => MaturityLevel::SourceVerified,
        NormativeStatus::FrozenMachineDefined => {
            if context.durable_backend_verified {
                MaturityLevel::RuntimeVerified
            } else {
                MaturityLevel::ConformanceFrozen
            }
        }
    }
}

/// One per-contract readiness row.
#[derive(Debug, Clone)]
pub struct ReadinessRow {
    /// Contract id.
    pub contract_id: String,
    /// Evaluated level.
    pub level: MaturityLevel,
    /// Blocker strings (empty when not blocked).
    pub blockers: Vec<String>,
}

/// The full readiness evaluation.
#[derive(Debug, Clone)]
pub struct ReadinessSummary {
    /// Per-contract rows in inventory order.
    pub rows: Vec<ReadinessRow>,
    /// Aggregate level: blocked if any contract is blocked, else the minimum.
    pub aggregate: MaturityLevel,
}

impl ReadinessSummary {
    /// Evaluates the embedded inventory.
    #[must_use]
    pub fn evaluate(records: &[ContractRecord], context: &ValidationContext) -> ReadinessSummary {
        let rows: Vec<ReadinessRow> = records
            .iter()
            .map(|record| ReadinessRow {
                contract_id: record.contract_id.to_string(),
                level: readiness_of(record, context),
                blockers: release_blockers(record, context),
            })
            .collect();
        let aggregate = rows
            .iter()
            .map(|row| row.level)
            .min()
            .unwrap_or(MaturityLevel::ReleaseBlocked);
        ReadinessSummary { rows, aggregate }
    }

    /// Number of contracts at the given level.
    #[must_use]
    pub fn count(&self, level: MaturityLevel) -> usize {
        self.rows.iter().filter(|row| row.level == level).count()
    }
}

// ---------------------------------------------------------------------------
// P3 PlanCore publish-gate lexical guard
// ---------------------------------------------------------------------------

/// The three frozen P3 blocker identifiers that must remain in source.
pub const P3_PUBLISH_BLOCKERS: [&str; 3] = [
    "RuntimeObligationTemplatesNotFrozen",
    "OpcodeRuntimeGoldenDraftBlocked",
    "PlanCoreWireSchemaNotFrozen",
];

/// Verifies the P3 `PlanCore::publishable()` gate still unconditionally
/// carries its three blockers. af-spec cannot depend on af-compiler (the DAG
/// points the other way), so this is an explicit lexical guard.
///
/// # Errors
/// [`RuntimeContractError::PublishGateBypass`] when the gate source no longer
/// names all three blockers.
pub fn verify_publish_gate_source(root: &Path) -> Result<(), RuntimeContractError> {
    let path = root.join("crates/af-compiler/src/plan.rs");
    let text = std::fs::read_to_string(&path).map_err(|error| {
        RuntimeContractError::PublishGateBypass {
            detail: format!("cannot read {}: {error}", path.display()),
        }
    })?;
    for blocker in P3_PUBLISH_BLOCKERS {
        if !text.contains(blocker) {
            return Err(RuntimeContractError::PublishGateBypass {
                detail: format!("publishable() no longer names blocker {blocker}"),
            });
        }
    }
    if !text.contains("fn publishable") {
        return Err(RuntimeContractError::PublishGateBypass {
            detail: "publishable() gate function is missing".to_string(),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Machine-readable JSON projection
// ---------------------------------------------------------------------------

const PROJECTION_SCHEMA: &str = "agentflow.internal.runtime-machine-closure-register/1-draft";
const PROJECTION_STATUS: &str = "NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE";

/// Builds the deterministic JSON projection. The embedded Rust inventory is
/// the single hand-authored source; this function only renders it.
#[must_use]
pub fn projection_json(records: &[ContractRecord], context: &ValidationContext) -> String {
    let summary = ReadinessSummary::evaluate(records, context);
    let contracts: Vec<serde_json::Value> = records
        .iter()
        .map(|record| {
            serde_json::json!({
                "contract_id": record.contract_id,
                "group": record.group.as_str(),
                "title": record.title,
                "authority_plane": record.plane.as_str(),
                "source_sections": record.source_sections,
                "normative_status": record.normative_status.as_str(),
                "schema_source": record.schema_source.as_str(),
                "schema_version": record.schema_version,
                "field_definition_status": record.field_status.as_str(),
                "identity_definition_status": record.identity_status.as_str(),
                "digest_domain_status": record.digest_status.as_str(),
                "formal_digest_domain": record.formal_digest_domain,
                "compatibility_status": record.compatibility_status.as_str(),
                "code_symbols": record.code_symbols,
                "tests": record.tests,
                "rule_refs": record.rule_refs,
                "golden_status": record.golden_status.as_str(),
                "runtime_dependency": record.runtime_dependencies,
                "blocking_reason": record.blocking_reason,
                "approval_required": record.approval_required.as_str(),
                "next_action": record.next_action,
            })
        })
        .collect();
    let groups: Vec<serde_json::Value> = crate::runtime_contracts::inventory_groups()
        .iter()
        .map(|(group, count)| serde_json::json!({ "group": group.as_str(), "contracts": count }))
        .collect();
    let vocab: Vec<serde_json::Value> = VOCABULARY_BINDINGS
        .iter()
        .map(|binding| {
            serde_json::json!({
                "contract_id": binding.contract_id,
                "kind": binding.kind.as_str(),
                "members": binding.members,
            })
        })
        .collect();
    let chains: Vec<serde_json::Value> = INVARIANT_CHAINS
        .iter()
        .map(|chain| {
            serde_json::json!({
                "chain_id": chain.chain_id,
                "statement": chain.statement,
                "links": chain.links,
                "evidence_tests": chain.evidence_tests,
            })
        })
        .collect();
    let conflicts: Vec<serde_json::Value> = KNOWN_CONFLICTS
        .iter()
        .map(|conflict| {
            serde_json::json!({
                "conflict_id": conflict.conflict_id,
                "status": conflict.status.as_str(),
                "description": conflict.description,
                "approval_required": conflict.approval_required.as_str(),
            })
        })
        .collect();
    let gaps: Vec<serde_json::Value> = ORACLE_GAPS
        .iter()
        .map(|gap| {
            serde_json::json!({
                "expected_artifact": gap.expected_artifact,
                "contract_id": gap.contract_id,
                "status": gap.status.as_str(),
                "reason": gap.reason,
            })
        })
        .collect();
    let e2e: Vec<serde_json::Value> = E2E_COVERAGE
        .iter()
        .map(|coverage| {
            serde_json::json!({
                "chain_id": coverage.chain_id,
                "class": coverage.class.as_str(),
                "scope": coverage.scope,
                "evidence_test": coverage.evidence_test,
            })
        })
        .collect();
    let rows: Vec<serde_json::Value> = summary
        .rows
        .iter()
        .map(|row| {
            serde_json::json!({
                "contract_id": row.contract_id,
                "maturity": row.level.as_str(),
                "blockers": row.blockers,
            })
        })
        .collect();
    let plane_summary = plane_counts(records);
    let projection = serde_json::json!({
        "schema": PROJECTION_SCHEMA,
        "status": PROJECTION_STATUS,
        "revision": 1,
        "contract_count": records.len(),
        "groups": groups,
        "authority_plane_counts": plane_summary,
        "contracts": contracts,
        "vocabulary_bindings": vocab,
        "invariant_chains": chains,
        "known_conflicts": conflicts,
        "oracle_gaps": gaps,
        "e2e_coverage": e2e,
        "readiness": {
            "aggregate": summary.aggregate.as_str(),
            "durable_backend_verified": context.durable_backend_verified,
            "per_contract": rows,
        },
    });
    let mut rendered = serde_json::to_string_pretty(&projection).expect("projection serializes");
    rendered.push('\n');
    rendered
}

fn plane_counts(records: &[ContractRecord]) -> serde_json::Value {
    let planes = [
        AuthorityPlane::CanonicalWorkflowTruth,
        AuthorityPlane::SecurityAuthority,
        AuthorityPlane::CoordinationAuthority,
        AuthorityPlane::ExternalRealityEvidence,
        AuthorityPlane::Accounting,
        AuthorityPlane::SecurityHistory,
        AuthorityPlane::DataLineage,
        AuthorityPlane::CrossCutting,
    ];
    let mut map = serde_json::Map::new();
    for plane in planes {
        let count = records
            .iter()
            .filter(|record| record.plane == plane)
            .count();
        map.insert(plane.as_str().to_string(), serde_json::Value::from(count));
    }
    serde_json::Value::Object(map)
}

/// Verifies the committed projection file equals the in-memory export
/// byte-for-byte, so the machine-readable artifact can never silently diverge
/// from the embedded inventory.
///
/// # Errors
/// [`RuntimeContractError::ProjectionDrift`] on any byte difference or read
/// failure.
pub fn verify_committed_projection(
    root: &Path,
    context: &ValidationContext,
) -> Result<(), RuntimeContractError> {
    let relative = "docs/implementation/runtime-machine-closure-register.json";
    let path = root.join(relative);
    let committed =
        std::fs::read_to_string(&path).map_err(|error| RuntimeContractError::ProjectionDrift {
            detail: format!("cannot read {relative}: {error}"),
        })?;
    let exported = projection_json(crate::runtime_contracts::CONTRACT_INVENTORY, context);
    if committed != exported {
        return Err(RuntimeContractError::ProjectionDrift {
            detail: format!(
                "{relative} differs from the embedded inventory export; regenerate via \
                 `spec-check runtime-contracts export`"
            ),
        });
    }
    Ok(())
}

/// Asserts no E2E row claims durable/production verification without a
/// backend; the P9 segment classification is enforced by the tests directly.
#[must_use]
pub fn e2e_chain_class(chain_id: &str) -> Option<E2eClass> {
    E2E_COVERAGE
        .iter()
        .find(|coverage| coverage.chain_id == chain_id)
        .map(|coverage| coverage.class)
}

/// The groups currently present, for diagnostic output.
#[must_use]
pub fn group_names() -> [ContractGroup; 5] {
    [
        ContractGroup::M1,
        ContractGroup::M2,
        ContractGroup::M3,
        ContractGroup::M4,
        ContractGroup::M5,
    ]
}
