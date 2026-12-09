//! P37 safe generation reclamation engine (AF-PHASE-P37-EXECUTION@1 §5/§6/§11).
//!
//! Maintenance is a second-class writer that obeys the *same* kernel boundary
//! as a transaction commit: every plan and every execution requires a held
//! [`LocalKernelWriterGuard`], re-reads the authoritative disk head under the
//! lock and revalidates the lock identity before any file is removed. The
//! engine only deletes historical V1 generations whose full logical inheritance
//! is proven against the current head. It never writes the pointer, never
//! creates a generation and never mints a business commit fact.
//!
//! Partial failure is an explicit state: the head pointer, head snapshot and
//! durable index stay intact, and a repeated run removes only the files still
//! present. The 20 deterministic fault points model maintenance stage failures
//! without damaging the real filesystem; a controlled SIGKILL of a child
//! process remains process-lifecycle evidence, never power-loss evidence.

use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::genesis::{genesis_proof_generation, genesis_proof_relative_path};
use crate::durable::quiescence::{ReaderQuiescenceEvidence, prove_reader_quiescence};
use crate::durable::retention::{
    DurableRetentionRootSet, ReclamationEligibility, SandboxFileClass, VerifiedReclamationPlan,
    build_retention_root_set, evaluate_eligibility, index_digest, inspect_inventory,
    load_v1_snapshot, read_validated_pointer,
};
use crate::durable::store::{GEN_DIR, OWNER_MARKER, sync_dir};
use crate::gav::GlobalAuthorityViolation as GAV;
use crate::hrv::HistoryRetentionViolation as HRV;
use crate::kernel_writer::LocalKernelWriterGuard;
use crate::klv::KernelLocalWriterViolation as KLV;
use std::fs;
use std::path::{Path, PathBuf};

/// Error union for history maintenance. Each layer keeps its own diagnostic
/// family; `code()` returns the exact code the runtime emitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryRetentionError {
    /// HRV: retention, eligibility, capacity or governance rule.
    Integrity(HRV),
    /// DLV: sandbox containment or modeled I/O failure.
    Local(DLV),
    /// KLV: kernel lock ownership, identity or fence failure.
    Kernel(KLV),
    /// RQV: P38 reader-quiescence / coordination rule.
    Reader(crate::rrv::ReaderReclamationViolation),
    /// GAV: P43 unbypassable genesis retention / global authority boundary.
    Authority(crate::gav::GlobalAuthorityViolation),
}

impl HistoryRetentionError {
    /// Stable machine code of the underlying diagnostic.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Integrity(hrv) => hrv.code(),
            Self::Local(dlv) => dlv.code(),
            Self::Kernel(klv) => klv.code(),
            Self::Reader(rqv) => rqv.code(),
            Self::Authority(gav) => gav.code(),
        }
    }
}

impl From<HRV> for HistoryRetentionError {
    fn from(value: HRV) -> Self {
        Self::Integrity(value)
    }
}

impl From<DLV> for HistoryRetentionError {
    fn from(value: DLV) -> Self {
        Self::Local(value)
    }
}

impl From<KLV> for HistoryRetentionError {
    fn from(value: KLV) -> Self {
        Self::Kernel(value)
    }
}

impl From<crate::rrv::ReaderReclamationViolation> for HistoryRetentionError {
    fn from(value: crate::rrv::ReaderReclamationViolation) -> Self {
        Self::Reader(value)
    }
}

impl From<crate::gav::GlobalAuthorityViolation> for HistoryRetentionError {
    fn from(value: crate::gav::GlobalAuthorityViolation) -> Self {
        Self::Authority(value)
    }
}

impl std::fmt::Display for HistoryRetentionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for HistoryRetentionError {}

