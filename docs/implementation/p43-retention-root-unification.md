# P43 Retention Root Unification

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Single engine rule

Before P43 the gen-1 retention rule lived in a P42 caller wrapper, leaving a
theoretical raw-engine bypass. P43 moves the rule into
`reclamation.rs`: the same generation-1 exclusion applies to every plan and
execute call regardless of caller, guard construction or plan reuse.

## Reader pins

Reader pins still protect business generations 2..N through the existing
ten-predicate proof. They are never needed to protect gen-1. A stale plan
replayed after the head advances is rejected (HRV-011) while gen-1 remains
retained.

## Evidence

- `p38_reader_reclamation`, `p38_quiescence` and the
  `reader-reclamation-coordination-closure` gate pass unchanged on the
  genesis-backed stores.
