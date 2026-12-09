//! P37 durable file reference audit, retention root set and reclamation
//! eligibility (AF-PHASE-P37-EXECUTION@1 §4/§5).
//!
//! Every classification is derived from on-disk evidence, never from a file
//! name alone. A `gen-N.snap` file is reclaimable only when the current head
//! snapshot can *prove* it already inherits every transaction fact, permit
//! consumption and receipt identity the historical generation carries. The
//! current pointer, its head generation, the lock/owner metadata, unknown
//! entries and any interrupted-commit temp candidate are unconditionally
//! retained.
//!
//! Scope is unchanged from P33..P36: cooperating same-UID processes, advisory
//! `flock`, sandbox-confined local files. Nothing here is hostile-process,
//! power-loss or production durability evidence.

use crate::durable::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use crate::durable::store::{GEN_DIR, OWNER_MARKER, POINTER_NAME, TMP_DIR, ensure_within};
use crate::durable::tx_index::DurableTransactionIndex;
use crate::hrv::HistoryRetentionViolation as HRV;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The admitted class of one sandbox entry (spec §4.2). Classification drives
/// retention: only a proven historical V1 generation can ever be reclaimable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SandboxFileClass {
    /// The authoritative `commit.pointer`.
    CurrentPointer,
    /// The generation the pointer currently names.
    CurrentGeneration,
    /// A generation immediately below the head (still proven before reclaim).
    PreviousGeneration,
    /// An immutable generation not named by the pointer.
    HistoricalGeneration,
    /// A private temp snapshot from an interrupted commit.
    PendingTempSnapshot,
    /// A pointer candidate left in the temp directory.
    PointerCandidate,
    /// A generation not reachable/decodable through the current evidence.
    OrphanGeneration,
    /// The kernel writer lock object.
    LockObject,
    /// Persisted writer metadata inside the lock.
    WriterMetadata,
    /// The run owner marker (`p33.owner`).
    TestOwnerMarker,
    /// Crash-experiment marker/evidence (`p34.owner` and friends).
    CrashExperimentEvidence,
    /// A legacy V0 generation: readable, never reclaimable in P37.
    LegacyV0Generation,
    /// Anything that does not match a known class.
    UnknownEntry,
}

impl SandboxFileClass {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CurrentPointer => "CURRENT_POINTER",
            Self::CurrentGeneration => "CURRENT_GENERATION",
            Self::PreviousGeneration => "PREVIOUS_GENERATION",
            Self::HistoricalGeneration => "HISTORICAL_GENERATION",
            Self::PendingTempSnapshot => "PENDING_TEMP_SNAPSHOT",
            Self::PointerCandidate => "POINTER_CANDIDATE",
            Self::OrphanGeneration => "ORPHAN_GENERATION",
            Self::LockObject => "LOCK_OBJECT",
            Self::WriterMetadata => "WRITER_METADATA",
            Self::TestOwnerMarker => "TEST_OWNER_MARKER",
            Self::CrashExperimentEvidence => "CRASH_EXPERIMENT_EVIDENCE",
            Self::LegacyV0Generation => "LEGACY_V0_GENERATION",
            Self::UnknownEntry => "UNKNOWN_ENTRY",
        }
    }

    /// Whether this class is ever eligible for physical reclamation.
    #[must_use]
    pub const fn is_removable_class(self) -> bool {
        matches!(self, Self::PreviousGeneration | Self::HistoricalGeneration)
    }
}

/// One row of the P37 durable file reference inventory (spec §4.4, 13 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReferenceRecord {
    pub(crate) relative_path: String,
    pub(crate) file_class: SandboxFileClass,
    pub(crate) owner: String,
    pub(crate) store_identity: String,
    pub(crate) generation: Option<u64>,
    pub(crate) referenced_by: Vec<String>,
    pub(crate) current_pointer_status: String,
    pub(crate) transaction_history_dependency: String,
    pub(crate) receipt_dependency: String,
    pub(crate) recovery_dependency: String,
    pub(crate) safe_to_reclaim: bool,
    pub(crate) reason: String,
    pub(crate) evidence_level: String,
    pub(crate) test_reference: String,
}

