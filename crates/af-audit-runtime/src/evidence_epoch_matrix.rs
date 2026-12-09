//! Evidence-epoch fault and threat matrix.
//!
//! Fault ids are `EEV-F01`..`EEV-F56`, one per EEV diagnostic. The charter text
//! used a `P47-F` prefix; that label is not used here because P47 is already
//! the authority-boundary phase. Threat ids are `EEV-T01`..`EEV-T32`.
//! Governance rows stay non-claims.

use crate::eev::EvidenceEpochViolation;

const NO_BLOCKER: &str = "none-within-local-publication-scope";
const HOSTILE: &str = "hostile same-UID replacement remains UNVERIFIED (EEV-055)";
const POWER: &str = "real power-loss durability remains UNVERIFIED (EEV-056)";
const EXTERNAL: &str = "local SHA-256 is not an external signature (EEV-054)";

/// One fault row. Counts and digests in reports come from executed tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceEpochFaultRow {
    pub fault_id: String,
    pub generation_id: &'static str,
    pub artifact_kind: &'static str,
    pub source_identity: &'static str,
    pub logical_case_id: &'static str,
    pub launch_identity: &'static str,
    pub assertion_identity: &'static str,
    pub publication_phase: &'static str,
    pub expected_status: &'static str,
    pub actual_status: &'static str,
    pub failure_code: &'static str,
    pub artifact_digest: &'static str,
    pub process_execution: &'static str,
    pub recovery_action: &'static str,
    pub actual_test: &'static str,
    pub oracle_case: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// One threat row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceEpochThreatRow {
    pub threat_id: String,
    pub threat: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// 56 fault rows derived from the EEV registry.
#[must_use]
pub fn fault_rows() -> Vec<EvidenceEpochFaultRow> {
    EvidenceEpochViolation::all()
        .into_iter()
        .enumerate()
        .map(|(index, code)| {
            let number = index + 1;
            let blocker = match code {
                EvidenceEpochViolation::ExternalAuthenticationOverclaim => EXTERNAL,
                EvidenceEpochViolation::HostileSameUidOverclaim => HOSTILE,
                EvidenceEpochViolation::PowerLossDurabilityOverclaim => POWER,
                _ => NO_BLOCKER,
            };
            EvidenceEpochFaultRow {
                fault_id: format!("EEV-F{number:02}"),
                generation_id: "caller-supplied",
                artifact_kind: artifact_kind(number),
                source_identity: "source-tree-sha256",
                logical_case_id: "case-local",
                launch_identity: "eev-launch:{case}:{role}:{seq}",
                assertion_identity: "eev-assertion:{case}:{role}:{seq}",
                publication_phase: phase(number),
                expected_status: "FAIL_CLOSED",
                actual_status: "observed-by-named-test",
                failure_code: code.code(),
                artifact_digest: "recomputed-sha256",
                process_execution: "REAL_PROCESS_OR_PUBLISHER",
                recovery_action: "retain-unpublished-residual-use-new-generation-id",
                actual_test: test_for(number),
                oracle_case: "evidence-epoch-publication-oracle",
                evidence_level: if number >= 54 {
                    "GOVERNANCE_NON_CLAIM"
                } else {
                    "LOCAL_PUBLICATION_OBSERVED"
                },
                remaining_blocker: blocker,
            }
        })
        .collect()
}

