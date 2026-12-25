use std::panic::{AssertUnwindSafe, catch_unwind};

/// Runs `action`, turning a panic into `None`. The panic hook has already logged
/// the message by the time this returns.
pub(crate) fn contain<T>(what: &str, action: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(action)) {
        Ok(value) => Some(value),
        Err(_) => {
            tracing::error!(what, "contained a panic at the FFI boundary");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[expect(clippy::panic)]
    fn panics_become_none() {
        assert_eq!(super::contain("fine", || 1), Some(1));
        assert_eq!(super::contain("broken", || -> i32 { panic!("expected") }), None);
    }
}
