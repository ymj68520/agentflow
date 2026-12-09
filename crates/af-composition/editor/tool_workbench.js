/* Round27 unified, capability-bound tool workbench.
   All business assets and results cross the existing Session API. */
(function initToolWorkbench(global) {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const state = { rows: [], selected: null, runSeq: 0 };
  const api = {};
  global.AfToolWorkbench = api;

  function session(op, params = {}) {
    const studio = global.StudioWorkspace;
    if (!studio || !studio.session) throw new Error("先连接 Studio");
    return studio.session(op, { session_id: "studio-session", ...params }, true);
  }
  function projectName() { return $("studio-project").value.trim(); }
  function write(value) {
    const view = $("tw-observation");
    const pre = document.createElement("pre");
    pre.textContent = typeof value === "string" ? value : JSON.stringify(value, null, 2);
    view.textContent = "";
    view.appendChild(pre);
  }
  function pinOf(row) {
    const def = row.definition;
    return {
      tool_id: def.tool_id,
      version: def.version,
      definition_digest: def.definition_digest,
    };
  }
  function component() { return $("tw-component").value.trim() || "tool-a"; }
  function selectedPin() { return state.selected ? pinOf(state.selected) : null; }
  function hostDeclarations() {
    global.__round27LocalTools = global.__round27LocalTools || [];
    return global.__round27LocalTools;
  }
  function updateMissing() {
    const grants = new Set(global.__studioExplicitCapabilities || []);
    const pin = selectedPin();
    $("tw-missing").textContent = pin
      ? `required=local_data_read · granted=${grants.has("local_data_read")} · pin=${pin.tool_id}@${pin.version} · component=${component()}`
      : "required=local_data_read · 未选择精确 ToolDefinition Pin";
  }
  function selectRow(row) {
    state.selected = row;
    const def = row.definition;
    $("tw-adapter-id").value = row.adapter_id;
    $("tw-tool-id").value = def.tool_id;
    $("tw-tool-version").value = def.version;
    global.__studioToolPins = global.__studioToolPins || {};
    global.__studioToolPins[component()] = pinOf(row);
    global.__studioToolImplementations = global.__studioToolImplementations || {};
    global.__studioToolImplementations[component()] = row.adapter_id;
    global.__round27ProviderToolPins = global.__round27ProviderToolPins || {};
    global.__round27ProviderToolPins[def.tool_id] = pinOf(row);
    updateMissing();
  }

  function schemaFor(operation) {
    if (operation === "local-json-transform@1") {
      return [
        ["document", "string", true, 60000], ["path", "string", false, 256],
        ["where", "string", false, 1024], ["select", "string", false, 1024],
        ["max_results", "int64", false, 8],
      ];
    }
    if (operation === "local-validate-compare@1") {
      return [
        ["left", "string", true, 30000], ["right", "string", true, 30000],
        ["parse_json", "bool", false, 8], ["required", "string", false, 2048],
        ["expect_equal", "bool", false, 8],
      ];
    }
    return [
      ["text", "string", true, 60000], ["query", "string", true, 1024],
      ["ignore_case", "bool", false, 8], ["max_results", "int64", false, 8],
    ];
  }
  function definitionDocument() {
    const operation = $("tw-operation").value;
    return {
      format: "agentflow.tool-definition.experimental",
      tool_id: $("tw-tool-id").value.trim(),
      version: $("tw-tool-version").value.trim(),
      implementation_id: $("tw-adapter-id").value.trim(),
      implementation_version: "1.0.0",
      params: schemaFor(operation).map(([name, value_type, required, max_bytes]) => ({
        name, value_type, required, max_bytes,
      })),
      returns: { value_type: "string", max_bytes: 60000 },
      capabilities: ["local_data_read"],
      side_effect: "pure",
      max_request_bytes: 60000,
      host_binding: "in-process-worker",
      failure_types: [
        "adapter_bad_parameters", "adapter_output_limit", "adapter_timeout", "adapter_cancelled",
      ],
      max_execution_ms: 1000,
    };
  }
  async function registerHost() {
    await session("session.create", {}).catch(() => null);
    await session("agent.registry.bootstrap", {}).catch(() => null);
    const declaration = {
      adapter_id: $("tw-adapter-id").value.trim(),
      version: "1.0.0",
      operation: $("tw-operation").value,
      result_cap: Number($("tw-result-cap").value) || 128,
    };
    const identity = await session("studio.tool.local.register", declaration);
    const rows = hostDeclarations();
    const index = rows.findIndex((row) => row.adapter_id === declaration.adapter_id);
    if (index >= 0) rows[index] = declaration;
    else rows.push(declaration);
    return identity;
  }
  function selectFixedMcpSearch() {
    const search = state.rows.find((row) => row.adapter_id === "local-mcp-round28"
      && row.definition.params.some((param) => param.name === "text")
      && row.definition.params.some((param) => param.name === "query"));
    if (!search) throw new Error("固定 MCP text_search 定义未进入目录");
    $("tw-operation").value = "local-text-search@1";
    selectRow(search);
    return true;
  }
  async function registerFixedMcp() {
    await session("session.create", {}).catch(() => null);
    await session("agent.registry.bootstrap", {}).catch(() => null);
    const registered = await session("studio.mcp.local.register", {});
    global.__round28Mcp = registered;
    global.__round28McpRedeclare = true;
    global.__round28McpTools = registered.tools || [];
    await refresh();
    selectFixedMcpSearch();
    write({ mcp_local: registered, authority: "fixed verified binary; no client launch parameters" });
    return registered;
  }
  async function mcpStatus() {
    const status = await session("studio.mcp.local.status", {});
    global.__round28Mcp = status;
    write({ mcp_local: status });
    return status;
  }
  async function shutdownFixedMcp() {
    const status = await session("studio.mcp.local.shutdown", {});
    global.__round28Mcp = status;
    write({ mcp_local: status });
    return status;
  }

  async function createAsset() {
    await registerHost();
    const result = await session("extension.tool.define", { tool: definitionDocument() });
    await refresh();
    const row = state.rows.find((candidate) => candidate.definition.definition_digest === result.definition_digest);
    if (row) selectRow(row);
    write({ asset: result, authorization: "unchanged; apply an explicit grant separately" });
  }
  async function copyVersion() {
    if (!state.selected) throw new Error("先选择工具版本");
    selectRow(state.selected);
    const current = $("tw-tool-version").value;
    const match = current.match(/^(.*?)(\d+)$/);
    $("tw-tool-version").value = match
      ? `${match[1]}${Number(match[2]) + 1}`
      : `${current}.1`;
    await createAsset();
  }

  function renderCatalog() {
    const view = $("tw-catalog");
    view.textContent = "";
    const table = document.createElement("table");
    table.className = "runtime-table";
    const header = document.createElement("tr");
    for (const text of ["Tool/版本", "实现/Pin", "Schema/限制", "授权/配置", "拖放"]) {
      const cell = document.createElement("th");
      cell.textContent = text;
      header.appendChild(cell);
    }
    table.appendChild(header);
    state.rows.forEach((row, index) => {
      const def = row.definition;
      const tr = document.createElement("tr");
      tr.dataset.toolIndex = String(index);
      const identity = document.createElement("td");
      identity.textContent = `${def.tool_id}@${def.version}\n${def.definition_digest}`;
      const implementation = document.createElement("td");
      implementation.textContent = `${row.adapter_id}@${row.adapter_version}\n${row.implementation_digest}`;
      const schema = document.createElement("td");
      const details = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = `${def.side_effect} · ${def.host_binding} · ${def.max_execution_ms}ms`;
      const pre = document.createElement("pre");
      pre.textContent = JSON.stringify({ params: def.params, returns: def.returns, failure_types: def.failure_types }, null, 1);
      details.append(summary, pre);
      schema.appendChild(details);
      const action = document.createElement("td");
      const configure = document.createElement("button");
      configure.type = "button";
      configure.textContent = "配置";
      configure.addEventListener("click", () => selectRow(row));
      action.appendChild(configure);
      const drag = document.createElement("button");
      drag.type = "button";
      drag.textContent = "拖到 Harness/Skill/模型目录";
      drag.className = "tw-drag";
      drag.addEventListener("click", () => selectRow(row));
      wireDrag(drag, row);
      const dragCell = document.createElement("td");
      dragCell.appendChild(drag);
      tr.append(identity, implementation, schema, action, dragCell);
      table.appendChild(tr);
    });
    view.appendChild(table);
  }

  function wireDrag(handle, row) {
    handle.style.touchAction = "none";
    handle.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      selectRow(row);
      const origin = { x: event.clientX, y: event.clientY };
      let ghost = null;
      const move = (e) => {
        if (!ghost && Math.hypot(e.clientX - origin.x, e.clientY - origin.y) > 6) {
          ghost = document.createElement("div");
          ghost.className = "drag-ghost";
          ghost.textContent = `Tool ${row.definition.tool_id}@${row.definition.version}`;
          document.body.appendChild(ghost);
        }
        if (ghost) {
          ghost.style.left = `${e.clientX + 10}px`;
          ghost.style.top = `${e.clientY + 10}px`;
        }
      };
      const up = (e) => {
        document.removeEventListener("pointermove", move);
        document.removeEventListener("pointerup", up);
        if (!ghost) return;
        ghost.remove();
        const target = document.elementFromPoint(e.clientX, e.clientY);
        if (!target) return;
        if (target.closest("#tw-skill-drop")) {
          bindSkill(row).catch((error) => write(String(error.message || error)));
          return;
        }
        const catalog = target.closest("textarea[data-tool-catalog]");
        if (catalog) {
          try {
            addToModelCatalog(row, catalog.dataset.toolCatalog);
          } catch (error) {
            write(String(error.message || error));
          }
          return;
        }
        if (target.closest("#canvas")) {
          stageTool(row).catch((error) => write(String(error.message || error)));
        }
      };
      document.addEventListener("pointermove", move);
      document.addEventListener("pointerup", up);
    });
  }

  function addToModelCatalog(row, componentName) {
    const documentValue = global.AfCanvas.currentDocument();
    const componentValue = (documentValue.components || []).find((rowValue) => rowValue.name === componentName);
    if (!componentValue) throw new Error(`模型组件 ${componentName} 不存在`);
    const next = global.NodeSettings.setToolCatalog(
      documentValue,
      componentName,
      [...(componentValue.tool_catalog || []), row.definition.tool_id],
    );
    global.AfCanvas.applyWorkflow(next);
    global.__round27ProviderToolPins = global.__round27ProviderToolPins || {};
    global.__round27ProviderToolPins[row.definition.tool_id] = pinOf(row);
    write({ model_catalog: row.definition.tool_id, exact_pin: pinOf(row), capability_granted: false });
  }

  async function stageTool(row = state.selected) {
    if (!row) throw new Error("先选择工具资产");
    selectRow(row);
    const id = $("studio-harness-id").value.trim() || "round27-skill-agent";
    const documentValue = {
      format: "agentflow.workflow.experimental",
      format_version: 1,
      name: id,
      root: "main",
      components: [
        {
          name: component(), version: "sim-1", role: "tool", behavior: "echo",
          prefix: "local", assembly_pin: `experimental-sim/${component()}@sim-1`, support: "simulated",
        },
        {
          name: "model-a", version: "sim-1", role: "agent", behavior: "react_model",
          prefix: row.definition.tool_id, assembly_pin: "experimental-sim/model-a@sim-1", support: "simulated",
          tool_catalog: [],
        },
      ],
      nodes: [
        { id: "task", kind: "input", name: "task", value_type: "string" },
        { id: "model-a", kind: "agent", component: "model-a", implementation: "react-model" },
        { id: "work", kind: "tool", component: component(), implementation: row.adapter_id },
        { id: "main", kind: "sequence", children: ["work", "model-a"] },
      ],
      edges: [
        { from: "task", from_port: "out", to: "work", to_port: "in" },
        { from: "work", from_port: "out", to: "model-a", to_port: "context" },
        { from: "task", from_port: "out", to: "model-a", to_port: "in" },
      ],
      skills: [], modules: [], budgets: { model_calls: 10, tool_calls: 10, advance_turns: 128 },
    };
    global.AfCanvas.applyWorkflow(documentValue);
    write({ harness_component: component(), implementation: row.adapter_id, capability_granted: false });
  }

  async function newSkill() {
    const documentValue = global.AfCanvas.currentDocument();
    const selected = (documentValue.nodes || []).filter((node) => node.kind === "tool").map((node) => node.id);
    if (selected.length !== 1) throw new Error("需要当前 Harness 中恰好一个工具节点");
    const built = global.AfSkillEditor.buildSkillEncapsulation(documentValue, selected, {
      id: $("tw-skill-id").value.trim(),
      version: $("tw-skill-version").value.trim() || "1.0.0",
      instanceId: "skill-step",
    });
    if (!built.skill.module.outputs.some((port) => port.name === "result")) {
      built.skill.module.outputs.push({ name: "result", value_type: "string", required: true, default: null });
    }
    built.skill.module.body.nodes.push({ id: "out-result", kind: "output", name: "result" });
    built.skill.module.body.edges.push({ from: "work", from_port: "out", to: "out-result", to_port: "in" });
    global.AfCanvas.applyWorkflow(built.document);
    write({ skill_draft: built.skill.id, sealed: false, capability_granted: false });
  }

  async function bindSkill(row = state.selected) {
    if (!row) throw new Error("先选择工具资产");
    const documentValue = global.AssetLibrary.clone(global.AfCanvas.currentDocument());
    const skill = (documentValue.skills || []).find((candidate) =>
      candidate.id === $("tw-skill-id").value.trim()
      && candidate.version === $("tw-skill-version").value.trim());
    if (!skill) throw new Error("先创建同名 Skill 草稿");
    if (skill.digest) throw new Error("已密封 Skill 版本不可修改；请显式创建新草稿版本");
    const required = new Set(skill.requirements.tools || []);
    required.add(component());
    skill.requirements.tools = [...required].sort();
    const moduleCaps = new Set(skill.module.capabilities || []);
    moduleCaps.add(component());
    moduleCaps.add("local_data_read");
    skill.module.capabilities = [...moduleCaps].sort();
    const capabilities = new Set(skill.requirements.capabilities || []);
    capabilities.add("local_data_read");
    skill.requirements.capabilities = [...capabilities].sort();
    skill.constraints = { ...(skill.constraints || {}), max_tool_calls: 2, effects: "read" };
    global.AfCanvas.applyWorkflow(documentValue);
    write({ skill_requirement: component(), required_capability: "local_data_read", capability_granted: false });
  }

  async function ensureModelNode() {
    const documentValue = global.AssetLibrary.clone(global.AfCanvas.currentDocument());
    documentValue.components = documentValue.components || [];
    if (!documentValue.components.some((row) => row.name === "model-a")) {
      documentValue.components.push({
        name: "model-a", version: "sim-1", role: "agent", behavior: "react_model",
        prefix: "local-search", assembly_pin: "experimental-sim/model-a@sim-1",
        support: "simulated", tool_catalog: [],
      });
    }
    documentValue.nodes = documentValue.nodes || [];
    if (!documentValue.nodes.some((row) => row.id === "model-a")) {
      documentValue.nodes.push({ id: "model-a", kind: "agent", component: "model-a", implementation: "react-model" });
    }
    const main = documentValue.nodes.find((row) => row.id === "main" && row.kind === "sequence");
    if (main && !(main.children || []).includes("model-a")) main.children = [...(main.children || []), "model-a"];
    documentValue.edges = documentValue.edges || [];
    const producer = documentValue.nodes.some((row) => row.id === "skill-step")
      ? { from: "skill-step", from_port: "result" }
      : { from: "work", from_port: "out" };
    if (!documentValue.edges.some((edge) => edge.to === "model-a" && edge.to_port === "context")) {
      documentValue.edges.push({ ...producer, to: "model-a", to_port: "context" });
    }
    if (!documentValue.edges.some((edge) => edge.to === "model-a" && edge.to_port === "in")) {
      documentValue.edges.push({ from: "task", from_port: "out", to: "model-a", to_port: "in" });
    }
    global.AfCanvas.applyWorkflow(documentValue);
    write({ model_catalog_component: "model-a", capability_granted: false });
  }

  async function sealSkill() {
    const documentValue = global.AfCanvas.currentDocument();
    const id = $("tw-skill-id").value.trim();
    const version = $("tw-skill-version").value.trim();
    const skill = (documentValue.skills || []).find((row) => row.id === id && row.version === version);
    if (!skill) throw new Error("Skill 草稿不存在");
    if (skill.digest) throw new Error("Skill 已密封；不得覆盖同版本");
    const sealed = await session("skill.seal", { skill });
    const next = global.AfSkillEditor.attachSealedSkillDigest(
      documentValue, id, version, sealed.digest, sealed.module_digest,
    );
    global.AfCanvas.applyWorkflow(next);
    write({ skill: `${id}@${version}`, digest: sealed.digest, sealed: true });
  }

  function encoded(fields) {
    const encode = (value) => String(value).replace(/%/g, "%25").replace(/;/g, "%3B").replace(/&/g, "%26");
    return fields.map(([name, value]) => `${name}=${encode(value)}`).join(";");
  }
  function prepareTask() {
    if (!state.selected) throw new Error("先选择工具资产");
    const data = $("tw-data").value;
    if (!data) throw new Error("本地数据不能为空");
    const operation = $("tw-operation").value;
    let task;
    if (operation === "local-json-transform@1") {
      const parsed = JSON.parse(data);
      task = encoded([
        ["document", `json:${JSON.stringify(parsed)}`],
        ["path", "/records"],
        ["where", `json:${JSON.stringify({ path: "/status", equals: $("tw-filter-status").value.trim() })}`],
        ["select", "json:[\"/id\",\"/title\"]"],
      ]);
    } else if (operation === "local-validate-compare@1") {
      const parsed = JSON.parse(data);
      task = encoded([
        ["left", `json:${JSON.stringify(parsed)}`], ["right", `json:${JSON.stringify(parsed)}`],
        ["parse_json", "true"], ["expect_equal", "true"],
      ]);
    } else {
      task = encoded([["text", data], ["query", $("tw-query").value]]);
    }
    global.__round27Task = task;
    $("studio-task").value = task;
    write({ task, data_source: "bounded user input", external_request: false });
    return task;
  }

  async function runAgent() {
    const agent = global.__studioAgent;
    if (!agent) throw new Error("先成功创建或恢复 Agent");
    const task = global.__round27Task || prepareTask();
    await session("studio.effect.enable", { mode: "automatic" });
    await session("studio.worker.enable", {});
    const opened = await session("agent.session.open", {
      instance: agent.instance_id,
      name: `round27-${++state.runSeq}`,
    });
    const runId = `round27-run-${Date.now()}-${state.runSeq}`;
    await session("agent.task.submit", {
      agent_session: opened.agent_session_id,
      task,
      run_id: runId,
    });
    let terminal = null;
    for (let index = 0; index < 512 && !terminal; index += 1) {
      const progress = await session("agent.task.advance", {
        agent_session: opened.agent_session_id,
        run_id: runId,
        max_turns: 1,
      });
      terminal = progress.terminal || null;
      if (!terminal) await new Promise((resolve) => setTimeout(resolve, 2));
    }
    const [conversation, calls] = await Promise.all([
      session("agent.conversation", { agent_session: opened.agent_session_id }),
      session("agent.run.calls", { run_id: runId }),
    ]);
    const evidence = { terminal, run_id: runId, conversation, calls: calls.calls || [] };
    global.__round27LastRun = evidence;
    global.__round28LastRun = evidence;
    write(evidence);
    return evidence;
  }

  async function refresh() {
    const data = await session("extension.tool.list");
    const rows = [];
    for (const implementation of data.tools || []) {
      const versions = implementation.versions || (implementation.definition ? [implementation.definition] : []);
      for (const definition of versions) {
        rows.push({
          adapter_id: implementation.adapter_id,
          adapter_version: implementation.version,
          contract_pin: implementation.contract_pin,
          implementation_digest: implementation.implementation_digest,
          definition,
        });
      }
    }
    rows.sort((left, right) => {
      const a = `${left.definition.tool_id}@${left.definition.version}@${left.definition.definition_digest}`;
      const b = `${right.definition.tool_id}@${right.definition.version}@${right.definition.definition_digest}`;
      return a.localeCompare(b);
    });
    state.rows = rows;
    renderCatalog();
    updateMissing();
  }

  async function refreshProjectAssets() {
    const data = await session("studio.project.open", { name: projectName() });
    global.__studioProjectManifest = data.assets;
    const types = {};
    for (const asset of (data.assets && data.assets.profiles) || []) {
      const read = await session("studio.project.read", {
        name: projectName(), kind: "profile", asset: asset.replace(/\.profile\.json$/, ""),
      });
      if (read.document && read.document.format) types[asset] = read.document.format;
    }
    global.__studioProjectDocumentTypes = types;
    global.AfCanvas?.refreshAssets?.();
    return types;
  }
  api.refreshProjectAssets = refreshProjectAssets;
  api.refresh = refresh;
  api.registerFixedMcp = registerFixedMcp;
  api.mcpStatus = mcpStatus;
  api.shutdownFixedMcp = shutdownFixedMcp;
  api.selectFixedMcpSearch = selectFixedMcpSearch;

  function bind(id, handler) {
    $(id)?.addEventListener("click", async () => {
      try { await handler(); } catch (error) { write(String(error && error.message ? error.message : error)); }
    });
  }
  bind("tw-create-asset", createAsset);
  bind("tw-mcp-register", registerFixedMcp);
  bind("tw-mcp-status", mcpStatus);
  bind("tw-mcp-shutdown", shutdownFixedMcp);
  bind("tw-copy-version", copyVersion);
  bind("tw-host-register", async () => write({ host: await registerHost(), asset_imported: false }));
  bind("tw-apply-auth", async () => {
    if (!state.selected) throw new Error("先选择工具资产");
    global.__studioToolPins = global.__studioToolPins || {};
    global.__studioToolPins[component()] = selectedPin();
    global.__studioToolImplementations = global.__studioToolImplementations || {};
    global.__studioToolImplementations[component()] = state.selected.adapter_id;
    const grants = new Set(global.__studioExplicitCapabilities || []);
    if ($("tw-grant-data").checked) grants.add("local_data_read");
    else grants.delete("local_data_read");
    global.__studioExplicitCapabilities = [...grants].sort();
    $("studio-granted-capabilities").value = global.__studioExplicitCapabilities.join(",");
    updateMissing();
    write({ explicit_grants: global.__studioExplicitCapabilities, tool_pin: selectedPin(), component: component() });
  });
  bind("tw-refresh", refresh);
  bind("tw-stage-tool", () => stageTool());
  bind("tw-new-skill", newSkill);
  bind("tw-model-node", ensureModelNode);
  bind("tw-seal-skill", sealSkill);
  bind("tw-prepare-task", prepareTask);
  bind("tw-run-agent", runAgent);
  bind("tw-export", async () => {
    const result = await session("studio.project.export", {
      name: projectName(), destination: $("tw-export-name").value.trim(),
    });
    write(result);
  });
  bind("tw-import", async () => {
    const result = await session("studio.project.import", {
      source: $("tw-export-name").value.trim(), name: $("tw-import-name").value.trim(),
    });
    $("studio-project").value = $("tw-import-name").value.trim();
    await refreshProjectAssets();
    write(result);
  });
})(window);
