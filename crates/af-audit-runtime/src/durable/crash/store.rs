//! P34 barrier-controlled transaction store (spec §4/§5).
//!
//! This is the instrumented twin of the P33
//! [`LocalFileTransactionStorePrototype::commit`] protocol: it reuses the
//! unchanged `LocalDurableSnapshotV0` codec and the exact
//! temp/sync/rename/dir-sync/pointer/sync/rename/dir-sync order, but parks at
//! the fifteen deterministic [`CrashPhase`] barriers and cross-checks the
//! single-writer guard epoch/fence before publishing. It does not redesign the
//! snapshot format or introduce a second reducer; recovery still uses the P33
//! `open` path and its nine verdicts.

use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::snapshot::{
    LocalDurableSnapshotV0, LocalStatePayload, StoredConsumption, StoredRecord,
};
use crate::durable::{LocalCommitAckStage, LocalCommitReceipt};
use crate::lcr::LocalCrashRecoveryViolation as LCR;
use crate::protected_transaction::ProtectedAppendState;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use super::barrier::{BarrierController, CrashPhase};
use super::classification::CommitAckFacts;
use super::writer::LocalSingleWriterGuard;
use crate::kernel_writer::LocalKernelWriterGuard;

const GEN_DIR: &str = "generations";
const TMP_DIR: &str = "tmp";
const POINTER_NAME: &str = "commit.pointer";
/// P34 sandbox owner marker, distinct from the P33 experiment area.
pub const CRASH_OWNER_MARKER: &str = "p34.owner";

/// Errors the instrumented commit can surface: crash-specific LCR conditions
/// or the underlying P33 DLV I/O diagnostics (cross-family emission).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrashCommitError {
    /// A crash-experiment condition was violated.
    Lcr(LCR),
    /// A modeled local file I/O failure occurred.
    Dlv(DLV),
}

impl CrashCommitError {
    /// Stable machine code of the underlying diagnostic.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Lcr(lcr) => lcr.code(),
            Self::Dlv(dlv) => dlv.code(),
        }
    }
}

impl From<LCR> for CrashCommitError {
    fn from(value: LCR) -> Self {
        Self::Lcr(value)
    }
}

impl From<DLV> for CrashCommitError {
    fn from(value: DLV) -> Self {
        Self::Dlv(value)
    }
}

/// The receipt of one barrier-controlled commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashCommitReceipt {
    /// The P33-shaped local commit receipt.
    pub receipt: LocalCommitReceipt,
    /// The three separately-recorded commit facts.
    pub facts: CommitAckFacts,
    /// The last barrier the child passed before returning.
    pub last_phase: CrashPhase,
}

/// Barrier-controlled store over an admitted P34 crash sandbox.
pub struct BarrierControlledTransactionStore {
    root: PathBuf,
    store_identity: String,
    owner_identity: String,
    owner_fence: u64,
    generation: u64,
    state_revision: u64,
}

impl BarrierControlledTransactionStore {
    /// Admits the P34 sandbox: canonical root, owner marker, protocol dirs.
    ///
    /// # Errors
    /// LCR-001 for an unapproved root, LCR-004 for run reuse.
    pub fn admit(
        root: impl Into<PathBuf>,
        store_identity: String,
        owner_identity: String,
        owner_fence: u64,
    ) -> Result<Self, LCR> {
        // AF-WIN-05-CLOSURE: the P34 crash sandbox writes an owner marker and a
        // protocol layout, so it is durable material and inherits the platform
        // capability contract.
        crate::platform_authority::require_durable_execution_admission()
            .map_err(|_| LCR::CrashSandboxRootNotApproved)?;
        let root = root.into();
        let canonical = fs::canonicalize(&root).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
        if !canonical.is_dir() {
            return Err(LCR::CrashSandboxRootNotApproved);
        }
        let marker = canonical.join(CRASH_OWNER_MARKER);
        if marker.exists() {
            let existing =
                fs::read_to_string(&marker).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
            if existing.trim() != owner_identity {
                return Err(LCR::CrashSandboxRootNotApproved);
            }
        } else {
            fs::write(&marker, owner_identity.as_bytes())
                .map_err(|_| LCR::CrashSandboxRootNotApproved)?;
        }
        fs::create_dir_all(canonical.join(GEN_DIR))
            .map_err(|_| LCR::CrashSandboxRootNotApproved)?;
        fs::create_dir_all(canonical.join(TMP_DIR))
            .map_err(|_| LCR::CrashSandboxRootNotApproved)?;
        Ok(Self {
            root: canonical,
            store_identity,
            owner_identity,
            owner_fence,
            generation: 0,
            state_revision: 0,
        })
    }

