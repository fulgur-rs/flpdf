use std::ffi::OsStr;
use std::io::{Read, Seek, Write};
use std::rc::Rc;

use flpdf::{
    DecodeLevel, ObjectHandle, PageDocumentHelper, PageInput, PageObjectHelper, Pdf,
    PdfOpenOptions, PdfWriter,
};

use super::{emit_new_diagnostics, os_str_diagnostic_bytes};
use crate::output::write_bytes;

// This file ports qpdf's `test_64` through `test_71` (`qpdf/test_driver.cc:2303-2457`).

/// Open a second document from `path` for a test that overlays or copies
/// from a companion file, mirroring qpdf's own default-arguments
/// `QPDF::processFile(path)` (no password, full permissive-open recovery).
/// Repair diagnostics for `path` are drained through their own local
/// counter and `path`'s own diagnostic name, matching how qpdf's single
/// process-wide warning handler reports them: it does not know or care
/// which of several open `QPDF` instances a warning came from, it only
/// knows the filename baked into that instance's own `QPDFExc`/warning
/// text.
fn open_secondary_pdf(
    path: &OsStr,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> flpdf::Result<Pdf<std::fs::File>> {
    let file = std::fs::File::open(path)?;
    let path_bytes = os_str_diagnostic_bytes(path).into_owned();
    let options = PdfOpenOptions {
        repair: true,
        suppress_warnings: true,
        description: path_bytes.clone(),
        ..PdfOpenOptions::default()
    };
    let secondary = Pdf::open_with_options(file, options)?;
    let mut secondary_diagnostics_written = 0;
    emit_new_diagnostics(
        &secondary,
        &mut secondary_diagnostics_written,
        &path_bytes,
        stdout,
        stderr,
    )?;
    Ok(secondary)
}

/// Shared body for `test_64` through `test_67` (`qpdf/test_driver.cc:2303-2340`,
/// `test_64_67`): overlay each page of `arg2`'s document onto the matching
/// page of `pdf`, in place, via `QPDFPageObjectHelper::getFormXObjectForPage`
/// + `QPDFPageObjectHelper::placeFormXObject(fo, name, trimBox, false,
/// allow_shrink, allow_expand)`.
///
/// The loop below follows qpdf's public page-helper operations directly. The
/// source page is converted to a Form XObject and copied into the destination;
/// the destination resource dictionary and two page-content streams are then
/// mutated before the QDF/static-ID write.
#[allow(clippy::too_many_arguments)]
fn test_64_67_body<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
    allow_shrink: bool,
    allow_expand: bool,
) -> flpdf::Result<()> {
    // qpdf: `assert(arg2);` (test_driver.cc:2313).
    let arg2 = arg2.expect("test 64-67 require arg2, matching qpdf's own assert(arg2)");
    let mut pdf2 = open_secondary_pdf(arg2, stdout, stderr)?;
    let arg2_diagnostic = os_str_diagnostic_bytes(arg2);
    let mut secondary_diagnostics_written = pdf2.repair_diagnostics().entries().len();

    let qpdf_flush_result_72 = crate::common::raw_page_handles(pdf);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let pages1 = qpdf_flush_result_72?;
    let qpdf_flush_result_73 = crate::common::raw_page_handles(&mut pdf2);
    emit_new_diagnostics(
        &pdf2,
        &mut secondary_diagnostics_written,
        &arg2_diagnostic,
        stdout,
        stderr,
    )?; // cov:ignore: diagnostic sink failures are covered by the shared driver flush tests; this terminator has no separate qpdf behavior
    let pages2 = qpdf_flush_result_73?;
    let npages = pages1.len().min(pages2.len());

    for index in 0..npages {
        let source_form = {
            let mut source_page =
                PageObjectHelper::from_object_handle(pages2[index].clone(), &mut pdf2);
            source_page.get_form_xobject_for_page()?
        };
        emit_new_diagnostics(
            &pdf2,
            &mut secondary_diagnostics_written,
            &arg2_diagnostic,
            stdout,
            stderr,
        )?; // cov:ignore: diagnostic sink failures are covered by the shared driver flush tests; this terminator has no separate qpdf behavior
        let form = pdf.copy_foreign_object(&source_form)?;

        let content = {
            let mut destination_page =
                PageObjectHelper::from_object_handle(pages1[index].clone(), pdf);
            let resources = destination_page.get_attribute(b"/Resources", true)?;
            let mut min_suffix = 1;
            let name = resources.get_unique_resource_name(b"/Fx", &mut min_suffix)?;
            let rect = destination_page
                .get_trim_box()?
                .try_get_array_as_rectangle()?;
            let name_text = String::from_utf8(name.clone())
                .expect("qpdf-generated Fx resource names are ASCII");
            let (content, _matrix) = destination_page.place_form_xobject_with_options(
                form.clone(),
                &name_text,
                rect,
                false,
                allow_shrink,
                allow_expand,
            )?; // cov:ignore: valid qpdf fixtures cover placement success; this is only the defensive Result propagation edge
            resources.merge_resources(&ObjectHandle::parse(b"<< /XObject << >> >>")?)?;
            resources
                .try_get_key(b"/XObject")?
                .replace_key(&name, form)?;
            content
        };

        let q_stream = pdf.new_stream_with_data(Rc::new(b"q\n".to_vec()))?;
        let placed_stream =
            pdf.new_stream_with_data(Rc::new(format!("\nQ\n{content}").into_bytes()))?;
        let mut destination_page = PageObjectHelper::from_object_handle(pages1[index].clone(), pdf);
        destination_page.add_page_contents(q_stream, true)?;
        destination_page.add_page_contents(placed_stream, false)?;

        // Drain the primary document's diagnostics once per iteration, as
        // test_56_59_body does, so warnings from this page's placement
        // interleave with the secondary document's per-iteration drain in
        // the same page order qpdf's own synchronous warn() calls would
        // produce.
        emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    }

    let mut writer = PdfWriter::new(pdf);
    writer.set_output_file("a.pdf")?;
    writer.set_qdf_mode(true);
    writer.set_static_id(true);
    writer.write()?;
    // `QPDFWriter::write()` can resolve objects that were never touched by
    // the loop above (e.g. while renumbering the full object graph), and
    // that resolution can append new repair diagnostics. qpdf's own warning
    // callback prints synchronously as `write()` runs, so a final drain here
    // is required to keep this driver's stdout/stderr in the same order.
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    Ok(())
}

