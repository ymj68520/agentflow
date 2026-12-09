//! Development-acceptance evidence publication.
//!
//! This module binds ledger, sidecar and manifest bytes to one evidence
//! generation and publishes them by renaming a run-owned staging directory to
//! a `.published` directory after a local digest check. It is not a Durable
//! Store, not a journal append, and not a power-loss durability proof.
//! `File::sync_all` and `rename` are used only as local consistency measures.
//!
//! Consumers must pass an explicit generation id. There is no `latest` alias
//! and no constructor that marks a generation published without `publish`.
//!
//! Identity:
//! `eev-launch:{case_id}:{role}:{case_local_sequence}`
//! Sequence allocation is per case. A PID is an observation, never the key.

use crate::eev::{EvidenceEpochError, EvidenceEpochViolation as Eev};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const GENERATION_SCHEMA: &str = "evidence-epoch-generation-v1";
pub const LEDGER_SCHEMA: &str = "evidence-epoch-ledger-v1";
pub const BINDING_SCHEMA: &str = "evidence-epoch-binding-v1";
pub const MANIFEST_SCHEMA: &str = "evidence-epoch-manifest-v1";
pub const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
pub const LOCAL_CLAIM: &str = "LOCAL_EVIDENCE_PUBLICATION_CONSISTENCY_ONLY";

const RESERVED: &[&str] = &[
    "manifest.json",
    "generation.json",
    "ledger.json",
    "sidecar.json",
    "publication.status",
    "residual.json",
    "input-manifest.json",
];

/// Local publication state. `Validated` is not consumable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicationStatus {
    Collecting,
    Validating,
    Validated,
    Published,
    Rejected,
    Incomplete,
}

impl PublicationStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Collecting => "COLLECTING",
            Self::Validating => "VALIDATING",
            Self::Validated => "VALIDATED",
            Self::Published => "PUBLISHED",
            Self::Rejected => "REJECTED",
            Self::Incomplete => "INCOMPLETE",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "COLLECTING" => Self::Collecting,
            "VALIDATING" => Self::Validating,
            "VALIDATED" => Self::Validated,
            "PUBLISHED" => Self::Published,
            "REJECTED" => Self::Rejected,
            "INCOMPLETE" => Self::Incomplete,
            _ => return None,
        })
    }
}

/// Deterministic pipeline points used by partial-failure tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailurePoint {
    BeforeStaging,
    AfterStaging,
    AfterFirstLaunch,
    BeforeChildExit,
    AfterRawCapture,
    DuringLedgerWrite,
    LedgerWithoutSidecar,
    DuringSidecarWrite,
    BeforeOracleCompare,
    AfterOracleCompare,
    DuringValidator,
    BeforeManifest,
    DuringManifestWrite,
    BeforeFinalDigestCheck,
    BeforePublishMarker,
    Republish,
}

impl FailurePoint {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeStaging => "PF-01",
            Self::AfterStaging => "PF-02",
            Self::AfterFirstLaunch => "PF-03",
            Self::BeforeChildExit => "PF-04",
            Self::AfterRawCapture => "PF-05",
            Self::DuringLedgerWrite => "PF-06",
            Self::LedgerWithoutSidecar => "PF-07",
            Self::DuringSidecarWrite => "PF-08",
            Self::BeforeOracleCompare => "PF-09",
            Self::AfterOracleCompare => "PF-10",
            Self::DuringValidator => "PF-11",
            Self::BeforeManifest => "PF-12",
            Self::DuringManifestWrite => "PF-13",
            Self::BeforeFinalDigestCheck => "PF-14",
            Self::BeforePublishMarker => "PF-15",
            Self::Republish => "PF-16",
        }
    }

    const fn diagnostic(self) -> Eev {
        match self {
            Self::BeforeStaging | Self::BeforeChildExit | Self::BeforeFinalDigestCheck => {
                Eev::PublishInterrupted
            }
            Self::AfterStaging | Self::BeforePublishMarker => Eev::ResidualStagingMarkedPublished,
            Self::AfterFirstLaunch | Self::AfterRawCapture | Self::AfterOracleCompare => {
                Eev::FailureLeftFalsePass
            }
            Self::DuringLedgerWrite | Self::BeforeManifest | Self::DuringManifestWrite => {
                Eev::IncompleteManifestConsumed
            }
            Self::LedgerWithoutSidecar | Self::DuringSidecarWrite => {
                Eev::PartialLedgerWithoutSidecar
            }
            Self::BeforeOracleCompare | Self::DuringValidator => Eev::ValidatorSkipped,
            Self::Republish => Eev::RepublishReusedIdentity,
        }
    }
}

/// Per-case sequence source. There is no process-global counter and no reset.
#[derive(Debug, Default)]
pub struct CaseLocalSequencer {
    next: BTreeMap<String, u32>,
}

impl CaseLocalSequencer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Next sequence for `case_id`, starting at 1. Other cases do not affect it.
    pub fn next_sequence(&mut self, case_id: &str) -> Result<u32, EvidenceEpochError> {
        validate_token(case_id, "case_id")?;
        let slot = self.next.entry(case_id.to_string()).or_insert(0);
        *slot = slot.checked_add(1).ok_or_else(|| {
            EvidenceEpochError::new(Eev::CaseLocalCounterReinitialized, "sequence overflow")
        })?;
        Ok(*slot)
    }
}

/// Inputs that identify one acceptance run. Git HEAD alone is rejected.
#[derive(Debug, Clone)]
pub struct GenerationSpec {
    generation_id: String,
    source_revision: String,
    source_tree_identity: String,
    toolchain_identity: String,
    acceptance_run_identity: String,
    input_manifest_digest: String,
    failure: Option<FailurePoint>,
}

impl GenerationSpec {
    pub fn try_new(
        generation_id: &str,
        source_revision: &str,
        source_tree_identity: &str,
        toolchain_identity: &str,
        acceptance_run_identity: &str,
        input_manifest_digest: &str,
    ) -> Result<Self, EvidenceEpochError> {
        validate_generation_id(generation_id)?;
        if source_revision.is_empty() || source_revision.contains(['\n', '\r']) {
            return Err(EvidenceEpochError::new(
                Eev::HeadOnlySourceIdentityRejected,
                "source revision missing",
            ));
        }
        if !is_sha256_hex(source_tree_identity) {
            return Err(EvidenceEpochError::new(
                Eev::SourceTreeIdentityMissing,
                "source tree identity must be 64 hex chars",
            ));
        }
        if source_tree_identity == source_revision || source_revision.len() == 64 {
            return Err(EvidenceEpochError::new(
                Eev::HeadOnlySourceIdentityRejected,
                "source tree identity must not be the git revision",
            ));
        }
        if !is_sha256_hex(input_manifest_digest) {
            return Err(EvidenceEpochError::new(
                Eev::SourceTreeIdentityMissing,
                "input manifest digest must be 64 hex chars",
            ));
        }
        if toolchain_identity.is_empty() || acceptance_run_identity.is_empty() {
            return Err(EvidenceEpochError::new(
                Eev::MissingGenerationId,
                "toolchain and run identity are required",
            ));
        }
        Ok(Self {
            generation_id: generation_id.to_string(),
            source_revision: source_revision.to_string(),
            source_tree_identity: source_tree_identity.to_string(),
            toolchain_identity: toolchain_identity.to_string(),
            acceptance_run_identity: acceptance_run_identity.to_string(),
            input_manifest_digest: input_manifest_digest.to_string(),
            failure: None,
        })
    }

    #[must_use]
    pub fn with_failure(mut self, point: FailurePoint) -> Self {
        self.failure = Some(point);
        self
    }

    #[must_use]
    pub fn generation_id(&self) -> &str {
        &self.generation_id
    }
}

