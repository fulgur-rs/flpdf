//! Process-wide parser limits.
//!
//! qpdf correspondence: `qpdf::global::Limits` in `libqpdf/qpdf/global_private.hh` and `libqpdf/global.cc`.
//!
//! qpdf keeps these values in one static object shared by every `QPDF` in
//! the process; the atomics below are the same single process-wide store.
//!
//! The parser limits, the stream-filter limit, the limit-error counter and
//! qpdf's `default_limits` option are ported. The `--global` options of the
//! command line set them through [`Limits`] and [`Options`].

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// The values of qpdf's `Limits l` and `Options o` statics
/// (`libqpdf/global.cc:8-9`), with their compiled-in defaults
/// (`libqpdf/qpdf/global_private.hh:175-186,244-249`).
struct State {
    errors: AtomicU32,
    parser_max_nesting: AtomicU32,
    parser_max_errors: AtomicU32,
    parser_max_errors_set: AtomicBool,
    parser_max_container_size: AtomicU32,
    parser_max_container_size_damaged: AtomicU32,
    parser_max_container_size_damaged_set: AtomicBool,
    max_stream_filters: AtomicU32,
    max_stream_filters_set: AtomicBool,
    default_limits: AtomicBool,
}

impl State {
    // cov:ignore-start: a const initializer, evaluated at compile time
    const fn new() -> Self {
        Self {
            errors: AtomicU32::new(0),
            parser_max_nesting: AtomicU32::new(499),
            parser_max_errors: AtomicU32::new(15),
            parser_max_errors_set: AtomicBool::new(false),
            parser_max_container_size: AtomicU32::new(u32::MAX),
            parser_max_container_size_damaged: AtomicU32::new(5_000),
            parser_max_container_size_damaged_set: AtomicBool::new(false),
            max_stream_filters: AtomicU32::new(25),
            max_stream_filters_set: AtomicBool::new(false),
            default_limits: AtomicBool::new(true),
        }
    }
    // cov:ignore-end
}

#[cfg(not(test))]
static STATE: State = State::new();

// Unit tests run in parallel threads of one process. Per-thread state keeps a
// limit set or an error recorded by one test out of another test; built
// binaries keep qpdf's single process-wide store.
// qpdf-deviation-start: unit-test builds only; per-thread state isolates parallel tests
#[cfg(test)]
thread_local! {
    static STATE: State = const { State::new() };
}
// qpdf-deviation-end

fn with_state<T>(f: impl FnOnce(&State) -> T) -> T {
    #[cfg(not(test))]
    {
        f(&STATE)
    }
    #[cfg(test)]
    {
        STATE.with(f)
    }
}

/// qpdf's `qpdf::global::Limits` (`libqpdf/qpdf/global_private.hh:11`).
pub(crate) struct Limits;

impl Limits {
    /// qpdf `Limits::parser_max_nesting()` (default 499).
    pub(crate) fn parser_max_nesting() -> u32 {
        with_state(|state| state.parser_max_nesting.load(Ordering::Relaxed))
    }

    /// qpdf `Limits::parser_max_nesting(value)`.
    pub(crate) fn set_parser_max_nesting(value: u32) {
        with_state(|state| state.parser_max_nesting.store(value, Ordering::Relaxed));
    }

    /// qpdf `Limits::parser_max_errors()` (default 15).
    pub(crate) fn parser_max_errors() -> u32 {
        with_state(|state| state.parser_max_errors.load(Ordering::Relaxed))
    }

    /// qpdf `Limits::parser_max_errors(value)`.
    pub(crate) fn set_parser_max_errors(value: u32) {
        with_state(|state| {
            state.parser_max_errors_set.store(true, Ordering::Relaxed);
            state.parser_max_errors.store(value, Ordering::Relaxed);
        });
    }

    /// qpdf `Limits::parser_max_container_size(damaged)`: unlimited for
    /// ordinary parsing, 5,000 elements while parsing damaged data.
    pub(crate) fn parser_max_container_size(damaged: bool) -> u32 {
        with_state(|state| {
            if damaged {
                state
                    .parser_max_container_size_damaged
                    .load(Ordering::Relaxed)
            } else {
                state.parser_max_container_size.load(Ordering::Relaxed)
            }
        })
    }

    /// qpdf `Limits::parser_max_container_size(damaged, value)`
    /// (`libqpdf/global.cc:34-43`).
    pub(crate) fn set_parser_max_container_size(damaged: bool, value: u32) {
        with_state(|state| {
            if damaged {
                state
                    .parser_max_container_size_damaged_set
                    .store(true, Ordering::Relaxed);
                state
                    .parser_max_container_size_damaged
                    .store(value, Ordering::Relaxed);
            } else {
                state
                    .parser_max_container_size
                    .store(value, Ordering::Relaxed);
            }
        });
    }

