//! Process-wide limits and options.
//!
//! qpdf correspondence: `qpdf::global::Limits` and `qpdf::global::Options` in `libqpdf/qpdf/global_private.hh` and `libqpdf/global.cc`, and the public `qpdf::global::options` namespace in `include/qpdf/global.hh`.
//!
//! qpdf keeps these values in one static object shared by every `QPDF` in
//! the process, and so does flpdf.
//!
//! The parser limits, the stream-filter limit, the PNG, TIFF, RunLength and
//! Flate memory limits, the limit-error counter and qpdf's `default_limits`,
//! `fuzz_mode` and `inspection_mode` options are ported. The `--global`
//! options of the command line set the parser and stream-filter limits;
//! fuzzing harnesses turn on fuzz mode through [`options::set_fuzz_mode`].
//!
//! Fuzz mode does not set qpdf's DCT limits (`dct_max_memory`,
//! `dct_max_progressive_scans`, `dct_throw_on_corrupt_data`) or
//! `doc_max_warnings`, because flpdf's DCT stage and document warning cap do
//! not read them.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// The values of qpdf's `Limits l` and `Options o` statics
/// (`libqpdf/global.cc:8-9`), with their compiled-in defaults
/// (`libqpdf/qpdf/global_private.hh:175-189,244-249`).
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
    flate_max_memory: AtomicU32,
    png_max_memory: AtomicU32,
    run_length_max_memory: AtomicU32,
    tiff_max_memory: AtomicU32,
    inspection_mode: AtomicBool,
    default_limits: AtomicBool,
    fuzz_mode: AtomicBool,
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
            flate_max_memory: AtomicU32::new(0),
            png_max_memory: AtomicU32::new(0),
            run_length_max_memory: AtomicU32::new(0),
            tiff_max_memory: AtomicU32::new(0),
            inspection_mode: AtomicBool::new(false),
            default_limits: AtomicBool::new(true),
            fuzz_mode: AtomicBool::new(false),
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

    /// qpdf `Limits::flate_max_memory()` (default 0, no limit).
    pub(crate) fn flate_max_memory() -> u64 {
        with_state(|state| u64::from(state.flate_max_memory.load(Ordering::Relaxed)))
    }

    /// qpdf `Limits::flate_max_memory(value)`: a value outside the `u32`
    /// range clears the limit.
    pub(crate) fn set_flate_max_memory(value: u64) {
        with_state(|state| store_memory_limit(&state.flate_max_memory, value));
    }

    /// qpdf `Limits::png_max_memory()` (default 0, no limit).
    pub(crate) fn png_max_memory() -> u64 {
        with_state(|state| u64::from(state.png_max_memory.load(Ordering::Relaxed)))
    }

    /// qpdf `Limits::png_max_memory(value)`: a value outside the `u32`
    /// range clears the limit.
    pub(crate) fn set_png_max_memory(value: u64) {
        with_state(|state| store_memory_limit(&state.png_max_memory, value));
    }

    /// qpdf `Limits::run_length_max_memory()` (default 0, no limit).
    pub(crate) fn run_length_max_memory() -> u64 {
        with_state(|state| u64::from(state.run_length_max_memory.load(Ordering::Relaxed)))
    }

    /// qpdf `Limits::run_length_max_memory(value)`: a value outside the
    /// `u32` range clears the limit.
    pub(crate) fn set_run_length_max_memory(value: u64) {
        with_state(|state| store_memory_limit(&state.run_length_max_memory, value));
    }

    /// qpdf `Limits::tiff_max_memory()` (default 0, no limit).
    pub(crate) fn tiff_max_memory() -> u64 {
        with_state(|state| u64::from(state.tiff_max_memory.load(Ordering::Relaxed)))
    }

    /// qpdf `Limits::tiff_max_memory(value)`: a value outside the `u32`
    /// range clears the limit.
    pub(crate) fn set_tiff_max_memory(value: u64) {
        with_state(|state| store_memory_limit(&state.tiff_max_memory, value));
    }

    /// qpdf `Limits::error()`: record one limit error, saturating at
    /// `u32::MAX`.
    pub(crate) fn error() {
        with_state(|state| {
            #[allow(deprecated, reason = "AtomicU32::try_update is newer than Rust 1.89")]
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

/// The memory-limit setters' `util::fits<uint32_t>(value) ? value : 0`
/// (`libqpdf/qpdf/global_private.hh:109-148`).
fn store_memory_limit(slot: &AtomicU32, value: u64) {
    slot.store(u32::try_from(value).unwrap_or(0), Ordering::Relaxed);
}

/// qpdf's `qpdf::global::Options` (`libqpdf/qpdf/global_private.hh:194`).
pub(crate) struct Options;

impl Options {
    /// qpdf `Options::inspection_mode()`.
    pub(crate) fn inspection_mode() -> bool {
        with_state(|state| state.inspection_mode.load(Ordering::Relaxed))
    }

    /// qpdf `Options::inspection_mode(value)`: only `true` has an effect,
    /// and it cannot be undone.
    pub(crate) fn set_inspection_mode(value: bool) {
        if value {
            with_state(|state| state.inspection_mode.store(true, Ordering::Relaxed));
        }
    }

    /// qpdf `QPDF::Doc::no_inspection` (`libqpdf/qpdf/QPDF_private.hh:455-461`):
    /// the document helpers that inspection mode forbids fail with qpdf's
    /// `std::logic_error`.
    pub(crate) fn no_inspection() -> crate::Result<()> {
        if Self::inspection_mode() {
            return Err(crate::Error::Internal(
                "Attempted unsupported operation in inspection mode".to_string(),
            ));
        }
        Ok(())
    }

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

    /// qpdf `Options::fuzz_mode()`.
    pub(crate) fn fuzz_mode() -> bool {
        with_state(|state| state.fuzz_mode.load(Ordering::Relaxed))
    }

    /// qpdf `Options::fuzz_mode(value)` (`libqpdf/global.cc:11-33`): only
    /// `true` has an effect. It tightens the stream decoders' memory limits
    /// so that corrupt input cannot make them allocate without bound.
    pub(crate) fn set_fuzz_mode(value: bool) {
        if value {
            with_state(|state| state.fuzz_mode.store(true, Ordering::Relaxed));
            // qpdf also sets dct_max_memory(10'000'000),
            // dct_max_progressive_scans(50), dct_throw_on_corrupt_data(true)
            // and doc_max_warnings(200) here; flpdf does not read those
            // limits yet.
            Limits::set_png_max_memory(1_000_000);
            Limits::set_flate_max_memory(200_000);
            Limits::set_run_length_max_memory(1_000_000);
            Limits::set_tiff_max_memory(1_000_000);
        }
    }
}

/// Process-wide options, qpdf's public `qpdf::global::options` namespace
/// (`include/qpdf/global.hh:70-193`).
pub mod options {
    /// Report whether inspection mode is on.
    ///
    /// Inspection mode is off by default.
    pub fn inspection_mode() -> bool {
        super::Options::inspection_mode()
    }

    /// Turn on inspection mode when `value` is `true`.
    ///
    /// Inspection mode is a restrictive mode for looking at badly damaged
    /// files. Opening a file then never fails because its cross-reference
    /// data cannot be read or reconstructed: the failure becomes a warning
    /// and the objects found so far stay available. Repairs that change the
    /// document, such as setting a missing catalog `/Type`, are skipped, and
    /// the document helpers' `get` functions return
    /// [`Error::Internal`](crate::Error::Internal). Turn it on before opening
    /// any document. The setting applies to the whole process and cannot be
    /// turned off again: passing `false` does nothing.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// flpdf::global::options::set_inspection_mode(true);
    /// assert!(flpdf::global::options::inspection_mode());
    /// ```
    #[doc(alias = "inspection_mode")]
    pub fn set_inspection_mode(value: bool) {
        super::Options::set_inspection_mode(value);
    }

    /// Report whether fuzz mode is on.
    ///
    /// Fuzz mode is off by default.
    pub fn fuzz_mode() -> bool {
        super::Options::fuzz_mode()
    }

    /// Turn on fuzz mode when `value` is `true`.
    ///
    /// Fuzz mode is meant for fuzzing harnesses. It sets low memory limits
    /// for the PNG and TIFF predictors and the RunLength and Flate decoders,
    /// so that corrupt input fails with an error instead of allocating large
    /// buffers. Such limits would reject legitimate large PDF files, so they
    /// are off during normal use. The setting applies to the whole process
    /// and cannot be turned off again: passing `false` does nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// flpdf::global::options::set_fuzz_mode(true);
    /// assert!(flpdf::global::options::fuzz_mode());
    /// ```
    #[doc(alias = "fuzz_mode")]
    pub fn set_fuzz_mode(value: bool) {
        super::Options::set_fuzz_mode(value);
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
        assert_eq!(Limits::flate_max_memory(), 0);
        assert_eq!(Limits::png_max_memory(), 0);
        assert_eq!(Limits::run_length_max_memory(), 0);
        assert_eq!(Limits::tiff_max_memory(), 0);
        assert!(Options::default_limits());
        assert!(!Options::fuzz_mode());
    }

    #[test]
    fn memory_limits_outside_u32_clear_the_limit() {
        Limits::set_png_max_memory(u64::from(u32::MAX));
        assert_eq!(Limits::png_max_memory(), u64::from(u32::MAX));
        Limits::set_png_max_memory(u64::from(u32::MAX) + 1);
        assert_eq!(Limits::png_max_memory(), 0);
    }

    #[test]
    fn inspection_mode_cannot_be_turned_off() {
        assert!(!super::options::inspection_mode());
        assert!(Options::no_inspection().is_ok());
        super::options::set_inspection_mode(true);
        super::options::set_inspection_mode(false);
        assert!(super::options::inspection_mode());
        assert!(matches!(
            Options::no_inspection(),
            Err(crate::Error::Internal(message))
                if message == "Attempted unsupported operation in inspection mode"
        ));
    }

    #[test]
    fn fuzz_mode_sets_qpdf_memory_limits() {
        Options::set_fuzz_mode(false);
        assert!(!super::options::fuzz_mode());
        assert_eq!(Limits::png_max_memory(), 0);
        super::options::set_fuzz_mode(true);
        assert!(super::options::fuzz_mode());
        assert_eq!(Limits::png_max_memory(), 1_000_000);
        assert_eq!(Limits::flate_max_memory(), 200_000);
        assert_eq!(Limits::run_length_max_memory(), 1_000_000);
        assert_eq!(Limits::tiff_max_memory(), 1_000_000);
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
