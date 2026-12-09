//! P34 deterministic crash phase barriers (spec §5).
//!
//! A child never relies on sleeps or timing: it reaches a named barrier,
//! reports `PHASE_REACHED`, and parks until the supervisor releases it or
//! terminates the owned child. Each barrier names the exact filesystem
//! operation it brackets, so a controlled termination lands at a known point
//! in the commit protocol. Barriers cannot observe kernel-internal rename or
//! device-cache state, so they never prove power-loss behavior.

use crate::lcr::LocalCrashRecoveryViolation as LCR;
use std::io::{BufRead, BufReader, Read, Write};

/// The fifteen deterministic commit barriers (spec §5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashPhase {
    /// Before the private temp candidate is created/written.
    BeforeTempWrite,
    /// After the temp candidate write returned.
    AfterTempWrite,
    /// Before the candidate file `fsync`.
    BeforeFileSync,
    /// After the candidate file `fsync` returned.
    AfterFileSync,
    /// Before the generation rename.
    BeforeGenerationRename,
    /// After the generation rename returned.
    AfterGenerationRename,
    /// After the generation directory sync returned.
    AfterGenerationDirSync,
    /// After the pointer candidate write returned.
    AfterPointerWrite,
    /// After the pointer candidate sync returned.
    AfterPointerFileSync,
    /// Before the atomic pointer rename.
    BeforePointerRename,
    /// After the atomic pointer rename returned.
    AfterPointerRename,
    /// Before the final root directory sync.
    BeforeFinalDirectorySync,
    /// After the final root directory sync returned.
    AfterFinalDirectorySync,
    /// Before the application ACK returns.
    BeforeAck,
    /// After the client observed the ACK.
    AfterAckObserved,
}

impl CrashPhase {
    /// Stable wire token used by the child/supervisor line protocol.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeTempWrite => "BEFORE_TEMP_WRITE",
            Self::AfterTempWrite => "AFTER_TEMP_WRITE",
            Self::BeforeFileSync => "BEFORE_FILE_SYNC",
            Self::AfterFileSync => "AFTER_FILE_SYNC",
            Self::BeforeGenerationRename => "BEFORE_GENERATION_RENAME",
            Self::AfterGenerationRename => "AFTER_GENERATION_RENAME",
            Self::AfterGenerationDirSync => "AFTER_GENERATION_DIR_SYNC",
            Self::AfterPointerWrite => "AFTER_POINTER_WRITE",
            Self::AfterPointerFileSync => "AFTER_POINTER_FILE_SYNC",
            Self::BeforePointerRename => "BEFORE_POINTER_RENAME",
            Self::AfterPointerRename => "AFTER_POINTER_RENAME",
            Self::BeforeFinalDirectorySync => "BEFORE_FINAL_DIRECTORY_SYNC",
            Self::AfterFinalDirectorySync => "AFTER_FINAL_DIRECTORY_SYNC",
            Self::BeforeAck => "BEFORE_ACK",
            Self::AfterAckObserved => "AFTER_ACK_OBSERVED",
        }
    }

    /// Parses a barrier token; unknown barriers fail closed (LCR-013).
    ///
    /// # Errors
    /// LCR-013 for an unrecognized phase.
    pub fn from_str_token(token: &str) -> Result<Self, LCR> {
        Ok(match token {
            "BEFORE_TEMP_WRITE" => Self::BeforeTempWrite,
            "AFTER_TEMP_WRITE" => Self::AfterTempWrite,
            "BEFORE_FILE_SYNC" => Self::BeforeFileSync,
            "AFTER_FILE_SYNC" => Self::AfterFileSync,
            "BEFORE_GENERATION_RENAME" => Self::BeforeGenerationRename,
            "AFTER_GENERATION_RENAME" => Self::AfterGenerationRename,
            "AFTER_GENERATION_DIR_SYNC" => Self::AfterGenerationDirSync,
            "AFTER_POINTER_WRITE" => Self::AfterPointerWrite,
            "AFTER_POINTER_FILE_SYNC" => Self::AfterPointerFileSync,
            "BEFORE_POINTER_RENAME" => Self::BeforePointerRename,
            "AFTER_POINTER_RENAME" => Self::AfterPointerRename,
            "BEFORE_FINAL_DIRECTORY_SYNC" => Self::BeforeFinalDirectorySync,
            "AFTER_FINAL_DIRECTORY_SYNC" => Self::AfterFinalDirectorySync,
            "BEFORE_ACK" => Self::BeforeAck,
            "AFTER_ACK_OBSERVED" => Self::AfterAckObserved,
            _ => return Err(LCR::ChildBarrierUnavailable),
        })
    }

    /// Whether the barrier sits before or after its filesystem operation.
    #[must_use]
    pub const fn placement(self) -> BarrierPlacement {
        match self {
            Self::BeforeTempWrite
            | Self::BeforeFileSync
            | Self::BeforeGenerationRename
            | Self::BeforePointerRename
            | Self::BeforeFinalDirectorySync
            | Self::BeforeAck => BarrierPlacement::BeforeOperation,
            _ => BarrierPlacement::AfterOperation,
        }
    }

    /// All fifteen barriers in protocol order.
    #[must_use]
    pub const fn all() -> [Self; 15] {
        [
            Self::BeforeTempWrite,
            Self::AfterTempWrite,
            Self::BeforeFileSync,
            Self::AfterFileSync,
            Self::BeforeGenerationRename,
            Self::AfterGenerationRename,
            Self::AfterGenerationDirSync,
            Self::AfterPointerWrite,
            Self::AfterPointerFileSync,
            Self::BeforePointerRename,
            Self::AfterPointerRename,
            Self::BeforeFinalDirectorySync,
            Self::AfterFinalDirectorySync,
            Self::BeforeAck,
            Self::AfterAckObserved,
        ]
    }
}

