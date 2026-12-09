//! Gate 41 — evidence epoch publication closure.
//!
//! The charter text numbered this work P47 / Gate 39. Those slots are already
//! the authority-boundary evaluation, so this gate is the next specialized
//! check and does not rewrite P45–P49 artifacts. It loads a published
//! generation, recomputes source and historical digests, and rejects fixture
//! trees. Local publication consistency is not power-loss durability.

mod admission;
pub mod projection;

use af_audit_runtime::evidence_epoch::{
    EvidencePublisher, PublishedGeneration, sha256_hex, source_tree_identity,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub const EVIDENCE_RELATIVE: &str = "docs/implementation/evidence/evidence-epoch-logs";
pub const GENERATION_ID: &str = "eev-gen-final0001";

/// One gate verdict recomputed from emitted artifacts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EvidenceEpochVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub verification_type: String,
}

#[must_use]
pub fn release_readiness() -> &'static str {
    EvidencePublisher::release_readiness()
}

/// Validates the emitted generation and fixture rejections.
#[must_use]
pub fn validate_evidence_epoch(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    let evidence = root.join(EVIDENCE_RELATIVE);
    let loaded = match PublishedGeneration::load(&evidence, GENERATION_ID) {
        Ok(value) => value,
        Err(error) => {
            errors.push(error.to_string());
            return errors;
        }
    };
    if loaded.launch_count() < 32 {
        errors.push(format!(
            "process launch count {} is below 32",
            loaded.launch_count()
        ));
    }
    if loaded.release_readiness() != "RELEASE_BLOCKED" {
        errors.push("release readiness drifted".to_string());
    }
    if EvidencePublisher::power_loss_durability_verified()
        || EvidencePublisher::hostile_same_uid_protection_verified()
    {
        errors.push("non-claim flag drifted".to_string());
    }
    if let Err(error) = recompute_source_tree(root, &evidence, &loaded) {
        errors.push(error);
    }
    if let Err(error) = recompute_historical_pins(&evidence, root) {
        errors.push(error);
    }
    if let Err(error) = admission::validate_extension(root, &evidence) {
        errors.push(error);
    }
    match fs::read_to_string(evidence.join("fixture-index.json")) {
        Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(index) => check_fixtures(&evidence, &index, &mut errors),
            Err(error) => errors.push(format!("fixture index: {error}")),
        },
        Err(error) => errors.push(format!("fixture index missing: {error}")),
    }
    errors
}

/// Oracle verdicts derived from the same artifact checks.
#[must_use]
pub fn run_evidence_epoch_oracle(root: &Path) -> Vec<EvidenceEpochVerdict> {
    let errors = validate_evidence_epoch(root);
    let mut verdicts = vec![EvidenceEpochVerdict {
        case_id: "EEV-GATE-LOAD".to_string(),
        passed: errors.is_empty(),
        detail: if errors.is_empty() {
            "published generation verified".to_string()
        } else {
            errors.join("; ")
        },
        verification_type: "EVIDENCE".to_string(),
    }];
    let evidence = root.join(EVIDENCE_RELATIVE);
    if let Ok(loaded) = PublishedGeneration::load(&evidence, GENERATION_ID) {
        verdicts.push(EvidenceEpochVerdict {
            case_id: "EEV-GATE-LAUNCHES".to_string(),
            passed: loaded.launch_count() >= 32,
            detail: format!("launch_count={}", loaded.launch_count()),
            verification_type: "RUNTIME_PROCESS".to_string(),
        });
        verdicts.push(EvidenceEpochVerdict {
            case_id: "EEV-GATE-RELEASE".to_string(),
            passed: loaded.release_readiness() == "RELEASE_BLOCKED"
                && !EvidencePublisher::power_loss_durability_verified(),
            detail: loaded.release_readiness().to_string(),
            verification_type: "STRUCTURAL".to_string(),
        });
    }
    verdicts
}

fn recompute_source_tree(
    repo: &Path,
    evidence: &Path,
    loaded: &PublishedGeneration,
) -> Result<(), String> {
    let published = evidence
        .join("runs")
        .join(format!("{GENERATION_ID}.published"));
    let body = fs::read_to_string(published.join("input-manifest.json"))
        .map_err(|error| error.to_string())?;
    if sha256_hex(body.as_bytes()) != loaded.input_manifest_digest() {
        return Err("input manifest digest drifted".to_string());
    }
    let mut entries = Vec::new();
    let mut owned = Vec::new();
    for line in body.lines() {
        let path = line.split('\t').next().unwrap_or("");
        if path.is_empty() {
            return Err("blank input manifest line".to_string());
        }
        let bytes = admission::historical_bytes(evidence, repo, path)?;
        owned.push((path.to_string(), bytes));
    }
    for (path, bytes) in &owned {
        entries.push((path.as_str(), bytes.as_slice()));
    }
    let recomputed = source_tree_identity(&entries).map_err(|error| error.to_string())?;
    if recomputed != loaded.source_tree_identity() {
        return Err("source tree identity does not match current inputs".to_string());
    }
    Ok(())
}

fn recompute_historical_pins(evidence: &Path, repo: &Path) -> Result<(), String> {
    let text = fs::read_to_string(evidence.join("historical-pins.json"))
        .map_err(|error| error.to_string())?;
    let pins: serde_json::Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let files = pins
        .get("files")
        .and_then(|value| value.as_object())
        .ok_or_else(|| "historical pins missing files".to_string())?;
    for (relative, expected) in files {
        let expected = expected.as_str().unwrap_or("");
        let bytes = admission::historical_bytes(evidence, repo, relative)?;
        let actual = format!("{:x}", Sha256::digest(&bytes));
        if actual != expected {
            return Err(format!("historical pin drifted: {relative}"));
        }
    }
    Ok(())
}

fn check_fixtures(evidence: &Path, index: &serde_json::Value, errors: &mut Vec<String>) {
    let Some(fixtures) = index.get("fixtures").and_then(|value| value.as_array()) else {
        errors.push("fixture index has no fixtures".to_string());
        return;
    };
    if fixtures.is_empty() {
        errors.push("fixture index is empty".to_string());
    }
    for fixture in fixtures {
        let generation = fixture
            .get("generation_id")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let expected = fixture
            .get("expected_code")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let relative = fixture
            .get("root")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        match PublishedGeneration::load(&evidence.join(relative), generation) {
            Ok(_) => errors.push(format!("{generation} fixture was accepted")),
            Err(error) if error.code().code() == expected => {}
            Err(error) => errors.push(format!(
                "{generation} expected {expected} got {}",
                error.code()
            )),
        }
    }
}
