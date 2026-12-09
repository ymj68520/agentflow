//! Gate 39 — production authority / hostile same-UID boundary evaluation
//! (AF-PHASE-P47-PRODUCTION-BOUNDARY-PREFLIGHT@1).
//!
//! The gate independently validates the evidence emitted by the real
//! `p47-authority-attack-child` process runs: the split launch/assertion
//! ledger (raw-byte SHA-256 recomputation, orphan rules and table-driven
//! summary reconciliation) and the attack-case binding sidecar (cross-run
//! ledger hash binding, explicit `NOT_EXECUTABLE_UNDER_CURRENT_HOST`
//! authorization gaps). No verdict is hardcoded: every pass is recomputed
//! from the artifacts, and the release disposition stays RELEASE_BLOCKED
//! with the CMV-054/055/056 non-claims preserved.

pub mod projection;

use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub const LEDGER_RELATIVE: &str =
    "docs/implementation/evidence/p47-logs/authority-boundary-ledger.json";
pub const BINDING_RELATIVE: &str =
    "docs/implementation/evidence/p47-logs/attack-case-bindings.v1.json";
pub const HOST_FACTS_RELATIVE: &str = "docs/implementation/evidence/p47-logs/00-host-facts.txt";

pub const EXPECTED_LAUNCHES: u64 = 20;
pub const EXPECTED_EXECUTED_CASES: u64 = 12;
pub const EXPECTED_GAP_CASES: u64 = 5;
pub const EXPECTED_TOTAL_CASES: u64 = 17;
pub const MIN_COUNTEREXAMPLES: u64 = 6;
pub const EXPECTED_CONTROLS: u64 = 2;

