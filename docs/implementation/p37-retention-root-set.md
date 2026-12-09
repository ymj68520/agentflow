# P37 Retention Root Set

`DurableRetentionRootSet` is the proven set of paths maintenance must
retain. It is rebuilt from live disk state at plan time and again at
execution time, so a file that became retained or unknown is never removed.
The root set carries the reader-pin set and the pending-temp flag; predicate
9 blocks all eligibility while an interrupted-commit candidate exists.
Evidence: rt01..rt08, gc01..gc08, gate R-01, oracle B/D groups. No reader
registry exists at the OS level, so an undeclared reader cannot be proven
absent — callers pin every generation an active reader may open.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