/// One real process observation. The logical id does not contain the PID.
#[derive(Debug, Clone)]
pub struct LaunchObservation {
    case_id: String,
    scenario_id: String,
    process_role: String,
    case_local_sequence: u32,
    logical_launch_id: String,
    child_pid: u32,
    input_digest: String,
    raw_stdout: String,
    raw_stderr: String,
    raw_stdout_digest: String,
    raw_stderr_digest: String,
    exit_status: i32,
}

impl LaunchObservation {
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        case_id: &str,
        scenario_id: &str,
        process_role: &str,
        case_local_sequence: u32,
        child_pid: u32,
        input_digest: &str,
        raw_stdout: &str,
        raw_stderr: &str,
        exit_status: i32,
    ) -> Result<Self, EvidenceEpochError> {
        validate_token(case_id, "case_id")?;
        validate_token(scenario_id, "scenario_id")?;
        validate_token(process_role, "process_role")?;
        if case_local_sequence == 0 {
            return Err(EvidenceEpochError::new(
                Eev::CaseLocalCounterReinitialized,
                "case-local sequence starts at 1",
            ));
        }
        if !is_sha256_hex(input_digest) {
            return Err(EvidenceEpochError::new(
                Eev::RawOutputDigestMismatch,
                "input digest must be 64 hex chars",
            ));
        }
        let logical_launch_id = logical_launch_id(case_id, process_role, case_local_sequence)?;
        if logical_launch_id == child_pid.to_string()
            || logical_launch_id.contains("pid=")
            || logical_launch_id.contains("global")
        {
            return Err(EvidenceEpochError::new(
                Eev::PidUsedAsStableIdentity,
                "logical launch id must not carry a pid or global sequence",
            ));
        }
        let raw_stdout_digest = sha256_hex(raw_stdout.as_bytes());
        let raw_stderr_digest = sha256_hex(raw_stderr.as_bytes());
        Ok(Self {
            case_id: case_id.to_string(),
            scenario_id: scenario_id.to_string(),
            process_role: process_role.to_string(),
            case_local_sequence,
            logical_launch_id,
            child_pid,
            input_digest: input_digest.to_string(),
            raw_stdout: raw_stdout.to_string(),
            raw_stderr: raw_stderr.to_string(),
            raw_stdout_digest,
            raw_stderr_digest,
            exit_status,
        })
    }

    #[must_use]
    pub fn logical_launch_id(&self) -> &str {
        &self.logical_launch_id
    }

    #[must_use]
    pub const fn child_pid(&self) -> u32 {
        self.child_pid
    }

    #[must_use]
    pub fn case_id(&self) -> &str {
        &self.case_id
    }
}

/// A logical assertion that references an existing launch. It cannot create one.
#[derive(Debug, Clone)]
pub struct AssertionObservation {
    case_id: String,
    assertion_role: String,
    logical_launch_id: String,
    assertion_local_sequence: u32,
    assertion_id: String,
    expected: String,
    actual: String,
    shared_execution_group: Option<String>,
}

impl AssertionObservation {
    pub fn try_new(
        case_id: &str,
        assertion_role: &str,
        logical_launch_id: &str,
        assertion_local_sequence: u32,
        expected: &str,
        actual: &str,
        shared_execution_group: Option<&str>,
    ) -> Result<Self, EvidenceEpochError> {
        validate_token(case_id, "case_id")?;
        validate_token(assertion_role, "assertion_role")?;
        if assertion_local_sequence == 0 || expected.is_empty() || actual.is_empty() {
            return Err(EvidenceEpochError::new(
                Eev::MissingActual,
                "assertion sequence, expected and actual are required",
            ));
        }
        if !logical_launch_id.starts_with("eev-launch:") {
            return Err(EvidenceEpochError::new(
                Eev::AssertionLaunchMismatch,
                "assertion must cite an eev-launch id",
            ));
        }
        let assertion_id = assertion_identity(case_id, assertion_role, assertion_local_sequence)?;
        Ok(Self {
            case_id: case_id.to_string(),
            assertion_role: assertion_role.to_string(),
            logical_launch_id: logical_launch_id.to_string(),
            assertion_local_sequence,
            assertion_id,
            expected: expected.to_string(),
            actual: actual.to_string(),
            shared_execution_group: shared_execution_group.map(str::to_string),
        })
    }

    #[must_use]
    pub fn assertion_id(&self) -> &str {
        &self.assertion_id
    }
}

/// Run-owned staging publisher. Fields stay private so a published generation
/// cannot be minted by a struct literal.
#[derive(Debug)]
pub struct EvidencePublisher {
    root: PathBuf,
    spec: GenerationSpec,
    staging: PathBuf,
    status: PublicationStatus,
    launches: Vec<LaunchObservation>,
    assertions: Vec<AssertionObservation>,
    staged: BTreeMap<String, Vec<u8>>,
    case_sequence: BTreeMap<String, u32>,
    failure: Option<FailurePoint>,
    input_staged: bool,
    sealed: bool,
}

