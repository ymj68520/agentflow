# P48 Governance Errata Addendum 1 — F-01 Family and P49 Reference Versioning

Companion machine record:
`docs/implementation/evidence/p48-logs/p48-governance-errata-addendum.v1.json`
(schema `p48-governance-errata-addendum-v1`; every hash derived from disk,
none hand-copied). Authorization: reconciliation @1 addendum round, owner
instruction 2026-11-19. This is a new, append-only document; no frozen
ledger, manifest, report, log or `*.rc` was modified, and no round-0
reconciliation deliverable was rewritten. Standing dispositions unchanged:
`RELEASE_BLOCKED`, `POST_GATE_C0_SCOPE_REVIEW_REQUIRED`, CMV-054/055/056
BLOCKED.

## 1. Raw-byte digest recomputation (instruction item 1)

SHA-256 over the actual bytes of
`cross-uid-isolation-summary.draft.json` (941 bytes):

```
d28465161d650065aa9e1de20de93d12e158ac14bf6ad160104a5665f5a4e062
```

The 64-character candidate is confirmed four ways, all equal:

| Source | Value | Length |
|---|---|---|
| raw draft bytes (`sha256sum`, recomputed this round) | `d2846516…5f5a4e062` | 64 |
| `p48-evidence-lineage.v2.json` → `draft_pin_defect.correct_sha256` (computed at generation) | same | 64 |
| 599-file content manifest row for the draft (computed at generation) | same | 64 |
| this addendum's `digest_consistency` record (derived this round) | same | 64 |

The 63-character defect string (exactly the bytes preserved in the frozen
manifest and in the addendum JSON `recorded_wrong_pin` fields) is
`d28465161d650065aa9e1de20de93d12e158ac14bf6ad160104a566f5a4e062`; it is
missing the `f5` nibble pair at positions 55–56, cannot name any SHA-256
digest and is treated exclusively as a defect value, never a hash.

## 2. F-01 family — four measured transcription defects

The instruction framed three F-01 errors; raw-byte recomputation exposed a
fourth (F-01-4). All four are catalogued rather than patched, because the
affected files are either frozen P48 terminal artifacts or preserved
round-0 outputs.

| ID | Defect | Location | Recorded value | Correct value | State | Historical source |
|---|---|---|---|---|---|---|
| F-01-1 | stale marker-count header | `p48-evidence-manifest.txt` §1 header | "31 markers" while the body enumerates 01..35 | 35 markers, groups 18/13/2/2 | STALE_TEXT_PRESERVED | P48 terminal drafting; explained by `rc-marker-reconciliation.v1.json` (31/33/35) |
| F-01-2 | snapshot tar pin once 63 chars | same file, §7 | exact 63-char text never captured in a repo artifact | `d64fadbd57b112e64bd29ed034b059ec1dd70375e7af3c2fe133a9a559857c02` | CORRECTED_DURING_P48_SESSION | session work-notes 14:30–14:31 local; current pin is full 64 chars and recomputes against the tar |
| F-01-3 | truncated draft pin, never corrected | same file, §3 line 33 | 63-char string `…566f5a4e062` | `d2846516…5f5a4e062` (64) | DEFECT_PRESERVED_APPEND_ONLY | P48 terminal drafting; found at reconciliation intake |
| F-01-4 | round-0 documents propagated the 63-char string as the *correct* digest | `P48-EVIDENCE-AND-SCOPE-ERRATA.md` §1.4, `P48-RECONCILIATION-TERMINAL-REPORT.md`, `p48-reconciliation-manifest.txt` §6 | same 63-char string | `d2846516…5f5a4e062` (64) | CATALOGUED_PRESERVED_NOT_REWRITTEN | found this round by recomputing every cited copy; root cause is hand transcription instead of recomputation |

Why the computed JSON artifacts were always right: `lineage.v2` and the
599-file content manifest obtain their digest fields by hashing files at
generation time. The defects live exclusively in human-authored prose and
prose-manifest lines; the v2 validator's new cross-artifact markdown
consistency check exists specifically because the v1 validator only checked
JSON field lengths and therefore could not see F-01-4.

## 3. P49-0 appendix reference version relationship

