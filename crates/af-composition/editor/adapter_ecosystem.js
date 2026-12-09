/* Adapter ecosystem over the existing Studio session API.
   Every button posts a real session op; nothing is generated in the page.
   Registered providers/models/tools come from the backend registry, so an
   implementation that is not wired can never be displayed as available. */
(function initAdapterEcosystem(global) {
  "use strict";

  function $(id) {
    return document.getElementById(id);
  }

  function studio() {
    return global.StudioWorkspace;
  }

  function write(payload) {
    const view = $("eco-view");
    if (!view) return;
    const text = typeof payload === "string" ? payload : JSON.stringify(payload, null, 1);
    const pre = document.createElement("pre");
    pre.textContent = text;
    view.textContent = "";
    view.appendChild(pre);
  }

  async function ensureSession() {
    const api = studio();
    if (!api || !api.session) return false;
    try {
      await api.session("session.create", { session_id: "studio-session" }, true);
    } catch {
      // The session already exists; every op below still runs against it.
    }
    try {
      // Register the builtin deterministic adapters so tool definitions and
      // catalogs resolve against live implementations.
      await api.session("agent.registry.bootstrap", { session_id: "studio-session" }, true);
    } catch {
      // The registry is already bootstrapped.
    }
    return true;
  }

  async function run(op, params) {
    const api = studio();
    if (!api || !api.session) {
      write("先在 Studio 面板连接（bearer token）。");
      return null;
    }
    await ensureSession();
    const data = await api.session(op, params, true);
    write({ op: op, result: data });
    return data;
  }

  function catalog(value) {
    return String(value || "")
      .split(",")
      .map((item) => item.trim())
      .filter((item) => item.length > 0);
  }

  function bucket(name) {
    // Remember the last registered profile document so 复制为新版本 works
    // without retyping configuration.
    global.__AfEcoState = global.__AfEcoState || {};
    if (name !== undefined) global.__AfEcoState.lastProfile = name;
    return global.__AfEcoState.lastProfile;
  }

  function bind(id, handler) {
    const button = $(id);
    if (!button) return;
    button.addEventListener("click", async () => {
      button.disabled = true;
      try {
        await handler();
      } catch (error) {
        write(String(error && error.message ? error.message : error));
      } finally {
        button.disabled = false;
      }
    });
  }

  bind("eco-model-register", async () => {
    const data = await run("extension.model.register", {
      session_id: "studio-session",
      model_id: $("eco-model-id").value.trim(),
      version: $("eco-model-version").value.trim() || "1.0.0",
      provider_id: "local-provider",
      provider_version: "1.0.0",
      tool_catalog: catalog($("eco-model-catalog").value),
      model_budget: Number($("eco-model-budget").value) || 8,
      tool_budget: 8,
    });
    if (data) {
      // Subsequent create-agent flows bind this implementation identity.
      global.__studioModelAdapter = data.model_id;
    }
  });

  bind("eco-tool-define", async () => {
    const adapter = $("eco-tool-adapter").value.trim();
    const param = $("eco-tool-param").value.trim();
    await run("extension.tool.define", {
      session_id: "studio-session",
      tool: {
        format: "agentflow.tool-definition.experimental",
        tool_id: adapter,
        version: "1.0.0",
        implementation_id: adapter,
        implementation_version: "1.0.0",
        params: param
          ? [
              {
                name: param,
                value_type: $("eco-tool-type").value,
                required: $("eco-tool-required").checked,
                max_bytes: 256,
              },
            ]
          : [],
        returns: { value_type: "string", max_bytes: 256 },
        side_effect: "pure",
        max_request_bytes: 4096,
      },
    });
  });

  function profileDocument(id, version, config) {
    return {
      format: "agentflow.adapter-profile.experimental",
      profile_id: id,
      profile_version: version,
      implementation_id: $("eco-profile-impl").value.trim() || "studio-model",
      implementation_version: $("eco-model-version").value.trim() || "1.0.0",
      kind: "model",
      config: config,
      tool_catalog: catalog($("eco-profile-catalog").value),
      tool_call_limit: 4,
      prompt_template: "task={task}\nobs={observation}",
      context_fields: ["task", "observation"],
      input_type: "string",
      output_type: "string",
      failure_types: ["capability"],
      model_budget: Number($("eco-model-budget").value) || 8,
      tool_budget: 8,
    };
  }

  bind("eco-profile-register", async () => {
    const id = $("eco-profile-id").value.trim();
    const version = $("eco-profile-version").value.trim() || "1.0.0";
    const document = profileDocument(id, version, {
      default_tool: $("eco-profile-default").value.trim(),
      final_on_observation: $("eco-profile-final").checked ? "true" : "false",
    });
    bucket(document);
    await run("studio.profile.register", {
      session_id: "studio-session",
      profile: document,
    });
  });

  bind("eco-profile-copy", async () => {
    const base = bucket();
    if (!base) {
      write("先创建一个 Profile，再复制为新版本。");
      return;
    }
    const next = JSON.parse(JSON.stringify(base));
    const current = next.profile_version;
    const bumped = String(Number(current) + 1 || 1);
    next.profile_version = bumped;
    $("eco-profile-version").value = bumped;
    await run("studio.profile.register", {
      session_id: "studio-session",
      profile: next,
    });
  });

  bind("eco-seal", async () => {
    await run("studio.instance.seal", {
      session_id: "studio-session",
      instance_id: $("eco-seal-instance").value.trim(),
      profiles: [
        {
          component: $("eco-seal-component").value.trim(),
          profile_id: $("eco-seal-profile").value.trim(),
          profile_version: $("eco-seal-version").value.trim() || "1.0.0",
        },
      ],
    });
  });

  bind("eco-calls", async () => {
    const runId = $("eco-calls-run").value.trim();
    await run("agent.run.calls", {
      session_id: "studio-session",
      run_id: runId || null,
    });
  });

  bind("eco-list-providers", async () => {
    await run("extension.provider.list", { session_id: "studio-session" });
  });

  bind("eco-list-tools", async () => {
    await run("extension.tool.list", { session_id: "studio-session" });
  });

  bind("eco-list-profiles", async () => {
    await run("studio.profile.list", { session_id: "studio-session" });
  });
})(window);
