# P41-03 Fresh-Namespace Admission

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`durable/genesis/admission.rs` (`admit_fresh_genesis`,
`VerifiedFreshNamespace`, `GenesisAdmission`), `gnv.rs` GNV-001..008.

## Previous gap
There was no sealed, non-forgeable admission token separating an
observational hint from the authority to create a store (GAP-P41-01,
GAP-P41-04).

## Implementation
`admit_fresh_genesis` validates the explicit provenance-carrying
`GenesisRequest`, inspects all durable material, classifies conflict, then
establishes the stable lock and re-inspects under it to close the
check-then-create window. `VerifiedFreshNamespace` and `GenesisAdmission` have
no public constructor and no conversion from `ObservedStoreHint`. A foreign
owner is GNV-038; unexplained material is GNV-007; a partial namespace is
GNV-025.

## Actual test
`p41_genesis_entry::{gap04_owner_marker_is_not_initialization_authority,happy_path_publishes_one_coherent_genesis}`,
`p41_lock_object::lk05_owner_marker_mismatch_refused`.

## Evidence level
`LOCAL_GENESIS_ADMISSION_VERIFIED`.

## Residual blocker
Admission is local and test-only; it is not a production identity or
capability (GNV-054).
