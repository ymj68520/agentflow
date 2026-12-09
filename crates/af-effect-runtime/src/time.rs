//! Explicit logical time for grant/lease expiry checks (v6 §24.6 reducer
//! purity: no wall clock). Callers pass the current logical instant; the
//! security state never reads the machine clock.

/// Monotonic logical instant (test input; never derived from a wall clock).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct LogicalInstant(pub u64);

impl LogicalInstant {
    /// `true` when `self` is strictly after the expiry instant.
    #[must_use]
    pub fn is_expired(self, expiry: Option<Self>) -> bool {
        expiry.is_some_and(|at| self > at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_is_explicit_input() {
        assert!(!LogicalInstant(5).is_expired(Some(LogicalInstant(5))));
        assert!(LogicalInstant(6).is_expired(Some(LogicalInstant(5))));
        assert!(!LogicalInstant(100).is_expired(None));
    }
}
