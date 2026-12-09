//! P41 atomic genesis publication, deterministic fault injection and the ACK
//! boundary (AF-PHASE-P41-EXECUTION@1 §7, §10).
//!
//! The first authoritative state is published through the *same* temp-file →
//! sync → generation rename → dir-sync → pointer candidate → sync → second
//! disk-head read → pointer rename → root dir-sync sequence proven in P33/P36;
//! genesis introduces no second commit algorithm. Store identity, genesis
//! identity, owner/epoch, the initial empty snapshot, the empty but valid
//! transaction index and the commit pointer are bound into one generation-1 V1
//! snapshot, so there is no window where initialization success is returned
//! before the identity material is durable (INV-P41-04).
//!
//! A success genesis ACK is returned only after every required sync. The 20
//! [`GenesisFaultPoint`] barriers are deterministic, modeled failures injected
//! through a test handle — never real power loss — and each leaves an
//! observable partial state that recovery classifies rather than rebuilds.

use super::GenesisError;
use super::admission::{
    GenesisAdmission, GenesisMaterialObservation, OwnerMarkerObservation, inspect_materials,
};
use super::identity::{
    GENESIS_GENERATION, GenesisIdentity, GenesisRequest, GenesisRequestIdentity,
};
use super::lock::GenesisLockGuard;
use crate::consumption::PermitConsumptionLedger;
use crate::durable::snapshot::MAX_SNAPSHOT_BYTES;
use crate::durable::snapshot_v1::LocalDurableSnapshotV1;
use crate::durable::store::{
    GEN_DIR, MAX_SANDBOX_BYTES, OWNER_MARKER, POINTER_NAME, TMP_DIR, ensure_within,
    payload_for_state, sync_dir,
};
use crate::durable::tx_index::DurableTransactionIndex;
use crate::gnv::GenesisNamespaceViolation as GNV;
use crate::integrity::frame_hash;
use crate::protected_transaction::ProtectedAppendState;
use crate::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Ordered ACK stages for a genesis publication (§7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenesisAckStage {
    /// The private candidate was prepared.
    CandidatePrepared,
    /// The initial generation file was published and synced.
    GenerationPublished,
    /// The commit pointer was published.
    PointerPublished,
    /// Every required file and directory sync completed.
    RequiredSyncCompleted,
    /// The success genesis ACK returned after the required syncs.
    AckReturned,
    /// Publication reached durable storage but the ACK outcome is unknown.
    AckUnknown,
}

impl GenesisAckStage {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CandidatePrepared => "GENESIS_CANDIDATE_PREPARED",
            Self::GenerationPublished => "GENESIS_GENERATION_PUBLISHED",
            Self::PointerPublished => "GENESIS_POINTER_PUBLISHED",
            Self::RequiredSyncCompleted => "GENESIS_REQUIRED_SYNC_COMPLETED",
            Self::AckReturned => "GENESIS_ACK_RETURNED",
            Self::AckUnknown => "GENESIS_ACK_UNKNOWN",
        }
    }
}

/// The 20 deterministic genesis fault barriers (§10). Each is a modeled,
/// test-injected failure with a stable diagnostic; none simulates power loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenesisFaultPoint {
    /// 1. Before sandbox admission.
    BeforeSandboxAdmission,
    /// 2. After sandbox admission.
    AfterSandboxAdmission,
    /// 3. Before lock object creation.
    BeforeLockObjectCreation,
    /// 4. After lock object creation.
    AfterLockObjectCreation,
    /// 5. Before kernel lock acquisition.
    BeforeKernelLockAcquisition,
    /// 6. After kernel lock acquisition.
    AfterKernelLockAcquisition,
    /// 7. Before owner identity binding.
    BeforeOwnerIdentityBinding,
    /// 8. After owner identity binding.
    AfterOwnerIdentityBinding,
    /// 9. Before genesis candidate encoding.
    BeforeGenesisCandidateEncoding,
    /// 10. After genesis candidate encoding.
    AfterGenesisCandidateEncoding,
    /// 11. Before temporary file write.
    BeforeTemporaryFileWrite,
    /// 12. During temporary file write.
    DuringTemporaryFileWrite,
    /// 13. Before file sync.
    BeforeFileSync,
    /// 14. File sync failure.
    FileSyncFailure,
    /// 15. Before generation publication.
    BeforeGenerationPublication,
    /// 16. After generation publication.
    AfterGenerationPublication,
    /// 17. Before pointer publication.
    BeforePointerPublication,
    /// 18. After pointer publication.
    AfterPointerPublication,
    /// 19. Before final directory sync.
    BeforeFinalDirectorySync,
    /// 20. After sync, before genesis ACK.
    AfterSyncBeforeGenesisAck,
}