impl FileReferenceRecord {
    /// Sandbox-relative path of the entry.
    #[must_use]
    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }
    /// Classified file class.
    #[must_use]
    pub const fn file_class(&self) -> SandboxFileClass {
        self.file_class
    }
    /// Owner identity observed via the run marker.
    #[must_use]
    pub fn owner(&self) -> &str {
        &self.owner
    }
    /// Store identity bound to the entry.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Parsed generation when the entry is generation-shaped.
    #[must_use]
    pub const fn generation(&self) -> Option<u64> {
        self.generation
    }
    /// Machine-readable referrers (pointer/head/reader/temp).
    #[must_use]
    pub fn referenced_by(&self) -> &[String] {
        &self.referenced_by
    }
    /// Whether the current pointer names this entry.
    #[must_use]
    pub fn current_pointer_status(&self) -> &str {
        &self.current_pointer_status
    }
    /// Transaction history dependency statement.
    #[must_use]
    pub fn transaction_history_dependency(&self) -> &str {
        &self.transaction_history_dependency
    }
    /// Receipt dependency statement.
    #[must_use]
    pub fn receipt_dependency(&self) -> &str {
        &self.receipt_dependency
    }
    /// Recovery dependency statement.
    #[must_use]
    pub fn recovery_dependency(&self) -> &str {
        &self.recovery_dependency
    }
    /// Whether the eligibility proof permits reclamation.
    #[must_use]
    pub const fn safe_to_reclaim(&self) -> bool {
        self.safe_to_reclaim
    }
    /// Machine-readable reason for the reclaim decision.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
    /// Evidence level of this inventory row.
    #[must_use]
    pub fn evidence_level(&self) -> &str {
        &self.evidence_level
    }
    /// Test reference annotation (set by test/gate producers).
    #[must_use]
    pub fn test_reference(&self) -> &str {
        &self.test_reference
    }
}

/// The complete read-only classification of one sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxFileInventory {
    pub(crate) root: PathBuf,
    pub(crate) store_identity: String,
    pub(crate) pointer_generation: Option<u64>,
    pub(crate) records: Vec<FileReferenceRecord>,
}

impl SandboxFileInventory {
    /// All inventory rows in sorted path order.
    #[must_use]
    pub fn records(&self) -> &[FileReferenceRecord] {
        &self.records
    }
    /// Generation the authoritative pointer currently names.
    #[must_use]
    pub const fn pointer_generation(&self) -> Option<u64> {
        self.pointer_generation
    }
    /// Rows proven safe to reclaim at inspection time.
    #[must_use]
    pub fn reclaimable_records(&self) -> Vec<&FileReferenceRecord> {
        self.records
            .iter()
            .filter(|row| row.safe_to_reclaim)
            .collect()
    }
    /// Rows classified as unknown; maintenance must never remove these.
    #[must_use]
    pub fn unknown_records(&self) -> Vec<&FileReferenceRecord> {
        self.records
            .iter()
            .filter(|row| row.file_class == SandboxFileClass::UnknownEntry)
            .collect()
    }
}

fn parse_generation_snapshot(name: &str) -> Option<u64> {
    name.strip_prefix("gen-")
        .and_then(|rest| rest.strip_suffix(".snap"))
        .and_then(|value| value.parse().ok())
}

fn parse_temp_generation(name: &str) -> Option<u64> {
    name.strip_prefix("gen-")
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .and_then(|value| value.parse().ok())
}

/// Parsed pointer content after store-identity validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PointerHead {
    pub(crate) generation: u64,
}

