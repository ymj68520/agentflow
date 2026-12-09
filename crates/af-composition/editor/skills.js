/*
 * Reusable-skill workbench primitives (Round26).
 *
 * Pure, DOM-free functions over the agentflow.workflow.experimental document
 * shape. A skill is an authoring-layer capability contract wrapped around
 * exactly one module definition; placing a skill reference places an ordinary
 * module instance node pinning id@version@digest, so occurrences, parameters
 * and isolation keep flowing through the existing module machinery. No
 * business execution and no digest calculation happens in JavaScript: skill
 * contract digests are sealed by the authoritative `skill.seal` session op
 * and module digests by `module.seal`.
 */
"use strict";

const SKILL_FORMAT = "agentflow.skill.experimental";
const SKILL_FORMAT_VERSION = 1;

/* ---------- skill library view ---------- */
function skillLibrary(document) {
  const skills = document.skills || [];
  return skills.map((skill) => ({
    id: skill.id,
    version: skill.version,
    name: skill.name || "",
    description: skill.description || "",
    purpose: skill.purpose || "",
    digest: skill.digest || null,
    moduleDigest: (skill.module && skill.module.digest) || null,
    inputs: ((skill.module && skill.module.inputs) || []).map((port) => ({
      name: port.name,
      value_type: port.value_type,
    })),
    outputs: ((skill.module && skill.module.outputs) || []).map((port) => ({
      name: port.name,
      value_type: port.value_type,
    })),
    params: ((skill.module && skill.module.params) || []).map((param) => ({
      name: param.name,
      value_type: param.value_type,
      default: param.default || null,
    })),
    requirements: skill.requirements || {},
  }));
}

/* Finds the module definition a module instance node pins, searching both
 * the plain module list and the embedded skills' lowered modules. */
function definitionForInstance(document, node) {
  const modules = document.modules || [];
  const plain = modules.find(
    (module) => module.id === node.module && module.version === node.version,
  );
  if (plain) return plain;
  for (const skill of document.skills || []) {
    const module = skill.module || {};
    if (module.id === node.module && module.version === node.version) return module;
  }
  return null;
}

/* The skill asset a module instance node references, when any. */
function skillForInstance(document, node) {
  return (document.skills || []).find(
    (skill) =>
      (skill.module || {}).id === node.module &&
      (skill.module || {}).version === node.version,
  ) || null;
}

/*
 * Builds a reusable skill from a selected subgraph.
 *
 * Reuses the module encapsulation for the entire graph transformation —
 * control closure, boundary ports, crossing-edge rewiring and instance
 * replacement — then wraps the produced module definition in the skill
 * contract and stores it under document.skills. The placed instance stays an
 * ordinary module pin, so nothing about expansion, admission or execution
 * changes.
 */
function buildSkillEncapsulation(document, selectedIds, spec) {
  const built = AfModuleEditor.buildEncapsulation(document, selectedIds, {
    id: spec.id,
    version: spec.version,
    instanceId: spec.instanceId,
  });
  const moduleDefinition = built.moduleDefinition;
  // Declared public parameters: each one gains a module parameter, a body
  // boundary input node and an edge into the first agent/model node whose
  // context port is still free. Fails closed when no context port exists.
  const params = spec.params || [];
  for (const param of params) {
    if (!/^[a-z][a-z0-9-]*$/.test(param.name)) {
      throw new Error(`unsafe skill parameter name ${param.name}`);
    }
    if (moduleDefinition.params.some((row) => row.name === param.name)) {
      throw new Error(`duplicate skill parameter ${param.name}`);
    }
    const usedContext = new Set(
      moduleDefinition.body.edges
        .filter((edge) => edge.to_port === "context")
        .map((edge) => edge.to),
    );
    const target = moduleDefinition.body.nodes.find(
      (node) => ["agent", "model"].includes(node.kind) && !usedContext.has(node.id),
    );
    if (!target) {
      throw new Error("skill parameter requires an agent/model node with a free context port");
    }
    // A module parameter is NOT a declared input port: it shares the body
    // boundary namespace with ports, so it is declared once here and bound
    // per instance through the ordinary module bindings.
    moduleDefinition.params.push({
      name: param.name,
      value_type: "string",
      default: param.default != null && param.default !== "" ? String(param.default) : null,
    });
    moduleDefinition.body.nodes.push({
      id: `in-${param.name}`,
      kind: "input",
      name: param.name,
      value_type: "string",
    });
    moduleDefinition.body.edges.push({
      from: `in-${param.name}`,
      from_port: "out",
      to: target.id,
      to_port: "context",
    });
  }
  const next = cloneDocument(built.document);
  for (const node of next.nodes || []) {
    if (node.id === spec.instanceId && node.kind === "module") node.skill_digest = "";
  }
  // The module definition moves out of the plain module list and into the
  // skill asset; same id/version, same body.
  next.modules = (next.modules || []).filter(
    (module) => !(module.id === spec.id && module.version === spec.version),
  );
  const skill = {
    format: SKILL_FORMAT,
    format_version: SKILL_FORMAT_VERSION,
    id: spec.id,
    version: spec.version,
    name: spec.name || spec.id,
    description: spec.description || `Encapsulated from ${selectedIds.length} node(s).`,
    purpose: spec.purpose || "",
    module: moduleDefinition,
    requirements: {
      models: [],
      tools: [...(moduleDefinition.capabilities || [])],
      capabilities: [...(moduleDefinition.capabilities || [])],
    },
    dependencies: { prompt: [], context: [], memory: [] },
    constraints: {},
    failure_outputs: [],
    origin: { document: null, nodes: [...selectedIds] },
    digest: "",
  };
  next.skills = [...(next.skills || [])];
  if (!next.skills.some((row) => row.id === spec.id && row.version === spec.version)) {
    next.skills.push(skill);
  }
  return { skill, document: next };
}