impl GenesisFaultPoint {
    /// Every fault barrier in protocol order.
    pub const ALL: [Self; 20] = [
        Self::BeforeSandboxAdmission,
        Self::AfterSandboxAdmission,
        Self::BeforeLockObjectCreation,
        Self::AfterLockObjectCreation,
        Self::BeforeKernelLockAcquisition,
        Self::AfterKernelLockAcquisition,
        Self::BeforeOwnerIdentityBinding,
        Self::AfterOwnerIdentityBinding,
        Self::BeforeGenesisCandidateEncoding,
        Self::AfterGenesisCandidateEncoding,
        Self::BeforeTemporaryFileWrite,
        Self::DuringTemporaryFileWrite,
        Self::BeforeFileSync,
        Self::FileSyncFailure,
        Self::AfterSyncBeforeGenesisAck,
        Self::BeforeGenerationPublication,
        Self::AfterGenerationPublication,
        Self::BeforePointerPublication,
        Self::AfterPointerPublication,
        Self::BeforeFinalDirectorySync,
    ];

    /// The deterministic diagnostic injected at this barrier.
    #[must_use]
    pub const fn injected_code(self) -> GNV {
        match self {
            Self::BeforeSandboxAdmission => GNV::SandboxAdmissionNotApproved,
            Self::AfterSandboxAdmission => GNV::FreshNamespaceAdmissionRequired,
            Self::BeforeLockObjectCreation => GNV::LockObjectCreateNewRequired,
            Self::AfterLockObjectCreation => GNV::LockObjectAlreadyExists,
            Self::BeforeKernelLockAcquisition => GNV::LockAvailableNotSafeToInitialize,
            Self::AfterKernelLockAcquisition => GNV::LockObjectMissingForRecovery,
            Self::BeforeOwnerIdentityBinding => GNV::OwnerMarkerNotAuthority,
            Self::AfterOwnerIdentityBinding => GNV::ForeignOwnerMarkerRejected,
            Self::BeforeGenesisCandidateEncoding => GNV::GenesisCandidateIncomplete,
            Self::AfterGenesisCandidateEncoding => GNV::GenesisSnapshotEncodeFailed,
            Self::BeforeTemporaryFileWrite | Self::DuringTemporaryFileWrite => {
                GNV::GenesisCandidateWriteFailed
            }
            Self::BeforeFileSync | Self::FileSyncFailure => GNV::GenesisFileSyncFailed,
            Self::BeforeGenerationPublication | Self::AfterGenerationPublication => {
                GNV::GenerationPublicationFailed
            }
            Self::BeforePointerPublication | Self::AfterPointerPublication => {
                GNV::PointerPublicationFailed
            }
            Self::BeforeFinalDirectorySync => GNV::FinalDirectorySyncFailed,
            Self::AfterSyncBeforeGenesisAck => GNV::GenesisAckBeforeSyncRejected,
        }
    }

