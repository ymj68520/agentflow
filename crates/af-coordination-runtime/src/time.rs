//! Virtual coordination clock: lease expiry and fairness ticks are
//! explicit test inputs (no wall clock; deterministic competition).

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct VirtualTick(pub u64);

impl VirtualTick {
    #[must_use]
    pub fn is_expired(self, expiry: Option<Self>) -> bool {
        expiry.is_some_and(|at| self > at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_explicit() {
        assert!(!VirtualTick(3).is_expired(Some(VirtualTick(3))));
        assert!(VirtualTick(4).is_expired(Some(VirtualTick(3))));
        assert!(!VirtualTick(99).is_expired(None));
    }
}