/// 32 threat rows required by the evidence-epoch charter.
#[must_use]
pub fn threat_rows() -> Vec<EvidenceEpochThreatRow> {
    const THREATS: [(&str, &str, &str); 32] = [
        (
            "Global Spawn Sequence Instability",
            "EEV-002",
            "logical_ids_ignore_other_cases_and_pids",
        ),
        (
            "Scheduling-dependent Launch ID",
            "EEV-001",
            "logical_ids_ignore_other_cases_and_pids",
        ),
        (
            "PID as Persistent Identity",
            "EEV-007",
            "logical_ids_ignore_other_cases_and_pids",
        ),
        (
            "Assertion Minting Launch",
            "EEV-004",
            "assertion_cannot_mint_a_launch_and_publish_is_loadable",
        ),
        (
            "Orphan Assertion",
            "EEV-005",
            "assertion_cannot_mint_a_launch_and_publish_is_loadable",
        ),
        (
            "Duplicate Launch",
            "EEV-003",
            "eev_duplicate_logical_launch_rejected",
        ),
        (
            "Mixed Ledger/Sidecar",
            "EEV-025",
            "staging_and_mixed_generation_fail_closed",
        ),
        (
            "Mixed Oracle/Gate",
            "EEV-026",
            "staging_and_mixed_generation_fail_closed",
        ),
        (
            "Stale Artifact",
            "EEV-028",
            "armed_failure_does_not_publish",
        ),
        (
            "Changed Source Tree",
            "EEV-031",
            "eev_source_identity_required",
        ),
        (
            "Partial Manifest",
            "EEV-034",
            "armed_failure_does_not_publish",
        ),
        (
            "Manifest Rewrite",
            "EEV-022",
            "same_generation_id_cannot_be_reused",
        ),
        (
            "Lost Raw Output",
            "EEV-052",
            "eev_thirty_two_real_launches_keep_case_local_ids",
        ),
        ("Missing Actual", "EEV-040", "eev_missing_actual_rejected"),
        (
            "Overcounted Process Launch",
            "EEV-050",
            "eev_thirty_two_real_launches_keep_case_local_ids",
        ),
        (
            "Concurrent Run Collision",
            "EEV-041",
            "eev_concurrent_generations_are_isolated",
        ),
        (
            "Incomplete Run Marked PASS",
            "EEV-036",
            "armed_failure_does_not_publish",
        ),
        (
            "Validator Input Drift",
            "EEV-053",
            "eev_validator_skip_fails_closed",
        ),
        (
            "Historical Artifact Rewrite",
            "EEV-049",
            "eev_publisher_stays_inside_run_root",
        ),
        (
            "Source Hash Self-authentication Overclaim",
            "EEV-054",
            "assertion_cannot_mint_a_launch_and_publish_is_loadable",
        ),
        (
            "Hostile Same-UID Modification",
            "EEV-055",
            "assertion_cannot_mint_a_launch_and_publish_is_loadable",
        ),
        (
            "Power-loss Durability Overclaim",
            "EEV-056",
            "assertion_cannot_mint_a_launch_and_publish_is_loadable",
        ),
        (
            "Unnamed latest consumption",
            "EEV-016",
            "eev_latest_alias_rejected",
        ),
        (
            "Validated consumed as published",
            "EEV-015",
            "staging_and_mixed_generation_fail_closed",
        ),
        (
            "Schema downgrade",
            "EEV-030",
            "eev_source_identity_required",
        ),
        (
            "Shared execution undisclosed",
            "EEV-051",
            "eev_shared_launch_requires_group",
        ),
        (
            "Cargo.lock reuse",
            "EEV-032",
            "eev_source_identity_required",
        ),
        (
            "Cross-run manifest read",
            "EEV-044",
            "eev_concurrent_generations_are_isolated",
        ),
        (
            "Republish of the same id",
            "EEV-039",
            "same_generation_id_cannot_be_reused",
        ),
        (
            "Staging consumed",
            "EEV-033",
            "staging_and_mixed_generation_fail_closed",
        ),
        (
            "Extra manifest file",
            "EEV-019",
            "armed_failure_does_not_publish",
        ),
        (
            "Gate projection from another generation",
            "EEV-027",
            "staging_and_mixed_generation_fail_closed",
        ),
    ];
    THREATS
        .into_iter()
        .enumerate()
        .map(|(index, (threat, diagnostic, test_reference))| {
            let blocker = match diagnostic {
                "EEV-054" => EXTERNAL,
                "EEV-055" => HOSTILE,
                "EEV-056" => POWER,
                _ => NO_BLOCKER,
            };
            EvidenceEpochThreatRow {
                threat_id: format!("EEV-T{:02}", index + 1),
                threat,
                diagnostic,
                test_reference,
                evidence_level: if matches!(diagnostic, "EEV-054" | "EEV-055" | "EEV-056") {
                    "GOVERNANCE_NON_CLAIM"
                } else {
                    "LOCAL_PUBLICATION_OBSERVED"
                },
                remaining_blocker: blocker,
            }
        })
        .collect()
}

fn artifact_kind(number: usize) -> &'static str {
    match number {
        1..=8 => "launch-identity",
        9..=16 => "generation",
        17..=24 => "manifest",
        25..=32 => "mixed-generation",
        33..=40 => "partial-publication",
        41..=48 => "concurrent-run",
        49..=53 => "compatibility",
        _ => "governance",
    }
}

fn phase(number: usize) -> &'static str {
    match number {
        1..=8 => "identity",
        33..=40 => "publish",
        41..=48 => "concurrent",
        _ => "validate",
    }
}

fn test_for(number: usize) -> &'static str {
    match number {
        1..=8 => "logical_ids_ignore_other_cases_and_pids",
        9..=16 => "eev_source_identity_required",
        17..=24 | 33..=40 => "armed_failure_does_not_publish",
        25..=32 => "staging_and_mixed_generation_fail_closed",
        41..=48 => "eev_concurrent_generations_are_isolated",
        49..=53 => "eev_thirty_two_real_launches_keep_case_local_ids",
        _ => "assertion_cannot_mint_a_launch_and_publish_is_loadable",
    }
}

#[cfg(test)]
mod tests {
    use super::{fault_rows, threat_rows};

    #[test]
    fn matrix_covers_f56_and_t32() {
        let faults = fault_rows();
        let threats = threat_rows();
        assert_eq!(faults.len(), 56);
        assert_eq!(threats.len(), 32);
        assert_eq!(faults[0].fault_id, "EEV-F01");
        assert_eq!(faults[55].fault_id, "EEV-F56");
        assert_eq!(faults[55].failure_code, "EEV-056");
        assert_eq!(threats[0].threat_id, "EEV-T01");
        assert_eq!(threats[31].threat_id, "EEV-T32");
        assert!(threats.iter().any(|row| row.diagnostic == "EEV-056"));
    }
}