/// The 20 deterministic maintenance fault points (spec §11). Faults are
/// injected through the engine handle, never by damaging real filesystem state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaintenanceFaultPoint {
    /// 1. Before retention root enumeration.
    BeforeRootEnumeration,
    /// 2. After retention root enumeration.
    AfterRootEnumeration,
    /// 3. Before reclamation plan formation.
    BeforeReclamationPlan,
    /// 4. After reclamation plan formation.
    AfterReclamationPlan,
    /// 5. Before pointer revalidation in execution.
    BeforePointerRevalidation,
    /// 6. Pointer revalidation failure (modeled stale plan).
    PointerRevalidationFailure,
    /// 7. Before the first file removal.
    BeforeFirstFileRemoval,
    /// 8. A file removal fails (no mutation occurs).
    RemovalFailure,
    /// 9. Failure after the first removal (genuine partial state).
    AfterPartialRemoval,
    /// 10. Before the maintenance directory sync.
    BeforeDirectorySync,
    /// 11. Directory sync failure.
    DirectorySyncFailure,
    /// 12. After the directory sync.
    AfterDirectorySync,
    /// 13. Before the maintenance ACK.
    BeforeMaintenanceAck,
    /// 14. Maintenance ACK loss.
    MaintenanceAckLoss,
    /// 15. Recovery requested during partial maintenance.
    RecoveryDuringPartialMaintenance,
    /// 16. Unknown file encountered during enumeration.
    UnknownFileEncountered,
    /// 17. Foreign owner encountered.
    ForeignOwnerEncountered,
    /// 18. Reader reference still present.
    ReaderReferencePresent,
    /// 19. Transaction index integrity failure.
    TransactionIndexIntegrityFailure,
    /// 20. Capacity exhausted during maintenance.
    CapacityExhausted,
}

impl MaintenanceFaultPoint {
    /// All 20 fault points in spec order.
    pub const ALL: [Self; 20] = [
        Self::BeforeRootEnumeration,
        Self::AfterRootEnumeration,
        Self::BeforeReclamationPlan,
        Self::AfterReclamationPlan,
        Self::BeforePointerRevalidation,
        Self::PointerRevalidationFailure,
        Self::BeforeFirstFileRemoval,
        Self::RemovalFailure,
        Self::AfterPartialRemoval,
        Self::BeforeDirectorySync,
        Self::DirectorySyncFailure,
        Self::AfterDirectorySync,
        Self::BeforeMaintenanceAck,
        Self::MaintenanceAckLoss,
        Self::RecoveryDuringPartialMaintenance,
        Self::UnknownFileEncountered,
        Self::ForeignOwnerEncountered,
        Self::ReaderReferencePresent,
        Self::TransactionIndexIntegrityFailure,
        Self::CapacityExhausted,
    ];

    /// Diagnostic the runtime emits when this fault fires.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::BeforeRootEnumeration | Self::AfterRootEnumeration => "HRV-049",
            Self::BeforeReclamationPlan
            | Self::AfterReclamationPlan
            | Self::BeforePointerRevalidation
            | Self::PointerRevalidationFailure => "HRV-050",
            Self::BeforeFirstFileRemoval
            | Self::RemovalFailure
            | Self::AfterPartialRemoval
            | Self::RecoveryDuringPartialMaintenance
            | Self::UnknownFileEncountered
            | Self::ForeignOwnerEncountered
            | Self::ReaderReferencePresent
            | Self::TransactionIndexIntegrityFailure => "HRV-051",
            Self::BeforeDirectorySync | Self::DirectorySyncFailure | Self::AfterDirectorySync => {
                "HRV-052"
            }
            Self::BeforeMaintenanceAck | Self::MaintenanceAckLoss | Self::CapacityExhausted => {
                "HRV-053"
            }
        }
    }

    /// Stable stage token.
    #[must_use]
    pub const fn stage(self) -> &'static str {
        match self {
            Self::BeforeRootEnumeration => "BEFORE_ROOT_ENUMERATION",
            Self::AfterRootEnumeration => "AFTER_ROOT_ENUMERATION",
            Self::BeforeReclamationPlan => "BEFORE_RECLAMATION_PLAN",
            Self::AfterReclamationPlan => "AFTER_RECLAMATION_PLAN",
            Self::BeforePointerRevalidation => "BEFORE_POINTER_REVALIDATION",
            Self::PointerRevalidationFailure => "POINTER_REVALIDATION_FAILURE",
            Self::BeforeFirstFileRemoval => "BEFORE_FIRST_FILE_REMOVAL",
            Self::RemovalFailure => "REMOVAL_FAILURE",
            Self::AfterPartialRemoval => "AFTER_PARTIAL_REMOVAL",
            Self::BeforeDirectorySync => "BEFORE_DIRECTORY_SYNC",
            Self::DirectorySyncFailure => "DIRECTORY_SYNC_FAILURE",
            Self::AfterDirectorySync => "AFTER_DIRECTORY_SYNC",
            Self::BeforeMaintenanceAck => "BEFORE_MAINTENANCE_ACK",
            Self::MaintenanceAckLoss => "MAINTENANCE_ACK_LOSS",
            Self::RecoveryDuringPartialMaintenance => "RECOVERY_DURING_PARTIAL_MAINTENANCE",
            Self::UnknownFileEncountered => "UNKNOWN_FILE_ENCOUNTERED",
            Self::ForeignOwnerEncountered => "FOREIGN_OWNER_ENCOUNTERED",
            Self::ReaderReferencePresent => "READER_REFERENCE_PRESENT",
            Self::TransactionIndexIntegrityFailure => "TRANSACTION_INDEX_INTEGRITY_FAILURE",
            Self::CapacityExhausted => "CAPACITY_EXHAUSTED",
        }
    }
}

