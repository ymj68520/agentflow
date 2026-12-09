//! Read-only draft projections for the P21 mandatory security gate.

use super::entry_surface_inventory;

const SCHEMA_VERSION: &str = "agentflow.internal.mandatory-security-gate/1-draft";

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": SCHEMA_VERSION,
        "status_markers": [
            "EXPERIMENTAL_BYTES",
            "NOT_NORMATIVE_EXPECTED",
            "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN",
        ],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P20",
            "directory": "docs/implementation/drafts/runtime-audit-proof-binding",
            "relationship": "P21 closes legacy bypasses and adds pre-commit binding; P20 projections remain byte-pinned",
            "semantic_difference": "mandatory permit-gated admission replaces free-form start entries",
            "security_rationale": "single release-reachable admission boundary with sealed permits",
            "compatibility_impact": "legacy request_start/pre_action_durable removed; callers migrated to permit APIs",
            "evidence_level": "MODEL_VERIFIED",
            "approval_status": "INTERNAL_DRAFT",
        },
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// Entry-surface inventory projection (task §14.1 export `entry-surfaces`).
#[must_use]
pub fn entry_surfaces_json() -> String {
    let rows: Vec<serde_json::Value> = entry_surface_inventory()
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "entry_id": row.entry_id,
                "symbol": row.symbol,
                "visibility": row.visibility,
                "release_reachable": row.release_reachable,
                "caller": row.caller,
                "authority_requirement": row.authority_requirement,
                "commit_requirement": row.commit_requirement,
                "state_transition": row.state_transition,
                "side_effect_capability": row.side_effect_capability,
                "mandatory_gate_enforced": row.mandatory_gate_enforced,
                "bypass_risk": row.bypass_risk,
                "disposition": row.disposition.as_str(),
            })
        })
        .collect();
    let mut projection = base("Mandatory security gate entry surfaces");
    projection["entry_count"] = serde_json::json!(rows.len());
    projection["entries"] = serde_json::Value::Array(rows);
    render(&projection)
}

/// Legacy migration projection (export `legacy-migration`).
#[must_use]
pub fn legacy_migration_json() -> String {
    let migrations = serde_json::json!([
        {
            "old_api": "ProtectedActionMachine::request_start",
            "security_gap": "free-form start reachable without a sealed permit",
            "new_api": "request_start_with_permit(permit, context)",
            "migration": "MandatoryActionGate issues the permit; lifecycle consumes it",
            "behavior_difference": "MGV-001/004/012 replace AHV-008/009 on the mandatory path",
            "test_evidence": "action_machine.rs, mandatory_gate.rs, release probe E0599",
        },
        {
            "old_api": "AuditRecorder::pre_action_durable",
            "security_gap": "counter could move without an action-bound permit",
            "new_api": "pre_action_durable_permitted(request, permit)",
            "migration": "permit action_id must equal the protected action",
            "behavior_difference": "permit mismatch rejected before any counter move",
            "test_evidence": "recorder_gate.rs, cross_plane.rs",
        },
        {
            "old_api": "DualGateVerdict::evaluate_gates as authorizer",
            "security_gap": "boolean verdict could be mistaken for admission",
            "new_api": "read-only diagnostic; MandatoryActionGate is the sole authorizer",
            "migration": "gates retained for diagnostics only",
            "behavior_difference": "no permit type can be produced from a boolean gate",
            "test_evidence": "action_machine::dual_gates_remain_pure_diagnostics",
        },
        {
            "old_api": "IncidentRecord::verify_cause(verdict)",
            "security_gap": "generic verdict could verify an incident cause",
            "new_api": "bind_incident_cause + verify_cause_bound",
            "migration": "identity-bound IncidentCauseBinding required",
            "behavior_difference": "legacy path now always returns MGV-016",
            "test_evidence": "incident_classification.rs, hold_incident_binding.rs",
        },
        {
            "old_api": "place_hold/release_hold credential path",
            "security_gap": "credential path did not bind hold/operation proof",
            "new_api": "issue_hold_operation + place_hold_authorized",
            "migration": "legacy methods now internally issue the operation proof",
            "behavior_difference": "equivalent strength, same AUV-015 failure surface",
            "test_evidence": "repair_retention.rs, hold_incident_binding.rs",
        },
        {
            "old_api": "append_correction authorized: string",
            "security_gap": "string label could be read as sufficient authority",
            "new_api": "issue_correction_authority + append_correction_authorized",
            "migration": "stream/seq/evidence-bound structural authority",
            "behavior_difference": "string retained as format auxiliary only (MGV-015)",
            "test_evidence": "repair_retention.rs, hold_incident_binding.rs",
        },
    ]);
    let mut projection = base("Legacy API security migration");
    projection["migrations"] = migrations;
    render(&projection)
}

/// Pre-commit binding projection (export `precommit-binding`).
#[must_use]
pub fn precommit_binding_json() -> String {
    let mut projection = base("Pre-commit action evidence binding");
    projection["schema_draft_version"] =
        serde_json::json!(af_audit_runtime::precommit::PRECOMMIT_BINDING_SCHEMA_VERSION);
    projection["commitment_chain"] = serde_json::json!([
        "PreCommitActionBinding",
        "length-prefixed frame commitment",
        "bound idempotency key",
        "audit record digest (P18 framing unchanged)",
        "model commit fact",
        "bound AuditCommitWitness",
        "mandatory admission",
    ]);
    projection["post_commit_rebinding"] = serde_json::json!({
        "other_action": "MGV-007",
        "other_intent": "MGV-007",
        "other_run_epoch": "MGV-007",
        "other_revision": "MGV-007",
        "staged_as_committed": "MGV-008",
        "unbound_record_witness": "MGV-007",
    });
    render(&projection)
}

