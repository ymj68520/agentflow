# P40 Classifier TOCTOU Audit

> INTERNAL DRAFT / RELEASE_BLOCKED.

## Non-authority invariant

`classify_bootstrap_admission` and `classify_bootstrap_access` perform unlocked
existence/metadata probes. Their results are observational only:

- `EmptyNoPointer`/`PreparedOnly` never authorize initialization,
- `ReadyForProtectedBootstrap` never authorizes recovery or a write,
- a free lock never grants writer authority,
- a missing pointer never means "no prior transaction",
- a prepared candidate never authorizes an external-effect retry.

Any authoritative decision revalidates inside the reader guard; a stale
classification used across a mutation is caught by the protected re-read.

## Executable TOCTOU cases

CT-01 (observational only), CT-02 (empty ≠ safe init), CT-03 (READY ≠
authority), CT-04 (lock available ≠ writer), CT-05 (no-pointer ≠ no history),
CT-06 (prepared ≠ effect retry), CT-07/08/09 (revalidation windows and damage),
CT-10 (cross-process non-reuse), CT-11 (lock replacement), CT-12 (no authority
verdict). Gate Q-07/Q-08.

## Evidence / blocker

`CLASSIFIER_TOCTOU_REVALIDATION_VERIFIED` (EBV-017..023). Blocker: an unlocked
classifier cannot observe a concurrent mutation atomically; authority still
requires the guarded session.