/// The four maintenance outcomes (spec §9.4). Business transaction commit
/// state is tracked separately and is never altered by maintenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaintenanceOutcome {
    /// No eligible file was removed.
    NotStarted,
    /// Some but not all planned files were removed.
    Partial,
    /// Every planned file was removed and the directory synced.
    Completed,
    /// The head/pointer evidence no longer supports classification.
    OutcomeUnknown,
}

impl MaintenanceOutcome {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotStarted => "MAINTENANCE_NOT_STARTED",
            Self::Partial => "MAINTENANCE_PARTIAL",
            Self::Completed => "MAINTENANCE_COMPLETED",
            Self::OutcomeUnknown => "MAINTENANCE_OUTCOME_UNKNOWN",
        }
    }
}

/// The observed result of one maintenance execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReclamationReport {
    pub(crate) head_generation: u64,
    pub(crate) planned_paths: Vec<String>,
    pub(crate) removed: Vec<String>,
    pub(crate) failed: Vec<(String, String)>,
    pub(crate) retained_count: usize,
    pub(crate) outcome: MaintenanceOutcome,
    pub(crate) sequence: u64,
    pub(crate) ack_stage: String,
}

impl ReclamationReport {
    /// Head generation at execution time.
    #[must_use]
    pub const fn head_generation(&self) -> u64 {
        self.head_generation
    }
    /// Paths the plan approved.
    #[must_use]
    pub fn planned_paths(&self) -> &[String] {
        &self.planned_paths
    }
    /// Paths actually removed in this execution.
    #[must_use]
    pub fn removed(&self) -> &[String] {
        &self.removed
    }
    /// `(path, diagnostic)` for removals that failed.
    #[must_use]
    pub fn failed(&self) -> &[(String, String)] {
        &self.failed
    }
    /// Paths still retained afterwards.
    #[must_use]
    pub const fn retained_count(&self) -> usize {
        self.retained_count
    }
    /// Classified maintenance outcome.
    #[must_use]
    pub const fn outcome(&self) -> MaintenanceOutcome {
        self.outcome
    }
    /// Maintenance sequence number.
    #[must_use]
    pub const fn sequence(&self) -> u64 {
        self.sequence
    }
    /// ACK stage reached.
    #[must_use]
    pub fn ack_stage(&self) -> &str {
        &self.ack_stage
    }
}

/// The maintenance engine handle. Construction validates sandbox admission and
/// ownership but performs no mutation; all mutating operations require a guard.
#[derive(Debug)]
pub struct LocalHistoryMaintenance {
    root: PathBuf,
    store_identity: String,
    owner_identity: String,
    fault: Option<MaintenanceFaultPoint>,
    sequence: u64,
    // P38: reader-quiescence evidence captured under the exclusive guard at
    // the last plan/execute boundary. An engine that never ran has none.
    last_quiescence: Option<ReaderQuiescenceEvidence>,
    // P45: file and parent-directory identities captured at plan time, keyed
    // by relative path. Execute compares current lstat evidence against these
    // so an inode/symlink/parent swap between plan and unlink fails closed.
    planned_identities: Vec<(String, crate::durable::PlannedIdentity)>,
}

