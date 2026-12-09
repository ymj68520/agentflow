//! Experimental composition commands.
//!
//! `catalog`, `harness`, `validate`, `compile`, `run` and `replay-demo` read
//! an `agentflow.workflow.experimental` file. `runs` additionally demonstrates
//! the in-process run repository (admission, lifecycle, instance/attempt
//! queries, journal pagination and handler-free recorded replay). The replay
//! semantics are explicitly split:
//!
//! * `run` creates and executes a business run;
//! * `replay-demo` creates a fresh test run and then verifies its own journal
//!   replay (demonstration only — handlers do run once during the business
//!   execution, never during replay);
//! * `replay-existing` consumes an exported replay bundle in a fresh process
//!   and verifies it with zero handler invocations — it never creates a run,
//!   dispatches a command or issues a permit;
//! * `bundle` executes a run and writes the full read-only replay bundle;
//! * `record` reads a controlled read-only summary record.
//!
//! This is not a frozen wire CLI and not a production executor.

use af_composition::{
    AuthoringProject, CompileWorld, JournalCursor, ModuleLibrary, RunRepository, WorkflowDocument,
    catalog_document, diagnose, harness_catalog_document, inspect_document, module_to_json,
    observe_budget, parse_module, verify_bundle,
};
use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::process::ExitCode;

struct Options {
    inputs: BTreeMap<String, String>,
    run_id: Option<String>,
    export: Option<String>,
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(command) = args.next() else {
        eprintln!(
            "usage: af-compose <catalog|harness|validate|compile|run|runs|replay-demo|replay-existing|bundle|record|module|orchestration|harness-template|registry|project> [file] [--input name=value] [--id run-id] [--export file]"
        );
        return ExitCode::from(2);
    };
    match command.as_str() {
        "catalog" => {
            println!("{}", catalog_document());
            ExitCode::SUCCESS
        }
        "harness" => {
            println!("{}", harness_catalog_document());
            ExitCode::SUCCESS
        }
        "validate" => file_command(&mut args, validate_file),
        "compile" | "inspect" => file_command(&mut args, inspect_file),
        "run" => managed_file_command(&mut args, run_file),
        "runs" => managed_file_command(&mut args, runs_file),
        "replay-demo" => managed_file_command(&mut args, replay_demo_file),
        "replay-existing" => bundle_command(&mut args),
        "bundle" => managed_file_command(&mut args, bundle_file),
        "record" => record_command(&mut args),
        "module" => module_command(&mut args),
        "orchestration" => orchestration_command(&mut args),
        "harness-template" => harness_template_command(&mut args),
        "registry" => file_command(&mut args, registry_file),
        "project" => project_command(&mut args),
        other => {
            eprintln!("unknown command {other}");
            ExitCode::from(2)
        }
    }
}

fn file_command(
    args: &mut impl Iterator<Item = String>,
    command: fn(&str, &BTreeMap<String, String>) -> Result<String, String>,
) -> ExitCode {
    let Some(path) = args.next() else {
        eprintln!("missing workflow file");
        return ExitCode::from(2);
    };
    let options = match parse_options(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    match command(&path, &options.inputs) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

fn managed_file_command(
    args: &mut impl Iterator<Item = String>,
    command: fn(&str, &Options) -> Result<String, String>,
) -> ExitCode {
    let Some(path) = args.next() else {
        eprintln!("missing workflow file");
        return ExitCode::from(2);
    };
    let options = match parse_options(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    match command(&path, &options) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

fn parse_options(args: &mut impl Iterator<Item = String>) -> Result<Options, String> {
    let mut inputs = BTreeMap::new();
    let mut run_id = None;
    let mut export = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--input" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value after --input".to_owned())?;
                let (name, value) = value
                    .split_once('=')
                    .ok_or_else(|| format!("input {value} must be name=value"))?;
                inputs.insert(name.to_owned(), value.to_owned());
            }
            "--id" => {
                run_id = Some(
                    args.next()
                        .ok_or_else(|| "missing value after --id".to_owned())?,
                );
            }
            "--export" => {
                export = Some(
                    args.next()
                        .ok_or_else(|| "missing path after --export".to_owned())?,
                );
            }
            other => return Err(format!("unexpected argument {other}")),
        }
    }
    Ok(Options {
        inputs,
        run_id,
        export,
    })
}

