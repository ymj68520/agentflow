//! P45 store provenance classification (INV-P45-01/02, charter §5).
//!
//! Cleanup must never infer a deletion policy from a file name, the mere
//! existence of `gen-1.snap`, magic bytes, an owner-marker string or a
//! pointer. This module is the single read-only classifier: it combines
//! sandbox ownership, the commit pointer, full frame decode (magic, version,
//! store identity, payload digest) and genesis-lineage evidence into one of
//! nine explicit classes.
//!
//! The decisive rule (INV-P45-02): format recognition failure is `UNKNOWN`
//! or `CORRUPTED`, never legacy. A store is cleaned only when its class
//! affirmatively authorizes cleanup; every other class fails closed with a
//! CPV diagnostic and zero removals.
//!
//! This is local provenance for cooperative sandboxes, not production
//! durable authority and not hostile-process isolation (CPV-054/055).

use crate::cpv::CleanupProvenanceViolation as CPV;
use crate::dlv::DurableLocalViolation as DLV;
use std::fs;
use std::path::{Path, PathBuf};

use super::snapshot::LocalDurableSnapshotV0;
use super::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use super::store::{GEN_DIR, OWNER_MARKER, POINTER_NAME, TMP_DIR};

/// The nine supported provenance classes (charter §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreProvenance {
    /// Integrity-verified V1 genesis-lineage store with a live pointer.
    VerifiedGenesisV1Store,
    /// Integrity-verified legacy V0 store under the approved P33 contract.
    VerifiedLegacyV0Store,
    /// V1 material verifies but no generation-1 genesis proof is present.
    VerifiedLegacyV1WithoutGenesis,
    /// Owned, empty/unprovisioned sandbox (marker and/or tmp, no store data).
    UnprovisionedOwnedSandbox,
    /// Interrupted genesis publication (candidate, missing proof, dangling pointer).
    PartialGenesisStore,
    /// Protected material exists but fails integrity, magic or truncation checks.
    CorruptedProtectedStore,
    /// Frame identity conflicts with the pointer/request identity.
    ConflictingStoreIdentity,
    /// Owner marker is foreign or missing on an otherwise populated root.
    ForeignStore,
    /// Provenance cannot be established; broad legacy cleanup is forbidden.
    UnknownProvenance,
}

impl StoreProvenance {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VerifiedGenesisV1Store => "VERIFIED_GENESIS_V1_STORE",
            Self::VerifiedLegacyV0Store => "VERIFIED_LEGACY_V0_STORE",
            Self::VerifiedLegacyV1WithoutGenesis => "VERIFIED_LEGACY_V1_WITHOUT_GENESIS",
            Self::UnprovisionedOwnedSandbox => "UNPROVISIONED_OWNED_SANDBOX",
            Self::PartialGenesisStore => "PARTIAL_GENESIS_STORE",
            Self::CorruptedProtectedStore => "CORRUPTED_PROTECTED_STORE",
            Self::ConflictingStoreIdentity => "CONFLICTING_STORE_IDENTITY",
            Self::ForeignStore => "FOREIGN_STORE",
            Self::UnknownProvenance => "UNKNOWN_PROVENANCE",
        }
    }

    /// Whether the class permits any owned cleanup at all. Every other class
    /// fails closed and the cleanup entry performs no removal.
    #[must_use]
    pub const fn cleanup_authorized(self) -> bool {
        matches!(
            self,
            Self::VerifiedGenesisV1Store
                | Self::VerifiedLegacyV0Store
                | Self::UnprovisionedOwnedSandbox
        )
    }
}

/// The full classification output (charter §5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreProvenanceReport {
    classification: StoreProvenance,
    evidence_source: Vec<&'static str>,
    identity_verified: bool,
    integrity_verified: bool,
    cleanup_authorized: bool,
    allowed_file_classes: Vec<&'static str>,
    blocked_file_classes: Vec<&'static str>,
    reason: &'static str,
    diagnostic: CPV,
    pointer_generation: Option<u64>,
    pointer_store_identity: Option<String>,
}

impl StoreProvenanceReport {
    /// The decided class.
    #[must_use]
    pub const fn classification(&self) -> StoreProvenance {
        self.classification
    }

    /// Evidence tokens backing the decision.
    #[must_use]
    pub fn evidence_source(&self) -> &[&'static str] {
        &self.evidence_source
    }

