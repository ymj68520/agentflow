//! Read-only draft projections for the P22 closure gate.

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.commitment-permit-closure/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P21",
            "directory": "docs/implementation/drafts/runtime-mandatory-security-gate",
            "draft_version": "P22 closure over P21 mandatory gate",
            "semantic_difference": "full-width commitment, store-scoped permits, legacy authority closure, fact separation",
            "security_rationale": "close truncation, foreign-store, legacy bypass and fact-conflation gaps",
            "compatibility_impact": "legacy correction entry closed; V1 truncated keys read-only; V2 full-width mandatory",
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

/// Export `commitment-integrity`.
#[must_use]
pub fn commitment_integrity_json() -> String {
    let binding = crate::runtime_p21_support::binding_for("projection", "append-p");
    let mut projection = base("Full-width commitment integrity");
    projection["legacy_truncated_hex_chars"] = serde_json::json!(16);
    projection["full_width_hex_chars"] = serde_json::json!(64);
    projection["legacy_information_bits"] = serde_json::json!(64);
    projection["full_width_information_bits"] = serde_json::json!(256);
    projection["v2_key_prefix"] =
        serde_json::json!(af_audit_runtime::precommit::BOUND_V2_KEY_PREFIX);
    projection["legacy_key_prefix"] =
        serde_json::json!(af_audit_runtime::precommit::BOUND_KEY_PREFIX);
    projection["full_commitment_length"] = serde_json::json!(binding.commitment().len());
    projection["truncation_code"] = serde_json::json!("CPC-001");
    render(&projection)
}

/// Export `commitment-compatibility`.
#[must_use]
pub fn commitment_compatibility_json() -> String {
    let mut projection = base("Commitment version compatibility");
    projection["versions"] = serde_json::json!([
        {"version": "P21_TRUNCATED_OR_LEGACY_DRAFT", "new_action_witness": false, "historical_read": true},
        {"version": "P22_FULL_WIDTH_DRAFT", "new_action_witness": true, "historical_read": true},
        {"version": "UNKNOWN_COMMITMENT_VERSION", "new_action_witness": false, "historical_read": false}
    ]);
    projection["impersonation_code"] = serde_json::json!("CPC-003");
    projection["no_production_history_note"] = serde_json::json!(
        "unpublished internal draft; no production consumers exist, but history is preserved read-only"
    );
    render(&projection)
}

/// Export `permit-consumption`.
#[must_use]
pub fn permit_consumption_json() -> String {
    let mut projection = base("Store-scoped permit consumption");
    projection["store_identity"] = serde_json::json!({
        "type": "AdmissionStoreIdentity",
        "derivation": "deterministic stable label, no randomness",
        "claim": "STORE_SCOPED_CONSUMPTION_MODEL_VERIFIED",
        "blocked_claim": "DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED"
    });
    projection["rejection_codes"] = serde_json::json!({
        "foreign_store": "CPC-006",
        "double_consumption": "CPC-007",
        "stale_fence": "CPC-011",
        "ledger_inconsistency": "CPC-008"
    });
    render(&projection)
}

/// Export `legacy-authority`.
#[must_use]
pub fn legacy_authority_json() -> String {
    let rows: Vec<serde_json::Value> = [
        (
            "LEGAL_HOLD",
            "issue_hold_operation proof",
            "PBV-016/CPC-013",
        ),
        (
            "AUDIT_CORRECTION",
            "CorrectionAuthority mandatory",
            "CPC-012",
        ),
        (
            "AUDIT_REPAIR",
            "authority-sufficient verdict",
            "AHV-016/CPC-015",
        ),
        (
            "INCIDENT_CAUSE_VERIFICATION",
            "IncidentCauseBinding identity",
            "CPC-014",
        ),
    ]
    .iter()
    .map(|(kind, authority, code)| {
        serde_json::json!({
            "entry_class": kind,
            "required_authority": authority,
            "bypass_diagnostic": code,
            "release_reachability": "pub but structurally guarded",
            "state_mutation": "append-only audit history",
        })
    })
    .collect();
    let mut projection = base("Legacy authority closure matrix");
    projection["authority_entries"] = serde_json::Value::Array(rows);
    render(&projection)
}

