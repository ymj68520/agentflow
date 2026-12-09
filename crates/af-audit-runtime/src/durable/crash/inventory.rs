//! P34 commit-pointer crash window inventory (spec §4).
//!
//! Every row is derived from an audit of the actual P33
//! `LocalFileTransactionStorePrototype::commit` source, not from an assumed
//! ideal sequence. The five filesystem-contract tokens name distinct
//! properties: an atomic namespace replacement never implies file data or
//! directory entry durability, and only the application ACK after every sync
//! carries the local commit contract. Power-loss recovery stays unverified.

/// Filesystem contract distinction tokens (spec §4.2).
pub mod contract {
    /// POSIX rename atomically replaced the directory entry.
    pub const ATOMIC_NAMESPACE_REPLACEMENT: &str = "ATOMIC_NAMESPACE_REPLACEMENT";
    /// `fsync`/`sync_all` on the data file returned.
    pub const FILE_DATA_SYNC_COMPLETED: &str = "FILE_DATA_SYNC_COMPLETED";
    /// `fsync` on the directory fd returned.
    pub const DIRECTORY_ENTRY_SYNC_COMPLETED: &str = "DIRECTORY_ENTRY_SYNC_COMPLETED";
    /// The application returned the local commit ACK.
    pub const APPLICATION_COMMIT_ACK_RETURNED: &str = "APPLICATION_COMMIT_ACK_RETURNED";
    /// Real power-loss recovery (never claimed by this experiment).
    pub const POWER_LOSS_RECOVERY_VERIFIED: &str = "POWER_LOSS_RECOVERY_VERIFIED";
}

/// One audited crash-window row (ten attributes per spec §4.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashWindowRow {
    /// Protocol stage name.
    pub stage: &'static str,
    /// The actual filesystem operation observed in source.
    pub filesystem_operation: &'static str,
    /// Observable store state before the operation.
    pub before_state: &'static str,
    /// Observable store state after the operation.
    pub after_state: &'static str,
    /// The sync requirement at this stage.
    pub sync_requirement: &'static str,
    /// Whether the authoritative pointer is published.
    pub published_pointer: bool,
    /// Whether an ACK is visible to the client.
    pub ack_visibility: &'static str,
    /// The recovery verdict a new process can reach.
    pub possible_recovery_verdict: &'static str,
    /// What the controlled experiment can and cannot prove here.
    pub experiment_boundary: &'static str,
    /// The evidence level produced.
    pub evidence_level: &'static str,
}