/// Reads and validates the authoritative pointer. `None` means no pointer is
/// present (fresh/non-committed sandbox); a malformed or foreign pointer is an
/// explicit HRV failure rather than a missing file.
pub(crate) fn read_validated_pointer(
    root: &Path,
    store_identity: &str,
) -> Result<Option<PointerHead>, HRV> {
    let pointer = root.join(POINTER_NAME);
    if !pointer.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&pointer).map_err(|_| HRV::ReclamationMissingCurrentPointer)?;
    let mut lines = raw.lines();
    let pointer_store = lines.next().unwrap_or_default();
    if pointer_store != store_identity {
        return Err(HRV::ReclamationForeignStoreIdentity);
    }
    let generation = lines
        .next()
        .and_then(|value| value.parse().ok())
        .ok_or(HRV::ReclamationForeignStoreIdentity)?;
    Ok(Some(PointerHead { generation }))
}

/// Decodes a V1 generation snapshot, rejecting V0 and damaged frames as
/// ineligible rather than treating them as absent.
pub(crate) fn load_v1_snapshot(
    root: &Path,
    generation: u64,
    store_identity: &str,
) -> Result<LocalDurableSnapshotV1, HRV> {
    let path = root.join(GEN_DIR).join(format!("gen-{generation}.snap"));
    ensure_within(root, &path).map_err(|_| HRV::ReclamationPathEscapesSandbox)?;
    let bytes = fs::read(&path).map_err(|_| HRV::ReclamationCurrentGenerationUnresolved)?;
    if !is_v1_snapshot(&bytes) {
        return Err(HRV::RetentionRootSetIncomplete);
    }
    LocalDurableSnapshotV1::decode(&bytes, store_identity)
        .map_err(|_| HRV::RetentionRootSetIncomplete)
}

/// The proven retention root: every path that must survive maintenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableRetentionRootSet {
    pub(crate) store_identity: String,
    pub(crate) pointer_generation: Option<u64>,
    pub(crate) retained_paths: BTreeSet<String>,
    pub(crate) reader_pinned_generations: BTreeSet<u64>,
    pub(crate) pending_temp_present: bool,
}

impl DurableRetentionRootSet {
    /// Whether a sandbox-relative path belongs to the retention root.
    #[must_use]
    pub fn retains(&self, relative_path: &str) -> bool {
        self.retained_paths.contains(relative_path)
    }
    /// Count of distinct retained paths.
    #[must_use]
    pub fn len(&self) -> usize {
        self.retained_paths.len()
    }
    /// Whether the root set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.retained_paths.is_empty()
    }
    /// Generations explicitly pinned by declared active readers.
    #[must_use]
    pub fn reader_pinned_generations(&self) -> &BTreeSet<u64> {
        &self.reader_pinned_generations
    }
    /// Whether an interrupted-commit temp candidate is present.
    #[must_use]
    pub const fn pending_temp_present(&self) -> bool {
        self.pending_temp_present
    }
    /// The authoritative pointer generation captured for this root set.
    #[must_use]
    pub const fn pointer_generation(&self) -> Option<u64> {
        self.pointer_generation
    }
}

/// Result of the ten-predicate reclamation eligibility proof (spec §5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReclamationEligibility {
    pub(crate) relative_path: String,
    pub(crate) generation: u64,
    pub(crate) eligible: bool,
    pub(crate) predicates: Vec<(String, bool)>,
    pub(crate) blocking_code: Option<HRV>,
    pub(crate) reason: String,
}

impl ReclamationEligibility {
    /// Sandbox-relative candidate path.
    #[must_use]
    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }
    /// Candidate generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    /// Whether every predicate passed.
    #[must_use]
    pub const fn eligible(&self) -> bool {
        self.eligible
    }
    /// `(predicate, passed)` pairs in evaluation order.
    #[must_use]
    pub fn predicates(&self) -> &[(String, bool)] {
        &self.predicates
    }
    /// HRV code that blocks reclamation, if any.
    #[must_use]
    pub const fn blocking_code(&self) -> Option<HRV> {
        self.blocking_code
    }
    /// Human/machine-readable blocking reason.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// A verified, bounded reclamation plan. The plan is only valid while the