fn registry_file(path: &str, _inputs: &BTreeMap<String, String>) -> Result<String, String> {
    let document = load(path)?;
    let registry = af_composition::ComponentRegistry::from_document(&document)
        .map_err(|error| error.to_string())?;
    let snapshot = registry
        .snapshot(&document)
        .map_err(|error| error.to_string())?;
    let mut text = format!(
        "schema=component-registry-v1\nregistry_digest={}\ndefinitions={}\nbindings={}",
        snapshot.registry_digest,
        registry.len(),
        snapshot.bindings.len()
    );
    for binding in &snapshot.bindings {
        writeln!(
            text,
            "\nbinding\t{}\t{}@{}\t{}\t{}\timpl={}",
            binding.node_id,
            binding.component_id,
            binding.version,
            binding.role,
            binding.contract_pin,
            binding.implementation_digest
        )
        .expect("write");
    }
    Ok(text)
}

fn validate_file(path: &str, _inputs: &BTreeMap<String, String>) -> Result<String, String> {
    let document = load(path)?;
    document
        .composition
        .validate()
        .map_err(|error| error.to_string())?;
    let diagnostics = diagnose(&document.composition);
    if diagnostics.is_empty() {
        Ok(format!(
            "format=agentflow.workflow.experimental\nvalidated=true\nname={}",
            document.composition.name
        ))
    } else {
        Err(diagnostics
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

fn inspect_file(path: &str, _inputs: &BTreeMap<String, String>) -> Result<String, String> {
    let document = load(path)?;
    let world = CompileWorld::load().map_err(|error| error.to_string())?;
    let admission = inspect_document(&world, &document).map_err(|error| error.to_string())?;
    Ok(format!(
        "format=agentflow.workflow.experimental\ncompiled=true\npublish_gate_closed=true\nplan_digest={}\nir_digest={}\nlock_graph={}\nreducer_revision={}\nsemantics_version={}\ncomponents={}\nresolution={}",
        admission.plan_digest_hex(),
        admission.ir_digest_hex(),
        admission.lock_graph_digest_hex(),
        admission.reducer_revision(),
        admission.semantics_version(),
        admission.component_contract_pins().join(","),
        admission.resolution_snapshot(),
    ))
}

fn run_file(path: &str, options: &Options) -> Result<String, String> {
    let document = load(path)?;
    let world = CompileWorld::load().map_err(|error| error.to_string())?;
    // Route through the repository so the run has a managed identity and can
    // produce a read-only evidence export without a second execution path.
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(&document, &options.inputs, options.run_id.as_deref())
        .map_err(|error| error.to_string())?;
    let report = repo
        .report(&handle.run_id)
        .map_err(|error| error.to_string())?;
    let mut text = render_run(report);
    if let Some(export) = &options.export {
        let record = repo
            .export_run_record(&handle.run_id)
            .map_err(|error| error.to_string())?;
        fs::write(export, record).map_err(|error| format!("cannot write {export}: {error}"))?;
        writeln!(text, "\nexport={export}").expect("write");
        text.push_str("export_scope=in_process_read_only_evidence");
    }
    Ok(text)
}

fn runs_file(path: &str, options: &Options) -> Result<String, String> {
    let document = load(path)?;
    let world = CompileWorld::load().map_err(|error| error.to_string())?;
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(&document, &options.inputs, options.run_id.as_deref())
        .map_err(|error| error.to_string())?;
    let run_id = handle.run_id.clone();
    let report = repo.report(&run_id).map_err(|error| error.to_string())?;
    let instances = repo.instances(&run_id).map_err(|error| error.to_string())?;
    let attempts = repo.attempts(&run_id).map_err(|error| error.to_string())?;
    let page = repo
        .journal_page(
            &run_id,
            JournalCursor {
                after_seq: 0,
                max_items: 12,
            },
        )
        .map_err(|error| error.to_string())?;
    let journal_page = page
        .events
        .iter()
        .map(|event| format!("{}:{}", event.seq, event.event_type))
        .collect::<Vec<_>>()
        .join(",");
    let replay = repo
        .replay_recorded(&run_id)
        .map_err(|error| error.to_string())?;
    let snapshot = repo
        .admission_snapshot(&run_id)
        .map_err(|error| error.to_string())?;
    let budget = observe_budget(snapshot.max_task_attempts, report, &instances);
    let violations = budget.violations(&instances, &attempts).join(",");
    let mut text = render_run(report);
    write!(
        text,
        "\nrun_id={}\nrun_status=terminal\ninstances={}\nattempts={}\njournal_head={}\njournal_page={}\nreplay_source=recorded_journal\nreplay_handler_calls=0\nreplay_matches={}\nmodel_calls={}\ntool_calls={}\nloop_iterations={}\nretry_attempts={}\nbudget_max_task_attempts={}\nbudget_violations={}",
        run_id,
        instances.len(),
        attempts.len(),
        page.head_seq,
        journal_page,
        replay.matches,
        budget.model_calls,
        budget.tool_calls,
        budget.loop_iterations,
        budget.retry_attempts,
        budget.max_task_attempts,
        if violations.is_empty() { "none" } else { &violations },
    )
    .expect("write");
    if let Some(export) = &options.export {
        let record = repo
            .export_run_record(&run_id)
            .map_err(|error| error.to_string())?;
        fs::write(export, record).map_err(|error| format!("cannot write {export}: {error}"))?;
        writeln!(text, "\nexport={export}").expect("write");
        text.push_str("export_scope=in_process_read_only_evidence");
    }
    Ok(text)
}

fn replay_demo_file(path: &str, options: &Options) -> Result<String, String> {
    let document = load(path)?;
    let world = CompileWorld::load().map_err(|error| error.to_string())?;
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(&document, &options.inputs, options.run_id.as_deref())
        .map_err(|error| error.to_string())?;
    let report = repo
        .report(&handle.run_id)
        .map_err(|error| error.to_string())?;
    // Recorded replay re-interprets the committed journal. It takes no handler,
    // so components are not invoked a second time. The business run above did
    // invoke the simulator once per call, which is why this is a *demo*.
    let replay = repo
        .replay_recorded(&handle.run_id)
        .map_err(|error| error.to_string())?;
    if !replay.matches {
        return Err(format!(
            "replay_diverged={}",
            replay.error.unwrap_or_else(|| "unknown".to_owned())
        ));
    }
    Ok(format!(
        "{}\nreplay_demo=fresh_run_then_full_journal\nreplay_scope=in_process_store_model\nreplay_source=recorded_journal\nreplay_handler_calls=0\nlive_projection={}\nreplay_projection={}",
        render_run(report),
        replay.live_projection_hex,
        replay.replay_projection_hex,
    ))
}

fn bundle_file(path: &str, options: &Options) -> Result<String, String> {
    let Some(export) = &options.export else {
        return Err("bundle requires --export <bundle-path>".to_owned());
    };
    let document = load(path)?;
    let world = CompileWorld::load().map_err(|error| error.to_string())?;
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(&document, &options.inputs, options.run_id.as_deref())
        .map_err(|error| error.to_string())?;
    let bundle = repo
        .export_replay_bundle(&handle.run_id)
        .map_err(|error| error.to_string())?;
    fs::write(export, &bundle).map_err(|error| format!("cannot write {export}: {error}"))?;
    // Verify the written artifact in the same process so a broken bundle
    // cannot be reported as exported.
    let world = CompileWorld::load().map_err(|error| error.to_string())?;
    let verification = verify_bundle(&world, &bundle).map_err(|error| error.to_string())?;
    let mut text = render_run(
        repo.report(&handle.run_id)
            .map_err(|error| error.to_string())?,
    );
    writeln!(text, "\nbundle={export}").expect("write");
    text.push_str("bundle_scope=in_process_read_only_replay_bundle\n");
    for (name, ok) in &verification.checks {
        let _ = writeln!(text, "bundle_check\t{name}\t{ok}");
    }
    write!(
        text,
        "verification={}\nbundle_events={}\nbundle_handler_calls={}\ncross_process_restore=false\nsemantic_replay={}",
        if verification.all_checks_pass() {
            "verified"
        } else {
            "failed"
        },
        verification.events,
        verification.handler_calls,
        af_composition::bundle::SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED
    )
    .expect("write");
    Ok(text)
}

fn bundle_command(args: &mut impl Iterator<Item = String>) -> ExitCode {
    let Some(path) = args.next() else {
        eprintln!("missing replay bundle file");
        return ExitCode::from(2);
    };
    if args.next().is_some() {
        eprintln!("replay-existing takes only a bundle path");
        return ExitCode::from(2);
    }
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("cannot read {path}: {error}");
            return ExitCode::from(1);
        }
    };
    let world = match CompileWorld::load() {
        Ok(world) => world,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    match verify_bundle(&world, &text) {
        Ok(verification) => {
            println!("format=agentflow.replay-bundle.experimental");
            println!("run_id={}", verification.run_id);
            println!("events={}", verification.events);
            println!("handler_calls={}", verification.handler_calls);
            for (name, ok) in &verification.checks {
                println!("check\t{name}\t{ok}");
            }
            println!(
                "verification={}",
                if verification.all_checks_pass() {
                    "verified"
                } else {
                    "failed"
                }
            );
            println!("cross_process_restore=false");
            println!(
                "semantic_replay={}",
                af_composition::bundle::SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED
            );
            println!("note=read_only_bundle_no_store_restored_no_execution");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

fn record_command(args: &mut impl Iterator<Item = String>) -> ExitCode {
    let Some(path) = args.next() else {
        eprintln!("missing run-record file");
        return ExitCode::from(2);
    };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("cannot read {path}: {error}");
            return ExitCode::from(1);
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("run-record json rejected: {error}");
            return ExitCode::from(1);
        }
    };
    if value["format"] != af_composition::RUN_RECORD_FORMAT {
        eprintln!(
            "run-record format rejected: expected {}",
            af_composition::RUN_RECORD_FORMAT
        );
        return ExitCode::from(1);
    }
    if value["cross_process_restore"] != serde_json::json!(false) {
        eprintln!("run-record must not claim cross-process restore");
        return ExitCode::from(1);
    }
    let count = |key: &str| value[key].as_array().map_or(0, Vec::len);
    println!(
        "format={}\nscope={}\ncross_process_restore=false\nrun_id={}\nworkflow={}\nstatus={}\nterminal={}\njournal_events={}\ninstances={}\nattempts={}\ninvocations={}\nrelease={}\nnote=read_only_evidence_no_store_restored_no_execution",
        value["format"].as_str().unwrap_or("none"),
        value["scope"].as_str().unwrap_or("none"),
        value["run_id"].as_str().unwrap_or("none"),
        value["workflow"].as_str().unwrap_or("none"),
        value["status"].as_str().unwrap_or("none"),
        value["terminal"].as_str().unwrap_or("none"),
        count("journal"),
        count("instances"),
        count("attempts"),
        count("invocations"),
        value["release"].as_str().unwrap_or("none"),
    );
    ExitCode::SUCCESS
}

fn render_run(report: &af_composition::RunReport) -> String {
    let outputs = report
        .outputs
        .iter()
        .map(|output| format!("{}={}", output.node_id, output.value))
        .collect::<Vec<_>>()
        .join(",");
    let journal = if report.journal_events.is_empty() {
        "none".to_owned()
    } else {
        report.journal_events.join(",")
    };
    format!(
        "format=agentflow.workflow.experimental\nrun_id={}\nplan_digest={}\nir_digest={}\nreducer_revision={}\npublish_gate_closed={}\nbinding_verified={}\nterminal={}\njournal={}\noutputs={}\nhandler_calls={}\nrecovery_matches={}\nreplay_projection={}\ntail_scope={}",
        report.run_id,
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.ir_digest_hex,
        report.reducer_revision,
        report.publish_gate_closed,
        report.binding_verified,
        report.workflow_outcome.as_deref().unwrap_or("none"),
        journal,
        if outputs.is_empty() { "none" } else { &outputs },
        report.invocations.len(),
        report.recovery_matches,
        report.replay_projection_hex,
        report.tail_scope,
    )
}

fn load(path: &str) -> Result<WorkflowDocument, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("cannot read {path}: {error}"))?;
    WorkflowDocument::parse(&text).map_err(|error| error.to_string())
}

/// Authoring project commands: create, check references and take snapshots.
fn project_command(args: &mut impl Iterator<Item = String>) -> ExitCode {
    let Some(subcommand) = args.next() else {
        eprintln!("usage: af-compose project <create|check|snapshot> <root> [name|version]");
        return ExitCode::from(2);
    };
    let result: Result<String, String> = match subcommand.as_str() {
        "create" => {
            let Some(root) = args.next() else {
                eprintln!("missing project root");
                return ExitCode::from(2);
            };
            let Some(name) = args.next() else {
                eprintln!("missing project name");
                return ExitCode::from(2);
            };
            AuthoringProject::create(std::path::Path::new(&root), &name)
                .map(|project| {
                    format!(
                        "format={}\nproject={}\nroot={}",
                        af_composition::PROJECT_FORMAT,
                        project.manifest().name,
                        root
                    )
                })
                .map_err(|error| error.to_string())
        }
        "check" => {
            let Some(root) = args.next() else {
                eprintln!("missing project root");
                return ExitCode::from(2);
            };
            AuthoringProject::open(std::path::Path::new(&root))
                .and_then(|project| {
                    let report = project.check_references()?;
                    Ok(format!(
                        "project={}\nworkflows={}\nmodules={}\norchestrations={}\nreference_checks=passed",
                        project.manifest().name,
                        report.workflow_checks.len(),
                        report.module_count,
                        report.orchestration_count
                    ))
                })
                .map_err(|error| error.to_string())
        }
        "snapshot" => {
            let Some(root) = args.next() else {
                eprintln!("missing project root");
                return ExitCode::from(2);
            };
            let Some(version) = args.next() else {
                eprintln!("missing snapshot version");
                return ExitCode::from(2);
            };
            AuthoringProject::open(std::path::Path::new(&root))
                .and_then(|mut project| {
                    let path = project.snapshot(&version)?;
                    Ok(format!("snapshot={version}\npath={}", path.display()))
                })
                .map_err(|error| error.to_string())
        }
        other => {
            eprintln!("unknown project subcommand {other}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

/// Instantiates a user-defined harness template and prints its workflow JSON.
/// The emitted document parses and runs through the normal validate/compile
/// path; the builder does not add an opcode.
fn harness_template_command(args: &mut impl Iterator<Item = String>) -> ExitCode {
    let Some(template) = args.next() else {
        eprintln!(
            "usage: af-compose harness-template <react|plan-execute-review|generate-critique-refine|router-specialist> <name> <rounds> [specialists]"
        );
        return ExitCode::from(2);
    };
    let Some(name) = args.next() else {
        eprintln!("missing workflow name");
        return ExitCode::from(2);
    };
    let Some(rounds) = args.next().and_then(|value| value.parse::<u32>().ok()) else {
        eprintln!("rounds must be a positive integer");
        return ExitCode::from(2);
    };
    let config = af_composition::HarnessConfig::bounded(&name, rounds);
    let assembly = match template.as_str() {
        "react" => match af_composition::react(&config) {
            Ok(assembly) => assembly,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        },
        "plan-execute-review" => af_composition::plan_execute_review(&config, false),
        "generate-critique-refine" => af_composition::generate_critique_refine(&config, true),
        "router-specialist" => {
            let specialists = args
                .next()
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(3);
            af_composition::router_specialist(&config, specialists)
        }
        other => {
            eprintln!("unknown harness template {other}");
            return ExitCode::from(2);
        }
    };
    println!("{}", assembly.to_workflow_json());
    ExitCode::SUCCESS
}

/// Reusable module commands. These operate on the INTERNAL/NON-WIRE module
/// format and the same expansion the workflow parser runs.
fn module_command(args: &mut impl Iterator<Item = String>) -> ExitCode {
    let Some(subcommand) = args.next() else {
        eprintln!(
            "usage: af-compose module <validate|digest|library|expand|export> [file|dir] [--export file]"
        );
        return ExitCode::from(2);
    };
    let result = match subcommand.as_str() {
        "validate" | "digest" => args.next().ok_or("missing module file".to_owned()).and_then(
            |path| {
                let text =
                    fs::read_to_string(&path).map_err(|error| format!("cannot read {path}: {error}"))?;
                let module = parse_module(&text).map_err(|error| error.to_string())?;
                let mut library = ModuleLibrary::new();
                library
                    .register(module.clone())
                    .map_err(|error| error.to_string())?;
                Ok(format!(
                    "format={}\nvalidated=true\nmodule={}\nversion={}\ndigest={}\ninputs={}\noutputs={}\nparams={}\ncapabilities={}",
                    af_composition::MODULE_FORMAT,
                    module.id,
                    module.version,
                    module.digest_hex(),
                    module
                        .inputs
                        .iter()
                        .map(|port| format!("{}:{}", port.name, port.value_type))
                        .collect::<Vec<_>>()
                        .join(","),
                    module
                        .outputs
                        .iter()
                        .map(|port| format!("{}:{}", port.name, port.value_type))
                        .collect::<Vec<_>>()
                        .join(","),
                    module
                        .params
                        .iter()
                        .map(|param| format!("{}:{}", param.name, param.value_type))
                        .collect::<Vec<_>>()
                        .join(","),
                    module.capabilities.join(","),
                ))
            },
        ),
        "library" => args.next().ok_or("missing module directory".to_owned()).and_then(|path| {
            let library =
                ModuleLibrary::load_dir(std::path::Path::new(&path)).map_err(|error| error.to_string())?;
            library.validate_references().map_err(|error| error.to_string())?;
            let rows = library
                .iter()
                .map(|module| {
                    format!(
                        "module\t{}@{}\t{}\tinputs={}\toutputs={}",
                        module.id,
                        module.version,
                        module.digest_hex(),
                        module.inputs.len(),
                        module.outputs.len()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            Ok(format!(
                "schema=module-library-v1\ncount={}\n{rows}",
                library.len()
            ))
        }),
        "expand" => args.next().ok_or("missing workflow file".to_owned()).and_then(|path| {
            let document = load(&path)?;
            let Some(provenance) = &document.provenance else {
                return Ok("modules=none\nnote=plain native workflow, no module expansion".to_owned());
            };
            let mut text = format!(
                "modules={}\nbinding_digest={}\nflattened_nodes={}\nflattened_edges={}",
                provenance.instances.len(),
                document
                    .module_binding_digest
                    .as_deref()
                    .unwrap_or("none"),
                document.composition.nodes.len(),
                document.composition.edges.len(),
            );
            for record in &provenance.instances {
                writeln!(
                    text,
                    "\ninstance\t{}\t{}@{}\t{}\tordinal={}",
                    record.instance_id,
                    record.module,
                    record.version,
                    record.digest,
                    record.ordinal
                )
                .expect("write");
            }
            Ok(text)
        }),
        "export" => args.next().ok_or("missing module file".to_owned()).and_then(|path| {
            let text =
                fs::read_to_string(&path).map_err(|error| format!("cannot read {path}: {error}"))?;
            let module = parse_module(&text).map_err(|error| error.to_string())?;
            Ok(module_to_json(&module))
        }),
        other => {
            eprintln!("unknown module subcommand {other}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

/// Declarative orchestration document commands. Static validation and digest
/// work offline without a runtime; execution goes through the session/bridge
/// path (`agent.orchestration.execute`) where the agent instances live.
fn orchestration_command(args: &mut impl Iterator<Item = String>) -> ExitCode {
    let Some(subcommand) = args.next() else {
        eprintln!("usage: af-compose orchestration <validate|digest|export> [file]");
        return ExitCode::from(2);
    };
    let result = match subcommand.as_str() {
        "validate" | "digest" => args.next().ok_or("missing orchestration file".to_owned()).and_then(
            |path| {
                let text =
                    fs::read_to_string(&path).map_err(|error| format!("cannot read {path}: {error}"))?;
                let document = af_composition::OrchestrationDocument::parse(&text)
                    .map_err(|error| error.to_string())?;
                Ok(format!(
                    "format={}\nvalidated=true\nid={}\nversion={}\ndigest={}\nagents={}\nsteps={}\nedges={}\nmax_delegations={}\nmax_depth={}\nmax_tasks={}",
                    af_composition::orchestration::ORCHESTRATION_FORMAT,
                    document.id,
                    document.version,
                    document.document_digest,
                    document.agents.len(),
                    document.steps.len(),
                    document.edges.len(),
                    document.budget.max_delegations,
                    document.budget.max_depth,
                    document.budget.max_tasks,
                ))
            },
        ),
        "export" => args.next().ok_or("missing orchestration file".to_owned()).and_then(|path| {
            let text =
                fs::read_to_string(&path).map_err(|error| format!("cannot read {path}: {error}"))?;
            let document = af_composition::OrchestrationDocument::parse(&text)
                .map_err(|error| error.to_string())?;
            Ok(document.export())
        }),
        other => {
            eprintln!("unknown orchestration subcommand {other}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}