    /// Stable barrier token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeSandboxAdmission => "BEFORE_SANDBOX_ADMISSION",
            Self::AfterSandboxAdmission => "AFTER_SANDBOX_ADMISSION",
            Self::BeforeLockObjectCreation => "BEFORE_LOCK_OBJECT_CREATION",
            Self::AfterLockObjectCreation => "AFTER_LOCK_OBJECT_CREATION",
            Self::BeforeKernelLockAcquisition => "BEFORE_KERNEL_LOCK_ACQUISITION",
            Self::AfterKernelLockAcquisition => "AFTER_KERNEL_LOCK_ACQUISITION",
            Self::BeforeOwnerIdentityBinding => "BEFORE_OWNER_IDENTITY_BINDING",
            Self::AfterOwnerIdentityBinding => "AFTER_OWNER_IDENTITY_BINDING",
            Self::BeforeGenesisCandidateEncoding => "BEFORE_GENESIS_CANDIDATE_ENCODING",
            Self::AfterGenesisCandidateEncoding => "AFTER_GENESIS_CANDIDATE_ENCODING",
            Self::BeforeTemporaryFileWrite => "BEFORE_TEMPORARY_FILE_WRITE",
            Self::DuringTemporaryFileWrite => "DURING_TEMPORARY_FILE_WRITE",
            Self::BeforeFileSync => "BEFORE_FILE_SYNC",
            Self::FileSyncFailure => "FILE_SYNC_FAILURE",
            Self::BeforeGenerationPublication => "BEFORE_GENERATION_PUBLICATION",
            Self::AfterGenerationPublication => "AFTER_GENERATION_PUBLICATION",
            Self::BeforePointerPublication => "BEFORE_POINTER_PUBLICATION",
            Self::AfterPointerPublication => "AFTER_POINTER_PUBLICATION",
            Self::BeforeFinalDirectorySync => "BEFORE_FINAL_DIRECTORY_SYNC",
            Self::AfterSyncBeforeGenesisAck => "AFTER_SYNC_BEFORE_GENESIS_ACK",
        }
    }
}

/// The receipt of one completed, fully synced local genesis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalGenesisReceipt {
    store_identity: String,
    genesis_identity: String,
    request_identity: String,
    owner_identity: String,
    initial_epoch: u64,
    generation: u64,
    state_revision: u64,
    lock_device: u64,
    lock_inode: u64,
    snapshot_digest_hex: String,
    ack_stage: &'static str,
    evidence_level: &'static str,
}

impl LocalGenesisReceipt {
    /// Bound store identity.
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    /// Deterministic genesis identity.
    #[must_use]
    pub fn genesis_identity(&self) -> &str {
        &self.genesis_identity
    }
    /// Deterministic genesis request identity.
    #[must_use]
    pub fn request_identity(&self) -> &str {
        &self.request_identity
    }
    /// Bound owner.
    #[must_use]
    pub fn owner_identity(&self) -> &str {
        &self.owner_identity
    }
    /// Initial writer epoch.
    #[must_use]
    pub const fn initial_epoch(&self) -> u64 {
        self.initial_epoch
    }
    /// Published generation (always 1 for genesis).
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    /// Published state revision (always 1 for genesis).
    #[must_use]
    pub const fn state_revision(&self) -> u64 {
        self.state_revision
    }
    /// Lock object device id.
    #[must_use]
    pub const fn lock_device(&self) -> u64 {
        self.lock_device
    }
    /// Lock object inode.
    #[must_use]
    pub const fn lock_inode(&self) -> u64 {
        self.lock_inode
    }
    /// Content digest of the generation-1 snapshot (non-HashV1).
    #[must_use]
    pub fn snapshot_digest_hex(&self) -> &str {
        &self.snapshot_digest_hex
    }
    /// ACK stage reached.
    #[must_use]
    pub fn ack_stage(&self) -> &str {
        self.ack_stage
    }
    /// Evidence level of the observation.
    #[must_use]
    pub fn evidence_level(&self) -> &str {
        self.evidence_level
    }

    /// Crate-internal constructor for a receipt reconstructed from an existing
    /// generation-1 snapshot during idempotent replay. The ACK stage records
    /// that the original publication, not this replay, returned the ACK.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn recovered(
        request: &GenesisRequest,
        genesis_identity: String,
        request_identity: String,
        generation: u64,
        state_revision: u64,
        lock_device: u64,
        lock_inode: u64,
        snapshot_digest_hex: String,
    ) -> Self {
        Self {
            store_identity: request.store_identity.clone(),
            genesis_identity,
            request_identity,
            owner_identity: request.owner_identity.clone(),
            initial_epoch: request.initial_epoch,
            generation,
            state_revision,
            lock_device,
            lock_inode,
            snapshot_digest_hex,
            ack_stage: GenesisAckStage::RequiredSyncCompleted.as_str(),
            evidence_level: "LOCAL_GENESIS_REPLAY_VERIFIED",
        }
    }
}

