use std::path::PathBuf;

mod attach_file;
mod bookmarks;
mod count_strings;
mod create;
#[cfg(feature = "qpdf-zlib-compat")]
mod custom_filter;
mod double_page_size;
mod filter_tokens;
#[cfg(feature = "qpdf-zlib-compat")]
mod invert_images;
mod mod_info;
mod name_number_tree;
mod npages;
#[cfg(feature = "qpdf-zlib-compat")]
mod overlay_page;
mod parse_content;
#[cfg(feature = "qpdf-zlib-compat")]
mod set_form_values;
mod split_pages;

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

/// A pipeline that collects everything written to it, standing in for
/// qpdf's `Pl_StdioFile` on stdout.
#[derive(Default)]
pub struct Collect(pub Vec<u8>);

impl flpdf::pipeline::Pipeline for Collect {
    fn identifier(&self) -> &str {
        "stdout"
    }

    fn write(&mut self, data: &[u8]) -> flpdf::pipeline::PipelineResult<()> {
        self.0.extend_from_slice(data);
        Ok(())
    }

    fn finish(&mut self) -> flpdf::pipeline::PipelineResult<()> {
        Ok(())
    }
}