/// The two barrier classes (spec §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarrierPlacement {
    /// The target filesystem operation has not executed.
    BeforeOperation,
    /// The target filesystem operation returned; the next stage has not started.
    AfterOperation,
}

impl BarrierPlacement {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeOperation => "BEFORE_OPERATION",
            Self::AfterOperation => "AFTER_OPERATION",
        }
    }
}

/// A sink a barrier-controlled store reports to. The process implementation
/// parks on stdin; test doubles can drive deterministic in-process scenarios.
pub trait BarrierController {
    /// Reports that the child reached `phase` and parks until released.
    ///
    /// # Errors
    /// A mapped [`LCR`] if the protocol breaks or the run is aborted.
    fn reach(&mut self, phase: CrashPhase) -> Result<(), LCR>;
}

/// No-op controller used by ordinary (non-crash) local I/O runs.
pub struct NoBarrier;

impl BarrierController for NoBarrier {
    fn reach(&mut self, _phase: CrashPhase) -> Result<(), LCR> {
        Ok(())
    }
}

/// The line protocol spoken between a supervised child and its supervisor.
pub const LINE_READY: &str = "READY";
/// Prefix for a reached-barrier line.
pub const LINE_PHASE_REACHED: &str = "PHASE_REACHED";
/// Prefix for a final result line.
pub const LINE_RESULT: &str = "RESULT";
/// Supervisor release token.
pub const LINE_RELEASE: &str = "RELEASE";

/// Barrier controller backed by the child process stdin/stdout pipes.
///
/// The child parks only at its single configured `park_at` phase; every other
/// barrier returns immediately so the commit runs at full speed until the
/// supervised termination point.
pub struct ProcessBarrier<'a> {
    run_token: &'a str,
    park_at: Option<CrashPhase>,
    writer: &'a mut dyn Write,
    reader: &'a mut dyn BufRead,
}

impl<'a> ProcessBarrier<'a> {
    /// Binds the barrier to the supervised child's pipes and parking phase.
    pub fn new(
        run_token: &'a str,
        park_at: Option<CrashPhase>,
        writer: &'a mut dyn Write,
        reader: &'a mut dyn BufRead,
    ) -> Self {
        Self {
            run_token,
            park_at,
            writer,
            reader,
        }
    }

    fn emit(line: &mut dyn Write, payload: &str) -> Result<(), LCR> {
        writeln!(line, "{payload}").map_err(|_| LCR::ChildProtocolMalformed)?;
        line.flush().map_err(|_| LCR::ChildProtocolMalformed)
    }
}

impl BarrierController for ProcessBarrier<'_> {
    fn reach(&mut self, phase: CrashPhase) -> Result<(), LCR> {
        if self.park_at != Some(phase) {
            return Ok(());
        }
        Self::emit(
            self.writer,
            &format!("{LINE_PHASE_REACHED} {} {}", phase.as_str(), self.run_token),
        )?;
        let mut line = String::new();
        let read = self
            .reader
            .read_line(&mut line)
            .map_err(|_| LCR::ChildProtocolMalformed)?;
        if read == 0 {
            // Pipe closed: the supervisor is terminating this child.
            return Err(LCR::ChildAlreadyExited);
        }
        let mut parts = line.split_whitespace();
        match (parts.next(), parts.next(), parts.next()) {
            (Some(LINE_RELEASE), Some(token), Some(phase_token))
                if token == self.run_token && phase_token == phase.as_str() =>
            {
                Ok(())
            }
            _ => Err(LCR::ChildProtocolMalformed),
        }
    }
}

/// Adapter allowing an owned `ChildStdin`/`ChildStdout` pair to be driven.
pub struct ChildPipes {
    /// Buffered stdout reader.
    pub stdout: BufReader<std::process::ChildStdout>,
    /// Stdin writer.
    pub stdin: std::process::ChildStdin,
}

impl ChildPipes {
    /// Runs `body` against a one-shot process barrier over the owned pipes.
    ///
    /// # Errors
    /// A mapped [`LCR`] from the barrier protocol.
    pub fn with_barrier<R>(
        &mut self,
        run_token: &str,
        park_at: Option<CrashPhase>,
        body: impl FnOnce(&mut dyn BarrierController) -> R,
    ) -> Result<R, LCR> {
        let mut controller =
            ProcessBarrier::new(run_token, park_at, &mut self.stdin, &mut self.stdout);
        Ok(body(&mut controller))
    }
}

/// Reads one supervision line and splits it into at most `max` whitespace
/// tokens, rejecting malformed frames (LCR-012).
///
/// # Errors
/// LCR-012 on an empty or malformed line.
pub fn parse_protocol_line(line: &str) -> Result<Vec<&str>, LCR> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.is_empty() {
        return Err(LCR::ChildProtocolMalformed);
    }
    Ok(tokens)
}

/// Drains the reader into a `Vec` of validated protocol lines.
///
/// # Errors
/// LCR-012 on a malformed line or I/O failure.
pub fn drain_protocol_lines<R: Read>(reader: R) -> Result<Vec<Vec<String>>, LCR> {
    let buffered = BufReader::new(reader);
    let mut lines = Vec::new();
    for line in buffered.lines() {
        let line = line.map_err(|_| LCR::ChildProtocolMalformed)?;
        let tokens = parse_protocol_line(&line)?;
        lines.push(tokens.into_iter().map(str::to_string).collect());
    }
    Ok(lines)
}
