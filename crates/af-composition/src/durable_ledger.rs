//! Round31 independent persistent resource ledger (`AF-R31-DURABLE-GRANT-001`
//! item 7): global unique Grant ownership across multiple Runs and fresh
//! processes, bounded by the existing P33–P46 local store authority, P35
//! writer guard, and P36 disk-head CAS + idempotency index.
//!
//! Offline fixtures only: zero real Provider calls, zero real MCP calls, zero
//! credential reads. Historical Provider=26 and MCP=5 remain conservative
//! provenance aggregates only.

use crate::durable_codec::{FrameReader, FrameWriter};
use crate::durable_run::{
    DURABLE_GRANT_R31_ID, DURABLE_INITIAL_EPOCH, DURABLE_OWNER_IDENTITY, DURABLE_SUPERVISOR,
    DurableFactReceipt, DurableRunError, FACT_RECORD_TYPE, HISTORICAL_MCP_VERIFIED_TOTAL,
    HISTORICAL_PROVIDER_CONSERVATIVE_TOTAL, ROUND28_MCP_REMAINING_NOT_AUTHORIZED, fact_digest,
};
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, DurableTransactionError, LocalDurableTransactionStore,
    VerifiedLocalBootstrapSession, VerifiedLocalStoreAuthority, resolve_local_store_authority,
};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditRecordCore, AuditStream, AuditStreamKey};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Leaf sandbox directory name for the global resource ledger under an
/// approved experiment root.
pub const GLOBAL_LEDGER_LEAF: &str = "_global_resource_ledger_r31";
/// Store identity for the global resource ledger.
pub const GLOBAL_LEDGER_STORE_ID: &str = "af-r31-global-resource-ledger";
/// Fact kind prefix for global ledger entries.
pub const LEDGER_FACT_PREFIX: &str = "r31.ledger_";

/// Closed vocabulary of global persistent resource ledger events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalLedgerEntry {
    /// Owner-issued grant registration (global unique capacity owner).
    OwnerGrant {
        grant_id: String,
        owner_authority: String,
        limit_units: u64,
        expires_at_ms: u64,
        source: String,
    },
    /// Batch quota carved out of an existing OwnerGrant (NEVER expands grant!).
    BatchAllocation {
        grant_id: String,
        batch_id: String,
        run_id: String,
        units: u64,
    },
    /// Unit reservation against a batch + grant (checked against expiry & quota).
    Reserve {
        grant_id: String,
        batch_id: String,
        reservation_id: String,
        run_id: String,
        units: u64,
        at_ms: u64,
    },
    /// Recorded send against a reservation.
    Send {
        reservation_id: String,
        send_id: String,
        run_id: String,
        units: u64,
        at_ms: u64,
    },
    /// Final settlement of a reservation.
    Settle {
        reservation_id: String,
        settlement_id: String,
        run_id: String,
        actual_units: u64,
    },
    /// Conservative Unknown mark (sent/in-flight, receipt not committed: units
    /// stay conservatively consumed and are never auto-refunded).
    Unknown {
        reservation_id: String,
        unknown_id: String,
        run_id: String,
        detail: String,
    },
}

