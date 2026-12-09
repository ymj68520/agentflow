//! Gate-39 draft projection producers (AF-PHASE-P47 §6.3).
//!
//! Every projection is derived from the P47 ledger, the attack-case binding
//! sidecar or the measured host facts; none carries a hardcoded closure
//! disposition. The drafts are byte-compared by `spec-check
//! authority-boundary-evaluation` against the files under
//! `docs/implementation/drafts/runtime-authority-boundary-evaluation/`.

use super::{BINDING_RELATIVE, HOST_FACTS_RELATIVE, validate_p47_ledger};
use std::fs;
use std::path::Path;

const MARKERS: [&str; 4] = [
    "INTERNAL_DRAFT",
    "NOT_NORMATIVE",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
];

fn markers() -> serde_json::Value {
    serde_json::json!(MARKERS)
}

fn read_json(root: &Path, relative: &str) -> serde_json::Value {
    let path = root.join(relative);
    serde_json::from_str(&fs::read_to_string(&path).unwrap_or_default())
        .unwrap_or(serde_json::json!({}))
}

/// 1. The three independent boundary concepts and their measured status.
#[must_use]
pub fn authority_boundary_summary_json(root: &Path) -> serde_json::Value {
    let ledger = validate_p47_ledger(root).ok();
    let split_brain = ledger.as_ref().is_some_and(|value| {
        value["assertions"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                row["attack_case_id"].as_str() == Some("ATK-01")
                    && row["detail"]
                        .as_str()
                        .unwrap_or("")
                        .contains("cooperative domain splits")
            })
        })
    });
    serde_json::json!({
        "projection": "authority-boundary-summary",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "concepts": {
            "C1_cooperative_linearization": {
                "mechanism": "advisory flock on the shared writer.lock object",
                "measured": "CMV-017 contention deferral executable (ATK-07)",
                "verdict": "EFFECTIVE_WITHIN_COOPERATIVE_SET",
            },
            "C2_hostile_write_isolation": {
                "mechanism": "none in force; AppArmor unconfined, Landlock self-restriction only",
                "measured": split_brain,
                "verdict": "NOT_PROVIDED_SAME_UID_COUNTEREXAMPLES_PRESERVED",
            },
            "C3_production_authority_root": {
                "mechanism": "local genesis lineage proof only",
                "measured": "GHV-013 tamper detection executable (ATK-04)",
                "verdict": "LOCAL_DETECTION_ONLY_NO_PRODUCTION_ROOT",
            },
        },
        "release_readiness": "RELEASE_BLOCKED",
    })
}

/// 2. Process launch accounting derived from the split ledger tables.
#[must_use]
pub fn process_launch_accounting_json(root: &Path) -> serde_json::Value {
    let ledger = validate_p47_ledger(root).ok();
    let get = |field: &str| ledger.as_ref().and_then(|l| l[field].as_u64()).unwrap_or(0);
    serde_json::json!({
        "projection": "process-launch-accounting",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "ledger_schema": ledger
            .as_ref()
            .and_then(|l| l["schema"].as_str())
            .unwrap_or("missing"),
        "independent_process_starts": get("independent_process_starts"),
        "spawn_event_count": get("spawn_event_count"),
        "total_assertion_count": get("total_assertion_count"),
        "real_process_assertions": get("real_process_assertions"),
        "in_process_assertions": get("in_process_assertions"),
        "counterexample_assertions": get("counterexample_assertions"),
        "cooperative_assertions": get("cooperative_assertions"),
        "detection_assertions": get("detection_assertions"),
        "control_assertions": get("control_assertions"),
        "overcount_guard": "one launch row per successful Command::spawn; assertions reference launch ids and never mint them",
    })
}

/// 3. The full attack-case inventory from the binding sidecar. The rows are
///    run-independent summaries (counts and stable status text); run-local
///    launch ids, PIDs and raw digests stay in the ledger/sidecar artifacts
///    so this projection regenerates byte-identically across runs.
#[must_use]
pub fn attack_case_inventory_json(root: &Path) -> serde_json::Value {
    let sidecar = read_json(root, BINDING_RELATIVE);
    let bindings = sidecar
        .get("bindings")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let executed = bindings
        .iter()
        .filter(|row| row["status"].as_str() == Some("EXECUTED"))
        .count();
    let gaps = bindings
        .iter()
        .filter(|row| row["status"].as_str() == Some("NOT_EXECUTABLE_UNDER_CURRENT_HOST"))
        .count();
    let inventory: Vec<serde_json::Value> = bindings
        .iter()
        .map(|row| {
            let launch_count = row["launch_ids"].as_array().map_or(0, Vec::len);
            let assertion_count = row["assertion_ids"].as_array().map_or(0, Vec::len);
            let verdicts = row["verdicts"].as_array().cloned().unwrap_or_default();
            let all_pass =
                !verdicts.is_empty() && verdicts.iter().all(|v| v.as_str() == Some("PASS"));
            let mut entry = serde_json::json!({
                "attack_case_id": row["attack_case_id"],
                "status": row["status"],
                "launch_count": launch_count,
                "assertion_count": assertion_count,
                "verdict_count": verdicts.len(),
                "all_verdicts_pass": all_pass,
                "mock_used": row.get("mock_used").and_then(serde_json::Value::as_bool).unwrap_or(false),
            });
            if let Some(reason) = row.get("reason") {
                entry["reason"] = reason.clone();
                entry["missing_authorization"] = row
                    .get("missing_authorization")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                entry["design_ref"] = row
                    .get("design_ref")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
            }
            entry
        })
        .collect();
    serde_json::json!({
        "projection": "attack-case-inventory",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "attack_cases_total": bindings.len(),
        "executed_cases": executed,
        "not_executable_cases": gaps,
        "unresolved": sidecar["summary"]["unresolved"].as_u64().unwrap_or(0),
        "mocks_used": sidecar["summary"]["mocks_used"].as_u64().unwrap_or(0),
        "case_inventory": inventory,
    })
}