/// qpdf source: `qpdf/test_driver.cc:2342-2346` (`test_64`): `test_64_67`
/// with `allow_shrink=false, allow_expand=false`.
pub(crate) fn run_test_64<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    test_64_67_body(
        pdf,
        filename,
        arg2,
        stdout,
        stderr,
        diagnostics_written,
        false,
        false,
    )
}

/// qpdf source: `qpdf/test_driver.cc:2348-2352` (`test_65`): `test_64_67`
/// with `allow_shrink=true, allow_expand=false`.
pub(crate) fn run_test_65<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    test_64_67_body(
        pdf,
        filename,
        arg2,
        stdout,
        stderr,
        diagnostics_written,
        true,
        false,
    )
}

/// qpdf source: `qpdf/test_driver.cc:2354-2358` (`test_66`): `test_64_67`
/// with `allow_shrink=false, allow_expand=true`.
pub(crate) fn run_test_66<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    test_64_67_body(
        pdf,
        filename,
        arg2,
        stdout,
        stderr,
        diagnostics_written,
        false,
        true,
    )
}

/// qpdf source: `qpdf/test_driver.cc:2360-2364` (`test_67`): `test_64_67`
/// with `allow_shrink=true, allow_expand=true`.
pub(crate) fn run_test_67<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    test_64_67_body(
        pdf,
        filename,
        arg2,
        stdout,
        stderr,
        diagnostics_written,
        true,
        true,
    )
}

/// qpdf source: `qpdf/test_driver.cc:2366-2386` (`test_68`).
///
/// `qstream.getStreamData()` (no explicit decode level, so qpdf's own
/// default `qpdf_dl_generalized`) throws `QPDFExc` "getStreamData called on
/// unfilterable stream" (`libqpdf/QPDF_Stream.cc:344-360`) exactly when
/// `QPDF_Stream::pipeStreamData`'s `filtered` out-parameter comes back
/// `false` -- i.e. when a filter chain exists but the requested decode level
/// declined to apply it (as for this fixture's `/DCTDecode`-filtered stream,
/// which `qpdf_dl_generalized` treats as unfilterable the same way flpdf's
/// own [`DecodeLevel::Generalized`] does per `qpdf-port-design-patterns.md`
/// parity).
///
/// [`ObjectHandle::get_stream_data`] preserves the qpdf exception detail and
/// parsed source context at the canonical stream boundary. The driver catches
/// every error from this call, not only `Error::Unsupported`, exactly like
/// qpdf's `catch (std::exception&)`, then continues to the independent
/// all-decoded and raw reads.
///
/// The two sections after it are independent of the missing flag --
/// [`DecodeLevel::All`] and [`ObjectHandle::get_raw_stream_data`] both exist
/// and are ported in full, including qpdf's own asymmetric guards (a 9-byte
/// compare gated on `getSize() > 10` for `b1`, a 10-byte compare under the
/// same `> 10` gate for `b2`; not "fixed" to be consistent).
pub(crate) fn run_test_68<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let root = pdf.root_handle()?;
    let qstream = root.try_get_key(b"/QStream")?;

    match qstream.get_stream_data(DecodeLevel::Generalized) {
        Ok(_) => writeln!(stdout, "oops -- didn't throw")?,
        Err(flpdf::Error::Unsupported(message)) => {
            writeln!(stdout, "get unfilterable stream: {message}")?
        }
        // qpdf's `catch (std::exception&)` (`qpdf/test_driver.cc:2373-2375`)
        // catches every accessor failure here, not only the unfilterable-
        // stream case, and always continues to the independent reads below.
        Err(error) => writeln!(stdout, "get unfilterable stream: {error}")?,
    }

    let b1 = qstream.get_stream_data(DecodeLevel::All)?;
    if b1.len() > 10 && b1.starts_with(b"wwwwwwwww") {
        writeln!(stdout, "filtered stream data okay")?;
    }

    let b2 = qstream.get_raw_stream_data()?;
    if b2.len() > 10 && b2.starts_with(b"\xff\xd8\xff\xe0\x00\x10\x4a\x46\x49\x46") {
        writeln!(stdout, "raw stream data okay")?;
    }
    Ok(())
}

