//! P34 crash experiment identity contract (spec §3.2).
//!
//! Every supervised child carries a validated run identity. The supervisor
//! only terminates a child whose identity it created and re-verifies on the
//! owned handle immediately before sending the controlled signal.

use crate::lcr::LocalCrashRecoveryViolation as LCR;

/// The restricted roles a dedicated test child may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashChildRole {
    /// Owns the sandbox writer guard and performs barrier-controlled commits.
    Writer,
    /// A fresh process that re-opens the sandbox after termination.
    Recovery,
}

impl CrashChildRole {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Writer => "WRITER",
            Self::Recovery => "RECOVERY",
        }
    }

    /// Parses the role token; unknown roles fail closed (LCR-014).
    ///
    /// # Errors
    /// LCR-014 for any role token outside the supervised contract.
    pub fn from_str_token(token: &str) -> Result<Self, LCR> {
        match token {
            "WRITER" => Ok(Self::Writer),
            "RECOVERY" => Ok(Self::Recovery),
            _ => Err(LCR::ChildRoleUnknown),
        }
    }
}

/// The supervised process lifecycle states (spec §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessLifecycleState {
    /// The supervisor spawned the child.
    Spawned,
    /// The child reported `PHASE_REACHED` and is parked on a barrier.
    PhaseReached,
    /// The supervisor decided to terminate the owned child.
    TerminationRequested,
    /// The supervisor reaped the child and recorded its exit status.
    ConfirmedExited,
}

impl ProcessLifecycleState {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Spawned => "SPAWNED",
            Self::PhaseReached => "PHASE_REACHED",
            Self::TerminationRequested => "TERMINATION_REQUESTED",
            Self::ConfirmedExited => "CONFIRMED_EXITED",
        }
    }
}

/// The full ownership contract of one supervised test child (spec §3.2).
/// Fields are private: a child identity can only be created through the
/// validating constructor and can never be forged by an external crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashExperimentRunIdentity {
    test_run_id: String,
    child_role: CrashChildRole,
    store_identity: String,
    sandbox_identity: String,
    supervisor_identity: String,
    start_token: String,
    phase_token: String,
    expected_executable: String,
    process_lifecycle_state: ProcessLifecycleState,
}

fn safe_identifier(label: &str, value: &str) -> Result<(), LCR> {
    if value.is_empty()
        || value.len() > 128
        || value
            .chars()
            .any(|ch| matches!(ch, '/' | '\\' | '\0' | '\n' | '\r' | ' ' | '.'))
    {
        let _ = label;
        return Err(LCR::ChildIdentityNotVerified);
    }
    Ok(())
}

impl CrashExperimentRunIdentity {
    /// Creates and validates a run identity. All identifiers must be non-empty
    /// bounded tokens without path or line-control characters.
    ///
    /// # Errors
    /// LCR-007 when any identity field fails the ownership contract.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        test_run_id: &str,
        child_role: CrashChildRole,
        store_identity: &str,
        sandbox_identity: &str,
        supervisor_identity: &str,
        expected_executable: &str,
    ) -> Result<Self, LCR> {
        safe_identifier("run", test_run_id)?;
        safe_identifier("store", store_identity)?;
        safe_identifier("sandbox", sandbox_identity)?;
        safe_identifier("supervisor", supervisor_identity)?;
        if expected_executable.is_empty() || expected_executable.contains('\0') {
            return Err(LCR::CrashChildExecutableUnknown);
        }
        // Deterministic, wall-clock-free supervision tokens.
        let start_token = format!("{test_run_id}-{}-start", child_role.as_str().to_lowercase());
        let phase_token = format!("{test_run_id}-{}-phase", child_role.as_str().to_lowercase());
        Ok(Self {
            test_run_id: test_run_id.to_string(),
            child_role,
            store_identity: store_identity.to_string(),
            sandbox_identity: sandbox_identity.to_string(),
            supervisor_identity: supervisor_identity.to_string(),
            start_token,
            phase_token,
            expected_executable: expected_executable.to_string(),
            process_lifecycle_state: ProcessLifecycleState::Spawned,
        })
    }

    #[must_use]
    pub fn test_run_id(&self) -> &str {
        &self.test_run_id
    }
    #[must_use]
    pub const fn child_role(&self) -> CrashChildRole {
        self.child_role
    }
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    #[must_use]
    pub fn sandbox_identity(&self) -> &str {
        &self.sandbox_identity
    }
    #[must_use]
    pub fn supervisor_identity(&self) -> &str {
        &self.supervisor_identity
    }
    #[must_use]
    pub fn start_token(&self) -> &str {
        &self.start_token
    }
    #[must_use]
    pub fn phase_token(&self) -> &str {
        &self.phase_token
    }
    #[must_use]
    pub fn expected_executable(&self) -> &str {
        &self.expected_executable
    }
    #[must_use]
    pub const fn process_lifecycle_state(&self) -> ProcessLifecycleState {
        self.process_lifecycle_state
    }

    /// Advances the lifecycle; transitions only move forward.
    ///
    /// # Errors
    /// LCR-007 on an unexpected transition.
    pub fn transition(&mut self, next: ProcessLifecycleState) -> Result<(), LCR> {
        let order = |state: ProcessLifecycleState| match state {
            ProcessLifecycleState::Spawned => 0,
            ProcessLifecycleState::PhaseReached => 1,
            ProcessLifecycleState::TerminationRequested => 2,
            ProcessLifecycleState::ConfirmedExited => 3,
        };
        if order(next) < order(self.process_lifecycle_state) {
            return Err(LCR::ChildIdentityNotVerified);
        }
        self.process_lifecycle_state = next;
        Ok(())
    }
}
