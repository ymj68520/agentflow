# P37 Replay After GC

After physical reclamation only the head V1 snapshot remains, yet all
INV-P37-06 guarantees hold: reopen yields `DURABLE_COMMITTED_V1` with the
full index (GC-08); same-id/same-material retake returns
`IDEMPOTENT_REPLAY` with the original receipt identity and no new fact
(RP-01); different material is rejected DTI-010 (RP-02); permit single-use
history still rejects cross-transaction reuse DTI-012 (RP-03); receipt
queries stay FOUND (RP-04) and unknown identities stay HISTORY_UNKNOWN,
never NOT_APPLIED (RP-05). Damaged or tampered heads fail closed with
corruption verdicts (RP-06/RP-07), and V0 stores are neither reclaimed nor
upgraded (RP-08). Evidence: p37_replay_after_gc, gate R-05..R-08/R-20.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
