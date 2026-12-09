//! P37 capacity budget and fail-closed quota enforcement
//! (AF-PHASE-P37-EXECUTION@1 §8).
//!
//! The P33..P36 hard limits are never enlarged: 64 MiB sandbox, 4 MiB per
//! snapshot, 128 files and 1000 transactions per run. A capacity rejection
//! happens *before* any pointer, fact or permit is touched, and it never
//! triggers deletion of protected history (HRV-030 names that forbidden path
//! explicitly). Observed counters come from real filesystem walks; the pure
//! evaluation function is also unit-tested directly so limits that a physical
//! run cannot reach first (1000 transactions, since the 128-file budget binds
//! earlier) still have machine-checked enforcement.

use crate::durable::retention::{load_v1_snapshot, read_validated_pointer};
use crate::durable::snapshot::MAX_SNAPSHOT_BYTES;
use crate::durable::store::{MAX_FILES_PER_RUN, MAX_SANDBOX_BYTES, MAX_WRITE_TRANSACTIONS};
use crate::hrv::HistoryRetentionViolation as HRV;
use std::fs;
use std::path::{Path, PathBuf};

/// Observed resource consumption of one sandbox at one point in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacityCounters {
    /// Sum of every regular file's bytes inside the sandbox.
    pub sandbox_bytes: u64,
    /// Number of regular files inside the sandbox.
    pub file_count: usize,
    /// Durable transactions registered in the head index.
    pub transaction_count: u64,
    /// Byte size of the current head snapshot.
    pub head_snapshot_bytes: u64,
    /// Bytes proven reclaimable from historical generations.
    pub reclaimable_bytes: u64,
    /// Files proven reclaimable.
    pub reclaimable_files: usize,
}

/// A successful capacity precheck, proving the next commit fits every budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacityReservation {
    pub(crate) projected_sandbox_bytes: u64,
    pub(crate) projected_file_count: usize,
    pub(crate) projected_transaction_count: u64,
    pub(crate) next_snapshot_bytes: u64,
}

impl CapacityReservation {
    /// Projected sandbox bytes after the candidate commit.
    #[must_use]
    pub const fn projected_sandbox_bytes(&self) -> u64 {
        self.projected_sandbox_bytes
    }
    /// Projected file count after the candidate commit.
    #[must_use]
    pub const fn projected_file_count(&self) -> usize {
        self.projected_file_count
    }
    /// Projected transaction count after the candidate commit.
    #[must_use]
    pub const fn projected_transaction_count(&self) -> u64 {
        self.projected_transaction_count
    }
    /// Encoded size the candidate snapshot was checked against.
    #[must_use]
    pub const fn next_snapshot_bytes(&self) -> u64 {
        self.next_snapshot_bytes
    }
}

/// Walks the sandbox and sums real file sizes/counts. Directories and
/// containment are validated through [`std::fs::canonicalize`] at entry.
///
/// # Errors
/// HRV-008 on containment failure, HRV-002 on a foreign pointer.
pub fn observe_counters(
    root: impl Into<PathBuf>,
    store_identity: &str,
) -> Result<CapacityCounters, HRV> {
    let root = fs::canonicalize(root.into()).map_err(|_| HRV::ReclamationPathEscapesSandbox)?;
    let mut sandbox_bytes = 0u64;
    let mut file_count = 0usize;
    walk_sizes(&root, &root, &mut sandbox_bytes, &mut file_count)?;

    let mut transaction_count = 0u64;
    let mut head_snapshot_bytes = 0u64;
    if let Some(head) = read_validated_pointer(&root, store_identity)? {
        let head_path = root
            .join(crate::durable::store::GEN_DIR)
            .join(format!("gen-{}.snap", head.generation));
        if let Ok(metadata) = fs::metadata(&head_path) {
            head_snapshot_bytes = metadata.len();
        }
        if let Ok(snapshot) = load_v1_snapshot(&root, head.generation, store_identity) {
            transaction_count = snapshot.index.len() as u64;
        }
    }
    Ok(CapacityCounters {
        sandbox_bytes,
        file_count,
        transaction_count,
        head_snapshot_bytes,
        reclaimable_bytes: 0,
        reclaimable_files: 0,
    })
}

fn walk_sizes(root: &Path, dir: &Path, bytes: &mut u64, files: &mut usize) -> Result<(), HRV> {
    for entry in fs::read_dir(dir).map_err(|_| HRV::ReclamationPathEscapesSandbox)? {
        let entry = entry.map_err(|_| HRV::ReclamationPathEscapesSandbox)?;
        let path = entry.path();
        if !path.starts_with(root) {
            return Err(HRV::ReclamationPathEscapesSandbox);
        }
        let metadata = entry
            .metadata()
            .map_err(|_| HRV::ReclamationPathEscapesSandbox)?;
        if metadata.is_dir() {
            walk_sizes(root, &path, bytes, files)?;
        } else if metadata.is_file() {
            *bytes = bytes
                .checked_add(metadata.len())
                .ok_or(HRV::CapacityPrecheckFailed)?;
            *files = files.checked_add(1).ok_or(HRV::CapacityPrecheckFailed)?;
        }
    }
    Ok(())
}

