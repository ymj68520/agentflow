# App C: persistent task agent

Canonical Round36 application assets, version 1.0.0. The generator assembled and re-admitted these assets but did not execute a run.

## Open and re-admit

1. Copy the `app-c-persistent-agent` directory into the Studio bridge's chosen projects parent, or import `app-c-persistent-agent.project.json` with `studio.project.import`.
2. In a fresh session, bootstrap the registry and declare the three local implementations exactly as listed in `run-configs/app-c-persistent-agent-run.runconfig.json` under `local_tool_declarations`.
3. Call `studio.project.restore` for `app-c-persistent-agent` with those declarations. Bind the saved orchestration before submitting work. No frontend-only reconstruction is needed.

## Edit, version, and save

Harness JSON files are editable drafts. Agent assets, Profiles, and ToolDefinitions at version 1.0.0 are sealed: after an edit, publish new IDs or a new version rather than overwriting them. Reassemble and register changed agents, instantiate and seal their Profiles, save each authoring asset with `studio.project.save`, then call `studio.project.save_runtime`. Refresh the orchestration and run-configuration digests and re-admit into another fresh session before use.

## Persistent task use

After restore, open `app-c-task-agent` with instance name `persistent-task-agent`, session name `app-c-long-lived`, and `persistent=true`. Submit bounded text such as `obs=task-one-marker`; the result is a final-action answer. Use Followup for new input after a run, hibernate only at a committed safe point, and reopen the same named session.

## Explicit memory proposal

The proposal Harness and compiled workflow are `app-c-memory-proposal-harness`. Seal the base snapshot declared in the run configuration with scope `session:app-c-persistent-agent`, then prepare the compiled proposal workflow using `memory_proposal.inputs.snap` and `.task`. Bind node `proposal` with `memory.proposal.bind`; explicitly accept or reject with `memory.proposal.resolve`. A rejected proposal creates no effective snapshot, and accepting does not rewrite prior runs.
