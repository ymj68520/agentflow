# Evidence epoch publication topics

These notes correspond to the thirteen charter topic documents. They were not
named `p47-*.md` because that prefix already belongs to the closed
authority-boundary phase. The A–T report is
`EVIDENCE-EPOCH-AT-REPORT.md`.

1. P46 repair baseline — frozen ledger still 25 launches / 26 assertions.
2. Scheduling-independent launch identity — per-case sequence; formula
   `eev-launch:{case}:{role}:{seq}`.
3. Assertion/launch separation — an assertion cannot mint a launch.
4. Evidence generation model — `COLLECTING` through `INCOMPLETE`; `VALIDATED`
   is not `PUBLISHED`.
5. Source-tree binding — 64-hex fingerprint of the declared input list, not
   git HEAD alone.
6. Artifact manifest — SHA-256 and length for every file except the manifest.
7. Publication boundary — rename of `<id>.staging` to `<id>.published` after
   a local digest check. Not a power-loss proof.
8. Partial publication — armed failure points leave no consumable generation.
9. Concurrent regeneration — distinct generation ids do not share a directory.
10. Cross-run evidence binding — 32 real child launches, PIDs not used as keys.
11. Independent validator — `tools/evidence-epoch-publication-validator.py`,
    15 negative modes rejected.
12. Historical compatibility — 20 declared pins recomputed, 0 drift.
13. Security readiness — `RELEASE_BLOCKED`. Hostile same-UID and real
    power-loss durability remain unverified.