    /// Reopens a sandbox that already holds committed generations, seeding the
    /// in-memory generation/revision from the authoritative commit pointer
    /// instead of restarting at zero (which would collide with gen-1).
    ///
    /// # Errors
    /// LCR-022 when the pointer references a missing generation, LCR-030 on a
    /// corrupt or inconsistent persisted state.
    pub fn reopen(
        root: impl Into<PathBuf>,
        store_identity: String,
        owner_identity: String,
        owner_fence: u64,
    ) -> Result<Self, LCR> {
        let root = root.into();
        let mut store = Self::admit(root.clone(), store_identity, owner_identity, owner_fence)?;
        // P40: restart seeding uses authority-free static classification; it
        // reads only verdict/generation facts and never reconstructs protected
        // state or a write handle without a reader guard.
        let observation = crate::durable::classify_v0_static(&root, &store.store_identity)
            .map_err(|_| LCR::PointerGenerationMissing)?;
        match observation.verdict {
            "LOCAL_RECOVERY_COMMITTED" => {
                let generation = observation
                    .generation
                    .ok_or(LCR::PointerGenerationMissing)?;
                store.generation = generation;
                store.state_revision = generation;
                Ok(store)
            }
            "LOCAL_RECOVERY_NOT_COMMITTED_WITH_EVIDENCE" => Ok(store),
            _ => Err(LCR::RecoveryOwnerFenceMismatch),
        }
    }

    /// Current in-memory generation (the pointer remains the authoritative
    /// recovery source).
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Canonical sandbox root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn derive_payload(state: &ProtectedAppendState) -> LocalStatePayload {
        let key = state.stream().key();
        let records: Vec<StoredRecord> = state
            .stream()
            .records()
            .iter()
            .map(StoredRecord::from)
            .collect();
        let consumed: BTreeMap<String, StoredConsumption> = state
            .ledger()
            .consumed_entries()
            .iter()
            .map(|(identity, record)| {
                let stored = StoredConsumption {
                    append_identity: record.append_identity().to_string(),
                    permit_fingerprint: record.permit_fingerprint_pub().to_string(),
                    domain_token: crate::durable::snapshot::domain_token(record.domain()),
                    operation_id: record.operation_id().to_string(),
                    material_fingerprint: record.material_fingerprint().to_string(),
                    stream_identity: record.stream_identity().to_string(),
                    seq: record.seq().raw(),
                    generation: record.generation(),
                };
                (identity.clone(), stored)
            })
            .collect();
        LocalStatePayload {
            stream_security_boundary: key.security_boundary.clone(),
            stream_audit_category: key.audit_category.clone(),
            stream_retention_class: key.retention_class.clone(),
            records,
            consumed,
            ledger_generation: state.ledger().stored_generation(),
        }
    }