/// disk head stays at `head_generation`; execution re-reads the pointer and
/// rejects a stale plan with HRV-011 before touching any file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedReclamationPlan {
    pub(crate) store_identity: String,
    pub(crate) head_generation: u64,
    pub(crate) head_index_digest: String,
    pub(crate) eligible_paths: Vec<String>,
    pub(crate) retained_path_count: usize,
    pub(crate) sequence: u64,
}

impl VerifiedReclamationPlan {
    /// Head generation the plan was built against.
    #[must_use]
    pub const fn head_generation(&self) -> u64 {
        self.head_generation
    }
    /// Index digest of the head snapshot at plan time.
    #[must_use]
    pub fn head_index_digest(&self) -> &str {
        &self.head_index_digest
    }
    /// Paths approved for removal, in sorted order.
    #[must_use]
    pub fn eligible_paths(&self) -> &[String] {
        &self.eligible_paths
    }
    /// Number of paths retained by the root set at plan time.
    #[must_use]
    pub const fn retained_path_count(&self) -> usize {
        self.retained_path_count
    }
    /// Monotonic maintenance sequence within one engine run.
    #[must_use]
    pub const fn sequence(&self) -> u64 {
        self.sequence
    }
}

/// Reader generations explicitly declared by the caller. There is no OS-level
/// reader registry, so an undeclared reader cannot be proven absent; callers
/// pin every generation an active reader may still open.
pub type ReaderPins = BTreeSet<u64>;

