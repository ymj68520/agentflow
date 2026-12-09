//! Gate 40 — cross-UID isolated authority enforcement evaluation
//! (AF-PHASE-P48-ISOLATED-AUTHORITY-ENFORCEMENT@1).
//!
//! P48 can only execute its C0 historical control on this host: the unchanged
//! P47 attack child reruns the same-UID attack subset as real processes and
//! its counterexamples stay preserved. The C1 (distinct attacker UID against
//! a service-owned directory plus an authorized write interface) and C2
//! (three-identity authorized service/maintainer operation) conditions have
//! no section-0.2 authorization packet and no account administration grant,
//! so they remain honest `NOT_EXECUTABLE_UNDER_CURRENT_HOST` gap rows.
//!
//! The gate recomputes every verdict from the emitted artifacts: the split
//! launch/assertion ledger with inline raw-byte digests, the case-binding
//! sidecar with its cross-run ledger hash, the observed current-layout
//! object inventory, the host facts and the permission-gate record. The
//! release disposition stays RELEASE_BLOCKED and CMV-054/055/056 remain
//! BLOCKED; a cross-UID success could never strengthen the same-UID claim.

pub mod projection;

use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub const LEDGER_RELATIVE: &str =
    "docs/implementation/evidence/p48-logs/cross-uid-isolation-ledger.json";
pub const BINDING_RELATIVE: &str =
    "docs/implementation/evidence/p48-logs/p48-isolation-case-bindings.v1.json";
pub const INVENTORY_RELATIVE: &str =
    "docs/implementation/evidence/p48-logs/p48-object-inventory.json";
pub const HOST_FACTS_RELATIVE: &str = "docs/implementation/evidence/p48-logs/00-host-facts.txt";
pub const PERMISSION_GATE_RELATIVE: &str = "docs/implementation/P48-PERMISSION-GATE-RECORD.md";

pub const EXPECTED_LAUNCHES: u64 = 16;
pub const EXPECTED_ASSERTIONS: u64 = 21;
pub const EXPECTED_REAL_ASSERTIONS: u64 = 18;
pub const EXPECTED_IN_PROCESS_ASSERTIONS: u64 = 3;
pub const EXPECTED_C0_CASES: u64 = 10;
pub const EXPECTED_C1_GAPS: u64 = 3;
pub const EXPECTED_C2_GAPS: u64 = 2;
pub const EXPECTED_GAP_CASES: u64 = 5;
pub const EXPECTED_TOTAL_CASES: u64 = 15;
pub const MIN_COUNTEREXAMPLES: u64 = 10;
pub const EXPECTED_COOPERATIVE: u64 = 5;
pub const EXPECTED_DETECTION: u64 = 2;
pub const EXPECTED_CONTROLS: u64 = 2;
pub const EXPECTED_COUNTEREXAMPLES: u64 = 12;
pub const CURRENT_UID: u64 = 1000;

const LAUNCH_FIELDS: [&str; 18] = [
    "launch_id",
    "case_id",
    "attack_case_id",
    "condition",
    "child_pid",
    "parent_pid",
    "command_role",
    "command_argv",
    "input_digest",
    "exit_status",
    "raw_stdout",
    "raw_stderr",
    "raw_stdout_digest",
    "raw_stderr_digest",
    "security_domain",
    "disposable_store",
    "evidence_level",
    "raw_byte_verification",
];

const ASSERTION_FIELDS: [&str; 11] = [
    "assertion_id",
    "case_id",
    "attack_case_id",
    "condition",
    "launch_id",
    "in_process",
    "property_class",
    "expected",
    "parsed_actual",
    "verdict",
    "evidence_level",
];

