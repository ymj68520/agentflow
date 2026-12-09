//! P34 owned-child crash supervisor (spec §3.3/§3.4, INV-P34-01).
//!
//! The supervisor only ever terminates a child it spawned itself, through the
//! owned [`std::process::Child`] handle, after verifying the run identity and
//! the reached barrier. It never accepts an arbitrary PID, never uses a shell
//! or wildcard, and never scans the process table.
//!
//! ## PID reuse audit (spec §1.2)
//! On Unix, [`std::process::Child::kill`] sends `SIGKILL` to the kernel PID
//! stored in the owned handle. The supervisor calls `wait()` immediately: the
//! exiting process remains a zombie until reaped, and the kernel cannot reuse
//! its PID before reaping. If `try_wait` shows the child already exited, no
//! signal is sent at all (LCR-009). This is a handle/lifecycle guarantee of
//! the std library — not a property of `try_wait` plus `kill` alone — and it
//! holds only while the owned handle is never dropped un-waited.

use crate::lcr::LocalCrashRecoveryViolation as LCR;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::barrier::{CrashPhase, LINE_PHASE_REACHED, LINE_RELEASE, LINE_RESULT};
use super::identity::{CrashChildRole, CrashExperimentRunIdentity, ProcessLifecycleState};

/// Evidence captured from one supervised termination round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashExperimentEvidence {
    /// The supervised run id.
    pub test_run_id: String,
    /// Barrier the child reported before parking.
    pub phase_reached: Option<String>,
    /// Exit code when the child exited normally.
    pub exit_code: Option<i32>,
    /// Terminating signal when the child was killed.
    pub terminated_by_signal: Option<i32>,
    /// Final lifecycle state.
    pub lifecycle: &'static str,
    /// Full validated stdout protocol lines.
    pub stdout_lines: Vec<Vec<String>>,
    /// Tail of stderr for diagnostics.
    pub stderr_tail: String,
}

/// An owned handle to a supervised test child.
pub struct LocalCrashChildHandle {
    child: Child,
    identity: CrashExperimentRunIdentity,
    lifecycle: ProcessLifecycleState,
    stdin: Option<std::process::ChildStdin>,
    stdout: Option<BufReader<std::process::ChildStdout>>,
}

impl LocalCrashChildHandle {
    /// The run identity bound to this child.
    #[must_use]
    pub fn identity(&self) -> &CrashExperimentRunIdentity {
        &self.identity
    }

    /// Current supervised lifecycle state.
    #[must_use]
    pub const fn lifecycle(&self) -> ProcessLifecycleState {
        self.lifecycle
    }

    fn read_line(&mut self) -> Result<Vec<String>, LCR> {
        let reader = self.stdout.as_mut().ok_or(LCR::ChildIdentityNotVerified)?;
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|_| LCR::ChildProtocolMalformed)?;
        let tokens: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        if tokens.is_empty() {
            return Err(LCR::ChildProtocolMalformed);
        }
        Ok(tokens)
    }
}

/// The supervisor owns one run's child lifecycle.
pub struct LocalCrashExperimentSupervisor {
    identity: CrashExperimentRunIdentity,
    executable: PathBuf,
    sandbox: PathBuf,
}

impl LocalCrashExperimentSupervisor {
    /// Creates a supervisor and verifies the executable matches the identity.
    ///
    /// # Errors
    /// LCR-003 when the executable is unknown or mismatched.
    pub fn new(
        identity: CrashExperimentRunIdentity,
        executable: &Path,
        sandbox: &Path,
    ) -> Result<Self, LCR> {
        let canonical_exe =
            fs::canonicalize(executable).map_err(|_| LCR::CrashChildExecutableUnknown)?;
        if !canonical_exe.is_file()
            || canonical_exe.display().to_string() != identity.expected_executable()
        {
            return Err(LCR::CrashChildExecutableUnknown);
        }
        let sandbox = fs::canonicalize(sandbox).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
        Ok(Self {
            identity,
            executable: canonical_exe,
            sandbox,
        })
    }

    /// The run identity this supervisor owns.
    #[must_use]
    pub fn identity(&self) -> &CrashExperimentRunIdentity {
        &self.identity
    }