impl EvidencePublisher {
    /// Opens a new staging directory. Fails if the generation id is already used.
    pub fn open(root: &Path, spec: GenerationSpec) -> Result<Self, EvidenceEpochError> {
        if spec.failure == Some(FailurePoint::BeforeStaging) {
            return Err(EvidenceEpochError::new(
                FailurePoint::BeforeStaging.diagnostic(),
                "PF-01 staging was not created",
            ));
        }
        if spec.failure == Some(FailurePoint::Republish) {
            return Err(EvidenceEpochError::new(
                Eev::RepublishReusedIdentity,
                "republish requested before a new generation id",
            ));
        }
        refuse_symlink(root, Eev::HistoricalArtifactRewrite)?;
        let runs = root.join("runs");
        match fs::create_dir(&runs) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(EvidenceEpochError::new(
                    Eev::PublishInterrupted,
                    error.to_string(),
                ));
            }
        }
        refuse_symlink(&runs, Eev::HistoricalArtifactRewrite)?;
        let staging = runs.join(format!("{}.staging", spec.generation_id));
        let published_path = runs.join(format!("{}.published", spec.generation_id));
        if published_path.exists() {
            return Err(EvidenceEpochError::new(
                Eev::RepublishReusedIdentity,
                "published generation already exists",
            ));
        }
        if staging.exists() {
            return Err(EvidenceEpochError::new(
                Eev::ConcurrentGenerationCollision,
                "staging generation already exists",
            ));
        }
        match fs::create_dir(&staging) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(EvidenceEpochError::new(
                    Eev::ConcurrentGenerationCollision,
                    "concurrent create_dir collision",
                ));
            }
            Err(error) => {
                return Err(EvidenceEpochError::new(
                    Eev::PublishInterrupted,
                    error.to_string(),
                ));
            }
        }
        let mut publisher = Self {
            root: root.to_path_buf(),
            spec,
            staging,
            status: PublicationStatus::Collecting,
            launches: Vec::new(),
            assertions: Vec::new(),
            staged: BTreeMap::new(),
            case_sequence: BTreeMap::new(),
            failure: None,
            input_staged: false,
            sealed: false,
        };
        publisher.write_status_file()?;
        publisher.write_generation_file()?;
        if publisher.spec.failure == Some(FailurePoint::AfterStaging) {
            publisher.fail_closed(FailurePoint::AfterStaging)?;
        }
        Ok(publisher)
    }

    pub fn arm_failure(&mut self, point: FailurePoint) -> Result<(), EvidenceEpochError> {
        if matches!(
            point,
            FailurePoint::BeforeStaging | FailurePoint::AfterStaging | FailurePoint::Republish
        ) {
            return Err(EvidenceEpochError::new(
                Eev::PublishInterrupted,
                "that failure point is armed on GenerationSpec before open",
            ));
        }
        self.failure = Some(point);
        Ok(())
    }

    pub fn stage_input_manifest(&mut self, body: &str) -> Result<(), EvidenceEpochError> {
        let digest = sha256_hex(body.as_bytes());
        if digest != self.spec.input_manifest_digest {
            return Err(EvidenceEpochError::new(
                Eev::SourceTreeIdentityMismatch,
                "input manifest digest does not match the generation spec",
            ));
        }
        self.write_new("input-manifest.json", body.as_bytes())?;
        self.input_staged = true;
        Ok(())
    }

    pub fn stage_bytes(&mut self, name: &str, bytes: &[u8]) -> Result<(), EvidenceEpochError> {
        validate_artifact_name(name)?;
        if RESERVED.contains(&name) {
            return Err(EvidenceEpochError::new(
                Eev::ReservedArtifactNameRejected,
                "publisher-owned artifact name",
            ));
        }
        if self.staged.contains_key(name) {
            return Err(EvidenceEpochError::new(
                Eev::ArtifactReplacedAfterPublish,
                "artifact staged twice",
            ));
        }
        self.write_new(name, bytes)?;
        self.staged.insert(name.to_string(), bytes.to_vec());
        Ok(())
    }

    pub fn record_launch(&mut self, launch: &LaunchObservation) -> Result<(), EvidenceEpochError> {
        self.note_child_running()?;
        let expected = self
            .case_sequence
            .get(&launch.case_id)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| {
                EvidenceEpochError::new(Eev::CaseLocalCounterReinitialized, "sequence overflow")
            })?;
        if launch.case_local_sequence != expected {
            return Err(EvidenceEpochError::new(
                Eev::CaseLocalCounterReinitialized,
                "case-local sequence is not contiguous from 1",
            ));
        }
        if self
            .launches
            .iter()
            .any(|existing| existing.logical_launch_id == launch.logical_launch_id)
        {
            return Err(EvidenceEpochError::new(
                Eev::DuplicateLogicalLaunchId,
                "duplicate logical launch id",
            ));
        }
        self.case_sequence
            .insert(launch.case_id.clone(), launch.case_local_sequence);
        self.launches.push(launch.clone());
        if self.failure == Some(FailurePoint::AfterFirstLaunch) && self.launches.len() == 1 {
            self.fail_closed(FailurePoint::AfterFirstLaunch)?;
        }
        if self.failure == Some(FailurePoint::AfterRawCapture) {
            self.fail_closed(FailurePoint::AfterRawCapture)?;
        }
        Ok(())
    }

    /// Records that a child is still running. Armed PF-04 fails closed.
    pub fn note_child_running(&mut self) -> Result<(), EvidenceEpochError> {
        if self.failure == Some(FailurePoint::BeforeChildExit) {
            self.fail_closed(FailurePoint::BeforeChildExit)?;
        }
        Ok(())
    }

    pub fn record_assertion(
        &mut self,
        assertion: &AssertionObservation,
    ) -> Result<(), EvidenceEpochError> {
        if !self
            .launches
            .iter()
            .any(|launch| launch.logical_launch_id == assertion.logical_launch_id)
        {
            return Err(EvidenceEpochError::new(
                Eev::AssertionMintsLaunch,
                "assertion cannot create a launch",
            ));
        }
        if self
            .assertions
            .iter()
            .any(|existing| existing.assertion_id == assertion.assertion_id)
        {
            return Err(EvidenceEpochError::new(
                Eev::DuplicateLogicalLaunchId,
                "duplicate assertion id",
            ));
        }
        self.assertions.push(assertion.clone());
        Ok(())
    }

    /// Seals a validated, still-unpublished generation.
    pub fn seal(&mut self) -> Result<(), EvidenceEpochError> {
        if self.sealed {
            return Ok(());
        }
        self.status = PublicationStatus::Validating;
        self.write_status_file()?;
        self.fail_if(FailurePoint::BeforeOracleCompare)?;
        if self
            .assertions
            .iter()
            .any(|assertion| assertion.actual.is_empty())
        {
            return Err(EvidenceEpochError::new(
                Eev::MissingActual,
                "assertion actual is empty",
            ));
        }
        self.fail_if(FailurePoint::AfterOracleCompare)?;
        self.fail_if(FailurePoint::DuringValidator)?;
        self.validate_bindings_inner()?;
        self.fail_if(FailurePoint::BeforeManifest)?;
        if !self.input_staged {
            return Err(EvidenceEpochError::new(
                Eev::SourceTreeIdentityMissing,
                "input manifest was not staged",
            ));
        }
        self.write_ledger_and_sidecar()?;
        self.fail_if(FailurePoint::DuringManifestWrite)?;
        self.status = PublicationStatus::Validated;
        self.write_status_file()?;
        self.write_generation_file()?;
        self.write_manifest(PublicationStatus::Validated)?;
        self.sealed = true;
        Ok(())
    }

    /// Publishes by rewriting the manifest to `PUBLISHED` and renaming the
    /// staging directory. A failure leaves the directory unpublished.
    pub fn publish(mut self) -> Result<PublishedGeneration, EvidenceEpochError> {
        if !self.sealed {
            self.seal()?;
        }
        self.fail_if(FailurePoint::BeforeFinalDigestCheck)?;
        self.recheck_digests()?;
        self.fail_if(FailurePoint::BeforePublishMarker)?;
        self.status = PublicationStatus::Published;
        self.write_status_file()?;
        self.write_generation_file()?;
        self.write_manifest(PublicationStatus::Published)?;
        self.recheck_digests()?;
        if injected_sync_failure("file") {
            return Err(EvidenceEpochError::new(
                Eev::PublishInterrupted,
                "injected file sync failure before rename",
            ));
        }
        for name in [
            "manifest.json",
            "generation.json",
            "ledger.json",
            "sidecar.json",
            "publication.status",
            "input-manifest.json",
        ] {
            sync_file(&self.staging.join(name))?;
        }
        let published = self
            .root
            .join("runs")
            .join(format!("{}.published", self.spec.generation_id));
        fs::rename(&self.staging, &published)
            .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
        let directory_sync = if injected_sync_failure("dir") {
            Err(std::io::Error::other(
                "injected directory sync failure after rename",
            ))
        } else {
            sync_dir(&self.root.join("runs"))
        };
        if let Err(error) = directory_sync {
            let note = self
                .root
                .join("runs")
                .join(format!("{}.publish-note", self.spec.generation_id));
            let text = format!(
                "directory_fsync=failed\npower_loss_durability_verified=false\ndetail={error}\n"
            );
            let _ = fs::write(note, text);
        }
        PublishedGeneration::load(&self.root, &self.spec.generation_id)
    }

    #[must_use]
    pub const fn release_readiness() -> &'static str {
        RELEASE_READINESS
    }

    #[must_use]
    pub const fn power_loss_durability_verified() -> bool {
        false
    }

    #[must_use]
    pub const fn hostile_same_uid_protection_verified() -> bool {
        false
    }

    fn fail_if(&mut self, point: FailurePoint) -> Result<(), EvidenceEpochError> {
        if self.failure == Some(point) || self.spec.failure == Some(point) {
            self.fail_closed(point)?;
        }
        Ok(())
    }

    fn fail_closed(&mut self, point: FailurePoint) -> Result<(), EvidenceEpochError> {
        self.status = if matches!(
            point,
            FailurePoint::DuringLedgerWrite
                | FailurePoint::LedgerWithoutSidecar
                | FailurePoint::DuringSidecarWrite
                | FailurePoint::DuringManifestWrite
        ) {
            PublicationStatus::Incomplete
        } else {
            PublicationStatus::Rejected
        };
        let detail = format!(
            "{} fail-closed; generation is not consumable",
            point.as_str()
        );
        let residual = format!(
            "{{\"failure_point\":\"{}\",\"code\":\"{}\",\"publication_status\":\"{}\",\"detail\":{}}}",
            point.as_str(),
            point.diagnostic(),
            self.status.as_str(),
            json_string(&detail),
        );
        let _ = fs::write(self.staging.join("residual.json"), residual);
        let _ = self.write_status_file();
        Err(EvidenceEpochError::new(point.diagnostic(), detail))
    }

    fn validate_bindings_inner(&self) -> Result<(), EvidenceEpochError> {
        let mut groups: BTreeMap<&str, Vec<&AssertionObservation>> = BTreeMap::new();
        for assertion in &self.assertions {
            groups
                .entry(assertion.logical_launch_id.as_str())
                .or_default()
                .push(assertion);
        }
        for group in groups.values() {
            if group.len() > 1 {
                let disclosed = group[0].shared_execution_group.as_deref();
                if disclosed.is_none()
                    || group
                        .iter()
                        .any(|assertion| assertion.shared_execution_group.as_deref() != disclosed)
                {
                    return Err(EvidenceEpochError::new(
                        Eev::SharedExecutionUndisclosed,
                        "shared launch requires one disclosed group",
                    ));
                }
            }
        }
        Ok(())
    }

    fn write_ledger_and_sidecar(&mut self) -> Result<(), EvidenceEpochError> {
        self.fail_if(FailurePoint::DuringLedgerWrite)?;
        let ledger = render_ledger(&self.spec.generation_id, &self.launches, &self.assertions);
        self.write_new("ledger.json", ledger.as_bytes())?;
        if self.failure == Some(FailurePoint::LedgerWithoutSidecar)
            || self.spec.failure == Some(FailurePoint::LedgerWithoutSidecar)
        {
            self.fail_closed(FailurePoint::LedgerWithoutSidecar)?;
        }
        self.fail_if(FailurePoint::DuringSidecarWrite)?;
        let sidecar = render_sidecar(&self.spec.generation_id, &self.assertions);
        self.write_new("sidecar.json", sidecar.as_bytes())?;
        Ok(())
    }

    fn write_manifest(&self, status: PublicationStatus) -> Result<(), EvidenceEpochError> {
        let mut names = vec![
            "generation.json".to_string(),
            "ledger.json".to_string(),
            "sidecar.json".to_string(),
            "publication.status".to_string(),
            "input-manifest.json".to_string(),
        ];
        names.extend(self.staged.keys().cloned());
        names.sort();
        let mut artifacts = String::from("[");
        for (index, name) in names.iter().enumerate() {
            let bytes = fs::read(self.staging.join(name)).map_err(|error| {
                EvidenceEpochError::new(Eev::ManifestMissingArtifact, error.to_string())
            })?;
            if index > 0 {
                artifacts.push(',');
            }
            let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            let _ = std::fmt::Write::write_fmt(
                &mut artifacts,
                format_args!(
                    "{{\"name\":{},\"sha256\":\"{}\",\"bytes\":{len}}}",
                    json_string(name),
                    sha256_hex(&bytes),
                ),
            );
        }
        artifacts.push(']');
        let body = format!(
            "{{\"schema\":\"{MANIFEST_SCHEMA}\",\"evidence_generation_id\":{},\"publication_status\":\"{}\",\"release_readiness\":\"{RELEASE_READINESS}\",\"power_loss_durability_verified\":false,\"hostile_same_uid_protection_verified\":false,\"external_authentication\":false,\"source_tree_identity\":\"{}\",\"input_manifest_digest\":\"{}\",\"artifacts\":{artifacts}}}",
            json_string(&self.spec.generation_id),
            status.as_str(),
            self.spec.source_tree_identity,
            self.spec.input_manifest_digest,
        );
        atomic_write(&self.staging, "manifest.json", body.as_bytes())
    }

    fn recheck_digests(&self) -> Result<(), EvidenceEpochError> {
        let text = fs::read_to_string(self.staging.join("manifest.json")).map_err(|error| {
            EvidenceEpochError::new(Eev::IncompleteManifestConsumed, error.to_string())
        })?;
        let manifest = parse_json(&text)?;
        let artifacts = manifest
            .get("artifacts")
            .and_then(Json::as_array)
            .ok_or_else(|| {
                EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "artifacts missing")
            })?;
        for artifact in artifacts {
            let name = artifact.get("name").and_then(Json::as_str).ok_or_else(|| {
                EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "artifact name")
            })?;
            let expected = artifact.get("sha256").and_then(Json::as_str).unwrap_or("");
            let bytes = fs::read(self.staging.join(name)).map_err(|error| {
                EvidenceEpochError::new(Eev::ManifestMissingArtifact, error.to_string())
            })?;
            if sha256_hex(&bytes) != expected {
                return Err(EvidenceEpochError::new(
                    Eev::ManifestDigestMismatch,
                    format!("digest mismatch for {name}"),
                ));
            }
        }
        Ok(())
    }

    fn write_generation_file(&self) -> Result<(), EvidenceEpochError> {
        let body = format!(
            "{{\"schema\":\"{GENERATION_SCHEMA}\",\"evidence_generation_id\":{},\"source_revision\":{},\"source_tree_identity\":\"{}\",\"toolchain_identity\":{},\"acceptance_run_identity\":{},\"input_manifest_digest\":\"{}\",\"ledger_schema\":\"{LEDGER_SCHEMA}\",\"oracle_schema\":\"evidence-epoch-oracle-v1\",\"binding_schema\":\"{BINDING_SCHEMA}\",\"publication_status\":\"{}\",\"release_readiness\":\"{RELEASE_READINESS}\",\"power_loss_durability_verified\":false,\"hostile_same_uid_protection_verified\":false,\"external_authentication\":false,\"local_claim\":\"{LOCAL_CLAIM}\"}}",
            json_string(&self.spec.generation_id),
            json_string(&self.spec.source_revision),
            self.spec.source_tree_identity,
            json_string(&self.spec.toolchain_identity),
            json_string(&self.spec.acceptance_run_identity),
            self.spec.input_manifest_digest,
            self.status.as_str(),
        );
        atomic_write(&self.staging, "generation.json", body.as_bytes())
    }

    fn write_status_file(&self) -> Result<(), EvidenceEpochError> {
        let body = format!("{}\n", self.status.as_str());
        atomic_write(&self.staging, "publication.status", body.as_bytes())
    }

    fn write_new(&self, name: &str, bytes: &[u8]) -> Result<(), EvidenceEpochError> {
        let path = self.staging.join(name);
        if path.exists() {
            return Err(EvidenceEpochError::new(
                Eev::ArtifactReplacedAfterPublish,
                "refusing to overwrite an existing artifact",
            ));
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
        file.write_all(bytes)
            .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
        file.sync_all()
            .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
        Ok(())
    }
}

