# P41-12 Security Threat Matrix

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
`p41_matrix.rs` (F56 fault rows, T32 threat rows), `gnv.rs` GNV-054..056.

## Previous gap
Genesis authority, lock identity and publication needed an explicit threat
mapping rather than implicit trust.

## Implementation
Each of the 56 GNV diagnostics maps 1:1 to a fault row carrying its
namespace/identity/lock/publication/ACK state, a real test reference, an
oracle group and an evidence level. Thirty-two threat rows cover the §15.2
attack surface: empty-hint promotion, double initialization, foreign owner,
lock replacement, ACK loss, legacy fabrication, capacity failure and the
governance overclaims. Governance rows are non-claims.

## Actual test
`p41_matrix` unit tests (56 unique diagnostics, F56/T32 dimensions, every
threat row referenced); gate-33 structural verdicts S-01..S-03.

## Evidence level
`STRUCTURAL_VERIFIED` for the matrix; `HOSTILE_GENESIS_TAMPERING_UNVERIFIED`
and `POWER_LOSS_GENESIS_DURABILITY_UNVERIFIED` for the residual rows.

## Residual blocker
Hostile same-UID isolation needs OS mandatory access control; power-loss
durability needs a block-device experiment; both remain out of scope.
