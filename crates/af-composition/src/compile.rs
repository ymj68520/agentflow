//! Compile a lowered document through the existing static compiler.
//!
//! Success here is `PlanBuild::Built`. It is not publishability and not
//! runtime authorization. The publish gate is left closed.

use crate::error::CompositionError;
use crate::model::FailurePin;
use af_compiler::{CompilerInput, PlanBuild, PlanCore, PublishBlocker, compile_static};
use af_computation::{
    ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION, StaticComputationResolutionSnapshotBuilder,
};
use af_contract::{RelationSnapshots, StaticContractProofContext};
use af_effect::EffectCatalogUniverse;
use af_execution::ExecutionUniverses;
use af_flow::FlowCatalogs;
use af_idl::{CompiledModuleSet, compile_module_set};
use af_ir::{SemanticIrDocument, SubflowIrUniverse};
use af_recovery::RecoveryOperationUniverse;
use af_resource::ResourceTypeUniverse;
use af_semantic::{DigestRefValue, TypeSchemaUniverse};
use af_spec::opcodes::SheetsFile;
use af_usage::UsageMeterUniverse;
use std::path::PathBuf;

const MODULES: &[&str] = &[
    "core/machine-primitives.afidl",
    "specification-registry.afidl",
    "semantic-core.afidl",
    "semantic-ir.afidl",
    "effect-signature.afidl",
    "failure-row.afidl",
    "resource-requirement.afidl",
    "information-flow.afidl",
    "usage-signature.afidl",
    "cost-projection.afidl",
    "recovery-contract.afidl",
    "execution-requirements.afidl",
    "component-contract.afidl",
    "effect-resource-compatibility.afidl",
    "recovery-usage-coverage.afidl",
    "flow-execution-relation.afidl",
];

/// Frozen inputs the compiler and the reducer both read.
#[derive(Clone)]
pub struct CompileWorld {
    /// Normative AFIDL modules plus the conformance fixture schema.
    pub modules: CompiledModuleSet,
    /// Type schema universe the lowered document is checked against.
    pub schemas: TypeSchemaUniverse,
    /// P2 opcode sheets. Not modified.
    pub sheets: SheetsFile,
}

/// What `compile_static` actually produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileOutcome {
    /// Whether PlanCore was built.
    pub built: bool,
    /// `plan-core` digest hex when built.
    pub plan_digest_hex: Option<String>,
    /// Exact semantics version pin.
    pub semantics_version: String,
    /// Publish-gate blockers. Empty only if the gate opened, which it must not.
    pub publish_blockers: Vec<String>,
    /// Compiler diagnostics, including runtime-obligation notes.
    pub diagnostics: Vec<String>,
    /// Stages that completed.
    pub stages: Vec<String>,
}

/// Compiler identities retained for the internal execution adapter.
///
/// This is not a plan wire schema. `PlanCore` stays the compiler's identity
/// object, and [`PlanCore::publishable`] is still consulted rather than skipped.
#[derive(Debug, Clone)]
pub(crate) struct SealedCompile {
    /// The same observation [`CompileWorld::compile`] returns.
    pub outcome: CompileOutcome,
    /// Built plan, when static closure succeeded.
    pub plan: Option<PlanCore>,
    /// Semantic IR digest hex of the document that was compiled.
    pub ir_digest_hex: Option<String>,
    /// `algorithm/domain/hex` of that IR digest.
    pub ir_digest_token: Option<String>,
    /// LockGraph digest hex.
    pub lock_graph_digest_hex: Option<String>,
    /// Plan semantic-closure tokens, including the root IR digest.
    pub semantic_closure: Vec<String>,
    /// Resolver-exported component contract pins. Empty when none were resolved.
    pub resolver_component_pins: Vec<String>,
    /// Resolver subflow target pins.
    pub resolver_subflow_pins: Vec<String>,
    /// Component-contract pins declared by the compiled IR table.
    pub ir_contract_pins: Vec<String>,
    /// `true` only if `publishable()` returned `Ok`. That must not happen.
    pub publishable_opened: bool,
}