/// A generation that passed local manifest verification. Not a durability proof.
#[derive(Debug)]
pub struct PublishedGeneration {
    generation_id: String,
    source_tree_identity: String,
    input_manifest_digest: String,
    source_revision: String,
    launch_count: usize,
    assertion_count: usize,
    manifest_sha256: String,
    release_readiness: String,
}

impl PublishedGeneration {
    /// Loads only `{root}/runs/{id}.published` after digest and generation checks.
    pub fn load(root: &Path, generation_id: &str) -> Result<Self, EvidenceEpochError> {
        if generation_id == "latest" {
            return Err(EvidenceEpochError::new(
                Eev::UnnamedLatestConsumed,
                "latest is not a generation id",
            ));
        }
        validate_generation_id(generation_id)?;
        let runs = root.join("runs");
        let published = runs.join(format!("{generation_id}.published"));
        let staging = runs.join(format!("{generation_id}.staging"));
        if !published.exists() {
            if staging.exists() {
                return Err(EvidenceEpochError::new(
                    Eev::StagingConsumedAsPublished,
                    "staging is not a published generation",
                ));
            }
            return Err(EvidenceEpochError::new(
                Eev::IncompleteManifestConsumed,
                "published generation is absent",
            ));
        }
        refuse_symlink(&published, Eev::StagingConsumedAsPublished)?;
        let manifest_bytes = fs::read(published.join("manifest.json")).map_err(|error| {
            EvidenceEpochError::new(Eev::IncompleteManifestConsumed, error.to_string())
        })?;
        let manifest_sha256 = sha256_hex(&manifest_bytes);
        let manifest_text = String::from_utf8(manifest_bytes).map_err(|_| {
            EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "manifest is not utf-8")
        })?;
        let manifest = parse_json(&manifest_text)?;
        if manifest.get("schema").and_then(Json::as_str) != Some(MANIFEST_SCHEMA) {
            return Err(EvidenceEpochError::new(
                Eev::ManifestSchemaInvalid,
                "manifest schema",
            ));
        }
        let status = manifest
            .get("publication_status")
            .and_then(Json::as_str)
            .unwrap_or("");
        if status == "VALIDATED" {
            return Err(EvidenceEpochError::new(
                Eev::ValidatedTreatedAsPublished,
                "validated is not published",
            ));
        }
        if status != "PUBLISHED" {
            return Err(EvidenceEpochError::new(
                Eev::PublishedStatusForged,
                "publication status is not PUBLISHED",
            ));
        }
        let status_text =
            fs::read_to_string(published.join("publication.status")).map_err(|error| {
                EvidenceEpochError::new(Eev::IncompleteManifestConsumed, error.to_string())
            })?;
        if PublicationStatus::parse(status_text.trim()) != Some(PublicationStatus::Published) {
            return Err(EvidenceEpochError::new(
                Eev::PublishedStatusForged,
                "publication.status is not PUBLISHED",
            ));
        }
        if manifest
            .get("evidence_generation_id")
            .and_then(Json::as_str)
            != Some(generation_id)
        {
            return Err(EvidenceEpochError::new(
                Eev::GenerationIdConflict,
                "manifest generation does not match the directory",
            ));
        }
        if manifest.get("release_readiness").and_then(Json::as_str) != Some(RELEASE_READINESS) {
            return Err(EvidenceEpochError::new(
                Eev::ExternalAuthenticationOverclaim,
                "release readiness drifted",
            ));
        }
        if manifest
            .get("power_loss_durability_verified")
            .and_then(Json::as_bool)
            != Some(false)
        {
            return Err(EvidenceEpochError::new(
                Eev::PowerLossDurabilityOverclaim,
                "power-loss flag must stay false",
            ));
        }
        if manifest
            .get("hostile_same_uid_protection_verified")
            .and_then(Json::as_bool)
            != Some(false)
        {
            return Err(EvidenceEpochError::new(
                Eev::HostileSameUidOverclaim,
                "hostile same-UID flag must stay false",
            ));
        }
        if manifest
            .get("external_authentication")
            .and_then(Json::as_bool)
            != Some(false)
        {
            return Err(EvidenceEpochError::new(
                Eev::ExternalAuthenticationOverclaim,
                "local digest is not an external signature",
            ));
        }
        let artifacts = manifest
            .get("artifacts")
            .and_then(Json::as_array)
            .ok_or_else(|| {
                EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "artifacts missing")
            })?;
        let mut listed = BTreeMap::new();
        for artifact in artifacts {
            let name = artifact.get("name").and_then(Json::as_str).ok_or_else(|| {
                EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "artifact name")
            })?;
            let digest = artifact.get("sha256").and_then(Json::as_str).unwrap_or("");
            if listed
                .insert(name.to_string(), digest.to_string())
                .is_some()
            {
                return Err(EvidenceEpochError::new(
                    Eev::ManifestSchemaInvalid,
                    "duplicate artifact name",
                ));
            }
            let path = published.join(name);
            refuse_symlink(&path, Eev::ManifestExtraArtifact)?;
            let bytes = fs::read(&path).map_err(|_| {
                EvidenceEpochError::new(Eev::ManifestMissingArtifact, name.to_string())
            })?;
            if sha256_hex(&bytes) != digest {
                return Err(EvidenceEpochError::new(
                    Eev::ManifestDigestMismatch,
                    name.to_string(),
                ));
            }
            let expected_len = artifact
                .get("bytes")
                .and_then(Json::as_u64)
                .unwrap_or(u64::MAX);
            if u64::try_from(bytes.len()).ok() != Some(expected_len) {
                return Err(EvidenceEpochError::new(
                    Eev::ManifestDigestMismatch,
                    "artifact length mismatch",
                ));
            }
        }
        for entry in fs::read_dir(&published).map_err(|error| {
            EvidenceEpochError::new(Eev::ManifestExtraArtifact, error.to_string())
        })? {
            let entry = entry.map_err(|error| {
                EvidenceEpochError::new(Eev::ManifestExtraArtifact, error.to_string())
            })?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "manifest.json" {
                continue;
            }
            if !listed.contains_key(&name) {
                return Err(EvidenceEpochError::new(Eev::ManifestExtraArtifact, name));
            }
        }
        let generation = read_object(&published, "generation.json")?;
        let ledger = read_object(&published, "ledger.json")?;
        let sidecar = read_object(&published, "sidecar.json")?;
        require_generation(&generation, generation_id, Eev::GenerationIdConflict)?;
        require_generation(&ledger, generation_id, Eev::MixedLedgerSidecar)?;
        require_generation(&sidecar, generation_id, Eev::MixedLedgerSidecar)?;
        if ledger.get("schema").and_then(Json::as_str) != Some(LEDGER_SCHEMA)
            || sidecar.get("schema").and_then(Json::as_str) != Some(BINDING_SCHEMA)
        {
            return Err(EvidenceEpochError::new(
                Eev::SchemaDowngrade,
                "ledger or sidecar schema",
            ));
        }
        let launches = ledger
            .get("launches")
            .and_then(Json::as_array)
            .ok_or_else(|| {
                EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "launches missing")
            })?;
        let assertions = ledger
            .get("assertions")
            .and_then(Json::as_array)
            .ok_or_else(|| {
                EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "assertions missing")
            })?;
        let claimed = ledger
            .get("launch_count")
            .and_then(Json::as_u64)
            .unwrap_or(u64::MAX);
        if claimed != u64::try_from(launches.len()).unwrap_or(u64::MAX) {
            return Err(EvidenceEpochError::new(
                Eev::ProcessLaunchCountInflated,
                "launch_count does not match launches[]",
            ));
        }
        let mut launch_ids = std::collections::BTreeSet::new();
        for launch in launches {
            let stdout = launch
                .get("raw_stdout")
                .and_then(Json::as_str)
                .unwrap_or("");
            let stderr = launch
                .get("raw_stderr")
                .and_then(Json::as_str)
                .unwrap_or("");
            if sha256_hex(stdout.as_bytes())
                != launch
                    .get("raw_stdout_digest")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                || sha256_hex(stderr.as_bytes())
                    != launch
                        .get("raw_stderr_digest")
                        .and_then(Json::as_str)
                        .unwrap_or("")
            {
                return Err(EvidenceEpochError::new(
                    Eev::RawOutputDigestMismatch,
                    "raw output digest does not match captured bytes",
                ));
            }
            let case_id = launch.get("case_id").and_then(Json::as_str).unwrap_or("");
            let role = launch
                .get("process_role")
                .and_then(Json::as_str)
                .unwrap_or("");
            let sequence = u32::try_from(
                launch
                    .get("case_local_sequence")
                    .and_then(Json::as_u64)
                    .unwrap_or(0),
            )
            .unwrap_or(0);
            let expected = logical_launch_id(case_id, role, sequence)?;
            let launch_id = launch.get("launch_id").and_then(Json::as_str).unwrap_or("");
            if launch_id != expected {
                return Err(EvidenceEpochError::new(
                    Eev::SchedulingDependentLaunchId,
                    "launch id is not the case-local logical id",
                ));
            }
            if !launch_ids.insert(launch_id.to_string()) {
                return Err(EvidenceEpochError::new(
                    Eev::DuplicateLogicalLaunchId,
                    "duplicate launch id in ledger",
                ));
            }
        }
        for assertion in assertions {
            let launch_id = assertion
                .get("launch_id")
                .and_then(Json::as_str)
                .unwrap_or("");
            if !launch_ids.contains(launch_id) {
                return Err(EvidenceEpochError::new(
                    Eev::OrphanAssertion,
                    "assertion cites a missing launch",
                ));
            }
            if assertion
                .get("actual")
                .and_then(Json::as_str)
                .unwrap_or("")
                .is_empty()
            {
                return Err(EvidenceEpochError::new(
                    Eev::MissingActual,
                    "published assertion has an empty actual",
                ));
            }
        }
        let bindings = sidecar
            .get("bindings")
            .and_then(Json::as_array)
            .ok_or_else(|| {
                EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "bindings missing")
            })?;
        if bindings.len() != assertions.len() {
            return Err(EvidenceEpochError::new(
                Eev::MixedLedgerSidecar,
                "sidecar binding count does not match assertions",
            ));
        }
        let source_tree = generation
            .get("source_tree_identity")
            .and_then(Json::as_str)
            .unwrap_or("");
        let source_revision = generation
            .get("source_revision")
            .and_then(Json::as_str)
            .unwrap_or("");
        if !is_sha256_hex(source_tree) || source_tree == source_revision {
            return Err(EvidenceEpochError::new(
                Eev::HeadOnlySourceIdentityRejected,
                "published generation has no distinct source tree identity",
            ));
        }
        if let Some(oracle) = listed.get("oracle-report.json") {
            let _ = oracle;
            let oracle_json = read_object(&published, "oracle-report.json")?;
            require_generation(&oracle_json, generation_id, Eev::MixedLedgerOracle)?;
        }
        if listed.contains_key("gate-projection.json") {
            let gate = read_object(&published, "gate-projection.json")?;
            require_generation(&gate, generation_id, Eev::MixedSidecarGate)?;
        }
        Ok(Self {
            generation_id: generation_id.to_string(),
            source_tree_identity: source_tree.to_string(),
            input_manifest_digest: generation
                .get("input_manifest_digest")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string(),
            source_revision: source_revision.to_string(),
            launch_count: launches.len(),
            assertion_count: assertions.len(),
            manifest_sha256,
            release_readiness: RELEASE_READINESS.to_string(),
        })
    }

    #[must_use]
    pub fn generation_id(&self) -> &str {
        &self.generation_id
    }

    #[must_use]
    pub fn source_tree_identity(&self) -> &str {
        &self.source_tree_identity
    }

    #[must_use]
    pub fn input_manifest_digest(&self) -> &str {
        &self.input_manifest_digest
    }

    #[must_use]
    pub fn source_revision(&self) -> &str {
        &self.source_revision
    }

    #[must_use]
    pub const fn launch_count(&self) -> usize {
        self.launch_count
    }

    #[must_use]
    pub const fn assertion_count(&self) -> usize {
        self.assertion_count
    }

    #[must_use]
    pub fn manifest_sha256(&self) -> &str {
        &self.manifest_sha256
    }

    #[must_use]
    pub fn release_readiness(&self) -> &str {
        &self.release_readiness
    }

    #[must_use]
    pub const fn publication_status(&self) -> PublicationStatus {
        PublicationStatus::Published
    }

    #[must_use]
    pub const fn power_loss_durability_verified() -> bool {
        false
    }

    #[must_use]
    pub const fn hostile_same_uid_protection_verified() -> bool {
        false
    }
}

