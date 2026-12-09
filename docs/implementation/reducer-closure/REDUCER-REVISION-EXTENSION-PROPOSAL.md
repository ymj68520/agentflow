# Reducer revision extension proposal

Status: PROPOSAL. Not a journal event, not a HashV1 domain, not an opcode, and not a second runtime.

RELEASE_READINESS remains RELEASE_BLOCKED.

## What exists

`VersionScope` is Envelope, PayloadType, or SpecificationFamily. Plan `semantics_version` on this path is `agentflow.root-export-checker@8`, a static-analysis pin. Neither field records which reducer microsteps produced a journal.

SELECT latch emits no new event. A historical SELECT journal and a corrected SELECT journal can have the same event names. Journal shape is therefore not a version.

## What this round did

New in-process runs record `reference-reducer-closure@1` on the durability store when the run is created. Recovery accepts only that binding. A journal without it is refused with `HISTORICAL_REDUCER_REVISION_UNBOUND`. The refusal does not inspect journal bytes and does not rewrite events.

The corrected microsteps are:

- SELECT latches the chosen child's forward outcome after that child is terminal. One `SelectCaseChosen`. Unselected cases are not created.
- RETRY checks `occurrences_started >= 1 + len(delays)` before creating another occurrence, including after a zero delay. A zero-delay start does not set `decision_made` again.
- RETRY copies the last occurrence's failure pin onto itself only when that outcome is `Failed`. Success, cancellation, and timeout do not become a catchable pin. A failed occurrence with no pin stays unpinned.

SELECT and FOREACH do not copy a failure pin. Their sheets do not define that field. A HANDLE whose direct child is SELECT or FOREACH cannot match a grandchild pin. That propagation is BLOCKED.

## What is still required before historical recovery

A ratified binding, owned by an existing version scope or an explicitly authorized extension, must be recorded with the run at execution time. It must not be inferred from event names, must not use a mutable `latest`, and must not rewrite old events.

Until that binding exists, historical journals stay refused. They are not replayed as the corrected semantics, and this repository does not keep a second formal runtime to replay them.

Cross-process checkpoint restore remains BLOCKED. A fresh process that re-executes is `REEXECUTED_NOT_RESTORED`.
