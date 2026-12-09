//! Permitted dedicated --test target for the poisoned-worker observation
//! counterexample previously diagnosed through a legacy --lib invocation.
//! The debug-only fault seam is contained by this process; no business run,
//! provider, MCP or network is executed.

use af_composition::{ExecutionFacility, MonotonicClock};

#[test]
fn r39_poisoned_observation_is_unavailable_not_zero() {
    let facility = ExecutionFacility::install_global(MonotonicClock::system())
        .expect("install isolated facility for the dedicated test process");
    let healthy = facility.view();
    assert!(healthy.observation_available);
    assert_eq!(healthy.worker_threads.len(), 4);

    let poison = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        facility.poison_observation_lock_for_test();
    }));
    assert!(poison.is_err(), "the contained panic poisons the lock");

    let view = facility.view();
    assert!(
        !view.observation_available,
        "the poisoned observation reports unavailable, never real zeroes"
    );
    assert_eq!(
        view.worker_threads.len(),
        0,
        "an unavailable view never fabricates worker rows or numeric observations"
    );
}