impl CompileWorld {
    /// Loads the frozen module set, fixture schema and opcode sheets.
    ///
    /// # Errors
    /// [`CompositionError`] when a frozen input cannot be read or parsed.
    pub fn load() -> Result<Self, CompositionError> {
        let root = frozen_inputs_root();
        let sources = MODULES
            .iter()
            .map(|relative| {
                let path = root.join("spec/idl").join(relative);
                let source = std::fs::read_to_string(&path).map_err(|error| {
                    CompositionError::new(
                        "missing_frozen_module",
                        format!("cannot read {}: {error}", path.display()),
                    )
                })?;
                Ok(((*relative).to_owned(), source))
            })
            .collect::<Result<Vec<_>, CompositionError>>()?;
        let modules = compile_module_set(&sources)
            .map_err(|error| CompositionError::new("module_set_rejected", error.to_string()))?;
        let mut schemas = TypeSchemaUniverse::new();
        for module in modules.modules() {
            schemas.insert_compiled(module).map_err(|error| {
                CompositionError::new("schema_universe_rejected", error.to_string())
            })?;
        }
        let fixture_path = root.join("spec/conformance/semantic-core/schema-universe.afidl");
        let fixture_source = std::fs::read_to_string(&fixture_path).map_err(|error| {
            CompositionError::new(
                "missing_fixture_schema",
                format!("cannot read {}: {error}", fixture_path.display()),
            )
        })?;
        let fixture = af_idl::compile(&fixture_source)
            .map_err(|error| CompositionError::new("fixture_schema_rejected", error.to_string()))?;
        schemas
            .insert_compiled(&fixture)
            .map_err(|error| CompositionError::new("fixture_schema_rejected", error.to_string()))?;
        let sheets_text = include_str!("../../../spec/tables/opcode-normative-sheets.json");
        let sheets: SheetsFile = serde_json::from_str(sheets_text)
            .map_err(|error| CompositionError::new("opcode_sheets_rejected", error.to_string()))?;
        Ok(Self {
            modules,
            schemas,
            sheets,
        })
    }

    /// The exact fixture `User` pin, used only as a HANDLE failure identity.
    ///
    /// # Errors
    /// [`CompositionError`] when the fixture schema is absent.
    pub fn fixture_user_pin(&self) -> Result<FailurePin, CompositionError> {
        let reference = self
            .schemas
            .get("agentflow.test.semantic@1/User")
            .ok_or_else(|| {
                CompositionError::new(
                    "missing_fixture_type",
                    "agentflow.test.semantic@1/User is not in the fixture universe",
                )
            })?;
        let pin = reference.reference();
        Ok(FailurePin {
            specification_id: pin.specification_id,
            type_name: pin.type_name,
            digest_hex: pin.schema_digest.hex,
        })
    }

    /// Runs `af_compiler::compile_static` on one lowered document.
    #[must_use]
    pub fn compile(&self, document: &SemanticIrDocument) -> CompileOutcome {
        self.compile_sealed(document).outcome
    }