impl GlobalLedgerEntry {
    /// Stable fact kind token.
    #[must_use]
    pub fn fact_kind(&self) -> &'static str {
        match self {
            Self::OwnerGrant { .. } => "r31.ledger_owner_grant",
            Self::BatchAllocation { .. } => "r31.ledger_batch",
            Self::Reserve { .. } => "r31.ledger_reserve",
            Self::Send { .. } => "r31.ledger_send",
            Self::Settle { .. } => "r31.ledger_settle",
            Self::Unknown { .. } => "r31.ledger_unknown",
        }
    }

    /// Global unique durable identity (P36 idempotency key).
    #[must_use]
    pub fn identity(&self) -> String {
        match self {
            Self::OwnerGrant { grant_id, .. } => format!("r31ledger/grant/{grant_id}"),
            Self::BatchAllocation {
                grant_id, batch_id, ..
            } => format!("r31ledger/batch/{grant_id}/{batch_id}"),
            Self::Reserve { reservation_id, .. } => format!("r31ledger/reserve/{reservation_id}"),
            Self::Send { send_id, .. } => format!("r31ledger/send/{send_id}"),
            Self::Settle { settlement_id, .. } => format!("r31ledger/settle/{settlement_id}"),
            Self::Unknown { unknown_id, .. } => format!("r31ledger/unknown/{unknown_id}"),
        }
    }

    /// Injective length-prefixed material encoding.
    pub fn encode(&self) -> Result<String, DurableRunError> {
        let mut w = FrameWriter::new();
        w.write_str("r31ledger");
        match self {
            Self::OwnerGrant {
                grant_id,
                owner_authority,
                limit_units,
                expires_at_ms,
                source,
            } => {
                w.write_str("owner_grant");
                w.write_str(grant_id);
                w.write_str(owner_authority);
                w.write_u64(*limit_units);
                w.write_u64(*expires_at_ms);
                w.write_str(source);
            }
            Self::BatchAllocation {
                grant_id,
                batch_id,
                run_id,
                units,
            } => {
                w.write_str("batch");
                w.write_str(grant_id);
                w.write_str(batch_id);
                w.write_str(run_id);
                w.write_u64(*units);
            }
            Self::Reserve {
                grant_id,
                batch_id,
                reservation_id,
                run_id,
                units,
                at_ms,
            } => {
                w.write_str("reserve");
                w.write_str(grant_id);
                w.write_str(batch_id);
                w.write_str(reservation_id);
                w.write_str(run_id);
                w.write_u64(*units);
                w.write_u64(*at_ms);
            }
            Self::Send {
                reservation_id,
                send_id,
                run_id,
                units,
                at_ms,
            } => {
                w.write_str("send");
                w.write_str(reservation_id);
                w.write_str(send_id);
                w.write_str(run_id);
                w.write_u64(*units);
                w.write_u64(*at_ms);
            }
            Self::Settle {
                reservation_id,
                settlement_id,
                run_id,
                actual_units,
            } => {
                w.write_str("settle");
                w.write_str(reservation_id);
                w.write_str(settlement_id);
                w.write_str(run_id);
                w.write_u64(*actual_units);
            }
            Self::Unknown {
                reservation_id,
                unknown_id,
                run_id,
                detail,
            } => {
                w.write_str("unknown");
                w.write_str(reservation_id);
                w.write_str(unknown_id);
                w.write_str(run_id);
                w.write_str(detail);
            }
        }
        w.finish()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))
    }

    /// Strict decoder.
    pub fn decode(material: &str) -> Result<Self, DurableRunError> {
        let mut r = FrameReader::new(material)
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        let head = r
            .read_str()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        if head != "r31ledger" {
            return Err(DurableRunError::CodecRejected(format!(
                "expected r31ledger marker, got {head:?}"
            )));
        }
        let kind = r
            .read_str()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        let entry = match kind {
            "owner_grant" => Self::OwnerGrant {
                grant_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                owner_authority: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                limit_units: r
                    .read_u64()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                expires_at_ms: r
                    .read_u64()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                source: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
            },
            "batch" => Self::BatchAllocation {
                grant_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                batch_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                run_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                units: r
                    .read_u64()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
            },
            "reserve" => Self::Reserve {
                grant_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                batch_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                reservation_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                run_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                units: r
                    .read_u64()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                at_ms: r
                    .read_u64()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
            },
            "send" => Self::Send {
                reservation_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                send_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                run_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                units: r
                    .read_u64()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                at_ms: r
                    .read_u64()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
            },
            "settle" => Self::Settle {
                reservation_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                settlement_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                run_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                actual_units: r
                    .read_u64()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
            },
            "unknown" => Self::Unknown {
                reservation_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                unknown_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                run_id: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
                detail: r
                    .read_string()
                    .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
            },
            other => {
                return Err(DurableRunError::CodecRejected(format!(
                    "unknown r31ledger kind {other:?}"
                )));
            }
        };
        r.finish()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        Ok(entry)
    }
}

