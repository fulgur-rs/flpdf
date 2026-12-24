//! Inputs that crashed flpdf on qpdf 12.4.3's qtest corpus.
//!
//! The fixtures under `tests/fixtures/qpdf-12.4.3/` are copied unchanged from
//! qpdf 12.4.3's `qpdf/qtest/qpdf/` (see that directory's `QPDF-NOTICE.md`).
//!
//! * `bound-checks` 3 to 6: a linearization hint table whose shared object
//!   group counts use zero-width fields, so the bit stream never runs out. qpdf
//!   rejects a count larger than the number of objects in the file before it
//!   allocates for it (`QPDF_linearization.cc:717-727,767-773`). Row 4 is a
//!   plausible count whose entries overrun the stream, which the bound leaves
//!   to the bit stream.
//! * `qpdf-json` 113: an update replaces an object stream with inline stream
//!   data, and resolving a later object reads that stream back from the JSON
//!   input while the JSON parser is still reading the same input
//!   (`JSON.cc:816-824`).

use flpdf::job::Job;
use flpdf::linearization::check::{check_linearization, LinearizationCheckError};
use flpdf::linearization::show::show_linearization_bytes_with_warnings;
use flpdf::pipeline::{Pipeline, PipelineHandle, PipelineResult};
use flpdf::{Logger, ObjectRef, Pdf, PdfOpenOptions};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/qpdf-12.4.3")
        .join(name)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(fixture_path(name)).expect("fixture is readable")
}

fn open_named(bytes: Vec<u8>, name: &str) -> Pdf<Cursor<Vec<u8>>> {
    Pdf::open_with_options(
        Cursor::new(bytes),
        PdfOpenOptions {
            description: name.as_bytes().to_vec(),
            ..PdfOpenOptions::default()
        },
    )
    .expect("fixture opens")
}

/// The qpdf damage message `check_linearization` returns for `name`.
fn check_damage(name: &str) -> String {
    let bytes = fixture(name);
    let mut pdf = open_named(bytes.clone(), name);
    match check_linearization(&mut pdf, &bytes) {
        Err(LinearizationCheckError::Exc(error)) => {
            String::from_utf8(error.what_bytes().to_vec()).expect("UTF-8 message")
        }
        other => panic!("expected a damaged-PDF error, got {other:?}"),
    }
}

#[test]
fn check_rejects_a_shared_object_group_count_above_the_object_count() {
    assert_eq!(
        check_damage("linearization-nshared-total.pdf"),
        "linearization-nshared-total.pdf (linearization hint table, offset 1288): \
         number of shared object groups exceeds number of objects in file"
    );
}

#[test]
fn check_rejects_a_page_shared_object_count_above_the_object_count() {
    assert_eq!(
        check_damage("linearization-page-nshared-objects.pdf"),
        "linearization-page-nshared-objects.pdf (linearization hint table, offset 1288): \
         page 0: number of shared objects exceeds number of objects in file"
    );
}

#[test]
fn check_rejects_a_garbage_shared_object_group_count_before_reading_it() {
    // Before the bound, this table failed later, in the bit stream.
    assert_eq!(
        check_damage("linearization-large-vector-alloc.pdf"),
        "linearization-large-vector-alloc.pdf (linearization hint table, offset 1183): \
         number of shared object groups exceeds number of objects in file"
    );
}

#[test]
fn show_linearization_reports_the_bound_as_its_only_warning() {
    for (name, detail) in [
        (
            "linearization-nshared-total.pdf",
            "number of shared object groups exceeds number of objects in file",
        ),
        (
            "linearization-page-nshared-objects.pdf",
            "page 0: number of shared objects exceeds number of objects in file",
        ),
    ] {
        let output =
            show_linearization_bytes_with_warnings(&fixture(name), name).expect("show runs");
        assert!(output.dump.is_empty(), "{name}: no dump after the damage");
        assert_eq!(
            output.warnings,
            vec![format!("{name} (linearization hint table, offset 1288): {detail}").into_bytes()],
            "{name}"
        );
    }
}

struct Capture(Arc<Mutex<Vec<u8>>>);

impl Pipeline for Capture {
    fn identifier(&self) -> &str {
        "capture"
    }

    fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
        self.0.lock().expect("capture").extend_from_slice(data);
        Ok(())
    }

    fn finish(&mut self) -> PipelineResult<()> {
        Ok(())
    }
}

#[test]
fn show_linearization_keeps_a_bit_stream_overflow_as_a_runtime_warning() {
    // The bound does not turn this overflow into damage. (qpdf 12.4.3's
    // show_data also dumps the tables read so far before the runtime error
    // escapes; that rework of --show-linearization is separate Phase 2c
    // work, so this pins only the error's classification.)
    let name = "linearization-shared-overflow.pdf";
    let output = show_linearization_bytes_with_warnings(&fixture(name), name).expect("show runs");
    assert!(output.dump.is_empty());
    assert_eq!(
        output.warnings,
        vec![
            format!("{name}: overflow reading bit stream: wanted = 32; available = 24")
                .into_bytes()
        ]
    );
}

/// `qpdf --check <name>` through the job: stdout and stderr interleaved, as
/// the qtest driver sees them.
fn job_check_output(name: &str) -> String {
    let out = Arc::new(Mutex::new(Vec::new()));
    let logger = Logger::create();
    logger.set_output_streams(
        Some(PipelineHandle::new(Capture(Arc::clone(&out)))),
        Some(PipelineHandle::new(Capture(Arc::clone(&out)))),
    );
    let mut job = Job::new();
    job.set_message_prefix("qpdf");
    job.set_logger(logger);
    job.set_input_name(name);
    let mut pdf = open_named(fixture(name), name);
    let _ = job.check(&mut pdf);
    let bytes = out.lock().expect("capture").clone();
    String::from_utf8(bytes).expect("UTF-8 output")
}

#[test]
fn job_check_matches_qpdf_12_4_3_bound_checks_output() {
    for name in [
        "linearization-nshared-total",
        "linearization-page-nshared-objects",
        "linearization-large-vector-alloc",
        // A plausible count that runs past the end of the bit stream: the
        // bound does not catch it, and the overflow stays a runtime error.
        "linearization-shared-overflow",
    ] {
        // qtest compares with NORMALIZE_NEWLINES; a Windows checkout may give
        // the fixture CRLF line ends.
        let expected = String::from_utf8(fixture(&format!("{name}.out")))
            .expect("UTF-8")
            .replace("\r\n", "\n");
        assert_eq!(job_check_output(&format!("{name}.pdf")), expected, "{name}");
    }
}

#[test]
fn json_update_reads_an_inline_object_stream_while_the_parser_is_running() {
    // Updating object 7 installs a provider over the JSON input; the update
    // of object 3 then resolves object 5, which lives in object stream 7.
    let mut pdf = open_named(
        fixture("update-in-unresolved-objstm.pdf"),
        "update-in-unresolved-objstm.pdf",
    );
    pdf.update_from_json_file(fixture_path("update-inline-objstm.json"))
        .expect("update applies");
    let object = pdf.get_object_handle(ObjectRef::new(5, 0));
    assert_eq!(
        object.unparse_resolved().expect("object 5 resolves"),
        b"<< /Font << /F1 6 0 R >> >>".to_vec()
    );
}
