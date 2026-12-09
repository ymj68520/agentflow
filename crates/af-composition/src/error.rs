//! Composition errors. These are authoring and driver failures, not new
//! journal events or reducer diagnostics.

use std::fmt;

/// A stable, machine-matchable composition failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositionError {
    code: &'static str,
    message: String,
}

impl CompositionError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// Human-readable detail. The code is the match key.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CompositionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CompositionError {}