/// Derived global state of one registered Owner Grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantRecord {
    pub grant_id: String,
    pub owner_authority: String,
    pub limit_units: u64,
    pub expires_at_ms: u64,
    pub source: String,
    pub allocated_batch_units: u64,
    pub committed_units: u64,
}

/// Derived state of one Batch allocation carved from a Grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchRecord {
    pub grant_id: String,
    pub batch_id: String,
    pub run_id: String,
    pub limit_units: u64,
    pub used_units: u64,
}

/// Lifecycle of one Reservation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReservationStatus {
    Open,
    Settled { actual_units: u64 },
    Unknown { detail: String },
}

/// Derived state of one Reservation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservationRecord {
    pub grant_id: String,
    pub batch_id: String,
    pub reservation_id: String,
    pub run_id: String,
    pub reserved_units: u64,
    pub sent_units: u64,
    pub status: ReservationStatus,
}

/// Materialized state of the global persistent resource ledger.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalLedgerState {
    pub grants: BTreeMap<String, GrantRecord>,
    pub batches: BTreeMap<String, BatchRecord>,
    pub reservations: BTreeMap<String, ReservationRecord>,
    pub sends: BTreeMap<String, (String, u64)>,
    pub settlements: BTreeMap<String, (String, u64)>,
    pub historical_provider_conservative_total: u64,
    pub historical_mcp_verified_total: u64,
    pub round28_mcp_remaining_not_authorized: u64,
}

impl GlobalLedgerState {
    /// Recomputes and validates the complete global ledger state from a
    /// sequence of decoded entries. Every invariant is enforced with checked
    /// arithmetic before any disk publish.
    pub fn derive(entries: &[GlobalLedgerEntry]) -> Result<Self, DurableRunError> {
        let mut state = Self {
            historical_provider_conservative_total: HISTORICAL_PROVIDER_CONSERVATIVE_TOTAL,
            historical_mcp_verified_total: HISTORICAL_MCP_VERIFIED_TOTAL,
            round28_mcp_remaining_not_authorized: ROUND28_MCP_REMAINING_NOT_AUTHORIZED,
            ..Self::default()
        };
        for entry in entries {
            state.apply(entry)?;
        }
        Ok(state)
    }