/// Admission protocol projection (export `admission-protocol`).
#[must_use]
pub fn admission_protocol_json() -> String {
    let mut projection = base("Mandatory admission protocol and permit rules");
    projection["transition_chain"] = serde_json::json!([
        "PROOF_VALIDATED",
        "CONSUMPTION_RESERVED",
        "ADMISSION_GRANTED",
        "TRANSITION_COMMITTED",
        "START_AUTHORIZED",
        "INVOCATION_STARTED",
        "OUTCOME_OBSERVED/OUTCOME_UNKNOWN",
    ]);
    projection["permit_rules"] = serde_json::json!({
        "construction": "private fields, single MandatoryActionGate constructor",
        "cross_action": "MGV-004",
        "double_consumption": "MGV-005",
        "stale_fence": "MGV-011",
        "unknown_retry": "MGV-012",
        "grant_capability": "none; permits never mint EffectGrant or journal facts",
        "ttl": "no invented TTL; revision/fence/policy changes drive invalidation",
    });
    projection["atomicity_claim"] =
        serde_json::json!(af_audit_runtime::admission::SINGLE_PROCESS_MODEL_ATOMICITY);
    render(&projection)
}

/// Crash atomicity projection (export `crash-atomicity`).
#[must_use]
pub fn crash_atomicity_json() -> String {
    let rows: Vec<serde_json::Value> = af_audit_runtime::atomicity::AtomicityFault::ALL
        .iter()
        .map(|fault| {
            let verdict = af_audit_runtime::atomicity::evaluate_recovery(*fault);
            serde_json::json!({
                "fault": fault.as_str(),
                "classification": verdict.classification.as_str(),
                "diagnostic": verdict.diagnostic,
                "idempotent_redelivery_safe": verdict.idempotent_redelivery_safe,
                "recovery_requirement": verdict.recovery_requirement,
            })
        })
        .collect();
    let threats: Vec<serde_json::Value> = af_audit_runtime::atomicity::threat_matrix()
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "threat_id": row.threat_id,
                "entry_surface": row.entry_surface,
                "attacker_capability": row.attacker_capability,
                "precondition": row.precondition,
                "security_boundary": row.security_boundary,
                "forbidden_behavior": row.forbidden_behavior,
                "mitigation": row.mitigation,
                "test_reference": row.test_reference,
                "residual_risk": row.residual_risk,
                "evidence_level": row.evidence_level,
            })
        })
        .collect();
    let mut projection = base("Crash atomicity model and threat matrix");
    projection["fault_points"] = serde_json::Value::Array(rows);
    projection["threat_matrix_rows"] = serde_json::json!(threats.len());
    projection["threat_matrix"] = serde_json::Value::Array(threats);
    render(&projection)
}

/// Durable contract preflight projection (export `durable-contract`).
#[must_use]
pub fn durable_contract_json() -> String {
    let fields: Vec<serde_json::Value> = af_audit_runtime::atomicity::durable_field_candidates()
        .into_iter()
        .map(|field| {
            serde_json::json!({
                "field": field.field,
                "status": field.status.as_str(),
                "rationale": field.rationale,
            })
        })
        .collect();
    let options: Vec<serde_json::Value> = af_audit_runtime::atomicity::durable_atomicity_options()
        .into_iter()
        .map(|option| {
            serde_json::json!({
                "option": option.option,
                "description": option.description,
                "status": option.status.as_str(),
            })
        })
        .collect();
    let mut projection = base("Cross-process durable contract preflight");
    projection["field_candidates"] = serde_json::Value::Array(fields);
    projection["atomicity_options"] = serde_json::Value::Array(options);
    projection["production_status"] = serde_json::json!("BLOCKED_MISSING_MACHINE_CONTRACT");
    projection["blocked_claims"] = serde_json::json!([
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
    ]);
    render(&projection)
}

/// Cross-plane enforcement projection (export `cross-plane-enforcement`).
#[must_use]
pub fn cross_plane_enforcement_json() -> String {
    let mut projection = base("Cross-plane enforcement and identity separation");
    projection["guards"] = serde_json::json!([
        {"rule": "audit never mints EffectGrant", "code": "AUV-002"},
        {"rule": "audit never drives the reducer", "code": "AUV-017"},
        {"rule": "incidents never synthesize workflow failure", "code": "AUV-016"},
        {"rule": "head reference cannot replace commit witness", "code": "PBV-019"},
        {"rule": "test commit cannot pass production gate", "code": "MGV-018"},
        {"rule": "model atomicity cannot claim durable atomicity", "code": "MGV-019"},
    ]);
    projection["identity_separation"] = serde_json::json!({
        "audit_seq_vs_journal_seq": "distinct newtypes, no conversion (E0605 probe)",
        "owner_generation_vs_epoch": "distinct P9/P8 types",
        "permit_vs_witness": "non-substitutable sealed types",
        "logical_action_vs_delivery": "one action id across redeliveries",
    });
    render(&projection)
}

/// Approval readiness projection (export `approval-readiness`).
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P21 approval readiness and maturity claims");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "MANDATORY_ADMISSION_API_MODEL_VERIFIED",
        "PRECOMMIT_BINDING_MODEL_VERIFIED",
        "POSTCOMMIT_REBINDING_REJECTED",
        "SINGLE_PROCESS_ADMISSION_ATOMICITY_VERIFIED",
        "CRASH_RECOVERY_INVARIANT_VERIFIED",
        "RELEASE_SECURITY_SURFACE_TESTED",
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "CRYPTOGRAPHIC_ANCHOR_VERIFIED",
        "PRODUCTION_SECURITY_CONFORMANCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN",
    ]);
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    projection["durable_commit_status"] = serde_json::json!("PRODUCTION_DURABLE_COMMIT_BLOCKED");
    render(&projection)
}
