//! Authoring project workspace management (INTERNAL / NON-WIRE).
//!
//! An [`AuthoringProject`] owns the *authoring* artifacts — workflow
//! documents, reusable modules and templates — under one controlled
//! directory. It is deliberately separate from the runtime store: the
//! [`crate::RunRepository`] keeps runs, checkpoints and journals in process
//! (and exports read-only evidence), and no project API can create or alter
//! a run. Saving a workflow definition never instantiates execution state.
//!
//! Every file name is validated against path-escape and size rules, every
//! artifact is parsed before it is written, and component/module references
//! are checked through the same registries used at admission. Snapshots are
//! immutable versioned copies of the authoring tree.

use crate::error::CompositionError;
use crate::module::parse_module;
use crate::registry::check_workflow_references;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Project manifest format token.
pub const PROJECT_FORMAT: &str = "agentflow.authoring-project.experimental";
/// Project manifest format version.
pub const PROJECT_FORMAT_VERSION: u64 = 1;
/// Maximum size of any single authoring file.
pub const MAX_PROJECT_FILE_BYTES: u64 = 1_048_576;

const WORKFLOWS_DIR: &str = "workflows";
const MODULES_DIR: &str = "modules";
const ORCHESTRATIONS_DIR: &str = "orchestrations";
const TEMPLATES_DIR: &str = "templates";
const SNAPSHOTS_DIR: &str = "snapshots";
const HARNESSES_DIR: &str = "harnesses";
const AGENTS_DIR: &str = "agents";
const SKILLS_DIR: &str = "skills";
const PROFILES_DIR: &str = "profiles";
const RUNS_DIR: &str = "run-configs";
const MANIFEST_FILE: &str = "manifest.json";

/// Format token for a saved agent asset. This is authoring data, not a run.
pub const AGENT_ASSET_FORMAT: &str = "agentflow.agent-asset.experimental";
/// Format token for a run configuration. Saving one does not start a run.
pub const RUN_CONFIG_FORMAT: &str = "agentflow.run-configuration.experimental";

/// The on-disk project manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectManifest {
    /// Project display name.
    pub name: String,
    /// Manifest schema version.
    pub format_version: u64,
    /// Workflow file names relative to the workflows directory.
    pub workflows: Vec<String>,
    /// Module file names relative to the modules directory.
    pub modules: Vec<String>,
    /// Declarative orchestration file names relative to the orchestrations directory.
    pub orchestrations: Vec<String>,
    /// Template directory names.
    pub templates: Vec<String>,
    /// Immutable snapshot version tokens.
    pub snapshots: Vec<String>,
    /// User harness file names.
    pub harnesses: Vec<String>,
    /// Agent asset file names.
    pub agents: Vec<String>,
    /// Reusable skill asset file names.
    pub skills: Vec<String>,
    /// Adapter profile file names.
    pub profiles: Vec<String>,
    /// Run configuration file names. Not runtime checkpoints.
    pub run_configs: Vec<String>,
}

impl ProjectManifest {
    fn to_json(&self) -> Value {
        self.to_public_json()
    }

    /// Stable manifest JSON for the session API. No filesystem paths.
    #[must_use]
    pub fn to_public_json(&self) -> Value {
        json!({
            "format": PROJECT_FORMAT,
            "format_version": self.format_version,
            "name": self.name,
            "workflows": self.workflows,
            "modules": self.modules,
            "orchestrations": self.orchestrations,
            "templates": self.templates,
            "snapshots": self.snapshots,
            "harnesses": self.harnesses,
            "agents": self.agents,
            "skills": self.skills,
            "profiles": self.profiles,
            "run_configs": self.run_configs,
        })
    }

    fn parse(text: &str) -> Result<Self, CompositionError> {
        let value: Value = serde_json::from_str(text).map_err(|error| {
            CompositionError::new("project_manifest_rejected", error.to_string())
        })?;
        let object = value.as_object().ok_or_else(|| {
            CompositionError::new("project_manifest_rejected", "manifest must be an object")
        })?;
        if object.get("format").and_then(Value::as_str) != Some(PROJECT_FORMAT) {
            return Err(CompositionError::new(
                "project_manifest_rejected",
                "unknown project format",
            ));
        }
        if object.get("format_version").and_then(Value::as_u64) != Some(PROJECT_FORMAT_VERSION) {
            return Err(CompositionError::new(
                "project_manifest_rejected",
                "unsupported project format version",
            ));
        }
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| CompositionError::new("project_manifest_rejected", "missing name"))?;
        if !safe_token(name) {
            return Err(CompositionError::new(
                "project_path_rejected",
                "project name must be an ascii alphanumeric/dash token",
            ));
        }
        Ok(Self {
            name: name.to_owned(),
            format_version: PROJECT_FORMAT_VERSION,
            workflows: string_array(object, "workflows")?,
            modules: string_array(object, "modules")?,
            // Missing on older projects: defaults to empty for backward compat.
            orchestrations: string_array(object, "orchestrations").unwrap_or_default(),
            templates: string_array(object, "templates")?,
            snapshots: string_array(object, "snapshots")?,
            harnesses: string_array(object, "harnesses").unwrap_or_default(),
            agents: string_array(object, "agents").unwrap_or_default(),
            skills: string_array(object, "skills").unwrap_or_default(),
            profiles: string_array(object, "profiles").unwrap_or_default(),
            run_configs: string_array(object, "run_configs").unwrap_or_default(),
        })
    }
}

