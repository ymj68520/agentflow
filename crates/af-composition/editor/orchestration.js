/*
 * Declarative multi-agent orchestration workbench (INTERNAL / NON-WIRE).
 *
 * Zero-dependency static module. Like agents.js, it only builds the JSON
 * envelopes consumed by the af-session / af-bridge SessionManager and renders
 * already-committed responses. It never executes business logic, fabricates
 * run state or talks to a provider.
 *
 * The collaboration canvas is source-mapped: every rendered node carries the
 * stable step id / agent node id from the declared document, and a status
 * highlight is applied only when the backend execution report contains that
 * same id. The frontend never guesses an Occurrence or invents a run state.
 */
(function initOrchestration(global) {
  "use strict";

  /** Session protocol op names; kept in sync with session.rs dispatch. */
  const ORCH_OPS = Object.freeze({
    validate: "agent.orchestration.validate",
    bind: "agent.orchestration.bind",
    execute: "agent.orchestration.execute",
    resume: "agent.task.resume",
    followup: "agent.task.followup",
    management: "agent.management.view",
  });

  /**
   * Steppable collaboration instance ops. Each advance is one bounded HTTP
   * request performing a small fixed number of business actions; the runtime
   * never holds a long-running run-to-terminal loop for the workbench.
   */
  const INSTANCE_OPS = Object.freeze({
    prepare: "agent.orchestration.instance.prepare",
    start: "agent.orchestration.instance.start",
    advance: "agent.orchestration.instance.advance",
    inspect: "agent.orchestration.instance.inspect",
    list: "agent.orchestration.instance.list",
    cancel: "agent.orchestration.instance.cancel",
    close: "agent.orchestration.instance.close",
    observe: "agent.orchestration.instance.observe",
    snapshot: "agent.orchestration.instance.snapshot",
    supervisorRound: "agent.orchestration.supervisor.run_round",
    handoffList: "agent.orchestration.handoff.list",
  });

  /** Round34 durable multi-agent collaboration ops. */
  const DURABLE_OPS = Object.freeze({
    prepare: "agent.orchestration.durable.prepare",
    start: "agent.orchestration.durable.start",
    advance: "agent.orchestration.durable.advance",
    hibernate: "agent.orchestration.durable.hibernate",
    status: "agent.orchestration.durable.status",
    list: "agent.orchestration.durable.list",
    restore: "agent.orchestration.durable.restore",
    cancel: "agent.orchestration.durable.cancel",
    close: "agent.orchestration.durable.close",
  });

  /**
   * Builds a valid `agentflow.orchestration.experimental` v1 document directly
   * from user-selected registered Agent instances (no hand-written JSON needed).
   */
  function buildMultiAgentDocument(selectedAgents, topology, entryTask, docId) {
    const clean = (selectedAgents || []).filter((a) => a && a.definition_id && a.name);
    if (clean.length < 2) {
      throw new Error("请至少选择两个已注册的 Agent 资产再组装协作图");
    }
    const taskText = entryTask || "obs=collaboration-task";
    const agents = clean.map((a, idx) => ({
      node: `agent_${idx + 1}`,
      definition: a.definition_id,
      version: a.version || "1.0.0",
      instance_name: a.name,
      capabilities: [],
    }));
    const steps = [];
    const edges = [];
    if (topology === "router") {
      steps.push({ id: "branch_a", kind: "task", agent: agents[0].node, input: taskText, max_turns: 64 });
      steps.push({ id: "branch_b", kind: "task", agent: agents[1].node, input: taskText, max_turns: 64 });
      steps.push({
        id: "route_main",
        kind: "router",
        routes: [
          { keyword: "alpha", target: "branch_a" },
          { keyword: "beta", target: "branch_b" },
        ],
        default: "branch_a",
      });
    } else if (topology === "supervisor") {
      steps.push({ id: "work_main", kind: "task", agent: agents[0].node, input: taskText, max_turns: 64 });
      steps.push({ id: "review_main", kind: "task", agent: agents[1].node, input: { from: "work_main", port: "result" }, max_turns: 64 });
      steps.push({ id: "supervise_main", kind: "supervise", worker: "work_main", reviewer: "review_main", max_recoveries: 1 });
      edges.push({
        from_step: "work_main", from_port: "result", to_step: "review_main", to_port: "task",
        output_type: "string", input_type: "string", budget_owner: "root", on_failure: "abort",
      });
    } else if (topology === "fan_out") {
      const assignments = [];
      agents.forEach((ag, idx) => {
        const sid = `fan_${idx + 1}`;
        steps.push({ id: sid, kind: "task", agent: ag.node, input: `${taskText}-part-${idx + 1}`, max_turns: 64 });
        assignments.push({ target: sid, task: `${taskText}-part-${idx + 1}` });
      });
      steps.push({ id: "fanout_main", kind: "fan_out", assignments });
    } else {
      const chain = [];
      agents.forEach((ag, idx) => {
        const sid = idx === 0 ? "step_a" : idx === 1 ? "step_b" : `step_${String.fromCharCode(97 + idx)}`;
        chain.push(sid);
        steps.push({
          id: sid,
          kind: "task",
          agent: ag.node,
          input: idx === 0 ? taskText : { from: chain[idx - 1], port: "result" },
          max_turns: 64,
        });
        if (idx > 0) {
          edges.push({
            from_step: chain[idx - 1],
            from_port: "result",
            to_step: sid,
            to_port: "task",
            output_type: "string",
            input_type: "string",
            budget_owner: "root",
            on_failure: "abort",
          });
        }
      });
      steps.push({ id: "pipeline", kind: "sequence", chain });
    }
    return {
      format: "agentflow.orchestration.experimental",
      format_version: 1,
      id: docId || `studio-collab-${Date.now()}`,
      version: "1.0.0",
      entry_task: taskText,
      agents,
      steps,
      edges,
      budget: {
        max_delegations: 8,
        max_depth: 4,
        max_tasks: 8,
        max_turns_per_run: 64,
        model_calls: 16,
        tool_calls: 16,
      },
    };
  }

  function renderDurableSummary(payload, budgetHost) {
    const inst = (payload && payload.instance) || payload || {};
    const restore = payload && payload.restore ? payload.restore : null;
    const status = payload && payload.status ? payload.status : null;
    const phase = inst.phase || (status && status.phase) || "unknown";
    const id = inst.instance_id || (status && status.instance_id) || "-";
    const ownerGen = (inst.durable && inst.durable.owner_generation) || (restore && restore.owner_generation) || (status && status.owner_generation) || "-";
    const cats = inst.child_categories || {
      completed: [],
      active: [],
      pending: [],
      pending_recovery: [],
      blocked: [],
    };
    const renderList = (rows, emptyText) => {
      if (!rows || !rows.length) return `<p class="muted">${escapeHtml(emptyText)}</p>`;
      return `<ul>${rows
        .map((r) => {
          const idPart = r.run_id ? `<code>${escapeHtml(r.run_id)}</code>` : "";
          const termPart = r.terminal ? ` · ${escapeHtml(r.terminal)}` : "";
          const blkPart = r.block_reason ? ` · <strong>${escapeHtml(r.block_reason)}</strong>` : "";
          return `<li><strong>${escapeHtml(r.task_id || r.step_id || "?")}</strong> ${idPart}${termPart}${blkPart}</li>`;
        })
        .join("")}</ul>`;
    };
    const resultsEntries = Object.entries(inst.results || {});
    const resultsHtml = resultsEntries.length
      ? `<div><strong>实际后端结果</strong><ul>${resultsEntries
          .map(([k, v]) => `<li><code>${escapeHtml(k)}</code>: ${escapeHtml(String(v))}</li>`)
          .join("")}</ul></div>`
      : "";
    const budgetObj = (budgetHost && budgetHost.profile_budget) || {};
    const modelBudgetSummary = Object.entries(budgetObj.model_calls || {})
      .map(([k, v]) => `${escapeHtml(k.slice(0, 10))}:${v}`)
      .join(", ");
    const toolBudgetSummary = Object.entries(budgetObj.tool_executions || {})
      .map(([k, v]) => `${escapeHtml(k.slice(0, 10))}:${v}`)
      .join(", ");
    const budgetHtml = `<p class="muted">共享 Profile 预算 · model_calls: ${modelBudgetSummary || "0"} · tool_executions: ${toolBudgetSummary || "0"}</p>`;
    const restoreHtml = restore
      ? `<p>恢复回执 · owner_generation=<strong>${escapeHtml(String(restore.owner_generation))}</strong> · 只读恢复完成=${(restore.terminal_children_restored_read_only || []).length} · 接管未完成=${(restore.nonterminal_children_taken_over || []).length} · 阻断=${Object.keys(restore.blocked_children || {}).length}</p>`
      : "";
    const statusHtml = status
      ? `<p>持久检查 · owner_generation=${escapeHtml(String(status.owner_generation))} · owner_released=${status.owner_released ? "是" : "否"} · host_exit_receipt=${status.collab_exit_receipt_ready ? "就绪" : "缺失"} · 子任务=${(status.children || []).length}</p>`
      : "";
    const blockedBanner =
      phase === "recovery_blocked" || phase === "commit_blocked" || (restore && restore.recovery_blocked)
        ? `<div class="orch-blocked-banner">恢复/提交已阻断（${escapeHtml(phase)}）：Unknown Effect 不自动重试，无权恢复保持拒绝。</div>`
        : "";
    return `
      <div>
        <p><strong>${escapeHtml(id)}</strong> · 阶段: <code>${escapeHtml(phase)}</code> · Owner Generation: <code>${escapeHtml(String(ownerGen))}</code></p>
        ${budgetHtml}
        ${statusHtml}
        ${restoreHtml}
        ${blockedBanner}
        <div class="orch-category-grid">
          <div class="orch-category-box"><h5>已完成 (${(cats.completed || []).length})</h5>${renderList(cats.completed, "暂无")}</div>
          <div class="orch-category-box"><h5>活动中 (${(cats.active || []).length})</h5>${renderList(cats.active, "暂无")}</div>
          <div class="orch-category-box"><h5>待调度 (${(cats.pending || []).length})</h5>${renderList(cats.pending, "暂无")}</div>
          <div class="orch-category-box"><h5>待恢复 (${(cats.pending_recovery || []).length})</h5>${renderList(cats.pending_recovery, "暂无")}</div>
          <div class="orch-category-box"><h5>阻断 (${(cats.blocked || []).length})</h5>${renderList(cats.blocked, "暂无")}</div>
        </div>
        ${resultsHtml}
      </div>
    `;
  }

  /**
   * Managed collaboration controller (Round 11 §8 workbench rules).
   *
   * - one in-flight request at a time (serial requests, double-click guard);
   * - every response carries a generation; a stale response is discarded;
   * - continue is a client-side loop of bounded requests with an explicit
   *   stop that never sends a runtime pause;
   * - Waiting/Blocked never trigger an automatic retry;
   * - the selected instance id is kept stable across responses.
   */
  function createManagedController(call) {
    let generation = 0;
    let inFlight = false;
    let autoRunning = false;
    let selectedId = null;
    let eventCursor = 0;

    async function request(op, params) {
      if (inFlight) {
        const error = new Error("a request is already in flight");
        error.code = "orch_request_in_flight";
        throw error;
      }
      inFlight = true;
      const stamp = ++generation;
      try {
        const data = await call(op, params);
        // A response that landed after a newer request or a stop is stale.
        if (stamp !== generation) return { stale: true, data };
        return { stale: false, data };
      } finally {
        // The HTTP call has completed, so no request is in flight anymore.
        // Staleness is decided separately via the generation stamp.
        inFlight = false;
      }
    }

    return {
      select(id) {
        selectedId = id ? String(id) : null;
        eventCursor = 0;
      },
      currentId: () => selectedId,
      isInFlight: () => inFlight,
      isAutoRunning: () => autoRunning,
      eventCursor: () => eventCursor,
      resetEventCursor() {
        eventCursor = 0;
      },
      request,
      /** Serial bounded advances. Stops on terminal, on a parked round with
       * no progress, on stop, or on the hard iteration guard. */
      async continueLoop(params, onUpdate) {
        if (autoRunning) return;
        autoRunning = true;
        const guard = 200;
        let iterations = 0;
        try {
          while (autoRunning && iterations < guard) {
            const outcome = await request(INSTANCE_OPS.advance, params);
            if (outcome.stale) break;
            iterations += 1;
            await onUpdate?.(outcome.data);
            const phase = outcome.data && outcome.data.phase;
            if (["succeeded", "failed", "cancelled"].includes(phase)) break;
            if (outcome.data && outcome.data.progressed === false) break;
          }
        } finally {
          autoRunning = false;
        }
        return iterations;
      },
      stop() {
        // Client-only stop: the runtime keeps its last committed state and
        // no pause/resume wire op exists. The lock releases so later explicit
        // requests remain possible; an in-flight response lands as stale.
        autoRunning = false;
        inFlight = false;
        generation += 1;
      },
      /** Bounded incremental observation; tracks the server cursor. */
      async observe(params) {
        const outcome = await request(INSTANCE_OPS.observe, {
          ...params,
          cursor: eventCursor,
          limit: 64,
        });
        if (!outcome.stale && outcome.data && typeof outcome.data.next_cursor === "number") {
          eventCursor = outcome.data.next_cursor;
        }
        return outcome;
      },
    };
  }

  /** Envelope builders for the retained instance lifecycle (pure JSON). */
  function instanceEnvelopes(sessionId, instanceId, document, executionId) {
    const base = { session_id: sessionId, instance_id: instanceId };
    return {
      prepare: buildRequest("instance-prepare", INSTANCE_OPS.prepare, {
        ...base,
        execution_id: executionId,
        document,
      }),
      start: buildRequest("instance-start", INSTANCE_OPS.start, { ...base }),
      advance: (maxActions) =>
        buildRequest(`instance-advance-${Date.now()}`, INSTANCE_OPS.advance, {
          ...base,
          max_actions: maxActions || 1,
        }),
      inspect: buildRequest("instance-inspect", INSTANCE_OPS.inspect, { ...base }),
      list: buildRequest("instance-list", INSTANCE_OPS.list, { session_id: sessionId }),
      cancel: buildRequest("instance-cancel", INSTANCE_OPS.cancel, { ...base }),
      close: buildRequest("instance-close", INSTANCE_OPS.close, { ...base }),
    };
  }

  function escapeHtml(value) {
    return String(value ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#39;");
  }

  function buildRequest(requestId, op, params) {
    return { request_id: String(requestId), op, params: params || {} };
  }

  async function callBridge(baseUrl, token, op, params) {
    const response = await fetch(`${baseUrl.replace(/\/$/, "")}/api/session`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${token}`,
      },
      body: JSON.stringify(buildRequest(`orch-${Date.now()}-${Math.floor(Math.random() * 1e4)}`, op, params)),
    });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const decoded = await response.json();
    if (decoded.ok === false) {
      throw new Error(`${decoded.error.code}: ${decoded.error.message}`);
    }
    return decoded.data;
  }

  /**
   * Builds a declarative two-agent sequential handoff document from a compact
   * spec. The output is plain JSON the backend validates; the builder adds no
   * execution state of its own.
   */
  function buildHandoffDocument(spec) {
    const agents = (spec.agents || []).map((agent) => ({
      node: agent.node,
      definition: agent.definition,
      version: agent.version || "1.0.0",
      instance_name: agent.instanceName,
      capabilities: agent.capabilities || [],
    }));
    const chain = (spec.chain || []).map((node, index) => `t-${node}-${index + 1}`);
    const steps = (spec.chain || []).map((node, index) => ({
      id: chain[index],
      kind: "task",
      agent: node,
      input:
        index === 0
          ? spec.entryTask
          : { from: chain[index - 1], port: "result" },
      max_turns: spec.maxTurns || 8,
    }));
    const edges = chain.slice(1).map((target, index) => ({
      from_step: chain[index],
      from_port: "result",
      to_step: target,
      to_port: "task",
      output_type: "string",
      input_type: "string",
      budget_owner: spec.budgetOwner || "root",
      on_failure: spec.onFailure || "abort",
    }));
    if (chain.length >= 2) {
      steps.push({ id: "seq-handoff", kind: "sequence", chain });
    }
    return {
      format: "agentflow.orchestration.experimental",
      format_version: 1,
      id: spec.id || "visual-team",
      version: spec.version || "1.0.0",
      entry_task: spec.entryTask,
      agents,
      steps,
      edges,
      budget: spec.budget || {
        max_delegations: 16,
        max_depth: 4,
        max_tasks: 32,
        max_turns_per_run: spec.maxTurns || 8,
        model_calls: 64,
        tool_calls: 64,
      },
    };
  }

  /** The example team document used by the "load example" button. */
  function exampleDocument() {
    return buildHandoffDocument({
      id: "research-team",
      entryTask: "research tides and draft a summary",
      agents: [
        { node: "researcher", definition: "researcher", instanceName: "researcher-inst" },
        { node: "writer", definition: "writer", instanceName: "writer-inst" },
      ],
      chain: ["researcher", "writer"],
    });
  }

  /**
   * Deterministic layered layout: each task node gets a column from its longest
   * path over the typed edges and sequence chains, so identical documents always
   * render identically. Pattern steps are drawn as lane labels, not workers.
   */
  function layoutNodes(document) {
    const taskSteps = (document.steps || []).filter((step) => step.kind === "task");
    const outgoing = new Map();
    for (const edge of document.edges || []) {
      if (!outgoing.has(edge.from_step)) outgoing.set(edge.from_step, []);
      outgoing.get(edge.from_step).push(edge.to_step);
    }
    for (const step of document.steps || []) {
      if (step.kind === "sequence") {
        step.chain.slice(0, -1).forEach((from, index) => {
          if (!outgoing.has(from)) outgoing.set(from, []);
          outgoing.get(from).push(step.chain[index + 1]);
        });
      }
    }
    const depth = new Map();
    const resolve = (id, trail) => {
      if (depth.has(id)) return depth.get(id);
      if (trail.has(id)) return 0; // defense-in-depth; backend already rejects cycles
      trail.add(id);
      let level = 0;
      for (const next of outgoing.get(id) || []) {
        level = Math.max(level, resolve(next, trail) + 1);
      }
      trail.delete(id);
      depth.set(id, level);
      return level;
    };
    const columns = new Map();
    for (const step of taskSteps) {
      const level = resolve(step.id, new Set());
      if (!columns.has(level)) columns.set(level, []);
      columns.get(level).push(step.id);
    }
    const positions = new Map();
    const columnWidth = 230;
    const rowHeight = 130;
    for (const [level, ids] of columns) {
      ids.forEach((id, row) => {
        positions.set(id, { x: 40 + level * columnWidth, y: 40 + row * rowHeight });
      });
    }
    return { positions, bounds: { width: 40 + (columns.size + 1) * columnWidth, height: 40 + rowHeight * 2 } };
  }

  function statusMap(report) {
    const map = new Map();
    if (!report || !Array.isArray(report.steps)) return map;
    for (const step of report.steps) {
      map.set(step.step_id, step);
    }
    return map;
  }

  /** Resolves declared and effective input sources from the existing contract. */
  function inputBindings(document) {
    const bindings = new Map();
    for (const step of document.steps || []) {
      if (step.kind !== "task") continue;
      const declared = step.input && typeof step.input === "object"
        ? `前序 Agent ${step.input.from}.${step.input.port || "result"}`
        : "步骤固定输入";
      bindings.set(step.id, { declared, actual: declared, entry: false });
    }
    let entryConsumed = false;
    for (const step of document.steps || []) {
      if (step.kind === "sequence") {
        entryConsumed = true;
        step.chain.forEach((id, index) => {
          const binding = bindings.get(id);
          if (!binding) return;
          binding.actual = index === 0
            ? "用户任务输入（entry_task；sequence carry）"
            : `前序 Agent ${step.chain[index - 1]}.result（sequence carry）`;
          binding.entry = index === 0;
        });
      } else if (step.kind === "router") {
        entryConsumed = true;
        for (const id of [...step.routes.map((route) => route.target), step.default]) {
          const binding = bindings.get(id);
          if (binding) {
            binding.actual = "用户任务输入（entry_task，经 router）";
            binding.entry = true;
          }
        }
      } else if (step.kind === "supervise") {
        entryConsumed = true;
        const binding = bindings.get(step.worker);
        if (binding) {
          binding.actual = "用户任务输入（entry_task，经 supervise）";
          binding.entry = true;
        }
      }
    }
    return { bindings, entryConsumed };
  }

  /**
   * Renders the collaboration canvas as an HTML/SVG string. A node is only
   * highlighted when `report` carries the same step id — the renderer has no
   * other source of execution state. An optional live snapshot marks nodes
   * that currently own an active child run.
   */
  function renderCanvas(document, report, snapshot, runEntry) {
    if (!document || !Array.isArray(document.steps)) {
      return '<p class="muted">尚无声明式编排文档。</p>';
    }
    const { positions, bounds } = layoutNodes(document);
    const inputs = inputBindings(document);
    const statuses = statusMap(report);
    const active = activeTaskIds(snapshot);
    const agentByName = new Map((document.agents || []).map((agent) => [agent.node, agent]));
    const taskSteps = document.steps.filter((step) => step.kind === "task");
    const patternSteps = document.steps.filter((step) => step.kind !== "task");

    const nodeHtml = taskSteps
      .map((step) => {
        const point = positions.get(step.id) || { x: 0, y: 0 };
        const agent = agentByName.get(step.agent);
        const status = statuses.get(step.id);
        const isActive = active.has(step.id);
        const statusClass = status
          ? `orch-node-${escapeHtml(status.terminal)}`
          : isActive
            ? "orch-node-active"
            : "orch-node-declared";
        const statusText = status ? escapeHtml(status.terminal) : isActive ? "active" : "declared";
        const runIds = (status && status.run_ids) || [];
        const activeRuns = (snapshot?.active_children || [])
          .filter((row) => row.task_id === step.id)
          .map((row) => row.run_id);
        const shownRuns = Array.from(new Set([...runIds, ...activeRuns]));
        const binding = inputs.bindings.get(step.id) || { declared: "未声明", actual: "不可判定", entry: false };
        const actualInput = binding.entry
          ? runEntry
            ? "用户任务输入（本次 entry_input）"
            : binding.actual.replace("用户任务输入", "默认任务输入")
          : binding.actual;
        return (
          `<div class="orch-node ${statusClass}" data-step-id="${escapeHtml(step.id)}" ` +
          `style="left:${point.x}px;top:${point.y}px">` +
          `<div class="orch-node-head"><code>${escapeHtml(step.id)}</code>` +
          `<span class="orch-status orch-status-${statusText}">${statusText}</span></div>` +
          `<div class="orch-node-agent">agent: <b>${escapeHtml(step.agent)}</b></div>` +
          `<div class="orch-node-version">${escapeHtml(agent ? `${agent.definition}@${agent.version}` : "")}</div>` +
          `<div class="orch-node-input">declared: ${escapeHtml(binding.declared)}</div>` +
          `<div class="orch-node-input">bound: <b>${escapeHtml(actualInput)}</b></div>` +
          `<div class="orch-node-runs">${shownRuns.map((run) => `<code>${escapeHtml(run)}</code>`).join("") || '<span class="muted">no run</span>'}</div>` +
          `</div>`
        );
      })
      .join("");

    const edgeLines = (document.edges || [])
      .map((edge) => {
        const from = positions.get(edge.from_step);
        const to = positions.get(edge.to_step);
        if (!from || !to) return "";
        const x1 = from.x + 190;
        const y1 = from.y + 48;
        const x2 = to.x;
        const y2 = to.y + 48;
        const mid = (x1 + x2) / 2;
        return (
          `<path d="M${x1},${y1} C${mid},${y1} ${mid},${y2} ${x2},${y2}" class="orch-edge" />` +
          `<text x="${mid}" y="${Math.min(y1, y2) - 6}" class="orch-edge-label">` +
          `${escapeHtml(edge.from_port)}→${escapeHtml(edge.to_port)}:${escapeHtml(edge.output_type)} ` +
          `[${escapeHtml(edge.on_failure)}]</text>`
        );
      })
      .join("");

    const laneHtml = patternSteps
      .map((step) => {
        const status = statuses.get(step.id);
        const badge = status ? escapeHtml(status.terminal) : "declared";
        return (
          `<div class="orch-pattern orch-pattern-${badge}" data-step-id="${escapeHtml(step.id)}">` +
          `<code>${escapeHtml(step.id)}</code> · ${escapeHtml(step.kind)}` +
          ` <span class="orch-status orch-status-${badge}">${badge}</span></div>`
        );
      })
      .join("");

    return (
      `<div class="orch-canvas-scroll"><svg class="orch-svg" width="${bounds.width}" height="${bounds.height}">${edgeLines}</svg>` +
      `<div class="orch-nodes">${nodeHtml}</div></div>` +
      (laneHtml ? `<div class="orch-lanes">${laneHtml}</div>` : "")
    );
  }

  /** Renders the unified instance/session/task/run management inventory. */
  function renderManagement(payload) {
    if (!payload) return '<p class="muted">暂无管理视图。</p>';
    const instances = (payload.instances || [])
      .map(
        (row) =>
          `<tr><td><code>${escapeHtml(row.instance_id)}</code></td><td>${escapeHtml(row.name)}</td>` +
          `<td>${escapeHtml(row.definition_id)}@${escapeHtml(row.version)}</td></tr>`,
      )
      .join("");
    const sessions = (payload.sessions || [])
      .map(
        (row) =>
          `<tr><td><code>${escapeHtml(row.agent_session_id)}</code></td><td>${escapeHtml(row.name)}</td>` +
          `<td><span class="orch-status orch-status-${escapeHtml(row.state)}">${escapeHtml(row.state)}</span></td>` +
          `<td>${escapeHtml(row.tasks)}</td><td>${escapeHtml(row.conversation_messages)}</td></tr>`,
      )
      .join("");
    return (
      `<h4>AgentInstance（${(payload.instances || []).length}）</h4>` +
      `<table class="agent-delegations"><thead><tr><th>instance</th><th>name</th><th>definition</th></tr></thead><tbody>${instances || '<tr><td colspan="3" class="muted">none</td></tr>'}</tbody></table>` +
      `<h4>AgentSession / Task（${(payload.sessions || []).length}） · runs=${escapeHtml(payload.runs_in_repository)} · delegations=${escapeHtml(payload.delegations)}</h4>` +
      `<table class="agent-delegations"><thead><tr><th>session</th><th>name</th><th>state</th><th>tasks</th><th>messages</th></tr></thead>` +
      `<tbody>${sessions || '<tr><td colspan="5" class="muted">none</td></tr>'}</tbody></table>`
    );
  }

  /** Renders an execution report including the structural budget ledger. */
  function renderReport(payload) {
    if (!payload) return '<p class="muted">尚无执行报告。</p>';
    const ledger = payload.ledger || {};
    const rows = (payload.steps || [])
      .map(
        (step) =>
          `<tr><td><code>${escapeHtml(step.step_id)}</code></td><td>${escapeHtml(step.kind)}</td>` +
          `<td><span class="orch-status orch-status-${escapeHtml(step.terminal)}">${escapeHtml(step.terminal)}</span></td>` +
          `<td>${(step.run_ids || []).map((run) => `<code>${escapeHtml(run)}</code>`).join(" ")}</td>` +
          `<td>${escapeHtml(step.error ?? "")}</td></tr>`,
      )
      .join("");
    return (
      `<div>terminal=<b>${escapeHtml(payload.terminal)}</b> · binding=<code>${escapeHtml(payload.binding_digest || "")}</code></div>` +
      `<table class="agent-delegations"><thead><tr><th>step</th><th>kind</th><th>terminal</th><th>runs</th><th>error</th></tr></thead><tbody>${rows}</tbody></table>` +
      `<div class="orch-ledger">budget: delegations ${escapeHtml(ledger.delegations_used)}/${escapeHtml(ledger.max_delegations)}` +
      ` · depth ${escapeHtml(ledger.max_depth_seen)}/${escapeHtml(ledger.max_depth)}` +
      ` · tasks ${escapeHtml(ledger.tasks_started)}/${escapeHtml(ledger.max_tasks)}` +
      ` · model ${escapeHtml(ledger.model_calls_observed)}/${escapeHtml(ledger.model_calls_cap)}` +
      ` · tool ${escapeHtml(ledger.tool_calls_observed)}/${escapeHtml(ledger.tool_calls_cap)}` +
      ` · refusals=${escapeHtml(JSON.stringify(ledger.refusals || []))}</div>`
    );
  }

  /**
   * Renders a retained collaboration instance from a real inspect payload.
   * Every row is sourced from backend identities (step/run/reservation ids);
   * the frontend invents no history and never maps by display name.
   */
  function renderInstance(inspect) {
    if (!inspect) return '<p class="muted">尚无协作实例。</p>';
    const ledger = inspect.ledger || {};
    const binding = inspect.run_input_binding;
    const bindingBanner = binding && binding.entry_input_supplied
      ? binding.entry_input_consumed
        ? '<div class="orch-instance-head ok">入口数据已由现有 entry_task 控制流消费；固定步骤字面量未被覆盖。</div>'
        : '<div class="orch-instance-head err">警告：入口数据没有被任何步骤消费；固定输入或显式前序输入仍按声明执行。</div>'
      : "";
    const integrity = ledger.integrity || "healthy";
    const integrityBanner =
      integrity === "violated"
        ? `<div class="orch-integrity orch-integrity-violated">budget integrity violated: ` +
          `${escapeHtml(JSON.stringify(ledger.integrity_violations || []))}</div>`
        : "";
    const activeRows = (inspect.active_children || [])
      .map(
        (row) =>
          `<tr><td><code>${escapeHtml(row.task_id)}</code></td><td>${escapeHtml(row.role)}</td>` +
          `<td><code>${escapeHtml(row.run_id)}</code></td>` +
          `<td>${escapeHtml(row.lifecycle || "-")}</td>` +
          `<td>live ${escapeHtml(row.model_used_live)}/${escapeHtml(row.model_reserved)} ` +
          `· ${escapeHtml(row.tool_used_live)}/${escapeHtml(row.tool_reserved)}</td>` +
          `<td>remain ${escapeHtml(row.model_remaining)} · ${escapeHtml(row.tool_remaining)}</td></tr>`,
      )
      .join("");
    const activeSection = inspect.active_children
      ? `<h4>Active child runs（实时消费 / 预留余量）</h4>` +
        `<table class="agent-delegations"><thead><tr><th>task</th><th>role</th><th>run</th><th>lifecycle</th>` +
        `<th>used/reserved m/t</th><th>remaining m/t</th></tr></thead>` +
        `<tbody>${activeRows || '<tr><td colspan="6" class="muted">no active child</td></tr>'}</tbody></table>`
      : "";
    const drivers = (inspect.drivers || [])
      .map((driver) => {
        const controllers = renderInstanceControllers(driver);
        return (
          `<tr><td><code>${escapeHtml(driver.step_id)}</code></td>` +
          `<td>${escapeHtml(driver.kind)}</td><td>${escapeHtml(driver.done ? "done" : "active")}</td>` +
          `<td>${controllers}</td></tr>`
        );
      })
      .join("");
    const history = (inspect.history || [])
      .map(
        (attempt) =>
          `<tr><td><code>${escapeHtml(attempt.task_id)}</code></td><td>${escapeHtml(attempt.role)}</td>` +
          `<td>${escapeHtml(attempt.attempt_no)}</td><td><code>${escapeHtml(attempt.run_id)}</code></td>` +
          `<td><code>${escapeHtml(attempt.reservation_id)}</code></td>` +
          `<td><span class="orch-status orch-status-${escapeHtml(attempt.terminal || "running")}">` +
          `${escapeHtml(attempt.terminal || "running")}</span></td>` +
          `<td>${escapeHtml(attempt.model_used)}/${escapeHtml(attempt.tool_used)}</td></tr>`,
      )
      .join("");
    const resultsEntries = Object.entries(inspect.results || {});
    const resultsHtml = resultsEntries.length
      ? `<div><strong>实际后端结果</strong><ul>${resultsEntries
          .map(([k, v]) => `<li><code>${escapeHtml(k)}</code>: ${escapeHtml(String(v))}</li>`)
          .join("")}</ul></div>`
      : "";
    const reservations = (ledger.reservations || [])
      .map(
        (row) =>
          `<tr><td><code>${escapeHtml(row.id)}</code></td><td><code>${escapeHtml(row.run_id || "")}</code></td>` +
          `<td>${escapeHtml(row.phase)}</td><td>${escapeHtml(row.model_reserved)}/${escapeHtml(row.tool_reserved)}</td>` +
          `<td>${escapeHtml(row.settled_model ?? "-")}/${escapeHtml(row.settled_tool ?? "-")}</td></tr>`,
      )
      .join("");
    return (
      bindingBanner +
      integrityBanner +
      `<div class="orch-instance-head">instance=<code>${escapeHtml(inspect.instance_id)}</code>` +
      ` phase=<span class="orch-status orch-status-${escapeHtml(inspect.phase)}">${escapeHtml(inspect.phase)}</span>` +
      ` advances=${escapeHtml(inspect.advance_count)} cancel_requested=${escapeHtml(inspect.cancel_requested)}` +
      ` closed=${escapeHtml(inspect.closed ?? false)}` +
      ` cleanup=<b>${escapeHtml(inspect.cleanup_state || "not_needed")}</b>` +
      ` integrity=<b>${escapeHtml(integrity)}</b>` +
      ` event_cursor=${escapeHtml(inspect.event_cursor ?? 0)}</div>` +
      `<table class="agent-delegations"><thead><tr><th>step</th><th>kind</th><th>state</th><th>controllers</th></tr></thead>` +
      `<tbody>${drivers || '<tr><td colspan="4" class="muted">none</td></tr>'}</tbody></table>` +
      activeSection +
      `<h4>Child runs（真实 run / reservation 身份）</h4>` +
      `<table class="agent-delegations"><thead><tr><th>task</th><th>role</th><th>attempt</th><th>run</th><th>reservation</th><th>terminal</th><th>model/tool used</th></tr></thead>` +
      `<tbody>${history || '<tr><td colspan="7" class="muted">no child run yet</td></tr>'}</tbody></table>` +
      resultsHtml +
      `<div class="orch-ledger">shared budget: model observed ${escapeHtml(ledger.model_calls_observed)}/` +
      `${escapeHtml(ledger.model_calls_cap)} reserved ${escapeHtml(ledger.model_calls_reserved)} remaining ${escapeHtml(ledger.model_calls_remaining)}` +
      ` · tool observed ${escapeHtml(ledger.tool_calls_observed)}/${escapeHtml(ledger.tool_calls_cap)}` +
      ` reserved ${escapeHtml(ledger.tool_calls_reserved)} remaining ${escapeHtml(ledger.tool_calls_remaining)}</div>` +
      `<table class="agent-delegations"><thead><tr><th>reservation</th><th>bound run</th><th>phase</th><th>reserved m/t</th><th>settled m/t</th></tr></thead>` +
      `<tbody>${reservations || '<tr><td colspan="5" class="muted">none</td></tr>'}</tbody></table>`
    );
  }

  function renderInstanceControllers(driver) {
    const rows = [];
    const push = (ctl) => {
      if (!ctl) return;
      const active = ctl.active
        ? `run=<code>${escapeHtml(ctl.active.run_id)}</code> state=${escapeHtml(ctl.active.state || ctl.state)}`
        : escapeHtml(ctl.state);
      rows.push(
        `<div><code>${escapeHtml(ctl.task_id)}</code> [${escapeHtml(ctl.role)}] ${active}` +
          (ctl.terminal ? ` terminal=${escapeHtml(ctl.terminal.outcome)}` : "") +
          ` attempts=${escapeHtml(ctl.attempts)}</div>`,
      );
    };
    push(driver.controller);
    (driver.controllers || []).forEach(push);
    (driver.children || []).forEach(push);
    if (driver.active) push(driver.active);
    if (driver.archive) driver.archive.forEach(push);
    return rows.join("") || '<span class="muted">pending</span>';
  }

  /**
   * Renders the retained-instance list with explicit select controls. The
   * selected id is sourced from the caller (stable across refreshes).
   */
  function renderInstanceList(rows, selectedId) {
    if (!Array.isArray(rows) || rows.length === 0) {
      return '<p class="muted">尚无保留实例。</p>';
    }
    const body = rows
      .map((row) => {
        const selected = row.instance_id === selectedId ? " selected" : "";
        return (
          `<tr class="orch-list-row${selected}" data-instance-id="${escapeHtml(row.instance_id)}">` +
          `<td><code>${escapeHtml(row.instance_id)}</code></td>` +
          `<td><code>${escapeHtml(row.execution_id || "")}</code></td>` +
          `<td><span class="orch-status orch-status-${escapeHtml(row.phase)}">${escapeHtml(row.phase)}</span></td>` +
          `<td>${escapeHtml(row.cleanup_state || row.cleanup || "-")}</td>` +
          `<td>${escapeHtml(row.active_children ?? "-")}</td>` +
          `<td><button type="button" class="ghost orch-select-instance" data-instance-id="${escapeHtml(row.instance_id)}">select</button></td>` +
          `</tr>`
        );
      })
      .join("");
    return (
      `<table class="agent-delegations"><thead><tr><th>instance</th><th>execution</th><th>phase</th>` +
      `<th>cleanup</th><th>active</th><th></th></tr></thead><tbody>${body}</tbody></table>`
    );
  }

  /** Renders one bounded page of derived observation events. */
  function renderEventFeed(page) {
    if (!page || !Array.isArray(page.events) || page.events.length === 0) {
      return `<p class="muted">cursor=${escapeHtml(page ? page.next_cursor : 0)} 无新事件（只读派生观察，非 journal event）。</p>`;
    }
    const rows = page.events
      .map(
        (event) =>
          `<tr><td>${escapeHtml(event.seq)}</td><td>${escapeHtml(event.kind)}</td>` +
          `<td>${escapeHtml(event.at_advance)}</td><td><code>${escapeHtml(JSON.stringify(event))}</code></td></tr>`,
      )
      .join("");
    return (
      `<div class="muted">next_cursor=${escapeHtml(page.next_cursor)} · ` +
      `window=${escapeHtml(page.oldest_cursor)}..${escapeHtml(page.latest_cursor)} · derived=true, journal_event=false</div>` +
      `<table class="agent-delegations"><thead><tr><th>seq</th><th>kind</th><th>at_advance</th><th>payload</th></tr></thead>` +
      `<tbody>${rows}</tbody></table>`
    );
  }

  /**
   * Collects the task ids that currently own an active child run from a live
   * snapshot, so the canvas can highlight only fact-backed active nodes.
   */
  function activeTaskIds(snapshot) {
    const ids = new Set();
    for (const row of snapshot?.active_children || []) {
      if (row.task_id) ids.add(row.task_id);
    }
    return ids;
  }

  /** Wires the orchestration panel when the DOM is present; no-op in a VM. */
  function initOrchestrationPanel() {
    if (typeof document === "undefined" || !document.getElementById) return null;
    const panel = document.getElementById("orch-panel");
    if (!panel) return null;
    const value = (id) => document.getElementById(id)?.value?.trim() ?? "";
    const log = (id, html, ok) => {
      const el = document.getElementById(id);
      if (!el) return;
      el.innerHTML = ok ? html : `<pre class="agent-error">${escapeHtml(html)}</pre>`;
    };
    const settings = () => ({
      baseUrl: value("orch-bridge-url") || value("bridge-url") || "http://127.0.0.1:8731",
      token: value("orch-bridge-token") || value("studio-token") || value("bridge-token"),
      session: value("orch-session-id") || "studio-session",
    });
    async function run(op, params) {
      const s = settings();
      return callBridge(s.baseUrl, s.token, op, { session_id: s.session, ...params });
    }
    const readDocument = () => JSON.parse(document.getElementById("orch-doc").value);

    // Round34 Primary Durable Collaboration Workspace (ordinary user surface;
    // zero PID/Fence/Capability/Seal/hand-written JSON required).
    let registeredAgents = [];
    let durableSeq = 0;
    let durableEntry = "";
    const setDurableBusy = (op, pending) => {
      const box = document.getElementById("orch-durable-summary");
      if (!box) return;
      if (pending) durableSeq += 1;
      box.dataset.seq = String(durableSeq);
      box.dataset.operation = op;
      box.dataset.pending = pending ? "true" : "false";
    };
    const showDurableError = (op, error) => {
      const msg = String((error && error.message) || error || "unknown error");
      log("orch-durable-summary", msg, false);
      setDurableBusy(op, false);
    };
    const fetchSharedBudget = async () => {
      try {
        return await run("studio.effect.host", {});
      } catch {
        return null;
      }
    };
    const durableId = () => value("orch-durable-id") || `collab-${Date.now()}`;
    const populateAgentSelectors = (instances) => {
      registeredAgents = instances || [];
      ["orch-agent-a", "orch-agent-b", "orch-agent-c"].forEach((selId, slotIdx) => {
        const select = document.getElementById(selId);
        if (!select) return;
        const previous = select.value;
        const placeholder = slotIdx === 2 ? "选择 Agent C（可选）" : `选择 Agent ${String.fromCharCode(65 + slotIdx)}`;
        select.innerHTML = `<option value="">${placeholder}</option>` + registeredAgents
          .map((inst) => `<option value="${escapeHtml(inst.instance_id)}">${escapeHtml(inst.name)} (${escapeHtml(inst.definition_id)}@${escapeHtml(inst.version)})</option>`)
          .join("");
        if (previous && registeredAgents.some((i) => i.instance_id === previous)) {
          select.value = previous;
        } else if (registeredAgents[slotIdx]) {
          select.value = registeredAgents[slotIdx].instance_id;
        }
      });
    };

    document.getElementById("orch-refresh-agents")?.addEventListener("click", async () => {
      setDurableBusy("refresh-agents", true);
      try {
        const mgmt = await run(ORCH_OPS.management, {});
        populateAgentSelectors(mgmt.instances || []);
        log("orch-management-view", renderManagement(mgmt), true);
        log(
          "orch-durable-summary",
          `<p>已加载 <strong>${registeredAgents.length}</strong> 个已注册用户 Agent 资产（可协作恢复状态：<code>${escapeHtml(String(mgmt.collaboration_execution_restore || ""))}</code>）。</p>`,
          true,
        );
        setDurableBusy("refresh-agents", false);
      } catch (error) {
        showDurableError("refresh-agents", error);
      }
    });

    document.getElementById("orch-build-graph")?.addEventListener("click", () => {
      setDurableBusy("build-graph", true);
      try {
        const chosen = ["orch-agent-a", "orch-agent-b", "orch-agent-c"]
          .map((id) => value(id))
          .filter(Boolean)
          .map((instId) => registeredAgents.find((a) => a.instance_id === instId))
          .filter(Boolean);
        const topology = value("orch-topology") || "sequence";
        const taskText = value("orch-user-task") || "obs=dataset-alpha-records";
        const cid = durableId();
        const idInput = document.getElementById("orch-durable-id");
        if (idInput && !idInput.value.trim()) idInput.value = cid;
        const doc = buildMultiAgentDocument(chosen, topology, taskText, `doc-${cid}`);
        const docEl = document.getElementById("orch-doc");
        if (docEl) docEl.value = JSON.stringify(doc, null, 2);
        log("orch-canvas-view", renderCanvas(doc, null), true);
        log(
          "orch-durable-summary",
          `<p>已组装 <strong>${escapeHtml(topology)}</strong> 协作图（${doc.agents.length} 个 Agent，${doc.steps.length} 个步骤，协作 ID <code>${escapeHtml(cid)}</code>）。</p>`,
          true,
        );
        setDurableBusy("build-graph", false);
      } catch (error) {
        showDurableError("build-graph", error);
      }
    });

    document.getElementById("orch-durable-submit")?.addEventListener("click", async () => {
      setDurableBusy("durable-submit", true);
      try {
        const cid = durableId();
        const idInput = document.getElementById("orch-durable-id");
        if (idInput) idInput.value = cid;
        const doc = readDocument();
        const entryInput = value("orch-user-task");
        durableEntry = entryInput;
        const runParams = entryInput ? { entry_input: entryInput } : {};
        await run(DURABLE_OPS.prepare, {
          instance_id: cid,
          execution_id: `exec-${cid}`,
          document: doc,
          ...runParams,
        });
        const started = await run(DURABLE_OPS.start, { instance_id: cid });
        const budget = await fetchSharedBudget();
        const bindingWarning = entryInput && !inputBindings(doc).entryConsumed
          ? '<p class="err">警告：入口数据没有被任何步骤消费；固定输入仍按声明执行。</p>'
          : "";
        log("orch-durable-summary", bindingWarning + renderDurableSummary(started, budget), true);
        log("orch-canvas-view", renderCanvas(doc, null, started, entryInput), true);
        setDurableBusy("durable-submit", false);
      } catch (error) {
        showDurableError("durable-submit", error);
      }
    });

    document.getElementById("orch-durable-step")?.addEventListener("click", async () => {
      setDurableBusy("durable-step", true);
      try {
        const cid = durableId();
        const turnsText = value("orch-durable-child-turns");
        const params = { instance_id: cid, max_actions: 1 };
        if (turnsText) params.child_max_turns = Number(turnsText);
        const res = await run(DURABLE_OPS.advance, params);
        const budget = await fetchSharedBudget();
        log("orch-durable-summary", renderDurableSummary(res, budget), true);
        try {
          log("orch-canvas-view", renderCanvas(readDocument(), null, res.instance, durableEntry), true);
        } catch {}
        setDurableBusy("durable-step", false);
      } catch (error) {
        showDurableError("durable-step", error);
      }
    });

    document.getElementById("orch-durable-hibernate")?.addEventListener("click", async () => {
      setDurableBusy("durable-hibernate", true);
      try {
        const cid = durableId();
        const res = await run(DURABLE_OPS.hibernate, { instance_id: cid });
        const budget = await fetchSharedBudget();
        log(
          "orch-durable-summary",
          `${renderDurableSummary({ instance: { instance_id: cid, phase: "hibernated", durable: { owner_generation: res.owner_generation }, child_categories: { completed: [], active: [], pending: [], pending_recovery: (res.released_nonterminal_runs || []).map((r) => ({ task_id: "pending_recovery", run_id: r })), blocked: [] } } }, budget)}<p class="muted">安全暂停关闭完成（未取消未完成子任务，可由新宿主合法接管）。</p>`,
          true,
        );
        setDurableBusy("durable-hibernate", false);
      } catch (error) {
        showDurableError("durable-hibernate", error);
      }
    });

    document.getElementById("orch-durable-status")?.addEventListener("click", async () => {
      setDurableBusy("durable-status", true);
      try {
        const cid = durableId();
        const st = await run(DURABLE_OPS.status, { instance_id: cid });
        const budget = await fetchSharedBudget();
        log("orch-durable-summary", renderDurableSummary({ status: st }, budget), true);
        setDurableBusy("durable-status", false);
      } catch (error) {
        showDurableError("durable-status", error);
      }
    });

    document.getElementById("orch-durable-restore")?.addEventListener("click", async () => {
      setDurableBusy("durable-restore", true);
      try {
        const cid = durableId();
        const res = await run(DURABLE_OPS.restore, { instance_id: cid });
        const budget = await fetchSharedBudget();
        log("orch-durable-summary", renderDurableSummary(res, budget), true);
        setDurableBusy("durable-restore", false);
      } catch (error) {
        showDurableError("durable-restore", error);
      }
    });

    document.getElementById("orch-durable-continue")?.addEventListener("click", async () => {
      setDurableBusy("durable-continue", true);
      try {
        const cid = durableId();
        let last = null;
        for (let i = 0; i < 24; i += 1) {
          last = await run(DURABLE_OPS.advance, { instance_id: cid, max_actions: 1 });
          const phase = last.phase || (last.instance && last.instance.phase);
          if (["succeeded", "failed", "cancelled", "blocked", "recovery_blocked", "commit_blocked"].includes(phase)) {
            break;
          }
          if (!last.progressed) break;
        }
        const budget = await fetchSharedBudget();
        log("orch-durable-summary", renderDurableSummary(last, budget), true);
        setDurableBusy("durable-continue", false);
      } catch (error) {
        showDurableError("durable-continue", error);
      }
    });

    document.getElementById("orch-durable-cancel")?.addEventListener("click", async () => {
      setDurableBusy("durable-cancel", true);
      try {
        const cid = durableId();
        const res = await run(DURABLE_OPS.cancel, { instance_id: cid });
        const budget = await fetchSharedBudget();
        log("orch-durable-summary", renderDurableSummary(res, budget), true);
        setDurableBusy("durable-cancel", false);
      } catch (error) {
        showDurableError("durable-cancel", error);
      }
    });

    document.getElementById("orch-load-example")?.addEventListener("click", () => {
      document.getElementById("orch-doc").value = JSON.stringify(exampleDocument(), null, 2);
      log("orch-canvas-view", renderCanvas(exampleDocument(), null), true);
    });
    document.getElementById("orch-render")?.addEventListener("click", () => {
      try {
        log("orch-canvas-view", renderCanvas(readDocument(), null), true);
      } catch (error) {
        log("orch-canvas-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-validate")?.addEventListener("click", async () => {
      try {
        const data = await run(ORCH_OPS.validate, { document: readDocument() });
        log("orch-result", `<pre>${escapeHtml(JSON.stringify(data, null, 2))}</pre>`, true);
      } catch (error) {
        log("orch-result", String(error && error.message), false);
      }
    });
    document.getElementById("orch-bind")?.addEventListener("click", async () => {
      try {
        const data = await run(ORCH_OPS.bind, { document: readDocument() });
        log("orch-result", `<pre>${escapeHtml(JSON.stringify(data, null, 2))}</pre>`, true);
      } catch (error) {
        log("orch-result", String(error && error.message), false);
      }
    });
    document.getElementById("orch-execute")?.addEventListener("click", async () => {
      try {
        const document = readDocument();
        const executionId = value("orch-execution-id") || `exec-${Date.now()}`;
        const report = await run(ORCH_OPS.execute, { document, execution_id: executionId });
        log("orch-result", renderReport(report), true);
        // Source-mapped highlight: only nodes present in the committed report.
        log("orch-canvas-view", renderCanvas(document, report), true);
      } catch (error) {
        log("orch-result", String(error && error.message), false);
      }
    });
    document.getElementById("orch-management")?.addEventListener("click", async () => {
      try {
        const data = await run(ORCH_OPS.management, {});
        log("orch-management-view", renderManagement(data), true);
      } catch (error) {
        log("orch-management-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-resume")?.addEventListener("click", async () => {
      try {
        const data = await run(ORCH_OPS.resume, {
          agent_session: value("orch-conv-id"),
          run_id: value("orch-run-id"),
          input: value("orch-input"),
          max_turns: Number(value("orch-max-turns") || "8"),
        });
        log("orch-result", `<pre>${escapeHtml(JSON.stringify(data, null, 2))}</pre>`, true);
      } catch (error) {
        log("orch-result", String(error && error.message), false);
      }
    });
    document.getElementById("orch-followup")?.addEventListener("click", async () => {
      try {
        const data = await run(ORCH_OPS.followup, {
          agent_session: value("orch-conv-id"),
          task: value("orch-input"),
          prior_run_id: value("orch-run-id"),
          transcript_window: Number(value("orch-window") || "8"),
        });
        log("orch-result", `<pre>${escapeHtml(JSON.stringify(data, null, 2))}</pre>`, true);
      } catch (error) {
        log("orch-result", String(error && error.message), false);
      }
    });
    // Retained steppable instance controls. Every element id is optional so
    // existing harness pages without the instance panel are unaffected. All
    // mutating controls go through the managed controller: serial requests,
    // stale-response discard and client-side-only continue/stop semantics.
    const instanceId = () => value("orch-instance-id") || `inst-${Date.now()}`;
    const instanceParams = () => ({ instance_id: instanceId() });
    const controller = createManagedController(run);
    let currentRunEntry = "";
    let currentRunBinding = null;
    const renderSelected = (inspect) => {
      if (!inspect) return;
      if (inspect.run_input_binding) currentRunBinding = inspect.run_input_binding;
      log("orch-instance-view", renderInstance(inspect), true);
      try {
        const entry = currentRunBinding?.entry_input_supplied ? currentRunEntry : "";
        log("orch-canvas-view", renderCanvas(readDocument(), null, inspect, entry), true);
      } catch {
        // The canvas is best-effort; the factual instance view is authoritative.
      }
    };
    const refreshList = async () => {
      const outcome = await controller.request(INSTANCE_OPS.list, {});
      if (outcome.stale) return;
      const rows = outcome.data.instances || [];
      const el = document.getElementById("orch-instance-list-view");
      if (!el) return;
      el.innerHTML = renderInstanceList(rows, controller.currentId());
      el.querySelectorAll(".orch-select-instance").forEach((button) => {
        button.addEventListener("click", () => {
          const id = button.getAttribute("data-instance-id");
          const input = document.getElementById("orch-instance-id");
          if (input) input.value = id;
          currentRunEntry = "";
          currentRunBinding = null;
          controller.select(id);
        });
      });
    };
    document.getElementById("orch-instance-prepare")?.addEventListener("click", async () => {
      try {
        const runParams = {};
        const entryInput = value("orch-run-entry");
        currentRunEntry = entryInput;
        if (entryInput) runParams.entry_input = entryInput;
        const budgetText = value("orch-run-budget");
        if (budgetText) runParams.budget = JSON.parse(budgetText);
        const outcome = await controller.request(INSTANCE_OPS.prepare, {
          ...instanceParams(),
          ...runParams,
          execution_id: value("orch-execution-id") || `exec-${Date.now()}`,
          document: readDocument(),
        });
        if (outcome.stale) return;
        // The prepare response is the stable identity; pin it in the input.
        const input = document.getElementById("orch-instance-id");
        if (input) input.value = outcome.data.instance_id;
        controller.select(outcome.data.instance_id);
        renderSelected(outcome.data);
        refreshList();
      } catch (error) {
        log("orch-instance-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-instance-start")?.addEventListener("click", async () => {
      try {
        const outcome = await controller.request(INSTANCE_OPS.start, instanceParams());
        if (!outcome.stale) renderSelected(outcome.data);
      } catch (error) {
        log("orch-instance-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-instance-advance")?.addEventListener("click", async () => {
      try {
        const outcome = await controller.request(INSTANCE_OPS.advance, {
          ...instanceParams(),
          max_actions: Number(value("orch-instance-actions") || "1"),
        });
        if (!outcome.stale) renderSelected(outcome.data.inspect);
      } catch (error) {
        log("orch-instance-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-instance-continue")?.addEventListener("click", async () => {
      try {
        await controller.continueLoop(
          {
            ...instanceParams(),
            max_actions: Number(value("orch-instance-actions") || "2"),
          },
          async (data) => renderSelected(data.inspect),
        );
      } catch (error) {
        log("orch-instance-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-instance-stop")?.addEventListener("click", () => {
      // Stop only halts the client loop; it sends no runtime pause request.
      controller.stop();
    });
    document.getElementById("orch-instance-inspect")?.addEventListener("click", async () => {
      try {
        const outcome = await controller.request(INSTANCE_OPS.inspect, instanceParams());
        if (!outcome.stale) renderSelected(outcome.data);
      } catch (error) {
        log("orch-instance-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-instance-snapshot")?.addEventListener("click", async () => {
      try {
        const outcome = await controller.request(INSTANCE_OPS.snapshot, instanceParams());
        if (!outcome.stale) renderSelected(outcome.data);
      } catch (error) {
        log("orch-instance-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-instance-list")?.addEventListener("click", () => {
      refreshList().catch((error) =>
        log("orch-instance-list-view", String(error && error.message), false),
      );
    });
    document.getElementById("orch-instance-observe")?.addEventListener("click", async () => {
      try {
        if (!controller.currentId()) controller.select(instanceId());
        const outcome = await controller.observe(instanceParams());
        if (outcome.stale) return;
        const el = document.getElementById("orch-event-view");
        if (el) el.innerHTML = renderEventFeed(outcome.data);
      } catch (error) {
        const el = document.getElementById("orch-event-view");
        if (el) el.innerHTML = `<pre class="agent-error">${escapeHtml(String(error && error.message))}</pre>`;
      }
    });
    document.getElementById("orch-instance-cancel")?.addEventListener("click", async () => {
      try {
        const outcome = await controller.request(INSTANCE_OPS.cancel, instanceParams());
        if (!outcome.stale) renderSelected(outcome.data);
      } catch (error) {
        log("orch-instance-view", String(error && error.message), false);
      }
    });
    document.getElementById("orch-instance-close")?.addEventListener("click", async () => {
      try {
        const outcome = await controller.request(INSTANCE_OPS.close, instanceParams());
        if (!outcome.stale) {
          renderSelected(outcome.data.inspect);
          refreshList();
        }
      } catch (error) {
        log("orch-instance-view", String(error && error.message), false);
      }
    });
    return { ...api, controller };
  }

  const api = {
    ORCH_OPS,
    INSTANCE_OPS,
    DURABLE_OPS,
    buildMultiAgentDocument,
    renderDurableSummary,
    buildRequest,
    instanceEnvelopes,
    buildHandoffDocument,
    createManagedController,
    exampleDocument,
    layoutNodes,
    renderCanvas,
    renderManagement,
    renderReport,
    renderInstance,
    renderInstanceControllers,
    renderInstanceList,
    renderEventFeed,
    activeTaskIds,
    escapeHtml,
    callBridge,
    initOrchestrationPanel,
  };

  global.OrchestrationWorkbench = api;
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  }
  if (typeof document !== "undefined") {
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", initOrchestrationPanel);
    } else {
      initOrchestrationPanel();
    }
  }
})(typeof globalThis !== "undefined" ? globalThis : this);
