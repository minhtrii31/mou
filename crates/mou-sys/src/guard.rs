//! Keeps panics inside Rust.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};

static PANICS: AtomicU32 = AtomicU32::new(0);

/// How many panics were caught since the start.
pub fn panics() -> u32 {
    PANICS.load(Ordering::Relaxed)
}

/// Runs a callback body. After a panic, the caller gets `fallback` instead of an unwinding stack.
pub fn guard<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(v) => v,
        Err(payload) => {
            PANICS.fetch_add(1, Ordering::Relaxed);
            // Dropping the payload could panic again.
            std::mem::forget(payload);
            fallback
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_the_fallback() {
        let before = panics();
        assert_eq!(guard(7, || panic!("expected in this test")), 7);
        assert_eq!(guard(7, || 1), 1);
        assert!(panics() > before);
    }
}
