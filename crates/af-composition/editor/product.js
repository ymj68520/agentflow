/* AgentFlow Round36 product workspaces. All business operations use the
 * existing same-origin Studio Session API and the preserved editor controllers. */
(function initAgentFlowProduct(global) {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const product = {
    workspace: "home",
    agentSession: "",
    runId: "",
    runTerminal: "",
    // Run lifecycle shown to the user. `runTerminal` is ONLY ever set from a
    // real backend statement (advance/cancel response terminal or the run
    // report); every other value here is explicitly non-terminal.
    runPhase: "idle",
    project: "",
    persistentSession: false,
    busy: false,
    // Round38 operation-binding generation. Every identity switch (agent
    // change, project open/switch, session reopen) bumps the sequence; an
    // async result captured under an older sequence is a stale result and is
    // rejected before it can touch any shared state.
    bindingSeq: 0,
  };
  // Round38 operation binding: an in-flight async operation tags itself with
  // the binding generation AND the exact Run/Session identities it was
  // issued against. After any switch, results that belong to the previous
  // identity are rejected — they can neither mutate shared product state nor
  // overwrite the progress view of the newly selected identity.
  function bindingTag() {
    return {
      seq: product.bindingSeq,
      project: product.project,
      agentSession: product.agentSession,
      runId: product.runId,
    };
  }
  function bindingLive(tag) {
    return Boolean(tag)
      && product.bindingSeq === tag.seq
      && product.project === tag.project
      && product.agentSession === tag.agentSession
      && product.runId === tag.runId;
  }
  function bumpBinding() {
    product.bindingSeq += 1;
    return product.bindingSeq;
  }
  const localTools = [
    { adapter_id: "local-search", version: "1.0.0", operation: "local-text-search@1", result_cap: 128 },
    { adapter_id: "local-json", version: "1.0.0", operation: "local-json-transform@1", result_cap: 128 },
    { adapter_id: "local-validate", version: "1.0.0", operation: "local-validate-compare@1", result_cap: 128 },
    { adapter_id: "local-envelope", version: "1.0.0", operation: "local-evidence-envelope@1", result_cap: 128 },
    { adapter_id: "local-event-filter", version: "1.0.0", operation: "local-event-filter@1", result_cap: 128 },
    { adapter_id: "local-timeline", version: "1.0.0", operation: "local-timeline@1", result_cap: 128 },
    { adapter_id: "local-correlate", version: "1.0.0", operation: "local-correlate@1", result_cap: 128 },
    { adapter_id: "local-acceptance-gate", version: "1.0.0", operation: "local-acceptance-gate@1", result_cap: 128 },
    { adapter_id: "local-field-text", version: "1.0.0", operation: "local-field-text@1", result_cap: 128 },
    { adapter_id: "local-source-attestation", version: "1.0.0", operation: "local-source-attestation@1", result_cap: 128 },
    { adapter_id: "local-case-expectations", version: "1.0.0", operation: "local-case-expectations@1", result_cap: 128 },
    { adapter_id: "local-forensic-review", version: "1.0.0", operation: "local-forensic-review@1", result_cap: 128 },
  ];
  const applicationBundles = Object.freeze({
    appa: "app-a-research.project.json",
    appb: "app-b-team.project.json",
    appc: "app-c-persistent-agent.project.json",
    dfir: "app-dfir-final.project.json",
  });
  const sessionNamespace = (new URLSearchParams(global.location?.search || "").get("session") || "")
    .replace(/[^A-Za-z0-9-]/g, "");
  const workspaceTitles = {
    home: ["工作台", "打开应用、管理项目，并处理等待确认的任务。"],
    compose: ["编排", "拖放组件与资产，连接真实 Harness / Skill / Agent 协作图。"],
    interact: ["交互", "选择已保存 Agent，提交任务、查看进度并发起合法 Followup。"],
    assets: ["资产库", "统一查看组件、Model、Tool、Skill、Agent、Profile 与版本。"],
    runs: ["运行管理", "查看真实进度、共享预算、协作恢复、历史与诊断。"],
  };

  function node(tag, className, text) {
    const el = document.createElement(tag);
    if (className) el.className = className;
    if (text !== undefined) el.textContent = text;
    return el;
  }
  function heading(name, actions) {
    const wrap = node("div", "workspace-heading");
    const copy = node("div");
    copy.appendChild(node("h1", "", workspaceTitles[name][0]));
    copy.appendChild(node("p", "", workspaceTitles[name][1]));
    wrap.appendChild(copy);
    if (actions && actions.length) {
      const buttons = node("div", "workspace-heading-actions");
      actions.forEach((action) => buttons.appendChild(action));
      wrap.appendChild(buttons);
    }
    return wrap;
  }
  function workspace(name) {
    const section = node("section", "product-workspace");
    section.dataset.productPanel = name;
    section.id = `product-${name}`;
    section.setAttribute("role", "tabpanel");
    section.setAttribute("aria-labelledby", `product-nav-${name}`);
    section.hidden = name !== "home";
    return section;
  }
  function card(title, className) {
    const section = node("section", `product-card ${className || ""}`.trim());
    section.appendChild(node("h2", "", title));
    return section;
  }
  function detailGroup(title, panels) {
    const details = node("details", "advanced-diagnostics");
    details.appendChild(node("summary", "", title));
    const body = node("div", "advanced-diagnostics-body product-panel-stack");
    panels.filter(Boolean).forEach((panel) => body.appendChild(panel));
    details.appendChild(body);
    return details;
  }
  function panelById(id) { return $(id); }
  function firstPanelWithText(text) {
    return [...document.querySelectorAll(".panels > .panel")]
      .find((panel) => panel.textContent.includes(text));
  }
  function session(op, params) {
    const studio = global.StudioWorkspace;
    if (!studio || typeof studio.session !== "function") throw new Error("请先在工作台连接 Studio");
    return studio.session(op, { session_id: "studio-session", ...(params || {}) }, true);
  }
  function diagnostics(code, message) {
    const view = $("diagnostics");
    if (!view) return;
    view.textContent = "";
    const row = node("p", "ok", `[${code}] ${message}`);
    view.appendChild(row);
  }
  function setProjectState(state, text) {
    const el = $("product-save-state");
    if (!el) return;
    el.dataset.state = state;
    el.textContent = text;
  }
  function syncProjectHeader() {
    const name = $("studio-project")?.value.trim() || product.project || "未打开项目";
    $("product-project-name").textContent = name;
    document.title = `${workspaceTitles[product.workspace][0]} · ${name} · AgentFlow`;
  }
  function activate(name) {
    if (!workspaceTitles[name]) return;
    product.workspace = name;
    document.querySelectorAll("[data-product-panel]").forEach((panel) => {
      panel.hidden = panel.dataset.productPanel !== name;
    });
    document.querySelectorAll("[data-product-workspace]").forEach((button) => {
      const selected = button.dataset.productWorkspace === name;
      button.setAttribute("aria-selected", String(selected));
      button.tabIndex = selected ? 0 : -1;
    });
    const catalog = $("asset-catalog-block");
    const target = name === "assets" ? $("assets-catalog-slot") : $("compose-asset-slot");
    if (catalog && target && catalog.parentElement !== target) target.appendChild(catalog);
    if (global.location.hash !== `#${name}`) history.replaceState(null, "", `#${name}`);
    syncProjectHeader();
  }

  function buildShell() {
    document.body.classList.add("product-mode");
    const palette = document.querySelector("body > aside.palette");
    const main = document.querySelector("body > main");
    if (!palette || !main) throw new Error("Studio editor root is missing");
    const header = node("header", "product-header");
    const brand = node("div", "product-brand");
    brand.appendChild(node("span", "product-brand-mark", "aƒ"));
    const brandCopy = node("div", "product-brand-copy");
    brandCopy.appendChild(node("strong", "", "AgentFlow Studio"));
    brandCopy.appendChild(node("span", "", "VISUAL AGENT WORKBENCH"));
    brand.appendChild(brandCopy);
    header.appendChild(brand);
    const project = node("div", "product-project");
    project.appendChild(node("span", "product-project-label", "当前项目"));
    project.appendChild(node("strong", "", "未打开项目"));
    project.lastChild.id = "product-project-name";
    project.appendChild(node("span", "product-state", "未保存草稿"));
    project.lastChild.id = "product-save-state";
    project.lastChild.dataset.state = "draft";
    header.appendChild(project);
    const headerActions = node("div", "product-header-actions");
    const openCompose = node("button", "ghost", "编辑当前图");
    openCompose.addEventListener("click", () => activate("compose"));
    headerActions.appendChild(openCompose);
    header.appendChild(headerActions);

    const nav = node("nav", "product-nav");
    nav.setAttribute("aria-label", "主工作空间");
    nav.setAttribute("role", "tablist");
    const labels = { home: "工作台", compose: "编排", interact: "交互", assets: "资产库", runs: "运行管理" };
    Object.keys(labels).forEach((name) => {
      const button = node("button", "", labels[name]);
      button.id = `product-nav-${name}`;
      button.dataset.productWorkspace = name;
      button.setAttribute("role", "tab");
      button.setAttribute("aria-controls", `product-${name}`);
      button.addEventListener("click", () => activate(name));
      button.addEventListener("keydown", (event) => {
        if (!['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
        event.preventDefault();
        const names = Object.keys(labels);
        const delta = event.key === 'ArrowRight' ? 1 : -1;
        const next = names[(names.indexOf(name) + delta + names.length) % names.length];
        activate(next);
        $(`product-nav-${next}`).focus();
      });
      nav.appendChild(button);
    });
    const workspaces = node("div");
    workspaces.id = "product-workspaces";
    document.body.insertBefore(header, palette);
    document.body.insertBefore(nav, palette);
    document.body.insertBefore(workspaces, palette);

    // Workbench: complete projects and explicit user-initiated refresh only.
    const home = workspace("home");
    home.appendChild(heading("home"));
    const homeGrid = node("div", "product-grid");
    const apps = card("打开完整应用项目", "product-card-wide");
    apps.appendChild(node("p", "", "导入同一套真实 AuthoringProject 资产，恢复版本、Pin、Agent、Profile 与 Orchestration；不会用画布片段替代项目。"));
    const appActions = node("div", "product-card-actions");
    appActions.appendChild($("app-example-select"));
    appActions.appendChild($("load-app-example"));
    apps.appendChild(appActions);
    apps.appendChild(node("p", "muted", "打开前会检查活动任务；无法确认资源状态时不切换项目。"));
    homeGrid.appendChild(apps);
    const taskCard = card("任务与待确认事项", "");
    const refresh = node("button", "ghost", "刷新任务");
    refresh.addEventListener("click", refreshHomeTasks);
    taskCard.appendChild(refresh);
    const taskView = node("div", "product-empty", "点击刷新后读取真实 Session、Run 和待审批状态；导航本身不会执行任务。");
    taskView.id = "product-home-tasks";
    taskCard.appendChild(taskView);
    homeGrid.appendChild(taskCard);
    const projectCard = card("项目与版本", "product-card-full");
    projectCard.appendChild(panelById("studio-panel"));
    homeGrid.appendChild(projectCard);
    home.appendChild(homeGrid);
    workspaces.appendChild(home);

    // Authoring: palette + central canvas + inspector + collapsible observer.
    const compose = workspace("compose");
    const composeShell = node("div", "compose-shell");
    const toolbar = node("div", "compose-toolbar");
    toolbar.appendChild(main.querySelector(":scope > .topbar"));
    composeShell.appendChild(toolbar);
    const composeBody = node("div", "compose-body");
    const componentPalette = palette;
    const brandBlock = palette.querySelector(".brand");
    if (brandBlock) brandBlock.remove();
    const catalog = node("div");
    catalog.id = "asset-catalog-block";
    const assetHeading = [...palette.children].find((el) => el.tagName === "H2" && el.textContent.includes("统一资产库"));
    if (assetHeading) {
      const moving = [assetHeading];
      let next = assetHeading.nextElementSibling;
      while (next) {
        moving.push(next);
        next = next.nextElementSibling;
      }
      moving.forEach((el) => catalog.appendChild(el));
      palette.appendChild(catalog);
    }
    const assetSlot = node("div");
    assetSlot.id = "compose-asset-slot";
    palette.appendChild(assetSlot);
    assetSlot.appendChild(catalog);
    composeBody.appendChild(palette);
    const center = node("main");
    center.appendChild(main.querySelector(":scope > .workspace"));
    composeBody.appendChild(center);
    composeShell.appendChild(composeBody);
    const observer = node("details", "compose-observer");
    observer.appendChild(node("summary", "", "运行观察与版本快照（折叠）"));
    const observerContent = node("div", "compose-observer-content");
    const observerPanels = node("div", "panels");
    observerPanels.appendChild(firstPanelWithText("预检 / 编译诊断"));
    observerPanels.appendChild(panelById("snapshot-panel"));
    observerContent.appendChild(observerPanels);
    observer.appendChild(observerContent);
    composeShell.appendChild(observer);
    compose.appendChild(composeShell);
    workspaces.appendChild(compose);

    // Interaction: ordinary task flow first; protocol controls stay expandable.
    const interact = workspace("interact");
    const reopen = node("button", "ghost", "重开原 Session");
    reopen.addEventListener("click", reopenProductSession);
    interact.appendChild(heading("interact", [reopen]));
    const task = card("Agent 任务", "product-card-full");
    const agentLabel = node("label", "", "已保存 Agent");
    const agentSelect = node("select");
    agentSelect.id = "product-agent-select";
    agentLabel.appendChild(agentSelect);
    task.appendChild(agentLabel);
    const taskLabel = node("label", "", "任务输入");
    const taskInput = node("textarea");
    taskInput.id = "product-task-input";
    taskInput.rows = 4;
    taskInput.value = "text=INFO boot ok\\nERROR disk full on node7\\nERROR timeout on node9;query=ERROR;ignore_case=true";
    taskLabel.appendChild(taskInput);
    task.appendChild(taskLabel);
    const taskActions = node("div", "product-card-actions");
    const submit = node("button", "primary", "提交任务");
    submit.id = "product-submit-task";
    submit.addEventListener("click", submitProductTask);
    const cancel = node("button", "ghost", "取消当前 Run");
    cancel.id = "product-cancel-task";
    cancel.addEventListener("click", cancelProductTask);
    taskActions.appendChild(submit);
    taskActions.appendChild(cancel);
    task.appendChild(taskActions);
    const progress = node("p", "muted", "选择 Agent 后提交；新输入在旧 Run 终态后创建 Followup 新 Run。");
    progress.id = "product-task-progress";
    task.appendChild(progress);
    const conversation = node("div", "conversation-list");
    conversation.id = "product-conversation";
    task.appendChild(conversation);
    interact.appendChild(task);
    interact.appendChild(detailGroup("Session、Memory、Interaction 与审批详情", [panelById("agent-panel"), panelById("context-memory-workbench")]));
    workspaces.appendChild(interact);

    // Assets: the same catalog DOM moves here without duplicating state.
    const assets = workspace("assets");
    assets.appendChild(heading("assets"));
    const catalogCard = card("组件与可复用资产", "product-card-full");
    const assetsSlot = node("div");
    assetsSlot.id = "assets-catalog-slot";
    catalogCard.appendChild(assetsSlot);
    assets.appendChild(catalogCard);
    const assetPanels = node("div", "product-two-column");
    [panelById("adapter-ecosystem-panel"), panelById("tool-workbench-panel"), panelById("provider-workbench-panel")]
      .filter(Boolean).forEach((panel) => assetPanels.appendChild(panel));
    assets.appendChild(assetPanels);
    workspaces.appendChild(assets);

    // Runs: persistent collaboration is primary; advanced protocol views fold.
    const runs = workspace("runs");
    runs.appendChild(heading("runs"));
    const runStack = node("div", "product-panel-stack");
    runStack.appendChild(panelById("orch-panel"));
    runs.appendChild(runStack);
    runs.appendChild(detailGroup("历史、Replay、预算与高级协议诊断", [
      firstPanelWithText("执行结果（导入 run-record）"),
      panelById("unified-timeline-panel"),
      panelById("durable-store-panel"),
      panelById("r32-recovery-panel"),
      document.querySelector(".runtime-panel"),
      panelById("effect-workbench-panel"),
    ]));
    workspaces.appendChild(runs);

    const dialog = $("json-dialog");
    if (dialog) document.body.appendChild(dialog);
    if (main.parentElement) main.remove();
    $("studio-project")?.addEventListener("input", syncProjectHeader);
    $("studio-project")?.addEventListener("change", () => setProjectState("draft", "未保存草稿"));
    document.addEventListener("change", (event) => {
      if (event.target.closest("#canvas, .inspector, .topbar")) setProjectState("draft", "未保存草稿");
    });
    const initial = global.location.hash.slice(1);
    activate(workspaceTitles[initial] ? initial : "home");
  }

  function activeTaskIn(value) {
    if (!value || typeof value !== "object") return false;
    if (Array.isArray(value)) return value.some(activeTaskIn);
    const terminal = value.terminal;
    const status = String(value.status || value.phase || "").toLowerCase();
    // A safe-handoff (hibernated) collaboration child shows repository
    // status "unknown" until the explicit durable restore takes it over.
    // It is the recovery flow's own input, not a blocking active task:
    // opening the project is how the legal restore reaches it, and nothing
    // retries it automatically.
    if (value.run_id && value.repository_status === "unknown") return false;
    if (value.run_id && terminal === null && !["succeeded", "failed", "cancelled", "canceled", "terminal"].includes(status)) return true;
    if (["running", "pending", "prepared", "recovery_blocked", "commit_blocked", "waiting"].includes(status)) return true;
    return Object.values(value).some(activeTaskIn);
  }

  async function openApplicationProject() {
    if (product.busy) return;
    const choice = $("app-example-select").value;
    const file = applicationBundles[choice];
    if (!file) throw new Error("请选择要打开的应用项目");
    product.busy = true;
    // A project switch invalidates every in-flight operation of the previous
    // project identity (Round38 binding rule).
    bumpBinding();
    setProjectState("running", "正在导入项目");
    try {
      const bundle = await (await fetch(file, { cache: "no-store" })).json();
      const name = bundle.manifest.name;
      // Page-refresh reconnect (goal §四): restore the persisted Studio
      // session binding BEFORE any session-scoped call, so a reload talks to
      // the still-open session instead of the closed default one. A switch
      // to a different (or revisited) project uses a fresh unique session
      // id, because a closed session id can never be recreated.
      let refreshedBinding = null;
      try {
        refreshedBinding = JSON.parse(global.sessionStorage?.getItem("agentflow-studio-session") || "null");
      } catch (storageError) {
        refreshedBinding = null;
      }
      let targetSessionId;
      let readoptedLiveSession = false;
      if (refreshedBinding?.id && refreshedBinding.project === name) {
        // Same project after a page refresh: re-adopt the live session.
        targetSessionId = refreshedBinding.id;
        global.__studioSessionId = targetSessionId;
        await session("session.create", {}).catch(() => null);
        readoptedLiveSession = true;
      } else {
        let openCounts = {};
        try {
          openCounts = JSON.parse(global.sessionStorage?.getItem("agentflow-open-counts") || "{}");
        } catch (storageError) {
          openCounts = {};
        }
        const openCount = (openCounts[name] || 0) + 1;
        openCounts[name] = openCount;
        try {
          global.sessionStorage?.setItem("agentflow-open-counts", JSON.stringify(openCounts));
        } catch (storageError) {
          // sessionStorage unavailable: ids stay unique per page load.
        }
        targetSessionId = `studio-session-${name}${sessionNamespace ? `-${sessionNamespace}` : ""}-${openCount}`;
        if (refreshedBinding?.id) {
          // Close the previously bound live session before switching.
          global.__studioSessionId = refreshedBinding.id;
          await session("session.close", {}).catch(() => null);
        } else {
          await session("session.create", {}).catch(() => null);
        }
        global.__studioSessionId = targetSessionId;
        await session("session.create", {}).catch(() => null);
      }
      try {
        global.sessionStorage?.setItem("agentflow-studio-session", JSON.stringify({ id: targetSessionId, project: name }));
      } catch (storageError) {
        // sessionStorage unavailable: the binding simply is not persisted.
      }
      const management = await session("agent.management.view", {});
      if (activeTaskIn(management)) {
        const activeRows = (management.sessions || [])
          .flatMap((row) => (row.task_rows || []).filter((task) => task.projection !== "Terminal"))
          .map((task) => [task.run_id, task.projection, task.repository_status]);
        throw new Error(`当前项目仍有活动任务；请先完成、取消或安全交接，未切换项目: ${JSON.stringify(activeRows).slice(0, 500)}`);
      }
      if (product.project === name && global.__studioRestore?.agents?.length) {
        populateProductAgents(global.__studioRestore.agents);
        setProjectState("saved", "当前项目已恢复");
        syncProjectHeader();
        return;
      }
      ["agent-session-id", "orch-session-id", "session-id"].forEach((id) => {
        const field = $(id);
        if (field) field.value = global.__studioSessionId;
      });
      await session("agent.registry.bootstrap", {});
      let restored = null;
      if (readoptedLiveSession) {
        // The re-adopted live runtime already holds the restored project:
        // its instances are authoritative, and a second restore is refused
        // by design (restore requires a fresh session).
        const view = await session("agent.management.view", {});
        const agents = [];
        for (const row of view.instances || []) {
          const agentAsset = await session("studio.project.read", { name, kind: "agent", asset: row.definition_id });
          agents.push({
            id: row.definition_id,
            definition_id: row.definition_id,
            version: row.version,
            instance_id: row.instance_id,
            instance_name: row.name,
            harness: agentAsset.document.harness,
          });
        }
        global.__studioAgents = agents;
        global.__studioRestore = { agents, restored: true };
        const bundleRunConfig = bundle.assets.find((row) => row.kind === "run_config")?.document || {};
        product.persistentSession = bundleRunConfig.session?.persistent === true;
      } else {
        for (const declaration of localTools) await session("studio.tool.local.register", declaration);
        global.__round27LocalTools = localTools.map((row) => ({ ...row }));
        const existing = await session("studio.project.list", {});
        if ((existing.projects || []).includes(name)) await session("studio.project.open", { name });
        else await session("studio.project.import", { name, bundle });
        restored = await session("studio.project.restore", {
          name,
          provider_transports: [],
          provider_bindings: [],
          local_tools: global.__round27LocalTools,
          mcp_redeclare: false,
        });
      }
      global.__studioRestore = restored || global.__studioRestore;
      // Restore requires an empty effect config. Only after complete admission
      // enable the already authorized queue/Worker used by typed local tools.
      await session("studio.effect.enable", { mode: "automatic", capacity: 4 });
      await session("studio.worker.enable", {});
      global.__studioAssembled = null;
      global.__studioHarnessKey = "";
      global.__studioCollab = null;
      global.__studioRunId = "";
      const agents = (restored ? restored.agents : global.__studioAgents) || [];
      global.__studioAgents = agents;
      if (!agents.length) throw new Error("项目未声明可恢复的 AgentDefinition");
      const agent = agents[0];
      const agentAsset = await session("studio.project.read", { name, kind: "agent", asset: agent.id });
      global.__studioToolPins = agentAsset.document.tool_pins || {};
      global.__studioExplicitCapabilities = (agentAsset.document.capabilities || [])
        .filter((token) => token === "local_data_read" || token.startsWith("memory:"));
      const harnessRead = await session("studio.project.read", { name, kind: "harness", asset: agent.harness });
      global.__studioHarness = harnessRead.document;
      global.__studioHarnessKey = JSON.stringify(harnessRead.document);
      const assembled = await session("studio.harness.assemble", { document: harnessRead.document });
      let canvasDocument = assembled.document;
      try {
        const canvasRead = await session("studio.project.read", { name, kind: "workflow", asset: `${agent.harness}-canvas` });
        if (canvasRead.document) canvasDocument = canvasRead.document;
      } catch (_) { /* Canonical lowered workflow is the faithful fallback. */ }
      global.AfCanvas?.applyWorkflow?.(canvasDocument);
      global.AfCanvas?.fitToView?.();
      global.__studioAgent = { id: agent.id, version: agent.version, instance_id: agent.instance_id, instance_name: agent.instance_name };
      $("agent-def-id").value = agent.id;
      $("agent-instance-id").value = agent.instance_id;
      $("agent-instance-name").value = agent.instance_name;
      $("studio-harness-id").value = agent.harness;
      const runConfig = bundle.assets.find((row) => row.kind === "run_config")?.document || {};
      const orchestrationName = runConfig.orchestration
        ? `${runConfig.orchestration}.orchestration.json`
        : (bundle.manifest.orchestrations || [])[0];
      const documentSelect = $("orch-document-select");
      if (documentSelect) {
        documentSelect.textContent = "";
        (bundle.manifest.orchestrations || []).forEach((file) => {
          const option = node("option", "", file.replace(/\.orchestration\.json$/, ""));
          option.value = file;
          documentSelect.appendChild(option);
        });
        documentSelect.value = orchestrationName;
      }
      if (orchestrationName) {
        const assetName = orchestrationName.replace(/\.orchestration\.json$/, "");
        const orchestration = await session("studio.project.read", { name, kind: "orchestration", asset: assetName });
        $("orch-doc").value = JSON.stringify(orchestration.document, null, 2);
      }
      $("studio-project").value = name;
      product.project = name;
      product.persistentSession = runConfig.session?.persistent === true;
      product.agentSession = "";
      product.runId = "";
      product.runTerminal = "";
      product.runPhase = "idle";
      populateProductAgents(agents);
      await global.AfToolWorkbench?.refreshProjectAssets?.();
      diagnostics("app_loaded", `已导入并恢复 ${name}：${agents.length} 个 Agent，版本与 Pin 均来自项目包`);
      setProjectState("saved", "已恢复项目版本");
      syncProjectHeader();
    } finally {
      product.busy = false;
      if ($("product-save-state").dataset.state === "running") setProjectState("draft", "项目未打开");
    }
  }

  function populateProductAgents(agents) {
    const select = $("product-agent-select");
    select.textContent = "";
    agents.forEach((agent) => {
      const option = node("option", "", `${agent.definition_id || agent.id}@${agent.version || "1.0.0"} · ${agent.instance_name}`);
      option.value = agent.instance_id;
      option.dataset.definition = agent.definition_id || agent.id;
      option.dataset.instanceName = agent.instance_name;
      select.appendChild(option);
    });
  }

  function selectedProductAgent() {
    const select = $("product-agent-select");
    const option = select.selectedOptions[0];
    if (!option) throw new Error("请先打开包含 Agent 的项目");
    return { instance: option.value, definition: option.dataset.definition, name: option.dataset.instanceName };
  }
  async function loadSelectedAgentHarness() {
    const selected = selectedProductAgent();
    const agent = (global.__studioAgents || []).find((row) => row.instance_id === selected.instance);
    if (!agent) return;
    // The harness payload is bound to the exact project+agent identity it was
    // read for; a switch that happened while reading rejects the result.
    const tag = bindingTag();
    const name = product.project;
    const agentAsset = await session("studio.project.read", { name, kind: "agent", asset: agent.id });
    if (!bindingLive(tag)) return;
    const harnessRead = await session("studio.project.read", { name, kind: "harness", asset: agent.harness });
    if (!bindingLive(tag)) return;
    const assembled = await session("studio.harness.assemble", { document: harnessRead.document });
    if (!bindingLive(tag)) return;
    global.__studioAgent = { id: agent.id, version: agent.version, instance_id: agent.instance_id, instance_name: agent.instance_name };
    global.__studioHarness = harnessRead.document;
    global.__studioHarnessKey = JSON.stringify(harnessRead.document);
    global.__studioToolPins = agentAsset.document.tool_pins || {};
    global.__studioToolImplementations = Object.fromEntries((agentAsset.document.bindings || [])
      .filter((binding) => binding.role === "tool")
      .map((binding) => [binding.component, binding.adapter_id]));
    global.AfCanvas?.applyWorkflow?.(assembled.document);
    global.AfCanvas?.fitToView?.();
    $("agent-def-id").value = agent.id;
    $("agent-instance-id").value = agent.instance_id;
    $("agent-instance-name").value = agent.instance_name;
    $("studio-harness-id").value = agent.harness;
    diagnostics("agent_harness_selected", `${agent.id}@${agent.version} 的内部 Harness 已载入画布`);
  }

  // Recognizes the deterministic local-tool fact payloads produced by the
  // admitted adapters (the verified result contract). Anything else stays
  // plain text: no authorization or execution state is ever guessed from
  // arbitrary strings.
  function parseToolFact(answer) {
    const index = answer.indexOf(":json:");
    if (index < 0) return null;
    const tag = answer.slice(0, index);
    if (!/^[A-Za-z0-9-]+$/.test(tag)) return null;
    try {
      const value = JSON.parse(answer.slice(index + ":json:".length));
      if (!value || typeof value !== "object" || Array.isArray(value)) return null;
      return { kind: tag, value };
    } catch (error) {
      return null;
    }
  }

  function renderToolFact(fact) {
    const box = node("div", "result-fact");
    const { value } = fact;
    if (Array.isArray(value.matches) || Array.isArray(value.items)) {
      const rows = value.matches || value.items;
      const title = fact.kind.includes("search") ? "检索结果" : "分析结果";
      box.appendChild(node("strong", "", `${title}（${value.count ?? rows.length} 条${value.truncated ? "，已截断" : ""}）`));
      const list = node("ul", "result-fact-items");
      rows.forEach((row) => {
        const label = row && typeof row === "object" && row.text !== undefined
          ? `第 ${row.line ?? "?"} 行：${row.text}`
          : JSON.stringify(row);
        list.appendChild(node("li", "", label));
      });
      box.appendChild(list);
      return box;
    }
    if (typeof value.valid === "boolean") {
      box.appendChild(node("strong", value.valid ? "result-fact-ok" : "result-fact-bad", value.valid ? "校验通过" : "校验未通过"));
      if (!value.valid) {
        const list = node("ul", "result-fact-items");
        (value.errors || []).forEach((row) => list.appendChild(node("li", "", JSON.stringify(row))));
        box.appendChild(list);
      }
      box.appendChild(node("small", "muted", `独立对照 equal=${value.equal}；结构差异 ${JSON.stringify(value.differences || [])}`));
      return box;
    }
    box.appendChild(node("pre", "", JSON.stringify(value, null, 2)));
    return box;
  }

  function renderConversation(runId, terminal, report, calls) {
    const view = $("product-conversation");
    view.textContent = "";
    const message = node("article", "conversation-message");
    message.appendChild(node("small", "", `Run ${runId} · ${terminal}`));
    // The verified result contract: the final answer of the last committed
    // output, with structured local-tool facts rendered as data instead of
    // raw action/obs envelopes. The original execution facts stay viewable
    // in the details section.
    const outputs = Array.isArray(report.outputs) ? report.outputs : [];
    const lastValue = outputs.length ? String(outputs[outputs.length - 1].value || "") : "";
    const answer = lastValue.replace(/^action=final&answer=/, "").replace(/^obs=/, "");
    const fact = parseToolFact(answer);
    if (fact) {
      message.appendChild(renderToolFact(fact));
    } else if (answer) {
      message.appendChild(node("div", "", answer));
    } else {
      message.appendChild(node("div", "muted", "（该 Run 尚无最终输出；状态以后端为准）"));
    }
    const details = node("details", "execution-details");
    details.appendChild(node("summary", "", "查看来源与执行细节"));
    const identities = (calls.calls || []).map((call) => ({ adapter_id: call.adapter_id, outcome: call.outcome, occurrence: call.occurrence }));
    details.appendChild(node("pre", "", JSON.stringify({ run_id: runId, workflow_outcome: report.workflow_outcome, tool_calls: identities, outputs }, null, 2)));
    message.appendChild(details);
    view.appendChild(message);
  }

  function setBackendTerminal(terminal) {
    // The single authority path for a frontend terminal state.
    if (!terminal) return false;
    product.runTerminal = String(terminal);
    product.runPhase = "terminal";
    return true;
  }

  // Reads the run's terminal strictly from the backend report. A query
  // failure is a transport fact, never a run terminal.
  async function authoritativeRunStatus(runId) {
    try {
      const report = await session("agent.run.report", { run_id: runId });
      return { known: true, terminal: report.workflow_outcome || "", report };
    } catch (error) {
      return { known: false, terminal: "", error };
    }
  }

  function renderFinalRun(runId, report, terminal) {
    // The rendered Run is the one this flow was bound to, never whatever the
    // product binding points at after an await (Round38 stale-result rule).
    return session("agent.run.calls", { run_id: runId }).then((calls) => {
      $("product-task-progress").textContent = `Run ${runId} · ${report.workflow_outcome || terminal}`;
      renderConversation(runId, report.workflow_outcome || terminal, report, calls);
      $("product-submit-task").textContent = "发起 Followup 新 Run";
    });
  }

  // Drives the current Run with bounded advances until the backend states a
  // terminal. Window exhaustion keeps the Run ACTIVE: no fake terminal, no
  // automatic Followup, the Run stays continuable and cancellable. Every
  // advance is issued against the captured run/session identity; a switch
  // mid-drive rejects the whole in-flight drive instead of letting results
  // land on the new identity. Consecutive zero-turn advances stop the loop
  // honestly (no busy polling): the backend is making no progress.
  async function driveRunTerminal(progress) {
    const tag = bindingTag();
    let terminal = "";
    let zeroTurnStreak = 0;
    for (let index = 0; index < 80 && !terminal; index += 1) {
      progress.textContent = `Run ${product.runId} · 正在执行第 ${index + 1} 次有限推进`;
      let advance;
      try {
        advance = await session("agent.task.advance", { agent_session: product.agentSession, run_id: product.runId, max_turns: 8 });
      } catch (error) {
        if (!bindingLive(tag)) return;
        // A failed advance request is not a run terminal: read the real
        // status before showing anything.
        const status = await authoritativeRunStatus(tag.runId);
        if (!bindingLive(tag)) return;
        if (status.known && setBackendTerminal(status.terminal)) {
          await renderFinalRun(tag.runId, status.report, status.terminal);
          await refreshHomeTasks();
          return;
        }
        product.runPhase = "request_failed";
        progress.textContent = `推进请求失败（${String(error.message || error)}）；Run ${tag.runId} 保持非终态，可继续推进或取消`;
        return;
      }
      // A result that arrives after an identity switch is stale: reject it
      // entirely — no state write, no shared-UI overwrite.
      if (!bindingLive(tag)) return;
      terminal = advance.terminal || "";
      if (!terminal && Number(advance.turns_driven || 0) === 0) {
        zeroTurnStreak += 1;
        if (zeroTurnStreak >= 2) {
          product.runPhase = "window_exhausted";
          progress.textContent = `Run ${tag.runId} · 连续推进无实际进展（后端 0 turn 且无终态），停止推进；Run 保持非终态，可稍后继续或取消`;
          $("product-submit-task").textContent = "继续推进当前 Run";
          return;
        }
      } else {
        zeroTurnStreak = 0;
      }
    }
    if (terminal && setBackendTerminal(terminal)) {
      const status = await authoritativeRunStatus(tag.runId);
      if (!bindingLive(tag)) return;
      await renderFinalRun(tag.runId, status.report || { outputs: [] }, terminal);
      await refreshHomeTasks();
      return;
    }
    product.runPhase = "window_exhausted";
    progress.textContent = `Run ${tag.runId} · 有限推进窗口耗尽，后端无终态：Run 仍活动，可继续推进或取消，不会伪造成功`;
    $("product-submit-task").textContent = "继续推进当前 Run";
  }

  /// Derives the current Run binding from the REAL Session task list: a run
  /// the backend does not list for this Session is dropped, and the kept
  /// run's state is re-read from the backend instead of any stale value.
  async function adoptSessionHistory() {
    const tag = bindingTag();
    const management = await session("agent.management.view", {});
    if (!bindingLive(tag)) return false;
    const entry = (management.sessions || []).find(
      (row) => row.agent_session_id === product.agentSession,
    );
    const taskOrder = entry?.task_order || [];
    if (product.runId && !taskOrder.includes(product.runId)) {
      product.runId = "";
      product.runTerminal = "";
      product.runPhase = "idle";
      $("agent-run-id").value = "";
    }
    const lastRun = taskOrder[taskOrder.length - 1] || "";
    if (lastRun) {
      const status = await authoritativeRunStatus(lastRun);
      if (!bindingLive(tag)) return false;
      if (status.known && status.terminal) {
        product.runId = lastRun;
        $("agent-run-id").value = lastRun;
        setBackendTerminal(status.terminal);
        $("product-submit-task").textContent = "发起 Followup 新 Run";
      } else if (!product.runId) {
        // The last Session task has no backend terminal: it stays continuable.
        product.runId = lastRun;
        $("agent-run-id").value = lastRun;
        product.runPhase = status.known ? "window_exhausted" : "request_failed";
        $("product-submit-task").textContent = "继续推进当前 Run";
      }
    }
    return true;
  }

  async function submitProductTask() {
    if (product.busy) return;
    product.busy = true;
    const progress = $("product-task-progress");
    try {
      const agent = selectedProductAgent();
      // The whole submit flow binds to the current identity; any switch
      // mid-flow rejects the pending results (Round38 operation binding).
      let tag = bindingTag();
      if (!product.agentSession) {
        try {
          const opened = await session("agent.session.open", { instance: agent.instance, name: "product-session", persistent: product.persistentSession });
          if (!bindingLive(tag)) return;
          product.agentSession = opened.agent_session_id;
        } catch (openError) {
          // Switching Agents resets the binding; an existing named Session
          // for this instance is adopted from the real Session list instead
          // of failing the task (goal §四: switching/repeat handling).
          if (!String(openError.message || openError).includes("agent_session_exists")) {
            throw openError;
          }
          const management = await session("agent.management.view", {});
          if (!bindingLive(tag)) return;
          const existing = (management.sessions || []).find(
            (row) => row.instance_id === agent.instance && row.name === "product-session" && row.state !== "closed",
          );
          if (!existing) throw openError;
          product.agentSession = existing.agent_session_id;
        }
        $("agent-conv-id").value = product.agentSession;
        // Session open upgraded the binding identity: re-tag the flow so the
        // rest binds to the session it just created or adopted.
        tag = bindingTag();
        await adoptSessionHistory();
      }
      const task = $("product-task-input").value.trim();
      if (!task) throw new Error("任务输入不能为空");
      // An active prior Run (window exhausted or a request failed mid-run)
      // is continued on the SAME Run. A Followup is created only after a
      // real backend terminal, so no Run is lost or misbound.
      if (product.runId && product.runPhase !== "terminal") {
        progress.textContent = `Run ${product.runId} · 后端无终态，继续推进同一 Run（不创建 Followup）`;
        product.runPhase = "advancing";
        await driveRunTerminal(progress);
        return;
      }
      const priorRunId = product.runPhase === "terminal" ? product.runId : "";
      let submitted;
      if (priorRunId) {
        submitted = await session("agent.task.followup", {
          agent_session: product.agentSession,
          task,
          prior_run_id: priorRunId,
          run_id: `product-followup-${Date.now()}`,
          transcript_window: 8,
        });
      } else {
        submitted = await session("agent.task.submit", {
          agent_session: product.agentSession, task, run_id: `product-run-${Date.now()}`,
        });
      }
      // A submit that lands after a switch is stale: its Run belongs to the
      // previous identity and is never adopted by the new one.
      if (!bindingLive(tag)) return;
      product.runId = submitted.run_id;
      product.runTerminal = "";
      product.runPhase = "advancing";
      $("agent-run-id").value = product.runId;
      await driveRunTerminal(progress);
    } catch (error) {
      // A submit/open failure is a request fact. If a Run exists, its state
      // comes from the backend, never from this exception.
      diagnostics("task_rejected", String(error.message || error));
      const tag = bindingTag();
      if (product.runId) {
        const status = await authoritativeRunStatus(product.runId);
        if (!bindingLive(tag)) return;
        if (status.known && setBackendTerminal(status.terminal)) {
          try {
            await renderFinalRun(tag.runId, status.report, status.terminal);
          } catch (renderError) {
            progress.textContent = `Run ${tag.runId} · ${product.runTerminal}`;
          }
          return;
        }
        product.runPhase = "request_failed";
        progress.textContent = `请求失败（${String(error.message || error)}）；后端${status.known ? "确认 Run 尚无终态" : "状态查询也失败"}，Run ${tag.runId} 保持非终态`;
        return;
      }
      product.runPhase = "request_failed";
      progress.textContent = String(error.message || error);
    } finally {
      product.busy = false;
    }
  }

  async function cancelProductTask() {
    if (!product.agentSession || !product.runId || product.runPhase === "terminal") return;
    const progress = $("product-task-progress");
    // The cancel and its settle loop bind to the exact session+run identity
    // (Round38): a switch mid-cancel rejects the settle results instead of
    // advancing the new identity's Run.
    const tag = bindingTag();
    let result;
    try {
      result = await session("agent.task.cancel", { agent_session: tag.agentSession, run_id: tag.runId });
    } catch (error) {
      if (!bindingLive(tag)) return;
      product.runPhase = "request_failed";
      progress.textContent = `取消请求失败（${String(error.message || error)}）；Run 状态以后端为准`;
      return;
    }
    if (!bindingLive(tag)) return;
    if (result.terminal && setBackendTerminal(result.terminal)) {
      progress.textContent = `Run ${tag.runId} · ${product.runTerminal}（后端终态）`;
      return;
    }
    // Cancel ACCEPTED is not a terminal and says nothing about resource
    // release: settle the request with bounded advances and read the real
    // terminal from the backend.
    product.runPhase = "cancel_requested";
    progress.textContent = `Run ${tag.runId} · 取消请求已接受，等待后端终态（资源回收以后端终态为准）`;
    for (let index = 0; index < 8 && product.runPhase !== "terminal"; index += 1) {
      try {
        const advance = await session("agent.task.advance", { agent_session: tag.agentSession, run_id: tag.runId, max_turns: 4 });
        if (!bindingLive(tag)) return;
        if (advance.terminal) setBackendTerminal(advance.terminal);
      } catch (error) {
        break;
      }
    }
    if (product.runPhase === "terminal") {
      progress.textContent = `Run ${tag.runId} · ${product.runTerminal}（后端终态）`;
    } else {
      progress.textContent = `Run ${tag.runId} · 取消已接受但后端尚未给出终态；Run 保持非终态显示，可继续查询`;
    }
  }
  async function reopenProductSession() {
    try {
      const agent = selectedProductAgent();
      // A reopen changes the session identity: all in-flight operations of
      // the previous identity become stale and are rejected (Round38).
      bumpBinding();
      const opened = product.persistentSession
        ? await session("agent.session.reopen", { instance: agent.instance, name: "product-session" })
        : await session("agent.session.open", { instance: agent.instance, name: "product-session", persistent: false });
      product.agentSession = opened.agent_session_id;
      $("agent-conv-id").value = product.agentSession;
      $("product-task-progress").textContent = product.persistentSession
        ? `已重开原 Session ${product.agentSession}；旧 Run 历史保持不变`
        : `已打开新 Session ${product.agentSession}；该项目未声明持久 Session 恢复`;
      // The legitimate prior Run comes from the REAL Session task list, never
      // from stale browser variables (shared with the submit-path adoption).
      await adoptSessionHistory();
      const history = await session("agent.conversation", { agent_session: product.agentSession });
      const view = $("product-conversation");
      view.textContent = "";
      view.appendChild(node("pre", "", JSON.stringify(history, null, 2)));
    } catch (error) {
      $("product-task-progress").textContent = String(error.message || error);
    }
  }
  async function refreshHomeTasks() {
    const view = $("product-home-tasks");
    if (!view) return;
    try {
      const management = await session("agent.management.view", {});
      view.classList.remove("product-empty");
      view.textContent = "";
      const sessions = management.sessions || [];
      if (!sessions.length) view.appendChild(node("p", "muted", "当前没有持久 Agent Session。打开应用后可在交互工作空间创建任务。"));
      sessions.forEach((entry) => {
        const row = node("article", "conversation-message");
        row.appendChild(node("small", "", `${entry.agent_session_id || entry.session_id || "Session"} · ${entry.reopenable ? "可重开" : "不可重开"}`));
        row.appendChild(node("pre", "", JSON.stringify({ instance: entry.instance_id, task_order: entry.task_order, pending: entry.pending || entry.waiting || null }, null, 2)));
        view.appendChild(row);
      });
    } catch (error) {
      view.textContent = `任务读取失败：${String(error.message || error)}`;
    }
  }

  function expose() {
    global.AfProduct = {
      activate,
      openApplicationProject,
      populateProductAgents,
      state: product,
      localTools,
      applicationBundles,
    };
    $("load-app-example").addEventListener("click", () => {
      openApplicationProject().catch((error) => {
        diagnostics("project_open_rejected", String(error.message || error));
        setProjectState("draft", "项目未打开");
      });
    });
    $("studio-connect")?.addEventListener("click", () => {
      setTimeout(() => setProjectState("saved", "Studio 已连接"), 250);
    });
    $("orch-document-select")?.addEventListener("change", async (event) => {
      try {
        const file = event.target.value;
        if (!file) return;
        const orchestration = await session("studio.project.read", {
          name: product.project, kind: "orchestration", asset: file.replace(/\.orchestration\.json$/, ""),
        });
        $("orch-doc").value = JSON.stringify(orchestration.document, null, 2);
        diagnostics("orchestration_selected", `${file} 已从当前项目载入`);
      } catch (error) {
        diagnostics("orchestration_rejected", String(error.message || error));
      }
    });
    $("studio-create-agent")?.addEventListener("click", () => {
      setTimeout(() => {
        if (global.__studioAgent) populateProductAgents([global.__studioAgent]);
      }, 1000);
    });
    if (global.__studioAgents) populateProductAgents(global.__studioAgents);
    $("product-agent-select")?.addEventListener("change", () => {
      // Switching Agents must not carry the previous Agent's Run/Session
      // binding: the next binding is created against the newly selected
      // Agent only, and no prior run is reused across Agents. The binding
      // generation bump also rejects every in-flight async result of the
      // previous Agent identity (Round38 operation binding).
      bumpBinding();
      product.runId = "";
      product.runTerminal = "";
      product.runPhase = "idle";
      product.agentSession = "";
      $("agent-run-id").value = "";
      $("agent-conv-id").value = "";
      $("product-task-progress").textContent = "";
      $("product-submit-task").textContent = "提交任务";
      loadSelectedAgentHarness().catch((error) => diagnostics("agent_harness_rejected", String(error.message || error)));
    });
  }

  try {
    buildShell();
    expose();
  } catch (error) {
    console.error("AgentFlow product shell failed", error);
    const fallback = node("div", "error", `产品工作空间初始化失败：${String(error.message || error)}`);
    document.body.insertBefore(fallback, document.body.firstChild);
  }
})(typeof globalThis !== "undefined" ? globalThis : window);