/// Stable logical launch id. The sequence is case-local, never a global spawn order.
pub fn logical_launch_id(
    case_id: &str,
    process_role: &str,
    case_local_sequence: u32,
) -> Result<String, EvidenceEpochError> {
    validate_token(case_id, "case_id")?;
    validate_token(process_role, "process_role")?;
    if case_local_sequence == 0 {
        return Err(EvidenceEpochError::new(
            Eev::SchedulingDependentLaunchId,
            "sequence must be positive",
        ));
    }
    Ok(format!(
        "eev-launch:{case_id}:{process_role}:{case_local_sequence}"
    ))
}

/// Assertion id bound to a case-local sequence. The launch link lives in the sidecar.
pub fn assertion_identity(
    case_id: &str,
    assertion_role: &str,
    assertion_local_sequence: u32,
) -> Result<String, EvidenceEpochError> {
    validate_token(case_id, "case_id")?;
    validate_token(assertion_role, "assertion_role")?;
    if assertion_local_sequence == 0 {
        return Err(EvidenceEpochError::new(
            Eev::AssertionLaunchMismatch,
            "assertion sequence must be positive",
        ));
    }
    Ok(format!(
        "eev-assertion:{case_id}:{assertion_role}:{assertion_local_sequence}"
    ))
}

/// Canonical source-tree fingerprint over caller-selected relative files.
/// This is a local content digest, not an external signature.
pub fn source_tree_identity(entries: &[(&str, &[u8])]) -> Result<String, EvidenceEpochError> {
    if entries.is_empty() {
        return Err(EvidenceEpochError::new(
            Eev::SourceTreeIdentityMissing,
            "source tree fingerprint needs at least one file",
        ));
    }
    let mut lines = Vec::with_capacity(entries.len());
    for (path, bytes) in entries {
        validate_relative_path(path)?;
        let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        lines.push(format!("{path}\t{}\t{len}", sha256_hex(bytes)));
    }
    lines.sort();
    for pair in lines.windows(2) {
        if pair[0] == pair[1] {
            return Err(EvidenceEpochError::new(
                Eev::SourceTreeIdentityMismatch,
                "duplicate source path",
            ));
        }
    }
    Ok(sha256_hex(lines.join("\n").as_bytes()))
}