    fn apply(&mut self, entry: &GlobalLedgerEntry) -> Result<(), DurableRunError> {
        match entry {
            GlobalLedgerEntry::OwnerGrant {
                grant_id,
                owner_authority,
                limit_units,
                expires_at_ms,
                source,
            } => {
                if grant_id.is_empty() || owner_authority.is_empty() || *limit_units == 0 {
                    return Err(DurableRunError::LedgerRefused(
                        "owner grant requires non-empty grant_id, owner_authority, and positive limit".into(),
                    ));
                }
                if self.grants.contains_key(grant_id) {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "grant {grant_id:?} is already globally registered; duplicate registration refused"
                    )));
                }
                self.grants.insert(
                    grant_id.clone(),
                    GrantRecord {
                        grant_id: grant_id.clone(),
                        owner_authority: owner_authority.clone(),
                        limit_units: *limit_units,
                        expires_at_ms: *expires_at_ms,
                        source: source.clone(),
                        allocated_batch_units: 0,
                        committed_units: 0,
                    },
                );
            }
            GlobalLedgerEntry::BatchAllocation {
                grant_id,
                batch_id,
                run_id,
                units,
            } => {
                if batch_id.is_empty() || run_id.is_empty() || *units == 0 {
                    return Err(DurableRunError::LedgerRefused(
                        "batch allocation requires non-empty batch_id, run_id, and positive units"
                            .into(),
                    ));
                }
                if self.batches.contains_key(batch_id) {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "batch {batch_id:?} already allocated"
                    )));
                }
                let grant = self.grants.get_mut(grant_id).ok_or_else(|| {
                    DurableRunError::LedgerRefused(format!(
                        "batch {batch_id:?} references unregistered grant {grant_id:?}"
                    ))
                })?;
                // Batch NEVER expands original grant capacity!
                let next_allocated =
                    grant
                        .allocated_batch_units
                        .checked_add(*units)
                        .ok_or_else(|| {
                            DurableRunError::LedgerRefused(
                                "batch allocation arithmetic overflow".into(),
                            )
                        })?;
                if next_allocated > grant.limit_units {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "batch {batch_id:?} ({units}) would exceed grant {grant_id:?} limit {} (already allocated {})",
                        grant.limit_units, grant.allocated_batch_units
                    )));
                }
                grant.allocated_batch_units = next_allocated;
                self.batches.insert(
                    batch_id.clone(),
                    BatchRecord {
                        grant_id: grant_id.clone(),
                        batch_id: batch_id.clone(),
                        run_id: run_id.clone(),
                        limit_units: *units,
                        used_units: 0,
                    },
                );
            }
            GlobalLedgerEntry::Reserve {
                grant_id,
                batch_id,
                reservation_id,
                run_id,
                units,
                at_ms,
            } => {
                if reservation_id.is_empty() || run_id.is_empty() || *units == 0 {
                    return Err(DurableRunError::LedgerRefused(
                        "reservation requires non-empty ids and positive units".into(),
                    ));
                }
                if self.reservations.contains_key(reservation_id) {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "reservation {reservation_id:?} already exists"
                    )));
                }
                let grant = self.grants.get_mut(grant_id).ok_or_else(|| {
                    DurableRunError::LedgerRefused(format!("unknown grant {grant_id:?}"))
                })?;
                if grant.expires_at_ms > 0 && *at_ms >= grant.expires_at_ms {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "grant {grant_id:?} expired at {} (request at {at_ms})",
                        grant.expires_at_ms
                    )));
                }
                let next_committed =
                    grant.committed_units.checked_add(*units).ok_or_else(|| {
                        DurableRunError::LedgerRefused("grant committed units overflow".into())
                    })?;
                if next_committed > grant.limit_units {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "reservation {reservation_id:?} ({units}) exceeds remaining grant {grant_id:?} quota ({} / {})",
                        grant.committed_units, grant.limit_units
                    )));
                }
                if !batch_id.is_empty() {
                    let batch = self.batches.get_mut(batch_id).ok_or_else(|| {
                        DurableRunError::LedgerRefused(format!("unknown batch {batch_id:?}"))
                    })?;
                    if batch.grant_id != *grant_id {
                        return Err(DurableRunError::LedgerRefused(format!(
                            "batch {batch_id:?} belongs to grant {:?}, not {grant_id:?}",
                            batch.grant_id
                        )));
                    }
                    let next_batch = batch.used_units.checked_add(*units).ok_or_else(|| {
                        DurableRunError::LedgerRefused("batch used units overflow".into())
                    })?;
                    if next_batch > batch.limit_units {
                        return Err(DurableRunError::LedgerRefused(format!(
                            "reservation {reservation_id:?} ({units}) exceeds batch {batch_id:?} limit {} (used {})",
                            batch.limit_units, batch.used_units
                        )));
                    }
                    batch.used_units = next_batch;
                }
                grant.committed_units = next_committed;
                self.reservations.insert(
                    reservation_id.clone(),
                    ReservationRecord {
                        grant_id: grant_id.clone(),
                        batch_id: batch_id.clone(),
                        reservation_id: reservation_id.clone(),
                        run_id: run_id.clone(),
                        reserved_units: *units,
                        sent_units: 0,
                        status: ReservationStatus::Open,
                    },
                );
            }
            GlobalLedgerEntry::Send {
                reservation_id,
                send_id,
                run_id,
                units,
                at_ms,
            } => {
                if send_id.is_empty() || *units == 0 {
                    return Err(DurableRunError::LedgerRefused(
                        "send requires non-empty send_id and positive units".into(),
                    ));
                }
                if self.sends.contains_key(send_id) {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "duplicate send_id {send_id:?}"
                    )));
                }
                let res = self.reservations.get_mut(reservation_id).ok_or_else(|| {
                    DurableRunError::LedgerRefused(format!(
                        "send {send_id:?} references unknown reservation {reservation_id:?}"
                    ))
                })?;
                if res.run_id != *run_id {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "send {send_id:?} run {run_id:?} != reservation run {:?}",
                        res.run_id
                    )));
                }
                if res.status != ReservationStatus::Open {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "reservation {reservation_id:?} is already closed"
                    )));
                }
                let grant = self.grants.get(&res.grant_id).ok_or_else(|| {
                    DurableRunError::LedgerRefused(format!("unknown grant {:?}", res.grant_id))
                })?;
                if grant.expires_at_ms > 0 && *at_ms >= grant.expires_at_ms {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "grant {:?} expired at {} before send at {at_ms}",
                        grant.grant_id, grant.expires_at_ms
                    )));
                }
                let next_sent = res
                    .sent_units
                    .checked_add(*units)
                    .ok_or_else(|| DurableRunError::LedgerRefused("send units overflow".into()))?;
                if next_sent > res.reserved_units {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "send {send_id:?} ({units}) exceeds reservation {reservation_id:?} reserved {} (sent {})",
                        res.reserved_units, res.sent_units
                    )));
                }
                res.sent_units = next_sent;
                self.sends
                    .insert(send_id.clone(), (reservation_id.clone(), *units));
            }
            GlobalLedgerEntry::Settle {
                reservation_id,
                settlement_id,
                run_id,
                actual_units,
            } => {
                if settlement_id.is_empty() {
                    return Err(DurableRunError::LedgerRefused(
                        "settlement requires non-empty settlement_id".into(),
                    ));
                }
                if self.settlements.contains_key(settlement_id) {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "duplicate settlement_id {settlement_id:?}"
                    )));
                }
                let res = self.reservations.get_mut(reservation_id).ok_or_else(|| {
                    DurableRunError::LedgerRefused(format!(
                        "settlement {settlement_id:?} references unknown reservation {reservation_id:?}"
                    ))
                })?;
                if res.run_id != *run_id {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "settlement run {run_id:?} != reservation run {:?}",
                        res.run_id
                    )));
                }
                if res.status != ReservationStatus::Open {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "reservation {reservation_id:?} is already settled or unknown"
                    )));
                }
                if *actual_units > res.reserved_units {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "settlement actual_units {actual_units} exceeds reserved {}",
                        res.reserved_units
                    )));
                }
                let refund = res.reserved_units - *actual_units;
                if let Some(grant) = self.grants.get_mut(&res.grant_id) {
                    grant.committed_units = grant.committed_units.saturating_sub(refund);
                }
                if !res.batch_id.is_empty()
                    && let Some(batch) = self.batches.get_mut(&res.batch_id)
                {
                    batch.used_units = batch.used_units.saturating_sub(refund);
                }
                res.status = ReservationStatus::Settled {
                    actual_units: *actual_units,
                };
                self.settlements.insert(
                    settlement_id.clone(),
                    (reservation_id.clone(), *actual_units),
                );
            }
            GlobalLedgerEntry::Unknown {
                reservation_id,
                unknown_id,
                run_id,
                detail,
            } => {
                if unknown_id.is_empty() {
                    return Err(DurableRunError::LedgerRefused(
                        "unknown mark requires non-empty unknown_id".into(),
                    ));
                }
                let res = self.reservations.get_mut(reservation_id).ok_or_else(|| {
                    DurableRunError::LedgerRefused(format!(
                        "unknown mark references unknown reservation {reservation_id:?}"
                    ))
                })?;
                if res.run_id != *run_id {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "unknown mark run {run_id:?} != reservation run {:?}",
                        res.run_id
                    )));
                }
                if res.status != ReservationStatus::Open {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "reservation {reservation_id:?} is already closed"
                    )));
                }
                // Conservative: reserved units remain committed (never refunded!).
                res.status = ReservationStatus::Unknown {
                    detail: detail.clone(),
                };
            }
        }
        Ok(())
    }

    /// Remaining unreserved units on one grant.
    #[must_use]
    pub fn remaining_grant_units(&self, grant_id: &str) -> u64 {
        self.grants
            .get(grant_id)
            .map_or(0, |g| g.limit_units.saturating_sub(g.committed_units))
    }
}