    /// qpdf `Limits::max_stream_filters()` (default 25).
    pub(crate) fn max_stream_filters() -> u32 {
        with_state(|state| state.max_stream_filters.load(Ordering::Relaxed))
    }

    /// qpdf `Limits::max_stream_filters(value)`.
    pub(crate) fn set_max_stream_filters(value: u32) {
        with_state(|state| {
            state.max_stream_filters_set.store(true, Ordering::Relaxed);
            state.max_stream_filters.store(value, Ordering::Relaxed);
        });
    }

    /// qpdf `Limits::error()`: record one limit error, saturating at
    /// `u32::MAX`.
    pub(crate) fn error() {
        with_state(|state| {
            let _ = state
                .errors
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |errors| {
                    errors.checked_add(1)
                });
        });
    }

    /// qpdf `Limits::errors()`.
    pub(crate) fn errors() -> u32 {
        with_state(|state| state.errors.load(Ordering::Relaxed))
    }

    /// qpdf `Limits::disable_defaults()` (`libqpdf/global.cc:45-57`): drop
    /// every default limit the caller has not set explicitly.
    fn disable_defaults() {
        with_state(|state| {
            if !state.parser_max_errors_set.load(Ordering::Relaxed) {
                state.parser_max_errors.store(0, Ordering::Relaxed);
            }
            if !state
                .parser_max_container_size_damaged_set
                .load(Ordering::Relaxed)
            {
                state
                    .parser_max_container_size_damaged
                    .store(u32::MAX, Ordering::Relaxed);
            }
            if !state.max_stream_filters_set.load(Ordering::Relaxed) {
                state.max_stream_filters.store(u32::MAX, Ordering::Relaxed);
            }
        });
    }
}

/// qpdf's `qpdf::global::Options` (`libqpdf/qpdf/global_private.hh:194`).
pub(crate) struct Options;

impl Options {
    /// qpdf `Options::default_limits()`.
    #[cfg(test)]
    pub(crate) fn default_limits() -> bool {
        with_state(|state| state.default_limits.load(Ordering::Relaxed))
    }

    /// qpdf `Options::default_limits(value)`: only `false` has an effect,
    /// and it cannot be undone.
    pub(crate) fn set_default_limits(value: bool) {
        if !value {
            with_state(|state| state.default_limits.store(false, Ordering::Relaxed));
            Limits::disable_defaults();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Limits, Options};

    #[test]
    fn defaults_match_qpdf() {
        assert_eq!(Limits::parser_max_nesting(), 499);
        assert_eq!(Limits::parser_max_errors(), 15);
        assert_eq!(Limits::parser_max_container_size(false), u32::MAX);
        assert_eq!(Limits::parser_max_container_size(true), 5_000);
        assert_eq!(Limits::max_stream_filters(), 25);
        assert!(Options::default_limits());
    }

    #[test]
    fn setters_replace_the_defaults() {
        Limits::set_parser_max_nesting(4);
        Limits::set_parser_max_errors(2);
        Limits::set_parser_max_container_size(false, 3);
        Limits::set_parser_max_container_size(true, 9);
        Limits::set_max_stream_filters(7);
        assert_eq!(Limits::parser_max_nesting(), 4);
        assert_eq!(Limits::parser_max_errors(), 2);
        assert_eq!(Limits::parser_max_container_size(false), 3);
        assert_eq!(Limits::parser_max_container_size(true), 9);
        assert_eq!(Limits::max_stream_filters(), 7);
    }

    #[test]
    fn disabling_default_limits_keeps_explicit_values() {
        Limits::set_parser_max_errors(3);
        Options::set_default_limits(true);
        assert!(Options::default_limits());
        Options::set_default_limits(false);
        assert!(!Options::default_limits());
        assert_eq!(Limits::parser_max_errors(), 3);
        assert_eq!(Limits::parser_max_container_size(true), u32::MAX);
        assert_eq!(Limits::max_stream_filters(), u32::MAX);
        assert_eq!(Limits::parser_max_container_size(false), u32::MAX);
    }

    #[test]
    fn disabling_default_limits_clears_unset_parser_errors() {
        Options::set_default_limits(false);
        assert_eq!(Limits::parser_max_errors(), 0);
    }

    #[test]
    fn error_increments_the_process_counter() {
        let before = Limits::errors();
        Limits::error();
        assert!(Limits::errors() > before);
    }
}
