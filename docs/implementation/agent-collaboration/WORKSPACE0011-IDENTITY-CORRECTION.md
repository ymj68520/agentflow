# workspace0011 Identity / HEAD Correction Record

Scope: the objective (§11) requires verifying the workspace0011 HEAD and
generation-identity discrepancy and appending a correction record, while
preserving the historical same-ID re-publication fact. This record is
authoritative and additive; it does not modify any published artifact.

## 1. Generation identity `607bbed2…6613` — verified consistent

The objective states workspace0011's actual identity is
`607bbed20d604ff5ab4f633519252a16c98db37d0266dbb2610a9f4ec9356613`.

Direct read of the sealed artifact:

- File:
  `docs/implementation/evidence/evidence-epoch-logs/runs/eev-gen-workspace0011.published/generation.json`
- `evidence_generation_id = eev-gen-workspace0011`
- `source_tree_identity = 607bbed20d604ff5ab4f633519252a16c98db37d0266dbb2610a9f4ec9356613`
- `source_revision = af141eaa3b3c45cb7aad2b683792efc5c79cc327`
- `release_readiness = RELEASE_BLOCKED`

Conclusion: the on-disk generation identity matches the objective value
byte-for-byte. The generation identity was **not** inconsistent and required
no repair. The bound input manifest (164 entries) and the published directory
remain byte-identical.

## 2. Commit-hash misquote — corrected

The workspace0011 terminal report
(`docs/implementation/composition-epoch/MODULE-HARNESS-WORKBENCH-TERMINAL-REPORT.md`,
line 9) quoted its HEAD baseline as
`af141eaa3b3c45cb771254b2295013f6f509135d`.

- Actual commit (`git rev-parse HEAD`, and the `SOURCE_REVISION` constant in
  `admission.rs`): `af141eaa3b3c45cb7aad2b683792efc5c79cc327`.
- Both strings share prefix `af141eaa3b3c45cb7`; the divergence begins after
  it. This is a prose transcription error in the markdown report, not a
  different commit and not a published-artifact mismatch.
- The historical report is left unedited as evidence; the corrected value is
  recorded here and in the agent-collaboration terminal report. No published
  generation was rewritten.

## 3. Historical same-ID re-publication — acknowledged

The workspace0011 report's "Final re-publication procedure" describes interim
same-ID staging publications being replaced as source, test and document
artifacts stabilized, before the final directory was published. That history is
explicitly acknowledged here rather than denied:

- The interim directories were in-session and never referenced by an external
  ledger; only the stabilized `eev-gen-workspace0011.published` remains on disk.
- This predates the binding non-overwritable publication rule. It is recorded
  as a historical fact, not repeated for workspace0012.

## 4. Forward rule

The Rust `EvidencePublisher` now enforces non-overwrite unconditionally
(`Eev::RepublishReusedIdentity` when `runs/<id>.published` exists, plus
`Eev::ConcurrentGenerationCollision` for staging), covered by
`tests/evidence_epoch_publication.rs`. workspace0012 is published once to a
fresh unused id; any in-session re-publish of workspace0012 removes only its
own externally-unreferenced interim directory and never touches a preserved
generation. All generations final0001, canonical01 and workspace0002…0011 stay
preserved on disk.