/// Export `recovery-classification`.
#[must_use]
pub fn recovery_classification_json() -> String {
    let faults: Vec<serde_json::Value> = af_audit_runtime::closure::P22Fault::ALL
        .iter()
        .map(|fault| {
            serde_json::json!({
                "fault": fault.as_str(),
                "expected_diagnostic": fault.expected_diagnostic(),
            })
        })
        .collect();
    let ack_kinds: Vec<serde_json::Value> = [
        af_audit_runtime::closure::AckKind::AuditAppend,
        af_audit_runtime::closure::AckKind::AuditCommit,
        af_audit_runtime::closure::AckKind::AdmissionCommit,
        af_audit_runtime::closure::AckKind::ActionStart,
        af_audit_runtime::closure::AckKind::ProviderInvocation,
        af_audit_runtime::closure::AckKind::Outcome,
    ]
    .iter()
    .map(|kind| {
        serde_json::json!({
            "ack": kind.as_str(),
            "recovery": af_audit_runtime::closure::LostAck { kind: *kind }
                .recovery_classification(),
        })
    })
    .collect();
    let mut projection = base("Distinct recovery facts and ACK classification");
    projection["four_planes"] =
        serde_json::json!(["AUDIT_*", "ADMISSION_*", "INVOCATION_*", "OUTCOME_*"]);
    projection["ack_kinds"] = serde_json::Value::Array(ack_kinds);
    projection["p22_faults"] = serde_json::Value::Array(faults);
    projection["fact_conflation_code"] = serde_json::json!("CPC-016");
    render(&projection)
}

/// Export `durable-candidates`.
#[must_use]
pub fn durable_candidates_json() -> String {
    let outcomes = af_audit_runtime::closure::run_simulation_matrix();
    let designs: Vec<serde_json::Value> = [
        af_audit_runtime::closure::DurableDesign::DA,
        af_audit_runtime::closure::DurableDesign::DB,
        af_audit_runtime::closure::DurableDesign::DC,
    ]
    .iter()
    .map(|design| serde_json::json!({"design": design.as_str()}))
    .collect();
    let mut projection = base("Durable transaction candidate simulation");
    projection["designs"] = serde_json::Value::Array(designs);
    projection["simulation_outcome_count"] = serde_json::json!(outcomes.len());
    projection["production_status"] = serde_json::json!("BLOCKED_MISSING_MACHINE_CONTRACT");
    projection["overclaim_code"] = serde_json::json!("CPC-019/CPC-020");
    render(&projection)
}

/// Export `security-threats`.
#[must_use]
pub fn security_threats_json() -> String {
    let rows: Vec<serde_json::Value> = af_audit_runtime::closure::p22_threat_matrix()
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "threat_id": row.threat_id,
                "entry_surface": row.entry_surface,
                "attacker_capability": row.attacker_capability,
                "precondition": row.precondition,
                "forbidden_behavior": row.forbidden_behavior,
                "mitigation": row.mitigation,
                "test_reference": row.test_reference,
                "residual_risk": row.residual_risk,
                "evidence_level": row.evidence_level,
            })
        })
        .collect();
    let mut projection = base("P22 security threat matrix");
    projection["threat_count"] = serde_json::json!(rows.len());
    projection["threats"] = serde_json::Value::Array(rows);
    render(&projection)
}

/// Export `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P22 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "FULL_WIDTH_COMMITMENT_MODEL_VERIFIED",
        "POSTCOMMIT_REBINDING_REJECTED",
        "STORE_SCOPED_PERMIT_CONSUMPTION_VERIFIED",
        "LEGACY_AUTHORITY_CLOSURE_TESTED",
        "RECOVERY_FACT_SEPARATION_VERIFIED",
        "DURABLE_TRANSACTION_CANDIDATES_SIMULATED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "CRYPTOGRAPHIC_ANCHOR_VERIFIED",
        "PRODUCTION_SECURITY_CONFORMANCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