impl LocalHistoryMaintenance {
    /// Admits maintenance against an existing sandbox.
    ///
    /// # Errors
    /// HRV-003 on owner mismatch, HRV-008 on containment failure.
    pub fn admit(
        root: impl Into<PathBuf>,
        store_identity: String,
        owner_identity: String,
    ) -> Result<Self, HistoryRetentionError> {
        let root = fs::canonicalize(root.into()).map_err(|_| HRV::ReclamationPathEscapesSandbox)?;
        let marker = root.join(OWNER_MARKER);
        let observed =
            fs::read_to_string(&marker).map_err(|_| HRV::ReclamationForeignOwnerMarker)?;
        if observed.trim() != owner_identity {
            return Err(HRV::ReclamationForeignOwnerMarker.into());
        }
        Ok(Self {
            root,
            store_identity,
            owner_identity,
            fault: None,
            sequence: 0,
            last_quiescence: None,
            planned_identities: Vec::new(),
        })
    }

    /// Reader-quiescence evidence from the most recent plan/execute call. The
    /// evidence is only produced while the exclusive guard is held, so an
    /// empty declared pin set can never stand in for quiescence (RQV-029).
    #[must_use]
    pub fn quiescence_evidence(&self) -> Option<&ReaderQuiescenceEvidence> {
        self.last_quiescence.as_ref()
    }

    /// Installs a deterministic fault for the next plan/execute operation.
    #[must_use]
    pub fn with_fault(mut self, fault: MaintenanceFaultPoint) -> Self {
        self.fault = Some(fault);
        self
    }

    /// Sets or clears the injected fault without moving the handle.
    pub fn set_fault(&mut self, fault: MaintenanceFaultPoint) {
        self.fault = Some(fault);
    }

    /// Clears an injected fault.
    pub fn clear_fault(&mut self) {
        self.fault = None;
    }

    /// The fail-closed entry proving maintenance has no guardless mutation
    /// path. It never inspects a plan and never touches the filesystem.
    ///
    /// # Errors
    /// Always HRV-010.
    pub fn attempt_unmaintained_plan(
        &self,
    ) -> Result<VerifiedReclamationPlan, HistoryRetentionError> {
        Err(HRV::ReclamationWithoutKernelGuardRejected.into())
    }

    /// Validates the held guard against this store before maintenance.
    fn validate_guard(&self, guard: &LocalKernelWriterGuard) -> Result<(), HistoryRetentionError> {
        let epoch = guard.record().writer_epoch().as_u64();
        guard
            .validate_commit(&self.store_identity, epoch, None, None)
            .map_err(HistoryRetentionError::Kernel)?;
        guard
            .revalidate_identity()
            .map_err(HistoryRetentionError::Kernel)?;
        Ok(())
    }

