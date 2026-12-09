/* Round33 persistent Run recovery workbench.
 * The host alone holds execution grants and Child::wait exit receipts. Browser
 * input cannot supply PID, exit status, capabilities or internal JSON. */
(function () {
  "use strict";
  const state = { trustedExit: false, recovered: false };
  const el = (id) => document.getElementById(id);
  const esc = (value) => String(value == null ? "" : value)
    .replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;").replace(/'/g, "&#39;");
  const runId = () => {
    const value = el("r32-run-id").value.trim();
    if (!value) throw new Error("run_id 不能为空");
    return value;
  };
  async function call(op, params) {
    if (typeof runtimeCall !== "function") throw new Error("bridge runtime 不可用");
    return runtimeCall(op, { session_id: runtimeState.sessionId, ...params });
  }
  function render(payload, note) {
    const owners = (payload.owners || []).map((owner) => `<li>
      <code>${esc(owner.owner_id)}</code> · generation=${esc(owner.owner_generation)} ·
      ${esc(owner.phase)} · baseTurn=${esc(owner.base_turn_no)} ·
      oldExit=${owner.old_exit_code == null ? "未记录" : esc(owner.old_exit_code)}</li>`).join("");
    const unknown = (payload.unknown_effects || []).map((effect) => `<li class="err">
      ${esc(effect.occurrence)} / attempt ${esc(effect.attempt)} · Command
      <code>${esc(effect.command_id_hex)}</code> · ${esc(effect.recovery)}</li>`).join("");
    const counts = payload.effect_fact_counts || {};
    el("r32-recovery-status").innerHTML = `
      ${note ? `<p>${note}</p>` : ""}
      <p>当前 Owner <code>${esc(payload.owner)}</code> · generation=<b>${esc(payload.owner_generation)}</b> ·
        Epoch=<b>${esc(payload.epoch)}</b> · released=<b>${payload.owner_released ? "是" : "否"}</b> ·
        Turn=${esc(payload.turns)} · terminal=${esc(payload.terminal || "nonterminal")} · disk generation=${esc(payload.disk_generation)}</p>
      <p>依赖闭包 <code>${esc(payload.execution_closure_digest)}</code> ·
        Occupancy=${esc(counts.occupancy)} · Dispatch=${esc(counts.dispatch)} · Receipt=${esc(counts.receipt)} ·
        NotSent=${esc(counts.not_sent)} · Released=${esc(counts.release)}</p>
      <p>Owner/Fence 历史：</p><ul>${owners || "<li>无</li>"}</ul>
      <p>Unknown Effect（禁止自动重试）：</p><ul>${unknown || "<li>无</li>"}</ul>
      <p class="muted">ExecutionEpoch 不随接管递增：${esc(payload.execution_epoch_migration)}。
        接管计数使用既有 RunOwnerGeneration + JournalWriterFence。</p>`;
  }
  function resetExecution() {
    state.trustedExit = false;
    state.recovered = false;
    el("r32-takeover-btn").disabled = true;
    el("r32-advance-btn").disabled = true;
  }
  async function status() {
    resetExecution();
    el("r32-grant-btn").disabled = true;
    try {
      const result = await call("run.r32.status", { run_id: runId() });
      render(result, "只读可恢复性检查完成；尚未接管。只有最新 Owner 已释放时才可检查宿主退出证明。");
      el("r32-grant-btn").disabled = result.owner_released !== true;
    } catch (error) {
      el("r32-recovery-status").innerHTML = `<div class="err">只读检查拒绝：${esc(error.message)}</div>`;
    }
  }
  async function trustedExit() {
    resetExecution();
    try {
      const result = await call("run.r32.grant", { run_id: runId() });
      state.trustedExit = result.trusted_exit_receipt === true;
      el("r32-takeover-btn").disabled = !state.trustedExit;
      el("r32-advance-btn").disabled = true;
      el("r32-recovery-status").innerHTML = state.trustedExit
        ? '<p class="ok">宿主持有与最新 OwnerRelease 绑定的真实退出回执；可以请求持久接管。</p>'
        : '<p class="err">没有可信退出证明；保持只读，禁止接管。</p>';
    } catch (error) {
      el("r32-recovery-status").innerHTML = `<div class="err">退出证明检查拒绝：${esc(error.message)}</div>`;
    }
  }
  async function takeover() {
    if (!state.trustedExit) return;
    try {
      const result = await call("run.r32.takeover", { run_id: runId() });
      state.recovered = result.recovery_blocked !== true;
      if (result.restored_run_id) {
        el("agent-run-id").value = result.restored_run_id;
        el("run-id").value = result.restored_run_id;
        if (typeof runtimeState !== "undefined") runtimeState.runId = result.restored_run_id;
      }
      render(result, result.recovery_blocked
        ? "<span class='err'>接管事实已建立，但 Unknown Effect 保持 RecoveryBlocked；继续执行禁用。</span>"
        : "<span class='ok'>持久接管成功；现在可继续同一 Run。</span>");
      el("r32-advance-btn").disabled = !state.recovered;
      el("r32-takeover-btn").disabled = true;
      state.trustedExit = false;
    } catch (error) {
      el("r32-advance-btn").disabled = true;
      el("r32-recovery-status").innerHTML = `<div class="err">接管拒绝：${esc(error.message)}</div>`;
    }
  }
  async function advance() {
    if (!state.recovered) return;
    try {
      const result = await call("run.advance", { run_id: runId(), max_turns: 32 });
      el("r32-recovery-status").innerHTML = `<p class="ok">同一 Run 的有界推进返回：${esc(result.terminal || result.status)} ·
        本次驱动 Turn=${esc(result.turns_driven)}。不是重新运行项目。</p>
        <p>再次执行只读检查可核对后续 Owner、Outbox 和 Replay。</p>`;
      el("r32-advance-btn").disabled = Boolean(result.terminal);
    } catch (error) {
      el("r32-advance-btn").disabled = true;
      el("r32-recovery-status").innerHTML = `<div class="err">继续执行拒绝：${esc(error.message)}</div>`;
    }
  }
  async function close() {
    try {
      const result = await call("run.r32.close", { run_id: runId() });
      render(result, "当前 Run 的 Owner 已正常关闭；其他 Run 与全局 Worker 未关闭。宿主实际退出后才可接管。");
      resetExecution();
      el("r32-grant-btn").disabled = true;
    } catch (error) {
      el("r32-recovery-status").innerHTML = `<div class="err">关闭拒绝：${esc(error.message)}</div>`;
    }
  }
  function ready() {
    if (!el("r32-status-btn")) return;
    el("r32-status-btn").addEventListener("click", () => void status());
    el("r32-grant-btn").addEventListener("click", () => void trustedExit());
    el("r32-takeover-btn").addEventListener("click", () => void takeover());
    el("r32-advance-btn").addEventListener("click", () => void advance());
    el("r32-close-btn").addEventListener("click", () => void close());
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", ready);
  else ready();
})();
