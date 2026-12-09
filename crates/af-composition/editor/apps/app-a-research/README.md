# App A: research organizer

Canonical Round36 application assets, version 1.0.0. The generator assembled and re-admitted these assets but did not execute a run.

## Open and re-admit

1. Copy the `app-a-research` directory into the Studio bridge's chosen projects parent, or import `app-a-research.project.json` with `studio.project.import`.
2. In a fresh session, bootstrap the registry and declare the three local implementations exactly as listed in `run-configs/app-a-research-run.runconfig.json` under `local_tool_declarations`.
3. Call `studio.project.restore` for `app-a-research` with those declarations. Bind the saved orchestration before submitting work. No frontend-only reconstruction is needed.

## Edit, version, and save

Harness JSON files are editable drafts. Agent assets, Profiles, and ToolDefinitions at version 1.0.0 are sealed: after an edit, publish new IDs or a new version rather than overwriting them. Reassemble and register changed agents, instantiate and seal their Profiles, save each authoring asset with `studio.project.save`, then call `studio.project.save_runtime`. Refresh the orchestration and run-configuration digests and re-admit into another fresh session before use.

## Use

Bind `orchestrations/app-a-research-orchestration.orchestration.json`. Input is one bounded string `text=<lines>;query=<query>;ignore_case=<bool>`; the included example is:

```text
text=INFO boot ok
ERROR disk full on node7
INFO retry
ERROR timeout on node9;query=ERROR;ignore_case=true
```

Submit it through the restored research agent or its one-step orchestration. The result is a final-action string containing `local-search:json:` followed by `count`, `matches`, and `truncated`. Use `agent.task.followup` with a prior run ID for a new confirmed-context follow-up; do not resume a terminal run.