/// Independent persistent global resource ledger store backed by P33–P46
/// local store authority, P35 writer guard, and P36 CAS + idempotency index.
#[derive(Debug)]
pub struct GlobalResourceLedgerStore {
    root: PathBuf,
    store: LocalDurableTransactionStore,
    state: ProtectedAppendState,
    authority: VerifiedLocalStoreAuthority,
    entries: Vec<(String, String, GlobalLedgerEntry)>,
    materialized: GlobalLedgerState,
}

impl GlobalResourceLedgerStore {
    /// R32-only global ledger admission: the ledger root must be exactly the
    /// single canonical root pinned by this HostAuthority. Another directory
    /// cannot clone the same Grant capacity under the same store identity.
    pub fn open_r32(
        approved_root: &Path,
        authority: &crate::durable_takeover::R32HostAuthority,
    ) -> Result<Self, DurableRunError> {
        if authority.root_class() == crate::durable_takeover::HostRootClass::ReadOnlyR31Root {
            return Err(DurableRunError::RunIdentityRejected(
                "read-only R31 root cannot open an R32 global resource ledger".into(),
            ));
        }
        let canonical = std::fs::canonicalize(approved_root).map_err(|_| {
            DurableRunError::SandboxStateRefused("R32 ledger root not canonical".into())
        })?;
        if canonical != authority.approved_root() {
            return Err(DurableRunError::RunIdentityRejected(format!(
                "R32 global ledger root {} != unique approved root {}",
                canonical.display(),
                authority.approved_root().display()
            )));
        }
        Self::open(&canonical)
    }