/// Inspects and classifies every sandbox entry without mutating anything.
///
/// # Errors
/// HRV codes for foreign/malformed pointers or sandbox containment failures.
pub fn inspect_inventory(
    root: &Path,
    store_identity: &str,
    owner_identity: &str,
) -> Result<SandboxFileInventory, HRV> {
    let canonical = fs::canonicalize(root).map_err(|_| HRV::ReclamationPathEscapesSandbox)?;
    let head = read_validated_pointer(&canonical, store_identity)?;
    let pointer_generation = head.map(|h| h.generation);
    let mut records = Vec::new();

    // Owner marker(s).
    let marker_path = canonical.join(OWNER_MARKER);
    if marker_path.exists() {
        let observed = fs::read_to_string(&marker_path).unwrap_or_default();
        records.push(FileReferenceRecord {
            relative_path: OWNER_MARKER.to_string(),
            file_class: SandboxFileClass::TestOwnerMarker,
            owner: observed.trim().to_string(),
            store_identity: store_identity.to_string(),
            generation: None,
            referenced_by: vec!["admission".to_string()],
            current_pointer_status: "NOT_APPLICABLE".to_string(),
            transaction_history_dependency: "NONE".to_string(),
            receipt_dependency: "NONE".to_string(),
            recovery_dependency: "OWNERSHIP_ADMISSION".to_string(),
            safe_to_reclaim: false,
            reason: "owner marker is admission evidence".to_string(),
            evidence_level: "MACHINE_OBSERVED".to_string(),
            test_reference: String::new(),
        });
    }

    // Lock object + writer metadata.
    let lock_path = canonical.join(crate::durable::crash::writer::WRITER_LOCK_NAME);
    if lock_path.exists() {
        records.push(FileReferenceRecord {
            relative_path: crate::durable::crash::writer::WRITER_LOCK_NAME.to_string(),
            file_class: SandboxFileClass::LockObject,
            owner: owner_identity.to_string(),
            store_identity: store_identity.to_string(),
            generation: None,
            referenced_by: vec!["kernel-writer-guard".to_string()],
            current_pointer_status: "NOT_APPLICABLE".to_string(),
            transaction_history_dependency: "NONE".to_string(),
            receipt_dependency: "NONE".to_string(),
            recovery_dependency: "WRITER_FENCING".to_string(),
            safe_to_reclaim: false,
            reason: "lock object coordinates the single writer".to_string(),
            evidence_level: "MACHINE_OBSERVED".to_string(),
            test_reference: String::new(),
        });
        records.push(FileReferenceRecord {
            relative_path: format!(
                "{}/writer-record",
                crate::durable::crash::writer::WRITER_LOCK_NAME
            ),
            file_class: SandboxFileClass::WriterMetadata,
            owner: owner_identity.to_string(),
            store_identity: store_identity.to_string(),
            generation: None,
            referenced_by: vec![crate::durable::crash::writer::WRITER_LOCK_NAME.to_string()],
            current_pointer_status: "NOT_APPLICABLE".to_string(),
            transaction_history_dependency: "NONE".to_string(),
            receipt_dependency: "NONE".to_string(),
            recovery_dependency: "EPOCH_FENCING".to_string(),
            safe_to_reclaim: false,
            reason: "writer metadata lives inside the lock object".to_string(),
            evidence_level: "MACHINE_OBSERVED".to_string(),
            test_reference: String::new(),
        });
    }

    // Pointer.
    let pointer_rel = POINTER_NAME.to_string();
    if canonical.join(POINTER_NAME).exists() {
        records.push(FileReferenceRecord {
            relative_path: pointer_rel.clone(),
            file_class: SandboxFileClass::CurrentPointer,
            owner: owner_identity.to_string(),
            store_identity: store_identity.to_string(),
            generation: pointer_generation,
            referenced_by: vec!["recovery-open".to_string()],
            current_pointer_status: "AUTHORITATIVE".to_string(),
            transaction_history_dependency: "NAMES_HEAD".to_string(),
            receipt_dependency: "NAMES_HEAD".to_string(),
            recovery_dependency: "REQUIRED".to_string(),
            safe_to_reclaim: false,
            reason: "the authoritative pointer is never reclaimable".to_string(),
            evidence_level: "MACHINE_OBSERVED".to_string(),
            test_reference: String::new(),
        });
    }

    // Generation directory.
    let gen_dir = canonical.join(GEN_DIR);
    if let Ok(entries) = fs::read_dir(&gen_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(generation) = parse_generation_snapshot(&name) else {
                records.push(unknown_record(&name, owner_identity, store_identity));
                continue;
            };
            let relative_path = format!("{GEN_DIR}/{name}");
            let path = gen_dir.join(&name);
            let Ok(bytes) = fs::read(&path) else {
                records.push(orphan_record(
                    &relative_path,
                    generation,
                    owner_identity,
                    store_identity,
                    "generation unreadable",
                ));
                continue;
            };
            let is_current = pointer_generation == Some(generation);
            let is_previous = pointer_generation == Some(generation + 1);
            if !is_v1_snapshot(&bytes) {
                // Legacy V0 or damaged frame: classify conservatively.
                let class = if is_current {
                    SandboxFileClass::CurrentGeneration
                } else {
                    SandboxFileClass::LegacyV0Generation
                };
                records.push(FileReferenceRecord {
                    relative_path,
                    file_class: class,
                    owner: owner_identity.to_string(),
                    store_identity: store_identity.to_string(),
                    generation: Some(generation),
                    referenced_by: if is_current {
                        vec![POINTER_NAME.to_string()]
                    } else {
                        Vec::new()
                    },
                    current_pointer_status: if is_current {
                        "AUTHORITATIVE".to_string()
                    } else {
                        "NOT_NAMED".to_string()
                    },
                    transaction_history_dependency: "V0_NO_INDEX_PROOF".to_string(),
                    receipt_dependency: "V0_UNPROVABLE".to_string(),
                    recovery_dependency: if is_current {
                        "REQUIRED".to_string()
                    } else {
                        "LEGACY_READ_ONLY".to_string()
                    },
                    safe_to_reclaim: false,
                    reason: "V0/damaged generation cannot prove V1 inheritance".to_string(),
                    evidence_level: "MACHINE_OBSERVED".to_string(),
                    test_reference: String::new(),
                });
                continue;
            }
            let class = if is_current {
                SandboxFileClass::CurrentGeneration
            } else if is_previous {
                SandboxFileClass::PreviousGeneration
            } else {
                SandboxFileClass::HistoricalGeneration
            };
            records.push(FileReferenceRecord {
                relative_path,
                file_class: class,
                owner: owner_identity.to_string(),
                store_identity: store_identity.to_string(),
                generation: Some(generation),
                referenced_by: if is_current {
                    vec![POINTER_NAME.to_string()]
                } else {
                    Vec::new()
                },
                current_pointer_status: if is_current {
                    "AUTHORITATIVE".to_string()
                } else {
                    "NOT_NAMED".to_string()
                },
                transaction_history_dependency: "CUMULATIVE_V1_INDEX".to_string(),
                receipt_dependency: "SUPERSEDED_BY_HEAD_IF_INHERITED".to_string(),
                recovery_dependency: if is_current {
                    "REQUIRED".to_string()
                } else {
                    "NOT_REQUIRED_WHEN_HEAD_SELF_CONTAINED".to_string()
                },
                // Eligibility is proven separately by evaluate_eligibility;
                // inspection never marks a row reclaimable on its own.
                safe_to_reclaim: false,
                reason: "eligibility requires the head inheritance proof".to_string(),
                evidence_level: "MACHINE_OBSERVED".to_string(),
                test_reference: String::new(),
            });
        }
    }

    // Temp directory: pending candidates always block reclamation.
    let tmp_dir = canonical.join(TMP_DIR);
    if let Ok(entries) = fs::read_dir(&tmp_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let relative_path = format!("{TMP_DIR}/{name}");
            let class = if name == POINTER_NAME {
                SandboxFileClass::PointerCandidate
            } else if parse_temp_generation(&name).is_some() {
                SandboxFileClass::PendingTempSnapshot
            } else {
                SandboxFileClass::UnknownEntry
            };
            records.push(FileReferenceRecord {
                relative_path,
                file_class: class,
                owner: owner_identity.to_string(),
                store_identity: store_identity.to_string(),
                generation: parse_temp_generation(&name),
                referenced_by: vec!["interrupted-commit".to_string()],
                current_pointer_status: "NOT_PUBLISHED".to_string(),
                transaction_history_dependency: "UNKNOWN_PENDING".to_string(),
                receipt_dependency: "NONE".to_string(),
                recovery_dependency: "OUTCOME_UNKNOWN_PRESERVE".to_string(),
                safe_to_reclaim: false,
                reason: "interrupted-commit candidate is preserved".to_string(),
                evidence_level: "MACHINE_OBSERVED".to_string(),
                test_reference: String::new(),
            });
        }
    }

    records.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(SandboxFileInventory {
        root: canonical,
        store_identity: store_identity.to_string(),
        pointer_generation,
        records,
    })
}