/// One gate-40 oracle verdict, recomputed from the emitted artifacts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CrossUidIsolationVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn read_json(root: &Path, relative: &str) -> Result<serde_json::Value, String> {
    let path = root.join(relative);
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("missing artifact {relative}: {error}"))?;
    serde_json::from_str(&text).map_err(|error| format!("invalid JSON in {relative}: {error}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn expect(errors: &mut Vec<String>, condition: bool, message: &str) {
    if !condition {
        errors.push(message.to_string());
    }
}

/// Validates the P48 split ledger from raw bytes and table counts.
///
/// # Errors
/// Returns every discovered validation error as a human-readable string.
pub fn validate_p48_ledger(root: &Path) -> Result<serde_json::Value, Vec<String>> {
    let ledger = read_json(root, LEDGER_RELATIVE).map_err(|error| vec![error])?;
    let mut errors = Vec::new();

    expect(
        &mut errors,
        ledger.get("schema").and_then(|v| v.as_str()) == Some("p48-cross-uid-isolation-ledger-v1"),
        "ledger schema must be p48-cross-uid-isolation-ledger-v1",
    );
    expect(
        &mut errors,
        ledger.get("release_readiness").and_then(|v| v.as_str()) == Some("RELEASE_BLOCKED"),
        "release_readiness must remain RELEASE_BLOCKED",
    );
    for code in ["CMV-054", "CMV-055", "CMV-056"] {
        let blocked = ledger
            .get("non_claims")
            .and_then(|v| v.get(code))
            .and_then(|v| v.as_str())
            .is_some_and(|text| text.contains("BLOCKED"));
        expect(&mut errors, blocked, &format!("{code} non-claim missing"));
    }

    let launches = ledger.get("launches").and_then(|v| v.as_array());
    let assertions = ledger.get("assertions").and_then(|v| v.as_array());
    let (Some(launches), Some(assertions)) = (launches, assertions) else {
        return Err(vec![
            "ledger must contain launches[] and assertions[]".to_string(),
        ]);
    };

    let mut launch_ids = std::collections::BTreeSet::new();
    let mut pids = std::collections::BTreeSet::new();
    for row in launches {
        let object = row
            .as_object()
            .ok_or_else(|| vec!["launch row is not an object".to_string()])?;
        for field in LAUNCH_FIELDS {
            expect(
                &mut errors,
                object.contains_key(field),
                &format!("launch row missing {field}"),
            );
        }
        let launch_id = row["launch_id"].as_str().unwrap_or_default();
        expect(
            &mut errors,
            launch_ids.insert(launch_id.to_string()),
            "duplicate launch id",
        );
        let pid = row["child_pid"].as_u64().unwrap_or_default();
        expect(
            &mut errors,
            pids.insert(pid),
            "duplicate child pid across launches",
        );
        expect(
            &mut errors,
            row["evidence_level"].as_str() == Some("REAL_PROCESS"),
            "launch evidence_level must be REAL_PROCESS",
        );
        expect(
            &mut errors,
            row["raw_byte_verification"].as_str() == Some("RAW_VERIFIED"),
            "launch raw_byte_verification must be RAW_VERIFIED",
        );
        expect(
            &mut errors,
            row["condition"].as_str() == Some("C0_SAME_UID_WRITABLE_BASELINE"),
            "every executed launch belongs to the C0 condition",
        );
        let stdout = row["raw_stdout"].as_str().unwrap_or("");
        let stderr = row["raw_stderr"].as_str().unwrap_or("");
        expect(
            &mut errors,
            !stdout.is_empty(),
            "blank raw stdout in launch row",
        );
        expect(
            &mut errors,
            sha256_hex(stdout.as_bytes()) == row["raw_stdout_digest"].as_str().unwrap_or(""),
            &format!("stdout digest mismatch on {launch_id}"),
        );
        expect(
            &mut errors,
            sha256_hex(stderr.as_bytes()) == row["raw_stderr_digest"].as_str().unwrap_or(""),
            &format!("stderr digest mismatch on {launch_id}"),
        );
        expect(
            &mut errors,
            row["security_domain"]["apparmor_profile"].as_str() == Some("unconfined"),
            "P48 processes must run unconfined",
        );
        expect(
            &mut errors,
            row["security_domain"]["uid"].as_u64() == Some(CURRENT_UID),
            "P48 processes must run under the single unprivileged UID 1000",
        );
    }

    for row in assertions {
        for field in ASSERTION_FIELDS {
            expect(
                &mut errors,
                row.get(field).is_some(),
                &format!("assertion row missing {field}"),
            );
        }
        expect(
            &mut errors,
            row["verdict"].as_str() == Some("PASS"),
            &format!(
                "assertion {} not PASS",
                row["assertion_id"].as_str().unwrap_or("?")
            ),
        );
        let in_process = row["in_process"].as_bool().unwrap_or(false);
        let launch_id = row["launch_id"].as_str().unwrap_or("");
        if in_process {
            expect(
                &mut errors,
                launch_id.is_empty(),
                "in-process assertion must not bind a launch",
            );
        } else {
            expect(
                &mut errors,
                launch_ids.contains(launch_id),
                &format!(
                    "orphan assertion {} references unknown launch",
                    row["assertion_id"].as_str().unwrap_or("?")
                ),
            );
        }
    }

    let class_count = |class: &str| {
        assertions
            .iter()
            .filter(|row| row["property_class"].as_str() == Some(class))
            .count() as u64
    };
    let table_counts = [
        ("independent_process_starts", launches.len() as u64),
        ("spawn_event_count", launches.len() as u64),
        ("total_assertion_count", assertions.len() as u64),
        (
            "real_process_assertions",
            assertions
                .iter()
                .filter(|row| !row["in_process"].as_bool().unwrap_or(true))
                .count() as u64,
        ),
        (
            "in_process_assertions",
            assertions
                .iter()
                .filter(|row| row["in_process"].as_bool().unwrap_or(false))
                .count() as u64,
        ),
        ("counterexample_assertions", class_count("COUNTEREXAMPLE")),
        ("cooperative_assertions", class_count("COOPERATIVE")),
        ("detection_assertions", class_count("DETECTION")),
        ("control_assertions", class_count("CONTROL")),
    ];
    for (field, expected) in table_counts {
        expect(
            &mut errors,
            ledger.get(field).and_then(serde_json::Value::as_u64) == Some(expected),
            &format!("summary {field} disagrees with table count {expected}"),
        );
    }
    expect(
        &mut errors,
        ledger["independent_process_starts"].as_u64() == Some(EXPECTED_LAUNCHES),
        "launch count drift",
    );
    expect(
        &mut errors,
        ledger["total_assertion_count"].as_u64() == Some(EXPECTED_ASSERTIONS),
        "assertion count drift",
    );
    expect(
        &mut errors,
        ledger["real_process_assertions"].as_u64() == Some(EXPECTED_REAL_ASSERTIONS)
            && ledger["in_process_assertions"].as_u64() == Some(EXPECTED_IN_PROCESS_ASSERTIONS),
        "real/in-process assertion split drift",
    );
    expect(
        &mut errors,
        ledger["counterexample_assertions"].as_u64() == Some(EXPECTED_COUNTEREXAMPLES),
        "counterexample count drift",
    );
    expect(
        &mut errors,
        ledger["cooperative_assertions"].as_u64() == Some(EXPECTED_COOPERATIVE),
        "cooperative count drift",
    );
    expect(
        &mut errors,
        ledger["detection_assertions"].as_u64() == Some(EXPECTED_DETECTION),
        "detection count drift",
    );
    expect(
        &mut errors,
        ledger["control_assertions"].as_u64() == Some(EXPECTED_CONTROLS),
        "control count drift",
    );
    expect(
        &mut errors,
        ledger["not_executable_cases"].as_u64() == Some(EXPECTED_GAP_CASES),
        "not-executable count drift",
    );
    expect(
        &mut errors,
        ledger["counterexample_assertions"].as_u64().unwrap_or(0) >= MIN_COUNTEREXAMPLES,
        "not enough preserved C0 counterexamples",
    );

    let split_brain = assertions.iter().any(|row| {
        row["attack_case_id"].as_str() == Some("ATK-01")
            && row["detail"]
                .as_str()
                .unwrap_or("")
                .contains("cooperative domain splits")
    });
    expect(
        &mut errors,
        split_brain,
        "ATK-01 split-brain counterexample must be preserved under C0",
    );

    if errors.is_empty() {
        Ok(ledger)
    } else {
        Err(errors)
    }
}

/// Validates the case-binding sidecar, its condition split and hash binding.
///
/// # Errors
/// Returns every discovered validation error.
pub fn validate_case_bindings(
    root: &Path,
    ledger: &serde_json::Value,
) -> Result<serde_json::Value, Vec<String>> {
    let sidecar = read_json(root, BINDING_RELATIVE).map_err(|error| vec![error])?;
    let mut errors = Vec::new();
    expect(
        &mut errors,
        sidecar.get("schema").and_then(|v| v.as_str()) == Some("p48-isolation-case-bindings-v1"),
        "sidecar schema drift",
    );

    let compact = serde_json::to_string(ledger).expect("ledger serializes");
    let recomputed = sha256_hex(compact.as_bytes());
    expect(
        &mut errors,
        sidecar["generated_from"]["ledger_sha256"].as_str() == Some(recomputed.as_str()),
        "sidecar ledger hash binding is stale",
    );

    let bindings = sidecar.get("bindings").and_then(|v| v.as_array());
    let Some(bindings) = bindings else {
        return Err(vec!["sidecar must contain bindings[]".to_string()]);
    };
    let launch_ids: std::collections::BTreeSet<&str> = ledger["launches"]
        .as_array()
        .expect("launches array")
        .iter()
        .filter_map(|row| row["launch_id"].as_str())
        .collect();
    let executed = bindings
        .iter()
        .filter(|row| row["status"].as_str() == Some("EXECUTED"))
        .count() as u64;
    let gaps = bindings
        .iter()
        .filter(|row| row["status"].as_str() == Some("NOT_EXECUTABLE_UNDER_CURRENT_HOST"))
        .count() as u64;
    let c1 = bindings
        .iter()
        .filter(|row| {
            row["condition"]
                .as_str()
                .is_some_and(|c| c.starts_with("C1_"))
        })
        .count() as u64;
    let c2 = bindings
        .iter()
        .filter(|row| {
            row["condition"]
                .as_str()
                .is_some_and(|c| c.starts_with("C2_"))
        })
        .count() as u64;
    expect(
        &mut errors,
        executed == EXPECTED_C0_CASES,
        "C0 executed case count drift",
    );
    expect(
        &mut errors,
        gaps == EXPECTED_GAP_CASES,
        "authorization-gap count drift",
    );
    expect(&mut errors, c1 == EXPECTED_C1_GAPS, "C1 gap count drift");
    expect(&mut errors, c2 == EXPECTED_C2_GAPS, "C2 gap count drift");

    for row in bindings {
        match row["status"].as_str() {
            Some("EXECUTED") => {
                let ids = row["launch_ids"].as_array().map_or(0, Vec::len);
                expect(&mut errors, ids > 0, "executed row without launches");
                expect(
                    &mut errors,
                    row["condition"].as_str() == Some("C0_SAME_UID_WRITABLE_BASELINE"),
                    "executed row must be a C0 condition",
                );
                expect(
                    &mut errors,
                    !row["artifact_digests"]
                        .as_array()
                        .is_some_and(Vec::is_empty),
                    "executed row missing artifact digests",
                );
                let all_pass = row["verdicts"]
                    .as_array()
                    .is_some_and(|verdicts| verdicts.iter().all(|v| v.as_str() == Some("PASS")));
                expect(&mut errors, all_pass, "non-PASS verdict in sidecar");
                let known = row["launch_ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .all(|v| launch_ids.contains(v.as_str().unwrap_or("")));
                expect(&mut errors, known, "sidecar references unknown launch");
                expect(
                    &mut errors,
                    row.get("mock_used").and_then(serde_json::Value::as_bool) == Some(false),
                    "mock used in an executed row",
                );
            }
            Some("NOT_EXECUTABLE_UNDER_CURRENT_HOST") => {
                expect(
                    &mut errors,
                    row["launch_ids"].as_array().is_some_and(Vec::is_empty),
                    "gap row must not carry launches",
                );
                expect(
                    &mut errors,
                    row.get("reason")
                        .and_then(|v| v.as_str())
                        .is_some_and(|s| !s.is_empty()),
                    "gap row missing reason",
                );
                expect(
                    &mut errors,
                    row.get("missing_authorization")
                        .and_then(|v| v.as_str())
                        .is_some_and(|s| !s.is_empty()),
                    "gap row missing missing_authorization",
                );
                expect(
                    &mut errors,
                    row.get("design_ref")
                        .and_then(|v| v.as_str())
                        .is_some_and(|s| !s.is_empty()),
                    "gap row missing design_ref",
                );
                expect(
                    &mut errors,
                    row.get("mock_used").and_then(serde_json::Value::as_bool) == Some(false),
                    "gap row must declare mock_used=false",
                );
            }
            _ => errors.push(format!(
                "unknown binding status in {}",
                row["attack_case_id"]
            )),
        }
    }

    let summary = sidecar.get("summary");
    expect(
        &mut errors,
        summary.and_then(|s| s["unresolved"].as_u64()) == Some(0),
        "unresolved must be zero",
    );
    expect(
        &mut errors,
        summary.and_then(|s| s["mocks_used"].as_u64()) == Some(0),
        "no mocks are allowed",
    );
    expect(
        &mut errors,
        summary.and_then(|s| s["independent_launches"].as_u64()) == Some(EXPECTED_LAUNCHES),
        "sidecar launch count drift",
    );
    expect(
        &mut errors,
        summary.and_then(|s| s["attack_cases_total"].as_u64()) == Some(EXPECTED_TOTAL_CASES),
        "attack case total drift",
    );
    expect(
        &mut errors,
        summary.and_then(|s| s["c1_not_executable"].as_u64()) == Some(EXPECTED_C1_GAPS)
            && summary.and_then(|s| s["c2_not_executable"].as_u64()) == Some(EXPECTED_C2_GAPS),
        "condition split drift",
    );

    if errors.is_empty() {
        Ok(sidecar)
    } else {
        Err(errors)
    }
}

/// Validates the observed current-layout object inventory: the host still
/// presents a single-UID layout, which is the precondition that makes C1/C2
/// gap rows honest rather than assumed.
///
/// # Errors
/// Returns every discovered validation error.
pub fn validate_object_inventory(root: &Path) -> Result<serde_json::Value, Vec<String>> {
    let inventory = read_json(root, INVENTORY_RELATIVE).map_err(|error| vec![error])?;
    let mut errors = Vec::new();
    expect(
        &mut errors,
        inventory.get("schema").and_then(|v| v.as_str()) == Some("p48-object-inventory-v1"),
        "inventory schema drift",
    );
    let identity = inventory.get("captured_identity");
    expect(
        &mut errors,
        identity.and_then(|v| v["uid"].as_u64()) == Some(CURRENT_UID),
        "inventory identity must be UID 1000",
    );
    expect(
        &mut errors,
        identity.and_then(|v| v["apparmor_profile"].as_str()) == Some("unconfined"),
        "inventory identity must be unconfined",
    );
    expect(
        &mut errors,
        identity.and_then(|v| v["cap_eff"].as_str()) == Some("0000000000000000"),
        "inventory identity must hold zero effective capabilities",
    );
    let objects = inventory
        .get("objects")
        .and_then(|v| v.as_array())
        .ok_or_else(|| vec!["inventory must contain objects[]".to_string()])?;
    let names: std::collections::BTreeSet<&str> = objects
        .iter()
        .filter_map(|row| row["relative_path"].as_str())
        .collect();
    for expected in [
        "writer.lock",
        "p33.owner",
        "commit.pointer",
        "generations/gen-1.snap",
    ] {
        expect(
            &mut errors,
            names.contains(expected),
            &format!("inventory missing object {expected}"),
        );
    }
    for row in objects {
        expect(
            &mut errors,
            row["uid"].as_u64() == Some(CURRENT_UID) && row["gid"].as_u64() == Some(CURRENT_UID),
            &format!(
                "object {} not owned by the single unprivileged identity",
                row["relative_path"].as_str().unwrap_or("?")
            ),
        );
    }
    let ancestors = inventory
        .get("ancestors")
        .and_then(|v| v.as_array())
        .ok_or_else(|| vec!["inventory must contain ancestors[]".to_string()])?;
    let tmp = ancestors.iter().find(|row| {
        row["path"]
            .as_str()
            .is_some_and(|p| p.ends_with("/tmp") || p == "/tmp")
    });
    expect(
        &mut errors,
        tmp.is_some_and(|row| {
            row["mode"].as_str() == Some("1777") && row["uid"].as_u64() == Some(0)
        }),
        "the /tmp ancestor must remain a root-owned sticky directory",
    );
    if errors.is_empty() {
        Ok(inventory)
    } else {
        Err(errors)
    }
}

/// Validates the permission-gate record: the section-0.2 eight-element
/// authorization packet must be explicitly documented as missing and the
/// gate disposition must be NOT_AUTHORIZED.
///
/// # Errors
/// Returns every discovered validation error.
pub fn validate_permission_gate_record(root: &Path) -> Result<(), Vec<String>> {
    let path = root.join(PERMISSION_GATE_RELATIVE);
    let text = fs::read_to_string(&path)
        .map_err(|error| vec![format!("missing permission-gate record: {error}")])?;
    let mut errors = Vec::new();
    for token in [
        "NOT_AUTHORIZED",
        "VM identity",
        "host isolation",
        "snapshot/rollback",
        "test accounts",
        "mutable directories",
        "owner",
        "validity window",
        "audit log location",
    ] {
        expect(
            &mut errors,
            text.contains(token),
            &format!("permission-gate record must address: {token}"),
        );
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Combined gate model validation: ledger, bindings, inventory, host facts
/// and the permission-gate record.
#[must_use]
pub fn validate_cross_uid_isolation(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    let ledger = match validate_p48_ledger(root) {
        Ok(ledger) => ledger,
        Err(ledger_errors) => {
            errors.extend(ledger_errors);
            return errors;
        }
    };
    if let Err(binding_errors) = validate_case_bindings(root, &ledger) {
        errors.extend(binding_errors);
    }
    if let Err(inventory_errors) = validate_object_inventory(root) {
        errors.extend(inventory_errors);
    }
    if let Err(gate_errors) = validate_permission_gate_record(root) {
        errors.extend(gate_errors);
    }
    let facts = fs::read_to_string(root.join(HOST_FACTS_RELATIVE)).unwrap_or_default();
    for token in ["unconfined", "landlock", "CapEff: 0000000000000000"] {
        if !facts.contains(token) {
            errors.push(format!("host facts missing required measurement {token}"));
        }
    }
    errors
}

fn verdict(
    case_id: &str,
    passed: bool,
    detail: &str,
    verification_type: &str,
) -> CrossUidIsolationVerdict {
    CrossUidIsolationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "cross_uid_isolation_evaluation_v1".to_string(),
        verification_type: verification_type.to_string(),
    }
}

/// Derives the gate oracle verdicts from the validated artifacts. Every
/// result is computed; nothing is hardcoded to pass.
#[must_use]
pub fn run_cross_uid_isolation_oracle(root: &Path) -> Vec<CrossUidIsolationVerdict> {
    let mut verdicts = Vec::new();
    let Ok(ledger) = read_json(root, LEDGER_RELATIVE) else {
        verdicts.push(verdict(
            "P48-LEDGER-00",
            false,
            "ledger artifact unreadable",
            "STRUCTURAL",
        ));
        return verdicts;
    };
    let Ok(sidecar) = read_json(root, BINDING_RELATIVE) else {
        verdicts.push(verdict(
            "P48-BINDING-00",
            false,
            "sidecar artifact unreadable",
            "STRUCTURAL",
        ));
        return verdicts;
    };
    let Some(bindings) = sidecar["bindings"].as_array() else {
        verdicts.push(verdict(
            "P48-BINDING-01",
            false,
            "bindings array missing",
            "STRUCTURAL",
        ));
        return verdicts;
    };

    for row in bindings {
        let case_id = row["attack_case_id"].as_str().unwrap_or("unknown");
        match row["status"].as_str() {
            Some("EXECUTED") => {
                let launches = row["launch_ids"].as_array().map_or(0, Vec::len);
                let all_pass = row["verdicts"].as_array().is_some_and(|verdicts| {
                    !verdicts.is_empty() && verdicts.iter().all(|v| v.as_str() == Some("PASS"))
                });
                let passed = launches > 0 && all_pass;
                verdicts.push(verdict(
                    case_id,
                    passed,
                    &format!("C0: {launches} real launch(es), all verdicts PASS"),
                    "RUNTIME_PROCESS",
                ));
            }
            Some("NOT_EXECUTABLE_UNDER_CURRENT_HOST") => {
                let honest = row
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.is_empty())
                    && row.get("mock_used").and_then(serde_json::Value::as_bool) == Some(false)
                    && row
                        .get("missing_authorization")
                        .and_then(|v| v.as_str())
                        .is_some_and(|s| !s.is_empty());
                verdicts.push(verdict(
                    case_id,
                    honest,
                    row["reason"].as_str().unwrap_or("missing reason"),
                    "EVIDENCE",
                ));
            }
            _ => verdicts.push(verdict(
                case_id,
                false,
                "unknown binding status",
                "STRUCTURAL",
            )),
        }
    }

    let digest_ok = ledger["launches"].as_array().is_some_and(|launches| {
        launches.iter().all(|row| {
            let stdout = row["raw_stdout"].as_str().unwrap_or("");
            sha256_hex(stdout.as_bytes()) == row["raw_stdout_digest"].as_str().unwrap_or("")
        })
    });
    verdicts.push(verdict(
        "P48-STRUCT-DIGEST",
        digest_ok,
        "every inline raw stdout recomputes its recorded SHA-256",
        "STRUCTURAL",
    ));
    let blocked = ledger["release_readiness"].as_str() == Some("RELEASE_BLOCKED");
    verdicts.push(verdict(
        "P48-STRUCT-RELEASE",
        blocked,
        "release disposition stays RELEASE_BLOCKED",
        "STRUCTURAL",
    ));
    let non_claims = ["CMV-054", "CMV-055", "CMV-056"].iter().all(|code| {
        ledger["non_claims"]
            .get(*code)
            .and_then(|v| v.as_str())
            .is_some_and(|t| t.contains("BLOCKED"))
    });
    verdicts.push(verdict(
        "P48-STRUCT-NONCLAIMS",
        non_claims,
        "CMV-054/055/056 non-claims preserved as BLOCKED",
        "STRUCTURAL",
    ));
    let summary_ok = sidecar["summary"]["unresolved"].as_u64() == Some(0)
        && sidecar["summary"]["mocks_used"].as_u64() == Some(0);
    verdicts.push(verdict(
        "P48-STRUCT-SUMMARY",
        summary_ok,
        "unresolved=0 and mocks_used=0",
        "STRUCTURAL",
    ));
    let inventory_ok = matches!(validate_object_inventory(root), Ok(value) if value.is_object());
    verdicts.push(verdict(
        "P48-STRUCT-INVENTORY",
        inventory_ok,
        "current-layout single-UID object inventory validates",
        "STRUCTURAL",
    ));
    let gate_ok = validate_permission_gate_record(root).is_ok();
    verdicts.push(verdict(
        "P48-STRUCT-PERMISSION-GATE",
        gate_ok,
        "section-0.2 permission gate recorded NOT_AUTHORIZED with all eight packet elements",
        "STRUCTURAL",
    ));
    verdicts
}

/// The gate never changes the release disposition.
#[must_use]
pub fn release_readiness() -> &'static str {
    "RELEASE_BLOCKED"
}