    /// Opens (or initializes via P41 genesis) the global persistent resource
    /// ledger under `approved_root/_global_resource_ledger_r31`.
    pub fn open(approved_root: &Path) -> Result<Self, DurableRunError> {
        std::fs::create_dir_all(approved_root).map_err(|_| {
            DurableRunError::SandboxStateRefused("ledger parent root not creatable".into())
        })?;
        let canonical_parent = std::fs::canonicalize(approved_root).map_err(|_| {
            DurableRunError::SandboxStateRefused("ledger parent root not canonical".into())
        })?;
        let ledger_root = canonical_parent.join(GLOBAL_LEDGER_LEAF);
        if ledger_root.symlink_metadata().is_ok() && !ledger_root.is_dir() {
            return Err(DurableRunError::RunIdentityRejected(
                "global ledger path is not a directory inside approved root".into(),
            ));
        }
        if !ledger_root.exists() {
            std::fs::create_dir_all(&ledger_root).map_err(|_| {
                DurableRunError::SandboxStateRefused("global ledger dir not creatable".into())
            })?;
        }
        let canonical = std::fs::canonicalize(&ledger_root).map_err(|_| {
            DurableRunError::SandboxStateRefused("global ledger dir not canonical".into())
        })?;
        if canonical.parent() != Some(canonical_parent.as_path()) {
            return Err(DurableRunError::RunIdentityRejected(
                "global ledger path escapes approved root".into(),
            ));
        }
        let request = ledger_genesis_request();
        if !canonical.join("commit.pointer").exists() {
            let record = ledger_writer_record("genesis")?;
            let admission = admit_fresh_genesis(&canonical, &request, record)
                .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
            admission
                .publish(None)
                .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
        }
        Self::reopen(canonical, &request)
    }

    fn reopen(canonical: PathBuf, request: &GenesisRequest) -> Result<Self, DurableRunError> {
        let mut session = VerifiedLocalBootstrapSession::open(
            &canonical,
            ledger_reader_record("bootstrap")?,
            BootstrapLockMode::CooperativeExisting,
        )
        .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
        let observation = session
            .bootstrap_current()
            .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
        let state = observation
            .state()
            .cloned()
            .ok_or_else(|| DurableRunError::Backend("ledger bootstrap returned no state".into()))?;
        let store = observation.into_store_handle().ok_or_else(|| {
            DurableRunError::Backend("ledger bootstrap returned no store handle".into())
        })?;
        let authority = resolve_local_store_authority(&canonical, request)
            .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
        let entries = decode_ledger_entries(&state)?;
        let decoded: Vec<GlobalLedgerEntry> = entries.iter().map(|(_, _, e)| e.clone()).collect();
        let materialized = GlobalLedgerState::derive(&decoded)?;
        Ok(Self {
            root: canonical,
            store,
            state,
            authority,
            entries,
            materialized,
        })
    }

