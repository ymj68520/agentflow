/*
 * Agent workbench surface (INTERNAL / NON-WIRE, static, zero dependencies).
 *
 * This module only builds the JSON envelopes consumed by the af-session /
 * af-bridge SessionManager and renders already-committed responses. It never
 * executes business logic, fabricates results or talks to a provider: every
 * op name mirrors the Rust `agent.*` dispatch arms one-for-one, so the editor
 * cannot invent an execution path that bypasses the compiler and admission.
 */
(function initAgentWorkbench(global) {
  "use strict";

  /** Session protocol op names; kept in sync with session.rs dispatch. */
  const AGENT_OPS = Object.freeze({
    bootstrap: "agent.registry.bootstrap",
    registrySnapshot: "agent.registry.snapshot",
    definitionRegister: "agent.definition.register",
    instantiate: "agent.instantiate",
    sessionOpen: "agent.session.open",
    sessionHibernate: "agent.session.hibernate",
    sessionReopen: "agent.session.reopen",
    sessionClose: "agent.session.close",
    management: "agent.management.view",
    taskSubmit: "agent.task.submit",
    taskRun: "agent.task.run",
    taskAdvance: "agent.task.advance",
    taskRecover: "agent.task.recover",
    taskCancel: "agent.task.cancel",
    taskFollowup: "agent.task.followup",
    taskObservation: "agent.task.observation",
    runPrepare: "run.prepare",
    persistentPrepare: "run.r32.prepare",
    persistentStart: "run.r32.start",
    persistentAdvance: "run.advance",
    persistentBudget: "run.budget",
    persistentOutputs: "run.outputs",
    sharedBudget: "studio.effect.host",
    runReport: "agent.run.report",
    runJournal: "agent.run.journal",
    conversation: "agent.conversation",
    delegations: "agent.delegations",
    collabRoute: "agent.collab.route",
  });

  function escapeHtml(value) {
    return String(value ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#39;");
  }

  /** Builds one session envelope. `requestId` is echoed back by the manager. */
  function buildRequest(requestId, op, params) {
    return { request_id: String(requestId), op, params: params || {} };
  }

  /** Params for registering an agent definition over a workflow document. */
  function definitionParams(sessionId, spec) {
    return {
      session_id: sessionId,
      id: spec.id,
      version: spec.version,
      task_input: spec.taskInput || "task",
      result_output: spec.resultOutput || "answer",
      document: spec.document,
      bindings: (spec.bindings || []).map((binding) => ({
        component: binding.component,
        adapter_id: binding.adapterId,
        role: binding.role,
      })),
      capabilities: spec.capabilities || [],
    };
  }

  /** Params for a submit+run-to-terminal task round trip. */
  function taskRunParams(sessionId, agentSession, task, options) {
    const params = {
      session_id: sessionId,
      agent_session: agentSession,
      task,
    };
    if (options && options.maxTurns !== undefined) params.max_turns = options.maxTurns;
    if (options && options.runId) params.run_id = options.runId;
    return params;
  }

  /** Structural routing rules for agent.collab.route. */
  function routeParams(sessionId, agentSession, spec) {
    return {
      session_id: sessionId,
      agent_session: agentSession,
      default_instance: spec.defaultInstance,
      task: spec.task,
      max_turns: spec.maxTurns || 8,
      rules: (spec.rules || []).map((rule) => ({
        keyword: rule.keyword,
        specialist_instance: rule.specialistInstance,
      })),
    };
  }

  /** Renders the bounded conversation returned by agent.conversation. */
  function renderConversation(payload) {
    const messages = (payload && payload.messages) || [];
    if (!messages.length) {
      return '<p class="muted">暂无会话消息。</p>';
    }
    return messages
      .map((message) => {
        const role = escapeHtml(message.role);
        const origin = escapeHtml(message.origin);
        const content = escapeHtml(message.content);
        return (
          `<div class="agent-msg agent-msg-${role}">` +
          `<span class="agent-msg-seq">#${escapeHtml(message.seq)}</span>` +
          `<span class="agent-msg-role">${role}</span>` +
          `<code class="agent-msg-content">${content}</code>` +
          `<span class="agent-msg-origin">${origin}</span></div>`
        );
      })
      .join("");
  }

  /** Renders the frozen journal event timeline returned by agent.run.journal. */
  function renderTimeline(payload) {
    const events = (payload && payload.events) || [];
    if (!events.length) {
      return '<p class="muted">暂无 journal 事件。</p>';
    }
    return (
      '<ol class="agent-timeline">' +
      events
        .map(
          (event) =>
            `<li><span class="agent-timeline-seq">${escapeHtml(event.seq)}</span>` +
            `<code>${escapeHtml(event.event)}</code></li>`,
        )
        .join("") +
      "</ol>"
    );
  }

  /** Renders delegation provenance returned by agent.delegations. */
  function renderDelegations(payload) {
    const rows = (payload && payload.delegations) || [];
    if (!rows.length) {
      return '<p class="muted">暂无跨 agent 委派。</p>';
    }
    return (
      '<table class="agent-delegations"><thead><tr>' +
      "<th>#</th><th>source</th><th>target</th><th>run</th><th>result</th>" +
      "</tr></thead><tbody>" +
      rows
        .map(
          (row) =>
            `<tr><td>${escapeHtml(row.seq)}</td>` +
            `<td>${escapeHtml(row.source_session)}</td>` +
            `<td>${escapeHtml(row.target_instance)}</td>` +
            `<td><code>${escapeHtml(row.target_run)}</code></td>` +
            `<td>${escapeHtml(row.result ?? row.error ?? "")}</td></tr>`,
        )
        .join("") +
      "</tbody></table>"
    );
  }

  /** Normalizes a task run response into a status badge token. */
  function terminalBadge(data) {
    if (!data || !data.terminal) return "running";
    return data.terminal;
  }

  /** Renders the unified fact-derived lifecycle observation row. */
  function renderObservation(payload) {
    if (!payload || !payload.lifecycle) {
      return '<p class="muted">无观察数据。</p>';
    }
    const refusal = payload.latest_refusal
      ? `<div class="agent-obs-refusal">refusal: <code>${escapeHtml(payload.latest_refusal.budget)}</code>` +
        ` @ <code>${escapeHtml(payload.latest_refusal.node_id)}</code>` +
        ` (${escapeHtml(payload.latest_refusal.stage)})</div>`
      : "";
    const cancel = payload.cancel || {};
    const flags = [
      payload.turn_cap_reached ? "turn_cap" : "",
      cancel.requested ? "cancel_requested" : "",
      cancel.terminal_cancelled ? "terminal_cancelled" : "",
    ].filter(Boolean).join(" · ");
    return (
      `<div class="agent-obs">` +
      `<div class="agent-obs-head"><span class="agent-obs-badge agent-obs-${escapeHtml(payload.lifecycle)}">` +
      `${escapeHtml(payload.lifecycle)}</span>` +
      `<code>${escapeHtml(payload.run_id)}</code></div>` +
      `<div class="agent-obs-grid">` +
      `<span>model calls <b>${escapeHtml(payload.model_calls)}</b></span>` +
      `<span>tool calls <b>${escapeHtml(payload.tool_calls)}</b></span>` +
      `<span>invocations <b>${escapeHtml(payload.invocations)}</b></span>` +
      `<span>occurrences <b>${escapeHtml(payload.occurrences)}</b></span>` +
      `<span>attempts <b>${escapeHtml(payload.attempts)}</b></span>` +
      `<span>refusals <b>${escapeHtml(payload.refusal_count)}</b></span>` +
      `<span>journal head <b>${escapeHtml(payload.journal_head_seq)}</b></span>` +
      `<span>failed attempts <b>${escapeHtml(payload.failed_attempts)}</b></span>` +
      `</div>${refusal}` +
      (flags ? `<div class="agent-obs-flags">${escapeHtml(flags)}</div>` : "") +
      `</div>`
    );
  }

  /** Renders only the host's actual reusable instances, sessions and task Runs. */
  function renderManagement(payload) {
    const instances = (payload.instances || []).map((row) =>
      `<button type="button" class="ghost agent-select-instance" data-instance="${escapeHtml(row.instance_id)}">${escapeHtml(row.name)} · ${escapeHtml(row.definition_id)}@${escapeHtml(row.version)}</button>`,
    ).join("");
    const sessions = (payload.sessions || []).map((session) => {
      const tasks = (session.task_rows || []).map((task) =>
        `<li><button type="button" class="ghost agent-select-run" data-run="${escapeHtml(task.run_id)}" data-agent-session="${escapeHtml(session.agent_session_id)}">${escapeHtml(task.run_id)}</button>
          <b>${escapeHtml(task.projection)}</b> · ${escapeHtml(task.repository_status)} · ${escapeHtml(task.wait_reason)} · terminal=${escapeHtml(task.terminal || "no")}</li>`,
      ).join("");
      return `<div class="settings-section"><button type="button" class="ghost agent-select-session" data-agent-session="${escapeHtml(session.agent_session_id)}">${escapeHtml(session.name)}</button>
        <span>${escapeHtml(session.state)} · tasks=${escapeHtml(session.tasks)} · conversation=${escapeHtml(session.conversation_messages)}</span>
        <span class="err">${escapeHtml(session.session_persistence)}</span><ul>${tasks}</ul></div>`;
    }).join("");
    return `<p>instances=${escapeHtml((payload.instances || []).length)} · runs=${escapeHtml(payload.runs_in_repository)} · runtime_closed=${escapeHtml(payload.runtime_closed)}</p>
      <p class="err">Session persistence: ${escapeHtml(payload.session_persistence)} · Collaboration restore: ${escapeHtml(payload.collaboration_execution_restore)}</p>
      <div class="runtime-actions">${instances || "无实例"}</div>${sessions || "<p class='muted'>无 AgentSession。</p>"}`;
  }

  async function callBridge(baseUrl, token, op, params) {
    const response = await fetch(`${baseUrl.replace(/\/$/, "")}/api/session`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${token}`,
      },
      body: JSON.stringify(buildRequest(`agent-${Date.now()}`, op, params)),
    });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const decoded = await response.json();
    if (decoded.ok === false) {
      throw new Error(`${decoded.error.code}: ${decoded.error.message}`);
    }
    return decoded.data;
  }

  /**
   * Wires the optional agent panel to the loopback bridge when present. The
   * browser never executes business logic; it only posts agent.* envelopes and
   * renders committed responses. Safe to call with no DOM (the headless VM).
   */
  function initAgentPanel() {
    if (typeof document === "undefined" || !document.getElementById) return null;
    const panel = document.getElementById("agent-panel");
    if (!panel) return null;
    const value = (id) => document.getElementById(id)?.value?.trim() ?? "";
    const log = (id, html, ok) => {
      const el = document.getElementById(id);
      if (!el) return;
      el.innerHTML = ok ? html : `<pre class="agent-error">${escapeHtml(html)}</pre>`;
    };
    const bridge = () => ({
      baseUrl: value("agent-bridge-url") || "http://127.0.0.1:8731",
      token: value("agent-bridge-token"),
      session: value("agent-session-id") || "editor-session",
    });

    async function run(op, params) {
      const settings = bridge();
      return callBridge(settings.baseUrl, settings.token, op, {
        session_id: settings.session,
        ...params,
      });
    }

    const handlers = {
      "agent-bootstrap": () => run(AGENT_OPS.bootstrap, {}),
      "agent-def-register": () => {
        const doc = globalThis.AfCanvas?.currentDocument?.() || null;
        if (!doc || !Array.isArray(doc.nodes)) {
          throw new Error("画布文档不可用；无法注册定义");
        }
        const bindings = (doc.components || []).map((component) => ({
          component: component.name,
          adapter_id: component.role === "agent" ? "react-model" : "search",
          role: component.role,
        }));
        const capabilities = (doc.components || []).map((component) => component.name);
        const explicitCapabilities = value("agent-granted-capabilities")
          .split(/[\s,]+/).map((token) => token.trim()).filter(Boolean);
        return run(AGENT_OPS.definitionRegister, {
          id: value("agent-def-id"),
          version: value("agent-def-version") || "1.0.0",
          task_input: "task",
          result_output: value("agent-def-result") || "summary",
          document: doc,
          bindings,
          capabilities: [...new Set([...capabilities, ...explicitCapabilities])].sort(),
        });
      },
      "agent-instantiate": () =>
        run(AGENT_OPS.instantiate, {
          definition: value("agent-def-id"),
          version: value("agent-def-version") || "1.0.0",
          name: value("agent-instance-name") || "primary",
        }),
      "agent-open": () =>
        run(AGENT_OPS.sessionOpen, {
          instance: value("agent-instance-id"),
          name: value("agent-conv-name") || "conversation",
          persistent: document.getElementById("agent-persistent-session")?.checked === true,
        }),
      "agent-hibernate": () => run(AGENT_OPS.sessionHibernate, {
        agent_session: value("agent-conv-id"),
      }),
      "agent-reopen": () => run(AGENT_OPS.sessionReopen, {
        instance: value("agent-instance-id"),
        name: value("agent-conv-name") || "conversation",
      }),
      "agent-recover": () => run(AGENT_OPS.taskRecover, {
        agent_session: value("agent-conv-id"),
        run_id: value("agent-run-id"),
      }),
      "agent-shared-budget": () => run(AGENT_OPS.sharedBudget, {}),
      "agent-close-session": () => run(AGENT_OPS.sessionClose, {
        agent_session: value("agent-conv-id"),
      }),
      "agent-management": () => run(AGENT_OPS.management, {}),
      "agent-submit": () => run(AGENT_OPS.taskSubmit, {
        agent_session: value("agent-conv-id"),
        task: value("agent-task"),
        run_id: value("agent-run-id") || undefined,
      }),
      "agent-advance": () => run(AGENT_OPS.taskAdvance, {
        agent_session: value("agent-conv-id"),
        run_id: value("agent-run-id"),
        max_turns: Number(value("agent-max-turns") || "8"),
      }),
      "agent-followup": () => run(AGENT_OPS.taskFollowup, {
        agent_session: value("agent-conv-id"),
        task: value("agent-task"),
        prior_run_id: value("agent-run-id"),
        transcript_window: 8,
      }),
      "agent-persistent-run": async () => {
        const runId = value("agent-persistent-run-id");
        const instance = value("agent-instance-id");
        if (!runId || !instance) throw new Error("必须提供新的持久 Run id 和可复用实例");
        await run(AGENT_OPS.persistentPrepare, {
          run_id: runId,
          instance,
          inputs: { task: value("agent-task") },
        });
        return run(AGENT_OPS.persistentStart, { run_id: runId, instance });
      },
      "agent-persistent-advance": () => run(AGENT_OPS.persistentAdvance, {
        run_id: value("agent-run-id"),
        max_turns: Number(value("agent-max-turns") || "8"),
      }),
      "agent-persistent-budget": () => run(AGENT_OPS.persistentBudget, {
        run_id: value("agent-run-id"),
      }),
      "agent-persistent-outputs": () => run(AGENT_OPS.persistentOutputs, {
        run_id: value("agent-run-id"),
      }),
      "agent-report": () => run(AGENT_OPS.runReport, {
        run_id: value("agent-run-id"),
      }),
      "agent-run": () =>
        run(
          AGENT_OPS.taskRun,
          taskRunParams(
            bridge().session,
            value("agent-conv-id"),
            value("agent-task"),
            { maxTurns: Number(value("agent-max-turns") || "8") },
          ),
        ),
      "agent-cancel": () =>
        run(AGENT_OPS.taskCancel, {
          agent_session: value("agent-conv-id"),
          run_id: value("agent-run-id"),
        }),
      "agent-observe": () =>
        run(AGENT_OPS.taskObservation, {
          agent_session: value("agent-conv-id"),
          run_id: value("agent-run-id"),
        }),
    };

    Object.entries(handlers).forEach(([buttonId, handler]) => {
      const button = document.getElementById(buttonId);
      if (!button) return;
      button.addEventListener("click", async () => {
        const resultPanel = document.getElementById("agent-result");
        resultPanel.dataset.operation = buttonId;
        resultPanel.dataset.pending = "true";
        try {
          const data = await handler();
          log("agent-result", `<pre>${escapeHtml(JSON.stringify(data, null, 2))}</pre>`, true);
          if (data && data.agent_session_id) {
            const conv = document.getElementById("agent-conv-id");
            if (conv) conv.value = data.agent_session_id;
          }
          if (data && data.instance_id) {
            const instance = document.getElementById("agent-instance-id");
            if (instance) instance.value = data.instance_id;
          }
          if (data && data.run_id) {
            const run = document.getElementById("agent-run-id");
            if (run) run.value = data.run_id;
            const runtimeRun = document.getElementById("run-id");
            if (runtimeRun) runtimeRun.value = data.run_id;
            if (typeof runtimeState !== "undefined") runtimeState.runId = data.run_id;
          }
          if (buttonId === "agent-persistent-run" && data && data.run_id) {
            document.getElementById("r32-run-id").value = data.run_id;
          }
          if (buttonId === "agent-management") {
            log("agent-management-view", renderManagement(data), true);
            document.querySelectorAll(".agent-select-instance").forEach((button) => {
              button.addEventListener("click", () => {
                document.getElementById("agent-instance-id").value = button.dataset.instance || "";
              });
            });
            document.querySelectorAll(".agent-select-session").forEach((button) => {
              button.addEventListener("click", () => {
                document.getElementById("agent-conv-id").value = button.dataset.agentSession || "";
              });
            });
            document.querySelectorAll(".agent-select-run").forEach((button) => {
              button.addEventListener("click", () => {
                document.getElementById("agent-conv-id").value = button.dataset.agentSession || "";
                document.getElementById("agent-run-id").value = button.dataset.run || "";
                document.getElementById("r32-run-id").value = button.dataset.run || "";
                document.getElementById("run-id").value = button.dataset.run || "";
                if (typeof runtimeState !== "undefined") runtimeState.runId = button.dataset.run || "";
              });
            });
          }
          if (buttonId === "agent-run" && data && data.run_id) {
            const [conversation, journal] = await Promise.all([
              run(AGENT_OPS.conversation, { agent_session: value("agent-conv-id") }),
              run(AGENT_OPS.runJournal, { run_id: data.run_id }),
            ]);
            log("agent-conversation-view", renderConversation(conversation), true);
            log("agent-timeline-view", renderTimeline(journal), true);
          }
          if (buttonId === "agent-observe") {
            log("agent-observation-view", renderObservation(data), true);
          }
        } catch (error) {
          log("agent-result", String(error && error.message), false);
        } finally {
          resultPanel.dataset.pending = "false";
        }
      });
    });
    return api;
  }

  const api = {
    AGENT_OPS,
    buildRequest,
    definitionParams,
    taskRunParams,
    routeParams,
    renderConversation,
    renderTimeline,
    renderDelegations,
    renderObservation,
    renderManagement,
    terminalBadge,
    escapeHtml,
    callBridge,
    initAgentPanel,
  };

  global.AgentWorkbench = api;
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  }
  if (typeof document !== "undefined") {
    // Defer until the panel markup exists.
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", initAgentPanel);
    } else {
      initAgentPanel();
    }
  }
})(typeof globalThis !== "undefined" ? globalThis : this);
