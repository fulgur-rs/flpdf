//! Process-wide parser limits.
//!
//! qpdf correspondence: `qpdf::global::Limits`
//! (`libqpdf/qpdf/global_private.hh:11-183`, `libqpdf/global.cc`). qpdf keeps
//! these values in one static object shared by every `QPDF` in the process;
//! the atomics below are the same single process-wide store.
//!
//! Only the parser limits and the limit-error counter are ported so far. The
//! setters behind qpdf's `--global` options and `qpdf_global_set_uint32` are
//! not exposed yet, so every limit keeps qpdf's compiled-in default.

use std::sync::atomic::{AtomicU32, Ordering};

/// qpdf `Limits::errors_`: how many limit errors were recorded.
#[cfg(not(test))]
static ERRORS: AtomicU32 = AtomicU32::new(0);

// Unit tests run in parallel threads of one process. A per-thread counter
// keeps a limit error recorded by one test out of another test's job
// summary; built binaries keep qpdf's single process-wide counter.
// qpdf-deviation-start: unit-test builds only; a per-thread counter isolates parallel tests
#[cfg(test)]
thread_local! {
    static ERRORS: AtomicU32 = const { AtomicU32::new(0) };
}
// qpdf-deviation-end

fn with_errors<T>(f: impl FnOnce(&AtomicU32) -> T) -> T {
    #[cfg(not(test))]
    {
        f(&ERRORS)
    }
    #[cfg(test)]
    {
        ERRORS.with(f)
    }
}

/// qpdf's `qpdf::global::Limits` (`libqpdf/qpdf/global_private.hh:11`).
pub(crate) struct Limits;

impl Limits {
    /// qpdf `Limits::parser_max_nesting()` (default `parser_max_nesting_{499}`).
    pub(crate) const fn parser_max_nesting() -> u32 {
        499
    }

    /// qpdf `Limits::parser_max_errors()` (default `parser_max_errors_{15}`).
    pub(crate) const fn parser_max_errors() -> u32 {
        15
    }

    /// qpdf `Limits::parser_max_container_size(damaged)`: unlimited for
    /// ordinary parsing, 5,000 elements while parsing damaged data.
    pub(crate) const fn parser_max_container_size(damaged: bool) -> u32 {
        if damaged {
            5_000
        } else {
            u32::MAX
        }
    }

    /// qpdf `Limits::error()`: record one limit error, saturating at
    /// `u32::MAX`.
    pub(crate) fn error() {
        with_errors(|counter| {
            let _ = counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |errors| {
                errors.checked_add(1)
            });
        });
    }

    /// qpdf `Limits::errors()`.
    pub(crate) fn errors() -> u32 {
        with_errors(|counter| counter.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::Limits;

    #[test]
    fn defaults_match_qpdf() {
        assert_eq!(Limits::parser_max_nesting(), 499);
        assert_eq!(Limits::parser_max_errors(), 15);
        assert_eq!(Limits::parser_max_container_size(false), u32::MAX);
        assert_eq!(Limits::parser_max_container_size(true), 5_000);
    }

    #[test]
    fn error_increments_the_process_counter() {
        let before = Limits::errors();
        Limits::error();
        assert!(Limits::errors() > before);
    }
}
