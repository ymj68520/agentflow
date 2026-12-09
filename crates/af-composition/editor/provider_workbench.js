/* Provider execution workbench over the existing Studio session API.
   Every button posts a real session op; the page never fabricates a provider
   response and never accepts credential material. The offline scripted
   transport registration, the real provider-model binding and the sealed
   profile all enter the runtime registries, so a provider that is not wired
   can never be displayed as available. The host declarations (transports and
   bindings) are kept in the page's host state and are re-submitted with the
   project restore request — a restore without a legal host declaration or
   with a divergent script/protocol/capability set is refused by the backend. */
(function initProviderWorkbench(global) {
  "use strict";

  function $(id) {
    return document.getElementById(id);
  }

  function studio() {
    return global.StudioWorkspace;
  }

  function write(payload) {
    const view = $("pvd-view");
    if (!view) return;
    const text = typeof payload === "string" ? payload : JSON.stringify(payload, null, 1);
    const pre = document.createElement("pre");
    pre.textContent = text;
    view.textContent = "";
    view.appendChild(pre);
  }

  function hostState() {
    global.__AfProviderHost = global.__AfProviderHost || { transports: [], bindings: [] };
    return global.__AfProviderHost;
  }

  async function ensureSession() {
    const api = studio();
    if (!api || !api.session) return false;
    try {
      await api.session("session.create", { session_id: "studio-session" }, true);
    } catch {
      // The session already exists.
    }
    try {
      await api.session("agent.registry.bootstrap", { session_id: "studio-session" }, true);
    } catch {
      // Already bootstrapped.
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

  function list(value) {
    return String(value || "")
      .split(",")
      .map((item) => item.trim())
      .filter((item) => item.length > 0);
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

  function transportDeclaration() {
    let turns = [];
    try {
      turns = JSON.parse($("pvd-turns").value || "[]");
    } catch (error) {
      throw new Error("脚本回合不是合法 JSON: " + (error && error.message));
    }
    return {
      provider_id: $("pvd-provider-id").value.trim(),
      model_id: $("pvd-model-id").value.trim(),
      model_version: $("pvd-model-version").value.trim() || "1.0.0",
      protocol: $("pvd-protocol").value,
      turns: turns,
    };
  }

  bind("pvd-transport-register", async () => {
    const declaration = transportDeclaration();
    const data = await run("extension.provider.transport.register", {
      session_id: "studio-session",
      ...declaration,
    });
    if (!data) return;
    const host = hostState();
    const index = host.transports.findIndex((row) =>
      row.provider_id === declaration.provider_id && row.model_id === declaration.model_id);
    if (index >= 0) host.transports[index] = declaration;
    else host.transports.push(declaration);
    write({
      registered: true,
      external_service: false,
      host_declaration: declaration,
      declared_transports: host.transports.length,
    });
  });

  bind("pvd-model-bind", async () => {
    const binding = {
      provider_id: $("pvd-provider-id").value.trim(),
      model_id: $("pvd-model-id").value.trim(),
      adapter_id: $("pvd-adapter-id").value.trim(),
      version: "1.0.0",
      protocol: $("pvd-protocol").value,
      system_prompt: $("pvd-system-prompt").value,
      prompt_template: $("pvd-prompt-template").value.trim() || null,
      context_fields: list($("pvd-context-fields").value),
      tools: list($("pvd-tools").value),
    };
    if (binding.prompt_template === null) delete binding.prompt_template;
    if (binding.context_fields.length === 0) delete binding.context_fields;
    const exactPins = global.__round27ProviderToolPins || {};
    const toolPins = Object.fromEntries(binding.tools
      .filter((tool) => exactPins[tool])
      .map((tool) => [tool, exactPins[tool]]));
    if (Object.keys(toolPins).length) binding.tool_pins = toolPins;
    const ceiling = $("pvd-max-response").value.trim();
    if (ceiling) binding.max_response_bytes = Number(ceiling);
    const data = await run("extension.provider.model.bind", {
      session_id: "studio-session",
      ...binding,
    });
    if (!data) return;
    const host = hostState();
    const index = host.bindings.findIndex((row) => row.adapter_id === binding.adapter_id);
    if (index >= 0) host.bindings[index] = binding;
    else host.bindings.push(binding);
    write({
      bound_adapter: data.adapter_id,
      implementation_digest: data.implementation_digest,
      contract_pin: data.contract_pin,
      external_service: false,
      host_binding_declaration: binding,
    });
  });

  bind("pvd-profile-register", async () => {
    const catalog = list($("pvd-profile-catalog").value);
    await run("studio.profile.register", {
      session_id: "studio-session",
      profile: {
        format: "agentflow.adapter-profile.experimental",
        profile_id: $("pvd-profile-id").value.trim(),
        profile_version: $("pvd-profile-version").value.trim() || "1.0.0",
        implementation_id: $("pvd-profile-impl").value.trim(),
        implementation_version: "1.0.0",
        kind: "model",
        config: {
          default_tool: catalog[0] || "echo",
          final_on_observation: "true",
        },
        tool_catalog: catalog,
        tool_call_limit: 2,
        prompt_template: "task={task}",
        context_fields: ["task"],
        input_type: "string",
        output_type: "string",
        failure_types: ["capability"],
        model_budget: 8,
        tool_budget: 8,
      },
    });
  });

  bind("pvd-seal", async () => {
    await run("studio.instance.seal", {
      session_id: "studio-session",
      instance_id: $("pvd-seal-instance").value.trim(),
      profiles: [
        {
          component: $("pvd-seal-component").value.trim(),
          profile_id: $("pvd-seal-profile").value.trim(),
          profile_version: $("pvd-profile-version").value.trim() || "1.0.0",
        },
      ],
    });
  });

  bind("pvd-list", async () => {
    await run("extension.provider.transport.list", { session_id: "studio-session" });
  });

  /* InvocationPolicy configuration: the typed values are written into the
     current harness document's model nodes before assembly, so the policy
     enters the real compile/admission path like any harness-authored policy.
     The page never fabricates a policy decision; it only authors the
     declaration the compiler then validates and seals. */
  bind("pvd-policy-apply", async () => {
    const harness = global.__studioHarness;
    if (!harness || !Array.isArray(harness.nodes)) {
      write("先装配（或注入）harness，再应用 InvocationPolicy。");
      return;
    }
    const timeout = Number($("pvd-policy-timeout").value.trim());
    const pending = Number($("pvd-policy-pending").value.trim());
    const sideEffect = $("pvd-policy-effect").value;
    if (!Number.isFinite(timeout) || timeout <= 0) {
      throw new Error("completion_timeout_ms 必须是正整数");
    }
    if (!Number.isFinite(pending) || pending <= 0) {
      throw new Error("max_pending 必须是正整数");
    }
    const applied = [];
    for (const node of harness.nodes) {
      if (node && (node.kind === "model" || node.kind === "agent")) {
        node.policy = {
          completion_timeout_ms: Math.floor(timeout),
          max_pending: Math.floor(pending),
          side_effect: sideEffect,
        };
        applied.push(node.id);
      }
    }
    if (!applied.length) {
      write("harness 中没有 model 节点可应用策略。");
      return;
    }
    global.__studioHarnessKey = JSON.stringify(harness);
    write({
      invocation_policy_applied: true,
      nodes: applied,
      policy: { completion_timeout_ms: Math.floor(timeout), max_pending: Math.floor(pending), side_effect: sideEffect },
      note: "策略随 harness 文档进入真实 Compiler → Admission 密封",
    });
  });
// ---------------------------------------------------------------------------
  // Round24 live provider (AF-R24-LIVE-GRANT-001): read-only status surface
  // plus the two grant-pinned activation ops. There is deliberately no input
  // for endpoint, budget, permission or ceiling: everything is pinned by the
  // grant constants server-side, and a normal user cannot widen any of them.
  // ---------------------------------------------------------------------------

  function writeLive(payload) {
    const view = $("lvp-view");
    if (!view) return;
    const text = typeof payload === "string" ? payload : JSON.stringify(payload, null, 1);
    const pre = document.createElement("pre");
    pre.textContent = text;
    view.textContent = "";
    view.appendChild(pre);
  }

  bind("lvp-enable", async () => {
    const data = await run("studio.liveprovider.enable", { session_id: "studio-session" });
    if (data) {
      const host = hostState();
      const declaration = {
        provider_id: "cordapp",
        model_id: "deepseek-flash",
        model_version: "grant-001-pinned",
        protocol: "openai-chat-completions-live",
      };
      const index = host.transports.findIndex((row) =>
        row.provider_id === declaration.provider_id && row.model_id === declaration.model_id);
      if (index >= 0) host.transports[index] = declaration;
      else host.transports.push(declaration);
      writeLive({ live_provider: data });
    }
  });

  bind("lvp-status", async () => {
    const data = await run("studio.liveprovider.status", { session_id: "studio-session" });
    if (data) writeLive({ live_provider_status: data });
  });

  bind("lvp-block-register", async () => {
    const data = await run("studio.liveprovider.register_blocking_fixture", {
      session_id: "studio-session",
    });
    if (data) writeLive({ blocking_fixture: data });
  });

  bind("lvp-block-release", async () => {
    const data = await run("studio.liveprovider.release_blocking_fixture", {
      session_id: "studio-session",
    });
    if (data) writeLive({ blocking_release: data });
  });

  // Round39 P0 (`PRODUCT_MODEL_CONFIGURATION`): the ordinary-user entry that
  // binds the grant-authorized REAL network model to a user harness. The
  // provider/model identity, protocol and credential handle are the pinned
  // grant constants; only the adapter id, system prompt and the pure-tool
  // selection are user inputs. Any unauthorized or misconfigured attempt is
  // refused by the backend BEFORE any request could be sent.
  bind("lvp-model-bind", async () => {
    const view = $("lvp-bind-view");
    const binding = {
      session_id: "studio-session",
      provider_id: "cordapp",
      model_id: "deepseek-flash",
      adapter_id: $("lvp-bind-adapter").value.trim() || "live-plan-model",
      version: "1.0.0",
      protocol: "openai-chat-completions-live",
      credential_handle: "env:AF_R24_LIVE_API_KEY",
      system_prompt: $("lvp-bind-system").value,
      max_response_bytes: 4096,
      timeout_ms: 30000,
    };
    const tools = ($("lvp-bind-tools").value || "").split(",")
      .map((tool) => tool.trim()).filter(Boolean);
    if (tools.length) binding.tools = tools;
    const data = await run("extension.provider.model.bind", binding);
    if (data && view) {
      const pre = document.createElement("pre");
      pre.textContent = JSON.stringify({ live_model_binding: data }, null, 1);
      view.textContent = "";
      view.appendChild(pre);
      const host = hostState();
      const declaration = {
        adapter_id: binding.adapter_id,
        provider_id: binding.provider_id,
        model_id: binding.model_id,
        version: binding.version,
        protocol: binding.protocol,
        credential_handle: binding.credential_handle,
        system_prompt: binding.system_prompt,
        tools: binding.tools || [],
        max_response_bytes: binding.max_response_bytes,
        timeout_ms: binding.timeout_ms,
        model_class: "live_network",
      };
      const index = host.bindings.findIndex((row) => row.adapter_id === declaration.adapter_id);
      if (index >= 0) host.bindings[index] = declaration;
      else host.bindings.push(declaration);
    }
  });
})(window);