fn unknown_record(name: &str, owner: &str, store: &str) -> FileReferenceRecord {
    FileReferenceRecord {
        relative_path: format!("{GEN_DIR}/{name}"),
        file_class: SandboxFileClass::UnknownEntry,
        owner: owner.to_string(),
        store_identity: store.to_string(),
        generation: None,
        referenced_by: Vec::new(),
        current_pointer_status: "UNKNOWN".to_string(),
        transaction_history_dependency: "UNKNOWN".to_string(),
        receipt_dependency: "UNKNOWN".to_string(),
        recovery_dependency: "PRESERVED_UNKNOWN_OWNERSHIP".to_string(),
        safe_to_reclaim: false,
        reason: "unknown entry is never reclaimed (HRV-001/013)".to_string(),
        evidence_level: "MACHINE_OBSERVED".to_string(),
        test_reference: String::new(),
    }
}

fn orphan_record(
    relative_path: &str,
    generation: u64,
    owner: &str,
    store: &str,
    detail: &str,
) -> FileReferenceRecord {
    FileReferenceRecord {
        relative_path: relative_path.to_string(),
        file_class: SandboxFileClass::OrphanGeneration,
        owner: owner.to_string(),
        store_identity: store.to_string(),
        generation: Some(generation),
        referenced_by: Vec::new(),
        current_pointer_status: "UNRESOLVABLE".to_string(),
        transaction_history_dependency: "UNRESOLVABLE".to_string(),
        receipt_dependency: "UNRESOLVABLE".to_string(),
        recovery_dependency: "PRESERVED".to_string(),
        safe_to_reclaim: false,
        reason: format!("orphan preserved: {detail}"),
        evidence_level: "MACHINE_OBSERVED".to_string(),
        test_reference: String::new(),
    }
}