    /// Builds a verified plan under the kernel guard (first disk-head
    /// confirmation). The plan is valid only while the head stays unchanged.
    ///
    /// # Errors
    /// HRV/KLV codes for any failed predicate or guard condition.
    pub fn plan(
        &mut self,
        guard: &LocalKernelWriterGuard,
        reader_pins: &crate::durable::retention::ReaderPins,
    ) -> Result<VerifiedReclamationPlan, HistoryRetentionError> {
        self.validate_guard(guard)?;
        // P38: the exclusive guard is itself the kernel-side quiescence proof;
        // a shared reader lock would have refused this guard acquisition.
        self.last_quiescence = Some(prove_reader_quiescence(guard, &self.store_identity)?);
        if self.fault == Some(MaintenanceFaultPoint::BeforeRootEnumeration) {
            return Err(HRV::MaintenanceFaultBeforeRootEnumeration.into());
        }
        let inventory = inspect_inventory(&self.root, &self.store_identity, &self.owner_identity)?;
        if self.fault == Some(MaintenanceFaultPoint::AfterRootEnumeration) {
            return Err(HRV::MaintenanceFaultBeforeRootEnumeration.into());
        }
        // Unknown entries block planning: their ownership cannot be proven.
        if inventory
            .records()
            .iter()
            .any(|row| row.file_class() == SandboxFileClass::UnknownEntry)
        {
            return Err(HRV::ReclamationUnknownFileEncountered.into());
        }
        let root_set = build_retention_root_set(&inventory, reader_pins);
        if root_set.pointer_generation().is_none() {
            return Err(HRV::ReclamationMissingCurrentPointer.into());
        }
        if self.fault == Some(MaintenanceFaultPoint::BeforeReclamationPlan) {
            return Err(HRV::MaintenanceFaultAfterPlan.into());
        }

        // Head validation + index digest pin the plan to one disk state.
        let head_generation = root_set.pointer_generation().expect("pointer present");
        let head = load_v1_snapshot(&self.root, head_generation, &self.store_identity)?;
        let head_errors =
            head.index
                .verify_against_payload(&head.payload, head.generation, head.state_revision);
        if head_errors.into_iter().next().is_some() {
            // Any index/payload disagreement invalidates the retention root.
            return Err(HRV::RetentionRootSetIncomplete.into());
        }
        let head_index_digest = index_digest(&head.index);

        let mut eligible_paths = Vec::new();
        for row in inventory.records() {
            let Some(generation) = row.generation() else {
                continue;
            };
            if !matches!(
                row.file_class(),
                SandboxFileClass::PreviousGeneration | SandboxFileClass::HistoricalGeneration
            ) {
                continue;
            }
            // P43 INV-P43-05: generation 1 is the permanent genesis retention
            // root on every protected store, independent of any caller-supplied
            // guard. The raw P37 eligibility verdict for gen-1 (its empty index
            // vacuously inherits) is deliberately ignored here; the ten
            // historical predicates still run unchanged for every other
            // generation (GAV-027).
            if generation == genesis_proof_generation() {
                continue;
            }
            let eligibility: ReclamationEligibility = evaluate_eligibility(
                &self.root,
                &self.store_identity,
                &self.owner_identity,
                generation,
                reader_pins,
                &root_set,
            )?;
            if eligibility.eligible() {
                eligible_paths.push(eligibility.relative_path().to_string());
            }
        }
        eligible_paths.sort();

        // P45 (INV-P45-04): capture plan-time file and parent-directory
        // identities for every eligible path. Execute must observe the same
        // identities before each unlink or reject the plan as stale.
        let mut planned_identities = Vec::with_capacity(eligible_paths.len());
        for relative in &eligible_paths {
            let path = self.root.join(relative);
            let planned = crate::durable::PlannedIdentity::capture(&path)
                .map_err(|_| HRV::ReclamationPathEscapesSandbox)?;
            planned_identities.push((relative.clone(), planned));
        }
        self.planned_identities = planned_identities;

        if self.fault == Some(MaintenanceFaultPoint::AfterReclamationPlan) {
            return Err(HRV::MaintenanceFaultAfterPlan.into());
        }
        self.sequence += 1;
        Ok(VerifiedReclamationPlan {
            store_identity: self.store_identity.clone(),
            head_generation,
            head_index_digest,
            eligible_paths,
            retained_path_count: root_set.len(),
            sequence: self.sequence,
        })
    }