    /// Whether the frame/pointer store identities were positively matched.
    #[must_use]
    pub const fn identity_verified(&self) -> bool {
        self.identity_verified
    }

    /// Whether a full frame decode (digest included) succeeded.
    #[must_use]
    pub const fn integrity_verified(&self) -> bool {
        self.integrity_verified
    }

    /// Whether cleanup may remove anything under this root.
    #[must_use]
    pub const fn cleanup_authorized(&self) -> bool {
        self.cleanup_authorized
    }

    /// File classes the cleanup entry may remove.
    #[must_use]
    pub fn allowed_file_classes(&self) -> &[&'static str] {
        &self.allowed_file_classes
    }

    /// File classes the cleanup entry must preserve.
    #[must_use]
    pub fn blocked_file_classes(&self) -> &[&'static str] {
        &self.blocked_file_classes
    }

    /// Human/machine reason for the class.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        self.reason
    }

    /// The CPV code describing the decision (positive classification or
    /// fail-closed rejection).
    #[must_use]
    pub const fn diagnostic(&self) -> CPV {
        self.diagnostic
    }

    /// Generation referenced by the parsed pointer, if any.
    #[must_use]
    pub const fn pointer_generation(&self) -> Option<u64> {
        self.pointer_generation
    }

    /// Store identity declared by the pointer, if parseable.
    #[must_use]
    pub fn pointer_store_identity(&self) -> Option<&str> {
        self.pointer_store_identity.as_deref()
    }
}

/// Parsed pointer content: store identity line and generation line.
struct PointerObservation {
    store_identity: String,
    generation: u64,
}

fn parse_pointer(root: &Path) -> Option<PointerObservation> {
    let text = fs::read_to_string(root.join(POINTER_NAME)).ok()?;
    let mut lines = text.lines();
    let store_identity = lines.next()?.to_string();
    let generation = lines.next()?.parse::<u64>().ok()?;
    Some(PointerObservation {
        store_identity,
        generation,
    })
}

/// File classes protected on every store.
const ALL_BLOCKED: &[&str] = &[
    "genesis_proof_gen1",
    "current_pointer_head",
    "commit_pointer",
    "owner_marker",
    "writer_lock",
    "unknown_files",
];

fn report(
    classification: StoreProvenance,
    evidence_source: Vec<&'static str>,
    identity_verified: bool,
    integrity_verified: bool,
    reason: &'static str,
    diagnostic: CPV,
    pointer: Option<&PointerObservation>,
) -> StoreProvenanceReport {
    let (allowed_file_classes, blocked_file_classes, cleanup_authorized) = match classification {
        StoreProvenance::VerifiedGenesisV1Store => (
            vec!["owned_orphan_business_generations", "tmp_owned_candidates"],
            ALL_BLOCKED.to_vec(),
            true,
        ),
        StoreProvenance::VerifiedLegacyV0Store => (
            vec!["legacy_generations", "tmp_owned_candidates"],
            vec![
                "commit_pointer",
                "owner_marker",
                "writer_lock",
                "unknown_files",
            ],
            true,
        ),
        StoreProvenance::UnprovisionedOwnedSandbox => {
            (vec!["tmp_owned_candidates"], ALL_BLOCKED.to_vec(), true)
        }
        _ => (Vec::new(), ALL_BLOCKED.to_vec(), false),
    };
    StoreProvenanceReport {
        classification,
        evidence_source,
        identity_verified,
        integrity_verified,
        cleanup_authorized,
        allowed_file_classes,
        blocked_file_classes,
        reason,
        diagnostic,
        pointer_generation: pointer.map(|p| p.generation),
        pointer_store_identity: pointer.map(|p| p.store_identity.clone()),
    }
}

/// True for the strict `gen-N.snap` generation naming convention.
fn is_generation_file_name(name: &str) -> bool {
    name.strip_prefix("gen-")
        .and_then(|rest| rest.strip_suffix(".snap"))
        .and_then(|value| value.parse::<u64>().ok())
        .is_some()
}

/// Lists unexplained entries (non `gen-N.snap` files) inside the generations
/// directory; their presence forces fail-closed handling.
fn unknown_generation_entries(root: &Path) -> bool {
    let gen_dir = root.join(GEN_DIR);
    let Ok(entries) = fs::read_dir(&gen_dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        !is_generation_file_name(&name)
    })
}

