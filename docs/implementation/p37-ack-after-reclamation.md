# P37 ACK After Reclamation

The ACK discipline from P36 survives maintenance: the query surface has
exactly Found and HistoryUnknown states; no maintenance path produces a
NOT_APPLIED inference. A missing ACK is resolved through durable index
facts carried by the head snapshot, not through pointer presence or lock
release. The maintenance ACK itself has four explicit outcomes
(NOT_STARTED/PARTIAL/COMPLETED/OUTCOME_UNKNOWN) and an ACK loss leaves an
idempotent completed state rather than a rolled-back business state.
Evidence: RP-05, GC-06, MF-13/14, gate R-08, oracle E07..E12 process cases.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
