//! Gate-40 draft projection producers (AF-PHASE-P48 §5.3).
//!
//! Every projection is derived from the P48 ledger, the case-binding
//! sidecar, the observed object inventory or the permission-gate record.
//! Run-local values (PIDs, inodes, devices, absolute temp paths, raw byte
//! digests) never enter a projection, so the drafts regenerate
//! byte-identically across distinct runs. The drafts are byte-compared by
//! `spec-check cross-uid-isolation-evaluation` against the files under
//! `docs/implementation/drafts/runtime-cross-uid-isolation-evaluation/`.

use super::{
    BINDING_RELATIVE, HOST_FACTS_RELATIVE, INVENTORY_RELATIVE, PERMISSION_GATE_RELATIVE,
    validate_p48_ledger,
};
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

/// 1. The three conditions and their measured dispositions.
#[must_use]
pub fn cross_uid_isolation_summary_json(root: &Path) -> serde_json::Value {
    let ledger = validate_p48_ledger(root).ok();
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
        "projection": "cross-uid-isolation-summary",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "conditions": {
            "C0_same_uid_writable_baseline": {
                "executed": true,
                "measured": "P47 attack child rerun preserves same-UID attack success under the single-UID layout",
                "atk01_cooperative_domain_split_preserved": split_brain,
                "verdict": "COUNTEREXAMPLES_PRESERVED",
            },
            "C1_distinct_uid_protected_directory": {
                "executed": false,
                "measured": "no section-0.2 authorization packet and no account administration grant",
                "verdict": "NOT_EXECUTABLE_UNDER_CURRENT_HOST",
            },
            "C2_authorized_service_maintainer": {
                "executed": false,
                "measured": "three-identity Service/Admin UID layout cannot be provisioned",
                "verdict": "NOT_EXECUTABLE_UNDER_CURRENT_HOST",
            },
        },
        "scope_limitation": "any future C1 success applies only to distinct-UID attackers; CMV-054 hostile same-UID stays BLOCKED",
        "release_readiness": "RELEASE_BLOCKED",
    })
}

/// 2. Process launch accounting derived from the split ledger tables.
#[must_use]
pub fn process_launch_accounting_json(root: &Path) -> serde_json::Value {
    let ledger = validate_p48_ledger(root).ok();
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

/// 3. Run-independent per-case inventory from the binding sidecar. The rows
///    carry counts and stable status text only; run-local launch ids, PIDs
///    and raw digests stay in the ledger/sidecar artifacts.
#[must_use]
pub fn condition_case_inventory_json(root: &Path) -> serde_json::Value {
    let sidecar = read_json(root, BINDING_RELATIVE);
    let bindings = sidecar
        .get("bindings")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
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
                "condition": row["condition"],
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
        "projection": "condition-case-inventory",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "attack_cases_total": bindings.len(),
        "executed_c0_cases": sidecar["summary"]["executed_c0_cases"].as_u64().unwrap_or(0),
        "not_executable_cases": sidecar["summary"]["not_executable_cases"].as_u64().unwrap_or(0),
        "c1_not_executable": sidecar["summary"]["c1_not_executable"].as_u64().unwrap_or(0),
        "c2_not_executable": sidecar["summary"]["c2_not_executable"].as_u64().unwrap_or(0),
        "unresolved": sidecar["summary"]["unresolved"].as_u64().unwrap_or(0),
        "mocks_used": sidecar["summary"]["mocks_used"].as_u64().unwrap_or(0),
        "case_inventory": inventory,
    })
}