fn generation_exists(root: &Path, generation: u64) -> bool {
    root.join(GEN_DIR)
        .join(format!("gen-{generation}.snap"))
        .is_file()
}

/// Classifies a store root without mutating anything.
///
/// `owner_identity` is the caller's expected owner-marker value.
///
/// # Errors
/// `DLV::SandboxRootNotApproved` when the root cannot be canonicalized; all
/// other uncertainty is expressed through the returned fail-closed report.
pub fn classify_store_provenance(
    root: impl AsRef<Path>,
    owner_identity: &str,
) -> Result<StoreProvenanceReport, DLV> {
    let root = fs::canonicalize(root.as_ref()).map_err(|_| DLV::SandboxRootNotApproved)?;
    let pointer = parse_pointer(&root);

    // Ownership is the first evidence input. A populated root with a foreign
    // or missing marker is a foreign store, never an implicit legacy store.
    let marker_path = root.join(OWNER_MARKER);
    let marker = fs::read_to_string(&marker_path).ok();
    let marker_ok = marker
        .as_deref()
        .is_some_and(|value| value.trim() == owner_identity);
    if !marker_ok {
        let gen_dir = root.join(GEN_DIR);
        let populated = gen_dir.as_path().is_dir()
            && fs::read_dir(&gen_dir).is_ok_and(|mut entries| entries.next().is_some());
        if populated {
            return Ok(report(
                StoreProvenance::ForeignStore,
                vec!["owner_marker", "generations_dir"],
                false,
                false,
                "owner marker missing or foreign on a populated store",
                CPV::CleanupEntryOwnerMismatch,
                pointer.as_ref(),
            ));
        }
    }

    let proof_path: PathBuf = root.join(GEN_DIR).join("gen-1.snap");
    let proof_metadata = fs::symlink_metadata(&proof_path).ok();

    // Unexplained files inside the generations directory always fail closed.
    if unknown_generation_entries(&root) {
        return Ok(report(
            StoreProvenance::UnknownProvenance,
            vec!["generations_dir", "unknown_file_name"],
            false,
            false,
            "unexplained file present in generations directory",
            CPV::UnknownSnapshotFilePreserved,
            pointer.as_ref(),
        ));
    }

    if proof_metadata.is_some() {
        if super::identity::is_symlink(&proof_path) {
            return Ok(report(
                StoreProvenance::CorruptedProtectedStore,
                vec!["gen1_symlink_metadata"],
                false,
                false,
                "generation-1 path is a symlink, not a frame",
                CPV::TargetBecameSymlinkRejected,
                pointer.as_ref(),
            ));
        }
        let Ok(bytes) = fs::read(&proof_path) else {
            return Ok(report(
                StoreProvenance::CorruptedProtectedStore,
                vec!["gen1_read_failure"],
                false,
                false,
                "generation-1 frame cannot be read",
                CPV::ProvenanceEvidenceInsufficient,
                pointer.as_ref(),
            ));
        };

        // No complete magic header: truncated material is corruption, not legacy.
        if bytes.len() < 12 {
            return Ok(report(
                StoreProvenance::CorruptedProtectedStore,
                vec!["gen1_truncated_header"],
                false,
                false,
                "generation-1 frame truncated below the magic header",
                CPV::CorruptedGenesisClassifiedLegacyRejected,
                pointer.as_ref(),
            ));
        }

        if is_v1_snapshot(&bytes) {
            return Ok(classify_v1_proof(&root, &bytes, pointer.as_ref()));
        }
        if super::snapshot::is_v0_snapshot(&bytes) {
            return Ok(classify_v0_proof(&root, &bytes, pointer.as_ref()));
        }

        // Header present but magic altered/unknown: corrupted, never legacy.
        return Ok(report(
            StoreProvenance::CorruptedProtectedStore,
            vec!["gen1_unknown_magic"],
            false,
            false,
            "generation-1 carries an unrecognized magic",
            CPV::MagicAlteredFrameRejected,
            pointer.as_ref(),
        ));
    }

    // generation-1 absent from here on.
    let partial_candidate = root.join(TMP_DIR).join("gen-1.tmp");
    if partial_candidate.is_file() {
        return Ok(report(
            StoreProvenance::PartialGenesisStore,
            vec!["tmp_gen1_candidate"],
            false,
            false,
            "interrupted genesis publication candidate present",
            CPV::PartialGenesisStoreDetected,
            pointer.as_ref(),
        ));
    }

    if let Some(pointer) = &pointer {
        if !generation_exists(&root, pointer.generation) {
            return Ok(report(
                StoreProvenance::PartialGenesisStore,
                vec!["commit_pointer", "missing_pointer_head"],
                false,
                false,
                "pointer references a generation that does not exist",
                CPV::MissingGenesisClassifiedFreshRejected,
                Some(pointer),
            ));
        }
        // gen-1 missing but the pointer head is a verifiable V1 frame: a
        // legacy V1 store without its genesis proof. Cleanup stays closed.
        let head_path = root
            .join(GEN_DIR)
            .join(format!("gen-{}.snap", pointer.generation));
        if let Ok(head_bytes) = fs::read(&head_path)
            && is_v1_snapshot(&head_bytes)
            && LocalDurableSnapshotV1::decode(&head_bytes, &pointer.store_identity).is_ok()
        {
            return Ok(report(
                StoreProvenance::VerifiedLegacyV1WithoutGenesis,
                vec!["pointer_head_v1_decode", "gen1_absent"],
                true,
                true,
                "V1 head verifies but no generation-1 genesis proof exists",
                CPV::LegacyV1WithoutGenesisClassified,
                Some(pointer),
            ));
        }
        return Ok(report(
            StoreProvenance::UnknownProvenance,
            vec!["commit_pointer", "gen1_absent"],
            false,
            false,
            "live pointer without a verifiable generation-1 lineage",
            CPV::UnknownProvenanceFailClosed,
            Some(pointer),
        ));
    }

    // No pointer and no generation-1: an unprovisioned owned sandbox only when
    // the generations directory holds no other protected material.
    let gen_dir = root.join(GEN_DIR);
    let has_generations = fs::read_dir(&gen_dir).is_ok_and(|mut entries| entries.next().is_some());
    if has_generations {
        return Ok(report(
            StoreProvenance::UnknownProvenance,
            vec!["generations_dir", "no_pointer", "no_gen1"],
            false,
            false,
            "generation material without pointer or generation-1 evidence",
            CPV::UnknownProvenanceFailClosed,
            None,
        ));
    }
    Ok(report(
        StoreProvenance::UnprovisionedOwnedSandbox,
        vec!["owner_marker", "no_store_data"],
        marker_ok,
        false,
        "owned sandbox with no committed store material",
        CPV::ProvenanceClassificationRequired,
        None,
    ))
}