/// qpdf source: `qpdf/test_driver.cc:2388-2402` (`test_69`): with
/// `setImmediateCopyFrom(true)`, copy each of `pdf`'s pages into its own
/// fresh empty document and write it out as `auto-<i>.pdf` with a static
/// `/ID`. No missing primitive: [`Pdf::set_immediate_copy_from`],
/// [`Pdf::empty`], [`PageInput::foreign`] + [`PageDocumentHelper::add_page`],
/// and [`PdfWriter`] cover every step. The page-list repair diagnostics are
/// drained before the first foreign copy, matching qpdf's warning order.
pub(crate) fn run_test_69<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    pdf.set_immediate_copy_from(true);
    let qpdf_flush_result_74 = crate::common::checked_page_refs(pdf);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let pages = qpdf_flush_result_74?;
    for (index, page_ref) in pages.into_iter().enumerate() {
        let mut out = Pdf::empty()?;
        let page = pdf.get_object_handle(page_ref);
        PageDocumentHelper::new(&mut out).add_page(PageInput::foreign(pdf, page), false)?;
        // qpdf: `QUtil::uint_to_string(i)` is a plain unsigned decimal
        // rendering (`libqpdf/QUtil.cc`'s `int_to_string_base`, base 10, no
        // padding), matching `{index}` here.
        let outname = format!("auto-{index}.pdf");
        let mut writer = PdfWriter::new(&mut out);
        writer.set_output_file(&outname)?;
        writer.set_static_id(true);
        writer.write()?;
    }
    Ok(())
}

/// qpdf source: `qpdf/test_driver.cc:2404-2414` (`test_70`).
///
/// `setFilterOnWrite(false)` forces `/S1` and `/S2` to retain their original
/// bytes while the writer still applies its requested specialized decode
/// policy to the other streams. This is the canonical ObjectHandle stream
/// state, not a test-driver-only output shortcut.
pub(crate) fn run_test_70<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let trailer = pdf.trailer();
    trailer.try_get_key(b"/S1")?.set_filter_on_write(false)?;
    trailer.try_get_key(b"/S2")?.set_filter_on_write(false)?;

    let mut writer = PdfWriter::new(pdf);
    writer.set_output_file("a.pdf")?;
    writer.set_static_id(true);
    writer.set_decode_level(DecodeLevel::Specialized);
    writer.write()
}

/// qpdf source: `qpdf/test_driver.cc:2416-2457` (`test_71`).
///
/// Port qpdf's five XObject-enumeration calls through the canonical
/// `PageObjectHelper` surface (`libqpdf/QPDFPageObjectHelper.cc:318-395`).
/// The helper owns inherited-resource lookup, breadth-first recursive
/// traversal, canonical identity de-duplication, and the non-recursive map
/// helpers; this driver only formats qpdf's callback arguments.
fn write_xobject_line(
    output: &mut dyn Write,
    object: ObjectHandle,
    xobject_dict: ObjectHandle,
    key: Vec<u8>,
) -> flpdf::Result<()> {
    write_bytes(output, &xobject_dict.unparse()?)?;
    write!(output, " -> ")?;
    write_bytes(output, &key)?;
    write!(output, " -> ")?;
    write_bytes(output, &object.unparse()?)?;
    writeln!(output)?;
    Ok(())
}

