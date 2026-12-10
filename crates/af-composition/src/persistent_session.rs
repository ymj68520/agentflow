//! Round33/34 versioned AgentSession, shared-Environment, and shared-Profile
//! experimental projections.
//!
//! These records are authenticated by the existing fixed-root HostAuthority and
//! contain no execution capability. They never replace the Run journal or grant
//! permission to advance a Run by themselves.
//!
//! Round34 hardens all projection directories with:
//! - Strict gapless revision continuity (`1..=head_revision`).
//! - Cryptographic `prev_revision_digest` chaining across every revision.
//! - A host-signed authoritative `head.json` pointer verified on every read and
//!   write so missing intermediate records, deleted latest revisions, stale
//!   writers, and conflicting materials all fail closed.
//! - Explicit separation between Session-private state and outer-scoped shared
//!   environment (`memory_assets`, `memory_proposal_book`, `memory_proposals`,
//!   `interactions`) with conflict-rejecting monotone merges.

use crate::agent::{AgentSessionRecord, SessionState, TaskRecord};
use crate::durable_run::{HistoricalAccessBinding, fact_digest};
use crate::durable_takeover::R32HostAuthority;
use crate::error::CompositionError;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

pub const SESSION_RECORD_SCHEMA: &str = "agentflow.agent-session-projection.experimental";
pub const PROFILE_BUDGET_SCHEMA: &str = "agentflow.profile-budget-ledger.experimental";
pub const SHARED_ENVIRONMENT_SCHEMA: &str = "agentflow.shared-session-environment.experimental";
pub const PROJECTION_HEAD_SCHEMA: &str = "agentflow.projection-head.experimental";
const SESSION_RECORD_VERSION: u64 = 2;
const BUDGET_RECORD_VERSION: u64 = 2;
const SHARED_ENV_RECORD_VERSION: u64 = 1;
const HEAD_RECORD_VERSION: u64 = 1;
const MAX_RECORD_BYTES: u64 = 4 * 1024 * 1024;
const MAX_REVISIONS_PER_SESSION: usize = 4096;
const HEAD_FILENAME: &str = "head.json";

fn projection_error(code: &'static str, detail: impl Into<String>) -> CompositionError {
    CompositionError::new(code, detail)
}

fn required_string(value: &Value, name: &str) -> Result<String, CompositionError> {
    value[name].as_str().map(str::to_owned).ok_or_else(|| {
        projection_error(
            "persistent_record_rejected",
            format!("{name} must be a string"),
        )
    })
}

fn required_u64(value: &Value, name: &str) -> Result<u64, CompositionError> {
    value[name].as_u64().ok_or_else(|| {
        projection_error("persistent_record_rejected", format!("{name} must be u64"))
    })
}

fn required_bool(value: &Value, name: &str) -> Result<bool, CompositionError> {
    value[name].as_bool().ok_or_else(|| {
        projection_error("persistent_record_rejected", format!("{name} must be bool"))
    })
}

fn optional_string(
    value: &Value,
    name: &str,
) -> Result<Option<std::string::String>, CompositionError> {
    if value[name].is_null() {
        Ok(None)
    } else {
        required_string(value, name).map(Some)
    }
}

fn exact_fields(value: &Value, expected: &[&str]) -> Result<(), CompositionError> {
    let object = value.as_object().ok_or_else(|| {
        projection_error("persistent_record_rejected", "record must be an object")
    })?;
    let actual = object.keys().map(String::as_str).collect::<BTreeSet<_>>();
    let expected = expected.iter().copied().collect::<BTreeSet<_>>();
    if actual != expected {
        return Err(projection_error(
            "persistent_record_rejected",
            "record has missing or unknown fields",
        ));
    }
    Ok(())
}

static NEXT_STAGING_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
#[cfg(test)]
pub(crate) static FAIL_STAGING_AFTER_WRITE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn write_immutable(path: &Path, text: &str) -> Result<(), CompositionError> {
    let parent = path.parent().ok_or_else(|| {
        projection_error("persistent_record_unavailable", "record path has no parent")
    })?;
    if path.exists() {
        let existing = std::fs::read_to_string(path).map_err(|error| {
            projection_error(
                "persistent_record_unavailable",
                format!("{}: {error}", path.display()),
            )
        })?;
        if existing != text {
            return Err(projection_error(
                "persistent_record_revision_conflict",
                format!("revision {} already has different material", path.display()),
            ));
        }
        // AF-WIN-NEXT2 / AF-WIN-B13: durability is asserted only where the platform
    // can express it; a platform without directory sync reports the fact instead of
    // failing an already-successful write.
    crate::platform::sync_parent_directory(path)
        .map_err(|error| projection_error("persistent_record_write_failed", error.to_string()))?;
        return Ok(());
    }
    std::fs::create_dir_all(parent).map_err(|error| {
        projection_error(
            "persistent_record_unavailable",
            format!("{}: {error}", parent.display()),
        )
    })?;
    let staging = parent.join(format!(
        ".r33-tmp-{}-{}",
        std::process::id(),
        NEXT_STAGING_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&staging).map_err(|error| {
            projection_error(
                "persistent_record_write_failed",
                format!("{}: {error}", staging.display()),
            )
        })?;
        file.write_all(text.as_bytes()).map_err(|error| {
            projection_error("persistent_record_write_failed", error.to_string())
        })?;
        #[cfg(test)]
        if FAIL_STAGING_AFTER_WRITE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return Err(projection_error(
                "persistent_record_write_failed",
                "injected post-write failure",
            ));
        }
        file.sync_all().map_err(|error| {
            projection_error("persistent_record_write_failed", error.to_string())
        })?;
        drop(file);
        // A same-directory hard link publishes the fully synced inode without
        // replacing an existing immutable revision (unlike rename on Unix).
        std::fs::hard_link(&staging, path).map_err(|error| {
            projection_error("persistent_record_write_failed", error.to_string())
        })?;
        std::fs::remove_file(&staging).map_err(|error| {
            projection_error("persistent_record_write_failed", error.to_string())
        })?;
        // AF-WIN-NEXT2 / AF-WIN-B13: durability is asserted only where the platform
    // can express it; a platform without directory sync reports the fact instead of
    // failing an already-successful write.
    crate::platform::sync_parent_directory(path)
        .map_err(|error| projection_error("persistent_record_write_failed", error.to_string()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&staging);
    }
    result
}