    /// Executes a verified plan with the second disk-head confirmation and
    /// per-file identity revalidation. Re-running after a partial failure is
    /// safe: files already removed simply no longer appear in the inventory.
    ///
    /// # Errors
    /// HRV-011 on a stale plan; otherwise the first fault/removal diagnostic.
    pub fn execute(
        &mut self,
        guard: &LocalKernelWriterGuard,
        plan: &VerifiedReclamationPlan,
        reader_pins: &crate::durable::retention::ReaderPins,
    ) -> Result<ReclamationReport, HistoryRetentionError> {
        self.validate_guard(guard)?;
        // P38: re-prove quiescence at execution time, covering readers that
        // started after planning but before any file is removed.
        self.last_quiescence = Some(prove_reader_quiescence(guard, &self.store_identity)?);
        if self.fault == Some(MaintenanceFaultPoint::BeforePointerRevalidation) {
            return Err(HRV::MaintenanceFaultAfterPlan.into());
        }

        // Second authoritative disk-head confirmation.
        let pointer = read_validated_pointer(&self.root, &self.store_identity)?
            .ok_or(HRV::ReclamationMissingCurrentPointer)?;
        if self.fault == Some(MaintenanceFaultPoint::PointerRevalidationFailure)
            || pointer.generation != plan.head_generation
        {
            return Err(HRV::StaleReclamationPlanRejected.into());
        }
        let head = load_v1_snapshot(&self.root, pointer.generation, &self.store_identity)?;
        if index_digest(&head.index) != plan.head_index_digest {
            return Err(HRV::StaleReclamationPlanRejected.into());
        }

        // Rebuild the root set from live disk state; any plan path that became
        // retained or unknown is skipped.
        let inventory = inspect_inventory(&self.root, &self.store_identity, &self.owner_identity)?;
        let root_set: DurableRetentionRootSet = build_retention_root_set(&inventory, reader_pins);

        if self.fault == Some(MaintenanceFaultPoint::BeforeFirstFileRemoval) {
            return Err(HRV::MaintenanceFaultDuringRemoval.into());
        }

        let mut removed = Vec::new();
        let mut failed = Vec::new();
        let planned = plan.eligible_paths().to_vec();
        let current_path = format!("{GEN_DIR}/gen-{}.snap", pointer.generation);
        // P43 INV-P43-05/06: the unbypassable unlink boundary. A plan forged or
        // reused outside the guarded planning entry can still name generation
        // 1; refuse the whole execution before any file is touched (GAV-026).
        let genesis_proof_path = genesis_proof_relative_path();
        if planned
            .iter()
            .any(|relative| relative == &genesis_proof_path)
        {
            return Err(GAV::RawReclamationExecuteGenesisUnlinkRejected.into());
        }
        for relative in &planned {
            // The path must still exist, still be outside the live root set and
            // still not name the current generation.
            let path = self.root.join(relative);
            if !path.exists() {
                // Idempotent rerun: a previously removed file is not an error.
                continue;
            }
            if root_set.retains(relative) || relative == &current_path {
                continue;
            }
            // Defense in depth at the actual unlink: even if a future plan
            // representation changes, the generation-1 proof cannot be removed
            // through the engine (GAV-026, zero files removed).
            if relative == &genesis_proof_path {
                return Err(GAV::RawReclamationExecuteGenesisUnlinkRejected.into());
            }
            if self.fault == Some(MaintenanceFaultPoint::RemovalFailure) {
                failed.push((
                    relative.clone(),
                    HRV::MaintenanceFaultDuringRemoval.code().to_string(),
                ));
                return Ok(Self::partial_report(
                    plan,
                    &planned,
                    removed,
                    failed,
                    root_set.len(),
                ));
            }
            // P45 (INV-P45-04, CPV-026/036): revalidate against the plan-time
            // file and parent-directory identities immediately before the
            // unlink. An inode, symlink or parent change between plan and
            // execute invalidates the plan; path escape keeps its containment
            // code. No removal happens on failure.
            let stored = self
                .planned_identities
                .iter()
                .find(|(stored_relative, _)| stored_relative == relative)
                .map(|(_, planned)| planned);
            let immediate;
            let planned_identity = if let Some(stored) = stored {
                stored
            } else {
                immediate = crate::durable::PlannedIdentity::capture(&path)
                    .map_err(|_| HistoryRetentionError::Local(DLV::PathEscapesSandbox))?;
                &immediate
            };
            if let Err(violation) =
                crate::durable::identity::revalidate_candidate(&self.root, planned_identity)
            {
                return Err(match violation {
                    DLV::PathEscapesSandbox
                    | DLV::SandboxPathTraversal
                    | DLV::SandboxSymlinkEscape => HRV::ReclamationPathEscapesSandbox.into(),
                    _ => HRV::StaleReclamationPlanRejected.into(),
                });
            }
            if fs::remove_file(&path).is_ok() {
                removed.push(relative.clone());
            } else {
                failed.push((
                    relative.clone(),
                    HRV::MaintenanceFaultDuringRemoval.code().to_string(),
                ));
                return Ok(Self::partial_report(
                    plan,
                    &planned,
                    removed,
                    failed,
                    root_set.len(),
                ));
            }
            if self.fault == Some(MaintenanceFaultPoint::AfterPartialRemoval) {
                // The first removal is genuinely on disk; stop before the rest
                // so the caller observes real MAINTENANCE_PARTIAL state.
                return Ok(Self::partial_report(
                    plan,
                    &planned,
                    removed,
                    failed,
                    root_set.len(),
                ));
            }
        }

        if self.fault == Some(MaintenanceFaultPoint::BeforeDirectorySync) {
            return Err(HRV::MaintenanceFaultDuringDirectorySync.into());
        }
        let gen_dir = self.root.join(GEN_DIR);
        if self.fault == Some(MaintenanceFaultPoint::DirectorySyncFailure) {
            return Err(HRV::MaintenanceFaultDuringDirectorySync.into());
        }
        sync_dir(&gen_dir).map_err(|_| DLV::CommitGenerationDirSyncFailed)?;
        if self.fault == Some(MaintenanceFaultPoint::AfterDirectorySync) {
            return Err(HRV::MaintenanceFaultDuringDirectorySync.into());
        }
        if self.fault == Some(MaintenanceFaultPoint::BeforeMaintenanceAck)
            || self.fault == Some(MaintenanceFaultPoint::MaintenanceAckLoss)
        {
            // Publication already happened; the ACK loss leaves an idempotent,
            // re-runnable state and is reported as such rather than corrupted.
            return Ok(ReclamationReport {
                head_generation: pointer.generation,
                planned_paths: planned,
                removed,
                failed,
                retained_count: root_set.len(),
                outcome: MaintenanceOutcome::Completed,
                sequence: plan.sequence,
                ack_stage: "MAINTENANCE_ACK_LOST".to_string(),
            });
        }

        Ok(ReclamationReport {
            head_generation: pointer.generation,
            planned_paths: planned,
            removed,
            failed,
            retained_count: root_set.len(),
            outcome: MaintenanceOutcome::Completed,
            sequence: plan.sequence,
            ack_stage: "MAINTENANCE_ACK_RETURNED".to_string(),
        })
    }