fn string_array(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Vec<String>, CompositionError> {
    match object.get(key) {
        Some(Value::Array(rows)) => rows
            .iter()
            .map(|row| {
                row.as_str().map(str::to_owned).ok_or_else(|| {
                    CompositionError::new(
                        "project_manifest_rejected",
                        format!("{key} must be strings"),
                    )
                })
            })
            .collect(),
        Some(_) => Err(CompositionError::new(
            "project_manifest_rejected",
            format!("{key} must be an array"),
        )),
        None => Ok(Vec::new()),
    }
}

/// An authoring project rooted at a controlled local directory.
#[derive(Debug)]
pub struct AuthoringProject {
    root: PathBuf,
    manifest: ProjectManifest,
}

impl AuthoringProject {
    /// Creates a new project. An existing non-empty root is refused.
    ///
    /// # Errors
    /// Filesystem failures, unsafe names or an already-initialized root.
    pub fn create(root: impl AsRef<Path>, name: &str) -> Result<Self, CompositionError> {
        if !safe_token(name) {
            return Err(CompositionError::new(
                "project_path_rejected",
                "project name must be an ascii alphanumeric/dash token",
            ));
        }
        let root = root.as_ref().to_path_buf();
        if root.exists() && fs::read_dir(&root).is_ok_and(|entries| entries.count() > 0) {
            return Err(CompositionError::new(
                "project_exists",
                format!("project directory {} is not empty", root.display()),
            ));
        }
        for dir in [
            WORKFLOWS_DIR,
            MODULES_DIR,
            ORCHESTRATIONS_DIR,
            TEMPLATES_DIR,
            SNAPSHOTS_DIR,
            HARNESSES_DIR,
            AGENTS_DIR,
            PROFILES_DIR,
            RUNS_DIR,
        ] {
            fs::create_dir_all(root.join(dir)).map_err(|error| {
                CompositionError::new("project_dir_unwritable", error.to_string())
            })?;
        }
        let manifest = ProjectManifest {
            name: name.to_owned(),
            format_version: PROJECT_FORMAT_VERSION,
            workflows: Vec::new(),
            modules: Vec::new(),
            orchestrations: Vec::new(),
            templates: Vec::new(),
            snapshots: Vec::new(),
            harnesses: Vec::new(),
            agents: Vec::new(),
            skills: Vec::new(),
            profiles: Vec::new(),
            run_configs: Vec::new(),
        };
        let project = Self { root, manifest };
        project.write_manifest()?;
        Ok(project)
    }

    /// Opens an existing project and reconciles the manifest with disk.
    ///
    /// # Errors
    /// Missing/invalid manifest or unreadable directories.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, CompositionError> {
        let root = root.as_ref().to_path_buf();
        let manifest_path = root.join(MANIFEST_FILE);
        let text = fs::read_to_string(&manifest_path).map_err(|error| {
            CompositionError::new("project_manifest_rejected", error.to_string())
        })?;
        let mut manifest = ProjectManifest::parse(&text)?;
        manifest.workflows = list_dir_safe(&root.join(WORKFLOWS_DIR), "workflow.json")?;
        manifest.modules = list_dir_safe(&root.join(MODULES_DIR), "module.json")?;
        manifest.orchestrations =
            list_dir_safe(&root.join(ORCHESTRATIONS_DIR), "orchestration.json")?;
        manifest.templates = list_subdirs(&root.join(TEMPLATES_DIR))?;
        manifest.harnesses = list_dir_safe(&root.join(HARNESSES_DIR), "harness.json")?;
        manifest.agents = list_dir_safe(&root.join(AGENTS_DIR), "agent.json")?;
        manifest.profiles = list_dir_safe(&root.join(PROFILES_DIR), "profile.json")?;
        manifest.run_configs = list_dir_safe(&root.join(RUNS_DIR), "runconfig.json")?;
        Ok(Self { root, manifest })
    }

    /// The project manifest.
    #[must_use]
    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    /// Validates and stores one workflow document as `{name}.workflow.json`.
    /// Overwriting an existing workflow with identical content is allowed;
    /// changed content keeps the same file name (snapshots preserve history).
    ///
    /// # Errors
    /// Unsafe names, over-size files, parse failures or reference violations.
    pub fn save_workflow(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        let file_name = require_safe_file(name, "workflow.json")?;
        check_size(text)?;
        // Parse and run the same reference checks as admission, without
        // requiring the compiler world.
        check_workflow_references(text)?;
        let path = self.write_file(WORKFLOWS_DIR, &file_name, text)?;
        if !self.manifest.workflows.contains(&file_name) {
            self.manifest.workflows.push(file_name);
            self.manifest.workflows.sort();
            self.write_manifest()?;
        }
        Ok(path)
    }

    /// Validates and stores one reusable module file.
    ///
    /// # Errors
    /// Unsafe names, over-size files or module validation failures.
    pub fn save_module(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        let file_name = require_safe_file(name, "module.json")?;
        check_size(text)?;
        let module = parse_module(text)?;
        if !file_name.starts_with(&module.id) {
            return Err(CompositionError::new(
                "project_path_rejected",
                "module file name must start with the module id",
            ));
        }
        let destination = self.root.join(MODULES_DIR).join(&file_name);
        if destination.exists() {
            let existing = parse_module(&self.read_file(MODULES_DIR, &file_name)?)?;
            if existing.id != module.id || existing.version != module.version {
                return Err(CompositionError::new(
                    "module_asset_conflict",
                    "one module asset name cannot replace a different identity",
                ));
            }
            if existing.canonical_json() != module.canonical_json() {
                return Err(CompositionError::new(
                    "module_version_conflict",
                    format!(
                        "module {} version {} is sealed with different content",
                        module.id, module.version
                    ),
                ));
            }
            return Ok(destination);
        }
        let path = self.write_file(MODULES_DIR, &file_name, text)?;
        if !self.manifest.modules.contains(&file_name) {
            self.manifest.modules.push(file_name);
            self.manifest.modules.sort();
            self.write_manifest()?;
        }
        Ok(path)
    }

    /// Copies a workflow under a new name, validating the result.
    ///
    /// # Errors
    /// Missing sources, unsafe targets or write failures.
    pub fn copy_workflow(
        &mut self,
        source: &str,
        target: &str,
    ) -> Result<PathBuf, CompositionError> {
        let source_name = require_safe_file(source, "workflow.json")?;
        let source_path = self.root.join(WORKFLOWS_DIR).join(&source_name);
        let text = fs::read_to_string(&source_path)
            .map_err(|error| CompositionError::new("project_file_missing", error.to_string()))?;
        let mut value: Value = serde_json::from_str(&text)
            .map_err(|error| CompositionError::new("workflow_json_rejected", error.to_string()))?;
        value["name"] = json!(target);
        self.save_workflow(target, &value.to_string())
    }

    /// Deletes a workflow file. Snapshots already taken are untouched.
    ///
    /// # Errors
    /// Unknown names or filesystem failures.
    pub fn delete_workflow(&mut self, name: &str) -> Result<(), CompositionError> {
        let file_name = require_safe_file(name, "workflow.json")?;
        let path = self.root.join(WORKFLOWS_DIR).join(&file_name);
        if !path.exists() {
            return Err(CompositionError::new(
                "project_file_missing",
                format!("workflow {file_name} does not exist"),
            ));
        }
        fs::remove_file(&path)
            .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
        self.manifest.workflows.retain(|entry| entry != &file_name);
        self.write_manifest()
    }

    /// Validates and stores one declarative orchestration document as
    /// `{name}.orchestration.json`. Saving only persists the authoring
    /// definition; it never creates runtime state or a run store.
    ///
    /// # Errors
    /// Unsafe names, over-size files or orchestration validation failures.
    pub fn save_orchestration(
        &mut self,
        name: &str,
        text: &str,
    ) -> Result<PathBuf, CompositionError> {
        let file_name = require_safe_file(name, "orchestration.json")?;
        check_size(text)?;
        // The same static validation the session protocol runs before binding.
        let document = crate::OrchestrationDocument::parse(text)?;
        if !file_name.starts_with(&document.id) {
            return Err(CompositionError::new(
                "project_path_rejected",
                "orchestration file name must start with the document id",
            ));
        }
        let path = self.write_file(ORCHESTRATIONS_DIR, &file_name, text)?;
        if !self.manifest.orchestrations.contains(&file_name) {
            self.manifest.orchestrations.push(file_name);
            self.manifest.orchestrations.sort();
            self.write_manifest()?;
        }
        Ok(path)
    }

    /// Deletes an orchestration document. Existing snapshots are untouched.
    ///
    /// # Errors
    /// Unknown names or filesystem failures.
    pub fn delete_orchestration(&mut self, name: &str) -> Result<(), CompositionError> {
        let file_name = require_safe_file(name, "orchestration.json")?;
        let path = self.root.join(ORCHESTRATIONS_DIR).join(&file_name);
        if !path.exists() {
            return Err(CompositionError::new(
                "project_file_missing",
                format!("orchestration {file_name} does not exist"),
            ));
        }
        fs::remove_file(&path)
            .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
        self.manifest
            .orchestrations
            .retain(|entry| entry != &file_name);
        self.write_manifest()
    }

    /// Stores a user harness document. An empty part list is allowed so the
    /// editor can save a harness before it is assemblable. Assembly still
    /// rejects that document.
    ///
    /// # Errors
    /// Unsafe names, oversize text, or a document that is not a harness object.
    pub fn save_harness(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        require_object_format(text, crate::user_harness::USER_HARNESS_FORMAT, "harness")?;
        self.save_versioned_json(
            HARNESSES_DIR,
            name,
            "harness.json",
            text,
            (
                "harness",
                "id",
                "version",
                &["seal_digest", "definition_digest"],
            ),
            |manifest| &mut manifest.harnesses,
        )
    }

    /// Stores an agent asset. This is not an instance and not a run.
    ///
    /// # Errors
    /// Unsafe names or a document that is not an agent asset.
    pub fn save_agent(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        require_object_format(text, AGENT_ASSET_FORMAT, "agent")?;
        self.save_versioned_json(
            AGENTS_DIR,
            name,
            "agent.json",
            text,
            ("agent", "id", "version", &["definition_digest"]),
            |manifest| &mut manifest.agents,
        )
    }

    /// Stores a reusable skill asset. The full skill contract is validated at
    /// import time — format, tokens, ports, parameters, requirements,
    /// constraints, the failure contract and the embedded module body — so a
    /// rejected skill never lands partially in the project.
    ///
    /// # Errors
    /// Unsafe names or a document that is not an admitted skill.
    pub fn save_skill(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        require_object_format(text, crate::skill::SKILL_FORMAT, "skill")?;
        let file_name = require_safe_file(name, "skill.json")?;
        check_size(text)?;
        // Full fail-closed import validation before any file is written.
        let skill = crate::skill::parse_skill(text)?;
        let destination = self.root.join(SKILLS_DIR).join(&file_name);
        if destination.exists() {
            let existing_text = self.read_file(SKILLS_DIR, &file_name)?;
            let existing = crate::skill::parse_skill(&existing_text)?;
            if existing.id != skill.id || existing.version != skill.version {
                return Err(CompositionError::new(
                    "skill_asset_conflict",
                    "one skill asset name cannot replace a different identity",
                ));
            }
            if existing.canonical_json() != skill.canonical_json() {
                return Err(CompositionError::new(
                    "skill_version_conflict",
                    format!(
                        "skill {} version {} is sealed with different content",
                        skill.id, skill.version
                    ),
                ));
            }
            // Canonical idempotence preserves the original bytes as well.
            return Ok(destination);
        }
        self.save_named(SKILLS_DIR, name, "skill.json", text, |manifest| {
            &mut manifest.skills
        })
    }

    /// Stores an adapter profile document.
    ///
    /// # Errors
    /// Unsafe names or a document that is not a profile.
    pub fn save_profile(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        require_object_format(text, crate::adapter_profile::PROFILE_FORMAT, "profile")?;
        self.save_versioned_json(
            PROFILES_DIR,
            name,
            "profile.json",
            text,
            (
                "profile",
                "profile_id",
                "profile_version",
                &["profile_digest"],
            ),
            |manifest| &mut manifest.profiles,
        )
    }

    /// Stores a provider/model registry asset beside other adapter assets.
    pub fn save_provider(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        require_object_format(text, crate::extension::PROVIDER_FORMAT, "provider")?;
        self.save_named(PROFILES_DIR, name, "profile.json", text, |manifest| {
            &mut manifest.profiles
        })
    }

    /// Stores a typed tool definition with its implementation/version identity.
    pub fn save_tool(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        require_object_format(text, crate::extension::TOOL_DEFINITION_FORMAT, "tool")?;
        let file_name = require_safe_file(name, "profile.json")?;
        check_size(text)?;
        let document: Value = serde_json::from_str(text).map_err(|error| {
            CompositionError::new("tool_definition_rejected", error.to_string())
        })?;
        let identity = |document: &Value, key: &str| {
            document
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| {
                    CompositionError::new(
                        "tool_definition_rejected",
                        format!("ToolDefinition is missing string {key}"),
                    )
                })
        };
        let tool_id = identity(&document, "tool_id")?;
        let version = identity(&document, "version")?;
        identity(&document, "implementation_id")?;
        identity(&document, "implementation_version")?;
        identity(&document, "implementation_pin")?;
        identity(&document, "implementation_digest")?;
        let destination = self.root.join(PROFILES_DIR).join(&file_name);
        if destination.exists() {
            let existing_text = self.read_file(PROFILES_DIR, &file_name)?;
            let existing: Value = serde_json::from_str(&existing_text).map_err(|error| {
                CompositionError::new("tool_definition_rejected", error.to_string())
            })?;
            if identity(&existing, "tool_id")? != tool_id
                || identity(&existing, "version")? != version
            {
                return Err(CompositionError::new(
                    "tool_asset_conflict",
                    "one tool asset name cannot replace a different identity",
                ));
            }
            if existing != document {
                return Err(CompositionError::new(
                    "tool_version_conflict",
                    format!("tool {tool_id} version {version} is sealed with different content"),
                ));
            }
            return Ok(destination);
        }
        self.save_named(PROFILES_DIR, name, "profile.json", text, |manifest| {
            &mut manifest.profiles
        })
    }

    /// Stores a run configuration. This does not create a runtime store or a
    /// checkpoint.
    ///
    /// # Errors
    /// Unsafe names or a document that is not a run configuration.
    pub fn save_run_config(&mut self, name: &str, text: &str) -> Result<PathBuf, CompositionError> {
        require_object_format(text, RUN_CONFIG_FORMAT, "run configuration")?;
        require_string_field(text, "orchestration_digest")?;
        require_string_field(text, "profile_digest")?;
        self.save_named(RUNS_DIR, name, "runconfig.json", text, |manifest| {
            &mut manifest.run_configs
        })
    }

    /// Reads one stored asset by kind and name.
    ///
    /// # Errors
    /// Unknown kind, unsafe name, or a missing file.
    pub fn read_asset(&self, kind: &str, name: &str) -> Result<String, CompositionError> {
        let (directory, suffix) = asset_location(kind)?;
        let file_name = require_safe_file(name, suffix)?;
        self.read_file(directory, &file_name)
    }

    /// Copies an asset under a new name.
    ///
    /// # Errors
    /// Unknown source or an unsafe target name.
    pub fn copy_asset(
        &mut self,
        kind: &str,
        source: &str,
        target: &str,
    ) -> Result<PathBuf, CompositionError> {
        let text = self.read_asset(kind, source)?;
        self.write_asset(kind, target, &text)
    }

    /// Deletes an authoring asset. Snapshots already taken are untouched.
    ///
    /// # Errors
    /// Unknown names or filesystem failures.
    pub fn delete_asset(&mut self, kind: &str, name: &str) -> Result<(), CompositionError> {
        let (directory, suffix) = asset_location(kind)?;
        let file_name = require_safe_file(name, suffix)?;
        let path = self.root.join(directory).join(&file_name);
        if !path.exists() {
            return Err(CompositionError::new(
                "project_file_missing",
                format!("{kind} {file_name} does not exist"),
            ));
        }
        let dependents = self.dependents(kind, name)?;
        if !dependents.is_empty() {
            return Err(CompositionError::new(
                "asset_referenced",
                format!(
                    "{kind} {name} is referenced by {}; delete or retarget those assets first",
                    dependents.join(", ")
                ),
            ));
        }
        fs::remove_file(&path)
            .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
        self.asset_list_mut(kind)?
            .retain(|entry| entry != &file_name);
        self.write_manifest()
    }

    /// Renames an asset by copy then delete. The source snapshot, if any, is
    /// left untouched.
    ///
    /// # Errors
    /// Unknown source or an unsafe target name.
    pub fn rename_asset(
        &mut self,
        kind: &str,
        source: &str,
        target: &str,
    ) -> Result<PathBuf, CompositionError> {
        let path = self.copy_asset(kind, source, target)?;
        self.delete_asset(kind, source)?;
        Ok(path)
    }

    /// Assets that name `name` as a dependency. This is an authoring scan, not
    /// a runtime graph and not a run store.
    ///
    /// # Errors
    /// Unreadable asset files.
    pub fn dependents(&self, kind: &str, name: &str) -> Result<Vec<String>, CompositionError> {
        let keys = reference_keys(kind);
        let mut hits = Vec::new();
        for (other_kind, directory, file) in self.asset_files() {
            if other_kind == kind && file_stem(file) == name {
                continue;
            }
            let text = self.read_file(directory, file)?;
            let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if keys.iter().any(|key| json_mentions(&value, key, name)) {
                hits.push(format!("{other_kind}:{file}"));
            }
        }
        Ok(hits)
    }

    /// Missing references, unknown versions and authoring cycles.
    ///
    /// # Errors
    /// Unreadable asset files. A cycle or a missing dependency is returned in
    /// the report, not as an error, so the editor can show every problem.
    pub fn dependency_report(&self) -> Result<Value, CompositionError> {
        let mut missing = Vec::new();
        let mut cycles = Vec::new();
        let mut edges: Vec<(String, String)> = Vec::new();
        for (kind, directory, file) in self.asset_files() {
            let text = self.read_file(directory, file)?;
            let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let from = format!("{kind}:{}", file_stem(file));
            for (target_kind, key) in [
                ("harness", "harness"),
                ("harness", "harness_id"),
                ("module", "module"),
                ("profile", "profile_id"),
                ("orchestration", "orchestration"),
            ] {
                for referenced in json_values(&value, key) {
                    let to = format!("{target_kind}:{referenced}");
                    if !self.asset_known(target_kind, &referenced) {
                        missing.push(json!({
                            "from": format!("{kind}:{file}"),
                            "kind": target_kind,
                            "name": referenced,
                            "code": "missing_dependency",
                        }));
                    } else if from != to {
                        edges.push((from.clone(), to));
                    }
                }
            }
        }
        let mut stack = Vec::new();
        let mut seen = BTreeSet::new();
        for (from, _) in &edges {
            if cycle_from(from, &edges, &mut stack, &mut seen) {
                cycles.push(stack.clone());
                break;
            }
        }
        Ok(json!({
            "missing": missing,
            "cycles": cycles,
            "scope": "authoring_project",
            "not": "runtime_store",
        }))
    }

    /// Refuses a project that has a missing authoring dependency or a cycle.
    ///
    /// This is an authoring gate. It does not open a run and does not rewrite
    /// an old run configuration.
    ///
    /// # Errors
    /// [`CompositionError`] with `missing_dependency` or `dependency_cycle`.
    pub fn admit_dependencies(&self) -> Result<(), CompositionError> {
        let report = self.dependency_report()?;
        if let Some(row) = report
            .get("missing")
            .and_then(Value::as_array)
            .and_then(|rows| rows.first())
        {
            return Err(CompositionError::new("missing_dependency", row.to_string()));
        }
        if let Some(row) = report
            .get("cycles")
            .and_then(Value::as_array)
            .and_then(|rows| rows.first())
        {
            return Err(CompositionError::new("dependency_cycle", row.to_string()));
        }
        Ok(())
    }

    /// Reads the harness asset as it is now and returns its text and digest.
    ///
    /// A new run must call this, then assemble and admit that text. The stored
    /// digest of an older run configuration is not updated.
    ///
    /// # Errors
    /// [`CompositionError`] when dependencies are missing or cyclic, or the
    /// harness asset is absent.
    pub fn bind_harness_for_new_run(
        &self,
        name: &str,
    ) -> Result<(String, String), CompositionError> {
        self.admit_dependencies()?;
        let text = self.read_asset("harness", name)?;
        Ok((text.clone(), Self::asset_digest(&text)))
    }

    /// Digest of an authoring asset's bytes. An old run configuration keeps the
    /// digest it stored; editing the asset does not rewrite that pin.
    #[must_use]
    pub fn asset_digest(text: &str) -> String {
        hex_bytes(&af_durability::journal::internal_sha2(text.as_bytes()))
    }

    fn asset_known(&self, kind: &str, name: &str) -> bool {
        let Ok((directory, suffix)) = asset_location(kind) else {
            return false;
        };
        let file = format!("{name}.{suffix}");
        if self.read_file(directory, &file).is_ok() {
            return true;
        }
        // A reusable skill is also the authoritative provider of its lowered
        // module identity. Harnesses keep ordinary module pins; the dependency
        // gate resolves those pins against the embedded skill asset instead
        // of requiring a duplicate module file.
        if kind == "module" {
            return self.manifest.skills.iter().any(|file| {
                self.read_file(SKILLS_DIR, file)
                    .ok()
                    .and_then(|text| crate::skill::parse_skill(&text).ok())
                    .is_some_and(|skill| skill.module.id == name)
            });
        }
        // Adapter assets use content-qualified file names while references use
        // their stable authoring ids. Resolve the identity inside each canonical
        // document instead of weakening the dependency gate or renaming assets.
        if matches!(kind, "profile" | "provider" | "tool") {
            let identity_key = match kind {
                "profile" => "profile_id",
                "provider" => "provider_id",
                _ => "tool_id",
            };
            return self.manifest.profiles.iter().any(|file| {
                self.read_file(PROFILES_DIR, file)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .is_some_and(|document| {
                        document.get(identity_key).and_then(Value::as_str) == Some(name)
                    })
            });
        }
        false
    }

    fn asset_files(&self) -> Vec<(&'static str, &'static str, &str)> {
        let mut rows = Vec::new();
        for file in &self.manifest.harnesses {
            rows.push(("harness", HARNESSES_DIR, file.as_str()));
        }
        for file in &self.manifest.agents {
            rows.push(("agent", AGENTS_DIR, file.as_str()));
        }
        for file in &self.manifest.profiles {
            rows.push(("profile", PROFILES_DIR, file.as_str()));
        }
        for file in &self.manifest.run_configs {
            rows.push(("run_config", RUNS_DIR, file.as_str()));
        }
        for file in &self.manifest.workflows {
            rows.push(("workflow", WORKFLOWS_DIR, file.as_str()));
        }
        for file in &self.manifest.modules {
            rows.push(("module", MODULES_DIR, file.as_str()));
        }
        for file in &self.manifest.skills {
            rows.push(("skill", SKILLS_DIR, file.as_str()));
        }
        for file in &self.manifest.orchestrations {
            rows.push(("orchestration", ORCHESTRATIONS_DIR, file.as_str()));
        }
        rows
    }

    /// Authoring dependencies named by run configurations. This is not a
    /// runtime graph.
    #[must_use]
    pub fn dependencies(&self) -> Vec<(String, String, String)> {
        let mut rows = Vec::new();
        for file in &self.manifest.run_configs {
            let Ok(text) = self.read_file(RUNS_DIR, file) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let orchestration = value
                .get("orchestration")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let profile = value
                .get("profile_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            rows.push((file.clone(), orchestration, profile));
        }
        rows
    }

    /// Writes one named asset. The kind is a closed token, not a path.
    ///
    /// # Errors
    /// Unknown kind, unsafe name, or a rejected document.
    pub fn write_asset_public(
        &mut self,
        kind: &str,
        name: &str,
        text: &str,
    ) -> Result<PathBuf, CompositionError> {
        self.write_asset(kind, name, text)
    }

    fn write_asset(
        &mut self,
        kind: &str,
        name: &str,
        text: &str,
    ) -> Result<PathBuf, CompositionError> {
        match kind {
            "harness" => self.save_harness(name, text),
            "agent" => self.save_agent(name, text),
            "profile" => self.save_profile(name, text),
            "provider" => self.save_provider(name, text),
            "tool" => self.save_tool(name, text),
            "run_config" => self.save_run_config(name, text),
            "workflow" => self.save_workflow(name, text),
            "module" => self.save_module(name, text),
            "skill" => self.save_skill(name, text),
            "orchestration" => self.save_orchestration(name, text),
            other => Err(CompositionError::new(
                "project_asset_rejected",
                format!("unknown asset kind {other}"),
            )),
        }
    }

    fn save_versioned_json(
        &mut self,
        directory: &str,
        name: &str,
        suffix: &str,
        text: &str,
        policy: (&'static str, &str, &str, &[&str]),
        list: impl FnOnce(&mut ProjectManifest) -> &mut Vec<String>,
    ) -> Result<PathBuf, CompositionError> {
        let (kind, id_key, version_key, digest_keys) = policy;
        let file_name = require_safe_file(name, suffix)?;
        check_size(text)?;
        let document: Value = serde_json::from_str(text)
            .map_err(|error| CompositionError::new("project_asset_rejected", error.to_string()))?;
        let identity = |value: &Value, key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| {
                    CompositionError::new(
                        "project_asset_rejected",
                        format!("{kind} asset is missing string {key}"),
                    )
                })
        };
        let id = identity(&document, id_key)?;
        let version = identity(&document, version_key)?;
        let sealed = |value: &Value| {
            digest_keys.iter().any(|key| {
                value
                    .get(*key)
                    .and_then(Value::as_str)
                    .is_some_and(|digest| !digest.is_empty())
            })
        };
        let destination = self.root.join(directory).join(&file_name);
        if destination.exists() {
            let existing_text = self.read_file(directory, &file_name)?;
            let existing: Value = serde_json::from_str(&existing_text).map_err(|error| {
                CompositionError::new("project_asset_rejected", error.to_string())
            })?;
            if identity(&existing, id_key)? != id || identity(&existing, version_key)? != version {
                return Err(CompositionError::new(
                    "project_asset_conflict",
                    format!("one {kind} asset name cannot replace a different identity"),
                ));
            }
            if (sealed(&existing) || sealed(&document)) && existing != document {
                let code = match kind {
                    "agent" => "agent_version_conflict",
                    "profile" => "profile_version_conflict",
                    "harness" => "harness_version_conflict",
                    _ => "project_version_conflict",
                };
                return Err(CompositionError::new(
                    code,
                    format!("{kind} {id} version {version} is sealed with different content"),
                ));
            }
            if existing == document {
                return Ok(destination);
            }
            // Documents without a seal are explicit drafts. They remain
            // isolated from sealed versions/snapshots and may be edited.
        }
        self.save_named(directory, name, suffix, text, list)
    }

    fn save_named(
        &mut self,
        directory: &str,
        name: &str,
        suffix: &str,
        text: &str,
        list: impl FnOnce(&mut ProjectManifest) -> &mut Vec<String>,
    ) -> Result<PathBuf, CompositionError> {
        let file_name = require_safe_file(name, suffix)?;
        check_size(text)?;
        let path = self.write_file(directory, &file_name, text)?;
        let names = list(&mut self.manifest);
        if !names.contains(&file_name) {
            names.push(file_name);
            names.sort();
            self.write_manifest()?;
        }
        Ok(path)
    }

    fn asset_list_mut(&mut self, kind: &str) -> Result<&mut Vec<String>, CompositionError> {
        match kind {
            "harness" => Ok(&mut self.manifest.harnesses),
            "agent" => Ok(&mut self.manifest.agents),
            "skill" => Ok(&mut self.manifest.skills),
            "profile" | "provider" | "tool" => Ok(&mut self.manifest.profiles),
            "run_config" => Ok(&mut self.manifest.run_configs),
            other => Err(CompositionError::new(
                "project_asset_rejected",
                format!("unknown asset kind {other}"),
            )),
        }
    }

    /// Validates all stored artifacts and their component/module references.
    ///
    /// # Errors
    /// The first broken artifact or reference.
    pub fn check_references(&self) -> Result<ReferenceReport, CompositionError> {
        let mut report = ReferenceReport::default();
        for file in &self.manifest.workflows {
            let text = self.read_file(WORKFLOWS_DIR, file)?;
            let document = crate::WorkflowDocument::parse(&text)?;
            document.composition.validate()?;
            let registry = crate::ComponentRegistry::from_document(&document)?;
            let snapshot = registry.snapshot(&document)?;
            report
                .workflow_checks
                .push((file.clone(), snapshot.bindings.len()));
        }
        let mut library = crate::ModuleLibrary::new();
        for file in &self.manifest.modules {
            let text = self.read_file(MODULES_DIR, file)?;
            library.register_text(&text)?;
            report.module_count += 1;
        }
        library.validate_references()?;
        for file in &self.manifest.skills {
            let text = self.read_file(SKILLS_DIR, file)?;
            crate::skill::parse_skill(&text)?;
            report.skill_count += 1;
        }
        for file in &self.manifest.orchestrations {
            // Static validation only: runtime identity binding happens against
            // a live AgentRuntime, not from the authoring project.
            let text = self.read_file(ORCHESTRATIONS_DIR, file)?;
            let document = crate::OrchestrationDocument::parse(&text)?;
            debug_assert!(!document.document_digest.is_empty());
            report.orchestration_count += 1;
        }
        Ok(report)
    }

    /// Creates an immutable snapshot of the current authoring tree.
    ///
    /// # Errors
    /// Unsafe/duplicate version tokens or copy failures.
    pub fn snapshot(&mut self, version: &str) -> Result<PathBuf, CompositionError> {
        if !safe_token(version) {
            return Err(CompositionError::new(
                "project_path_rejected",
                "snapshot version must be an ascii alphanumeric/dash token",
            ));
        }
        if self
            .manifest
            .snapshots
            .iter()
            .any(|existing| existing == version)
        {
            return Err(CompositionError::new(
                "project_snapshot_exists",
                format!("snapshot {version} already exists and is immutable"),
            ));
        }
        let target = self.root.join(SNAPSHOTS_DIR).join(version);
        fs::create_dir_all(&target)
            .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
        copy_dir_contents(&self.root.join(WORKFLOWS_DIR), &target.join(WORKFLOWS_DIR))?;
        copy_dir_contents(&self.root.join(MODULES_DIR), &target.join(MODULES_DIR))?;
        copy_dir_contents(
            &self.root.join(ORCHESTRATIONS_DIR),
            &target.join(ORCHESTRATIONS_DIR),
        )?;
        copy_dir_contents(&self.root.join(TEMPLATES_DIR), &target.join(TEMPLATES_DIR))?;
        copy_dir_contents(&self.root.join(HARNESSES_DIR), &target.join(HARNESSES_DIR))?;
        copy_dir_contents(&self.root.join(AGENTS_DIR), &target.join(AGENTS_DIR))?;
        copy_dir_contents(&self.root.join(PROFILES_DIR), &target.join(PROFILES_DIR))?;
        copy_dir_contents(&self.root.join(RUNS_DIR), &target.join(RUNS_DIR))?;
        let mut snapshot_manifest = self.manifest.clone();
        snapshot_manifest.snapshots = Vec::new();
        fs::write(
            target.join(MANIFEST_FILE),
            snapshot_manifest.to_json().to_string(),
        )
        .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
        self.manifest.snapshots.push(version.to_owned());
        self.manifest.snapshots.sort();
        self.write_manifest()?;
        Ok(target)
    }

    /// Serializes the complete supported authoring tree for same-origin Studio
    /// transport. The manifest names every asset; no runtime fact, host secret,
    /// capability or credential is part of this bundle.
    pub fn inline_bundle(&self) -> Result<Value, CompositionError> {
        let mut assets = Vec::new();
        for (kind, directory, files) in manifest_asset_groups(&self.manifest) {
            for file in files {
                let text = self.read_file(directory, file)?;
                assets.push(json!({
                    "kind": kind,
                    "name": file,
                    "document": serde_json::from_str::<Value>(&text)
                        .unwrap_or(Value::String(text)),
                }));
            }
        }
        Ok(json!({
            "format": "agentflow.authoring-project-bundle.experimental",
            "format_version": PROJECT_FORMAT_VERSION,
            "manifest": self.manifest.to_public_json(),
            "assets": assets,
        }))
    }

    /// Imports an inline bundle through the exact existing on-disk staging and
    /// atomic `import_bundle` path. Inline transport never bypasses asset,
    /// reference or dependency admission.
    pub fn import_inline_bundle(
        bundle: &Value,
        staging_root: impl AsRef<Path>,
        target: impl AsRef<Path>,
    ) -> Result<Self, CompositionError> {
        if bundle.get("format").and_then(Value::as_str)
            != Some("agentflow.authoring-project-bundle.experimental")
            || bundle.get("format_version").and_then(Value::as_u64) != Some(PROJECT_FORMAT_VERSION)
        {
            return Err(CompositionError::new(
                "project_manifest_rejected",
                "unsupported inline authoring-project bundle",
            ));
        }
        let manifest_value = bundle.get("manifest").ok_or_else(|| {
            CompositionError::new("project_manifest_rejected", "missing inline manifest")
        })?;
        let manifest_text = serde_json::to_string(manifest_value).map_err(|error| {
            CompositionError::new("project_manifest_rejected", error.to_string())
        })?;
        let manifest = ProjectManifest::parse(&manifest_text)?;
        let expected = manifest_asset_groups(&manifest)
            .into_iter()
            .flat_map(|(kind, _, files)| {
                files
                    .iter()
                    .map(|file| (kind.to_owned(), file.clone()))
                    .collect::<Vec<_>>()
            })
            .collect::<BTreeSet<_>>();
        let rows = bundle
            .get("assets")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                CompositionError::new("project_manifest_rejected", "missing inline assets")
            })?;
        let staging_root = staging_root.as_ref();
        if staging_root.exists()
            && fs::read_dir(staging_root).is_ok_and(|entries| entries.count() > 0)
        {
            return Err(CompositionError::new(
                "project_exists",
                format!(
                    "inline staging directory {} is not empty",
                    staging_root.display()
                ),
            ));
        }
        let mut staging = Self::create(staging_root, &manifest.name)?;
        let mut seen = BTreeSet::new();
        let result = (|| -> Result<(), CompositionError> {
            for row in rows {
                let kind = row.get("kind").and_then(Value::as_str).ok_or_else(|| {
                    CompositionError::new("project_asset_rejected", "inline asset kind is missing")
                })?;
                let file = row.get("name").and_then(Value::as_str).ok_or_else(|| {
                    CompositionError::new("project_asset_rejected", "inline asset name is missing")
                })?;
                let identity = (kind.to_owned(), file.to_owned());
                if !expected.contains(&identity) || !seen.insert(identity) {
                    return Err(CompositionError::new(
                        "project_asset_rejected",
                        format!("inline asset {kind}/{file} is duplicate or outside the manifest"),
                    ));
                }
                let (directory, suffix) = asset_location(kind)?;
                let stem = file.strip_suffix(&format!(".{suffix}")).unwrap_or(file);
                let file_name = require_safe_file(stem, suffix)?;
                let document = row.get("document").ok_or_else(|| {
                    CompositionError::new(
                        "project_asset_rejected",
                        "inline asset document is missing",
                    )
                })?;
                let text = document
                    .as_str()
                    .map_or_else(|| document.to_string(), str::to_owned);
                check_size(&text)?;
                staging.write_file(directory, &file_name, &text)?;
            }
            if seen != expected {
                return Err(CompositionError::new(
                    "project_file_missing",
                    "inline bundle does not cover every manifest asset",
                ));
            }
            staging.manifest = manifest;
            staging.write_manifest()?;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = fs::remove_dir_all(staging_root);
            return Err(error);
        }
        let imported = Self::import_bundle(staging_root, target);
        let _ = fs::remove_dir_all(staging_root);
        imported
    }

    /// Exports the authoring tree into another controlled directory, going
    /// through file validation. No runtime data is exported.
    ///
    /// # Errors
    /// Destination or validation failures.
    pub fn export_bundle(
        &self,
        destination: impl AsRef<Path>,
    ) -> Result<PathBuf, CompositionError> {
        let destination = destination.as_ref().to_path_buf();
        if destination.exists() {
            return Err(CompositionError::new(
                "project_exists",
                format!("export destination {} exists", destination.display()),
            ));
        }
        let mut exported = AuthoringProject::create(&destination, &self.manifest.name)?;
        for file in &self.manifest.workflows {
            let text = self.read_file(WORKFLOWS_DIR, file)?;
            let stem = file.strip_suffix(".workflow.json").unwrap_or(file);
            exported.save_workflow(stem, &text)?;
        }
        for file in self.manifest.modules.clone() {
            let text = self.read_file(MODULES_DIR, &file)?;
            let stem = file.strip_suffix(".module.json").unwrap_or(&file);
            exported.save_module(stem, &text)?;
        }
        for file in &self.manifest.orchestrations {
            let text = self.read_file(ORCHESTRATIONS_DIR, file)?;
            let stem = file.strip_suffix(".orchestration.json").unwrap_or(file);
            exported.save_orchestration(stem, &text)?;
        }
        for file in &self.manifest.harnesses {
            let text = self.read_file(HARNESSES_DIR, file)?;
            let stem = file.strip_suffix(".harness.json").unwrap_or(file);
            exported.save_harness(stem, &text)?;
        }
        for file in &self.manifest.agents {
            let text = self.read_file(AGENTS_DIR, file)?;
            let stem = file.strip_suffix(".agent.json").unwrap_or(file);
            exported.save_agent(stem, &text)?;
        }
        for file in &self.manifest.skills {
            let text = self.read_file(SKILLS_DIR, file)?;
            let stem = file.strip_suffix(".skill.json").unwrap_or(file);
            // Import-time validation: the full skill contract must re-admit
            // before the exported copy accepts it.
            exported.save_skill(stem, &text)?;
        }
        for file in &self.manifest.profiles {
            let text = self.read_file(PROFILES_DIR, file)?;
            let stem = file.strip_suffix(".profile.json").unwrap_or(file);
            save_adapter_asset(&mut exported, stem, &text)?;
        }
        for file in &self.manifest.run_configs {
            let text = self.read_file(RUNS_DIR, file)?;
            let stem = file.strip_suffix(".runconfig.json").unwrap_or(file);
            exported.save_run_config(stem, &text)?;
        }
        Ok(destination)
    }

    /// Imports a previously exported bundle into a new project root.
    ///
    /// # Errors
    /// Source validation or destination failures.
    pub fn import_bundle(
        source: impl AsRef<Path>,
        target: impl AsRef<Path>,
    ) -> Result<Self, CompositionError> {
        let source = source.as_ref();
        let manifest_text = fs::read_to_string(source.join(MANIFEST_FILE)).map_err(|error| {
            CompositionError::new("project_manifest_rejected", error.to_string())
        })?;
        let manifest = ProjectManifest::parse(&manifest_text)?;
        let target = target.as_ref();
        if target.exists() && fs::read_dir(target).is_ok_and(|entries| entries.count() > 0) {
            return Err(CompositionError::new(
                "project_exists",
                format!("import target {} is not empty", target.display()),
            ));
        }
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)
            .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
        let target_name = target
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                CompositionError::new(
                    "project_path_rejected",
                    "import target must have a directory name",
                )
            })?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.subsec_nanos());
        let staging = parent.join(format!(
            ".{target_name}.round27-import-{}-{nonce}",
            std::process::id()
        ));
        if staging.exists() {
            return Err(CompositionError::new(
                "project_exists",
                format!("import staging directory {} exists", staging.display()),
            ));
        }
        let mut project = Self::create(&staging, &manifest.name)?;
        let imported =
            (|| -> Result<(), CompositionError> {
                for file in manifest.workflows {
                    let text = fs::read_to_string(source.join(WORKFLOWS_DIR).join(&file)).map_err(
                        |error| CompositionError::new("project_file_missing", error.to_string()),
                    )?;
                    let stem = file.strip_suffix(".workflow.json").unwrap_or(&file);
                    project.save_workflow(stem, &text)?;
                }
                for file in manifest.modules {
                    let text = fs::read_to_string(source.join(MODULES_DIR).join(&file)).map_err(
                        |error| CompositionError::new("project_file_missing", error.to_string()),
                    )?;
                    let stem = file.strip_suffix(".module.json").unwrap_or(&file);
                    project.save_module(stem, &text)?;
                }
                for file in manifest.orchestrations {
                    let text = fs::read_to_string(source.join(ORCHESTRATIONS_DIR).join(&file))
                        .map_err(|error| {
                            CompositionError::new("project_file_missing", error.to_string())
                        })?;
                    let stem = file.strip_suffix(".orchestration.json").unwrap_or(&file);
                    project.save_orchestration(stem, &text)?;
                }
                for file in manifest.harnesses {
                    let text = fs::read_to_string(source.join(HARNESSES_DIR).join(&file)).map_err(
                        |error| CompositionError::new("project_file_missing", error.to_string()),
                    )?;
                    let stem = file.strip_suffix(".harness.json").unwrap_or(&file);
                    project.save_harness(stem, &text)?;
                }
                for file in manifest.agents {
                    let text = fs::read_to_string(source.join(AGENTS_DIR).join(&file)).map_err(
                        |error| CompositionError::new("project_file_missing", error.to_string()),
                    )?;
                    let stem = file.strip_suffix(".agent.json").unwrap_or(&file);
                    project.save_agent(stem, &text)?;
                }
                for file in manifest.skills {
                    let text = fs::read_to_string(source.join(SKILLS_DIR).join(&file)).map_err(
                        |error| CompositionError::new("project_file_missing", error.to_string()),
                    )?;
                    let stem = file.strip_suffix(".skill.json").unwrap_or(&file);
                    // Import-time validation: content, dependencies, ports and the
                    // embedded module must re-admit; a rejected skill aborts before
                    // any partial commit is left behind.
                    project.save_skill(stem, &text)?;
                }
                for file in manifest.profiles {
                    let text = fs::read_to_string(source.join(PROFILES_DIR).join(&file)).map_err(
                        |error| CompositionError::new("project_file_missing", error.to_string()),
                    )?;
                    let stem = file.strip_suffix(".profile.json").unwrap_or(&file);
                    save_adapter_asset(&mut project, stem, &text)?;
                }
                for file in manifest.run_configs {
                    let text =
                        fs::read_to_string(source.join(RUNS_DIR).join(&file)).map_err(|error| {
                            CompositionError::new("project_file_missing", error.to_string())
                        })?;
                    let stem = file.strip_suffix(".runconfig.json").unwrap_or(&file);
                    project.save_run_config(stem, &text)?;
                }
                project.check_references()?;
                project.admit_dependencies()?;
                Ok(())
            })();
        if let Err(error) = imported {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
        // The target is either absent or an empty directory. Only the fully
        // validated staging tree reaches this publication step. This is an
        // author-asset transaction, not a claim of durable runtime atomicity.
        if target.exists() {
            fs::remove_dir(target).map_err(|error| {
                CompositionError::new("project_dir_unwritable", error.to_string())
            })?;
        }
        if let Err(error) = fs::rename(&staging, target) {
            if !target.exists() {
                let _ = fs::create_dir(target);
            }
            let _ = fs::remove_dir_all(&staging);
            return Err(CompositionError::new(
                "project_dir_unwritable",
                error.to_string(),
            ));
        }
        Self::open(target)
    }

    fn write_manifest(&self) -> Result<(), CompositionError> {
        fs::write(
            self.root.join(MANIFEST_FILE),
            self.manifest.to_json().to_string(),
        )
        .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))
    }

    fn write_file(
        &self,
        directory: &str,
        file_name: &str,
        text: &str,
    ) -> Result<PathBuf, CompositionError> {
        let dir = self.root.join(directory);
        fs::create_dir_all(&dir)
            .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
        let path = dir.join(file_name);
        fs::write(&path, text)
            .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
        Ok(path)
    }

    fn read_file(&self, directory: &str, file_name: &str) -> Result<String, CompositionError> {
        let path = self.root.join(directory).join(file_name);
        let text = fs::read_to_string(&path)
            .map_err(|error| CompositionError::new("project_file_missing", error.to_string()))?;
        check_size(&text)?;
        Ok(text)
    }
}

