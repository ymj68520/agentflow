# P46-11 Security Threats

Charter: AF-PHASE-P46-EXECUTION@1 §13.2. Machine source: `p46_threat_matrix`
(32 rows, `src/p46_matrix.rs`).

## Coverage of the 22 named threats

The matrix covers every named threat: cleanup/writer, cleanup/genesis and
cleanup/GC races; in-flight generation deletion; orphan misclassification;
pointer revision drift; stale plans; file/parent identity drift; wrong lock
object; reader quiescence bypass; testkit escape; unknown mutation sites;
per-file non-mutating misclassification; no-op recovery overclaim; shared
process overcount; missing actuals; unverified child execution; historical
projection drift; hostile same-UID bypass; power-loss overclaim.

## Residual blockers (honest non-claims)

| Residual | Code | Required for closure |
|---|---|---|
| Hostile same-UID path replacement despite flock + revalidation | CMV-054 | OS mandatory access control / stronger kernel mechanism |
| Production linearization authority | CMV-055 | a real production backend with its own authority plane |
| Power-loss / host-crash durability | CMV-056 | real fault-injection hardware/VM experiments |

No `unsafe` block was added. The advisory flock coordinates cooperating
processes; it is never claimed as hostile isolation, and the release gate
stays RELEASE_BLOCKED.
