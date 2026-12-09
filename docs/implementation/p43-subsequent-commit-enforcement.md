# P43 Subsequent Commit Enforcement

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Re-validation on every commit

P43 removes any first-commit exemption. Each call to
`commit_with_local_store_authority` re-runs the authority revalidation. The
sealed token carries the bound root, store identity, proof digest and lock
identity, so a long-lived handle cannot bypass lineage after the store moves.

## Generation model

Genesis permanently occupies generation 1 (revision 1). Business facts start at
generation 2. Replay stays idempotent through the durable transaction index;
the second presentation of an identical identity/material returns
`IDEMPOTENT_REPLAY_EXISTING_COMMIT` without a new generation.

## Tests

- `p36_transaction_index::ti01..ti16`, `p37_*` suites and the
  `runtime_durable_transaction_identity` embedded gate all run on
  genesis-verified stores with the offset generation model.