    fn partial_report(
        plan: &VerifiedReclamationPlan,
        planned: &[String],
        removed: Vec<String>,
        failed: Vec<(String, String)>,
        retained: usize,
    ) -> ReclamationReport {
        ReclamationReport {
            head_generation: plan.head_generation,
            planned_paths: planned.to_vec(),
            removed,
            failed,
            retained_count: retained,
            outcome: MaintenanceOutcome::Partial,
            sequence: plan.sequence,
            ack_stage: "MAINTENANCE_PARTIAL".to_string(),
        }
    }

    /// Classifies the maintenance state of a sandbox against a plan by
    /// comparing live disk evidence. Used after a controlled termination.
    ///
    /// # Errors
    /// HRV when the head itself cannot be resolved.
    pub fn classify_outcome(
        root: &Path,
        store_identity: &str,
        plan: &VerifiedReclamationPlan,
    ) -> Result<MaintenanceOutcome, HistoryRetentionError> {
        let pointer = read_validated_pointer(root, store_identity)?;
        let Some(pointer) = pointer else {
            return Ok(MaintenanceOutcome::OutcomeUnknown);
        };
        if pointer.generation != plan.head_generation {
            return Ok(MaintenanceOutcome::OutcomeUnknown);
        }
        let head = load_v1_snapshot(root, pointer.generation, store_identity)?;
        if index_digest(&head.index) != plan.head_index_digest {
            return Ok(MaintenanceOutcome::OutcomeUnknown);
        }
        let mut remaining = 0usize;
        let mut gone = 0usize;
        for relative in plan.eligible_paths() {
            if root.join(relative).exists() {
                remaining += 1;
            } else {
                gone += 1;
            }
        }
        Ok(match (gone, remaining) {
            (0, _) => MaintenanceOutcome::NotStarted,
            (_, 0) => MaintenanceOutcome::Completed,
            _ => MaintenanceOutcome::Partial,
        })
    }

    /// Sandbox root this engine is admitted against.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}