fn manifest_asset_groups(
    manifest: &ProjectManifest,
) -> Vec<(&'static str, &'static str, &Vec<String>)> {
    vec![
        ("workflow", WORKFLOWS_DIR, &manifest.workflows),
        ("module", MODULES_DIR, &manifest.modules),
        (
            "orchestration",
            ORCHESTRATIONS_DIR,
            &manifest.orchestrations,
        ),
        ("harness", HARNESSES_DIR, &manifest.harnesses),
        ("agent", AGENTS_DIR, &manifest.agents),
        ("skill", SKILLS_DIR, &manifest.skills),
        ("profile", PROFILES_DIR, &manifest.profiles),
        ("run_config", RUNS_DIR, &manifest.run_configs),
    ]
}

fn save_adapter_asset(
    project: &mut AuthoringProject,
    stem: &str,
    text: &str,
) -> Result<PathBuf, CompositionError> {
    let document: Value = serde_json::from_str(text)
        .map_err(|error| CompositionError::new("project_asset_rejected", error.to_string()))?;
    match document.get("format").and_then(Value::as_str) {
        Some(crate::adapter_profile::PROFILE_FORMAT) => project.save_profile(stem, text),
        Some(crate::extension::PROVIDER_FORMAT) => project.save_provider(stem, text),
        Some(crate::extension::TOOL_DEFINITION_FORMAT) => project.save_tool(stem, text),
        _ => Err(CompositionError::new(
            "project_asset_rejected",
            format!("adapter asset {stem} has an unknown format"),
        )),
    }
}

