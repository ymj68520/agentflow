//! Round39 P0 (`LIVE_PROVIDER_DURABLE_EXECUTION` / `RESOURCE_AUTHORITY`):
//! the persistent projection of live-provider wire consumption. The in-process
//! [`crate::provider_live::LiveRequestLedger`] enforces the request ceiling
//! within one process, but a restart must never refresh consumption that the
//! wire already saw. This module projects every attempt onto the EXISTING
//! persistent global resource ledger vocabulary (`r31.ledger_owner_grant`,
//! `r31.ledger_batch`, `r31.ledger_reserve`, `r31.ledger_send`,
//! `r31.ledger_settle`, `r31.ledger_unknown`) under the host's fixed approved
//! root. No new event kinds, no new dependencies, no second executor.
//!
//! Fail-closed by construction:
//!
//! * when the host has no persistent approved root (offline experiments,
//!   unadmitted roots) NO durable attachment is installed, and every attached
//!   operation refuses `durable_ledger_unavailable` — a live transport built
//!   without an admitted durable authority refuses at the first reserve,
//!   before any wire byte;
//! * a reopen with unsettled reservations persists them as
//!   [`GlobalLedgerEntry::Unknown`] (conservatively consumed, never
//!   refunded) BEFORE any new reservation can be taken;
//! * the experiment ceiling is enforced against DURABLE executed + reserved
//!   totals plus in-flight reservations, so neither a process restart nor a
//!   session switch can restore a spent quota.

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::durable_ledger::{
    GlobalLedgerEntry, GlobalLedgerState, GlobalResourceLedgerStore, ReservationStatus,
};
use crate::durable_run::fact_digest;

/// One request is one unit of the Round39 experiment grant.
pub const LIVE_UNITS_PER_REQUEST: u64 = 1;
/// The durable grant registration identity for the Round24 Owner grant.
pub const LIVE_DURABLE_GRANT_ID: &str = "AF-R24-LIVE-GRANT-001";

fn ledger_open_error(detail: impl Into<String>) -> String {
    format!("durable_ledger_unavailable: {}", detail.into())
}

/// Durable projection attached to one live-request ledger. Serialized behind
/// a mutex so the in-process stage transitions and the durable append order
/// agree.
#[derive(Debug)]
pub struct DurableLiveProjection {
    grant_id: String,
    batch_id: String,
    cap: usize,
    store: GlobalResourceLedgerStore,
    /// Durable request sequence: executed attempts plus every reservation
    /// taken on this batch (including provably-not-sent attempts).
    next_seq: u64,
}

impl DurableLiveProjection {
    /// Opens (or registers) the durable projection for one live experiment
    /// batch under the given approved root. Idempotent registration of the
    /// grant and the batch: reinstalling into the SAME approved root can
    /// never refresh the quota because the durable state is reloaded from
    /// disk, and a different root is not this host's root at all.
    pub fn open(
        approved_root: &std::path::Path,
        grant_id: &str,
        cap: usize,
        experiment_tag: &str,
    ) -> Result<Self, String> {
        let mut store = GlobalResourceLedgerStore::open(approved_root)
            .map_err(|error| ledger_open_error(error.to_string()))?;
        let grant_id = if grant_id.is_empty() {
            LIVE_DURABLE_GRANT_ID.to_owned()
        } else {
            grant_id.to_owned()
        };
        if !store.state().grants.contains_key(&grant_id) {
            store
                .record(GlobalLedgerEntry::OwnerGrant {
                    grant_id: grant_id.clone(),
                    owner_authority: format!("{grant_id} Owner authorization"),
                    limit_units: u64::try_from(cap).unwrap_or(u64::MAX),
                    expires_at_ms: 0,
                    source: "round39 live provider durable projection".to_owned(),
                })
                .map_err(|error| ledger_open_error(error.to_string()))?;
        }
        let batch_id = format!("{grant_id}:{experiment_tag}");
        if !store.state().batches.contains_key(&batch_id) {
            store
                .record(GlobalLedgerEntry::BatchAllocation {
                    grant_id: grant_id.clone(),
                    batch_id: batch_id.clone(),
                    run_id: "live-experiment".to_owned(),
                    units: u64::try_from(cap).unwrap_or(u64::MAX),
                })
                .map_err(|error| ledger_open_error(error.to_string()))?;
        }
        // Reconcile before any new reservation: every reservation of this
        // batch left Open by a previous process (a crash, a forced stop) is
        // persisted as Unknown — conservatively consumed, never refunded.
        let open_ids: Vec<String> = store
            .state()
            .reservations
            .values()
            .filter(|res| res.batch_id == batch_id && res.status == ReservationStatus::Open)
            .map(|res| res.reservation_id.clone())
            .collect();
        for reservation_id in open_ids {
            store
                .record(GlobalLedgerEntry::Unknown {
                    unknown_id: format!("{reservation_id}:reopen"),
                    reservation_id: reservation_id.clone(),
                    run_id: "live-experiment".to_owned(),
                    detail: "reopen with an unsettled live reservation: conservatively consumed"
                        .to_owned(),
                })
                .map_err(|error| ledger_open_error(error.to_string()))?;
        }
        let next_seq = Self::durable_sequence(store.state(), &batch_id);
        Ok(Self {
            grant_id,
            batch_id,
            cap,
            store,
            next_seq,
        })
    }

