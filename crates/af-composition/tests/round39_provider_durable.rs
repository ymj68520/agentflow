//! Round39 P0 (`LIVE_PROVIDER_DURABLE_EXECUTION` / `RESOURCE_AUTHORITY`)
//! offline targeted suite for the durable live-consumption projection. It
//! exercises the REAL in-process ledger boundary (`reserve` → `mark_sent` →
//! `settle`) with the durable projection attached to an isolated admitted
//! test root — zero network, zero credentials, zero provider calls.
//!
//! Covered:
//! * sent consumption survives a simulated restart (a fresh ledger attached
//!   to the SAME durable root counts the same durable units);
//! * the durable ceiling refuses the next request when durable attempts are
//!   consumed, even though the fresh in-process counters are zero;
//! * an unsettled reservation is reconciled to Unknown on reopen and keeps
//!   its consumption (never refunded);
//! * a provably-not-sent attempt settles at zero and frees exactly its slot;
//! * reserve-before-send occupancy is durable: the reservation exists on
//!   disk before any Send fact.

use std::path::{Path, PathBuf};

use af_composition::provider_live::{LiveRequestLedger, LiveUsage};

fn sandbox(name: &str) -> PathBuf {
    let root = Path::new("target/r39-provider-durable-tests").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox created");
    root
}

fn attach(root: &Path, tag: &str) -> LiveRequestLedger {
    let ledger = LiveRequestLedger::with_cap(2);
    ledger
        .attach_durable_projection(root, tag)
        .expect("attach durable projection");
    ledger
}

#[test]
fn r39_durable_consumption_survives_restart_and_never_refreshes() {
    let root = sandbox("restart");

    // First "process": one request is sent and settled as reported.
    let first = attach(&root, "r39-restart");
    let reservation = first.reserve(256).expect("first reserve");
    first.mark_sending(&reservation).expect("sending");
    first.mark_sent(&reservation).expect("sent");
    first
        .settle(
            &reservation,
            LiveUsage::Reported {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
            },
            "http_200",
            Some(64),
            Some("stop"),
            256,
        )
        .expect("settle");
    assert_eq!(first.executed_requests(), 1);

    // Simulated restart: fresh in-process counters, SAME durable root.
    let reopened = attach(&root, "r39-restart");
    assert_eq!(reopened.executed_requests(), 0, "memory restarts at zero");

    // The durable ceiling still accounts the settled attempt: with cap 2,
    // exactly ONE more attempt fits; the second one after it must refuse
    // even though the in-process executed counter is only 1.
    let second = reopened.reserve(256).expect("second durable attempt fits");
    reopened.mark_sent(&second).expect("second sent");
    reopened
        .settle(
            &second,
            LiveUsage::Unreported,
            "response_timeout",
            None,
            None,
            256,
        )
        .expect("second settle");
    let refusal = reopened.reserve(256).expect_err("durable ceiling refuses");
    assert!(
        matches!(refusal, af_composition::provider::ProviderFailure::OverLimit { field } if field == "durable_experiment_request_budget"),
        "expected durable ceiling refusal, got {refusal:?}"
    );

    // Durable evidence shows both settled attempts with their real units.
    let evidence = reopened.durable_evidence();
    let reservations = evidence["durable_reservations"].as_array().unwrap();
    assert_eq!(reservations.len(), 2);
    assert!(reservations.iter().all(|row| row["sent_units"] == 1));
    assert!(
        reservations
            .iter()
            .all(|row| row["status"]["class"] == "settled")
    );
}

#[test]
fn r39_durable_reopen_reconciles_unsettled_to_unknown_consumed() {
    let root = sandbox("unknown");

    // A reservation is sent but never settled (process crash window).
    let first = attach(&root, "r39-unknown");
    let reservation = first.reserve(128).expect("reserve");
    first.mark_sent(&reservation).expect("sent");
    drop(first); // simulated crash: no settle.

    // Reopen reconciles the Open reservation to Unknown — conservatively
    // consumed, never refunded. Cap 2: one attempt remains.
    let reopened = attach(&root, "r39-unknown");
    let evidence = reopened.durable_evidence();
    let row = &evidence["durable_reservations"][0];
    assert_eq!(row["status"]["class"], "unknown");
    assert_eq!(row["sent_units"], 1);

    // The Unknown attempt still consumes: only one further attempt fits.
    let second = reopened.reserve(128).expect("one remaining attempt");
    reopened.mark_sent(&second).expect("second sent");
    reopened
        .settle(
            &second,
            LiveUsage::Unreported,
            "response_timeout",
            None,
            None,
            128,
        )
        .expect("second settle");
    assert!(
        reopened.reserve(128).is_err(),
        "unknown consumption retained"
    );
}

#[test]
fn r39_durable_not_sent_settles_zero_and_frees_slot() {
    let root = sandbox("not-sent");
    let ledger = attach(&root, "r39-notsent");

    // A provably-not-sent attempt: reserved, then settled NotSent without a
    // Send fact (connect failure before any wire byte).
    let reservation = ledger.reserve(64).expect("reserve");
    ledger.mark_not_sent(&reservation).expect("not sent");
    ledger
        .settle(
            &reservation,
            LiveUsage::NotSent,
            "connect_error",
            None,
            None,
            64,
        )
        .expect("settle zero");

    let evidence = ledger.durable_evidence();
    let row = &evidence["durable_reservations"][0];
    assert_eq!(row["sent_units"], 0);
    assert_eq!(row["status"]["class"], "settled");
    assert_eq!(row["status"]["actual_units"], 0);

    // The freed slot is reusable: both further attempts fit under cap 2.
    for _ in 0..2 {
        let next = ledger.reserve(64).expect("freed slot reusable");
        ledger.mark_sent(&next).expect("sent");
        ledger
            .settle(
                &next,
                LiveUsage::Unreported,
                "response_timeout",
                None,
                None,
                64,
            )
            .expect("settle");
    }
    assert!(
        ledger.reserve(64).is_err(),
        "cap reached after two real sends"
    );
}

#[test]
fn r39_durable_reservation_is_on_disk_before_send() {
    let root = sandbox("pre-send");
    let ledger = attach(&root, "r39-presend");
    let reservation = ledger.reserve(64).expect("reserve");
    // Before any Send fact the durable reservation already exists as Open:
    // the occupancy is durable at the pre-send boundary, not only after a
    // response arrives.
    let evidence = ledger.durable_evidence();
    let row = &evidence["durable_reservations"][0];
    assert_eq!(row["status"]["class"], "open");
    assert_eq!(row["sent_units"], 0);
    assert_eq!(row["reserved_units"], 1);
    ledger.mark_sent(&reservation).expect("sent");
    let evidence = ledger.durable_evidence();
    assert_eq!(evidence["durable_reservations"][0]["sent_units"], 1);
}