/// Builds the retention root set from an inventory plus explicit reader pins.
/// The root set always contains the pointer, head generation, lock and owner
/// metadata, every unknown/pending/legacy entry and every reader-pinned file.
#[must_use]
pub fn build_retention_root_set(
    inventory: &SandboxFileInventory,
    reader_pins: &ReaderPins,
) -> DurableRetentionRootSet {
    let mut retained = BTreeSet::new();
    let mut pending = false;
    for row in &inventory.records {
        let retain = match row.file_class {
            SandboxFileClass::PreviousGeneration | SandboxFileClass::HistoricalGeneration => {
                row.generation.is_some_and(|g| reader_pins.contains(&g))
            }
            _ => true,
        };
        if retain {
            retained.insert(row.relative_path.clone());
        }
        if matches!(
            row.file_class,
            SandboxFileClass::PendingTempSnapshot | SandboxFileClass::PointerCandidate
        ) {
            pending = true;
        }
    }
    DurableRetentionRootSet {
        store_identity: inventory.store_identity.clone(),
        pointer_generation: inventory.pointer_generation,
        retained_paths: retained,
        reader_pinned_generations: reader_pins.clone(),
        pending_temp_present: pending,
    }
}

/// Proof that the head index already inherits every fact of a historical
/// snapshot's index: same transaction identity, same receipt identity, and no
/// fewer protected facts. This is the machine-checkable form of INV-P37-01.
fn head_inherits_historical_index(
    head: &LocalDurableSnapshotV1,
    historical: &LocalDurableSnapshotV1,
) -> bool {
    for entry in historical.index.iter_entries() {
        let Some(head_entry) = head.index.entry(entry.transaction_identity()) else {
            return false;
        };
        if head_entry.receipt_identity() != entry.receipt_identity()
            || head_entry.material_digest_hex() != entry.material_digest_hex()
        {
            return false;
        }
        // The head must retain at least the record/permit/operation facts.
        for record in entry.record_identities() {
            if !head_entry.record_identities().contains(record) {
                return false;
            }
        }
        for permit in entry.permit_identities() {
            if !head_entry.permit_identities().contains(permit) {
                return false;
            }
        }
        for operation in entry.operation_identities() {
            if !head_entry.operation_identities().contains(operation) {
                return false;
            }
        }
    }
    true
}

