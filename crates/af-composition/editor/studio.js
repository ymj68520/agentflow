/* Studio workspace over the existing editor.
   The page does not execute a workflow. Every button posts a session
   envelope to the same origin that served this file. */
(function initStudio(global) {
  const FORMAT = "agentflow.user-harness.experimental";
  const PROFILE = "agentflow.adapter-profile.experimental";

  function sameOriginBase(locationLike) {
    const protocol = locationLike && locationLike.protocol;
    if (protocol === "http:" || protocol === "https:") {
      return String(locationLike.origin || "").replace(/\/$/, "");
    }
    return "";
  }

  function emptyHarness(id) {
    return {
      format: FORMAT,
      id: id || "empty-harness",
      version: "1.0.0",
      max_steps: 1,
      prompt_template: "task={task}\nobs={observation}",
      tool_catalog: [],
      parts: [],
      edges: [],
    };
  }

  function userHarness(id, maxSteps) {
    if (global.AfHarnessGraph) {
      return global.AfHarnessGraph.reactShapedHarness(id, maxSteps);
    }
    return emptyHarness(id);
  }

  function profileDocument(id, config) {
    return {
      format: PROFILE,
      profile_id: id,
      profile_version: "1.0.0",
      implementation_id: "react-model",
      implementation_version: "1.0.0",
      kind: "model",
      config: config,
      tool_catalog: ["search", "echo"],
      tool_call_limit: 2,
      prompt_template: "task={task}\nobs={observation}",
      context_fields: ["task", "observation"],
      input_type: "string",
      output_type: "string",
      failure_types: ["capability"],
      model_budget: 8,
      tool_budget: 8,
    };
  }

  function assetRows(manifest) {
    const source = manifest || {};
    const kinds = ["workflows", "modules", "skills", "orchestrations", "harnesses", "agents", "profiles", "run_configs"];
    const rows = [];
    kinds.forEach((kind) => {
      (source[kind] || []).forEach((name) => rows.push({ kind: kind, name: name }));
    });
    return rows;
  }

  const api = {
    sameOriginBase: sameOriginBase,
    emptyHarness: emptyHarness,
    userHarness: userHarness,
    profileDocument: profileDocument,
    assetRows: assetRows,
    assembleDocument: null,
  };
  global.StudioWorkspace = api;

  function boot() {
    const base = sameOriginBase(global.location);
    if (!base) return;
    ["bridge-url", "agent-bridge-url", "orch-bridge-url"].forEach((id) => {
      const input = document.getElementById(id);
      if (input) input.value = base;
    });
    const log = document.getElementById("studio-log");
    const status = document.getElementById("studio-status");
    const write = (text, ok) => {
      if (!log) return;
      const row = document.createElement("p");
      row.textContent = text;
      if (ok === false) row.className = "err";
      log.prepend(row);
    };
    const tokenValue = () => {
      const field = document.getElementById("studio-token");
      return field ? field.value.trim() : "";
    };
    const copyToken = () => {
      const token = tokenValue();
      ["bridge-token", "agent-bridge-token", "orch-bridge-token"].forEach((id) => {
        const input = document.getElementById(id);
        if (input && token) input.value = token;
      });
      return token;
    };
    api.session = session;
    api.assembleDocument = (document) => session("studio.harness.assemble", {
      session_id: "studio-session",
      document: document,
    }, true);
    async function session(op, params, withToken) {
      const headers = { "Content-Type": "application/json" };
      if (withToken) {
        const token = copyToken();
        if (!token) throw new Error("missing token");
        headers.Authorization = "Bearer " + token;
      }
      const effectiveParams = { ...(params || {}) };
      if (effectiveParams.session_id === "studio-session" && global.__studioSessionId) {
        effectiveParams.session_id = global.__studioSessionId;
      }
      const response = await fetch(base + "/api/session", {
        method: "POST",
        headers: headers,
        body: JSON.stringify({ request_id: "studio-" + Date.now(), op: op, params: effectiveParams }),
      });
      const raw = await response.text();
      let body;
      try { body = JSON.parse(raw); } catch {
        throw new Error(`HTTP ${response.status} ${op}: ${raw}`);
      }
      if (!response.ok || body.ok === false) {
        const code = body && body.error ? body.error.code : response.status;
        const message = body && body.error && body.error.message ? body.error.message : "";
        throw new Error(message ? String(code) + ": " + message : String(code));
      }
      return body.data;
    }
    document.getElementById("studio-connect")?.addEventListener("click", async () => {
      try {
        const token = copyToken();
        const response = await fetch(base + "/api/health", {
          headers: { Authorization: "Bearer " + token },
        });
        const text = await response.text();
        if (status) status.textContent = response.ok ? "已连接" : "拒绝 " + response.status;
        write("health " + response.status + " " + text, response.ok);
      } catch (error) {
        write(String(error && error.message), false);
      }
    });
    document.getElementById("studio-unauthorized")?.addEventListener("click", async () => {
      const response = await fetch(base + "/api/health");
      if (status) status.textContent = "未授权 " + response.status;
      write("unauthorized " + response.status, response.status === 401);
    });
    document.getElementById("studio-shutdown")?.addEventListener("click", async () => {
      const token = copyToken();
      const response = await fetch(base + "/api/shutdown", {
        method: "POST",
        headers: { Authorization: "Bearer " + token },
      });
      write("shutdown " + response.status, response.ok);
    });
    document.getElementById("studio-project-create")?.addEventListener("click", async () => {
      try {
        const name = document.getElementById("studio-project").value.trim();
        await session("session.create", { session_id: "studio-session" }, true).catch(() => null);
        const data = await session("studio.project.create", { session_id: "studio-session", name: name }, true);
        global.__studioProjectManifest = data.assets;
        global.AfCanvas?.refreshAssets?.();
        write("project " + JSON.stringify(data.assets), true);
      } catch (error) {
        write(String(error && error.message), false);
      }
    });
    document.getElementById("studio-project-open")?.addEventListener("click", async () => {
      try {
        const name = document.getElementById("studio-project").value.trim();
        const data = await session("studio.project.open", { session_id: "studio-session", name: name }, true);
        global.__studioProjectManifest = data.assets;
        global.AfCanvas?.refreshAssets?.();
        write("reopened " + JSON.stringify(api.assetRows(data.assets)), true);
        await global.AfToolWorkbench?.refreshProjectAssets?.();
      } catch (error) {
        write(String(error && error.message), false);
      }
    });
    document.getElementById("studio-project-restore")?.addEventListener("click", async () => {
      try {
        const name = projectName();
        await ensureSession();
        global.__studioAssembled = null;
        global.__studioHarnessKey = "";
        global.__studioAgent = null;
        global.__studioCollab = null;
        global.__studioRunId = "";
        // The page's own host declarations (offline scripted transports and
        // provider-model bindings registered through the provider workbench)
        // are re-submitted with the restore: a provider-bound project can
        // only restore against the host's legal re-declaration.
        const host = global.__AfProviderHost || { transports: [], bindings: [] };
        const restored = await session("studio.project.restore", {
          session_id: "studio-session", name: name,
          provider_transports: host.transports,
          provider_bindings: host.bindings,
          local_tools: global.__round27LocalTools || [],
          mcp_redeclare: global.__round28McpRedeclare === true,
        }, true);
        global.__studioRestore = restored;
        const agents = restored.agents || [];
        if (agents.length) {
          const agent = agents[0];
          const agentAsset = await session("studio.project.read", {
            session_id: "studio-session", name: name, kind: "agent", asset: agent.id,
          }, true);
          global.__studioToolPins = agentAsset.document.tool_pins || {};
          global.__studioToolImplementations = Object.fromEntries((agentAsset.document.bindings || [])
            .filter((binding) => binding.role === "tool")
            .map((binding) => [binding.component, binding.adapter_id]));
          const specialGrants = (agentAsset.document.capabilities || [])
            .filter((token) => token === "local_data_read" || token.startsWith("memory:"));
          global.__studioExplicitCapabilities = specialGrants;
          const grantField = document.getElementById("studio-granted-capabilities");
          if (grantField) grantField.value = specialGrants.join(",");
          const read = await session("studio.project.read", {
            session_id: "studio-session", name: name, kind: "harness", asset: agent.harness,
          }, true);
          global.__studioHarness = read.document;
          global.__studioHarnessKey = JSON.stringify(read.document);
          const assembled = await ensureAssembled(read.document);
          let restoredCanvas = assembled.document;
          try {
            const canvasRead = await session("studio.project.read", {
              session_id: "studio-session", name: name,
              kind: "workflow", asset: agent.harness + "-canvas",
            }, true);
            if (canvasRead.document) restoredCanvas = canvasRead.document;
          } catch (_) {
            // Older projects have only the Harness; their established
            // lowering remains the faithful fallback.
          }
          if (global.AfCanvas && typeof global.AfCanvas.applyWorkflow === "function") {
            global.AfCanvas.applyWorkflow(restoredCanvas);
          }
          global.__studioAgent = {
            id: agent.id, version: agent.version, instance_id: agent.instance_id,
            instance_name: agent.instance_name,
          };
          global.__studioAgents = agents;
          const agentDefinitionInput = document.getElementById("agent-def-id");
          const agentInstanceInput = document.getElementById("agent-instance-id");
          if (agentDefinitionInput) agentDefinitionInput.value = agent.id;
          if (agentInstanceInput) agentInstanceInput.value = agent.instance_id;
          const idField = document.getElementById("studio-harness-id");
          if (idField) idField.value = agent.harness;
        }
        write(
          "project-restore providers=" + restored.providers
            + " tools=" + restored.tools + " profiles=" + restored.profiles
            + " agents=" + agents.length
            + " policies=" + agents.map((row) => row.invocation_policy_digest).join(",")
            + " runs_restored=" + restored.runtime_runs_restored,
          restored.restored === true,
        );
        await global.AfToolWorkbench?.refreshProjectAssets?.();
      } catch (error) {
        write("project-restore FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-assemble")?.addEventListener("click", async () => {
      try {
        const id = document.getElementById("studio-harness-id").value.trim();
        const steps = document.getElementById("studio-max-steps").value.trim();
        const harness = userHarness(id, steps);
        const data = await session("studio.harness.assemble", {
          session_id: "studio-session",
          document: harness,
        }, true);
        write("assembled plan=" + data.plan_digest_hex + " lowering=" + data.lowering, true);
        global.__studioDocument = data.document;
        global.__studioHarness = harness;
      } catch (error) {
        write(String(error && error.message), false);
      }
    });
    document.getElementById("studio-trace-nodes")?.addEventListener("click", async () => {
      try {
        const harness = global.__studioHarness;
        const runId = (document.getElementById("run-id") || {}).value || "";
        if (!harness) throw new Error("assemble a harness first");
        if (!runId.trim()) throw new Error("missing run id");
        const data = await session("studio.harness.trace", {
          session_id: "studio-session",
          run_id: runId.trim(),
          document: harness,
        }, true);
        write(
          "trace nodes=" + JSON.stringify(data.nodes)
            + " branches=" + JSON.stringify(data.branches)
            + " carries=" + JSON.stringify(data.carries),
          data.terminal !== "failed",
        );
      } catch (error) {
        write(String(error && error.message), false);
      }
    });
    async function registerProfile(id, config) {
      await ensureSession();
      await session("agent.registry.bootstrap", { session_id: "studio-session" }, true);
      const data = await session("studio.profile.register", {
        session_id: "studio-session",
        profile: profileDocument(id, config),
      }, true);
      write("profile " + data.profile_id + " pin=" + data.implementation_pin, true);
    }
    document.getElementById("studio-profile-search")?.addEventListener("click", () => {
      registerProfile("search-first", { default_tool: "search", final_on_observation: "true" }).catch((error) => {
        write(String(error && error.message), false);
      });
    });
    document.getElementById("studio-profile-echo")?.addEventListener("click", () => {
      registerProfile("echo-route", {
        default_tool: "search",
        route_keyword: "weather",
        route_tool: "echo",
        final_on_observation: "true",
      }).catch((error) => write(String(error && error.message), false));
    });
    document.getElementById("studio-prepare-run")?.addEventListener("click", async () => {
      try {
        copyToken();
        await session("session.create", { session_id: "studio-session" }, true).catch(() => null);
        const id = document.getElementById("studio-harness-id").value.trim() || "lookup-loop";
    const __studioPrepareIds = (() => {
      const inst = document.getElementById("orch-instance-id");
      const exec = document.getElementById("orch-execution-id");
      return {
        instance: (inst && inst.value.trim()) || "studio-run",
        execution: (exec && exec.value.trim()) || "studio-exec",
      };
    })();
        const steps = document.getElementById("studio-max-steps").value.trim() || "2";
        const data = await session("studio.workspace.prepare", {
          session_id: "studio-session",
          harness: userHarness(id, steps),
          profile: profileDocument("echo-route", {
            default_tool: "search",
            route_keyword: "weather",
            route_tool: "echo",
            final_on_observation: "true",
          }),
          instance_name: "primary",
          instance_id: __studioPrepareIds.instance,
          execution_id: __studioPrepareIds.execution,
          task: "weather report",
        }, true);
        const doc = document.getElementById("orch-doc");
        if (doc) doc.value = JSON.stringify(data.document, null, 2);
        const instance = document.getElementById("orch-instance-id");
        if (instance) instance.value = "studio-run";
        const execution = document.getElementById("orch-execution-id");
        if (execution) execution.value = "studio-exec";
        const sessionId = document.getElementById("orch-session-id");
        if (sessionId) sessionId.value = "studio-session";
        // bind the run path to the instance that was just prepared, so a reopened canvas can be
        // executed again under a fresh identity instead of being refused as already succeeded
    global.__studioCollab = Object.assign({}, global.__studioCollab || {}, {
      instance_id: __studioPrepareIds.instance,
      execution_id: __studioPrepareIds.execution,
    });
    write("prepared " + JSON.stringify(data.prepared), true);
      } catch (error) {
        write(String(error && error.message), false);
      }
    });
    document.getElementById("studio-save-project")?.addEventListener("click", async () => {
      try {
        const name = document.getElementById("studio-project").value.trim();
        const id = document.getElementById("studio-harness-id").value.trim();
        await session("studio.project.save", {
          session_id: "studio-session",
          name: name,
          kind: "harness",
          asset: id,
          document: userHarness(id, document.getElementById("studio-max-steps").value),
        }, true);
        write("saved harness " + id, true);
      } catch (error) {
        write(String(error && error.message), false);
      }
    });

    /* Canvas path. These clicks post the graph the user dragged. They do not
       call userHarness() and they do not fill in a ReAct template. */
    function canvasHarness() {
      const graph = global.AfHarnessGraph;
      const read = global.AfCanvas && global.AfCanvas.currentDocument;
      if (!graph || typeof read !== "function") {
        throw new Error(
          "canvas missing graph=" + typeof graph
            + " reader=" + typeof read,
        );
      }
      const idField = document.getElementById("studio-harness-id");
      const id = idField ? idField.value.trim() : "";
      const harness = graph.workflowToHarness(read(), id);
      if (!harness.nodes || !harness.nodes.length) throw new Error("empty canvas");
      if (harness.budgets && !Object.keys(harness.budgets).length) delete harness.budgets;
      return harness;
    }
    function taskInput(harness) {
      /* The sealed run-parameter key is the input node id, not its display name. */
      const input = (harness.nodes || []).find((node) => node.kind === "input");
      return input && input.id ? input.id : "task";
    }
    function projectName() {
      return document.getElementById("studio-project").value.trim();
    }
    async function ensureSession() {
      await session("session.create", { session_id: "studio-session" }, true).catch(() => null);
    }
    async function ensureAssembled(harness) {
      const key = JSON.stringify(harness);
      if (global.__studioAssembled && global.__studioHarnessKey === key) {
        return global.__studioAssembled;
      }
      const assembled = await session("studio.harness.assemble", {
        session_id: "studio-session",
        document: harness,
      }, true);
      global.__studioHarness = harness;
      global.__studioHarnessKey = key;
      global.__studioDocument = assembled.document;
      global.__studioPlan = assembled.plan_digest_hex;
      global.__studioAssembled = assembled;
      return assembled;
    }
    api.canvasHarness = canvasHarness;
    api.write = write;
    document.getElementById("studio-save-skills")?.addEventListener("click", async () => {
      try {
        await ensureSession();
        const canvasDocument = global.AfCanvas?.currentDocument?.();
        if (!canvasDocument) throw new Error("canvas document unavailable");
        const id = document.getElementById("studio-harness-id").value.trim() || canvasDocument.name;
        const skills = canvasDocument.skills || [];
        if (!skills.length) throw new Error("no embedded Skill versions to save");
        for (const skill of skills) {
          await session("studio.project.save", {
            session_id: "studio-session",
            name: projectName(),
            kind: "skill",
            asset: skill.id + "-" + skill.version,
            document: skill,
          }, true);
        }
        await session("studio.project.save", {
          session_id: "studio-session",
          name: projectName(),
          kind: "workflow",
          asset: id + "-canvas",
          document: canvasDocument,
        }, true);
        write("save-skills count=" + skills.length
          + " versions=" + skills.map((skill) => skill.id + "@" + skill.version).join(","), true);
      } catch (error) {
        write("save-skills FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-save-canvas")?.addEventListener("click", async () => {
      try {
        const harness = canvasHarness();
        global.__studioHarness = harness;
        global.__studioHarnessKey = "";
        global.__studioAssembled = null;
        await session("studio.project.save", {
          session_id: "studio-session",
          name: projectName(),
          kind: "harness",
          asset: harness.id,
          document: harness,
        }, true);
        const canvasDocument = global.AfCanvas && global.AfCanvas.currentDocument
          ? global.AfCanvas.currentDocument()
          : null;
        if (canvasDocument) {
          try {
            await session("studio.project.save", {
              session_id: "studio-session",
              name: projectName(),
              kind: "workflow",
              asset: harness.id + "-canvas",
              document: canvasDocument,
            }, true);
          } catch (_) {
            // Canvas graphs using harness-level node kinds (e.g. `model`)
            // persist cleanly through the saved Harness asset above; the
            // `-canvas` workflow copy is optional and already has a read fallback.
          }
          for (const skill of canvasDocument.skills || []) {
            await session("studio.project.save", {
              session_id: "studio-session",
              name: projectName(),
              kind: "skill",
              asset: skill.id + "-" + skill.version,
              document: skill,
            }, true);
          }
        }
        await session("studio.project.save_runtime", {
          session_id: "studio-session", name: projectName(),
        }, true);
        write(
          "save-canvas id=" + harness.id
            + " nodes=" + harness.nodes.map((node) => node.id + ":" + node.kind).join(",")
            + " edges=" + (harness.edges || []).length,
          true,
        );
        await global.AfToolWorkbench?.refreshProjectAssets?.();
      } catch (error) {
        write("save-canvas FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-create-agent")?.addEventListener("click", async () => {
      try {
        await ensureSession();
        await session("agent.registry.bootstrap", { session_id: "studio-session" }, true);
        const harness = global.__studioHarness || canvasHarness();
        const assembled = await ensureAssembled(harness);
        const canvasDocument = global.AfCanvas && global.AfCanvas.currentDocument
          ? global.AfCanvas.currentDocument()
          : null;
        // Preserve the reusable-skill contract layer in the Agent Definition.
        // Instantiation still recompiles it; project restore additionally
        // proves its plan is identical to the saved Harness lowering.
        const workflow = canvasDocument && (canvasDocument.skills || []).length
          ? canvasDocument
          : assembled.document;
        const id = harness.id;
        const explicitInstanceName = (document.getElementById("agent-instance-name")?.value || "").trim();
        const instanceName = global.__studioInstanceName
          || (explicitInstanceName && explicitInstanceName !== "primary" ? explicitInstanceName : `${id}-primary`);
        const profileBindings = assembled.profile_bindings || [];
        // The agent-role adapter defaults to the builtin reactive model; a
        // model registered through the Adapter 生态 panel overrides it by
        // implementation identity (never by display name). Every agent-role
        // component of the harness binds the implementation, even without a
        // profile field, so the registered model actually drives the run.
        // Per-node implementation bindings are authoritative: a node that
        // declares `implementation` is bound to exactly that registered
        // adapter identity. Profile-sealed components without one fall back
        // to the registered adapter-ecosystem default, and remaining agent
        // components follow it too. Tool components without a declared
        // implementation are deliberately left unbound: they keep their
        // harness-simulator behavior instead of a fixed shared adapter.
        const agentAdapter = global.__studioModelAdapter || "react-model";
        const components = (assembled.document && (assembled.document.components || [])) || [];
        const nodeImplementations = assembled.implementation_bindings || [];
        const implementationFor = (nodeId) => {
          const row = nodeImplementations.find((candidate) => candidate.node_id === nodeId);
          return row && row.implementation_id ? row.implementation_id : null;
        };
        const implementationForComponent = (componentName) => {
          const row = nodeImplementations.find((candidate) => candidate.component === componentName);
          return row && row.implementation_id ? row.implementation_id : null;
        };
        const harnessNodes = (assembled.document && (assembled.document.nodes || [])) || [];
        const nodeIdForComponent = (componentName) => {
          const node = harnessNodes.find((candidate) => candidate
            && candidate.component === componentName
            && (candidate.kind === "agent" || candidate.kind === "model"
              || candidate.kind === "tool" || candidate.kind === "context"
              || candidate.kind === "prompt"));
          return node ? node.id : null;
        };
        const boundComponents = new Set();
        const bindings = [];
        // 1. Explicit per-node implementations win over every default.
        for (const row of nodeImplementations) {
          if (!row || !row.component || !row.implementation_id) continue;
          boundComponents.add(row.component);
          bindings.push({
            component: row.component,
            adapter_id: row.implementation_id,
            role: row.role === "tool" ? "tool" : "agent",
          });
        }
        // 2. Profile-sealed components without an explicit implementation
        //    bind the adapter-ecosystem default for the agent role.
        for (const row of profileBindings) {
          if (!row || !row.component || boundComponents.has(row.component)) continue;
          boundComponents.add(row.component);
          bindings.push({ component: row.component, adapter_id: agentAdapter, role: "agent" });
        }
        // 3. Remaining agent components follow the default; tool components
        //    with no declared implementation stay on their harness simulator.
        for (const component of components) {
          if (!component || !component.name || boundComponents.has(component.name)) continue;
          if (component.role === "agent") {
            bindings.push({ component: component.name, adapter_id: agentAdapter, role: "agent" });
          } else if (component.role === "tool") {
            const nodeId = nodeIdForComponent(component.name);
            const declared = nodeId ? implementationFor(nodeId) : null;
            const configured = global.__studioToolImplementations
              && global.__studioToolPins?.[component.name]
              ? global.__studioToolImplementations[component.name]
              : null;
            const explicit = declared || implementationForComponent(component.name) || configured;
            if (explicit) {
              boundComponents.add(component.name);
              bindings.push({ component: component.name, adapter_id: explicit, role: "tool" });
            }
          }
        }
        const requiredCapabilities = new Set();
        for (const skill of workflow.skills || []) {
          for (const capability of skill.requirements?.capabilities || []) {
            requiredCapabilities.add(capability);
          }
        }
        // Skill requirements are needs, never grants. Only component policy
        // and the user's explicit capability configuration enter admission.
        const explicitCapabilities = (document.getElementById("studio-granted-capabilities")?.value || "")
          .split(/[\s,]+/).map((token) => token.trim()).filter(Boolean);
        const grantedCapabilities = [...new Set([
          id,
          ...components.map((component) => component && component.name).filter(Boolean),
          ...explicitCapabilities,
          ...(global.__studioExplicitCapabilities || []),
        ])].sort();
        const toolPins = global.__studioToolPins || {};
        const admittedWorkflow = await session("workflow.compile", {
          session_id: "studio-session",
          document: workflow,
        }, true);
        const registered = await session("agent.definition.register", {
          session_id: "studio-session",
          id: id,
          version: "1.0.0",
          task_input: taskInput(harness),
          result_output: "answer",
          document: workflow,
          bindings: bindings,
          capabilities: grantedCapabilities,
          tool_pins: toolPins,
        }, true);
        const instance = await session("agent.instantiate", {
          session_id: "studio-session",
          definition: id,
          version: "1.0.0",
          name: instanceName,
        }, true);
        let profileSeal = "";
        if (profileBindings.length) {
          const sealed = await session("studio.instance.seal", {
            session_id: "studio-session",
            instance_id: instance.instance_id,
            profiles: profileBindings.map((row) => ({
              component: row.component,
              profile_id: row.profile_id,
              profile_version: row.profile_version || "1.0.0",
            })),
          }, true);
          profileSeal = sealed.profile_digest || "";
        }
        const agentAsset = {
          format: "agentflow.agent-asset.experimental",
          id: id,
          version: "1.0.0",
          harness: id,
          harness_version: harness.version || "1.0.0",
          task_input: taskInput(harness),
          result_output: "answer",
          bindings: bindings,
          profiles: profileBindings.map((row) => ({
            component: row.component,
            profile_id: row.profile_id,
            profile_version: row.profile_version || "1.0.0",
          })),
          instance_name: instanceName,
          required_capabilities: [...requiredCapabilities].sort(),
          capabilities: grantedCapabilities,
          tool_pins: toolPins,
          definition_digest: registered.definition_digest,
          profile_digest: profileSeal || null,
          invocation_policy_digest: admittedWorkflow.invocation_policy_digest || assembled.invocation_policy_digest || null,
          skill_catalog: (workflow.skills || []).map((skill) => `${skill.id}@${skill.version}`),
          workflow: workflow,
        };
        await session("studio.project.save", {
          session_id: "studio-session",
          name: projectName(),
          kind: "agent",
          asset: id,
          document: agentAsset,
        }, true);
        await session("studio.project.save_runtime", {
          session_id: "studio-session", name: projectName(),
        }, true);
        global.__studioAgent = {
          id: id,
          version: "1.0.0",
          instance_id: instance.instance_id,
          instance_name: instanceName,
        };
        const agentDefinitionInput = document.getElementById("agent-def-id");
        const agentInstanceInput = document.getElementById("agent-instance-id");
        if (agentDefinitionInput) agentDefinitionInput.value = id;
        if (agentInstanceInput) agentInstanceInput.value = instance.instance_id;
        write(
          "create-agent id=" + id
            + " digest=" + registered.definition_digest
            + " instance=" + instance.instance_id
            + " plan=" + (assembled.plan_digest_hex || global.__studioPlan)
            + (profileSeal ? " profile=" + profileBindings.map((row) => row.profile_id).join(",") + " seal=" + profileSeal : ""),
          true,
        );
        await global.AfToolWorkbench?.refreshProjectAssets?.();
      } catch (error) {
        write("create-agent FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-join-collab")?.addEventListener("click", async () => {
      try {
        const agent = global.__studioAgent;
        if (!agent) throw new Error("create an agent first");
        const taskField = document.getElementById("studio-task");
        const task = taskField && taskField.value.trim() ? taskField.value.trim() : "tides";
        const collabId = global.__studioCollabId || "canvas-collab";
        const executionId = global.__studioExecutionId || "canvas-exec";
        const receiverRole = global.__studioReceiverRole || "worker";
        const visibility = global.__studioContextVisibility || null;
        const collabDocument = {
          format: "agentflow.orchestration.experimental",
          format_version: 1,
          id: collabId,
          version: "1.0.0",
          entry_task: task,
          agents: [{
            node: "worker",
            definition: agent.id,
            version: agent.version,
            instance_name: agent.instance_name,
            capabilities: [],
            role: receiverRole,
          }],
          steps: [{
            id: "t1",
            kind: "task",
            agent: "worker",
            input: task,
            max_turns: 16,
          }],
          edges: [],
          budget: {
            max_delegations: 4,
            max_depth: 2,
            max_tasks: 4,
            max_turns_per_run: 16,
            model_calls: 8,
            tool_calls: 8,
          },
        };
        if (visibility) collabDocument.context_visibility = { [receiverRole]: visibility };
        const prepared = await session("agent.orchestration.instance.prepare", {
          session_id: "studio-session",
          instance_id: collabId,
          execution_id: executionId,
          document: collabDocument,
        }, true);
        await session("studio.project.save", {
          session_id: "studio-session",
          name: projectName(),
          kind: "orchestration",
          asset: collabId,
          document: collabDocument,
        }, true);
        global.__studioCollab = {
          instance_id: collabId,
          execution_id: executionId,
          document: collabDocument,
        };
        const orchDoc = document.getElementById("orch-doc");
        if (orchDoc) orchDoc.value = JSON.stringify(collabDocument, null, 2);
        const orchInstance = document.getElementById("orch-instance-id");
        if (orchInstance) orchInstance.value = collabId;
        const orchExec = document.getElementById("orch-execution-id");
        if (orchExec) orchExec.value = executionId;
        const orchSession = document.getElementById("orch-session-id");
        if (orchSession) orchSession.value = "studio-session";
        write(
          "join-collab phase=" + prepared.phase
            + " instance=" + prepared.instance_id,
          true,
        );
      } catch (error) {
        write("join-collab FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-join-step")?.addEventListener("click", async () => {
      try {
        const agent = global.__studioAgent;
        if (!agent) throw new Error("create an agent first");
        await session("agent.instantiate", {
          session_id: "studio-session",
          definition: agent.id,
          version: agent.version,
          name: "secondary",
        }, true);
        const taskField = document.getElementById("studio-task");
        const task = taskField && taskField.value.trim() ? taskField.value.trim() : "tides";
        const collabDocument = {
          format: "agentflow.orchestration.experimental",
          format_version: 1,
          id: "canvas-step",
          version: "1.0.0",
          entry_task: task,
          agents: [
            {
              node: "first",
              definition: agent.id,
              version: agent.version,
              instance_name: agent.instance_name,
              capabilities: [],
            },
            {
              node: "second",
              definition: agent.id,
              version: agent.version,
              instance_name: "secondary",
              capabilities: [],
            },
          ],
          steps: [
            { id: "t1", kind: "task", agent: "first", input: task, max_turns: 4 },
            { id: "t2", kind: "task", agent: "second", input: { from: "t1", port: "result" }, max_turns: 4 },
            { id: "seq", kind: "sequence", chain: ["t1", "t2"] },
          ],
          edges: [{
            from_step: "t1",
            from_port: "result",
            to_step: "t2",
            to_port: "task",
            output_type: "string",
            input_type: "string",
            budget_owner: "root",
            on_failure: "abort",
          }],
          budget: {
            max_delegations: 4,
            max_depth: 2,
            max_tasks: 4,
            max_turns_per_run: 4,
            model_calls: 8,
            tool_calls: 8,
          },
        };
        const prepared = await session("agent.orchestration.instance.prepare", {
          session_id: "studio-session",
          instance_id: "canvas-step",
          execution_id: "canvas-step-exec",
          document: collabDocument,
        }, true);
        await session("studio.project.save", {
          session_id: "studio-session",
          name: projectName(),
          kind: "orchestration",
          asset: "canvas-step",
          document: collabDocument,
        }, true);
        global.__studioCollab = {
          instance_id: "canvas-step",
          execution_id: "canvas-step-exec",
          document: collabDocument,
        };
        const orchDoc = document.getElementById("orch-doc");
        if (orchDoc) orchDoc.value = JSON.stringify(collabDocument, null, 2);
        write(
          "join-step phase=" + prepared.phase + " instance=" + prepared.instance_id,
          true,
        );
      } catch (error) {
        write("join-step FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-step-cancel")?.addEventListener("click", async () => {
      try {
        const collab = global.__studioCollab;
        if (!collab) throw new Error("join a collaboration first");
        await session("agent.orchestration.instance.start", {
          session_id: "studio-session",
          instance_id: collab.instance_id,
        }, true);
        const advanced = await session("agent.orchestration.instance.advance", {
          session_id: "studio-session",
          instance_id: collab.instance_id,
          max_actions: 1,
        }, true);
        const cancelled = await session("agent.orchestration.instance.cancel", {
          session_id: "studio-session",
          instance_id: collab.instance_id,
        }, true);
        const advancedPhase = (advanced.inspect && advanced.inspect.phase) || advanced.phase;
        write(
          "step-cancel advanced=" + advancedPhase
            + " cancel_requested=" + cancelled.cancel_requested
            + " phase=" + cancelled.phase,
          cancelled.cancel_requested === true,
        );
      } catch (error) {
        write("step-cancel FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-compile-canvas")?.addEventListener("click", async () => {
      try {
        const harness = global.__studioHarness || canvasHarness();
        const assembled = await ensureAssembled(harness);
        const workflow = assembled.document;
        const data = await session("workflow.compile", {
          session_id: "studio-session",
          document: workflow,
        }, true);
        const profiles = (assembled.profile_bindings || []).map((row) => row.profile_id).join(",");
        write(
          "compile-canvas plan=" + data.plan_digest_hex
            + " compiled=" + data.compiled
            + " profiles=" + profiles,
          data.compiled === true,
        );
      } catch (error) {
        write("compile-canvas FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-run-collab")?.addEventListener("click", async () => {
      try {
        const collab = global.__studioCollab;
        if (!collab) throw new Error("join a collaboration first");
        await session("agent.orchestration.instance.start", {
          session_id: "studio-session",
          instance_id: collab.instance_id,
        }, true);
        let inspect = null;
        for (let step = 0; step < 8; step += 1) {
          const advanced = await session("agent.orchestration.instance.advance", {
            session_id: "studio-session",
            instance_id: collab.instance_id,
            max_actions: 8,
          }, true);
          inspect = advanced.inspect || advanced;
          const phase = inspect.phase || advanced.phase;
          if (phase === "succeeded" || phase === "failed" || phase === "cancelled") break;
        }
        if (!inspect) {
          inspect = await session("agent.orchestration.instance.inspect", {
            session_id: "studio-session",
            instance_id: collab.instance_id,
          }, true);
        }
        const history = inspect.history || [];
        const runId = history.map((row) => row.run_id).find(Boolean) || "";
        global.__studioRunId = runId;
        const runField = document.getElementById("run-id");
        if (runField && runId) runField.value = runId;
        write(
          "run-collab phase=" + inspect.phase
            + " run=" + runId
            + " results=" + JSON.stringify(inspect.results || [])
            + " history=" + JSON.stringify(history.map((row) => ({
              run_id: row.run_id,
              terminal: row.terminal,
              result: row.result,
              error: row.error,
            }))),
          inspect.phase === "succeeded",
        );
      } catch (error) {
        write("run-collab FAIL " + String(error && error.message), false);
      }
    });
    /* ---------- Effect 工作台：后端记录驱动的非阻塞调用视图 ---------- */
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    function effectSessionId() {
      return global.__studioSessionId
        || document.getElementById("agent-session-id")?.value
        || "studio-session";
    }
    function effectRunId() {
      return global.__studioRunId || "";
    }
    function effectInstance() {
      return global.__studioCollab ? global.__studioCollab.instance_id : null;
    }
    function renderEffectView(rows) {
      const view = document.getElementById("effect-view");
      if (view) view.innerHTML = rows;
    }
    function effectRow(label, ok, detail) {
      return "<p class=\"" + (ok ? "ok" : "err") + "\"><strong>" + label
        + "</strong> " + escapeHtmlText(detail) + "</p>";
    }
    function escapeHtmlText(value) {
      return String(value == null ? "" : value)
        .replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
    }
    async function refreshEffectView() {
      const rows = [];
      const instance = effectInstance();
      let adapterResources = null;
      // Managed effect host view: read-only phase observation. This request
      // never submits, executes, settles or cancels anything.
      try {
        const host = await session("studio.effect.host", {
          session_id: effectSessionId(),
        }, true);
        adapterResources = host.adapter_resources || null;
        rows.push(effectRow("宿主", true, "mode=" + host.mode + " closed=" + host.closed
          + " poll_triggers_execution=" + host.poll_triggers_execution
          + " jobs=" + JSON.stringify((host.jobs || []).map((job) => ({
            key: job.key, node: job.node_id, role: job.role, phase: job.phase,
            queued_at: job.queued_at_ms,
            started_at: job.execution_started_at_ms,
            completed_at: job.transport_completed_at_ms,
            received_at: job.result_received_at_ms,
          })))));
        if (adapterResources && adapterResources.available === true) {
          rows.push(effectRow("Adapter 资源", true, "live_scopes=" + adapterResources.live_scopes
            + " source=" + adapterResources.source));
        } else {
          rows.push(effectRow("Adapter 资源", false, "unavailable（不伪造零值）"));
        }
      } catch (error) {
        rows.push(effectRow("宿主", false, String(error.message || error)));
      }
      // Round23-B worker facility: read-only observation of the single
      // global bounded facility (grant AF-R23B-WORKER-GRANT-001) — real
      // worker capacity, executing leases with their run/job ownership and
      // real phase stamps, settlement totals, cancel/Unknown evidence and
      // any CleanupPending record. Never executes, settles or cancels.
      try {
        const worker = await session("studio.worker.facility", {
          session_id: effectSessionId(),
        }, true);
        if (worker.available === false) {
          rows.push(effectRow("Worker 设施", false, "unavailable: " + String(worker.reason || "unknown")));
        } else if (worker.available === true && Array.isArray(worker.worker_threads)) {
          const liveWorkers = worker.worker_threads.filter((thread) => thread.finished === false).length;
          rows.push(effectRow("Worker 设施", true, "grant=" + worker.grant_id
            + " worker_threads=" + worker.worker_threads.length
            + " live_workers=" + liveWorkers
            + " active_workers=" + worker.executing_leases
            + " capacity=" + worker.max_workers
            + " exited=" + worker.exited_workers + " detached=" + worker.detached_workers
            + " unsettled_jobs=" + worker.unsettled_jobs
            + " executing=" + worker.executing_leases + " queued=" + worker.queued_leases
            + " completed_undrained=" + worker.completed_undrained
            + " req_bytes=" + worker.unsettled_request_bytes
            + " res_bytes=" + worker.unsettled_result_bytes
            + " totals=" + JSON.stringify(worker.totals || {})
            + " cleanup=" + JSON.stringify(worker.cleanup_pending || null)
            + " leases=" + JSON.stringify((worker.leases || []).map((lease) => ({
              key: lease.scoped_key, run: lease.run_id, node: lease.node_id,
              state: lease.state, started_at: lease.started_at_ms,
              completed_at: lease.completed_at_ms, worker: lease.worker,
              settled: lease.budget_settled,
            })))));
        } else {
          rows.push(effectRow("Worker 设施", false, "unavailable（缺少真实线程观测，不返回零值）"));
        }
      } catch (error) {
        // Absent facility: the historical inline execution path is active.
        rows.push(effectRow("Worker 设施", true, "未启用（内联执行路径） "
          + String(error.code || "")));
      }
      // Pending effects come from the run owners' dispatch records only.
      let pending = [];
      if (instance) {
        const data = await session("studio.effect.pending_for_instance", {
          session_id: effectSessionId(), instance_id: instance,
        }, true);
        pending = data.pending || [];
      } else if (effectRunId()) {
        const data = await session("studio.effect.pending", {
          session_id: effectSessionId(), run_id: effectRunId(),
        }, true);
        pending = (data.pending || []).map((row) => Object.assign({ run_id: effectRunId() }, row));
      }
      rows.push(effectRow("Pending", true, JSON.stringify(pending)));
      for (const row of pending) {
        rows.push(effectRow("等待", true, "run=" + row.run_id + " occ=" + row.occurrence
          + " attempt=" + row.attempt + " component=" + row.component
          + " inv=" + row.invocation_id
          + " logical_turn=" + row.deadline_turn
          + " queue_ms=" + row.queue_deadline_ms
          + " dispatch_ms=" + row.dispatch_deadline_ms
          + " completion_ms=" + row.completion_deadline_ms
          + " cancel_ms=" + row.cancel_deadline_ms
          + " started_at=" + row.execution_started_at_ms
          + " completed_at=" + row.transport_completed_at_ms
          + " adapter=" + row.adapter_id + " profile=" + row.profile_digest
          + " policy=" + row.policy_digest + " request=" + row.request_digest));
      }
      if (pending[0]) {
        const row = pending[0];
        document.getElementById("effect-invocation").value = row.invocation_id || "";
        document.getElementById("effect-request-digest").value = row.request_digest || "";
        document.getElementById("effect-completion-token").value = row.completion_token || "";
        document.getElementById("effect-occurrence").value = row.occurrence || "";
        document.getElementById("effect-attempt").value = String(row.attempt || 1);
      }
      if (effectRunId()) {
        try {
          const log = await session("studio.effect.delivery_log", {
            session_id: effectSessionId(), run_id: effectRunId(),
          }, true);
          rows.push(effectRow("交付分类", true, JSON.stringify(log.deliveries || [])));
        } catch (error) {
          rows.push(effectRow("交付分类", false, String(error.message || error)));
        }
        try {
          const decisions = await session("studio.effect.time_decisions", {
            session_id: effectSessionId(), run_id: effectRunId(),
          }, true);
          rows.push(effectRow("时间决定", true, JSON.stringify(decisions.decisions || [])
            + " replay_reads_clock=" + decisions.replay_reads_clock));
        } catch (error) {
          rows.push(effectRow("时间决定", false, String(error.message || error)));
        }
        try {
          const origins = await session("studio.effect.origins", {
            session_id: effectSessionId(), run_id: effectRunId(),
          }, true);
          rows.push(effectRow("Tool 来源", true, JSON.stringify(origins.origins || [])));
        } catch (error) {
          rows.push(effectRow("Tool 来源", false, String(error.message || error)));
        }
        try {
          const calls = await session("agent.run.calls", {
            session_id: effectSessionId(), run_id: effectRunId(),
          }, true);
          const observed = (calls.calls || []).filter((call) => call.kind === "tool" && call.outcome === "observation");
          const declared = (calls.calls || []).filter((call) => call.kind === "model" && call.outcome === "action");
          rows.push(effectRow("调用事实", true, JSON.stringify((calls.calls || []).map((call) => ({
            component: call.component, adapter: call.adapter_id, kind: call.kind,
            attempt: call.attempt, outcome: call.outcome, profile: call.profile_digest,
            request: call.request_digest,
          })))));
          if (declared.length && !observed.length) {
            rows.push(effectRow("输出语义", true, "Action 仅为 Model 声明输出；没有 Tool observation，不能宣称工具业务已执行"));
          }
        } catch (error) {
          rows.push(effectRow("调用事实", false, String(error.message || error)));
        }
        try {
          const budget = await session("run.budget", {
            session_id: effectSessionId(), run_id: effectRunId(),
          }, true);
          rows.push(effectRow("预算", true, JSON.stringify(budget)));
        } catch (error) {
          rows.push(effectRow("预算", false, String(error.message || error)));
        }
      }
      renderEffectView(rows.join(""));
      return pending;
    }
    document.getElementById("effect-enable")?.addEventListener("click", async () => {
      try {
        const deadline = Number(document.getElementById("effect-deadline").value.trim());
        const capacity = Number(document.getElementById("effect-capacity").value.trim());
        const autoSettle = Number(
          (document.getElementById("effect-auto-settle") || { value: "1" }).value.trim(),
        );
        const mode = document.getElementById("effect-mode").value;
        const data = await session("studio.effect.enable", {
          session_id: effectSessionId(),
          mode: mode,
          capacity: Number.isFinite(capacity) && capacity > 0 ? capacity : 8,
          deadline_turns: Number.isFinite(deadline) && deadline > 0 ? deadline : null,
          auto_settle_after: mode === "automatic" && Number.isFinite(autoSettle) && autoSettle >= 1
            ? Math.floor(autoSettle)
            : 1,
        }, true);
        write("effect-enable mode=" + data.mode + " logical_deadline=" + JSON.stringify(data.deadline_turns), true);
      } catch (error) {
        write("effect-enable FAIL " + String(error && error.message), false);
      }
    });
    /* One bounded advance of the current collaboration: the run owner's
     * explicit host execution step runs due invocations, then the polls read
     * the completion inbox once — never busy-polled, never poll-executed. */
    document.getElementById("effect-advance")?.addEventListener("click", async () => {
      try {
        const inspect = await effectAdvance();
        write("effect-advance phase=" + (inspect.phase || "?"), true);
        await refreshEffectView();
      } catch (error) {
        write("effect-advance FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("effect-refresh")?.addEventListener("click", () => {
      refreshEffectView().catch((error) => write("effect-refresh FAIL " + String(error && error.message), false));
    });
    /* Deterministic wait window for the current waiting invocation: a real
     * readiness horizon in bounded host execution steps. This never settles,
     * fabricates or cancels anything. */
    document.getElementById("effect-ready-apply")?.addEventListener("click", async () => {
      try {
        const invocation = document.getElementById("effect-invocation").value.trim();
        if (!invocation) throw new Error("missing invocation id");
        const steps = Number(document.getElementById("effect-ready-steps").value.trim());
        if (!Number.isFinite(steps) || steps < 1) throw new Error("steps must be a positive integer");
        const run = effectRunId();
        if (!run) throw new Error("join a collaboration first");
        const data = await session("studio.effect.ready_after", {
          session_id: effectSessionId(), run_id: run, invocation_id: invocation, steps,
        }, true);
        write("effect-ready-after run=" + data.run_id + " inv=" + data.invocation_id
          + " steps=" + data.ready_after_steps, true);
        await refreshEffectView();
      } catch (error) {
        write("effect-ready-after FAIL " + String(error && error.message), false);
      }
    });
    /* One bounded advance of the current collaboration run: the host
     * execution step and the inbox polls are decoupled control planes. */
    async function effectAdvance() {
      const instance = effectInstance();
      if (instance) {
        // A prepared instance must start before it can advance; an already
        // running instance ignores the start call.
        await session("agent.orchestration.instance.start", {
          session_id: effectSessionId(), instance_id: instance,
        }, true).catch(() => null);
        const advanced = await session("agent.orchestration.instance.advance", {
          session_id: effectSessionId(), instance_id: instance, max_actions: 1,
        }, true);
        const inspect = advanced.inspect || advanced;
        global.__studioRunId = ((inspect.history || []).map((row) => row.run_id).find(Boolean))
          || global.__studioRunId || "";
        return inspect;
      }
      throw new Error("join a collaboration first");
    }
    document.getElementById("effect-settle")?.addEventListener("click", async () => {
      try {
        const invocation = document.getElementById("effect-invocation").value.trim();
        if (!invocation) throw new Error("missing invocation id");
        const data = await session("studio.effect.settle", {
          session_id: effectSessionId(),
          run_id: effectRunId() || null,
          invocation_id: invocation,
        }, true);
        write("effect-settle " + data.settled, true);
        const inspect = await effectAdvance();
        write("effect-advance phase=" + (inspect.phase || "?"), true);
        await refreshEffectView();
      } catch (error) {
        write("effect-settle FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("effect-settle-all")?.addEventListener("click", async () => {
      try {
        const data = await session("studio.effect.settle_all", {
          session_id: effectSessionId(), limit: 8,
        }, true);
        write("effect-settle-all marked=" + data.marked, true);
        const inspect = await effectAdvance();
        write("effect-advance phase=" + (inspect.phase || "?"), true);
        await refreshEffectView();
      } catch (error) {
        write("effect-settle-all FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("effect-deliver")?.addEventListener("click", async () => {
      try {
        const invocation = document.getElementById("effect-invocation").value.trim();
        const requestDigest = document.getElementById("effect-request-digest").value.trim();
        const token = document.getElementById("effect-completion-token").value.trim();
        if (!invocation || !requestDigest || !token) {
          throw new Error("manual/test completion needs invocation, request digest and run-bound token");
        }
        const source = document.getElementById("effect-source").value;
        const output = document.getElementById("effect-output").value.trim();
        const data = await session("studio.effect.complete", {
          session_id: effectSessionId(), run_id: effectRunId(),
          invocation_id: invocation,
          request_digest: requestDigest,
          completion_token: token,
          source: source,
          output: output || null,
          failure: output ? null : "owner refused",
        }, true);
        write("effect-deliver " + data.disposition + " source=" + data.source, data.disposition === "queued");
        const inspect = await effectAdvance();
        write("effect-advance phase=" + (inspect.phase || "?"), true);
        await refreshEffectView();
      } catch (error) {
        write("effect-deliver FAIL " + String(error && error.message), false);
      }
    });
    /* Bounded Automatic rounds: every round is one explicit backend request;
     * stopping the loop is frontend-only and never cancels the transport. */
    let effectAutoRunning = false;
    document.getElementById("effect-auto")?.addEventListener("click", async () => {
      if (effectAutoRunning) return;
      effectAutoRunning = true;
      try {
        const instance = effectInstance();
        if (!instance) throw new Error("join a collaboration first");
        await session("agent.orchestration.instance.start", {
          session_id: effectSessionId(), instance_id: instance,
        }, true).catch(() => null);
        let inspect = null;
        for (let round = 0; round < 12 && effectAutoRunning; round += 1) {
          const advanced = await session("agent.orchestration.instance.advance", {
            session_id: effectSessionId(), instance_id: instance, max_actions: 4,
          }, true);
          inspect = advanced.inspect || advanced;
          const phase = inspect.phase || advanced.phase;
          if (phase === "succeeded" || phase === "failed" || phase === "cancelled") break;
          await sleep(150);
        }
        if (inspect) {
          global.__studioRunId = ((inspect.history || []).map((row) => row.run_id).find(Boolean))
            || global.__studioRunId || "";
          write("effect-auto phase=" + (inspect.phase || "?"), true);
        }
        await refreshEffectView();
      } catch (error) {
        write("effect-auto FAIL " + String(error && error.message), false);
      } finally {
        effectAutoRunning = false;
      }
    });
    /* Stopping only halts the frontend loop. Pending transport jobs stay owned
     * by the backend; use effect-close or the cancel button for real closure. */
    document.getElementById("effect-stop")?.addEventListener("click", () => {
      effectAutoRunning = false;
      write("effect-stop frontend-only; transport remains owned", true);
    });
    document.getElementById("effect-close")?.addEventListener("click", async () => {
      try {
        const data = await session("studio.effect.close", {
          session_id: effectSessionId(),
        }, true);
        write("effect-close pending=" + data.pending.length + " transport_cancelled=" + data.transport_cancelled, true);
        await refreshEffectView();
      } catch (error) {
        write("effect-close FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("effect-resolve")?.addEventListener("click", async () => {
      try {
        const occurrence = document.getElementById("effect-occurrence").value.trim();
        if (!occurrence) throw new Error("missing occurrence");
        const attempt = Number(document.getElementById("effect-attempt").value.trim()) || 1;
        const data = await session("studio.effect.resolve_recovery", {
          session_id: effectSessionId(), run_id: effectRunId(),
          occurrence: occurrence, attempt: attempt,
        }, true);
        write("effect-resolve resolved=" + data.resolved, true);
        const inspect = await effectAdvance();
        write("effect-advance phase=" + (inspect.phase || "?"), true);
        await refreshEffectView();
      } catch (error) {
        write("effect-resolve FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("effect-cancel")?.addEventListener("click", async () => {
      try {
        const instance = effectInstance();
        if (!instance) throw new Error("join a collaboration first");
        // A collaboration child run is orchestration-owned: cancellation goes
        // through the instance's cooperative cancel path, never a direct
        // task cancel on a run the instance owns.
        const cancelled = await session("agent.orchestration.instance.cancel", {
          session_id: effectSessionId(), instance_id: instance,
        }, true);
        write("effect-cancel phase=" + (cancelled.phase || "?"), true);
        const inspect = await effectAdvance();
        write("effect-advance phase=" + (inspect.phase || "?"), true);
        await refreshEffectView();
      } catch (error) {
        write("effect-cancel FAIL " + String(error && error.message), false);
      }
    });

    document.getElementById("studio-observe-canvas")?.addEventListener("click", async () => {
      try {
        const collab = global.__studioCollab;
        if (!collab) throw new Error("join a collaboration first");
        const observed = await session("agent.orchestration.instance.observe", {
          session_id: "studio-session",
          instance_id: collab.instance_id,
          cursor: 0,
          limit: 32,
        }, true);
        const runId = global.__studioRunId || "";
        let trace = null;
        if (runId.trim() && global.__studioHarness) {
          trace = await session("studio.harness.trace", {
            session_id: "studio-session",
            run_id: runId.trim(),
            document: global.__studioHarness,
          }, true);
        }
        const kinds = (observed.events || []).map((event) => event.kind || "").filter(Boolean);
        const modelInputs = (trace && Array.isArray(trace.nodes) ? trace.nodes : [])
          .filter((node) => node.role === "agent")
          .map((node) => ({
            node: node.user_node,
            invocation: node.occurrence,
            inputs: node.inputs || {},
            handler_output: node.handler_output || "",
          }));
        const carries = trace && Array.isArray(trace.carries) ? trace.carries : [];
        const loops = trace && Array.isArray(trace.loops) ? trace.loops : [];
        const budget = trace && trace.budget ? trace.budget : null;
        write(
          "observe-canvas events=" + ((observed.events || []).length)
            + " kinds=" + kinds.join(",")
            + " terminal=" + (trace ? trace.terminal : "")
            + " nodes=" + JSON.stringify(trace ? trace.nodes : [])
            + " carries=" + JSON.stringify(carries)
            + " loops=" + JSON.stringify(loops)
            + " budget=" + JSON.stringify(budget)
            + " model_inputs=" + JSON.stringify(modelInputs),
          !trace || trace.terminal !== "failed",
        );
      } catch (error) {
        write("observe-canvas FAIL " + String(error && error.message), false);
      }
    });
    document.getElementById("studio-reopen-canvas")?.addEventListener("click", async () => {
      try {
        const name = projectName();
        const id = (global.__studioHarness && global.__studioHarness.id)
          || document.getElementById("studio-harness-id").value.trim();
        const opened = await session("studio.project.open", {
          session_id: "studio-session",
          name: name,
        }, true);
        const read = await session("studio.project.read", {
          session_id: "studio-session",
          name: name,
          kind: "harness",
          asset: id,
        }, true);
        const nodes = (read.document && read.document.nodes) || [];
        write(
          "reopen-canvas assets=" + JSON.stringify(api.assetRows(opened.assets))
            + " nodes=" + nodes.map((node) => node.id + ":" + node.kind).join(",")
            + " edges=" + ((read.document && read.document.edges) || []).length,
          nodes.length > 0,
        );
      } catch (error) {
        write("reopen-canvas FAIL " + String(error && error.message), false);
      }
    });
  }

  if (typeof document !== "undefined") {
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", boot);
    else boot();
  }
})(typeof window !== "undefined" ? window : globalThis);