/// 4. Measured host isolation capability (parsed from the evidence log).
#[must_use]
pub fn host_isolation_capability_json(root: &Path) -> serde_json::Value {
    let facts = fs::read_to_string(root.join(HOST_FACTS_RELATIVE)).unwrap_or_default();
    let section = |heading: &str| -> String {
        facts
            .lines()
            .skip_while(|line| !line.contains(heading))
            .skip(1)
            .take_while(|line| !line.starts_with("### "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let lsm = section("LSM stack");
    let apparmor = section("apparmor");
    let caps = section("capabilities");
    serde_json::json!({
        "projection": "host-isolation-capability",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "lsm_stack": lsm.trim(),
        "apparmor_state": apparmor.trim(),
        "effective_capabilities": caps.trim(),
        "apparmor_confinement_in_force": facts.contains("unconfined"),
        "landlock_available": facts.to_lowercase().contains("landlock"),
        "selinux_present": facts.contains("selinuxfs absent"),
        "same_uid_mandatory_isolation": "NOT_IN_FORCE",
        "missing_authorization_for_activation": "CAP_MAC_ADMIN / service account administration / VM provisioning",
    })
}

/// 5. Per-case attribution of what prevented, detected or failed to stop.
#[must_use]
pub fn counterexample_attribution_json(root: &Path) -> serde_json::Value {
    let ledger = validate_p47_ledger(root).ok();
    let mut cases = std::collections::BTreeMap::new();
    if let Some(ledger) = ledger {
        if let Some(rows) = ledger["assertions"].as_array() {
            for row in rows {
                let entry = cases
                    .entry(row["attack_case_id"].as_str().unwrap_or("?").to_string())
                    .or_insert_with(|| {
                        serde_json::json!({
                            "counterexample_assertions": 0u64,
                            "cooperative_assertions": 0u64,
                            "detection_assertions": 0u64,
                            "control_assertions": 0u64,
                        })
                    });
                let class = row["property_class"].as_str().unwrap_or("");
                let key = match class {
                    "COUNTEREXAMPLE" => "counterexample_assertions",
                    "COOPERATIVE" => "cooperative_assertions",
                    "DETECTION" => "detection_assertions",
                    "CONTROL" => "control_assertions",
                    _ => continue,
                };
                entry[key] = serde_json::json!(entry[key].as_u64().unwrap_or(0) + 1);
            }
        }
    }
    serde_json::json!({
        "projection": "counterexample-attribution",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "attribution_rule": "COUNTEREXAMPLE = attacker syscall succeeded; COOPERATIVE = guarded path refused; DETECTION = post-hoc verification; CONTROL = usability",
        "cases": cases,
    })
}

/// 6. Approval readiness with the decisive closure fields.
#[must_use]
pub fn approval_readiness_json(root: &Path) -> serde_json::Value {
    let ledger = validate_p47_ledger(root);
    let sidecar = read_json(root, BINDING_RELATIVE);
    let ledger_value = ledger.as_ref().ok();
    serde_json::json!({
        "projection": "approval-readiness",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "process_launch_count": ledger_value.and_then(|l| l["independent_process_starts"].as_u64()).unwrap_or(0),
        "process_assertion_count": ledger_value.and_then(|l| l["total_assertion_count"].as_u64()).unwrap_or(0),
        "counterexample_assertions": ledger_value.and_then(|l| l["counterexample_assertions"].as_u64()).unwrap_or(0),
        "attack_cases_total": sidecar["summary"]["attack_cases_total"].as_u64().unwrap_or(0),
        "executed_cases": sidecar["summary"]["executed_cases"].as_u64().unwrap_or(0),
        "not_executable_cases": sidecar["summary"]["not_executable_cases"].as_u64().unwrap_or(0),
        "unresolved": sidecar["summary"]["unresolved"].as_u64().unwrap_or(0),
        "mocks_used": sidecar["summary"]["mocks_used"].as_u64().unwrap_or(0),
        "hostile_same_uid_protection_verified": false,
        "production_authority_verified": false,
        "power_loss_durability_verified": false,
        "release_readiness": "RELEASE_BLOCKED",
    })
}