/// Rejects a pair of generation ids that must not be combined.
pub fn require_same_generation(left: &str, right: &str) -> Result<(), EvidenceEpochError> {
    if left.is_empty() || right.is_empty() {
        return Err(EvidenceEpochError::new(
            Eev::MissingGenerationId,
            "generation id missing",
        ));
    }
    if left != right {
        return Err(EvidenceEpochError::new(
            Eev::MixedLedgerSidecar,
            "mixed evidence generation",
        ));
    }
    Ok(())
}

#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn render_ledger(
    generation_id: &str,
    launches: &[LaunchObservation],
    assertions: &[AssertionObservation],
) -> String {
    let mut launch_json = String::from("[");
    for (index, launch) in launches.iter().enumerate() {
        if index > 0 {
            launch_json.push(',');
        }
        let _ = std::fmt::Write::write_fmt(
            &mut launch_json,
            format_args!(
                "{{\"launch_id\":{},\"case_id\":{},\"scenario_id\":{},\"process_role\":{},\"case_local_sequence\":{},\"child_pid\":{},\"input_digest\":\"{}\",\"raw_stdout\":{},\"raw_stderr\":{},\"raw_stdout_digest\":\"{}\",\"raw_stderr_digest\":\"{}\",\"exit_status\":{},\"evidence_level\":\"REAL_PROCESS\",\"evidence_generation_id\":{}}}",
                json_string(&launch.logical_launch_id),
                json_string(&launch.case_id),
                json_string(&launch.scenario_id),
                json_string(&launch.process_role),
                launch.case_local_sequence,
                launch.child_pid,
                launch.input_digest,
                json_string(&launch.raw_stdout),
                json_string(&launch.raw_stderr),
                launch.raw_stdout_digest,
                launch.raw_stderr_digest,
                launch.exit_status,
                json_string(generation_id),
            ),
        );
    }
    launch_json.push(']');
    let mut assertion_json = String::from("[");
    for (index, assertion) in assertions.iter().enumerate() {
        if index > 0 {
            assertion_json.push(',');
        }
        let group = assertion
            .shared_execution_group
            .as_deref()
            .map_or_else(|| "null".to_string(), json_string);
        let _ = std::fmt::Write::write_fmt(
            &mut assertion_json,
            format_args!(
                "{{\"assertion_id\":{},\"case_id\":{},\"assertion_role\":{},\"launch_id\":{},\"assertion_local_sequence\":{},\"expected\":{},\"actual\":{},\"shared_execution_group\":{group},\"evidence_generation_id\":{}}}",
                json_string(&assertion.assertion_id),
                json_string(&assertion.case_id),
                json_string(&assertion.assertion_role),
                json_string(&assertion.logical_launch_id),
                assertion.assertion_local_sequence,
                json_string(&assertion.expected),
                json_string(&assertion.actual),
                json_string(generation_id),
            ),
        );
    }
    assertion_json.push(']');
    let launch_count = launches.len();
    let assertion_count = assertions.len();
    format!(
        "{{\"schema\":\"{LEDGER_SCHEMA}\",\"evidence_generation_id\":{},\"launch_count\":{launch_count},\"assertion_count\":{assertion_count},\"launches\":{launch_json},\"assertions\":{assertion_json}}}",
        json_string(generation_id),
    )
}