/// Pure capacity evaluation. Failing closed here means the caller must not
/// publish a pointer, add a fact, consume a permit or delete history.
///
/// # Errors
/// The precise HRV budget code (HRV-025..028) or HRV-029 on arithmetic failure.
pub fn evaluate_commit_capacity(
    counters: CapacityCounters,
    next_snapshot_bytes: u64,
    next_is_new_transaction: bool,
) -> Result<CapacityReservation, HRV> {
    // 1. Single snapshot hard limit.
    if next_snapshot_bytes > MAX_SNAPSHOT_BYTES as u64 {
        return Err(HRV::SnapshotByteBudgetExhausted);
    }
    // 2. Sandbox total: temp candidate and the new generation coexist briefly.
    let projected_sandbox = counters
        .sandbox_bytes
        .checked_add(next_snapshot_bytes)
        .ok_or(HRV::CapacityPrecheckFailed)?;
    if projected_sandbox > MAX_SANDBOX_BYTES {
        return Err(HRV::SandboxByteBudgetExhausted);
    }
    // 3. Per-run file budget.
    let projected_files = counters
        .file_count
        .checked_add(1)
        .ok_or(HRV::CapacityPrecheckFailed)?;
    if projected_files > MAX_FILES_PER_RUN {
        return Err(HRV::FileCountBudgetExhausted);
    }
    // 4. Per-run transaction budget.
    let projected_transactions = if next_is_new_transaction {
        counters
            .transaction_count
            .checked_add(1)
            .ok_or(HRV::CapacityPrecheckFailed)?
    } else {
        counters.transaction_count
    };
    if projected_transactions > MAX_WRITE_TRANSACTIONS {
        return Err(HRV::TransactionCountBudgetExhausted);
    }
    Ok(CapacityReservation {
        projected_sandbox_bytes: projected_sandbox,
        projected_file_count: projected_files,
        projected_transaction_count: projected_transactions,
        next_snapshot_bytes,
    })
}

/// Budget-pressure variant used when the sandbox is full and maintenance is
/// asked to free space. With no proven reclaimable candidate the only legal
/// answer is fail-closed (HRV-032); deleting protected history is HRV-030.
///
/// # Errors
/// HRV-032 when the commit cannot fit and nothing is reclaimable.
pub fn evaluate_budget_pressure(
    counters: CapacityCounters,
    next_snapshot_bytes: u64,
    next_is_new_transaction: bool,
) -> Result<CapacityReservation, HRV> {
    match evaluate_commit_capacity(counters, next_snapshot_bytes, next_is_new_transaction) {
        Ok(reservation) => Ok(reservation),
        Err(code) => {
            if counters.reclaimable_files == 0 {
                Err(HRV::NoReclaimableCandidateUnderBudget)
            } else {
                Err(code)
            }
        }
    }
}

/// The forbidden quota-handling path named explicitly so tests and the gate can
/// assert it is never taken: exhaustion must never prune transaction history.
#[must_use]
pub const fn forbidden_history_deletion_code() -> HRV {
    HRV::CapacityExhaustedHistoryDeletionRejected
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counters(sandbox: u64, files: usize, tx: u64) -> CapacityCounters {
        CapacityCounters {
            sandbox_bytes: sandbox,
            file_count: files,
            transaction_count: tx,
            head_snapshot_bytes: 0,
            reclaimable_bytes: 0,
            reclaimable_files: 0,
        }
    }

    #[test]
    fn snapshot_over_budget_is_hrv_025() {
        let err =
            evaluate_commit_capacity(counters(0, 1, 0), (MAX_SNAPSHOT_BYTES + 1) as u64, true)
                .unwrap_err();
        assert_eq!(err, HRV::SnapshotByteBudgetExhausted);
    }

    #[test]
    fn sandbox_over_budget_is_hrv_026() {
        let err =
            evaluate_commit_capacity(counters(MAX_SANDBOX_BYTES, 10, 0), 1024, true).unwrap_err();
        assert_eq!(err, HRV::SandboxByteBudgetExhausted);
    }

    #[test]
    fn file_budget_is_hrv_027_and_transaction_budget_hrv_028() {
        let err =
            evaluate_commit_capacity(counters(0, MAX_FILES_PER_RUN, 0), 16, true).unwrap_err();
        assert_eq!(err, HRV::FileCountBudgetExhausted);
        let err =
            evaluate_commit_capacity(counters(0, 1, MAX_WRITE_TRANSACTIONS), 16, true).unwrap_err();
        assert_eq!(err, HRV::TransactionCountBudgetExhausted);
    }

    #[test]
    fn pressure_without_reclaimable_candidate_is_hrv_032() {
        let err =
            evaluate_budget_pressure(counters(0, MAX_FILES_PER_RUN, 0), 16, true).unwrap_err();
        assert_eq!(err, HRV::NoReclaimableCandidateUnderBudget);
    }

    #[test]
    fn healthy_counters_reserve_successfully() {
        let reservation = evaluate_commit_capacity(counters(1024, 4, 2), 512, true).unwrap();
        assert_eq!(reservation.projected_file_count(), 5);
        assert_eq!(reservation.projected_transaction_count(), 3);
        assert_eq!(reservation.projected_sandbox_bytes(), 1536);
    }

    #[test]
    fn forbidden_path_keeps_hrv_030_stable() {
        assert_eq!(forbidden_history_deletion_code().code(), "HRV-030");
    }
}