/// The result of a full initialization attempt with optional fault injection,
/// carrying both the terminal result and the observable after-state.
#[derive(Debug)]
pub struct GenesisInitializationOutcome {
    /// The fault injected, if any.
    pub fault: Option<GenesisFaultPoint>,
    /// The last barrier reached.
    pub reached_phase: String,
    /// The receipt on success or the fail-closed diagnostic.
    pub result: Result<LocalGenesisReceipt, GenesisError>,
    /// Lock-free observation of the namespace after the attempt.
    pub after: GenesisMaterialObservation,
    /// Lock object inode when one exists.
    pub lock_inode: Option<u64>,
    /// Evidence level of the run.
    pub evidence_level: String,
}

fn empty_genesis_state() -> ProtectedAppendState {
    let key = AuditStreamKey::new(
        "boundary-p41-genesis",
        "genesis-empty-state",
        "retain-standard",
    )
    .expect("valid genesis stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// Publishes the coherent generation-1 genesis transaction under the held
/// lock, bracketing fault barriers 7..=20. Reuses the P33/P36 commit sequence.
///
/// # Errors
/// The injected [`GenesisFaultPoint`] code, or a containment/budget GNV/DLV.
#[allow(clippy::too_many_lines)]
pub(crate) fn publish_locked(
    guard: &GenesisLockGuard,
    canonical: &Path,
    request: &GenesisRequest,
    request_identity: &GenesisRequestIdentity,
    genesis_identity: &GenesisIdentity,
    fault: Option<GenesisFaultPoint>,
) -> Result<LocalGenesisReceipt, GenesisError> {
    let hit = |point: GenesisFaultPoint| -> Result<(), GenesisError> {
        if fault == Some(point) {
            Err(point.injected_code().into())
        } else {
            Ok(())
        }
    };

    guard.revalidate_identity()?;

    // 7-8. Owner identity binding under the exclusive lock. A missing marker is
    // created only here, as part of the authorized genesis, never silently.
    hit(GenesisFaultPoint::BeforeOwnerIdentityBinding)?;
    let marker = canonical.join(OWNER_MARKER);
    ensure_within(canonical, &marker)?;
    if !marker.exists() {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&marker)
            .map_err(|_| GNV::OwnerMarkerNotAuthority)?;
        file.write_all(request.owner_identity.as_bytes())
            .map_err(|_| GNV::OwnerMarkerNotAuthority)?;
        file.sync_all().map_err(|_| GNV::OwnerMarkerNotAuthority)?;
    }
    hit(GenesisFaultPoint::AfterOwnerIdentityBinding)?;

    // 9-10. Build and encode the coherent generation-1 V1 snapshot.
    hit(GenesisFaultPoint::BeforeGenesisCandidateEncoding)?;
    let state = empty_genesis_state();
    let payload = payload_for_state(&state);
    let index = DurableTransactionIndex::new();
    let snapshot = LocalDurableSnapshotV1::new(
        request.store_identity.clone(),
        GENESIS_GENERATION,
        request.owner_identity.clone(),
        request.initial_epoch,
        request_identity.as_hex().to_string(),
        GENESIS_GENERATION,
        None,
        payload,
        index,
    );
    let bytes = snapshot
        .encode()
        .map_err(|_| GNV::GenesisSnapshotEncodeFailed)?;
    let byte_len = bytes.len() as u64;
    if byte_len > MAX_SNAPSHOT_BYTES as u64 {
        return Err(GNV::SnapshotSizeBudgetExceeded.into());
    }
    if byte_len > MAX_SANDBOX_BYTES {
        return Err(GNV::SandboxByteBudgetExceeded.into());
    }
    hit(GenesisFaultPoint::AfterGenesisCandidateEncoding)?;

    let tmp_dir = canonical.join(TMP_DIR);
    let gen_dir = canonical.join(GEN_DIR);
    ensure_within(canonical, &tmp_dir)?;
    ensure_within(canonical, &gen_dir)?;
    fs::create_dir_all(&tmp_dir).map_err(|_| GNV::GenesisCandidateWriteFailed)?;
    fs::create_dir_all(&gen_dir).map_err(|_| GNV::GenerationPublicationFailed)?;

    // 11-14. Private candidate write and sync.
    hit(GenesisFaultPoint::BeforeTemporaryFileWrite)?;
    let tmp_path = tmp_dir.join(format!("gen-{GENESIS_GENERATION}.tmp"));
    ensure_within(canonical, &tmp_path)?;
    {
        let mut file = fs::File::create(&tmp_path).map_err(|_| GNV::GenesisCandidateWriteFailed)?;
        hit(GenesisFaultPoint::DuringTemporaryFileWrite)?;
        file.write_all(&bytes)
            .map_err(|_| GNV::GenesisCandidateWriteFailed)?;
        hit(GenesisFaultPoint::BeforeFileSync)?;
        hit(GenesisFaultPoint::FileSyncFailure)?;
        file.sync_all().map_err(|_| GNV::GenesisFileSyncFailed)?;
    }

    // 15-16. Generation publication and directory sync.
    hit(GenesisFaultPoint::BeforeGenerationPublication)?;
    let gen_path = gen_dir.join(format!("gen-{GENESIS_GENERATION}.snap"));
    ensure_within(canonical, &gen_path)?;
    if gen_path.exists() {
        return Err(GNV::LockObjectOverwriteRejected.into());
    }
    fs::rename(&tmp_path, &gen_path).map_err(|_| GNV::GenerationPublicationFailed)?;
    sync_dir(&gen_dir).map_err(|_| GNV::GenerationPublicationFailed)?;
    hit(GenesisFaultPoint::AfterGenerationPublication)?;

    // Pointer candidate write and sync.
    let pointer_tmp = tmp_dir.join(POINTER_NAME);
    let pointer_final = canonical.join(POINTER_NAME);
    ensure_within(canonical, &pointer_tmp)?;
    ensure_within(canonical, &pointer_final)?;
    let pointer_bytes = format!("{}\n{GENESIS_GENERATION}\n", request.store_identity);
    fs::write(&pointer_tmp, pointer_bytes.as_bytes()).map_err(|_| GNV::PointerPublicationFailed)?;
    fs::File::open(&pointer_tmp)
        .and_then(|file| file.sync_all())
        .map_err(|_| GNV::PointerPublicationFailed)?;

    // 17-18. Second authoritative disk-head read + lock revalidation, then the
    // atomic pointer publication. A fresh genesis must still see no head.
    hit(GenesisFaultPoint::BeforePointerPublication)?;
    let current = crate::durable::tx_store::read_pointer(canonical, &request.store_identity)
        .map_err(|_| GNV::PointerPublicationFailed)?;
    if current.is_some() {
        return Err(GNV::ConcurrentInitializerExcluded.into());
    }
    guard.revalidate_identity()?;
    fs::rename(&pointer_tmp, &pointer_final).map_err(|_| GNV::PointerPublicationFailed)?;
    hit(GenesisFaultPoint::AfterPointerPublication)?;

    // 19. Final root directory sync.
    hit(GenesisFaultPoint::BeforeFinalDirectorySync)?;
    sync_dir(canonical).map_err(|_| GNV::FinalDirectorySyncFailed)?;

    // 20. All durable work is complete before any success ACK. An injected
    // fault here models ACK uncertainty: the data stays durable, the ACK does
    // not return, and recovery must not read it as "never initialized".
    hit(GenesisFaultPoint::AfterSyncBeforeGenesisAck)?;

    let snapshot_digest_hex = frame_hash("p41.genesis-snapshot/1-draft", &bytes)
        .as_hex()
        .to_string();
    Ok(LocalGenesisReceipt {
        store_identity: request.store_identity.clone(),
        genesis_identity: genesis_identity.as_hex().to_string(),
        request_identity: request_identity.as_hex().to_string(),
        owner_identity: request.owner_identity.clone(),
        initial_epoch: request.initial_epoch,
        generation: GENESIS_GENERATION,
        state_revision: GENESIS_GENERATION,
        lock_device: guard.identity().device(),
        lock_inode: guard.identity().inode(),
        snapshot_digest_hex,
        ack_stage: GenesisAckStage::AckReturned.as_str(),
        evidence_level: "LOCAL_GENESIS_PUBLICATION_OBSERVED",
    })
}

impl GenesisAdmission {
    /// Publishes the genesis transaction through this sealed admission. The
    /// admission's exclusive lock protects the whole publication; on success
    /// the lock object is retained and the advisory lock released.
    ///
    /// # Errors
    /// Any fail-closed [`GenesisError`] from the publication sequence.
    pub fn publish(
        self,
        fault: Option<GenesisFaultPoint>,
    ) -> Result<LocalGenesisReceipt, GenesisError> {
        let canonical = self.fresh().canonical_root().to_path_buf();
        let request_identity = self.request_identity().clone();
        let genesis_identity = self.genesis_identity().clone();
        let request = self.request().clone();
        let guard = self.into_guard();
        let receipt = publish_locked(
            &guard,
            &canonical,
            &request,
            &request_identity,
            &genesis_identity,
            fault,
        )?;
        // Retain the lock object on disk; release only the advisory flock.
        guard.release()?;
        Ok(receipt)
    }
}

/// Runs the complete admission → lock → publication sequence with one optional
/// deterministic fault, returning the terminal result and the observable
/// after-state. Faults 1..=6 bracket admission and lock creation; 7..=20 are
/// handled inside [`publish_locked`].
///
/// # Errors
/// The outcome carries the error; this function itself only fails on
/// containment problems that prevent even the after-state observation.
pub fn initialize_store_genesis(
    root: &Path,
    request: &GenesisRequest,
    writer_record: crate::durable::crash::writer::WriterLockRecord,
    fault: Option<GenesisFaultPoint>,
) -> GenesisInitializationOutcome {
    let observe = |lock_inode: Option<u64>,
                   reached: &str,
                   result: Result<LocalGenesisReceipt, GenesisError>,
                   evidence: &str| GenesisInitializationOutcome {
        fault,
        reached_phase: reached.to_string(),
        result,
        after: inspect_materials(root, &request.owner_identity)
            .unwrap_or_else(|_| unavailable_observation()),
        lock_inode,
        evidence_level: evidence.to_string(),
    };

    let hit = |point: GenesisFaultPoint| fault == Some(point);

    // 1-2. Sandbox admission.
    if hit(GenesisFaultPoint::BeforeSandboxAdmission) {
        return observe(
            None,
            GenesisFaultPoint::BeforeSandboxAdmission.as_str(),
            Err(GNV::SandboxAdmissionNotApproved.into()),
            "STRUCTURAL_VERIFIED",
        );
    }
    request.validate().ok();
    let canonical = match std::fs::canonicalize(root) {
        Ok(path) if path.is_dir() => path,
        _ => {
            return observe(
                None,
                "ADMISSION_REJECTED",
                Err(GNV::SandboxAdmissionNotApproved.into()),
                "STRUCTURAL_VERIFIED",
            );
        }
    };
    let before = match inspect_materials(&canonical, &request.owner_identity) {
        Ok(observation) => observation,
        Err(error) => {
            return observe(
                None,
                "ADMISSION_REJECTED",
                Err(error),
                "STRUCTURAL_VERIFIED",
            );
        }
    };
    if hit(GenesisFaultPoint::AfterSandboxAdmission) {
        return observe(
            None,
            GenesisFaultPoint::AfterSandboxAdmission.as_str(),
            Err(GNV::FreshNamespaceAdmissionRequired.into()),
            "IN_MEMORY_RUNTIME_VERIFIED",
        );
    }
    if !before.unknown_entries.is_empty() {
        return observe(
            before.lock_inode,
            "UNKNOWN_MATERIAL",
            Err(GNV::UnknownDurableMaterialPresent.into()),
            "IN_MEMORY_RUNTIME_VERIFIED",
        );
    }
    let conflict = match super::admission::classify_conflict(&before, request) {
        Ok(verdict) => verdict,
        Err(error) => return observe(None, "CONFLICT", Err(error), "IN_MEMORY_RUNTIME_VERIFIED"),
    };
    if conflict != super::identity::GenesisConflictVerdict::NoConflictFresh {
        return observe(
            before.lock_inode,
            "NOT_FRESH",
            Err(GNV::PartialGenesisNotFresh.into()),
            "IN_MEMORY_RUNTIME_VERIFIED",
        );
    }

    // 3-4. O_EXCL lock object creation.
    if hit(GenesisFaultPoint::BeforeLockObjectCreation) {
        return observe(
            None,
            GenesisFaultPoint::BeforeLockObjectCreation.as_str(),
            Err(GNV::LockObjectCreateNewRequired.into()),
            "LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED",
        );
    }
    let created = match GenesisLockGuard::create_object(&canonical, &writer_record) {
        Ok(parts) => parts,
        Err(error) => {
            return observe(
                None,
                "LOCK_CREATE_REJECTED",
                Err(error),
                "LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED",
            );
        }
    };
    if hit(GenesisFaultPoint::AfterLockObjectCreation) {
        return observe(
            Some(lock_inode_of(&created.1)),
            GenesisFaultPoint::AfterLockObjectCreation.as_str(),
            Err(GNV::LockObjectAlreadyExists.into()),
            "LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED",
        );
    }

    // 5-6. Kernel flock acquisition.
    if hit(GenesisFaultPoint::BeforeKernelLockAcquisition) {
        return observe(
            Some(lock_inode_of(&created.1)),
            GenesisFaultPoint::BeforeKernelLockAcquisition.as_str(),
            Err(GNV::LockAvailableNotSafeToInitialize.into()),
            "LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED",
        );
    }
    let (_canonical2, lock_path, file, establishment) = created;
    let guard = match GenesisLockGuard::acquire_exclusive(
        lock_path.clone(),
        file,
        writer_record,
        establishment,
    ) {
        Ok(guard) => guard,
        Err(error) => {
            return observe(
                Some(lock_inode_of(&lock_path)),
                "LOCK_ACQUIRE_REJECTED",
                Err(error),
                "LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED",
            );
        }
    };
    if hit(GenesisFaultPoint::AfterKernelLockAcquisition) {
        return observe(
            Some(guard.identity().inode()),
            GenesisFaultPoint::AfterKernelLockAcquisition.as_str(),
            Err(GNV::LockObjectMissingForRecovery.into()),
            "LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED",
        );
    }

    // Re-inspect under the exclusive lock to close the check-then-create window.
    if let Ok(after_lock) = inspect_materials(&canonical, &request.owner_identity)
        && (after_lock.pointer_generation.is_some()
            || after_lock.generation_files > 0
            || after_lock.candidate_files > 0
            || !after_lock.unknown_entries.is_empty()
            || after_lock.owner_marker == OwnerMarkerObservation::Foreign)
    {
        return observe(
            Some(guard.identity().inode()),
            "TOCTOU_REJECTED",
            Err(GNV::ConcurrentInitializerExcluded.into()),
            "LOCAL_CONCURRENT_INITIALIZER_EXCLUSION_VERIFIED",
        );
    }

    let request_identity = GenesisRequestIdentity::from_request(request);
    let genesis_identity = GenesisIdentity::from_request(request, &request_identity);
    let lock_inode = guard.identity().inode();
    let result = publish_locked(
        &guard,
        &canonical,
        request,
        &request_identity,
        &genesis_identity,
        fault,
    );
    let phase = result.as_ref().map_or("PUBLICATION_FAILED", |_| {
        GenesisAckStage::AckReturned.as_str()
    });
    // Retain the lock object on disk; release only the advisory flock.
    let _ = guard.release();
    observe(
        Some(lock_inode),
        phase,
        result,
        "LOCAL_GENESIS_PUBLICATION_OBSERVED",
    )
}

fn lock_inode_of(path: &Path) -> u64 {
    std::fs::symlink_metadata(path).map_or(0, |m| m.ino())
}

fn unavailable_observation() -> GenesisMaterialObservation {
    GenesisMaterialObservation {
        owner_marker: OwnerMarkerObservation::Missing,
        pointer_generation: None,
        generation_files: 0,
        candidate_files: 0,
        lock_present: false,
        lock_inode: None,
        unknown_entries: Vec::new(),
    }
}