const LAUNCH_FIELDS: [&str; 17] = [
    "launch_id",
    "case_id",
    "attack_case_id",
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

const ASSERTION_FIELDS: [&str; 10] = [
    "assertion_id",
    "case_id",
    "attack_case_id",
    "launch_id",
    "in_process",
    "property_class",
    "expected",
    "parsed_actual",
    "verdict",
    "evidence_level",
];

/// One gate-39 oracle verdict, recomputed from the emitted artifacts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AuthorityBoundaryVerdict {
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

/// Validates the P47 split ledger from raw bytes and table counts.
///
/// # Errors
/// Returns every discovered validation error as a human-readable string.
pub fn validate_p47_ledger(root: &Path) -> Result<serde_json::Value, Vec<String>> {
    let ledger = read_json(root, LEDGER_RELATIVE).map_err(|error| vec![error])?;
    let mut errors = Vec::new();

    expect(
        &mut errors,
        ledger.get("schema").and_then(|v| v.as_str()) == Some("p47-authority-boundary-ledger-v1"),
        "ledger schema must be p47-authority-boundary-ledger-v1",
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
            "P47 processes must run unconfined",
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
        ledger["control_assertions"].as_u64() == Some(EXPECTED_CONTROLS),
        "control count drift",
    );
    expect(
        &mut errors,
        ledger["counterexample_assertions"].as_u64().unwrap_or(0) >= MIN_COUNTEREXAMPLES,
        "not enough measured counterexamples",
    );
    expect(
        &mut errors,
        ledger["not_executable_cases"].as_u64() == Some(EXPECTED_GAP_CASES),
        "not-executable count drift",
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
        "ATK-01 split-brain counterexample missing",
    );
    let cooperative_block = assertions.iter().any(|row| {
        row["attack_case_id"].as_str() == Some("ATK-07")
            && row["parsed_actual"].as_str() == Some("CMV-017")
    });
    expect(
        &mut errors,
        cooperative_block,
        "ATK-07 cooperative contention evidence missing",
    );

    if errors.is_empty() {
        Ok(ledger)
    } else {
        Err(errors)
    }
}

/// Validates the attack-case binding sidecar and its cross-run hash binding.
///
/// # Errors
/// Returns every discovered validation error.
pub fn validate_attack_bindings(
    root: &Path,
    ledger: &serde_json::Value,
) -> Result<serde_json::Value, Vec<String>> {
    let sidecar = read_json(root, BINDING_RELATIVE).map_err(|error| vec![error])?;
    let mut errors = Vec::new();
    expect(
        &mut errors,
        sidecar.get("schema").and_then(|v| v.as_str()) == Some("p47-attack-case-bindings-v1"),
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
    expect(
        &mut errors,
        executed == EXPECTED_EXECUTED_CASES,
        "executed case count drift",
    );
    expect(
        &mut errors,
        gaps == EXPECTED_GAP_CASES,
        "authorization-gap count drift",
    );

    for row in bindings {
        match row["status"].as_str() {
            Some("EXECUTED") => {
                let ids = row["launch_ids"].as_array().map_or(0, Vec::len);
                expect(&mut errors, ids > 0, "executed row without launches");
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

    if errors.is_empty() {
        Ok(sidecar)
    } else {
        Err(errors)
    }
}

/// Combined gate model validation: ledger, bindings and measured host facts.
#[must_use]
pub fn validate_authority_boundary(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    let ledger = match validate_p47_ledger(root) {
        Ok(ledger) => ledger,
        Err(ledger_errors) => {
            errors.extend(ledger_errors);
            return errors;
        }
    };
    if let Err(binding_errors) = validate_attack_bindings(root, &ledger) {
        errors.extend(binding_errors);
    }
    let facts = fs::read_to_string(root.join(HOST_FACTS_RELATIVE)).unwrap_or_default();
    for token in ["unconfined", "landlock", "CapEff:\t0000000000000000"] {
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
) -> AuthorityBoundaryVerdict {
    AuthorityBoundaryVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "authority_boundary_evaluation_v1".to_string(),
        verification_type: verification_type.to_string(),
    }
}

/// Derives the gate oracle verdicts from the validated artifacts. Every
/// result is computed; nothing is hardcoded to pass.
#[must_use]
pub fn run_authority_boundary_oracle(root: &Path) -> Vec<AuthorityBoundaryVerdict> {
    let mut verdicts = Vec::new();
    let Ok(ledger) = read_json(root, LEDGER_RELATIVE) else {
        verdicts.push(verdict(
            "P47-LEDGER-00",
            false,
            "ledger artifact unreadable",
            "STRUCTURAL",
        ));
        return verdicts;
    };
    let Ok(sidecar) = read_json(root, BINDING_RELATIVE) else {
        verdicts.push(verdict(
            "P47-BINDING-00",
            false,
            "sidecar artifact unreadable",
            "STRUCTURAL",
        ));
        return verdicts;
    };
    let Some(bindings) = sidecar["bindings"].as_array() else {
        verdicts.push(verdict(
            "P47-BINDING-01",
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
                    &format!("{launches} real launch(es), all verdicts PASS"),
                    "RUNTIME_PROCESS",
                ));
            }
            Some("NOT_EXECUTABLE_UNDER_CURRENT_HOST") => {
                let honest = row
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.is_empty())
                    && row.get("mock_used").and_then(serde_json::Value::as_bool) == Some(false);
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

    // Structural verdicts over the ledger and release disposition.
    let digest_ok = ledger["launches"].as_array().is_some_and(|launches| {
        launches.iter().all(|row| {
            let stdout = row["raw_stdout"].as_str().unwrap_or("");
            sha256_hex(stdout.as_bytes()) == row["raw_stdout_digest"].as_str().unwrap_or("")
        })
    });
    verdicts.push(verdict(
        "P47-STRUCT-DIGEST",
        digest_ok,
        "every inline raw stdout recomputes its recorded SHA-256",
        "STRUCTURAL",
    ));
    let blocked = ledger["release_readiness"].as_str() == Some("RELEASE_BLOCKED");
    verdicts.push(verdict(
        "P47-STRUCT-RELEASE",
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
        "P47-STRUCT-NONCLAIMS",
        non_claims,
        "CMV-054/055/056 non-claims preserved as BLOCKED",
        "STRUCTURAL",
    ));
    let summary_ok = sidecar["summary"]["unresolved"].as_u64() == Some(0)
        && sidecar["summary"]["mocks_used"].as_u64() == Some(0);
    verdicts.push(verdict(
        "P47-STRUCT-SUMMARY",
        summary_ok,
        "unresolved=0 and mocks_used=0",
        "STRUCTURAL",
    ));
    verdicts
}

/// The gate never changes the release disposition.
#[must_use]
pub fn release_readiness() -> &'static str {
    "RELEASE_BLOCKED"
}
