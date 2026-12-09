/* Round16 trusted Context/Memory/Interaction workbench. No business execution
 * happens here: every seal, bind, resolution and follow-up is a Session op. */
(function contextMemoryWorkbench(global) {
  "use strict";
  const $ = (id) => document.getElementById(id);
  let lastSnapshot = null;
  let lastProposal = null;
  let followupSeq = 0;

  function write(id, value, ok) {
    const box = $(id);
    if (!box) return;
    const row = document.createElement("p");
    row.textContent = typeof value === "string" ? value : JSON.stringify(value);
    if (ok === false) row.className = "err";
    box.prepend(row);
  }
  async function session(op, params) {
    if (!global.StudioWorkspace || typeof global.StudioWorkspace.session !== "function") {
      throw new Error("Studio session is not connected");
    }
    return global.StudioWorkspace.session(op, params, true);
  }
  function config(text) {
    const rows = {};
    for (const part of String(text || "").split(";")) {
      if (!part) continue;
      const at = part.indexOf("=");
      if (at > 0) rows[part.slice(0, at)] = part.slice(at + 1);
    }
    return rows;
  }
  function configText(rows) {
    return Object.keys(rows).sort().map((key) => `${key}=${rows[key]}`).join(";");
  }
  function applySnapshot(snapshot, acceptedNext) {
    const documentValue = global.AfCanvas.currentDocument();
    const input = documentValue.nodes.find((node) => node.kind === "input"
      && (node.name === "snapshot" || node.name === "snap" || String(node.id).includes("snapshot")));
    if (!input) throw new Error("add a Memory Snapshot input before binding the asset");
    input.default = snapshot.text;
    const identity = snapshot.identity;
    for (const component of documentValue.components || []) {
      if (!["memory_read", "memory_propose"].includes(component.behavior)) continue;
      const rows = config(component.prefix);
      rows.scope = identity.scope;
      rows.identity = identity.identity_digest;
      if (component.behavior === "memory_propose") {
        const numeric = Number(identity.version);
        rows.next_version = Number.isSafeInteger(numeric) ? String(numeric + 1) : `${identity.version}-next`;
      }
      component.prefix = configText(rows);
    }
    global.AfCanvas.applyWorkflow(documentValue);
    global.__studioAssembled = null;
    global.__studioHarness = null;
    global.__studioDocument = null;
    global.__studioHarnessKey = "";
    if (acceptedNext) {
      const idField = $("studio-harness-id");
      const base = idField.value.trim().replace(/-v\d+$/, "");
      idField.value = `${base}-v${identity.version}`;
      const suffix = `${identity.version}-${Date.now()}`;
      global.__studioInstanceName = `memory-agent-${suffix}`;
      global.__studioCollabId = `memory-collab-${suffix}`;
      global.__studioExecutionId = `memory-exec-${suffix}`;
    }
    lastSnapshot = snapshot;
    write("mem-identity", {
      asset: $("mem-asset").value.trim(), identity,
      applied_to_canvas: true, accepted_next: acceptedNext === true,
    }, true);
  }
  async function seal() {
    const snapshot = await session("memory.snapshot.seal", {
      session_id: "studio-session",
      asset: $("mem-asset").value.trim(),
      source: $("mem-source").value.trim(),
      version: $("mem-version").value.trim(),
      scope: $("mem-scope").value.trim(),
      capacity: Number($("mem-capacity").value),
      entries: { [$("mem-key").value]: $("mem-value").value },
    });
    lastSnapshot = snapshot;
    write("mem-identity", snapshot, true);
  }
  async function bindCanvas() {
    const asset = $("mem-asset").value.trim();
    if (!lastSnapshot || lastSnapshot.asset !== asset) {
      lastSnapshot = await session("memory.snapshot.get", { session_id: "studio-session", asset });
    }
    applySnapshot(lastSnapshot, false);
  }
  async function bindProposal() {
    const runId = $("proposal-run").value.trim() || global.__studioRunId || "";
    $("proposal-run").value = runId;
    const proposal = await session("memory.proposal.bind", {
      session_id: "studio-session", run_id: runId,
      node_id: $("proposal-node").value.trim(),
      occurrence: $("proposal-occurrence").value.trim() || null,
    });
    lastProposal = proposal;
    $("proposal-binding-id").value = proposal.binding_id;
    write("proposal-view", proposal, true);
  }
  async function resolveProposal(decision) {
    const bindingId = $("proposal-binding-id").value.trim() || (lastProposal && lastProposal.binding_id);
    const nextVersion = lastProposal && lastProposal.next_version;
    const result = await session("memory.proposal.resolve", {
      session_id: "studio-session", binding_id: bindingId, decision,
      asset: decision === "accept" ? `memory-v${nextVersion}` : null,
    });
    write("proposal-view", result, true);
    if (decision === "accept") {
      $("mem-asset").value = `memory-v${nextVersion}`;
      $("mem-version").value = result.snapshot.identity.version;
      $("mem-value").value = lastProposal ? lastProposal.value : "";
      applySnapshot(result.snapshot, true);
      write("proposal-view", "accepted snapshot applied; assemble/create/join/run the new collaboration", true);
    }
  }
  async function registerInteraction() {
    const request = await session("interaction.register", {
      session_id: "studio-session",
      agent_session_id: $("interaction-agent-session").value.trim(),
      run_id: global.__studioRunId || "",
      node_id: $("interaction-node").value.trim(),
      occurrence: $("interaction-occurrence").value.trim(),
    });
    $("interaction-request-id").value = request.interaction_id;
    write("interaction-view", request, true);
  }
  async function resolveInteraction(decision) {
    const result = await session("interaction.resolve", {
      session_id: "studio-session",
      agent_session_id: $("interaction-agent-session").value.trim(),
      interaction_id: $("interaction-request-id").value.trim(),
      input: { type: "decision", value: decision },
    });
    write("interaction-view", result, true);
  }
  async function cancelInteraction() {
    write("interaction-view", await session("interaction.cancel", {
      session_id: "studio-session",
      agent_session_id: $("interaction-agent-session").value.trim(),
      interaction_id: $("interaction-request-id").value.trim(),
    }), true);
  }
  async function consumeInteraction() {
    followupSeq += 1;
    write("interaction-view", await session("interaction.consume", {
      session_id: "studio-session",
      agent_session_id: $("interaction-agent-session").value.trim(),
      interaction_id: $("interaction-request-id").value.trim(),
      transcript_window: 4,
      new_run_id: `interaction-followup-${followupSeq}`,
    }), true);
  }
  function applyVisibility() {
    const documentValue = global.AfCanvas.currentDocument();
    const ref = $("context-source-ref").value.trim();
    const role = $("context-source-role").value.trim();
    for (const component of documentValue.components || []) {
      if (component.behavior !== "context_source") continue;
      const rows = config(component.prefix);
      rows.ref = ref;
      rows.role = role;
      component.prefix = configText(rows);
    }
    global.AfCanvas.applyWorkflow(documentValue);
    global.__studioReceiverRole = $("context-receiver-role").value.trim();
    global.__studioContextVisibility = $("context-allow-sources").value.split(",")
      .map((value) => value.trim()).filter(Boolean);
    global.__studioAssembled = null;
    write("mem-identity", {
      source_ref: ref, message_role: role,
      receiver: global.__studioReceiverRole,
      allowed_sources: global.__studioContextVisibility,
      backend_enforced: true,
    }, true);
  }
  function on(id, view, action) {
    $(id)?.addEventListener("click", async () => {
      try { await action(); } catch (error) { write(view, `FAIL ${String(error && error.message || error)}`, false); }
    });
  }
  function boot() {
    on("mem-seal", "mem-identity", seal);
    on("mem-bind-canvas", "mem-identity", bindCanvas);
    on("proposal-bind", "proposal-view", bindProposal);
    on("proposal-accept", "proposal-view", () => resolveProposal("accept"));
    on("proposal-reject", "proposal-view", () => resolveProposal("reject"));
    on("interaction-register", "interaction-view", registerInteraction);
    on("interaction-approve", "interaction-view", () => resolveInteraction("approve"));
    on("interaction-reject", "interaction-view", () => resolveInteraction("reject"));
    on("interaction-cancel", "interaction-view", cancelInteraction);
    on("interaction-followup", "interaction-view", consumeInteraction);
    on("context-apply-visibility", "mem-identity", async () => applyVisibility());
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", boot);
  else boot();
})(typeof window !== "undefined" ? window : globalThis);