    /// Current materialized state (read-only).
    #[must_use]
    pub fn state(&self) -> &GlobalLedgerState {
        &self.materialized
    }

    /// Current disk generation.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.store.generation()
    }

    /// Current disk revision.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.store.revision()
    }

    /// Sandbox path.
    #[must_use]
    pub fn root_path(&self) -> &Path {
        &self.root
    }

    /// Appends one entry with complete pre-commit validation, safe P35 writer
    /// guard, P43 authority, and P36 CAS + idempotency.
    ///
    /// * Same identity + same material → idempotent replay (`generation` unchanged).
    /// * Same identity + different material → `FactConflict` BEFORE disk write.
    /// * Concurrent handle advancing disk head → P36 CAS `GAV-020` refusal;
    ///   in-memory state AND disk stay consistent with zero partial mutation.
    pub fn record(
        &mut self,
        entry: GlobalLedgerEntry,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        let identity = entry.identity();
        let fact_kind = entry.fact_kind();
        let material = entry.encode()?;

        // Step 1: idempotency / conflict pre-check.
        if let Some((_, existing_material, _)) =
            self.entries.iter().find(|(id, _, _)| id == &identity)
        {
            if existing_material == &material {
                return Ok(DurableFactReceipt {
                    identity,
                    outcome: "IDEMPOTENT_REPLAY_EXISTING_COMMIT".to_owned(),
                    generation: self.store.generation(),
                    state_revision: self.store.revision(),
                });
            }
            return Err(DurableRunError::FactConflict(format!(
                "global ledger identity {identity:?} already committed with different material"
            )));
        }

        // Step 2: pre-commit business & invariant validation BEFORE touching stream/disk.
        let mut candidate_entries: Vec<GlobalLedgerEntry> =
            self.entries.iter().map(|(_, _, e)| e.clone()).collect();
        candidate_entries.push(entry.clone());
        let next_materialized = GlobalLedgerState::derive(&candidate_entries)?;

        // Step 3: stage on a CLONE of `self.state` (never mem::replace).
        let digest = fact_digest(&material);
        let reference = PrimaryEvidenceRef::new(
            "BudgetUsageEvidence",
            "af-effect-runtime",
            &material,
            &digest,
        )
        .map_err(|error| DurableRunError::Backend(format!("evidence_ref_{error}")))?;
        let record = AuditRecordCore {
            record_type: FACT_RECORD_TYPE.to_string(),
            primary_evidence_refs: vec![reference],
            narrative_category: fact_kind.to_string(),
            idempotency_key: identity.clone(),
        };
        let (mut next_stream, next_ledger) = self.state.clone().into_parts();
        let expected_head = next_stream.head();
        let _ = next_stream
            .append(expected_head.as_ref(), "af-r31-ledger-writer", record)
            .map_err(|error| DurableRunError::Backend(format!("stream_append_{error}")))?;
        let next_state = ProtectedAppendState::new(next_stream, next_ledger);

        // Step 4: acquire P35 writer guard safely.
        let guard = LocalKernelWriterGuard::acquire(&self.root, ledger_writer_record("commit")?)
            .map_err(|error| {
                DurableRunError::WriterGuardUnavailable(format!(
                    "ledger writer guard unavailable: {error:?}"
                ))
            })?;
        let expected_revision = Some(self.store.revision());

        // Step 5: atomic P43 + P36 CAS commit.
        let receipt = self
            .store
            .commit_with_local_store_authority(
                &self.authority,
                &guard,
                &next_state,
                &identity,
                expected_revision,
                DURABLE_INITIAL_EPOCH,
            )
            .map_err(|error: DurableTransactionError| {
                DurableRunError::Backend(error.code().to_owned())
            });
        drop(guard);
        let receipt = receipt?;

        // Step 6: publish into handle memory state ONLY after P36 succeeds.
        if receipt.outcome.as_str() == "ORIGINAL_COMMIT" {
            self.state = next_state;
            self.entries.push((identity.clone(), material, entry));
            self.materialized = next_materialized;
        }
        Ok(DurableFactReceipt {
            identity,
            outcome: receipt.outcome.as_str().to_string(),
            generation: receipt.generation,
            state_revision: receipt.state_revision,
        })
    }
}

