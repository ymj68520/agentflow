//! Atomic Admission Reservation (v6 L3642; SPEC P9 §7): worker-slot
//! capacity cannot be over-committed, one ticket holds at most one valid
//! placement, and reservations have an explicit lifecycle. The model is
//! single-process with a single CAS-like mutation point (all mutators run
//! under deterministic test scheduling), not a distributed lock service.

use crate::identity::ReservationId;
use af_worker_protocol::WorkerId;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationState {
    Held,
    Confirmed,
    Released,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapacityReservation {
    pub id: ReservationId,
    pub ticket_key: String,
    pub worker: WorkerId,
    pub slots: u32,
    pub state: ReservationState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionDenial {
    OverCommit {
        worker: String,
        free: u32,
        requested: u32,
    },
    TicketAlreadyPlaced {
        ticket_key: String,
    },
    UnknownReservation,
    AlreadyConfirmed,
}

/// Per-worker slot pool plus ticket-level single-placement rule.
#[derive(Debug, Clone, Default)]
pub struct AdmissionController {
    total: BTreeMap<String, u32>,
    reservations: Vec<CapacityReservation>,
}

impl AdmissionController {
    pub fn declare_worker(&mut self, worker: &WorkerId, slots: u32) {
        self.total.insert(worker.0.clone(), slots);
    }

    fn used(&self, worker: &WorkerId) -> u32 {
        self.reservations
            .iter()
            .filter(|r| &r.worker == worker && r.state != ReservationState::Released)
            .map(|r| r.slots)
            .sum()
    }

    /// Duplicate requests for the same ticket reuse the existing
    /// reservation (capacity is not consumed twice).
    pub fn reserve(
        &mut self,
        ticket_key: &str,
        worker: &WorkerId,
        slots: u32,
    ) -> Result<CapacityReservation, AdmissionDenial> {
        if let Some(existing) = self.active_for_ticket(ticket_key).cloned() {
            return Ok(existing);
        }
        let total = *self
            .total
            .get(&worker.0)
            .ok_or(AdmissionDenial::OverCommit {
                worker: worker.0.clone(),
                free: 0,
                requested: slots,
            })?;
        let used = self.used(worker);
        let free = total.saturating_sub(used);
        if slots > free {
            return Err(AdmissionDenial::OverCommit {
                worker: worker.0.clone(),
                free,
                requested: slots,
            });
        }
        let reservation = CapacityReservation {
            id: ReservationId(format!("reservation/{ticket_key}")),
            ticket_key: ticket_key.to_owned(),
            worker: worker.clone(),
            slots,
            state: ReservationState::Held,
        };
        self.reservations.push(reservation.clone());
        Ok(reservation)
    }

    pub fn confirm(&mut self, ticket_key: &str) -> Result<(), AdmissionDenial> {
        let index = self
            .reservations
            .iter()
            .position(|r| r.ticket_key == ticket_key && r.state != ReservationState::Released)
            .ok_or(AdmissionDenial::UnknownReservation)?;
        if self.reservations[index].state == ReservationState::Confirmed {
            Err(AdmissionDenial::AlreadyConfirmed)
        } else {
            self.reservations[index].state = ReservationState::Confirmed;
            Ok(())
        }
    }

    /// Releases on cancel/crash before dispatch completes.
    pub fn release(&mut self, ticket_key: &str) -> Result<(), AdmissionDenial> {
        let index = self
            .reservations
            .iter()
            .position(|r| r.ticket_key == ticket_key && r.state != ReservationState::Released)
            .ok_or(AdmissionDenial::UnknownReservation)?;
        self.reservations[index].state = ReservationState::Released;
        Ok(())
    }

    #[must_use]
    pub fn active_for_ticket(&self, ticket_key: &str) -> Option<&CapacityReservation> {
        self.reservations
            .iter()
            .find(|r| r.ticket_key == ticket_key && r.state != ReservationState::Released)
    }

    #[must_use]
    pub fn free_slots(&self, worker: &WorkerId) -> u32 {
        self.total
            .get(&worker.0)
            .map_or(0, |total| total.saturating_sub(self.used(worker)))
    }

    #[must_use]
    pub fn reservations(&self) -> &[CapacityReservation] {
        &self.reservations
    }
}