/// Classifies an existing V1-magic generation-1 frame.
fn classify_v1_proof(
    root: &Path,
    bytes: &[u8],
    pointer: Option<&PointerObservation>,
) -> StoreProvenanceReport {
    // A magic header with no body is never a verified frame.
    if bytes.len() == 12 {
        return report(
            StoreProvenance::CorruptedProtectedStore,
            vec!["gen1_magic_only"],
            false,
            false,
            "generation-1 contains only a magic header",
            CPV::MagicOnlyGenesisFrameRejected,
            pointer,
        );
    }
    let Some(pointer) = pointer else {
        return report(
            StoreProvenance::PartialGenesisStore,
            vec!["gen1_v1_frame", "no_commit_pointer"],
            false,
            false,
            "generation-1 published without a commit pointer",
            CPV::PartialGenesisStoreDetected,
            None,
        );
    };
    match LocalDurableSnapshotV1::decode(bytes, &pointer.store_identity) {
        Ok(_) => {
            // A verified frame whose pointer head is missing is an interrupted
            // publication, not a cleanable genesis store (PC-09).
            if !generation_exists(root, pointer.generation) {
                return report(
                    StoreProvenance::PartialGenesisStore,
                    vec!["gen1_v1_full_decode", "missing_pointer_head"],
                    true,
                    true,
                    "pointer references a current generation that does not exist",
                    CPV::MissingGenesisClassifiedFreshRejected,
                    Some(pointer),
                );
            }
            report(
                StoreProvenance::VerifiedGenesisV1Store,
                vec!["gen1_v1_full_decode", "commit_pointer_identity_match"],
                true,
                true,
                "V1 genesis frame decodes and matches the pointer identity",
                CPV::VerifiedGenesisV1Classification,
                Some(pointer),
            )
        }
        Err(DLV::SnapshotForeignStoreIdentity) => report(
            StoreProvenance::ConflictingStoreIdentity,
            vec!["gen1_v1_decode", "identity_mismatch"],
            false,
            true,
            "frame store identity conflicts with the pointer identity",
            CPV::StoreIdentityConflictDetected,
            Some(pointer),
        ),
        Err(_) => report(
            StoreProvenance::CorruptedProtectedStore,
            vec!["gen1_v1_decode_failure"],
            false,
            false,
            "V1 genesis frame fails integrity or truncation checks",
            CPV::CorruptedGenesisClassifiedLegacyRejected,
            Some(pointer),
        ),
    }
}