/// 4. The observed current-layout object inventory reduced to its
///    run-independent identity (relative object names, types, modes and
///    owner triple). Absolute paths, inodes and byte digests are excluded.
#[must_use]
pub fn current_layout_object_inventory_json(root: &Path) -> serde_json::Value {
    let inventory = read_json(root, INVENTORY_RELATIVE);
    let objects = inventory
        .get("objects")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let stable_objects: Vec<serde_json::Value> = objects
        .iter()
        .map(|row| {
            serde_json::json!({
                "relative_path": row["relative_path"],
                "file_type": row["file_type"],
                "mode": row["mode"],
                "uid": row["uid"],
                "gid": row["gid"],
            })
        })
        .collect();
    let ancestors = inventory
        .get("ancestors")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let stable_ancestors: Vec<serde_json::Value> = ancestors
        .iter()
        .map(|row| {
            let path = row["path"].as_str().unwrap_or("");
            let role = if path == "/" {
                "fs_root"
            } else if path.ends_with("/tmp") || path == "/tmp" {
                "temp_dir"
            } else {
                "store_root"
            };
            serde_json::json!({
                "role": role,
                "file_type": row["file_type"],
                "mode": row["mode"],
                "uid": row["uid"],
                "gid": row["gid"],
            })
        })
        .collect();
    serde_json::json!({
        "projection": "current-layout-object-inventory",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "captured_uid": inventory["captured_identity"]["uid"].as_u64().unwrap_or(0),
        "apparmor_profile": inventory["captured_identity"]["apparmor_profile"]
            .as_str()
            .unwrap_or("missing"),
        "cap_eff": inventory["captured_identity"]["cap_eff"].as_str().unwrap_or("missing"),
        "ancestors": stable_ancestors,
        "objects": stable_objects,
        "single_uid_layout": stable_objects.iter().all(|row| row["uid"].as_u64() == Some(1000)),
    })
}

/// 5. Permission-gate status parsed from the governed markdown record. The
///    eight packet elements are reported exactly as the record marks them.
#[must_use]
pub fn permission_gate_status_json(root: &Path) -> serde_json::Value {
    let record = fs::read_to_string(root.join(PERMISSION_GATE_RELATIVE)).unwrap_or_default();
    let elements = [
        ("1", "VM identity"),
        ("2", "Host isolation"),
        ("3", "Snapshot/rollback"),
        ("4", "Test accounts and groups"),
        ("5", "Mutable directories/permissions"),
        ("6", "Responsible owner"),
        ("7", "Validity window"),
        ("8", "Audit log location"),
    ];
    let mut rows = Vec::new();
    for (number, label) in elements {
        let status = record
            .lines()
            .find(|line| line.contains(&format!("| {number} |")) && line.contains(label))
            .and_then(|line| line.split('|').nth(3).map(str::trim))
            .unwrap_or("MISSING");
        rows.push(serde_json::json!({
            "element": label,
            "status": status,
        }));
    }
    let facts = fs::read_to_string(root.join(HOST_FACTS_RELATIVE)).unwrap_or_default();
    serde_json::json!({
        "projection": "permission-gate-status",
        "status_markers": markers(),
        "freeze_eligibility": "BLOCKED",
        "gate_disposition": if record.contains("NOT_AUTHORIZED") {
            "NOT_AUTHORIZED"
        } else {
            "UNRECORDED"
        },
        "authorization_packet_elements": rows,
        "host_capability_facts": {
            "effective_capabilities_zero": facts.contains("CapEff: 0000000000000000"),
            "apparmor_unconfined": facts.contains("unconfined"),
            "account_administration_granted": false,
            "vm_provisioning_granted": false,
        },
    })
}

/// 6. Approval readiness with the decisive closure fields.
#[must_use]
pub fn approval_readiness_json(root: &Path) -> serde_json::Value {
    let ledger = validate_p48_ledger(root);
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
        "executed_c0_cases": sidecar["summary"]["executed_c0_cases"].as_u64().unwrap_or(0),
        "not_executable_cases": sidecar["summary"]["not_executable_cases"].as_u64().unwrap_or(0),
        "unresolved": sidecar["summary"]["unresolved"].as_u64().unwrap_or(0),
        "mocks_used": sidecar["summary"]["mocks_used"].as_u64().unwrap_or(0),
        "hostile_same_uid_protection_verified": false,
        "cross_uid_isolation_verified": false,
        "production_authority_verified": false,
        "power_loss_durability_verified": false,
        "release_readiness": "RELEASE_BLOCKED",
    })
}