/// Evaluates the ten spec §5.3 predicates for one candidate generation against
/// the current head and retention root. The result carries every predicate
/// outcome so the gate can prove no check was skipped.
///
/// # Errors
/// HRV when the head itself cannot be validated (no safe plan can exist).
pub fn evaluate_eligibility(
    root: &Path,
    store_identity: &str,
    owner_identity: &str,
    candidate_generation: u64,
    reader_pins: &ReaderPins,
    root_set: &DurableRetentionRootSet,
) -> Result<ReclamationEligibility, HRV> {
    let relative_path = format!("{GEN_DIR}/gen-{candidate_generation}.snap");
    let mut predicates: Vec<(String, bool)> = Vec::new();
    let mut block = None;

    let mark = |predicates: &mut Vec<(String, bool)>, name: &str, ok: bool| {
        predicates.push((name.to_string(), ok));
    };

    // Predicate 1: known store identity (marker + candidate decode).
    let marker_ok = fs::read_to_string(root.join(OWNER_MARKER))
        .is_ok_and(|owner| owner.trim() == owner_identity);
    mark(&mut predicates, "known_store_identity", marker_ok);
    if !marker_ok && block.is_none() {
        block = Some(HRV::ReclamationForeignOwnerMarker);
    }

    // Predicate 4: current disk head verified before anything else.
    let head_generation = root_set.pointer_generation;
    let head = match head_generation {
        Some(head_gen) => load_v1_snapshot(root, head_gen, store_identity).ok(),
        None => None,
    };
    let head_ok = head.is_some();
    mark(&mut predicates, "current_disk_head_verified", head_ok);
    if !head_ok && block.is_none() {
        block = Some(HRV::ReclamationCurrentGenerationUnresolved);
    }

    // Predicate 5: not the current generation.
    let not_current = head_generation != Some(candidate_generation);
    mark(&mut predicates, "not_current_generation", not_current);
    if !not_current && block.is_none() {
        block = Some(HRV::CurrentGenerationReclamationRejected);
    }

    // Predicate 6: not reader pinned.
    let not_pinned = !reader_pins.contains(&candidate_generation);
    mark(
        &mut predicates,
        "not_referenced_by_active_reader",
        not_pinned,
    );
    if !not_pinned && block.is_none() {
        block = Some(HRV::ReaderPinnedGenerationReclamationRejected);
    }

    // Candidate must exist and decode as V1.
    let candidate = load_v1_snapshot(root, candidate_generation, store_identity).ok();
    let known_ownership = candidate.is_some() && marker_ok;
    mark(&mut predicates, "known_file_ownership", known_ownership);
    if !known_ownership && block.is_none() {
        block = Some(HRV::UnknownOwnerGenerationReclamationRejected);
    }

    // Predicate 7: not required for recovery. The head is self-contained when
    // it decodes and its index cross-validates its payload.
    let head_self_contained = head.as_ref().is_some_and(|snapshot| {
        snapshot
            .index
            .verify_against_payload(
                &snapshot.payload,
                snapshot.generation,
                snapshot.state_revision,
            )
            .is_empty()
    });
    mark(
        &mut predicates,
        "not_required_for_recovery",
        head_self_contained,
    );
    if !head_self_contained && block.is_none() {
        block = Some(HRV::RecoveryEvidenceGenerationReclamationRejected);
    }

    // Predicate 8: logical transaction history preserved via inheritance.
    let inherited = match (&head, &candidate) {
        (Some(head), Some(candidate)) => head_inherits_historical_index(head, candidate),
        _ => false,
    };
    mark(
        &mut predicates,
        "logical_transaction_history_preserved",
        inherited,
    );
    if !inherited && block.is_none() {
        block = Some(HRV::TransactionTombstoneForgotten);
    }

    // Predicate 9: no unknown pending transaction dependency.
    let no_pending = !root_set.pending_temp_present();
    mark(
        &mut predicates,
        "no_unknown_pending_transaction_dependency",
        no_pending,
    );
    if !no_pending && block.is_none() {
        block = Some(HRV::PendingTransactionDependencyRejected);
    }

    // Predicate 10: no foreign run ownership.
    let same_run = candidate
        .as_ref()
        .is_some_and(|snapshot| snapshot.store_identity == store_identity);
    mark(&mut predicates, "no_foreign_run_ownership", same_run);
    if !same_run && block.is_none() {
        block = Some(HRV::ReclamationForeignStoreIdentity);
    }

    // Root-set containment is the final structural guard.
    let outside_root = root_set.retains(&relative_path);
    mark(&mut predicates, "outside_retention_root_set", !outside_root);
    if outside_root && block.is_none() {
        block = Some(HRV::RetentionRootSetIncomplete);
    }

    let eligible = block.is_none() && predicates.iter().all(|(_, ok)| *ok);
    let reason = match block {
        Some(code) => format!("blocked_by_{}", code.code()),
        None => "all_ten_eligibility_predicates_passed".to_string(),
    };
    Ok(ReclamationEligibility {
        relative_path,
        generation: candidate_generation,
        eligible,
        predicates,
        blocking_code: block,
        reason,
    })
}

/// Index digest accessor reused by the planning layer.
pub(crate) fn index_digest(index: &DurableTransactionIndex) -> String {
    index.integrity_digest_hex()
}