/// Fills the digests returned by the authoritative `skill.seal` session op:
/// the skill contract digest, the module digest on the definition, and the
/// same module digest on every instance pin.
function attachSealedSkillDigest(document, skillId, version, digest, moduleDigest) {
  const next = cloneDocument(document);
  let module = null;
  for (const skill of next.skills || []) {
    if (skill.id === skillId && skill.version === version) {
      skill.digest = digest;
      if (moduleDigest) skill.module.digest = moduleDigest;
      module = skill.module || null;
    }
  }
  if (module && moduleDigest) {
    for (const node of next.nodes || []) {
      if (node.kind === "module" && node.module === module.id && node.version === module.version) {
        node.digest = moduleDigest;
        node.skill_digest = digest;
      }
    }
  }
  return next;
}

/// Places another reference of an already-embedded skill. The node is an
/// ordinary module instance pinning the skill's module digest; bindings are
/// the skill's public parameters.
function addSkillInstance(document, skillId, instanceId, bindings = {}, version = null) {
  const skill = (document.skills || []).find((row) => row.id === skillId
    && (!version || row.version === version));
  if (!skill) throw new Error(`unknown skill ${skillId}${version ? `@${version}` : ""}`);
  if (document.nodes.some((node) => node.id === instanceId)) {
    throw new Error(`node id ${instanceId} already exists`);
  }
  const module = skill.module || {};
  const node = {
    id: instanceId,
    kind: "module",
    module: module.id || skill.id,
    version: module.version || skill.version,
    digest: module.digest || "",
    skill_digest: skill.digest || "",
    bindings: { ...bindings },
  };
  return {
    node,
    document: {
      ...cloneDocument(document),
      nodes: [...document.nodes, node],
    },
  };
}

/// Skills (and their instances) whose seal is missing or stale. Mirrors the
/// module precheck so validate reports them in one list.
function unsealedSkills(document) {
  const rows = [];
  for (const skill of document.skills || []) {
    if (!skill.digest) {
      rows.push({
        id: skill.id,
        version: skill.version,
        reason: "skill contract digest empty; run skill.seal after the encapsulation",
      });
    }
    const module = skill.module || {};
    for (const node of document.nodes || []) {
      if (node.kind !== "module") continue;
      if (node.module === module.id && node.version === module.version) {
        if ((node.digest || "") !== (module.digest || "")) {
          rows.push({
            id: skill.id,
            version: skill.version,
            reason: `instance ${node.id} pins a stale module digest`,
          });
        }
        if ((node.skill_digest || "") !== (skill.digest || "")) {
          rows.push({
            id: skill.id,
            version: skill.version,
            reason: `instance ${node.id} pins a stale skill contract digest`,
          });
        }
      }
    }
  }
  return rows;
}

/// Groups a finished run's flattened occurrences back to their skill
/// references, using the cached expansion provenance. Observation only: this
/// reads committed evidence and never triggers execution.
function skillOccurrences(document, runRecord) {
  const provenance = (document && document.__provenance__) || { instances: [] };
  const highlights = AfModuleEditor.occurrenceHighlights(runRecord);
  const rows = [];
  for (const skill of document.skills || []) {
    const module = skill.module || {};
    const instances = (provenance.instances || []).filter(
      (instance) => instance.module === module.id && instance.version === module.version,
    );
    if (!instances.length) continue;
    rows.push({
      skill: `${skill.id}@${skill.version}`,
      sealed: !!skill.digest,
      occurrences: instances.map((instance) => ({
        occurrence: instance.instance_id,
        params: instance.bindings || {},
        nodes: Object.keys(highlights)
          .filter((nodeId) => nodeId.startsWith(`${instance.instance_id}__`))
          .map((nodeId) => ({ node: nodeId, state: highlights[nodeId] })),
      })),
    });
  }
  return rows;
}

globalThis.AfSkillEditor = {
  SKILL_FORMAT,
  SKILL_FORMAT_VERSION,
  skillLibrary,
  definitionForInstance,
  skillForInstance,
  buildSkillEncapsulation,
  attachSealedSkillDigest,
  addSkillInstance,
  unsealedSkills,
  skillOccurrences,
};