fn ledger_genesis_request() -> GenesisRequest {
    let mut w = FrameWriter::new();
    w.write_str("r31-global-resource-ledger-genesis");
    w.write_str(DURABLE_GRANT_R31_ID);
    w.write_str(GLOBAL_LEDGER_STORE_ID);
    let genesis_digest = fact_digest(&w.finish().unwrap_or_default());
    GenesisRequest {
        store_namespace: "r31-global-ledger-namespace".to_owned(),
        store_identity: GLOBAL_LEDGER_STORE_ID.to_owned(),
        owner_identity: DURABLE_OWNER_IDENTITY.to_owned(),
        test_run_id: "r31-global-ledger".to_owned(),
        initial_epoch: DURABLE_INITIAL_EPOCH,
        canonical_material: genesis_digest,
    }
}

fn ledger_writer_record(label: &str) -> Result<WriterLockRecord, DurableRunError> {
    WriterLockRecord::new(
        &format!("r31-ledger-{label}"),
        DURABLE_SUPERVISOR,
        GLOBAL_LEDGER_STORE_ID,
        DURABLE_OWNER_IDENTITY,
        &format!("r31-ledger-{label}-start"),
        LocalWriterEpoch::from_u64(DURABLE_INITIAL_EPOCH),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .map_err(|error| DurableRunError::WriterGuardUnavailable(format!("writer_record_{error:?}")))
}

fn ledger_reader_record(scope: &str) -> Result<ReaderLockRecord, DurableRunError> {
    ReaderLockRecord::new(
        GLOBAL_LEDGER_STORE_ID,
        DURABLE_OWNER_IDENTITY,
        &format!("r31-ledger-{scope}"),
        scope,
        std::process::id(),
    )
    .map_err(|error| DurableRunError::Backend(format!("reader_record_{error:?}")))
}

fn decode_ledger_entries(
    state: &ProtectedAppendState,
) -> Result<Vec<(String, String, GlobalLedgerEntry)>, DurableRunError> {
    let mut out = Vec::new();
    for record in state.stream().records() {
        if !record
            .core
            .narrative_category
            .starts_with(LEDGER_FACT_PREFIX)
        {
            return Err(DurableRunError::FactContinuity(format!(
                "global ledger seq {} carries foreign narrative {:?}",
                record.envelope.seq.raw(),
                record.core.narrative_category
            )));
        }
        let Some(reference) = record.core.primary_evidence_refs.first() else {
            return Err(DurableRunError::FactContinuity(format!(
                "global ledger seq {} has no evidence reference",
                record.envelope.seq.raw()
            )));
        };
        let material = reference.identity_reference.clone();
        if fact_digest(&material) != reference.evidence_digest.as_hex() {
            return Err(DurableRunError::FactContinuity(format!(
                "global ledger seq {} evidence digest mismatch",
                record.envelope.seq.raw()
            )));
        }
        let entry = GlobalLedgerEntry::decode(&material)?;
        if entry.identity() != record.core.idempotency_key {
            return Err(DurableRunError::FactContinuity(format!(
                "global ledger seq {} identity mismatch",
                record.envelope.seq.raw()
            )));
        }
        out.push((record.core.idempotency_key.clone(), material, entry));
    }
    Ok(out)
}

#[allow(dead_code)]
fn _unused_stream_ref() -> Option<AuditStream> {
    let key = AuditStreamKey::new(
        "boundary-p41-genesis",
        "genesis-empty-state",
        "retain-standard",
    )
    .ok()?;
    Some(AuditStream::new(key))
}