/// Atomically updates the signed `head.json` pointer via staging + fsync +
/// rename + parent dir fsync. Only invoked after the immutable revision file
/// has already been durably published.
fn write_head_atomic(path: &Path, text: &str) -> Result<(), CompositionError> {
    let parent = path.parent().ok_or_else(|| {
        projection_error("persistent_record_unavailable", "head path has no parent")
    })?;
    std::fs::create_dir_all(parent).map_err(|error| {
        projection_error(
            "persistent_record_unavailable",
            format!("{}: {error}", parent.display()),
        )
    })?;
    let staging = parent.join(format!(
        ".r33-tmp-head-{}-{}",
        std::process::id(),
        NEXT_STAGING_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&staging).map_err(|error| {
            projection_error(
                "persistent_record_write_failed",
                format!("{}: {error}", staging.display()),
            )
        })?;
        file.write_all(text.as_bytes()).map_err(|error| {
            projection_error("persistent_record_write_failed", error.to_string())
        })?;
        file.sync_all().map_err(|error| {
            projection_error("persistent_record_write_failed", error.to_string())
        })?;
        drop(file);
        std::fs::rename(&staging, path).map_err(|error| {
            projection_error("persistent_record_write_failed", error.to_string())
        })?;
        // AF-WIN-NEXT2 / AF-WIN-B13: durability is asserted only where the platform
    // can express it; a platform without directory sync reports the fact instead of
    // failing an already-successful write.
    crate::platform::sync_parent_directory(path)
        .map_err(|error| projection_error("persistent_record_write_failed", error.to_string()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&staging);
    }
    result
}

fn chain_step(running_chain: &str, revision: u64, record_digest: &str) -> String {
    fact_digest(&format!(
        "agentflow.r34.projection-chain\x1f{running_chain}\x1f{revision}\x1f{record_digest}"
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VerifiedHead {
    head_revision: u64,
    head_digest: String,
    chain_digest: String,
}

fn read_verified_head(
    authority: &R32HostAuthority,
    dir: &Path,
    expected_kind: &str,
    expected_identity: &str,
) -> Result<Option<VerifiedHead>, CompositionError> {
    let head_path = dir.join(HEAD_FILENAME);
    if head_path.symlink_metadata().is_err() {
        return Ok(None);
    }
    let value = read_json(&head_path)?;
    exact_fields(
        &value,
        &[
            "schema",
            "version",
            "kind",
            "identity",
            "head_revision",
            "head_digest",
            "chain_digest",
            "host_proof",
        ],
    )?;
    if value["schema"] != PROJECTION_HEAD_SCHEMA || value["version"] != HEAD_RECORD_VERSION {
        return Err(projection_error(
            "persistent_record_head_invalid",
            "unsupported projection head schema or version",
        ));
    }
    let kind = required_string(&value, "kind")?;
    let identity = required_string(&value, "identity")?;
    if kind != expected_kind || identity != expected_identity {
        return Err(projection_error(
            "persistent_record_head_invalid",
            "projection head kind or identity mismatch",
        ));
    }
    let head_revision = required_u64(&value, "head_revision")?;
    if head_revision == 0 {
        return Err(projection_error(
            "persistent_record_head_invalid",
            "projection head_revision must be >= 1",
        ));
    }
    let head_digest = required_string(&value, "head_digest")?;
    let chain_digest = required_string(&value, "chain_digest")?;
    let host_proof = required_string(&value, "host_proof")?;
    authority.verify_persistent_head(
        &kind,
        &identity,
        head_revision,
        &head_digest,
        &chain_digest,
        &host_proof,
    )?;
    Ok(Some(VerifiedHead {
        head_revision,
        head_digest,
        chain_digest,
    }))
}

fn save_verified_head(
    authority: &R32HostAuthority,
    dir: &Path,
    kind: &str,
    identity: &str,
    head_revision: u64,
    head_digest: &str,
    chain_digest: &str,
) -> Result<(), CompositionError> {
    let host_proof =
        authority.seal_persistent_head(kind, identity, head_revision, head_digest, chain_digest);
    let value = json!({
        "schema": PROJECTION_HEAD_SCHEMA,
        "version": HEAD_RECORD_VERSION,
        "kind": kind,
        "identity": identity,
        "head_revision": head_revision,
        "head_digest": head_digest,
        "chain_digest": chain_digest,
        "host_proof": host_proof,
    });
    write_head_atomic(&dir.join(HEAD_FILENAME), &value.to_string())
}

fn merge_counts(previous: &BTreeMap<String, u32>, current: &mut BTreeMap<String, u32>) {
    for (key, value) in previous {
        let row = current.entry(key.clone()).or_insert(0);
        *row = (*row).max(*value);
    }
}

fn merge_cursor(previous: &Value, current: &mut Value) -> Result<(), CompositionError> {
    if !previous.is_object() || !current.is_object() {
        return Err(projection_error(
            "persistent_budget_rejected",
            "ledger cursor must be an object",
        ));
    }
    for key in ["call_rows", "decision_rows", "observation_rows"] {
        let before = previous.get(key).and_then(Value::as_u64).ok_or_else(|| {
            projection_error(
                "persistent_budget_rejected",
                "previous cursor count is missing",
            )
        })?;
        let now = current.get(key).and_then(Value::as_u64).ok_or_else(|| {
            projection_error(
                "persistent_budget_rejected",
                "current cursor count is missing",
            )
        })?;
        current[key] = json!(before.max(now));
    }
    let previous_owners = previous
        .get("owner_generations")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            projection_error(
                "persistent_budget_rejected",
                "previous owner cursor is missing",
            )
        })?;
    let current_owners = current
        .get("owner_generations")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| {
            projection_error(
                "persistent_budget_rejected",
                "current owner cursor is missing",
            )
        })?;
    let mut merged = current_owners;
    for (run_id, generation) in previous_owners {
        let generation = generation.as_u64().ok_or_else(|| {
            projection_error("persistent_budget_rejected", "owner generation must be u64")
        })?;
        let current_generation = merged.get(run_id).and_then(Value::as_u64).unwrap_or(0);
        merged.insert(run_id.clone(), json!(current_generation.max(generation)));
    }
    current["owner_generations"] = Value::Object(merged);
    Ok(())
}

fn read_json(path: &Path) -> Result<Value, CompositionError> {
    let metadata = std::fs::symlink_metadata(path).map_err(|error| {
        projection_error(
            "persistent_record_unavailable",
            format!("{}: {error}", path.display()),
        )
    })?;
    if !metadata.file_type().is_file() || metadata.len() > MAX_RECORD_BYTES {
        return Err(projection_error(
            "persistent_record_rejected",
            format!("record {} is not a bounded regular file", path.display()),
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|error| {
        projection_error(
            "persistent_record_unavailable",
            format!("{}: {error}", path.display()),
        )
    })?;
    serde_json::from_str(&text)
        .map_err(|error| projection_error("persistent_record_rejected", error.to_string()))
}

fn revision_files(path: &Path) -> Result<Vec<(u64, PathBuf)>, CompositionError> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let mut rows = Vec::new();
    for entry in std::fs::read_dir(path).map_err(|error| {
        projection_error(
            "persistent_record_unavailable",
            format!("{}: {error}", path.display()),
        )
    })? {
        let entry = entry.map_err(|error| {
            projection_error("persistent_record_unavailable", error.to_string())
        })?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(".r33-tmp-") || name == HEAD_FILENAME {
            continue;
        }
        if !entry
            .file_type()
            .map_err(|error| projection_error("persistent_record_unavailable", error.to_string()))?
            .is_file()
        {
            return Err(projection_error(
                "persistent_record_rejected",
                "revision must be a file",
            ));
        }
        let revision = name
            .strip_suffix(".json")
            .and_then(|number| number.parse::<u64>().ok())
            .filter(|revision| *revision > 0)
            .ok_or_else(|| {
                projection_error("persistent_record_rejected", "invalid revision filename")
            })?;
        rows.push((revision, entry.path()));
    }
    rows.sort_by_key(|(revision, _)| *revision);
    if rows.len() > MAX_REVISIONS_PER_SESSION {
        return Err(projection_error(
            "persistent_record_capacity_reached",
            "too many revisions",
        ));
    }
    Ok(rows)
}

/// Validates gapless `1..=head_revision` continuity, verifies every record's
/// self-digest + host proof + `prev_revision_digest` link, and confirms exact
/// match with the signed `head.json`.
///
/// Fails closed on:
/// - missing intermediate record (`persistent_record_chain_gap`),
/// - deleted latest record or missing `head.json` (`persistent_record_head_missing`),
/// - altered historical record or broken `prev_revision_digest` (`persistent_record_history_mismatch`),
/// - forged/stale `head.json` (`persistent_record_head_invalid`).
fn verify_revision_chain(
    authority: &R32HostAuthority,
    dir: &Path,
    kind: &str,
    identity: &str,
) -> Result<Option<(u64, String, String, Value)>, CompositionError> {
    let rows = revision_files(dir)?;
    let head = read_verified_head(authority, dir, kind, identity)?;
    if rows.is_empty() {
        if head.is_some() {
            return Err(projection_error(
                "persistent_record_head_missing",
                "head.json points to revisions that are missing from disk",
            ));
        }
        return Ok(None);
    }
    let Some(head) = head else {
        // Backward compatibility ONLY for legacy Round33 v1 directories that
        // predate Round34 head.json: require strictly gapless v1 records and
        // refuse any v2 record lacking head.json (which proves head deletion).
        let mut running_chain = String::from("genesis");
        let mut last_digest = String::new();
        let mut last_value = Value::Null;
        for (index, (rev, path)) in rows.iter().enumerate() {
            let expected_rev = (index as u64) + 1;
            if *rev != expected_rev {
                return Err(projection_error(
                    "persistent_record_chain_gap",
                    format!("missing intermediate revision {expected_rev} before {rev}"),
                ));
            }
            let value = read_json(path)?;
            if value["version"].as_u64().unwrap_or(0) >= 2 || kind == SHARED_ENVIRONMENT_SCHEMA {
                return Err(projection_error(
                    "persistent_record_head_missing",
                    "authoritative head.json is missing for versioned projection chain",
                ));
            }
            let digest = verify_single_record_proof(authority, &value, kind, identity, *rev, None)?;
            running_chain = chain_step(&running_chain, *rev, &digest);
            last_digest = digest;
            last_value = value;
        }
        return Ok(Some((
            rows.len() as u64,
            last_digest,
            running_chain,
            last_value,
        )));
    };
    if rows.len() as u64 != head.head_revision {
        let max_on_disk = rows.last().map_or(0, |(rev, _)| *rev);
        if max_on_disk < head.head_revision {
            return Err(projection_error(
                "persistent_record_head_missing",
                format!(
                    "latest revision {} named by head.json is missing (disk max {})",
                    head.head_revision, max_on_disk
                ),
            ));
        }
        if max_on_disk > head.head_revision {
            return Err(projection_error(
                "persistent_record_head_invalid",
                format!(
                    "uncommitted revision {max_on_disk} exceeds signed head revision {}",
                    head.head_revision
                ),
            ));
        }
        return Err(projection_error(
            "persistent_record_chain_gap",
            "revision count does not match head_revision (missing intermediate revision)",
        ));
    }
    let mut running_chain = String::from("genesis");
    let mut prev_digest: Option<String> = None;
    let mut last_value = Value::Null;
    for (index, (rev, path)) in rows.iter().enumerate() {
        let expected_rev = (index as u64) + 1;
        if *rev != expected_rev {
            return Err(projection_error(
                "persistent_record_chain_gap",
                format!("missing intermediate revision {expected_rev} before {rev}"),
            ));
        }
        let value = read_json(path)?;
        let digest = verify_single_record_proof(
            authority,
            &value,
            kind,
            identity,
            *rev,
            prev_digest.as_deref(),
        )?;
        running_chain = chain_step(&running_chain, *rev, &digest);
        prev_digest = Some(digest);
        last_value = value;
    }
    let final_digest = prev_digest.unwrap_or_default();
    if final_digest != head.head_digest || running_chain != head.chain_digest {
        return Err(projection_error(
            "persistent_record_history_mismatch",
            "verified revision chain does not match signed head.json digest",
        ));
    }
    Ok(Some((
        head.head_revision,
        final_digest,
        running_chain,
        last_value,
    )))
}

/// Recovers from a legitimate failure window where immutable revision
/// `head_revision + 1` was durably written to disk before `head.json` could be
/// atomically updated. Verifies the entire gapless chain `1..=(head_revision + 1)`
/// including host proofs and `prev_revision_digest` links, then advances
/// `head.json` forward without ever rolling back committed consumption.
fn recover_pending_head_publication(
    authority: &R32HostAuthority,
    dir: &Path,
    kind: &str,
    identity: &str,
) -> Result<u64, CompositionError> {
    let rows = revision_files(dir)?;
    if rows.is_empty() {
        return Err(projection_error(
            "persistent_record_head_missing",
            "no revision files present to recover",
        ));
    }
    let existing_head = read_verified_head(authority, dir, kind, identity)?;
    let expected_prev_head = existing_head.as_ref().map_or(0, |h| h.head_revision);
    let max_rev = rows.len() as u64;
    if max_rev == expected_prev_head {
        // Already consistent; verify full chain before confirming.
        let _ = verify_revision_chain(authority, dir, kind, identity)?;
        return Ok(max_rev);
    }
    if max_rev != expected_prev_head.saturating_add(1) {
        return Err(projection_error(
            "persistent_record_head_invalid",
            format!(
                "cannot recover head publication: disk has {max_rev} revisions while signed head is {expected_prev_head}"
            ),
        ));
    }
    let mut running_chain = String::from("genesis");
    let mut prev_digest: Option<String> = None;
    for (index, (rev, path)) in rows.iter().enumerate() {
        let expected_rev = (index as u64) + 1;
        if *rev != expected_rev {
            return Err(projection_error(
                "persistent_record_chain_gap",
                format!("missing intermediate revision {expected_rev} before {rev}"),
            ));
        }
        let value = read_json(path)?;
        let digest = verify_single_record_proof(
            authority,
            &value,
            kind,
            identity,
            *rev,
            prev_digest.as_deref(),
        )?;
        running_chain = chain_step(&running_chain, *rev, &digest);
        if let Some(head) = &existing_head
            && *rev == head.head_revision
            && (digest != head.head_digest || running_chain != head.chain_digest)
        {
            return Err(projection_error(
                "persistent_record_history_mismatch",
                "prefix chain before unpublished revision does not match signed head.json",
            ));
        }
        prev_digest = Some(digest);
    }
    let final_digest = prev_digest.unwrap_or_default();
    save_verified_head(
        authority,
        dir,
        kind,
        identity,
        max_rev,
        &final_digest,
        &running_chain,
    )?;
    Ok(max_rev)
}

fn verify_single_record_proof(
    authority: &R32HostAuthority,
    value: &Value,
    kind: &str,
    identity: &str,
    expected_revision: u64,
    expected_prev_digest: Option<&str>,
) -> Result<String, CompositionError> {
    if value["schema"] != kind {
        return Err(projection_error(
            "persistent_record_rejected",
            "record schema mismatch in chain",
        ));
    }
    let rev = required_u64(value, "revision")?;
    if rev != expected_revision {
        return Err(projection_error(
            "persistent_record_rejected",
            "record revision differs from filename",
        ));
    }
    let record_digest = required_string(value, "record_digest")?;
    let host_proof = required_string(value, "host_proof")?;
    authority.verify_persistent_record(kind, identity, rev, &record_digest, &host_proof)?;
    let mut base = value.clone();
    let object = base.as_object_mut().ok_or_else(|| {
        projection_error("persistent_record_rejected", "record must be an object")
    })?;
    object.remove("record_digest");
    object.remove("host_proof");
    if fact_digest(&base.to_string()) != record_digest {
        return Err(projection_error(
            "persistent_record_rejected",
            "record digest mismatch",
        ));
    }
    if let Some(prev_field) = value.get("prev_revision_digest") {
        let actual_prev = if prev_field.is_null() {
            None
        } else {
            Some(prev_field.as_str().ok_or_else(|| {
                projection_error(
                    "persistent_record_rejected",
                    "prev_revision_digest must be string or null",
                )
            })?)
        };
        if actual_prev != expected_prev_digest {
            return Err(projection_error(
                "persistent_record_history_mismatch",
                format!(
                    "revision {rev} prev_revision_digest does not bind previous historical record"
                ),
            ));
        }
    }
    Ok(record_digest)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileBudgetSnapshot {
    outer_session: String,
    project: String,
    store_identity: String,
    revision: u64,
    ledger: crate::adapter::ProfileBudgetLedger,
    unknown_calls: BTreeMap<String, u32>,
    settled_calls: BTreeMap<String, u32>,
    cursor: Value,
    record_digest: String,
    host_proof: String,
}

impl ProfileBudgetSnapshot {
    #[must_use]
    pub fn ledger(&self) -> &crate::adapter::ProfileBudgetLedger {
        &self.ledger
    }

    #[must_use]
    pub fn record_digest(&self) -> &str {
        &self.record_digest
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn verify_access(
        &self,
        authority: &R32HostAuthority,
        access: &HistoricalAccessBinding,
    ) -> Result<(), CompositionError> {
        if self.outer_session != access.session_id || self.project != access.project_id {
            return Err(projection_error(
                "persistent_budget_access_denied",
                "Profile ledger belongs to another Session/Project",
            ));
        }
        authority.verify_persistent_record(
            PROFILE_BUDGET_SCHEMA,
            &self.store_identity,
            self.revision,
            &self.record_digest,
            &self.host_proof,
        )
    }

    /// Allows migration only toward a verified, nondecreasing consumption
    /// position. Pending counts may settle downward; calls, Unknown and settled
    /// evidence may never disappear.
    pub fn verify_extension_of(&self, older: &Self) -> Result<(), CompositionError> {
        if self.outer_session != older.outer_session
            || self.project != older.project
            || self.store_identity != older.store_identity
            || self.revision < older.revision
        {
            return Err(projection_error(
                "persistent_budget_revision_mismatch",
                "Profile ledger migration crosses scope or moves backwards",
            ));
        }
        for (field, before, after) in [
            (
                "model_calls",
                &older.ledger.model_calls,
                &self.ledger.model_calls,
            ),
            (
                "tool_executions",
                &older.ledger.tool_executions,
                &self.ledger.tool_executions,
            ),
            ("unknown_calls", &older.unknown_calls, &self.unknown_calls),
            ("settled_calls", &older.settled_calls, &self.settled_calls),
        ] {
            if before
                .iter()
                .any(|(key, used)| after.get(key).is_none_or(|current| current < used))
            {
                return Err(projection_error(
                    "persistent_budget_revision_mismatch",
                    format!("newer Profile ledger loses {field} consumption"),
                ));
            }
        }
        Ok(())
    }
}

/// Outer-scoped shared Memory, Proposal, and Interaction environment. These
/// records are distinct from Session-private conversation/task state and are
/// merged strictly monotonically on reopen so an older Session can never
/// overwrite or roll back confirmed Memory, resolved Proposals, or consumed
/// Interactions.
#[derive(Debug, Clone, Default)]
pub struct SessionEnvironment {
    pub memory_assets: BTreeMap<String, crate::MemorySnapshot>,
    pub memory_proposal_book: crate::MemoryProposalBook,
    pub memory_proposals: BTreeMap<String, crate::MemoryProposal>,
    pub interactions: crate::InteractionManager,
}

fn compare_snapshot_versions(left: &str, right: &str) -> Option<std::cmp::Ordering> {
    if left == right {
        return Some(std::cmp::Ordering::Equal);
    }
    if let (Ok(a), Ok(b)) = (left.parse::<u64>(), right.parse::<u64>()) {
        return Some(a.cmp(&b));
    }
    let parse_prefixed = |text: &str| -> Option<Vec<u64>> {
        let trimmed = text.strip_prefix('v').unwrap_or(text);
        trimmed
            .split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect()
    };
    if let (Some(a), Some(b)) = (parse_prefixed(left), parse_prefixed(right)) {
        return Some(a.cmp(&b));
    }
    None
}

impl SessionEnvironment {
    #[must_use]
    pub fn memory_versions(&self) -> BTreeMap<String, String> {
        self.memory_assets
            .iter()
            .map(|(handle, snapshot)| (handle.clone(), snapshot.identity().identity_digest))
            .collect()
    }

    /// Monotonically merges `incoming` (e.g. from an older reopened Session or
    /// disk snapshot) into `self` (the authoritative current outer environment).
    ///
    /// Guarantees:
    /// - Confirmed `MemorySnapshot` versions never roll back to older ancestors.
    /// - Resolved `MemoryProposal` decisions never revert or change.
    /// - Resolved or `Consumed` `InteractionRequest`s never revert.
    /// - Conflicting content for the same `(snapshot_id, version)`,
    ///   `binding_id`, or `interaction_id` is rejected fail-closed.
    pub fn merge_monotonic(&self, incoming: &Self) -> Result<Self, CompositionError> {
        let mut merged_book = self
            .memory_proposal_book
            .merge_monotonic(&incoming.memory_proposal_book)?;
        for snapshot in self
            .memory_assets
            .values()
            .chain(incoming.memory_assets.values())
        {
            merged_book.register_snapshot(snapshot)?;
        }
        let merged_interactions = self.interactions.merge_monotonic(&incoming.interactions)?;
        let mut merged_proposals = self.memory_proposals.clone();
        for (binding_id, proposal) in &incoming.memory_proposals {
            if let Some(existing) = merged_proposals.get(binding_id) {
                if existing.to_json() != proposal.to_json() {
                    return Err(projection_error(
                        "shared_environment_proposal_conflict",
                        format!("MemoryProposal {binding_id} differs across projections"),
                    ));
                }
            } else {
                merged_proposals.insert(binding_id.clone(), proposal.clone());
            }
        }
        let mut merged_assets = self.memory_assets.clone();
        for (handle, inc_snapshot) in &incoming.memory_assets {
            let Some(cur_snapshot) = merged_assets.get(handle) else {
                merged_assets.insert(handle.clone(), inc_snapshot.clone());
                continue;
            };
            let cur_id = cur_snapshot.identity();
            let inc_id = inc_snapshot.identity();
            if cur_id == inc_id {
                continue;
            }
            if cur_id.snapshot_id == inc_id.snapshot_id && cur_id.version == inc_id.version {
                return Err(projection_error(
                    "shared_environment_memory_conflict",
                    format!(
                        "Memory handle {handle} has conflicting digests for {}@{}",
                        cur_id.snapshot_id, cur_id.version
                    ),
                ));
            }
            if merged_book.is_ancestor(&inc_id, &cur_id) {
                // `cur_snapshot` is strictly newer along accepted proposal lineage; keep `cur`.
                continue;
            }
            if merged_book.is_ancestor(&cur_id, &inc_id) {
                // `inc_snapshot` is strictly newer along accepted proposal lineage; advance.
                merged_assets.insert(handle.clone(), inc_snapshot.clone());
                continue;
            }
            if cur_id.snapshot_id == inc_id.snapshot_id
                && let Some(ord) = compare_snapshot_versions(&cur_id.version, &inc_id.version)
                && ord == std::cmp::Ordering::Less
            {
                merged_assets.insert(handle.clone(), inc_snapshot.clone());
            }
            // Keep existing confirmed outer Memory snapshot rather than letting
            // an older Session overwrite outer state; both snapshots stay
            // registered in `merged_book` for exact historical version reads.
        }
        Ok(Self {
            memory_assets: merged_assets,
            memory_proposal_book: merged_book,
            memory_proposals: merged_proposals,
            interactions: merged_interactions,
        })
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "memory_snapshots": self.memory_assets.iter().map(|(handle, snapshot)| json!({
                "handle": handle,
                "snapshot": crate::context_compose::snapshot_to_value(snapshot),
                "identity_digest": snapshot.identity().identity_digest,
            })).collect::<Vec<_>>(),
            "memory_proposals": self.memory_proposals.values().map(crate::context_compose::MemoryProposal::to_json).collect::<Vec<_>>(),
            "memory_proposal_book": self.memory_proposal_book.to_json(),
            "interactions": self.interactions.to_json(),
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        exact_fields(
            value,
            &[
                "memory_snapshots",
                "memory_proposals",
                "memory_proposal_book",
                "interactions",
            ],
        )?;
        let mut memory_assets = BTreeMap::new();
        for row in value["memory_snapshots"].as_array().ok_or_else(|| {
            projection_error(
                "persistent_session_rejected",
                "memory_snapshots must be an array",
            )
        })? {
            exact_fields(row, &["handle", "snapshot", "identity_digest"])?;
            let handle = required_string(row, "handle")?;
            let snapshot = crate::context_compose::snapshot_from_value(&row["snapshot"])?;
            let identity = required_string(row, "identity_digest")?;
            if identity != snapshot.identity().identity_digest {
                return Err(projection_error(
                    "persistent_session_rejected",
                    "AFMEM1 identity digest mismatch",
                ));
            }
            if memory_assets.insert(handle, snapshot).is_some() {
                return Err(projection_error(
                    "persistent_session_rejected",
                    "duplicate AFMEM1 handle",
                ));
            }
        }
        let mut memory_proposals = BTreeMap::new();
        for row in value["memory_proposals"].as_array().ok_or_else(|| {
            projection_error(
                "persistent_session_rejected",
                "memory_proposals must be an array",
            )
        })? {
            let proposal = crate::context_compose::proposal_from_value(row)?;
            if memory_proposals
                .insert(proposal.binding_id(), proposal)
                .is_some()
            {
                return Err(projection_error(
                    "persistent_session_rejected",
                    "duplicate Proposal binding",
                ));
            }
        }
        Ok(Self {
            memory_assets,
            memory_proposal_book: crate::MemoryProposalBook::from_json(
                &value["memory_proposal_book"],
            )?,
            memory_proposals,
            interactions: crate::InteractionManager::from_json(&value["interactions"])?,
        })
    }
}

/// Fixed-root store for authorized experimental projections.
#[derive(Clone)]
pub struct SessionProjectionStore {
    approved_root: PathBuf,
    authority: R32HostAuthority,
    latest_budget: Option<ProfileBudgetSnapshot>,
    latest_shared_env_revision: u64,
}

impl SessionProjectionStore {
    pub fn open(approved_root: &Path) -> Result<Self, CompositionError> {
        let authority = R32HostAuthority::open(approved_root)?;
        let approved_root = authority.approved_root().to_path_buf();
        Ok(Self {
            approved_root,
            authority,
            latest_budget: None,
            latest_shared_env_revision: 0,
        })
    }

    pub fn open_formal_host_root(approved_root: &Path) -> Result<Self, CompositionError> {
        let authority = R32HostAuthority::open_formal_host_root(approved_root)?;
        let approved_root = authority.approved_root().to_path_buf();
        Ok(Self {
            approved_root,
            authority,
            latest_budget: None,
            latest_shared_env_revision: 0,
        })
    }

    /// Round38: opens the projection store on THE active host root with its
    /// matching class enforced (user data root in installed-package mode,
    /// development formal root otherwise).
    pub fn open_with_class(
        approved_root: &Path,
        class: crate::durable_takeover::HostRootClass,
    ) -> Result<Self, CompositionError> {
        let authority = R32HostAuthority::open_with_policy(approved_root, Some(class), false)?;
        let approved_root = authority.approved_root().to_path_buf();
        Ok(Self {
            approved_root,
            authority,
            latest_budget: None,
            latest_shared_env_revision: 0,
        })
    }

    #[must_use]
    pub fn authority(&self) -> &R32HostAuthority {
        &self.authority
    }

    #[must_use]
    pub fn latest_budget(&self) -> Option<&ProfileBudgetSnapshot> {
        self.latest_budget.as_ref()
    }

    #[must_use]
    pub const fn latest_shared_env_revision(&self) -> u64 {
        self.latest_shared_env_revision
    }

    fn outer_key(outer_session: &str, project: &str) -> String {
        fact_digest(&format!(
            "agentflow.r33.outer\x1f{outer_session}\x1f{project}"
        ))
    }

    fn session_dir(&self, outer_session: &str, project: &str, session_id: &str) -> PathBuf {
        self.approved_root
            .join("agent-sessions")
            .join(Self::outer_key(outer_session, project))
            .join(fact_digest(session_id))
    }

    fn budget_dir(&self, outer_session: &str, project: &str) -> PathBuf {
        self.approved_root
            .join("profile-budgets")
            .join(Self::outer_key(outer_session, project))
    }

    fn shared_env_dir(&self, outer_session: &str, project: &str) -> PathBuf {
        self.approved_root
            .join("shared-environments")
            .join(Self::outer_key(outer_session, project))
    }

    fn budget_identity(outer_session: &str, project: &str) -> String {
        Self::outer_key(outer_session, project)
    }

    fn shared_env_identity(outer_session: &str, project: &str) -> String {
        Self::outer_key(outer_session, project)
    }

    /// Saves one outer-scoped shared environment revision after verifying the
    /// complete existing chain and checking against stale writers.
    pub fn save_shared_environment(
        &mut self,
        outer_session: &str,
        project: &str,
        environment: &SessionEnvironment,
    ) -> Result<(u64, String), CompositionError> {
        let dir = self.shared_env_dir(outer_session, project);
        let identity = Self::shared_env_identity(outer_session, project);
        let verified =
            verify_revision_chain(&self.authority, &dir, SHARED_ENVIRONMENT_SCHEMA, &identity)?;
        let (disk_rev, prev_digest, prev_chain, disk_env) = match verified {
            Some((rev, digest, chain, val)) => {
                let env = SessionEnvironment::from_json(&val["environment"])?;
                (rev, Some(digest), chain, Some(env))
            }
            None => (0, None, String::from("genesis"), None),
        };
        let merged = if let Some(existing) = disk_env {
            existing.merge_monotonic(environment)?
        } else {
            environment.clone()
        };
        let revision = disk_rev.checked_add(1).ok_or_else(|| {
            projection_error("persistent_session_revision_exhausted", "revision overflow")
        })?;
        let base = json!({
            "schema": SHARED_ENVIRONMENT_SCHEMA,
            "version": SHARED_ENV_RECORD_VERSION,
            "outer_session": outer_session,
            "project": project,
            "store_identity": identity,
            "revision": revision,
            "prev_revision_digest": prev_digest,
            "environment": merged.to_json(),
        });
        let record_digest = fact_digest(&base.to_string());
        let host_proof = self.authority.seal_persistent_record(
            SHARED_ENVIRONMENT_SCHEMA,
            &identity,
            revision,
            &record_digest,
        );
        let mut value = base;
        value["record_digest"] = json!(record_digest);
        value["host_proof"] = json!(host_proof);
        let path = dir.join(format!("{revision}.json"));
        write_immutable(&path, &value.to_string())?;
        let next_chain = chain_step(&prev_chain, revision, &record_digest);
        save_verified_head(
            &self.authority,
            &dir,
            SHARED_ENVIRONMENT_SCHEMA,
            &identity,
            revision,
            &record_digest,
            &next_chain,
        )?;
        self.latest_shared_env_revision = revision;
        Ok((revision, record_digest))
    }

    /// Recovers a shared-environment head pointer when `{revision}.json` was
    /// durably written but `head.json` publication failed before completion.
    pub fn recover_shared_environment_head(
        &mut self,
        outer_session: &str,
        project: &str,
    ) -> Result<u64, CompositionError> {
        let dir = self.shared_env_dir(outer_session, project);
        let identity = Self::shared_env_identity(outer_session, project);
        let rev = recover_pending_head_publication(
            &self.authority,
            &dir,
            SHARED_ENVIRONMENT_SCHEMA,
            &identity,
        )?;
        self.latest_shared_env_revision = rev;
        Ok(rev)
    }

    /// Recovers a Session head pointer when `{revision}.json` was durably
    /// written but `head.json` publication failed before completion.
    pub fn recover_session_head(
        &self,
        outer_session: &str,
        project: &str,
        session_id: &str,
    ) -> Result<u64, CompositionError> {
        let dir = self.session_dir(outer_session, project, session_id);
        recover_pending_head_publication(&self.authority, &dir, SESSION_RECORD_SCHEMA, session_id)
    }

    /// Loads and verifies the complete chain + signed head of the outer-scoped
    /// shared environment.
    pub fn load_latest_shared_environment(
        &mut self,
        outer_session: &str,
        project: &str,
    ) -> Result<Option<(u64, SessionEnvironment)>, CompositionError> {
        let dir = self.shared_env_dir(outer_session, project);
        let identity = Self::shared_env_identity(outer_session, project);
        let Some((rev, _, _, value)) =
            verify_revision_chain(&self.authority, &dir, SHARED_ENVIRONMENT_SCHEMA, &identity)?
        else {
            self.latest_shared_env_revision = 0;
            return Ok(None);
        };
        exact_fields(
            &value,
            &[
                "schema",
                "version",
                "outer_session",
                "project",
                "store_identity",
                "revision",
                "prev_revision_digest",
                "environment",
                "record_digest",
                "host_proof",
            ],
        )?;
        if required_string(&value, "outer_session")? != outer_session
            || required_string(&value, "project")? != project
            || required_string(&value, "store_identity")? != identity
        {
            return Err(projection_error(
                "persistent_session_access_denied",
                "shared environment belongs to another Session/Project",
            ));
        }
        let env = SessionEnvironment::from_json(&value["environment"])?;
        self.latest_shared_env_revision = rev;
        Ok(Some((rev, env)))
    }

    fn session_base(
        record: &AgentSessionRecord,
        outer_session: &str,
        project: &str,
        revision: u64,
        prev_revision_digest: Option<&str>,
        environment: &SessionEnvironment,
    ) -> Result<Value, CompositionError> {
        if record.task_order.len() > crate::AGENT_MAX_TASKS_PER_SESSION
            || record.tasks.len() != record.task_order.len()
            || record.task_order.iter().collect::<BTreeSet<_>>().len() != record.task_order.len()
        {
            return Err(projection_error(
                "persistent_session_rejected",
                "task order must be bounded, unique and complete",
            ));
        }
        let tasks = record
            .task_order
            .iter()
            .map(|run_id| {
                let task = record.tasks.get(run_id).ok_or_else(|| {
                    projection_error("persistent_session_rejected", "ordered task is missing")
                })?;
                if task.run_id != *run_id {
                    return Err(projection_error(
                        "persistent_session_rejected",
                        "task identity differs from task order",
                    ));
                }
                Ok(json!({
                    "run_id": task.run_id,
                    "status": task.status,
                    "terminal": task.terminal,
                    "submitted_inputs": task.submitted_inputs,
                    "result": task.result,
                    "error": task.error,
                    "delegated_from": task.delegated_from,
                    "input_snapshot": task.input_snapshot.as_ref().map(crate::agent::TaskInputSnapshot::to_json),
                }))
            })
            .collect::<Result<Vec<_>, CompositionError>>()?;
        Ok(json!({
            "schema": SESSION_RECORD_SCHEMA,
            "version": SESSION_RECORD_VERSION,
            "outer_session": outer_session,
            "project": project,
            "session_id": record.session_id,
            "name": record.name,
            "instance_id": record.instance_id,
            "state": record.state.as_str(),
            "persistent": record.persistent,
            "reopenable": record.reopenable,
            "created_seq": record.created_seq,
            "revision": revision,
            "prev_revision_digest": prev_revision_digest,
            "budget_revision": record.budget_revision,
            "memory_versions": record.memory_versions,
            "task_order": record.task_order,
            "tasks": tasks,
            "conversation": record.conversation.to_json(),
            "environment": environment.to_json(),
        }))
    }

    fn save_session_value(
        &self,
        base: Value,
        session_id: &str,
        revision: u64,
    ) -> (String, String, Value) {
        let record_digest = fact_digest(&base.to_string());
        let host_proof = self.authority.seal_persistent_record(
            SESSION_RECORD_SCHEMA,
            session_id,
            revision,
            &record_digest,
        );
        let mut value = base;
        value["record_digest"] = json!(record_digest);
        value["host_proof"] = json!(host_proof);
        (record_digest, host_proof, value)
    }

    /// Saves one immutable Session revision after verifying gapless chain
    /// continuity and rejecting stale writers, then atomically advances the
    /// signed `head.json`.
    pub fn save_session(
        &self,
        record: &AgentSessionRecord,
        outer_session: &str,
        project: &str,
        environment: &SessionEnvironment,
    ) -> Result<(u64, String), CompositionError> {
        if !record.persistent || !record.reopenable {
            return Err(projection_error(
                "persistent_session_rejected",
                "only explicitly persistent reopenable Sessions use this store",
            ));
        }
        let dir = self.session_dir(outer_session, project, &record.session_id);
        let existing = verify_revision_chain(
            &self.authority,
            &dir,
            SESSION_RECORD_SCHEMA,
            &record.session_id,
        )?;
        let (disk_rev, prev_digest, prev_chain) = match existing {
            Some((rev, digest, chain, _)) => (rev, Some(digest), chain),
            None => (0, None, String::from("genesis")),
        };
        if disk_rev > record.revision {
            return Err(projection_error(
                "persistent_record_stale_writer",
                format!(
                    "stale Session writer at revision {} behind committed head {}",
                    record.revision, disk_rev
                ),
            ));
        }
        if disk_rev < record.revision {
            return Err(projection_error(
                "persistent_record_head_missing",
                format!(
                    "disk head revision {disk_rev} lags writer revision {}",
                    record.revision
                ),
            ));
        }
        let revision = record.revision.checked_add(1).ok_or_else(|| {
            projection_error("persistent_session_revision_exhausted", "revision overflow")
        })?;
        if usize::try_from(revision).map_or(true, |value| value > MAX_REVISIONS_PER_SESSION) {
            return Err(projection_error(
                "persistent_record_capacity_reached",
                "revision cap",
            ));
        }
        let base = Self::session_base(
            record,
            outer_session,
            project,
            revision,
            prev_digest.as_deref(),
            environment,
        )?;
        let (record_digest, _, value) = self.save_session_value(base, &record.session_id, revision);
        let path = dir.join(format!("{revision}.json"));
        write_immutable(&path, &value.to_string())?;
        let next_chain = chain_step(&prev_chain, revision, &record_digest);
        save_verified_head(
            &self.authority,
            &dir,
            SESSION_RECORD_SCHEMA,
            &record.session_id,
            revision,
            &record_digest,
            &next_chain,
        )?;
        Ok((revision, record_digest))
    }

    /// Loads the latest verified revision of one exact AgentSession after
    /// verifying full gapless `1..=head_revision` continuity, `prev_revision_digest`
    /// chain links, and the signed `head.json`.
    pub fn latest_session(
        &self,
        outer_session: &str,
        project: &str,
        session_id: &str,
    ) -> Result<Option<(AgentSessionRecord, SessionEnvironment)>, CompositionError> {
        let dir = self.session_dir(outer_session, project, session_id);
        let Some((revision, _, _, value)) =
            verify_revision_chain(&self.authority, &dir, SESSION_RECORD_SCHEMA, session_id)?
        else {
            return Ok(None);
        };
        let projection = Self::parse_session(&value, outer_session, project)?;
        if projection.0.revision != revision {
            return Err(projection_error(
                "persistent_session_rejected",
                "record revision differs from verified head",
            ));
        }
        Ok(Some(projection))
    }

    /// Lists the latest verified revision of every Session in one outer scope.
    pub fn list_sessions(
        &self,
        outer_session: &str,
        project: &str,
    ) -> Result<Vec<(AgentSessionRecord, SessionEnvironment)>, CompositionError> {
        let root = self
            .approved_root
            .join("agent-sessions")
            .join(Self::outer_key(outer_session, project));
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut sessions = Vec::new();
        for entry in std::fs::read_dir(root)
            .map_err(|error| projection_error("persistent_record_unavailable", error.to_string()))?
        {
            let entry = entry.map_err(|error| {
                projection_error("persistent_record_unavailable", error.to_string())
            })?;
            if !entry
                .file_type()
                .map_err(|error| {
                    projection_error("persistent_record_unavailable", error.to_string())
                })?
                .is_dir()
            {
                return Err(projection_error(
                    "persistent_record_rejected",
                    "Session key must be a directory",
                ));
            }
            let revisions = revision_files(&entry.path())?;
            let Some((_, path)) = revisions.last() else {
                // If head.json exists without revision files, verify_revision_chain
                // must reject the deleted revisions rather than skipping silently.
                if entry.path().join(HEAD_FILENAME).symlink_metadata().is_ok() {
                    return Err(projection_error(
                        "persistent_record_head_missing",
                        "Session directory has head.json but all revision records are missing",
                    ));
                }
                continue;
            };
            let value = read_json(path)?;
            let session_id = required_string(&value, "session_id")?;
            let Some(record) = self.latest_session(outer_session, project, &session_id)? else {
                return Err(projection_error(
                    "persistent_session_rejected",
                    "missing latest Session",
                ));
            };
            sessions.push(record);
        }
        if sessions.len() > crate::MAX_SESSIONS {
            return Err(projection_error(
                "persistent_record_capacity_reached",
                "too many Sessions",
            ));
        }
        sessions.sort_by(|left, right| left.0.session_id.cmp(&right.0.session_id));
        Ok(sessions)
    }

    fn parse_session(
        value: &Value,
        outer_session: &str,
        project: &str,
    ) -> Result<(AgentSessionRecord, SessionEnvironment), CompositionError> {
        let version = value["version"].as_u64().unwrap_or(0);
        if version == 1 {
            exact_fields(
                value,
                &[
                    "schema",
                    "version",
                    "outer_session",
                    "project",
                    "session_id",
                    "name",
                    "instance_id",
                    "state",
                    "persistent",
                    "reopenable",
                    "created_seq",
                    "revision",
                    "budget_revision",
                    "memory_versions",
                    "task_order",
                    "tasks",
                    "conversation",
                    "environment",
                    "record_digest",
                    "host_proof",
                ],
            )?;
        } else if version == SESSION_RECORD_VERSION {
            exact_fields(
                value,
                &[
                    "schema",
                    "version",
                    "outer_session",
                    "project",
                    "session_id",
                    "name",
                    "instance_id",
                    "state",
                    "persistent",
                    "reopenable",
                    "created_seq",
                    "revision",
                    "prev_revision_digest",
                    "budget_revision",
                    "memory_versions",
                    "task_order",
                    "tasks",
                    "conversation",
                    "environment",
                    "record_digest",
                    "host_proof",
                ],
            )?;
        } else {
            return Err(projection_error(
                "persistent_session_rejected",
                "unsupported Session version",
            ));
        }
        if value["schema"] != SESSION_RECORD_SCHEMA {
            return Err(projection_error(
                "persistent_session_rejected",
                "unsupported Session schema",
            ));
        }
        if required_string(value, "outer_session")? != outer_session
            || required_string(value, "project")? != project
        {
            return Err(projection_error(
                "persistent_session_access_denied",
                "wrong outer Session/Project",
            ));
        }
        let task_order = value["task_order"]
            .as_array()
            .ok_or_else(|| {
                projection_error("persistent_session_rejected", "task_order must be an array")
            })?
            .iter()
            .map(|run_id| {
                run_id.as_str().map(str::to_owned).ok_or_else(|| {
                    projection_error(
                        "persistent_session_rejected",
                        "task_order run_id must be a string",
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        if task_order.len() > crate::AGENT_MAX_TASKS_PER_SESSION
            || task_order.iter().collect::<BTreeSet<_>>().len() != task_order.len()
        {
            return Err(projection_error(
                "persistent_session_rejected",
                "invalid task order",
            ));
        }
        let tasks = value["tasks"]
            .as_array()
            .ok_or_else(|| {
                projection_error("persistent_session_rejected", "tasks must be an array")
            })?
            .iter()
            .map(|task| {
                exact_fields(
                    task,
                    &[
                        "run_id",
                        "status",
                        "terminal",
                        "submitted_inputs",
                        "result",
                        "error",
                        "delegated_from",
                        "input_snapshot",
                    ],
                )?;
                let run_id = required_string(task, "run_id")?;
                let status = match required_string(task, "status")?.as_str() {
                    "prepared" => "prepared",
                    "running" => "running",
                    "waiting" => "waiting",
                    "commit_blocked" => "commit_blocked",
                    "recovery_required" => "recovery_required",
                    "terminal" => "terminal",
                    _ => {
                        return Err(projection_error(
                            "persistent_session_rejected",
                            "invalid task status",
                        ));
                    }
                };
                let inputs = task["submitted_inputs"].as_object().ok_or_else(|| {
                    projection_error(
                        "persistent_session_rejected",
                        "submitted_inputs must be an object",
                    )
                })?;
                let submitted_inputs = inputs
                    .iter()
                    .map(|(name, value)| {
                        value
                            .as_str()
                            .map(|value| (name.clone(), value.to_owned()))
                            .ok_or_else(|| {
                                projection_error(
                                    "persistent_session_rejected",
                                    "input must be string",
                                )
                            })
                    })
                    .collect::<Result<BTreeMap<_, _>, _>>()?;
                let input_snapshot = if task["input_snapshot"].is_null() {
                    None
                } else {
                    Some(crate::agent::TaskInputSnapshot::from_json(
                        &task["input_snapshot"],
                    )?)
                };
                Ok((
                    run_id.clone(),
                    TaskRecord {
                        run_id,
                        status,
                        terminal: optional_string(task, "terminal")?,
                        submitted_inputs,
                        result: optional_string(task, "result")?,
                        error: optional_string(task, "error")?,
                        delegated_from: optional_string(task, "delegated_from")?,
                        input_snapshot,
                    },
                ))
            })
            .collect::<Result<BTreeMap<_, _>, CompositionError>>()?;
        if tasks.len() != task_order.len()
            || task_order.iter().any(|run_id| !tasks.contains_key(run_id))
        {
            return Err(projection_error(
                "persistent_session_rejected",
                "task order/reference mismatch",
            ));
        }
        let state = match required_string(value, "state")?.as_str() {
            "open" => SessionState::Open,
            "waiting" => SessionState::Waiting,
            "closed" => SessionState::Closed,
            _ => {
                return Err(projection_error(
                    "persistent_session_rejected",
                    "invalid Session state",
                ));
            }
        };
        let memory_versions = value["memory_versions"]
            .as_object()
            .ok_or_else(|| {
                projection_error(
                    "persistent_session_rejected",
                    "memory_versions must be an object",
                )
            })?
            .iter()
            .map(|(handle, value)| {
                value
                    .as_str()
                    .map(|value| (handle.clone(), value.to_owned()))
                    .ok_or_else(|| {
                        projection_error(
                            "persistent_session_rejected",
                            "Memory version must be string",
                        )
                    })
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let record = AgentSessionRecord {
            session_id: required_string(value, "session_id")?,
            name: required_string(value, "name")?,
            instance_id: required_string(value, "instance_id")?,
            state,
            conversation: crate::conversation::Conversation::from_json(&value["conversation"])?,
            tasks,
            task_order,
            created_seq: required_u64(value, "created_seq")?,
            persistent: required_bool(value, "persistent")?,
            reopenable: required_bool(value, "reopenable")?,
            revision: required_u64(value, "revision")?,
            budget_revision: required_u64(value, "budget_revision")?,
            memory_versions,
        };
        Ok((
            record,
            SessionEnvironment::from_json(&value["environment"])?,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_budget(
        &mut self,
        outer_session: &str,
        project: &str,
        ledger: &crate::adapter::ProfileBudgetLedger,
        mut unknown_calls: BTreeMap<String, u32>,
        mut settled_calls: BTreeMap<String, u32>,
        mut cursor: Value,
    ) -> Result<u64, CompositionError> {
        let dir = self.budget_dir(outer_session, project);
        let store_identity = Self::budget_identity(outer_session, project);
        let existing = verify_revision_chain(
            &self.authority,
            &dir,
            PROFILE_BUDGET_SCHEMA,
            &store_identity,
        )?;
        let (disk_rev, prev_digest, prev_chain) = match existing {
            Some((rev, digest, chain, _)) => (rev, Some(digest), chain),
            None => (0, None, String::from("genesis")),
        };
        let expected_rev = self.latest_budget.as_ref().map_or(0, |s| s.revision);
        if disk_rev > expected_rev {
            return Err(projection_error(
                "persistent_record_stale_writer",
                format!(
                    "stale Profile budget writer at revision {expected_rev} behind committed head {disk_rev}"
                ),
            ));
        }
        if disk_rev < expected_rev {
            return Err(projection_error(
                "persistent_record_head_missing",
                format!("Profile budget disk head {disk_rev} lags writer revision {expected_rev}"),
            ));
        }
        if let Some(previous) = self.latest_budget.as_ref() {
            if previous.outer_session != outer_session || previous.project != project {
                return Err(projection_error(
                    "persistent_budget_access_denied",
                    "cannot merge a Profile ledger from another Session/Project",
                ));
            }
            merge_counts(&previous.unknown_calls, &mut unknown_calls);
            merge_counts(&previous.settled_calls, &mut settled_calls);
            merge_cursor(&previous.cursor, &mut cursor)?;
        }
        let revision = disk_rev.checked_add(1).ok_or_else(|| {
            projection_error("persistent_budget_revision_exhausted", "revision overflow")
        })?;
        let base = json!({
            "schema": PROFILE_BUDGET_SCHEMA,
            "version": BUDGET_RECORD_VERSION,
            "outer_session": outer_session,
            "project": project,
            "store_identity": store_identity,
            "revision": revision,
            "prev_revision_digest": prev_digest,
            "model_calls": ledger.model_calls,
            "model_pending": ledger.model_pending,
            "tool_executions": ledger.tool_executions,
            "tool_pending": ledger.tool_pending,
            "unknown_calls": unknown_calls,
            "settled_calls": settled_calls,
            "cursor": cursor,
        });
        let record_digest = fact_digest(&base.to_string());
        let host_proof = self.authority.seal_persistent_record(
            PROFILE_BUDGET_SCHEMA,
            &store_identity,
            revision,
            &record_digest,
        );
        let mut value = base;
        value["record_digest"] = json!(record_digest);
        value["host_proof"] = json!(host_proof);
        let path = dir.join(format!("{revision}.json"));
        write_immutable(&path, &value.to_string())?;
        let next_chain = chain_step(&prev_chain, revision, &record_digest);
        save_verified_head(
            &self.authority,
            &dir,
            PROFILE_BUDGET_SCHEMA,
            &store_identity,
            revision,
            &record_digest,
            &next_chain,
        )?;
        self.latest_budget = Some(ProfileBudgetSnapshot {
            outer_session: outer_session.to_owned(),
            project: project.to_owned(),
            store_identity,
            revision,
            ledger: ledger.clone(),
            unknown_calls,
            settled_calls,
            cursor,
            record_digest,
            host_proof,
        });
        Ok(revision)
    }

    pub fn load_latest_budget(
        &mut self,
        outer_session: &str,
        project: &str,
    ) -> Result<Option<&ProfileBudgetSnapshot>, CompositionError> {
        let dir = self.budget_dir(outer_session, project);
        let store_identity = Self::budget_identity(outer_session, project);
        let Some((revision, _, _, value)) = verify_revision_chain(
            &self.authority,
            &dir,
            PROFILE_BUDGET_SCHEMA,
            &store_identity,
        )?
        else {
            self.latest_budget = None;
            return Ok(None);
        };
        let snapshot = self.read_budget(outer_session, project, revision, &value)?;
        self.latest_budget = Some(snapshot);
        Ok(self.latest_budget.as_ref())
    }

    /// Verifies one exact historical ledger without selecting it as current,
    /// AND verifies the entire chain up to `head.json` is intact.
    pub fn verified_budget_revision(
        &self,
        outer_session: &str,
        project: &str,
        revision: u64,
    ) -> Result<ProfileBudgetSnapshot, CompositionError> {
        if revision == 0 {
            return Err(projection_error(
                "persistent_budget_revision_mismatch",
                "revision zero has no persisted ledger record",
            ));
        }
        let dir = self.budget_dir(outer_session, project);
        let store_identity = Self::budget_identity(outer_session, project);
        let Some((head_rev, _, _, _)) = verify_revision_chain(
            &self.authority,
            &dir,
            PROFILE_BUDGET_SCHEMA,
            &store_identity,
        )?
        else {
            return Err(projection_error(
                "persistent_budget_revision_mismatch",
                "no verified ledger chain exists on disk",
            ));
        };
        if revision > head_rev {
            return Err(projection_error(
                "persistent_budget_revision_mismatch",
                "named historical budget revision exceeds verified chain head",
            ));
        }
        let path = dir.join(format!("{revision}.json"));
        let value = read_json(&path).map_err(|_| {
            projection_error(
                "persistent_budget_revision_mismatch",
                "the Session's named ledger revision is unavailable or unreadable",
            )
        })?;
        self.read_budget(outer_session, project, revision, &value)
    }

    fn read_budget(
        &self,
        outer_session: &str,
        project: &str,
        revision: u64,
        value: &Value,
    ) -> Result<ProfileBudgetSnapshot, CompositionError> {
        let version = value["version"].as_u64().unwrap_or(0);
        if version == 1 {
            exact_fields(
                value,
                &[
                    "schema",
                    "version",
                    "outer_session",
                    "project",
                    "store_identity",
                    "revision",
                    "model_calls",
                    "model_pending",
                    "tool_executions",
                    "unknown_calls",
                    "settled_calls",
                    "cursor",
                    "record_digest",
                    "host_proof",
                ],
            )?;
        } else if version == BUDGET_RECORD_VERSION {
            exact_fields(
                value,
                &[
                    "schema",
                    "version",
                    "outer_session",
                    "project",
                    "store_identity",
                    "revision",
                    "prev_revision_digest",
                    "model_calls",
                    "model_pending",
                    "tool_executions",
                    "tool_pending",
                    "unknown_calls",
                    "settled_calls",
                    "cursor",
                    "record_digest",
                    "host_proof",
                ],
            )?;
        } else {
            return Err(projection_error(
                "persistent_budget_rejected",
                "unsupported Profile schema version",
            ));
        }
        if value["schema"] != PROFILE_BUDGET_SCHEMA {
            return Err(projection_error(
                "persistent_budget_rejected",
                "unsupported Profile schema",
            ));
        }
        if required_string(value, "outer_session")? != outer_session
            || required_string(value, "project")? != project
            || required_u64(value, "revision")? != revision
        {
            return Err(projection_error(
                "persistent_budget_access_denied",
                "wrong Session/Project/revision",
            ));
        }
        let store_identity = Self::budget_identity(outer_session, project);
        if required_string(value, "store_identity")? != store_identity {
            return Err(projection_error(
                "persistent_budget_rejected",
                "Store identity mismatch",
            ));
        }
        let record_digest = required_string(value, "record_digest")?;
        let host_proof = required_string(value, "host_proof")?;
        self.authority.verify_persistent_record(
            PROFILE_BUDGET_SCHEMA,
            &store_identity,
            revision,
            &record_digest,
            &host_proof,
        )?;
        let mut base = (*value).clone();
        base.as_object_mut()
            .expect("record")
            .remove("record_digest");
        base.as_object_mut().expect("record").remove("host_proof");
        if fact_digest(&base.to_string()) != record_digest {
            return Err(projection_error(
                "persistent_budget_rejected",
                "record digest mismatch",
            ));
        }
        let map = |name: &str| {
            value[name]
                .as_object()
                .ok_or_else(|| {
                    projection_error(
                        "persistent_budget_rejected",
                        format!("{name} must be object"),
                    )
                })?
                .iter()
                .map(|(key, value)| {
                    value
                        .as_u64()
                        .and_then(|number| u32::try_from(number).ok())
                        .map(|number| (key.clone(), number))
                        .ok_or_else(|| {
                            projection_error(
                                "persistent_budget_rejected",
                                "ledger count must be u32",
                            )
                        })
                })
                .collect::<Result<BTreeMap<_, _>, _>>()
        };
        let tool_pending = if version >= 2 {
            map("tool_pending")?
        } else {
            BTreeMap::new()
        };
        Ok(ProfileBudgetSnapshot {
            outer_session: outer_session.to_owned(),
            project: project.to_owned(),
            store_identity,
            revision,
            ledger: crate::adapter::ProfileBudgetLedger {
                model_calls: map("model_calls")?,
                model_pending: map("model_pending")?,
                tool_executions: map("tool_executions")?,
                tool_pending,
            },
            unknown_calls: map("unknown_calls")?,
            settled_calls: map("settled_calls")?,
            cursor: value["cursor"].clone(),
            record_digest,
            host_proof,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_staging_write_never_publishes_or_poaches_a_final_revision() {
        let root = std::env::temp_dir().join(format!(
            "agentflow-r33-atomic-projection-{}",
            std::process::id()
        ));
        let directory = root.join("records");
        let final_path = directory.join("1.json");
        std::fs::create_dir_all(&directory).expect("test directory");
        FAIL_STAGING_AFTER_WRITE.store(true, std::sync::atomic::Ordering::SeqCst);
        let error = write_immutable(&final_path, "complete revision")
            .expect_err("injected post-write failure");
        assert_eq!(error.code(), "persistent_record_write_failed");
        assert!(!final_path.exists(), "no final revision may be published");
        assert!(
            revision_files(&directory)
                .expect("empty revision directory")
                .is_empty()
        );

        write_immutable(&final_path, "complete revision").expect("clean retry");
        assert_eq!(revision_files(&directory).unwrap().len(), 1);
        let conflict = write_immutable(&final_path, "different revision")
            .expect_err("immutable revision cannot be replaced");
        assert_eq!(conflict.code(), "persistent_record_revision_conflict");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Marker used by the persistent Session contract instead of inventing a
/// Reducer/Run state. The actual Run lifecycle remains in RunRepository.
pub const SESSION_PROJECTION_STATE: &str = "EXPERIMENTAL_PROJECTION_NOT_REDUCER_STATE";
