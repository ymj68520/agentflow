# App B: three-agent data team

Canonical Round36 application assets, version 1.0.0. The generator assembled and re-admitted these assets but did not execute a run.

## Open and re-admit

1. Copy the `app-b-team` directory into the Studio bridge's chosen projects parent, or import `app-b-team.project.json` with `studio.project.import`.
2. In a fresh session, bootstrap the registry and declare the three local implementations exactly as listed in `run-configs/app-b-team-run.runconfig.json` under `local_tool_declarations`.
3. Call `studio.project.restore` for `app-b-team` with those declarations. Bind the saved orchestration before submitting work. No frontend-only reconstruction is needed.

## Edit, version, and save

Harness JSON files are editable drafts. Agent assets, Profiles, and ToolDefinitions at version 1.0.0 are sealed: after an edit, publish new IDs or a new version rather than overwriting them. Reassemble and register changed agents, instantiate and seal their Profiles, save each authoring asset with `studio.project.save`, then call `studio.project.save_runtime`. Refresh the orchestration and run-configuration digests and re-admit into another fresh session before use.

## Use

Bind `orchestrations/app-b-team.orchestration.json` and supply the entry task:

```text
INFO boot ok
ERROR disk full on node7
INFO retry
ERROR timeout on node9
```

The searcher emits match JSON, the analyst projects `/matches` into `count/items/truncated`, and the verifier emits validation JSON. Verification uses independent required rules with `right={}` and `expect_equal=false`; `equal=false` is expected and is not self-comparison. To change analysis, edit the analyst Harness prompt path (for example `/matches/0`), publish new sealed versions, update the orchestration/run pins, save, and re-admit.

## Durable collaboration

`orchestrations/app-b-durable-team.orchestration.json` runs the same three durable agents as one real data chain: step B consumes A's actual search result through the `step_a.result → step_b.task` data edge, and step C consumes B's actual analysis through `step_b.result → step_c.task` plus its own independent validation rules. Two different entry tasks produce two different chain results, and a mid-flight hibernate plus restore keeps the completed results and their provenance without repeating finished calls.
