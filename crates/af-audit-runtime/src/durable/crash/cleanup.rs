//! P34 orphan classification and crash-safe cleanup (spec §10).
//!
//! Cleanup runs only after recovery evidence is recorded. It removes just the
//! files the current run owns, never an unknown owner's generation, never
//! while a writer holds the guard, and never the only evidence of an UNKNOWN
//! recovery. Every removal re-checks sandbox containment.

use crate::lcr::LocalCrashRecoveryViolation as LCR;
use std::fs;
use std::path::{Component, Path, PathBuf};

use super::store::CRASH_OWNER_MARKER;

const GEN_DIR: &str = "generations";
const TMP_DIR: &str = "tmp";
const POINTER_NAME: &str = "commit.pointer";

/// Classified sandbox artifacts for one recovery inspection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxArtifactReport {
    /// Whether an authoritative commit pointer exists.
    pub pointer_present: bool,
    /// Generation files not referenced by the pointer.
    pub orphan_generations: Vec<u64>,
    /// Private temp candidates left by interrupted commits.
    pub orphan_temps: Vec<String>,
    /// Whether a writer lock remains.
    pub writer_lock_present: bool,
    /// The generation the pointer references, when parseable.
    pub pointer_generation: Option<u64>,
}

fn ensure_within(root: &Path, candidate: &Path) -> Result<(), LCR> {
    if candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
        || !candidate.starts_with(root)
    {
        return Err(LCR::CleanupPathEscapesSandbox);
    }
    // P44 DL-07: a symlink component is fail-closed even though
    // `remove_file` only unlinks the link itself; cleanup must never appear
    // to operate on an alias whose target is outside the admitted sandbox.
    if let Ok(metadata) = fs::symlink_metadata(candidate)
        && metadata.file_type().is_symlink()
    {
        return Err(LCR::CleanupPathEscapesSandbox);
    }
    Ok(())
}

fn parse_generation(name: &str) -> Option<u64> {
    name.strip_prefix("gen-")
        .and_then(|rest| rest.strip_suffix(".snap"))
        .and_then(|value| value.parse().ok())
}

/// Inspects the sandbox without mutating it.
///
/// # Errors
/// LCR-001 if the root cannot be canonicalized.
pub fn classify_sandbox_artifacts(root: &Path) -> Result<SandboxArtifactReport, LCR> {
    let root = fs::canonicalize(root).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
    let mut report = SandboxArtifactReport::default();
    let pointer = root.join(POINTER_NAME);
    report.pointer_present = pointer.exists();
    if report.pointer_present
        && let Ok(text) = fs::read_to_string(&pointer)
    {
        report.pointer_generation = text.lines().nth(1).and_then(|line| line.parse().ok());
    }
    let gen_dir = root.join(GEN_DIR);
    if let Ok(entries) = fs::read_dir(&gen_dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && let Some(generation) = parse_generation(name)
                && report.pointer_generation != Some(generation)
            {
                report.orphan_generations.push(generation);
            }
        }
    }
    let tmp_dir = root.join(TMP_DIR);
    if let Ok(entries) = fs::read_dir(&tmp_dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                report.orphan_temps.push(name.to_string());
            }
        }
    }
    report.writer_lock_present = root.join(super::writer::WRITER_LOCK_NAME).exists();
    Ok(report)
}

/// Outcome of a cleanup attempt.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CrashCleanupReport {
    /// Files actually removed.
    pub removed: Vec<String>,
    /// Orphan temps classified before removal.
    pub orphan_temps_classified: usize,
    /// Orphan generations left untouched (not registered to this run).
    pub orphan_generations_preserved: Vec<u64>,
    /// Evidence preservation events.
    pub preserved: bool,
}

/// Removes only run-owned artifacts.
///
/// `registered_generations` are the generations this run created; anything
/// else is preserved. `recovery_unknown` forces evidence preservation.
///
/// # Errors
/// LCR-039 foreign owner, LCR-040 active writer, LCR-041 path escape,
/// LCR-042 evidence preserved because recovery is UNKNOWN.
pub fn crash_safe_cleanup(
    root: &Path,
    owner_identity: &str,
    registered_generations: &[u64],
    writer_active: bool,
    recovery_unknown: bool,
) -> Result<CrashCleanupReport, LCR> {
    let root = fs::canonicalize(root).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
    let marker = root.join(CRASH_OWNER_MARKER);
    let owner = fs::read_to_string(&marker).map_err(|_| LCR::CleanupUnknownOwnerRejected)?;
    if owner.trim() != owner_identity {
        return Err(LCR::CleanupUnknownOwnerRejected);
    }
    if writer_active {
        return Err(LCR::CleanupWhileWriterActiveRejected);
    }
    let artifacts = classify_sandbox_artifacts(&root)?;
    if recovery_unknown {
        // The only possible evidence must survive an UNKNOWN recovery.
        return Err(LCR::CleanupUnknownEvidencePreserved);
    }

    let mut report = CrashCleanupReport {
        orphan_temps_classified: artifacts.orphan_temps.len(),
        orphan_generations_preserved: Vec::new(),
        ..CrashCleanupReport::default()
    };

    // Run-owned temp candidates: classify first (LCR-038), then remove.
    let tmp_dir = root.join(TMP_DIR);
    for name in &artifacts.orphan_temps {
        let path = tmp_dir.join(name);
        ensure_within(&root, &path)?;
        if path.is_file() {
            fs::remove_file(&path).map_err(|_| LCR::CleanupPathEscapesSandbox)?;
            report.removed.push(format!("tmp/{name}"));
        }
    }

    // Only generations registered to this run AND not referenced by the
    // pointer are removable; unknown-owner generations are preserved.
    for generation in artifacts.orphan_generations {
        let path: PathBuf = root.join(GEN_DIR).join(format!("gen-{generation}.snap"));
        ensure_within(&root, &path)?;
        if registered_generations.contains(&generation) {
            fs::remove_file(&path).map_err(|_| LCR::CleanupPathEscapesSandbox)?;
            report
                .removed
                .push(format!("generations/gen-{generation}.snap"));
        } else {
            report.orphan_generations_preserved.push(generation);
        }
    }
    Ok(report)
}
