# P40 Recovery Error Semantics

> INTERNAL DRAFT / RELEASE_BLOCKED.

## Forbidden fallback mappings (no success producer)

| Forbidden mapping | Rejection evidence |
| --- | --- |
| legacy open rejection -> empty store | ER-01 / EBV-025 |
| busy lock -> no-commit | ER-02 / BOV-014 / EBV-026 |
| missing pointer -> NOT_APPLIED | ER-03 / EBV-027 |
| corrupt snapshot -> safe replay | ER-04 / EBV-028 |
| V0 head -> empty fabricated V1 history | ER-05 / EBV-029 |
| ACK UNKNOWN -> NOT_APPLIED | ER-06 / EBV-030 / RG-12 |
| any recovery error -> in-place fallback | ER-07: only a guarded retry succeeds |

History-unknown remains an explicit query result, never an inference. The
static classifier reports corruption with its precise DLV/DTI code and no
handle, so a damaged head cannot mint an empty index.

## Evidence

`RECOVERY_FALLBACK_REJECTION_VERIFIED`, gate Q-09/Q-11/Q-12, `p40_recovery_error`.