    /// Same pipeline as [`Self::compile`], retaining `PlanCore` and the
    /// resolution snapshot identity the execution adapter must recheck.
    #[must_use]
    pub(crate) fn compile_sealed(&self, document: &SemanticIrDocument) -> SealedCompile {
        let effects = EffectCatalogUniverse::new();
        let resources = ResourceTypeUniverse::new();
        let flow = FlowCatalogs::new();
        let usage = UsageMeterUniverse::new();
        let recovery = RecoveryOperationUniverse::new();
        let execution = ExecutionUniverses::default();
        let relations = RelationSnapshots::default();
        let context = StaticContractProofContext {
            modules: &self.modules,
            schema_universe: &self.schemas,
            effects: &effects,
            resources: &resources,
            flow: &flow,
            usage_meters: &usage,
            recovery: &recovery,
            execution: &execution,
            relations: &relations,
        };
        let subflows = SubflowIrUniverse::new();
        let snapshot = StaticComputationResolutionSnapshotBuilder::new(&context, &subflows).build();
        let identity = snapshot.resolver_identity();
        let resolver_component_pins = identity
            .component_contract_digests()
            .iter()
            .map(pin_token)
            .collect();
        let resolver_subflow_pins = identity
            .subflow_targets()
            .iter()
            .map(|target| pin_token(target.semantic_ir_digest()))
            .collect();
        let ir_contract_pins = document
            .contracts
            .iter()
            .map(|entry| pin_token(&entry.digest))
            .collect();
        let input = CompilerInput {
            module_set: &self.modules,
            schema_universe: &self.schemas,
            document,
            subflows: &subflows,
            proof_context: &context,
            resolution: &snapshot,
            semantics_version: ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION,
            sheets: &self.sheets,
        };
        let report = compile_static(&input);
        let (built, digest, blockers, plan, closure, lock_graph, publishable_opened) =
            match report.plan {
                PlanBuild::Built(plan) => {
                    let publish = plan.publishable();
                    let opened = publish.is_ok();
                    let blockers = publish
                        .err()
                        .unwrap_or_default()
                        .into_iter()
                        .map(PublishBlocker::as_str)
                        .map(str::to_owned)
                        .collect();
                    let closure = plan
                        .semantic_closure()
                        .iter()
                        .map(pin_token)
                        .collect::<Vec<_>>();
                    let lock_graph = plan.lock_graph_digest().hex().to_owned();
                    let digest = plan.digest().hex().to_owned();
                    (
                        true,
                        Some(digest),
                        blockers,
                        Some(plan),
                        closure,
                        Some(lock_graph),
                        opened,
                    )
                }
                PlanBuild::Blocked(blocked) => (
                    false,
                    None,
                    blocked.reasons().to_vec(),
                    None,
                    Vec::new(),
                    None,
                    false,
                ),
            };
        let (ir_digest_hex, ir_digest_token) =
            document
                .digest(&self.modules)
                .ok()
                .map_or((None, None), |digest| {
                    (
                        Some(digest.hex().to_owned()),
                        Some(format!(
                            "{}/{}/{}",
                            digest.alg().as_str(),
                            digest.domain().as_str(),
                            digest.hex()
                        )),
                    )
                });
        SealedCompile {
            outcome: CompileOutcome {
                built,
                plan_digest_hex: digest,
                semantics_version: report.semantics_version,
                publish_blockers: blockers,
                diagnostics: report
                    .diagnostics
                    .iter()
                    .map(|diagnostic| format!("{}: {}", diagnostic.code, diagnostic.message))
                    .collect(),
                stages: report
                    .stages_completed
                    .iter()
                    .map(|stage| stage.as_str().to_owned())
                    .collect(),
            },
            plan,
            ir_digest_hex,
            ir_digest_token,
            lock_graph_digest_hex: lock_graph,
            semantic_closure: closure,
            resolver_component_pins,
            resolver_subflow_pins,
            ir_contract_pins,
            publishable_opened,
        }
    }
}

fn pin_token(value: &DigestRefValue) -> String {
    format!("{}/{}/{}", value.algorithm, value.domain, value.hex)
}

/// Round38: root of the frozen compiler inputs. An installed package reads
/// the shipped copies under `<install>/runtime/` (the package manifest pins
/// their content); a development build keeps the workspace formal contract.
/// Installed operation never reads the development workspace.
fn frozen_inputs_root() -> PathBuf {
    if crate::durable_takeover::installed_package_mode()
        && let Ok(root) = crate::durable_takeover::installed_package_root()
    {
        return root.join("runtime");
    }
    repo_root()
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
