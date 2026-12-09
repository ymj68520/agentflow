# P43 Cross-Process Authority

AF-PHASE-P43-EXECUTION@1 topic document. Status: INTERNAL DRAFT,
NON-NORMATIVE, NOT-WIRE-COMPATIBLE, NOT-GOLDEN-FROZEN.

## Independent processes

The `p36-tx-child`, `p37-gc-child` and `p39-bootstrap-child` binaries are
independent processes. Under P43 each child that publishes a business fact
first creates a deterministic genesis (pid-free request identity) and then
commits through a sealed authority resolved against that genesis.

## Observed chain

Process A genesis -> business commit -> process B reopen -> idempotent replay /
new authorized commit -> maintenance -> gen-1 retained. The SIGKILL experiment
remains gated behind `AF_P34_ENABLE_CRASH_EXPERIMENT`; real power-loss
durability stays UNVERIFIED.

## Evidence

- `p36_process_stale_state` PX-01..PX-08 and the R-09/R-10 verdicts in gate 35
  use real child processes and assert the offset generation model.