fn write_xobject_map_line(
    output: &mut dyn Write,
    key: Vec<u8>,
    object: ObjectHandle,
) -> flpdf::Result<()> {
    write_bytes(output, &key)?;
    write!(output, " -> ")?;
    write_bytes(output, &object.unparse()?)?;
    writeln!(output)?;
    Ok(())
}
pub(crate) fn run_test_71<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // qpdf: `QPDFPageDocumentHelper(pdf).getAllPages().at(0)`
    // (test_driver.cc:2422) -- `std::vector::at` throws `std::out_of_range`
    // uncaught on an empty page list; indexing `pages[0]` panics the same
    // way on the fixture this test is designed for, preserving crash parity
    // at this exact point even though nothing downstream can use the page.
    let pages = crate::common::raw_page_handles(pdf)?;
    let page = pages[0].clone();

    writeln!(stdout, "--- recursive, all ---")?;
    {
        let mut page = PageObjectHelper::from_object_handle(page.clone(), pdf);
        page.for_each_xobject(true, |object, xobject_dict, key| {
            write_xobject_line(stdout, object, xobject_dict, key)
        })?;
    }
    writeln!(stdout, "--- non-recursive, all ---")?;
    {
        let mut page = PageObjectHelper::from_object_handle(page.clone(), pdf);
        page.for_each_xobject(false, |object, xobject_dict, key| {
            write_xobject_line(stdout, object, xobject_dict, key)
        })?;
    }
    writeln!(stdout, "--- recursive, images ---")?;
    {
        let mut page = PageObjectHelper::from_object_handle(page.clone(), pdf);
        page.for_each_image(true, |object, xobject_dict, key| {
            write_xobject_line(stdout, object, xobject_dict, key)
        })?;
    }
    writeln!(stdout, "--- non-recursive, images ---")?;
    {
        let mut page = PageObjectHelper::from_object_handle(page.clone(), pdf);
        page.for_each_image(false, |object, xobject_dict, key| {
            write_xobject_line(stdout, object, xobject_dict, key)
        })?;
    }
    writeln!(stdout, "--- recursive, form XObjects ---")?;
    {
        let mut page = PageObjectHelper::from_object_handle(page.clone(), pdf);
        page.for_each_form_xobject(true, |object, xobject_dict, key| {
            write_xobject_line(stdout, object, xobject_dict, key)
        })?;
    }
    writeln!(stdout, "--- non-recursive, form XObjects ---")?;
    {
        let mut page = PageObjectHelper::from_object_handle(page.clone(), pdf);
        page.for_each_form_xobject(false, |object, xobject_dict, key| {
            write_xobject_line(stdout, object, xobject_dict, key)
        })?;
    }

    // qpdf obtains Fx1 directly from the page's resource dictionary after the
    // six page-level traversals, then constructs a helper over that Form.
    let page_handle = page.clone();
    let resources = page_handle.try_get_key(b"/Resources")?;
    let xobjects = resources.try_get_key(b"/XObject")?;
    let fx1 = xobjects.try_get_key(b"/Fx1")?;

    writeln!(stdout, "--- recursive, all, from fx1 ---")?;
    {
        let mut form = PageObjectHelper::from_object_handle(fx1.clone(), pdf);
        form.for_each_xobject(true, |object, xobject_dict, key| {
            write_xobject_line(stdout, object, xobject_dict, key)
        })?;
    }
    writeln!(stdout, "--- non-recursive, all, from fx1 ---")?;
    {
        let mut form = PageObjectHelper::from_object_handle(fx1.clone(), pdf);
        form.for_each_xobject(false, |object, xobject_dict, key| {
            write_xobject_line(stdout, object, xobject_dict, key)
        })?;
    }
    writeln!(stdout, "--- get images, page ---")?;
    {
        let mut page = PageObjectHelper::from_object_handle(page.clone(), pdf);
        for (key, object) in page.get_images()? {
            write_xobject_map_line(stdout, key, object)?;
        }
    }
    writeln!(stdout, "--- get images, fx ---")?;
    {
        let mut form = PageObjectHelper::from_object_handle(fx1.clone(), pdf);
        for (key, object) in form.get_images()? {
            write_xobject_map_line(stdout, key, object)?;
        }
    }
    writeln!(stdout, "--- get form XObjects, page ---")?;
    {
        let mut page = PageObjectHelper::from_object_handle(page, pdf);
        for (key, object) in page.get_form_xobjects()? {
            write_xobject_map_line(stdout, key, object)?;
        }
    }
    writeln!(stdout, "--- get form XObjects, fx ---")?;
    {
        let mut form = PageObjectHelper::from_object_handle(fx1, pdf);
        for (key, object) in form.get_form_xobjects()? {
            write_xobject_map_line(stdout, key, object)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{run_test_68, run_test_69, run_test_70, run_test_71};
    use flpdf::{Error, Pdf, PdfOpenOptions};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    struct CurrentDirGuard(PathBuf);

    impl Drop for CurrentDirGuard {
        fn drop(&mut self) {
            std::env::set_current_dir(&self.0).expect("restore current directory");
        }
    }

    fn page_tree_without_media_boxes() -> Vec<u8> {
        let objects: &[(u32, &[u8])] = &[
            (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
            (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
            (
                3,
                b"<< /Resources << >> /Type /Page /Parent 2 0 R /Contents 5 0 R >>",
            ),
            (
                4,
                b"<< /Resources << >> /Type /Page /Parent 2 0 R /Contents 6 0 R >>",
            ),
            (5, b"<< /Length 0 >>\nstream\n\nendstream"),
            (6, b"<< /Length 0 >>\nstream\n\nendstream"),
        ];
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let mut offsets = BTreeMap::new();
        for (number, body) in objects {
            offsets.insert(*number, bytes.len());
            bytes.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = bytes.len();
        bytes.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
        for number in 1..=6 {
            bytes.extend_from_slice(format!("{:010} 00000 n \n", offsets[&number]).as_bytes());
        }
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                .as_bytes(),
        );
        bytes
    }

    /// The `PDF /RunLengthDecode` encoding (`libqpdf/Pl_RunLength.cc:67-99`)
    /// of six repeated `b'A'` bytes: a run-length byte `257 - 6 = 251`
    /// (`0xFB`), the repeated byte `b'A'`, and the EOD marker `128` (`0x80`).
    /// Decoding these three bytes yields `b"AAAAAA"`.
    const RUN_LENGTH_ENCODED_AAAAAA: [u8; 3] = [0xFB, b'A', 0x80];

    /// A trailer with three `/RunLengthDecode` streams carrying identical
    /// encoded bytes ([`RUN_LENGTH_ENCODED_AAAAAA`]): `/S1` and `/S2`, the
    /// pair `run_test_70` calls `set_filter_on_write(false)` on, and an
    /// untouched `/S3` control. Mirrors the shape of qpdf's own
    /// `filter-on-write.pdf` (`/S1`/`/S2` protected, `/S3`/`/S4` not).
    fn pdf_with_filter_on_write_streams() -> Vec<u8> {
        let stream_body = |number: u32| -> Vec<u8> {
            let mut body = format!(
                "<< /Filter /RunLengthDecode /Length {} >>\nstream\n",
                RUN_LENGTH_ENCODED_AAAAAA.len()
            )
            .into_bytes();
            body.extend_from_slice(&RUN_LENGTH_ENCODED_AAAAAA);
            body.extend_from_slice(b"\nendstream");
            let _ = number;
            body
        };
        let objects: Vec<(u32, Vec<u8>)> = vec![
            (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
            (2, b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec()),
            (3, stream_body(3)),
            (4, stream_body(4)),
            (5, stream_body(5)),
        ];
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let mut offsets = BTreeMap::new();
        for (number, body) in &objects {
            offsets.insert(*number, bytes.len());
            bytes.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = bytes.len();
        bytes.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for number in 1..=5 {
            bytes.extend_from_slice(format!("{:010} 00000 n \n", offsets[&number]).as_bytes());
        }
        bytes.extend_from_slice(
            format!(
                "trailer\n<< /Size 6 /Root 1 0 R /S1 3 0 R /S2 4 0 R /S3 5 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
            )
            .as_bytes(),
        );
        bytes
    }

    #[test]
    fn test_70_disables_filter_on_write_only_for_s1_and_s2() {
        let _lock = super::super::CURRENT_DIR_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .expect("acquire current-directory test lock");
        let directory = tempfile::tempdir().expect("create test directory");
        let previous = std::env::current_dir().expect("read current directory");
        std::env::set_current_dir(directory.path()).expect("enter test directory");
        let _restore = CurrentDirGuard(previous);

        let mut pdf = Pdf::open_mem_owned(pdf_with_filter_on_write_streams())
            .expect("open filter-on-write fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_70(
            &mut pdf,
            b"filter-on-write.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("test 70 should disable filter-on-write for S1/S2 and write a.pdf");

        assert!(directory.path().join("a.pdf").is_file());
        let mut written = Pdf::open(std::fs::File::open(directory.path().join("a.pdf")).unwrap())
            .expect("reopen test 70 output");

        // set_filter_on_write(false) must keep S1's and S2's on-disk bytes
        // byte-for-byte as originally stored (the encoded run-length bytes),
        // even though the writer's Specialized decode level would otherwise
        // decode and rewrite them -- exactly what the untouched S3 control
        // proves happens by default.
        for key in [b"S1".as_slice(), b"S2".as_slice()] {
            let handle = written.trailer_key_handle(key);
            let raw = handle
                .get_raw_stream_data()
                .unwrap_or_else(|error| panic!("read raw {key:?} bytes: {error}"));
            assert_eq!(
                raw.as_ref().as_slice(),
                RUN_LENGTH_ENCODED_AAAAAA.as_slice(),
                "{key:?} must keep its original run-length-encoded bytes"
            );
            // Preserved payload bytes alone would also be satisfied by a
            // writer that dropped or rewrote `/Filter`, which would leave a
            // consumer reading the encoded bytes as the content. Pin the
            // filter and the decoded round-trip too.
            // Preserved payload bytes alone would also be satisfied by a
            // writer that dropped or rewrote `/Filter`, which would leave a
            // consumer reading the encoded bytes as the content. Decoding
            // after the reopen pins the filter too: without an intact
            // `/RunLengthDecode` this yields the encoded bytes, not "AAAAAA".
            let decoded = handle
                .get_stream_data(flpdf::DecodeLevel::Specialized)
                .unwrap_or_else(|error| panic!("decode {key:?} after reopen: {error}"));
            assert_eq!(
                decoded.as_ref().as_slice(),
                b"AAAAAA",
                "{key:?} must still decode to its original content, so its preserved \
                 bytes stay readable rather than being reinterpreted as raw content"
            );
            assert_ne!(
                decoded.as_ref().as_slice(),
                RUN_LENGTH_ENCODED_AAAAAA.as_slice(),
                "{key:?} decoding to the encoded bytes would mean the filter was lost"
            );
        }
        let s3 = written.trailer_key_handle(b"S3");
        let s3_raw = s3
            .get_raw_stream_data()
            .expect("read raw S3 bytes")
            .as_ref()
            .clone();
        assert_ne!(
            s3_raw.as_slice(),
            RUN_LENGTH_ENCODED_AAAAAA.as_slice(),
            "the untouched S3 control must be re-encoded by the writer's Specialized \
             decode level (decode then recompress), proving S1/S2's unchanged bytes \
             are due to set_filter_on_write(false) and not writer inaction on this filter"
        );
        let s3_decoded = flpdf::DecodeLevel::Specialized;
        let s3_content = s3
            .get_stream_data(s3_decoded)
            .expect("decode S3's rewritten content");
        assert_eq!(
            s3_content.as_ref().as_slice(),
            b"AAAAAA",
            "S3's decoded content must still round-trip to the original bytes"
        );

        assert!(
            stdout.is_empty(),
            "test 70 stdout should be empty: {stdout:?}"
        );
        assert!(
            stderr.is_empty(),
            "synthetic test 70 stderr should be empty: {stderr:?}"
        );
    }

    #[test]
    fn test_69_reports_page_repair_warnings_before_foreign_copy() {
        let _lock = super::super::CURRENT_DIR_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .expect("acquire current-directory test lock");
        let directory = tempfile::tempdir().expect("create test directory");
        let previous = std::env::current_dir().expect("read current directory");
        std::env::set_current_dir(directory.path()).expect("enter test directory");
        let _restore = CurrentDirGuard(previous);

        let mut pdf = Pdf::open_mem_owned_with_options(
            page_tree_without_media_boxes(),
            PdfOpenOptions {
                description: b"issue-449.pdf".to_vec(),
                suppress_warnings: true,
                ..PdfOpenOptions::default()
            },
        )
        .expect("open issue-449-shaped fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_69(
            &mut pdf,
            b"issue-449.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("run test 69");

        assert!(stdout.is_empty());
        let warning = String::from_utf8(stderr).expect("warnings are UTF-8");
        assert_eq!(warning.matches("MediaBox is undefined").count(), 2);
        assert!(warning.starts_with("WARNING: issue-449.pdf, object 3 0 at offset "));
        assert!(warning.contains("WARNING: issue-449.pdf, object 4 0 at offset "));
        assert!(
            warning.contains("kid 0 (from 0) MediaBox is undefined; setting to letter / ANSI A")
        );
        assert!(
            warning.contains("kid 1 (from 0) MediaBox is undefined; setting to letter / ANSI A")
        );
        assert!(directory.path().join("auto-0.pdf").is_file());
        assert!(directory.path().join("auto-1.pdf").is_file());
    }

    /// The DCT fixture with its stream linked from the catalog. The link is
    /// added after opening: growing the catalog in the bytes would shift
    /// every xref offset, and qpdf 12.4.3 cannot reconstruct this page-less
    /// file (`QPDF_objects.cc:510-514`).
    fn dct_qstream_pdf() -> Pdf<std::io::Cursor<Vec<u8>>> {
        let mut pdf = Pdf::open_mem_owned_with_options(
            include_bytes!("../../../../tests/fixtures/test_driver/stream_dct.pdf").to_vec(),
            PdfOpenOptions {
                suppress_warnings: true,
                ..PdfOpenOptions::default()
            },
        )
        .expect("open DCT stream fixture");
        let stream = pdf.get_object_handle(flpdf::ObjectRef::new(6, 0));
        pdf.root_handle()
            .expect("catalog")
            .replace_key(b"/QStream", stream)
            .expect("link the stream");
        pdf
    }

    fn non_stream_qstream_pdf() -> Vec<u8> {
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let off1 = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /QStream 2 0 R >>\nendobj\n",
        );
        let off2 = bytes.len();
        bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n");
        let xref = bytes.len();
        bytes.extend_from_slice(
            format!("xref\n0 3\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n")
                .as_bytes(),
        );
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        bytes
    }

    fn unfiltered_qstream_pdf() -> Vec<u8> {
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let off1 = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /QStream 3 0 R >>\nendobj\n",
        );
        let off2 = bytes.len();
        bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n");
        let off3 = bytes.len();
        bytes.extend_from_slice(b"3 0 obj\n<< /Length 3 >>\nstream\nabc\nendstream\nendobj\n");
        let xref = bytes.len();
        bytes.extend_from_slice(
            format!(
                "xref\n0 4\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n"
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        bytes
    }

    #[test]
    fn test_68_catches_unfilterable_stream_and_continues_to_raw_data() {
        let mut pdf = dct_qstream_pdf();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_68(
            &mut pdf,
            b"stream_dct.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("test 68 should continue after the caught exception");

        assert!(stdout.starts_with(b"get unfilterable stream: "));
        assert!(stdout.ends_with(b"raw stream data okay\n"));
        assert!(stderr.is_empty());
    }

    #[test]
    fn test_68_catches_every_accessor_error_like_qpdfs_broad_catch_boundary() {
        // qpdf's `catch (std::exception&)` (test_driver.cc:2373-2375) catches
        // ANY exception from the first `getStreamData()` call, not only the
        // unfilterable-stream case, and always continues to the next
        // (uncaught) read. A non-stream `/QStream` triggers a different
        // accessor error on the first call, which must still be printed
        // here; the second call (`get_stream_data(DecodeLevel::All)`, no
        // catch) then fails identically and propagates, matching qpdf's own
        // uncaught exception from that line.
        let mut pdf = Pdf::open_mem_owned_with_options(
            non_stream_qstream_pdf(),
            PdfOpenOptions {
                suppress_warnings: true,
                ..PdfOpenOptions::default()
            },
        )
        .expect("open non-stream fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        let error = run_test_68(
            &mut pdf,
            b"non-stream.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect_err("the second (uncaught) accessor call must still propagate");
        assert!(matches!(
            error,
            Error::System(message)
                if message == "operation for stream attempted on object of type dictionary"
        ));
        assert_eq!(
            stdout,
            b"get unfilterable stream: operation for stream attempted on object of type dictionary\n"
        );
        assert!(stderr.is_empty());
    }

    #[test]
    fn test_68_reports_when_a_filterable_stream_does_not_throw() {
        let mut pdf = Pdf::open_mem_owned_with_options(
            unfiltered_qstream_pdf(),
            PdfOpenOptions {
                suppress_warnings: true,
                ..PdfOpenOptions::default()
            },
        )
        .expect("open unfiltered fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_68(
            &mut pdf,
            b"unfiltered.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("filterable stream should complete");

        assert_eq!(stdout, b"oops -- didn't throw\n");
        assert!(stderr.is_empty());
    }

    fn nested_xobject_pdf() -> Vec<u8> {
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let mut offsets = BTreeMap::new();
        let objects = [
            (1, b"<< /Type /Catalog /Pages 2 0 R >>".as_slice()),
            (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".as_slice()),
            (
                3,
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources 4 0 R /Contents 5 0 R >>"
                    .as_slice(),
            ),
            (
                4,
                b"<< /XObject << /Fx1 6 0 R /Im1 8 0 R >> >>".as_slice(),
            ),
            (5, b"<< /Length 0 >>\nstream\n\nendstream".as_slice()),
            (
                6,
                b"<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources 7 0 R /Length 0 >>\nstream\n\nendstream"
                    .as_slice(),
            ),
            (7, b"<< /XObject << /Fx2 9 0 R /Im2 8 0 R >> >>".as_slice()),
            (
                8,
                b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /Length 1 >>\nstream\nx\nendstream"
                    .as_slice(),
            ),
            (
                9,
                b"<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources 10 0 R /Length 0 >>\nstream\n\nendstream"
                    .as_slice(),
            ),
            (10, b"<< /XObject << /Im3 8 0 R >> >>".as_slice()),
        ];
        for (number, body) in objects {
            offsets.insert(number, bytes.len());
            bytes.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = bytes.len();
        bytes.extend_from_slice(b"xref\n0 11\n0000000000 65535 f \n");
        for number in 1..=10 {
            bytes.extend_from_slice(format!("{:010} 00000 n \n", offsets[&number]).as_bytes());
        }
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 11 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                .as_bytes(),
        );
        bytes
    }

    #[test]
    fn test_71_driver_emits_recursive_and_nonrecursive_xobject_callbacks() {
        let mut pdf = Pdf::open_mem_owned(nested_xobject_pdf()).expect("open XObject fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_71(
            &mut pdf,
            b"nested-xobject.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("test 71 should enumerate page and nested Form XObjects");

        assert_eq!(
            stdout,
            b"--- recursive, all ---\n\
<< /Fx1 6 0 R /Im1 8 0 R >> -> /Fx1 -> 6 0 R\n\
<< /Fx1 6 0 R /Im1 8 0 R >> -> /Im1 -> 8 0 R\n\
<< /Fx2 9 0 R /Im2 8 0 R >> -> /Fx2 -> 9 0 R\n\
<< /Fx2 9 0 R /Im2 8 0 R >> -> /Im2 -> 8 0 R\n\
<< /Im3 8 0 R >> -> /Im3 -> 8 0 R\n\
--- non-recursive, all ---\n\
<< /Fx1 6 0 R /Im1 8 0 R >> -> /Fx1 -> 6 0 R\n\
<< /Fx1 6 0 R /Im1 8 0 R >> -> /Im1 -> 8 0 R\n\
--- recursive, images ---\n\
<< /Fx1 6 0 R /Im1 8 0 R >> -> /Im1 -> 8 0 R\n\
<< /Fx2 9 0 R /Im2 8 0 R >> -> /Im2 -> 8 0 R\n\
<< /Im3 8 0 R >> -> /Im3 -> 8 0 R\n\
--- non-recursive, images ---\n\
<< /Fx1 6 0 R /Im1 8 0 R >> -> /Im1 -> 8 0 R\n\
--- recursive, form XObjects ---\n\
<< /Fx1 6 0 R /Im1 8 0 R >> -> /Fx1 -> 6 0 R\n\
<< /Fx2 9 0 R /Im2 8 0 R >> -> /Fx2 -> 9 0 R\n\
--- non-recursive, form XObjects ---\n\
<< /Fx1 6 0 R /Im1 8 0 R >> -> /Fx1 -> 6 0 R\n\
--- recursive, all, from fx1 ---\n\
<< /Fx2 9 0 R /Im2 8 0 R >> -> /Fx2 -> 9 0 R\n\
<< /Fx2 9 0 R /Im2 8 0 R >> -> /Im2 -> 8 0 R\n\
<< /Im3 8 0 R >> -> /Im3 -> 8 0 R\n\
--- non-recursive, all, from fx1 ---\n\
<< /Fx2 9 0 R /Im2 8 0 R >> -> /Fx2 -> 9 0 R\n\
<< /Fx2 9 0 R /Im2 8 0 R >> -> /Im2 -> 8 0 R\n\
--- get images, page ---\n\
/Im1 -> 8 0 R\n\
--- get images, fx ---\n\
/Im2 -> 8 0 R\n\
--- get form XObjects, page ---\n\
/Fx1 -> 6 0 R\n\
--- get form XObjects, fx ---\n\
/Fx2 -> 9 0 R\n"
        );
        assert!(stderr.is_empty());
    }
}

#[cfg(test)]
mod form_placement_tests {
    use super::test_64_67_body;
    use flpdf::Pdf;

    struct CurrentDirGuard(std::path::PathBuf);

    impl Drop for CurrentDirGuard {
        fn drop(&mut self) {
            std::env::set_current_dir(&self.0).expect("restore current directory");
        }
    }

    #[test]
    fn test_64_67_body_runs_the_canonical_placement_route() {
        let _lock = super::super::CURRENT_DIR_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .expect("acquire current-directory test lock");
        let directory = tempfile::tempdir().expect("create test directory");
        let source = directory.path().join("source.pdf");
        std::fs::write(
            &source,
            include_bytes!("../../../../tests/fixtures/compat/fxo-red.pdf"),
        )
        .expect("write source fixture");
        let previous = std::env::current_dir().expect("read current directory");
        std::env::set_current_dir(directory.path()).expect("enter test directory");
        let _restore = CurrentDirGuard(previous);

        let mut pdf = Pdf::open_mem_owned(
            include_bytes!("../../../../tests/fixtures/compat/fxo-red.pdf").to_vec(),
        )
        .expect("open destination fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        test_64_67_body(
            &mut pdf,
            b"destination.pdf",
            Some(source.as_os_str()),
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
            false,
            false,
        )
        .expect("run test 64 body");

        assert_eq!(stdout, b"");
        assert!(stderr.is_empty());
        assert!(directory.path().join("a.pdf").is_file());
    }
}
