# P43 Security Threats

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Threat model

The F56/T32 matrix (`p43_matrix.rs`) maps every GAV diagnostic to a real test
and evidence level. Principal threats: legacy first-commit bypass, guard-only
authorization, stale-head writes, foreign lock/store identity, raw genesis
reclamation, implicit legacy migration, fixture/helper leakage and hostile
same-UID or power-loss overclaim.

## Non-claims

Cooperative flock does not defend against a hostile process sharing the UID;
the local authority is not a production durable root; no power-loss durability
is demonstrated. These remain explicit blockers (GAV-054..056), not silent
assumptions.