    /// The next free durable request sequence for this batch: one past the
    /// number of durably committed reservations, so a reopened process never
    /// reuses an already-committed reservation identity (which the P36
    /// idempotency index would rightly reject as a conflict).
    #[must_use]
    pub fn next_free_seq(&self) -> u64 {
        self.next_seq + 1
    }

    fn durable_sequence(state: &GlobalLedgerState, batch_id: &str) -> u64 {
        u64::try_from(
            state
                .reservations
                .values()
                .filter(|res| res.batch_id == batch_id)
                .count(),
        )
        .unwrap_or(u64::MAX)
    }

    /// The durable ceiling check: every attempt that reached the wire
    /// (Send fact present) or was closed conservatively (Unknown) consumes
    /// one unit. Open reservations are in-flight and counted separately by
    /// the caller's in-flight occupancy; settled-zero (provably not sent)
    /// attempts free their unit.
    fn ceiling_refusal(&self, in_flight: usize) -> Option<String> {
        let consumed = self
            .store
            .state()
            .reservations
            .values()
            .filter(|res| res.batch_id == self.batch_id)
            .filter(|res| {
                res.sent_units > 0 || matches!(res.status, ReservationStatus::Unknown { .. })
            })
            .count()
            + in_flight;
        (consumed >= self.cap).then(|| {
            format!(
                "durable_experiment_ceiling: {consumed} of {} durable live attempts already consumed or occupied",
                self.cap
            )
        })
    }

    fn seq_id(&self, seq: u64) -> String {
        format!("{}:r{seq}", self.batch_id)
    }

    /// Durable pre-send reservation. Runs BEFORE the in-process slot is
    /// occupied; the durable append is the authority for the request id.
    pub fn reserve(&mut self, seq: u64, in_flight: usize) -> Result<String, String> {
        if let Some(refusal) = self.ceiling_refusal(in_flight) {
            return Err(refusal);
        }
        let reservation_id = self.seq_id(seq);
        self.store
            .record(GlobalLedgerEntry::Reserve {
                grant_id: self.grant_id.clone(),
                batch_id: self.batch_id.clone(),
                reservation_id: reservation_id.clone(),
                run_id: "live-experiment".to_owned(),
                units: LIVE_UNITS_PER_REQUEST,
                at_ms: now_ms(),
            })
            .map_err(|error| ledger_open_error(error.to_string()))?;
        self.next_seq = self.next_seq.max(seq);
        Ok(reservation_id)
    }