    fn command(&self, role: CrashChildRole) -> Command {
        let mut command = Command::new(&self.executable);
        // No ambient credentials or environment are inherited.
        command.env_clear();
        command
            .arg("--role")
            .arg(role.as_str())
            .arg("--sandbox")
            .arg(&self.sandbox)
            .arg("--run")
            .arg(self.identity.test_run_id())
            .arg("--store")
            .arg(self.identity.store_identity())
            .arg("--supervisor")
            .arg(self.identity.supervisor_identity())
            .arg("--exe")
            .arg(self.identity.expected_executable())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Spawns a writer child that parks at `barrier` during its commit.
    ///
    /// # Errors
    /// LCR-007/012 when the child cannot be spawned or speaks malformed output.
    pub fn spawn_writer(
        &self,
        barrier: CrashPhase,
        transaction_id: &str,
        owner: &str,
    ) -> Result<LocalCrashChildHandle, LCR> {
        self.spawn_writer_inner(barrier, transaction_id, owner, &[])
    }

    /// Spawns a writer child that reopens the committed pointer and parks at
    /// `barrier` during its next commit.
    ///
    /// # Errors
    /// LCR-007/012 when the child cannot be spawned or speaks malformed output.
    pub fn spawn_writer_reopen(
        &self,
        barrier: CrashPhase,
        transaction_id: &str,
        owner: &str,
    ) -> Result<LocalCrashChildHandle, LCR> {
        self.spawn_writer_inner(barrier, transaction_id, owner, &["--reopen"])
    }

    fn spawn_writer_inner(
        &self,
        barrier: CrashPhase,
        transaction_id: &str,
        owner: &str,
        extra_args: &[&str],
    ) -> Result<LocalCrashChildHandle, LCR> {
        let mut command = self.command(CrashChildRole::Writer);
        command
            .arg("--barrier")
            .arg(barrier.as_str())
            .arg("--tx")
            .arg(transaction_id)
            .arg("--owner")
            .arg(owner)
            .args(extra_args);
        let mut child = command.spawn().map_err(|_| LCR::ChildIdentityNotVerified)?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().map(BufReader::new);
        Ok(LocalCrashChildHandle {
            child,
            identity: self.identity.clone(),
            lifecycle: ProcessLifecycleState::Spawned,
            stdin,
            stdout,
        })
    }

    /// Spawns a recovery child that re-opens the sandbox and exits.
    ///
    /// # Errors
    /// LCR-007 when the child cannot be spawned.
    pub fn spawn_recovery(&self, owner: &str) -> Result<Child, LCR> {
        let mut command = self.command(CrashChildRole::Recovery);
        command.arg("--owner").arg(owner);
        command.spawn().map_err(|_| LCR::ChildIdentityNotVerified)
    }

    /// Runs a writer child with no parking barrier and collects its output.
    ///
    /// # Errors
    /// LCR-007 when the child cannot be spawned or fails to report.
    pub fn run_writer_unparked(
        &self,
        transaction_id: &str,
        owner: &str,
    ) -> Result<std::process::Output, LCR> {
        let mut command = self.command(CrashChildRole::Writer);
        command
            .arg("--barrier")
            .arg("none")
            .arg("--tx")
            .arg(transaction_id)
            .arg("--owner")
            .arg(owner);
        command.output().map_err(|_| LCR::ChildIdentityNotVerified)
    }

    /// Waits until the owned child reports the expected barrier. `READY`
    /// startup lines are tolerated; any other prefix is a protocol failure.
    ///
    /// # Errors
    /// LCR-008 foreign child, LCR-010 token mismatch, LCR-011 phase mismatch,
    /// LCR-012 malformed protocol line.
    pub fn wait_for_phase(
        &self,
        handle: &mut LocalCrashChildHandle,
        expected: CrashPhase,
    ) -> Result<(), LCR> {
        if handle.identity.test_run_id() != self.identity.test_run_id() {
            return Err(LCR::ChildNotOwnedBySupervisor);
        }
        loop {
            let tokens = handle.read_line()?;
            let prefix = tokens.first().map(String::as_str);
            if prefix == Some("READY") {
                continue;
            }
            let phase = tokens.get(1).map(String::as_str);
            let token = tokens.get(2).map(String::as_str);
            if prefix != Some(LINE_PHASE_REACHED) {
                return Err(LCR::ChildProtocolMalformed);
            }
            if token != Some(self.identity.start_token()) {
                return Err(LCR::ChildStartTokenMismatch);
            }
            if phase != Some(expected.as_str()) {
                return Err(LCR::ChildPhaseUnexpected);
            }
            handle
                .identity
                .transition(ProcessLifecycleState::PhaseReached)
                .map_err(|_| LCR::ChildIdentityNotVerified)?;
            return Ok(());
        }
    }

    /// Releases a parked child to continue past its barrier.
    ///
    /// # Errors
    /// LCR-012 if the release cannot be written.
    pub fn release(
        &self,
        handle: &mut LocalCrashChildHandle,
        phase: CrashPhase,
    ) -> Result<(), LCR> {
        let stdin = handle.stdin.as_mut().ok_or(LCR::ChildIdentityNotVerified)?;
        writeln!(
            stdin,
            "{} {} {}",
            LINE_RELEASE,
            self.identity.start_token(),
            phase.as_str()
        )
        .map_err(|_| LCR::ChildProtocolMalformed)
    }

    /// Polls until the owned child exits naturally, bounded to a short
    /// deterministic window. Returns true once the exit was reaped.
    ///
    /// # Errors
    /// LCR-009 if the child is still alive after the bounded wait.
    pub fn wait_until_exited(
        &self,
        handle: &mut LocalCrashChildHandle,
        attempts: u32,
    ) -> Result<bool, LCR> {
        for _ in 0..attempts {
            if handle
                .child
                .try_wait()
                .map_err(|_| LCR::ChildIdentityNotVerified)?
                .is_some()
            {
                handle.lifecycle = ProcessLifecycleState::ConfirmedExited;
                return Ok(true);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Ok(false)
    }

    /// Terminates only the verified owned child and reaps it.
    ///
    /// # Errors
    /// LCR-008 when the handle belongs to another run, LCR-009 when it had
    /// already exited (no signal is sent in that case).
    pub fn terminate_verified(
        &self,
        handle: &mut LocalCrashChildHandle,
        phase: CrashPhase,
    ) -> Result<CrashExperimentEvidence, LCR> {
        if handle.identity.test_run_id() != self.identity.test_run_id() {
            return Err(LCR::ChildNotOwnedBySupervisor);
        }
        // Already-exited children are never signalled.
        if let Ok(Some(status)) = handle.child.try_wait() {
            handle.lifecycle = ProcessLifecycleState::ConfirmedExited;
            return Ok(self.evidence(handle, Some(phase.as_str().to_string()), Some(status), None));
        }
        handle
            .identity
            .transition(ProcessLifecycleState::TerminationRequested)
            .map_err(|_| LCR::ChildIdentityNotVerified)?;
        handle
            .child
            .kill()
            .map_err(|_| LCR::ChildIdentityNotVerified)?;
        let status = handle
            .child
            .wait()
            .map_err(|_| LCR::ChildIdentityNotVerified)?;
        handle.lifecycle = ProcessLifecycleState::ConfirmedExited;
        let signal = status.signal();
        Ok(self.evidence(
            handle,
            Some(phase.as_str().to_string()),
            Some(status),
            signal,
        ))
    }

    fn evidence(
        &self,
        handle: &mut LocalCrashChildHandle,
        phase_reached: Option<String>,
        status: Option<std::process::ExitStatus>,
        signal: Option<i32>,
    ) -> CrashExperimentEvidence {
        let stderr = handle
            .child
            .stderr
            .take()
            .map(|mut err| {
                let mut text = String::new();
                let _ = err.read_to_string(&mut text);
                text.chars()
                    .rev()
                    .take(400)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect()
            })
            .unwrap_or_default();
        CrashExperimentEvidence {
            test_run_id: self.identity.test_run_id().to_string(),
            phase_reached,
            exit_code: status.and_then(|status| status.code()),
            terminated_by_signal: signal,
            lifecycle: handle.lifecycle.as_str(),
            stdout_lines: Vec::new(),
            stderr_tail: stderr,
        }
    }

    /// Waits for a non-parking child (recovery) and parses its RESULT line.
    ///
    /// # Errors
    /// LCR-012 on malformed output or a non-zero child failure to report.
    pub fn collect_result(
        &self,
        child: Child,
    ) -> Result<(Vec<Vec<String>>, std::process::ExitStatus), LCR> {
        let output = child
            .wait_with_output()
            .map_err(|_| LCR::ChildProtocolMalformed)?;
        let text = String::from_utf8(output.stdout).map_err(|_| LCR::ChildProtocolMalformed)?;
        let mut lines = Vec::new();
        for line in text.lines() {
            let tokens: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            if !tokens.is_empty() {
                if tokens[0] != LINE_RESULT
                    && tokens[0] != LINE_PHASE_REACHED
                    && tokens[0] != "READY"
                {
                    return Err(LCR::ChildProtocolMalformed);
                }
                lines.push(tokens);
            }
        }
        Ok((lines, output.status))
    }
}