fn render_sidecar(generation_id: &str, assertions: &[AssertionObservation]) -> String {
    let mut bindings = String::from("[");
    for (index, assertion) in assertions.iter().enumerate() {
        if index > 0 {
            bindings.push(',');
        }
        let _ = std::fmt::Write::write_fmt(
            &mut bindings,
            format_args!(
                "{{\"assertion_id\":{},\"launch_id\":{},\"case_id\":{},\"evidence_generation_id\":{}}}",
                json_string(&assertion.assertion_id),
                json_string(&assertion.logical_launch_id),
                json_string(&assertion.case_id),
                json_string(generation_id),
            ),
        );
    }
    bindings.push(']');
    format!(
        "{{\"schema\":\"{BINDING_SCHEMA}\",\"evidence_generation_id\":{},\"bindings\":{bindings}}}",
        json_string(generation_id),
    )
}

fn require_generation(
    value: &Json,
    generation_id: &str,
    code: Eev,
) -> Result<(), EvidenceEpochError> {
    if value.get("evidence_generation_id").and_then(Json::as_str) != Some(generation_id) {
        return Err(EvidenceEpochError::new(
            code,
            "artifact generation id does not match the published directory",
        ));
    }
    Ok(())
}

fn read_object(dir: &Path, name: &str) -> Result<Json, EvidenceEpochError> {
    let text = fs::read_to_string(dir.join(name)).map_err(|error| {
        EvidenceEpochError::new(Eev::ManifestMissingArtifact, error.to_string())
    })?;
    parse_json(&text)
}

fn atomic_write(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), EvidenceEpochError> {
    let tmp_name = format!(".{name}.tmp");
    let tmp = dir.join(&tmp_name);
    if tmp.exists() {
        return Err(EvidenceEpochError::new(
            Eev::ArtifactReplacedAfterPublish,
            "temp artifact already exists",
        ));
    }
    {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
        file.write_all(bytes)
            .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
        file.sync_all()
            .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
    }
    fs::rename(&tmp, dir.join(name))
        .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
    Ok(())
}

fn sync_file(path: &Path) -> Result<(), EvidenceEpochError> {
    let file = File::open(path)
        .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))?;
    file.sync_all()
        .map_err(|error| EvidenceEpochError::new(Eev::PublishInterrupted, error.to_string()))
}

fn sync_dir(path: &Path) -> std::io::Result<()> {
    File::open(path)?.sync_all()
}

/// Test-only injection. Unset in ordinary runs. Not a durability control.
fn injected_sync_failure(kind: &str) -> bool {
    std::env::var("AF_EEV_INJECT_SYNC_FAILURE")
        .ok()
        .is_some_and(|value| value == kind)
}

fn refuse_symlink(path: &Path, code: Eev) -> Result<(), EvidenceEpochError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| EvidenceEpochError::new(code, error.to_string()))?;
    if metadata.file_type().is_symlink() {
        return Err(EvidenceEpochError::new(
            code,
            "symlink refused; this is not a hostile same-UID proof",
        ));
    }
    Ok(())
}

fn validate_generation_id(value: &str) -> Result<(), EvidenceEpochError> {
    let bytes = value.as_bytes();
    if !(8..=64).contains(&bytes.len())
        || !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        || value == "latest"
    {
        return Err(EvidenceEpochError::new(
            Eev::MissingGenerationId,
            "generation id must be 8-64 chars of [A-Za-z0-9-]",
        ));
    }
    Ok(())
}

fn validate_token(value: &str, label: &str) -> Result<(), EvidenceEpochError> {
    let bytes = value.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 64
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'_' | b'.' | b'-'))
    {
        return Err(EvidenceEpochError::new(
            Eev::SchedulingDependentLaunchId,
            format!("{label} is not a stable token"),
        ));
    }
    Ok(())
}

fn validate_artifact_name(value: &str) -> Result<(), EvidenceEpochError> {
    let bytes = value.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 80
        || bytes.contains(&b'/')
        || bytes.contains(&b'\\')
        || value.starts_with('.')
        || !bytes[0].is_ascii_alphanumeric()
    {
        return Err(EvidenceEpochError::new(
            Eev::ReservedArtifactNameRejected,
            "artifact name is not a single relative file",
        ));
    }
    Ok(())
}