/// The audited stage inventory, in the exact order of `commit()` (store.rs).
#[must_use]
pub fn crash_window_inventory() -> Vec<CrashWindowRow> {
    vec![
        CrashWindowRow {
            stage: "candidate_encode",
            filesystem_operation: "in-memory LocalDurableSnapshotV0::encode (no I/O)",
            before_state: "previous pointer intact",
            after_state: "encoded bytes held in process memory",
            sync_requirement: "none",
            published_pointer: false,
            ack_visibility: "none",
            possible_recovery_verdict: "LOCAL_RECOVERY_NOT_COMMITTED_WITH_EVIDENCE",
            experiment_boundary: "kill here proves only absence of any file effect",
            evidence_level: "CONTROLLED_CHILD_TERMINATION_OBSERVED",
        },
        CrashWindowRow {
            stage: "temp_file_write",
            filesystem_operation: "File::create(tmp/gen-N.tmp) + write_all",
            before_state: "no temp candidate",
            after_state: "private temp candidate exists, unsynced",
            sync_requirement: "data sync pending",
            published_pointer: false,
            ack_visibility: "none",
            possible_recovery_verdict: "LOCAL_RECOVERY_PREPARED_ONLY",
            experiment_boundary: "orphan temp is never a committed fact",
            evidence_level: "CONTROLLED_CHILD_TERMINATION_OBSERVED",
        },
        CrashWindowRow {
            stage: "file_sync",
            filesystem_operation: "file.sync_all() on the temp fd",
            before_state: "temp data may sit in page cache",
            after_state: "temp file data synced",
            sync_requirement: contract::FILE_DATA_SYNC_COMPLETED,
            published_pointer: false,
            ack_visibility: "none",
            possible_recovery_verdict: "LOCAL_RECOVERY_PREPARED_ONLY",
            experiment_boundary: "synced temp still has no directory entry in generations/",
            evidence_level: "LOCAL_SYNC_SEQUENCE_OBSERVED",
        },
        CrashWindowRow {
            stage: "generation_rename",
            filesystem_operation: "fs::rename(tmp, generations/gen-N.snap); pre-existing target rejected",
            before_state: "immutable generation absent",
            after_state: "generation entry replaced atomically",
            sync_requirement: contract::ATOMIC_NAMESPACE_REPLACEMENT,
            published_pointer: false,
            ack_visibility: "none",
            possible_recovery_verdict: "LOCAL_RECOVERY_PREPARED_ONLY (orphan generation)",
            experiment_boundary: "rename atomicity is a namespace property, not durability",
            evidence_level: "CONTROLLED_CHILD_TERMINATION_OBSERVED",
        },
        CrashWindowRow {
            stage: "generation_dir_sync",
            filesystem_operation: "File::open(gen_dir).sync_all()",
            before_state: "rename may be unsynced in the directory",
            after_state: "generation directory entry synced",
            sync_requirement: contract::DIRECTORY_ENTRY_SYNC_COMPLETED,
            published_pointer: false,
            ack_visibility: "none",
            possible_recovery_verdict: "LOCAL_RECOVERY_PREPARED_ONLY (orphan generation)",
            experiment_boundary: "orphan generation still cannot self-promote to committed",
            evidence_level: "LOCAL_SYNC_SEQUENCE_OBSERVED",
        },
        CrashWindowRow {
            stage: "pointer_candidate_write",
            filesystem_operation: "fs::write(tmp/commit.pointer)",
            before_state: "no pointer candidate",
            after_state: "pointer candidate private in tmp/",
            sync_requirement: "data sync pending",
            published_pointer: false,
            ack_visibility: "none",
            possible_recovery_verdict: "previous pointer remains authoritative",
            experiment_boundary: "old valid pointer is retained until the atomic swap",
            evidence_level: "LOCAL_FILE_IO_OBSERVED",
        },
        CrashWindowRow {
            stage: "pointer_candidate_sync",
            filesystem_operation: "File::open(pointer tmp).sync_all()",
            before_state: "pointer bytes may sit in page cache",
            after_state: "pointer candidate data synced",
            sync_requirement: contract::FILE_DATA_SYNC_COMPLETED,
            published_pointer: false,
            ack_visibility: "none",
            possible_recovery_verdict: "previous pointer remains authoritative",
            experiment_boundary: "a synced private candidate is still unpublished",
            evidence_level: "LOCAL_SYNC_SEQUENCE_OBSERVED",
        },
        CrashWindowRow {
            stage: "pointer_rename",
            filesystem_operation: "fs::rename(tmp/commit.pointer, commit.pointer)",
            before_state: "previous pointer authoritative",
            after_state: "new pointer atomically visible",
            sync_requirement: contract::ATOMIC_NAMESPACE_REPLACEMENT,
            published_pointer: true,
            ack_visibility: "not yet returned",
            possible_recovery_verdict: "LOCAL_RECOVERY_COMMITTED with sync uncertainty",
            experiment_boundary: "pointer visible before root dir sync: SYNC_SEQUENCE_INCOMPLETE",
            evidence_level: "CONTROLLED_CHILD_TERMINATION_OBSERVED",
        },
        CrashWindowRow {
            stage: "final_directory_sync",
            filesystem_operation: "File::open(root).sync_all()",
            before_state: "pointer rename may be unsynced in root dir",
            after_state: "root directory entry synced",
            sync_requirement: contract::DIRECTORY_ENTRY_SYNC_COMPLETED,
            published_pointer: true,
            ack_visibility: "not yet returned",
            possible_recovery_verdict: "LOCAL_RECOVERY_COMMITTED; ACK may still be unknown",
            experiment_boundary: "full local sync contract met; power-loss still unverified",
            evidence_level: "LOCAL_SYNC_SEQUENCE_OBSERVED",
        },
        CrashWindowRow {
            stage: "ack_return",
            filesystem_operation: "in-process receipt construction and return",
            before_state: "all syncs completed",
            after_state: "client observes ACK",
            sync_requirement: contract::APPLICATION_COMMIT_ACK_RETURNED,
            published_pointer: true,
            ack_visibility: "LOCAL_COMMIT_ACK_RETURNED",
            possible_recovery_verdict: "LOCAL_RECOVERY_COMMITTED",
            experiment_boundary: "ACK is volatile; a killed client keeps the durable commit",
            evidence_level: "CONTROLLED_CHILD_RECOVERY_OBSERVED",
        },
    ]
}

/// The barrier phases that bracket each audited stage.
#[must_use]
pub fn stage_to_barriers() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("temp_file_write", "BEFORE_TEMP_WRITE", "AFTER_TEMP_WRITE"),
        ("file_sync", "BEFORE_FILE_SYNC", "AFTER_FILE_SYNC"),
        (
            "generation_rename",
            "BEFORE_GENERATION_RENAME",
            "AFTER_GENERATION_RENAME",
        ),
        (
            "generation_dir_sync",
            "AFTER_GENERATION_RENAME",
            "AFTER_GENERATION_DIR_SYNC",
        ),
        (
            "pointer_candidate_write",
            "AFTER_GENERATION_DIR_SYNC",
            "AFTER_POINTER_WRITE",
        ),
        (
            "pointer_candidate_sync",
            "AFTER_POINTER_WRITE",
            "AFTER_POINTER_FILE_SYNC",
        ),
        (
            "pointer_rename",
            "BEFORE_POINTER_RENAME",
            "AFTER_POINTER_RENAME",
        ),
        (
            "final_directory_sync",
            "BEFORE_FINAL_DIRECTORY_SYNC",
            "AFTER_FINAL_DIRECTORY_SYNC",
        ),
        ("ack_return", "BEFORE_ACK", "AFTER_ACK_OBSERVED"),
    ]
}