    /// The durable Send fact: the wire attempt is consumed exactly once,
    /// even if the process dies before any response arrives.
    pub fn mark_sent(&mut self, reservation_id: &str) -> Result<(), String> {
        self.store
            .record(GlobalLedgerEntry::Send {
                reservation_id: reservation_id.to_owned(),
                send_id: format!("{reservation_id}:send"),
                run_id: "live-experiment".to_owned(),
                units: LIVE_UNITS_PER_REQUEST,
                at_ms: now_ms(),
            })
            .map_err(|error| ledger_open_error(error.to_string()))?;
        Ok(())
    }

    /// The durable settlement. A reported or unreported sent attempt settles
    /// with its full unit; a provably-not-sent attempt settles at zero (the
    /// reserve share is released by the ledger semantics, never silently).
    pub fn settle(&mut self, reservation_id: &str, usage_class: &str) -> Result<(), String> {
        let actual_units = if usage_class == "not_sent" {
            0
        } else {
            LIVE_UNITS_PER_REQUEST
        };
        self.store
            .record(GlobalLedgerEntry::Settle {
                reservation_id: reservation_id.to_owned(),
                settlement_id: format!("{reservation_id}:settle"),
                run_id: "live-experiment".to_owned(),
                actual_units,
            })
            .map_err(|error| ledger_open_error(error.to_string()))?;
        Ok(())
    }

    /// Sanitized durable evidence for the status surfaces (no secrets).
    pub fn evidence(&self) -> Value {
        let reservations: Vec<Value> = self
            .store
            .state()
            .reservations
            .values()
            .filter(|res| res.batch_id == self.batch_id)
            .map(|res| {
                json!({
                    "reservation_id": res.reservation_id,
                    "reserved_units": res.reserved_units,
                    "sent_units": res.sent_units,
                    "status": match &res.status {
                        ReservationStatus::Open => json!({"class": "open"}),
                        ReservationStatus::Settled { actual_units } => json!({"class": "settled", "actual_units": actual_units}),
                        ReservationStatus::Unknown { detail } => json!({"class": "unknown", "detail": detail}),
                    },
                    "identity_digest": fact_digest(&res.reservation_id),
                })
            })
            .collect();
        json!({
            "grant_id": self.grant_id,
            "batch_id": self.batch_id,
            "cap": self.cap,
            "durable_generation": self.store.generation(),
            "durable_revision": self.store.revision(),
            "durable_reservations": reservations,
            "durable_ceiling_rule": "sent or conservatively retained attempts plus in-flight reservations must fit the cap; reopen never refreshes",
        })
    }
}

fn now_ms() -> u64 {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis()),
    )
    .unwrap_or(u64::MAX)
}

/// The durable attachment of one in-process ledger, behind its own lock.
#[derive(Debug, Default)]
pub struct DurableLiveAttachment {
    inner: Mutex<Option<DurableLiveProjection>>,
}

impl DurableLiveAttachment {
    /// Whether a durable authority is attached.
    #[must_use]
    pub fn is_attached(&self) -> bool {
        self.inner.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Installs the durable projection. Opening an unadmitted root is a hard
    /// error — a live transport that needs durable authority never runs
    /// without it.
    pub fn attach(
        &self,
        approved_root: &std::path::Path,
        grant_id: &str,
        cap: usize,
        experiment_tag: &str,
    ) -> Result<(), String> {
        let projection = DurableLiveProjection::open(approved_root, grant_id, cap, experiment_tag)?;
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "durable poisoned".to_owned())?;
        *guard = Some(projection);
        Ok(())
    }

    /// Runs one closure against the attached projection.
    ///
    /// # Errors
    /// `durable_ledger_unavailable` when no durable authority is attached.
    pub fn with<R>(
        &self,
        f: impl FnOnce(&mut DurableLiveProjection) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "durable poisoned".to_owned())?;
        let projection = guard.as_mut().ok_or_else(|| {
            ledger_open_error("no persistent approved root admitted for this host")
        })?;
        f(projection)
    }

    /// Sanitized durable evidence, or an explicit not-attached marker.
    pub fn evidence(&self) -> Value {
        self.with(|projection| Ok(projection.evidence()))
            .unwrap_or_else(|detail| json!({"durable_attachment": "none", "detail": detail}))
    }
}
