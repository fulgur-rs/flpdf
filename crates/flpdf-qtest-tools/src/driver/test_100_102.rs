//! test_100 through test_102 (qpdf 12.4.3 `qpdf/test_driver.cc:3475-3599`).

use std::ffi::OsStr;
use std::io::{Read, Seek, Write};

use flpdf::pipeline;
use flpdf::{
    DecodeLevel, EncryptParams, ObjectHandle, PageDocumentHelper, Pdf, PdfOpenOptions, PdfWriter,
};

/// qpdf's `QPDF::processFile(name)` for a file this test wrote itself.
fn process_file(name: &str) -> flpdf::Result<Pdf<std::fs::File>> {
    let file = std::fs::File::open(name)?;
    Pdf::open_with_options(
        file,
        PdfOpenOptions {
            repair: true,
            description: name.as_bytes().to_vec(),
            ..PdfOpenOptions::default()
        },
    )
}

/// `setR6EncryptionParameters("", "", true, true, true, true, true, true,
/// qpdf_r3p_full, false)`: every permission granted, metadata in the clear.
fn r6_cleartext_metadata() -> EncryptParams {
    let mut params = EncryptParams::v5_r6("", "");
    params.encrypt_metadata = false;
    params
}

/// test_100's `is_cleartext` lambda: the stream's data, raw or decoded,
/// starts with an XMP packet header.
fn is_cleartext(metadata: &ObjectHandle, raw: bool) -> flpdf::Result<bool> {
    let mut buf = Vec::new();
    {
        let mut bufpl = pipeline::String::new("buffer", None, &mut buf);
        let mut filtering_attempted = false;
        metadata.pipe_stream_data(
            &mut bufpl,
            &mut filtering_attempted,
            0,
            if raw {
                DecodeLevel::None
            } else {
                DecodeLevel::Generalized
            },
            false,
            false,
        )?;
    }
    Ok(buf.starts_with(b"<?xpacket"))
}

/// test_100's `is_cleartext_in_file` lambda: the stream's raw data is what
/// the file holds at the stream's parsed offset.
fn is_cleartext_in_file(raw_bytes: &[u8], metadata: &ObjectHandle) -> flpdf::Result<bool> {
    let buf = metadata.get_raw_stream_data()?;
    let offset = usize::try_from(metadata.try_get_parsed_offset()?).unwrap_or(usize::MAX);
    let from_file = raw_bytes.get(offset..).unwrap_or_default();
    let from_file = &from_file[..from_file.len().min(10)];
    assert!(buf.len() > 10);
    Ok(&buf[..from_file.len()] == from_file)
}

fn last_page_metadata<R: Read + Seek>(pdf: &mut Pdf<R>) -> flpdf::Result<ObjectHandle> {
    let root = pdf.root_handle()?;
    let n_pages = usize::try_from(
        root.try_get_key(b"/Pages")?
            .try_get_key(b"/Count")?
            .try_get_int_value()?,
    )
    .unwrap_or(0);
    let pages = PageDocumentHelper::new(pdf).get_all_pages()?;
    pages[n_pages - 1].try_get_key(b"/Metadata")
}

