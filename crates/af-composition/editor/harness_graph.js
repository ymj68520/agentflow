/* User harness documents over the existing canvas.
   The page does not execute a graph. Assembly is a session op. */
(function initHarnessGraph(global) {
  const FORMAT = "agentflow.user-harness.experimental";

  function emptyHarness(id) {
    return {
      format: FORMAT,
      id: id || "empty-harness",
      version: "1.0.0",
      root: "",
      prompt_template: "task={task}\nobs={observation}",
      tool_catalog: [],
      nodes: [],
      edges: [],
    };
  }

  function stepNode(kind, id, extra) {
    const node = { id: id, kind: kind, version: "sim-1" };
    Object.keys(extra || {}).forEach((key) => {
      node[key] = extra[key];
    });
    return node;
  }

  /* Explicit unrolled graph. Nodes are in the document; the backend must not
     replace them with a named template. */
  function reactShapedHarness(id, maxSteps) {
    const steps = Number(maxSteps) || 2;
    if (steps < 1 || steps > 16) {
      return {
        format: FORMAT,
        id: id || "bad",
        version: "1.0.0",
        root: "bad",
        nodes: [{ id: "bad", kind: "while" }],
        edges: [],
      };
    }
    const nodes = [
      { id: "task", kind: "input", name: "task", value_type: "string" },
      stepNode("tool", "limit-stop", {
        component: "h-limit",
        behavior: "fail",
        failure: "agentflow.test.semantic@1/StepBudget",
      }),
    ];
    const edges = [
      { from: "task", from_port: "out", to: "limit-stop", to_port: "in" },
    ];
    for (let step = 1; step <= steps; step += 1) {
      nodes.push(stepNode("model", "model" + step, {
        component: "h-model", behavior: "react_model", prefix: "search",
      }));
      nodes.push(stepNode("parser", "parse" + step, {
        component: "h-parser", behavior: "react_parser",
      }));
      nodes.push(stepNode("tool", "finish" + step, {
        component: "h-stop", behavior: "echo",
      }));
      nodes.push(stepNode("tool", "unknown" + step, {
        component: "h-unknown", behavior: "fail",
        failure: "agentflow.test.semantic@1/BadAction",
      }));
      const toolChild = step === steps ? "limit-stop" : "toolpath" + step;
      nodes.push({
        id: "decide" + step,
        kind: "decision",
        selector: 0,
        cases: [
          { ordinal: 1, child: toolChild },
          { ordinal: 2, child: "finish" + step },
          { ordinal: 3, child: "unknown" + step },
        ],
      });
      nodes.push({
        id: "start" + step,
        kind: "sequence",
        children: ["model" + step, "parse" + step, "decide" + step],
      });
      edges.push({ from: "task", from_port: "out", to: "model" + step, to_port: "in" });
      edges.push({ from: "model" + step, from_port: "out", to: "parse" + step, to_port: "in" });
      edges.push({ from: "parse" + step, from_port: "code", to: "decide" + step, to_port: "selector" });
      edges.push({ from: "model" + step, from_port: "out", to: "finish" + step, to_port: "in" });
      edges.push({ from: "task", from_port: "out", to: "unknown" + step, to_port: "in" });
      if (step < steps) {
        nodes.push(stepNode("tool", "react" + step, {
          component: "h-tool", behavior: "react_tool",
          tool_catalog: ["search", "echo"],
          failure: "agentflow.test.semantic@1/UnknownTool",
        }));
        nodes.push(stepNode("context", "assemble" + step, {
          component: "h-ctx", behavior: "join", prefix: "ctx",
        }));
        nodes.push({
          id: "toolpath" + step,
          kind: "sequence",
          children: ["react" + step, "assemble" + step, "start" + (step + 1)],
        });
        edges.push({ from: "model1", from_port: "out", to: "react" + step, to_port: "in" });
        edges.push({ from: "react" + step, from_port: "out", to: "assemble" + step, to_port: "in" });
        edges.push({ from: "model1", from_port: "out", to: "assemble" + step, to_port: "context" });
        edges.push({ from: "assemble" + step, from_port: "out", to: "model" + (step + 1), to_port: "context" });
      }
    }
    return {
      format: FORMAT,
      id: id || "lookup-loop",
      version: "1.0.0",
      root: "start1",
      lowering: "COMPILE_TIME_BOUNDED_UNROLLING",
      prompt_template: "task={task}\nobs={observation}",
      tool_catalog: ["search", "echo"],
      nodes: nodes,
      edges: edges,
      budgets: { model_calls: 8, tool_calls: 16, invocations: 32 },
    };
  }

  function workflowToHarness(workflow, id) {
    const source = workflow || {};
    // Skill assets lower into their modules: the user-harness format carries
    // only the module library, so every embedded skill contributes its module
    // (same id/version/digest) and the skill contract layer stays behind.
    const skillModules = (source.skills || [])
      .map((skill) => skill.module)
      .filter((module) => module && module.id);
    const modules = [...(source.modules || [])];
    for (const module of skillModules) {
      if (!modules.some((row) => row.id === module.id && row.version === module.version)) {
        modules.push(module);
      }
    }
    return {
      format: FORMAT,
      id: id || source.name || "canvas-harness",
      version: "1.0.0",
      root: source.root || "",
      prompt_template: "task={task}",
      nodes: source.nodes || [],
      edges: source.edges || [],
      components: source.components || [],
      modules: modules,
      budgets: source.budgets || {},
    };
  }

  function traceHits(sourceMap, observedIds) {
    const seen = {};
    (observedIds || []).forEach((id) => { seen[id] = true; });
    return (sourceMap || []).map((row) => ({
      user_node: row.user_node,
      opcode: row.opcode,
      observed: (row.lowered || []).filter((id) => seen[id]),
    })).filter((row) => row.observed.length);
  }

  global.AfHarnessGraph = {
    emptyHarness: emptyHarness,
    reactShapedHarness: reactShapedHarness,
    workflowToHarness: workflowToHarness,
    traceHits: traceHits,
  };
})(typeof window !== "undefined" ? window : globalThis);
