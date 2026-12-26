#![no_main]

//! Fuzz qpdf JSON parsing and JSON-to-PDF import.
//!
//! Mirrors qpdf's `fuzz/json_fuzzer.cc`: each input is parsed with
//! `JSON::parse` (here [`flpdf::json::Json::parse`]) and then imported with
//! `QPDF::createFromJSON` (here [`flpdf::Pdf::create_from_json_with_options`]).
//! Parse and import errors are expected; a panic, abort, sanitizer failure,
//! OOM, or timeout is a bug.

use std::io::Cursor;
use std::sync::Arc;

use flpdf::json::Json;
use flpdf::{Pdf, PdfOpenOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // qpdf's fuzzers turn on fuzz mode before each input (`fuzz/qpdf_fuzzer.cc:21`).
    flpdf::global::options::set_fuzz_mode(true);
    let _ = Json::parse(data);
    // `create_from_json` requires a `'static` source, so share one owned copy.
    let shared: Arc<[u8]> = Arc::from(data);
    let _ = Pdf::create_from_json_with_options(
        Cursor::new(shared),
        "json",
        PdfOpenOptions {
            // Keep import warnings off stderr, as the other targets do.
            suppress_warnings: true,
            ..PdfOpenOptions::default()
        },
    );
});