/// Summary of a project-wide reference check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReferenceReport {
    /// Workflow file name → number of component bindings resolved.
    pub workflow_checks: Vec<(String, usize)>,
    /// Number of validated module files.
    pub module_count: usize,
    /// Number of validated reusable skill files.
    pub skill_count: usize,
    /// Number of validated declarative orchestration files.
    pub orchestration_count: usize,
}

fn reference_keys(kind: &str) -> &'static [&'static str] {
    match kind {
        "harness" => &["harness", "harness_id"],
        "module" => &["module"],
        "skill" => &["skill", "module"],
        "profile" => &["profile", "profile_id"],
        "agent" => &["agent", "definition"],
        "orchestration" => &["orchestration"],
        "workflow" => &["workflow"],
        _ => &[],
    }
}

fn file_stem(file: &str) -> &str {
    file.split('.').next().unwrap_or(file)
}

fn json_mentions(value: &Value, key: &str, name: &str) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(field, child)| {
            (field == key && child.as_str() == Some(name)) || json_mentions(child, key, name)
        }),
        Value::Array(rows) => rows.iter().any(|row| json_mentions(row, key, name)),
        _ => false,
    }
}

fn json_values(value: &Value, key: &str) -> Vec<String> {
    let mut found = Vec::new();
    collect_values(value, key, &mut found);
    found
}

