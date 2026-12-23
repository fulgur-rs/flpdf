use std::path::PathBuf;

mod bookmarks;
mod name_number_tree;

/// A fixture from qpdf's `examples/qtest/<suite>/` directory.
pub fn fixture(suite: &str, name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/qpdf-examples")
        .join(suite)
        .join(name)
}

/// Read a fixture as bytes, with qtest's `NORMALIZE_NEWLINES` applied.
pub fn expected_text(suite: &str, name: &str) -> String {
    std::fs::read_to_string(fixture(suite, name))
        .unwrap()
        .replace("\r\n", "\n")
}

/// Write `pdf` to memory with the given writer setup.
pub fn write_to_vec<R: std::io::Read + std::io::Seek + 'static>(
    pdf: &mut flpdf::Pdf<R>,
    configure: impl FnOnce(&mut flpdf::PdfWriter<'_, R>),
) -> Vec<u8> {
    let mut writer = flpdf::PdfWriter::new(pdf);
    writer.set_output_memory().unwrap();
    configure(&mut writer);
    writer.write().unwrap();
    writer.get_buffer().unwrap().to_vec()
}

/// `unparse()` as a `String`.
pub fn unparse(object: &flpdf::ObjectHandle) -> String {
    String::from_utf8(object.unparse().unwrap()).unwrap()
}