/// Cleartext metadata applies only to the document catalog's `/Metadata`
/// stream; other metadata streams, including copies of the root one, are
/// encrypted and compressed like any other stream. Designed for
/// `compressed-metadata.pdf`.
pub(crate) fn run_test_100<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    {
        let mut w = PdfWriter::new(pdf);
        w.set_encryption_parameters(r6_cleartext_metadata());
        w.set_output_file("a.pdf")?;
        w.write()?;
    }
    {
        let mut encrypted = process_file("a.pdf")?;
        let raw_bytes = std::fs::read("a.pdf")?;
        let root = encrypted.root_handle()?;
        let root_metadata = root.try_get_key(b"/Metadata")?;
        if !root_metadata.try_is_stream()? {
            return Err(flpdf::Error::Internal(
                "test 100 run on file with no metadata".to_owned(),
            ));
        }
        assert!(is_cleartext_in_file(&raw_bytes, &root_metadata)?);
        assert!(is_cleartext(&root_metadata, true)?);
        let page_metadata = last_page_metadata(&mut encrypted)?;
        if !page_metadata.try_is_stream()? {
            return Err(flpdf::Error::Internal(
                "test 100 run on file with no metadata on last page".to_owned(),
            ));
        }
        // It's encrypted in the file, but you can recover the data, so it is
        // properly decrypted.
        assert!(!is_cleartext_in_file(&raw_bytes, &page_metadata)?);
        assert!(!is_cleartext(&page_metadata, true)?);
        assert!(is_cleartext(&page_metadata, false)?);

        // Now copy these metadata objects to the file and write it out again.
        let copied_root_metadata = pdf.copy_foreign_object(&root_metadata)?;
        let _copied_page_metadata = pdf.copy_foreign_object(&page_metadata)?;
        let root = pdf.root_handle()?;
        root.replace_key(b"/CopiedRootMetadata", copied_root_metadata.clone())?;
        root.replace_key(b"/CopiedPageMetadata", copied_root_metadata)?;
        let mut w = PdfWriter::new(pdf);
        w.set_encryption_parameters(r6_cleartext_metadata());
        w.set_output_file("b.pdf")?;
        w.write()?;
    }
    let raw_bytes = std::fs::read("b.pdf")?;
    let mut updated = process_file("b.pdf")?;
    let root = updated.root_handle()?;
    let root_metadata = root.try_get_key(b"/Metadata")?;
    let page_metadata = last_page_metadata(&mut updated)?;
    let copied_root = root.try_get_key(b"/CopiedRootMetadata")?;
    let copied_page = root.try_get_key(b"/CopiedPageMetadata")?;
    // The ultimate root is still clear-text in file
    assert!(is_cleartext_in_file(&raw_bytes, &root_metadata)?);
    assert!(is_cleartext(&root_metadata, true)?);
    // Everything else is compressed and encrypted in the file (not handled as
    // special case).
    for o in [page_metadata, copied_root, copied_page] {
        assert!(!is_cleartext_in_file(&raw_bytes, &o)?);
        assert!(!is_cleartext(&o, true)?);
        assert!(is_cleartext(&o, false)?);
    }
    Ok(())
}

/// test_102: use a QPDFJob after the original handle is gone.
///
/// qpdf copies the `QPDFJob` (its members are one shared `Members` object)
/// and destroys the original before `createQPDF` / `writeQPDF`. A Rust `Job`
/// has one owner, so the driver moves it instead; the moved-to value is the
/// only handle left, as `j2` is in qpdf.
pub(crate) fn run_test_102<R: Read + Seek>(
    _pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let mut j = Box::new(flpdf::job::Job::new());
    j.initialize_from_json(
        r#"{"inputFile": "minimal.pdf", "outputFile": "a.pdf",  "qdf": "", "staticId": ""}"#,
    )?;
    let mut j2 = *j;
    let Some(mut q) = j2.create_qpdf()? else {
        return Ok(());
    };
    j2.write_qpdf(&mut q)
}

/// test_101: inspection mode.
///
/// Inspection mode is process-wide and cannot be turned off, so the driver
/// sets it only for this test, as qpdf's `test_driver 101` runs in a process
/// of its own.
pub(crate) fn run_test_101<R: Read + Seek>(
    _pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    use flpdf::global::options;
    use flpdf::{
        AcroFormDocumentHelper, EmbeddedFileDocumentHelper, OutlineDocumentHelper,
        PageLabelDocumentHelper,
    };

    assert!(!options::inspection_mode());
    options::set_inspection_mode(true);
    assert!(options::inspection_mode());
    options::set_inspection_mode(false);
    // Setting inspection mode is irreversible
    assert!(options::inspection_mode());
    let mut qpdf = process_file("inspect.pdf")?;
    for oh in qpdf.get_all_objects()? {
        writeln!(stdout, "{}", oh.get_obj_gen().unparse_with_separator(' '))?;
        stdout.write_all(&oh.unparse_resolved()?)?;
        stdout.write_all(b"\n")?;
    }

    fn assert_throws<T>(result: flpdf::Result<T>) {
        assert!(matches!(result, Err(flpdf::Error::Internal(_))));
    }
    assert_throws(AcroFormDocumentHelper::get(&mut qpdf));
    assert_throws(EmbeddedFileDocumentHelper::get(&mut qpdf));
    assert_throws(OutlineDocumentHelper::get(&mut qpdf));
    assert_throws(PageDocumentHelper::get(&mut qpdf));
    assert_throws(PageLabelDocumentHelper::get(&mut qpdf));
    Ok(())
}