    /// Runs the P33 commit sequence with barriers and writer-guard fencing.
    ///
    /// P35 adds a mandatory kernel guard: the advisory `flock` is held for the
    /// whole commit and its open-object identity is revalidated immediately
    /// before the pointer rename. The P34 record guard still supplies epoch
    /// fencing. Fails closed with [`LCR::WriterLockHeld`] on any kernel-lock
    /// violation.
    ///
    /// # Errors
    /// LCR for barrier/fence/kernel-lock violations; DLV for file I/O failures.
    pub fn commit_barriered(
        &mut self,
        state: &ProtectedAppendState,
        transaction_identity: &str,
        guard: &LocalSingleWriterGuard,
        kernel_guard: &LocalKernelWriterGuard,
        expected_revision: Option<u64>,
        controller: &mut dyn BarrierController,
    ) -> Result<CrashCommitReceipt, CrashCommitError> {
        // Fence: only the current epoch may publish, and revisions must match.
        guard.validate_commit(
            &self.store_identity,
            self.owner_fence,
            expected_revision,
            Some(self.state_revision),
        )?;
        // Validation A: kernel lock held, store identity/epoch/fence/revision.
        kernel_guard
            .validate_commit(
                &self.store_identity,
                self.owner_fence,
                expected_revision,
                Some(self.state_revision),
            )
            .map_err(|_| LCR::WriterLockHeld)?;

        let next_generation = self
            .generation
            .checked_add(1)
            .ok_or(LCR::PointerRevisionRegression)?;
        let next_revision = self.state_revision + 1;
        let payload = Self::derive_payload(state);
        let snapshot = LocalDurableSnapshotV0::new(
            self.store_identity.clone(),
            next_generation,
            self.owner_identity.clone(),
            guard.epoch().as_u64(),
            transaction_identity.to_string(),
            next_revision,
            if self.generation == 0 {
                None
            } else {
                Some(self.generation)
            },
            payload,
        );
        let bytes = snapshot.encode()?;

        let tmp_dir = self.root.join(TMP_DIR);
        let gen_dir = self.root.join(GEN_DIR);
        let tmp_path = tmp_dir.join(format!("gen-{next_generation}.tmp"));
        let gen_path = gen_dir.join(format!("gen-{next_generation}.snap"));
        if gen_path.exists() {
            return Err(DLV::WouldOverwriteUnknownFile.into());
        }

        // 1-2. Temp candidate write.
        controller.reach(CrashPhase::BeforeTempWrite)?;
        {
            let mut file = fs::File::create(&tmp_path).map_err(|_| DLV::CommitTempCreateFailed)?;
            file.write_all(&bytes)
                .map_err(|_| DLV::CommitTempWriteFailed)?;
        }
        controller.reach(CrashPhase::AfterTempWrite)?;

        // 3-4. Candidate file sync.
        controller.reach(CrashPhase::BeforeFileSync)?;
        {
            let file = fs::File::open(&tmp_path).map_err(|_| DLV::CommitFileSyncFailed)?;
            file.sync_all().map_err(|_| DLV::CommitFileSyncFailed)?;
        }
        controller.reach(CrashPhase::AfterFileSync)?;

        // 5-6. Immutable generation rename.
        controller.reach(CrashPhase::BeforeGenerationRename)?;
        fs::rename(&tmp_path, &gen_path).map_err(|_| DLV::CommitGenerationRenameFailed)?;
        controller.reach(CrashPhase::AfterGenerationRename)?;

        // 7. Generation directory sync.
        sync_dir(&gen_dir).map_err(|_| DLV::CommitGenerationDirSyncFailed)?;
        controller.reach(CrashPhase::AfterGenerationDirSync)?;

        // 8. Pointer candidate write.
        let pointer_tmp = tmp_dir.join(POINTER_NAME);
        let pointer_final = self.root.join(POINTER_NAME);
        let pointer_bytes = format!("{}\n{}\n", self.store_identity, next_generation);
        fs::write(&pointer_tmp, pointer_bytes.as_bytes())
            .map_err(|_| DLV::CommitPointerWriteFailed)?;
        controller.reach(CrashPhase::AfterPointerWrite)?;

        // 9. Pointer candidate sync.
        fs::File::open(&pointer_tmp)
            .and_then(|file| file.sync_all())
            .map_err(|_| DLV::CommitPointerSyncFailed)?;
        controller.reach(CrashPhase::AfterPointerFileSync)?;

        // 10-11. Atomic pointer replacement.
        controller.reach(CrashPhase::BeforePointerRename)?;
        // Validation B: revalidate the held kernel lock object identity right
        // before the authoritative pointer is published.
        kernel_guard
            .revalidate_identity()
            .map_err(|_| LCR::WriterLockHeld)?;
        fs::rename(&pointer_tmp, &pointer_final).map_err(|_| DLV::CommitPointerRenameFailed)?;
        controller.reach(CrashPhase::AfterPointerRename)?;

        // 12-13. Final root directory sync.
        controller.reach(CrashPhase::BeforeFinalDirectorySync)?;
        sync_dir(&self.root).map_err(|_| DLV::CommitFinalDirSyncFailed)?;
        controller.reach(CrashPhase::AfterFinalDirectorySync)?;

        // 14-15. Application ACK (volatile; the durable commit already exists).
        controller.reach(CrashPhase::BeforeAck)?;
        self.generation = next_generation;
        self.state_revision = next_revision;
        let receipt = LocalCommitReceipt {
            store_identity: self.store_identity.clone(),
            generation: next_generation,
            state_revision: next_revision,
            transaction_identity: transaction_identity.to_string(),
            payload_digest_hex: snapshot.payload_digest_hex.clone(),
            ack_stage: LocalCommitAckStage::LocalCommitAckReturned,
        };
        let facts = CommitAckFacts::fully_observed();
        controller.reach(CrashPhase::AfterAckObserved)?;

        Ok(CrashCommitReceipt {
            receipt,
            facts,
            last_phase: CrashPhase::AfterAckObserved,
        })
    }
}

fn sync_dir(path: &Path) -> std::io::Result<()> {
    fs::File::open(path)?.sync_all()
}