fn collect_values(value: &Value, key: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (field, child) in map {
                if field == key {
                    if let Some(text) = child.as_str() {
                        found.push(text.to_owned());
                    }
                }
                collect_values(child, key, found);
            }
        }
        Value::Array(rows) => {
            for row in rows {
                collect_values(row, key, found);
            }
        }
        _ => {}
    }
}

fn cycle_from(
    start: &str,
    edges: &[(String, String)],
    stack: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
) -> bool {
    if !seen.insert(start.to_owned()) {
        return stack.contains(&start.to_owned());
    }
    stack.push(start.to_owned());
    for (from, to) in edges {
        if from == start && cycle_from(to, edges, stack, seen) {
            return true;
        }
    }
    stack.pop();
    false
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn asset_location(kind: &str) -> Result<(&'static str, &'static str), CompositionError> {
    match kind {
        "harness" => Ok((HARNESSES_DIR, "harness.json")),
        "agent" => Ok((AGENTS_DIR, "agent.json")),
        "profile" | "provider" | "tool" => Ok((PROFILES_DIR, "profile.json")),
        "run_config" => Ok((RUNS_DIR, "runconfig.json")),
        "workflow" => Ok((WORKFLOWS_DIR, "workflow.json")),
        "module" => Ok((MODULES_DIR, "module.json")),
        "skill" => Ok((SKILLS_DIR, "skill.json")),
        "orchestration" => Ok((ORCHESTRATIONS_DIR, "orchestration.json")),
        other => Err(CompositionError::new(
            "project_asset_rejected",
            format!("unknown asset kind {other}"),
        )),
    }
}

fn require_object_format(text: &str, format: &str, what: &str) -> Result<(), CompositionError> {
    check_size(text)?;
    let value: Value = serde_json::from_str(text)
        .map_err(|error| CompositionError::new("project_asset_rejected", error.to_string()))?;
    let object = value.as_object().ok_or_else(|| {
        CompositionError::new(
            "project_asset_rejected",
            format!("{what} must be an object"),
        )
    })?;
    if object.get("format").and_then(Value::as_str) != Some(format) {
        return Err(CompositionError::new(
            "project_asset_rejected",
            format!("{what} format is not {format}"),
        ));
    }
    Ok(())
}

fn require_string_field(text: &str, key: &str) -> Result<(), CompositionError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| CompositionError::new("project_asset_rejected", error.to_string()))?;
    let present = value
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty());
    if present {
        Ok(())
    } else {
        Err(CompositionError::new(
            "project_asset_rejected",
            format!("run configuration is missing {key}"),
        ))
    }
}