`P49-READONLY-INTAKE-REPORT.md` appendix line 108 cites the errata document
by the hash it had at intake time. That citation is preserved as a
historical record; this addendum supplies the explicit version link:

| Version | SHA-256 | Status | Meaning |
|---|---|---|---|
| errata-v1-at-p49-intake | `e1ae9a2e3f9916d71205c0293d23e731141e364c67ca8500444182c28b3c7de6` | SUPERSEDED_BY_CURRENT_BYTES | bytes seen when the P49-0 report was written; still cited in its frozen appendix |
| errata-current | `b3c30c752b85ca02d070f560b21abfdd489902f94bf32d30cbaf683d2e771af2` | CURRENT | only the er-07/08/09 terminal-certification paragraph was added afterward; no ER judgment changed; its §1.4 F-01 wording is itself catalogued as F-01-4, not patched |

The other appendix references were reconfirmed against disk and remain
current: lineage v2 `4879c4f0…bbbf9c`, rc reconciliation
`1dc05a1a…d83766`, P49 report itself
`c4260f94db4e12b5ea135b79ef015fd7ed5595a225531f4c8dc5d38d44133d5d`.
No line of the P49 report was rewritten; the admission stays
P49_NOT_AUTHORIZED.

## 4. Validator evolution and the two new tamper negatives

`tools/p48-governance-reconciliation-validator.py` version lineage:

| Version | SHA-256 | Coverage |
|---|---|---|
| v1 | `4b188fbced7568abacaa9dbe8cbfead9c4477f9139340188bbae6ae12b6ecbe4` | six negatives; JSON-only digest field checks |
| v2 | `8b32520180521ecae1963abdb9e2addeaeae613f1c7c4a8fa6e3f81f47dc823f` | adds cross JSON/manifest/markdown digest consistency, F-01 family verification (including F-01-4 catalogue truthfulness), P49 reference versioning, recursive `*sha256` 64-hex field walker |

New negative modes (both must be, and are, rejected in `/tmp` shadows):

* **`er-fake-sha256-63`** — a 63-character string placed in an
  `*_sha256` JSON field is rejected by the field walker and four-way
  consistency check. This is the machine-enforced rule against the F-01-3/
  F-01-4 failure class ever passing as a digest.
* **`er-stale-p49-reference`** — deleting the SUPERSEDED version row (thus
  severing the `e1ae9a2e → b3c30c75` link or hiding the stale citation) is
  rejected; the frozen P49 prose and the addendum version table must agree.

The v2 validator also recomputes the CURRENT errata hash, the P49 report
hash, lineage/rc hashes and (in positive runs) the actual draft bytes, and
it verifies every F-01-4-cited document really contains the 63-character
defect and really lacks the true 64-character digest, so the catalogue
cannot be fabricated or silently weakened.

## 5. Verification markers and standing dispositions

Only affected unprivileged checks were rerun under fresh `er-12`…`er-14`
markers; every earlier marker and result is preserved untouched, and no
P49-1 step was started.

* `er-12-draft-digest-four-way`: raw-byte recomputation and four-source
  equality (draft bytes / lineage v2 / 599 manifest row / addendum).
* `er-13-gov-validator-v2-positive`: full positive validation including
  the new cross-artifact checks.
* `er-14-gov-validator-v2-selfcheck`: 8/8 negative modes rejected with the
  guarded-artifact hash guard clean.

Forbidden maturity claims remain absent from every new JSON/Markdown
deliverable outside detector tuples; `release_readiness=RELEASE_BLOCKED`;
CMV-054/055/056 BLOCKED; zero Git staging or commits; no privilege, VM,
account, MAC, socket or production action.

## 6. Process note — the strengthened validator earned its keep

The first `er-13`/`er-14` attempt exited rc=1: the new cross-artifact
markdown check found that an early draft of this document itself carried
the 63-character hand-copied string in place of the true 64-character
digest (the F-01-4 failure mode, reproduced by the same hand-transcription
root cause). The failed logs and rc files are preserved unmodified as
`er-13-*.attempt1.*` and `er-14-*.attempt1.*`; the document was then
repaired mechanically from the computed digest, every full hash in it was
re-verified against authoritative sources (the `MD_VERIFY` check), and the
canonical `er-13`/`er-14` markers were rerun to rc=0. No failed marker was
overwritten or backfilled.
