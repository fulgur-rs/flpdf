//! `examples/pdf-npages.cc` and `examples/qtest/npages.test`.

use super::fixture;
use flpdf::Pdf;

/// The example's `main` body: print `/Root /Pages /Count`, or the error
/// text that qpdf's `std::exception::what()` would give.
fn run(filename: &str) -> Result<String, String> {
    let mut pdf = Pdf::open_file_with_options(fixture("npages", filename), Default::default())
        .map_err(|e| e.to_string())?;
    let root = pdf.root_handle().map_err(|e| e.to_string())?;
    let pages = root.try_get_key(b"/Pages").map_err(|e| e.to_string())?;
    let count = pages.try_get_key(b"/Count").map_err(|e| e.to_string())?;
    let count = count.try_get_int_value().map_err(|e| e.to_string())?;
    Ok(format!("{count}\n"))
}

#[test]
fn normal() {
    assert_eq!(run("minimal.pdf").unwrap(), "1\n");
}

#[test]
fn error() {
    // qtest: REGEXP "pdf-npages: bad: unable to find trailer.*"
    let message = run("bad").unwrap_err();
    assert!(
        message.contains("unable to find trailer"),
        "unexpected error: {message}"
    );
}