fn check_size(text: &str) -> Result<(), CompositionError> {
    if text.len() as u64 > MAX_PROJECT_FILE_BYTES {
        return Err(CompositionError::new(
            "project_file_too_large",
            format!("file exceeds {MAX_PROJECT_FILE_BYTES} bytes"),
        ));
    }
    Ok(())
}

/// Whether a project or asset token is safe to join under the operator root.
#[must_use]
pub fn safe_project_token(token: &str) -> bool {
    safe_token(token)
}

fn safe_token(token: &str) -> bool {
    !token.is_empty()
        && token != "."
        && token != ".."
        && !token.contains(['/', '\\'])
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

fn require_safe_file(name: &str, suffix: &str) -> Result<String, CompositionError> {
    if !safe_token(name) {
        return Err(CompositionError::new(
            "project_path_rejected",
            format!("unsafe file name {name:?}"),
        ));
    }
    Ok(format!("{name}.{suffix}"))
}

fn list_dir_safe(dir: &Path, suffix: &str) -> Result<Vec<String>, CompositionError> {
    let mut files = Vec::new();
    if !dir.exists() {
        return Ok(files);
    }
    for entry in fs::read_dir(dir)
        .map_err(|error| CompositionError::new("project_dir_unreadable", error.to_string()))?
    {
        let entry = entry
            .map_err(|error| CompositionError::new("project_dir_unreadable", error.to_string()))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(&format!(".{suffix}")) && safe_token(&name) {
            files.push(name);
        }
    }
    files.sort();
    Ok(files)
}

fn list_subdirs(dir: &Path) -> Result<Vec<String>, CompositionError> {
    let mut names = Vec::new();
    if !dir.exists() {
        return Ok(names);
    }
    for entry in fs::read_dir(dir)
        .map_err(|error| CompositionError::new("project_dir_unreadable", error.to_string()))?
    {
        let entry = entry
            .map_err(|error| CompositionError::new("project_dir_unreadable", error.to_string()))?;
        if entry
            .file_type()
            .map_err(|error| CompositionError::new("project_dir_unreadable", error.to_string()))?
            .is_dir()
        {
            let name = entry.file_name().to_string_lossy().to_string();
            if safe_token(&name) {
                names.push(name);
            }
        }
    }
    names.sort();
    Ok(names)
}

fn copy_dir_contents(source: &Path, target: &Path) -> Result<(), CompositionError> {
    fs::create_dir_all(target)
        .map_err(|error| CompositionError::new("project_dir_unwritable", error.to_string()))?;
    if !source.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(source)
        .map_err(|error| CompositionError::new("project_dir_unreadable", error.to_string()))?
    {
        let entry = entry
            .map_err(|error| CompositionError::new("project_dir_unreadable", error.to_string()))?;
        let destination = target.join(entry.file_name());
        if entry
            .file_type()
            .map_err(|error| CompositionError::new("project_dir_unreadable", error.to_string()))?
            .is_file()
        {
            fs::copy(entry.path(), &destination).map_err(|error| {
                CompositionError::new("project_dir_unwritable", error.to_string())
            })?;
        }
    }
    Ok(())
}