/// Classifies an existing V0-magic generation-1 frame under the P33 contract.
fn classify_v0_proof(
    _root: &Path,
    bytes: &[u8],
    pointer: Option<&PointerObservation>,
) -> StoreProvenanceReport {
    if bytes.len() == 12 {
        return report(
            StoreProvenance::CorruptedProtectedStore,
            vec!["gen1_magic_only"],
            false,
            false,
            "generation-1 contains only a magic header",
            CPV::MagicOnlyGenesisFrameRejected,
            pointer,
        );
    }
    let Some(pointer) = pointer else {
        return report(
            StoreProvenance::UnknownProvenance,
            vec!["gen1_v0_frame", "no_commit_pointer"],
            false,
            false,
            "legacy frame without a pointer cannot be positively classified",
            CPV::UnknownProvenanceFailClosed,
            None,
        );
    };
    match LocalDurableSnapshotV0::decode(bytes, &pointer.store_identity) {
        Ok(_) => report(
            StoreProvenance::VerifiedLegacyV0Store,
            vec!["gen1_v0_full_decode", "commit_pointer_identity_match"],
            true,
            true,
            "legacy V0 frame decodes under the P33 compatibility contract",
            CPV::VerifiedLegacyV0Classification,
            Some(pointer),
        ),
        Err(DLV::SnapshotForeignStoreIdentity) => report(
            StoreProvenance::ConflictingStoreIdentity,
            vec!["gen1_v0_decode", "identity_mismatch"],
            false,
            true,
            "frame store identity conflicts with the pointer identity",
            CPV::StoreIdentityConflictDetected,
            Some(pointer),
        ),
        Err(_) => report(
            StoreProvenance::CorruptedProtectedStore,
            vec!["gen1_v0_decode_failure"],
            false,
            false,
            "legacy V0 frame fails integrity or truncation checks",
            CPV::CorruptedGenesisClassifiedLegacyRejected,
            Some(pointer),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durable::store::{GEN_DIR, TMP_DIR};
    use std::fs;

    fn sandbox(run: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("p45-prov-{run}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(TMP_DIR)).unwrap();
        fs::write(dir.join(OWNER_MARKER), b"p45-owner\n").unwrap();
        fs::canonicalize(&dir).unwrap()
    }

    #[test]
    fn empty_owned_sandbox_is_unprovisioned_not_legacy() {
        let root = sandbox("empty");
        let report = classify_store_provenance(&root, "p45-owner").unwrap();
        assert_eq!(
            report.classification(),
            StoreProvenance::UnprovisionedOwnedSandbox
        );
        assert!(report.cleanup_authorized());
    }

    #[test]
    fn unknown_provenance_never_defaults_to_legacy() {
        let root = sandbox("unknown");
        fs::create_dir_all(root.join(GEN_DIR)).unwrap();
        // A generation-1-shaped name with garbage bytes: magic recognition
        // failure must classify as corrupted, never VerifiedLegacyV0Store.
        fs::write(root.join(GEN_DIR).join("gen-1.snap"), b"not-a-frame").unwrap();
        fs::write(root.join(POINTER_NAME), b"p45-store\n1\n").unwrap();
        let report = classify_store_provenance(&root, "p45-owner").unwrap();
        assert_eq!(
            report.classification(),
            StoreProvenance::CorruptedProtectedStore
        );
        assert!(!report.cleanup_authorized());
        assert_eq!(report.diagnostic().code(), "CPV-018");
    }
}
