/* Round29 durable run-store view: read-only observation of the experimental
 * local durable store. Every call below is an observation (run.durable /
 * run.durable.facts / run.durable.view) except the explicit enable button,
 * which only flips future runs of this session onto the sandbox. There is no
 * restore button anywhere: cross-process execution restore stays BLOCKED, and
 * re-running a workflow is never presented as restoring an old run. */
(function () {
  "use strict";

  function el(id) {
    return document.getElementById(id);
  }

  function esc(text) {
    return String(text == null ? "" : text)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function renderStatus(status, source) {
    const blocks = (status.blocks || [])
      .map((block) => `<div class="err">[阻断 ${esc(block.code)}] ${esc(block.detail)}</div>`)
      .join("");
    const resources = Object.entries(status.resource_counts || {})
      .map(([kind, count]) => `${esc(kind)}×${count}`)
      .join(" · ");
    const authoritative = status.recoverable_semantic_replay
      ? `<span class="ok">AUTHORITATIVE_R31_RECOVERABLE（前置持久提交 · 完整可逆事实）</span>`
      : status.authoritative
      ? `<span class="ok">AUTHORITATIVE_R30（历史只读事实，不可升级为 R31）</span>`
      : `<span class="err">REFERENCE_ONLY（Round29 摘要历史，不可作为恢复输入）</span>`;
    return `
      <div class="durable-status">
        <p>来源：<b>${esc(source)}</b> · 作用域 <code>${esc(status.scope)}</code> · 提交权威 <code>${esc(status.commit_authority || "UNKNOWN")}</code></p>
        <p>事实格式：<b>${authoritative}</b>（format=<code>${esc(status.format)}</code>）</p>
        <p>Store 身份 <code>${esc(status.store_identity)}</code> · 所有者
           <code>${esc(status.owner_identity)}</code> · 权威已核验
           <b>${status.authority_verified ? "是" : "否"}</b> · 绑定已核验
           <b>${status.binding_verified ? "是" : "否"}</b></p>
        <p>提交版本 generation=<b>${esc(status.generation)}</b> ·
           state_revision=<b>${esc(status.state_revision)}</b> ·
           事实 ${esc(status.fact_count)} 条 ·
           事务索引 ${esc(status.indexed_transactions)} 条</p>
        <p>Journal 游标 <b>${esc(status.journal_cursor)}</b> ·
           已镜像 Turn <b>${esc(status.mirrored_turns)}</b> ·
           Checkpoint 绑定 ${esc(status.checkpoint_bindings)} ·
           Effect 事实 ${esc(status.effect_count)} 条</p>
        <p>授权消费：${resources || "（无）"} · 已结算单位
           <b>${esc(status.settled_units)}</b> ·
           账本成熟度 <code>${esc(status.persistent_resource_ledger)}</code></p>
        <p>跨进程恢复执行：<b class="err">${esc(status.cross_process_execution_restore)}</b>
           ——查看历史只读，不提供恢复按钮。</p>
        ${blocks}
      </div>`;
  }

  function renderBlocks(payload) {
    const rows = [];
    if (payload.commit_blocked) {
      const cbs = payload.commit_blocked_status;
      const extra = cbs
        ? `（内存 Turn=${esc(cbs.committed_turns_in_memory)} · 磁盘 Turn=${esc(cbs.disk_committed_turns)} · 磁盘超前=${cbs.disk_ahead_of_memory ? "是" : "否"} · 活动 Lease=${cbs.has_active_leases ? "是" : "否"} · 已回收=${esc(cbs.reclaimed_count)}）`
        : "";
      rows.push(
        `<div class="err">[CommitBlocked] ${esc(payload.commit_blocked.code)}：${esc(
          payload.commit_blocked.detail,
        )}${extra}——Run 保留身份与已接受历史，拒绝继续推进。</div>`,
      );
    }
    if (payload.durable_block) {
      rows.push(
        `<div class="err">[CheckpointMirrorRefused] ${esc(payload.durable_block.code)}：${esc(
          payload.durable_block.detail,
        )}</div>`,
      );
    }
    return rows.join("");
  }

  function renderFacts(facts) {
    if (!facts || !facts.length) {
      return "<p class='muted'>该 Store 尚无事实记录。</p>";
    }
    const rows = facts
      .map((fact) => {
        const kind = String(fact.fact_kind || "").replace(/^r(?:29|30|31)\./, "");
        const short = String(fact.material || "");
        const material =
          short.length > 140 ? `${short.slice(0, 140)}…` : short;
        const full =
          fact.fact_kind === "r31.turn" ||
          fact.fact_kind === "r31.run_history" ||
          fact.fact_kind === "r31.checkpoint" ||
          fact.fact_kind === "r31.effect_dispatch" ||
          fact.fact_kind === "r31.effect_receipt" ||
          fact.fact_kind === "r30.turn" ||
          fact.fact_kind === "r30.effect_dispatch" ||
          fact.fact_kind === "r30.effect_receipt";
        return `<div class="timeline-row"><span class="timeline-type-label">seq ${esc(
          fact.stream_seq,
        )}</span><span class="timeline-content"><b>${esc(kind)}</b>${
          full ? " <span class='ok'>完整事实</span>" : ""
        } <code>${esc(
          fact.identity,
        )}</code><br><small>${esc(material)}</small>${
          fact.record_digest_hex
            ? `<br><small>digest ${esc(fact.record_digest_hex)}</small>`
            : ""
        }</span></div>`;
      })
      .join("");
    return `<div class="timeline-rows">${rows}</div>`;
  }

  async function call(op, params) {
    if (typeof runtimeCall !== "function") {
      throw new Error("bridge runtime 不可用");
    }
    // Every panel action runs inside the runtime panel's current session;
    // observation stays read-only and the reopen path never needs the run
    // to live in this session.
    return runtimeCall(op, { session_id: runtimeState.sessionId, ...params });
  }

  async function enable() {
    const box = el("durable-status");
    try {
      const result = await call("run.durable.enable", {});
      box.innerHTML = `<p class="ok">✓ 持久化已启用：sandbox <code>${esc(
        result.root,
      )}</code>；仅作用于本会话后续 Run。恢复执行保持 BLOCKED。</p>`;
    } catch (error) {
      box.innerHTML = `<div class="err">启用失败：${esc(error.message)}</div>`;
    }
  }

  function runId() {
    const value = (el("durable-run-id") && el("durable-run-id").value.trim()) || "";
    if (!value) throw new Error("请先填写 run_id");
    return value;
  }

  async function status() {
    const box = el("durable-status");
    try {
      const result = await call("run.durable", { run_id: runId() });
      box.innerHTML =
        renderBlocks(result) +
        renderStatus(result.status, result.source) +
        "<p class='muted'>只读观察完成：未触发 Commit、Worker、MCP 或 Provider。</p>";
    } catch (error) {
      box.innerHTML = `<div class="err">读取失败：${esc(error.message)}</div>`;
    }
  }

  async function facts() {
    const box = el("durable-status");
    try {
      const result = await call("run.durable.facts", { run_id: runId() });
      box.innerHTML = `<p>事实 ${result.facts.length} 条（只读）：</p>${renderFacts(
        result.facts,
      )}`;
    } catch (error) {
      box.innerHTML = `<div class="err">读取失败：${esc(error.message)}</div>`;
    }
  }

  async function reopen() {
    const box = el("durable-status");
    try {
      const result = await call("run.durable.view", { run_id: runId() });
      const binding = result.binding || {};
      box.innerHTML = `
        <p class="ok">✓ 只读重开成功（protected bootstrap；零业务执行、零新提交）。</p>
        <p>绑定：workflow <code>${esc(binding.workflow)}</code> · PlanCore
           <code>${esc(String(binding.plan_digest_hex || "").slice(0, 16))}…</code> ·
           IR <code>${esc(String(binding.ir_digest_hex || "").slice(0, 16))}…</code> ·
           Reducer <code>${esc(binding.reducer_revision)}</code></p>
        ${renderStatus(result.status, result.source)}
        <p>事实 ${result.facts.length} 条：</p>
        ${renderFacts(result.facts)}
        <p class="err">运行恢复 = BLOCKED（只读历史视图，不可继续执行业务）。</p>`;
    } catch (error) {
      box.innerHTML = `<div class="err">重开失败：${esc(error.message)}</div>`;
    }
  }

  async function replay() {
    const box = el("durable-status");
    try {
      const result = await call("run.durable.replay", { run_id: runId() });
      const cps = (result.checkpoints_checked || [])
        .map(
          (cp) =>
            `<li>Turn ${esc(cp.checkpoint_turn_no)} (cursor=${esc(cp.checkpoint_cursor)}, tail=${esc(cp.tail_turns_replayed)}): ${
              cp.matches_full_replay ? "<span class='ok'>一致</span>" : "<span class='err'>不一致</span>"
            }</li>`,
        )
        .join("");
      box.innerHTML = `
        <div class="durable-replay">
          <p class="ok">✓ 只读语义 Replay 验证通过（授权 <code>${esc(result.grant_id)}</code> · 格式 <code>${esc(result.format)}</code>）。</p>
          <p>workflow <code>${esc(result.workflow)}</code> · 重放 Turn <b>${esc(result.turns_replayed)}</b>（调度 Turn ${esc(result.scheduling_turns_replayed)}）· 核验 Decision ${esc(result.decisions_verified)} 条 · 终态 <b>${esc(result.workflow_outcome || "running")}</b></p>
          <p>最终投影 <code>${esc(String(result.final_projection_hex || "").slice(0, 24))}…</code> · Handler 调用 <b>${esc(result.handler_calls)}</b> · Provider <b>${esc(result.provider_calls)}</b> · MCP <b>${esc(result.mcp_calls)}</b></p>
          <p>Checkpoint+Tail 校验（${(result.checkpoints_checked || []).length} 个）：</p>
          <ul>${cps || "<li>无 Checkpoint</li>"}</ul>
          <p class="err">跨进程恢复执行 = <b>${esc(result.cross_process_execution_restore)}</b> · 注册为可推进 Run = <b>${result.registered_as_advanceable_run ? "是" : "否"}</b>（只读重建结果不可推进）。</p>
        </div>`;
    } catch (error) {
      box.innerHTML = `<div class="err">只读 Replay 拒绝：${esc(error.message)}</div>`;
    }
  }

  function ready() {
    const enableButton = el("durable-enable");
    if (!enableButton) return;
    enableButton.addEventListener("click", () => void enable());
    el("durable-status-btn").addEventListener("click", () => void status());
    el("durable-facts").addEventListener("click", () => void facts());
    el("durable-reopen").addEventListener("click", () => void reopen());
    const replayButton = el("durable-replay");
    if (replayButton) {
      replayButton.addEventListener("click", () => void replay());
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", ready);
  } else {
    ready();
  }
})();