fn validate_relative_path(value: &str) -> Result<(), EvidenceEpochError> {
    if value.is_empty()
        || value.starts_with('/')
        || value
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(EvidenceEpochError::new(
            Eev::SourceTreeIdentityMismatch,
            "source path must be relative and contained",
        ));
    }
    Ok(())
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if other.is_control() => {
                let _ = std::fmt::Write::write_fmt(
                    &mut out,
                    format_args!("\\u{:04x}", u32::from(other)),
                );
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[derive(Debug)]
enum Json {
    Null,
    Bool(bool),
    Number(i64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(fields) => fields.iter().find(|(name, _)| name == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(value) if *value >= 0 => u64::try_from(*value).ok(),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }
}

fn parse_json(text: &str) -> Result<Json, EvidenceEpochError> {
    let mut parser = Parser {
        input: text.as_bytes(),
        index: 0,
    };
    let value = parser.parse_value()?;
    parser.skip();
    if parser.index != parser.input.len() {
        return Err(EvidenceEpochError::new(
            Eev::ManifestSchemaInvalid,
            "trailing json",
        ));
    }
    Ok(value)
}

struct Parser<'a> {
    input: &'a [u8],
    index: usize,
}

impl Parser<'_> {
    fn parse_value(&mut self) -> Result<Json, EvidenceEpochError> {
        self.skip();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => Ok(Json::String(self.parse_string()?)),
            Some(b't') => self.parse_literal(b"true", Json::Bool(true)),
            Some(b'f') => self.parse_literal(b"false", Json::Bool(false)),
            Some(b'n') => self.parse_literal(b"null", Json::Null),
            Some(b'0'..=b'9') => self.parse_number(),
            _ => Err(EvidenceEpochError::new(
                Eev::ManifestSchemaInvalid,
                "invalid json value",
            )),
        }
    }

    fn parse_object(&mut self) -> Result<Json, EvidenceEpochError> {
        self.bump()?;
        let mut fields = Vec::new();
        self.skip();
        if self.peek() == Some(b'}') {
            self.bump()?;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip();
            let key = self.parse_string()?;
            self.skip();
            if self.bump()? != b':' {
                return Err(EvidenceEpochError::new(
                    Eev::ManifestSchemaInvalid,
                    "expected colon",
                ));
            }
            let value = self.parse_value()?;
            fields.push((key, value));
            self.skip();
            match self.bump()? {
                b',' => {}
                b'}' => return Ok(Json::Object(fields)),
                _ => {
                    return Err(EvidenceEpochError::new(
                        Eev::ManifestSchemaInvalid,
                        "expected comma or end of object",
                    ));
                }
            }
        }
    }

    fn parse_array(&mut self) -> Result<Json, EvidenceEpochError> {
        self.bump()?;
        let mut values = Vec::new();
        self.skip();
        if self.peek() == Some(b']') {
            self.bump()?;
            return Ok(Json::Array(values));
        }
        loop {
            values.push(self.parse_value()?);
            self.skip();
            match self.bump()? {
                b',' => {}
                b']' => return Ok(Json::Array(values)),
                _ => {
                    return Err(EvidenceEpochError::new(
                        Eev::ManifestSchemaInvalid,
                        "expected comma or end of array",
                    ));
                }
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, EvidenceEpochError> {
        if self.bump()? != b'"' {
            return Err(EvidenceEpochError::new(
                Eev::ManifestSchemaInvalid,
                "expected string",
            ));
        }
        let mut out = String::new();
        loop {
            match self.bump()? {
                b'"' => return Ok(out),
                b'\\' => {
                    let escaped = match self.bump()? {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut hex = [0_u8; 4];
                            for slot in &mut hex {
                                *slot = self.bump()?;
                            }
                            let text = std::str::from_utf8(&hex).unwrap_or("0000");
                            let code = u32::from_str_radix(text, 16).unwrap_or(0);
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                            continue;
                        }
                        _ => {
                            return Err(EvidenceEpochError::new(
                                Eev::ManifestSchemaInvalid,
                                "bad string escape",
                            ));
                        }
                    };
                    out.push(escaped);
                }
                byte => out.push(char::from(byte)),
            }
        }
    }

    fn parse_number(&mut self) -> Result<Json, EvidenceEpochError> {
        let start = self.index;
        if self.peek() == Some(b'-') {
            self.index += 1;
        }
        if !matches!(self.peek(), Some(b'0'..=b'9')) {
            return Err(EvidenceEpochError::new(
                Eev::ManifestSchemaInvalid,
                "invalid number",
            ));
        }
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.index += 1;
        }
        let text = std::str::from_utf8(&self.input[start..self.index]).unwrap_or("");
        let value = text
            .parse::<i64>()
            .map_err(|_| EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "invalid number"))?;
        Ok(Json::Number(value))
    }

    fn parse_literal(&mut self, literal: &[u8], value: Json) -> Result<Json, EvidenceEpochError> {
        if self.input[self.index..].starts_with(literal) {
            self.index += literal.len();
            Ok(value)
        } else {
            Err(EvidenceEpochError::new(
                Eev::ManifestSchemaInvalid,
                "invalid literal",
            ))
        }
    }

    fn skip(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.index += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.index).copied()
    }

    fn bump(&mut self) -> Result<u8, EvidenceEpochError> {
        let byte = self.peek().ok_or_else(|| {
            EvidenceEpochError::new(Eev::ManifestSchemaInvalid, "unexpected end of json")
        })?;
        self.index += 1;
        Ok(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AssertionObservation, CaseLocalSequencer, EvidencePublisher, FailurePoint, GenerationSpec,
        LaunchObservation, PublishedGeneration, logical_launch_id, require_same_generation,
        source_tree_identity,
    };
    use crate::eev::EvidenceEpochViolation as Eev;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_root() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("eev-{nanos}-{seq}"));
        fs::create_dir(&path).expect("temp root");
        path
    }

    fn spec(root_label: &str) -> (GenerationSpec, String) {
        let body = format!("file.rs\t{root_label}\n");
        let tree = source_tree_identity(&[("file.rs", root_label.as_bytes())]).expect("tree");
        let digest = super::sha256_hex(body.as_bytes());
        let generation = format!("eev-gen-{root_label}");
        let built = GenerationSpec::try_new(
            &generation,
            "af141eaa",
            &tree,
            "rustc-test",
            "run-unit",
            &digest,
        )
        .expect("spec");
        (built, body)
    }

    fn launch(case: &str, seq: u32, pid: u32) -> LaunchObservation {
        LaunchObservation::try_new(
            case,
            "scenario-a",
            "observe",
            seq,
            pid,
            &super::sha256_hex(b"input"),
            "EEV_CHILD code=OK",
            "EEV_CHILD_STDERR",
            0,
        )
        .expect("launch")
    }

    #[test]
    fn logical_ids_ignore_other_cases_and_pids() {
        let mut left = CaseLocalSequencer::new();
        let mut right = CaseLocalSequencer::new();
        let left_seq = left.next_sequence("case-a").expect("seq");
        let right_seq = right.next_sequence("case-b").expect("seq");
        assert_eq!(left_seq, 1);
        assert_eq!(right_seq, 1);
        assert_eq!(
            logical_launch_id("case-a", "observe", left_seq).expect("id"),
            "eev-launch:case-a:observe:1"
        );
        let first = launch("case-a", 1, 100);
        let second = launch("case-a", 1, 200);
        assert_eq!(first.logical_launch_id(), second.logical_launch_id());
        assert_ne!(first.child_pid(), second.child_pid());
    }

    #[test]
    fn assertion_cannot_mint_a_launch_and_publish_is_loadable() {
        let root = temp_root();
        let (spec, body) = spec("unit0001");
        let mut publisher = EvidencePublisher::open(&root, spec).expect("open");
        publisher.stage_input_manifest(&body).expect("input");
        let observation = launch("case-a", 1, 42);
        let orphan = AssertionObservation::try_new(
            "case-a",
            "exit",
            observation.logical_launch_id(),
            1,
            "exit=0",
            "exit=0",
            None,
        )
        .expect("assertion");
        let error = publisher.record_assertion(&orphan).expect_err("mint");
        assert_eq!(error.code(), Eev::AssertionMintsLaunch);
        publisher.record_launch(&observation).expect("launch");
        publisher.record_assertion(&orphan).expect("bind");
        let sealed = publisher.publish().expect("publish");
        assert_eq!(sealed.launch_count(), 1);
        assert_eq!(sealed.assertion_count(), 1);
        assert!(!PublishedGeneration::power_loss_durability_verified());
        assert!(!PublishedGeneration::hostile_same_uid_protection_verified());
        assert_eq!(sealed.release_readiness(), "RELEASE_BLOCKED");
        let loaded = PublishedGeneration::load(&root, sealed.generation_id()).expect("load");
        assert_eq!(loaded.launch_count(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn staging_and_mixed_generation_fail_closed() {
        let root = temp_root();
        let (spec, body) = spec("unit0002");
        let mut publisher = EvidencePublisher::open(&root, spec).expect("open");
        publisher.stage_input_manifest(&body).expect("input");
        publisher
            .record_launch(&launch("case-a", 1, 7))
            .expect("launch");
        publisher.seal().expect("seal");
        let id = publisher.spec.generation_id().to_string();
        let error = PublishedGeneration::load(&root, &id).expect_err("staging");
        assert_eq!(error.code(), Eev::StagingConsumedAsPublished);
        assert_eq!(
            require_same_generation("gen-a", "gen-b")
                .expect_err("mixed")
                .code(),
            Eev::MixedLedgerSidecar
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn armed_failure_does_not_publish() {
        let root = temp_root();
        let (spec, body) = spec("unit0003");
        let mut publisher = EvidencePublisher::open(&root, spec).expect("open");
        publisher.stage_input_manifest(&body).expect("input");
        publisher
            .arm_failure(FailurePoint::BeforePublishMarker)
            .expect("arm");
        publisher
            .record_launch(&launch("case-a", 1, 9))
            .expect("launch");
        let error = publisher.publish().expect_err("pf-15");
        assert_eq!(error.code(), Eev::ResidualStagingMarkedPublished);
        let id = "eev-gen-unit0003";
        assert!(PublishedGeneration::load(&root, id).is_err());
        assert!(!root.join("runs").join(format!("{id}.published")).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn same_generation_id_cannot_be_reused() {
        let root = temp_root();
        let (first, body) = spec("unit0004");
        let id = first.generation_id().to_string();
        let mut publisher = EvidencePublisher::open(&root, first).expect("open");
        publisher.stage_input_manifest(&body).expect("input");
        publisher
            .record_launch(&launch("case-a", 1, 11))
            .expect("launch");
        publisher.publish().expect("publish");
        let (again, _) = spec("unit0004");
        let error = EvidencePublisher::open(&root, again).expect_err("reuse");
        assert_eq!(error.code(), Eev::RepublishReusedIdentity);
        assert!(PublishedGeneration::load(&root, &id).is_ok());
        let _ = fs::remove_dir_all(&root);
    }
}
