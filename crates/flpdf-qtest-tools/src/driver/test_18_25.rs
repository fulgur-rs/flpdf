// Port of qpdf's `test_18` through `test_25` (`qpdf/test_driver.cc:796-974`
// in pinned qpdf 11.9.0). See `test_0_1.rs` for the house style this file
// follows: how `flpdf::Pdf` is driven, how repair diagnostics are threaded
// through `super::emit_new_diagnostics`, and how deep qpdf-source-line
// comments justify each translation decision.
//
// The canonical `Pdf::trailer` handle is live and is consumed by the writer
// path. The foreign-copy and reserved-object tests below exercise that
// writer-visible route with qpdf's own final `QPDFWriter` settings.
//
// Seven functions here (`run_test_18`, `19`, `21`, `22`, `23`, `24`, `25`) bound their
// generic reader as `R: Read + Seek + 'static` rather than the bare
// `R: Read + Seek` used elsewhere in this crate: both `PageDocumentHelper`
// and `PdfWriter` are themselves defined as `<R: Read + Seek + 'static>`
// (`page_document_helper.rs`'s and `writer.rs`'s own struct
// definitions), so a function generic over an unqualified `R: Read + Seek`
// cannot construct either -- this is a Rust generic-bounds requirement of
// those two existing flpdf types, orthogonal to qpdf parity, not a
// behavioral choice. Every caller in this crate instantiates `R` as a
// concrete, owned (hence `'static`) reader type in practice.

use std::ffi::OsStr;
use std::io::{Read, Seek, Write};

use flpdf::{
    ObjectHandle, PageDocumentHelper, PageInput, Pdf, PdfOpenOptions, PdfWriter, StreamDataMode,
};

use super::emit_new_diagnostics;

pub(crate) fn run_test_18<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // test_driver.cc:796-815 -- "Remove a page and re-insert it in the same
    // file." qpdf's `pdf.getAllPages()` returns a reference into QPDF's own
    // live, internally-cached page vector that `addPage`/`removePage` keep
    // updated in place (`include/qpdf/QPDF.hh:673-680`), so the C++ test
    // re-reads through the *same* `pages` variable after each mutation.
    // The qpdf test keeps a live vector; this driver uses a checked projection
    // for page indexing and insertion, and passes a live ObjectHandle to
    // remove_page. Re-fetch the page list after each mutation. Every assertion
    // qpdf makes (page count and the final page's identity) is preserved.
    let mut pages = crate::common::checked_page_refs(pdf)?;
    assert_eq!(pages.len(), 10);
    let page5 = pages[5];
    let page5_handle = pdf.get_object_handle(page5);
    PageDocumentHelper::new(pdf).remove_page(page5_handle.clone())?;
    pages = crate::common::checked_page_refs(pdf)?;
    assert_eq!(pages.len(), 9);
    let page5_input: PageInput<'_, std::io::Cursor<Vec<u8>>> = PageInput::target(page5_handle);
    PageDocumentHelper::new(pdf).add_page(page5_input, false)?;
    pages = crate::common::checked_page_refs(pdf)?;
    assert_eq!(pages.len(), 10);
    // `page5` was removed just above, so it is absent from the page list
    // when `add_page` re-inserts it: `PageDocumentHelper::insert_page`'s
    // already-present branch (which would instead install a shallow-copied
    // duplicate under a fresh ref -- the case `run_test_19` exercises from
    // the opposite side, by never removing the page first) does not
    // trigger here. The re-added page keeps `page5`'s own identity,
    // matching qpdf's `pages.back().getObjGen() == page5.getObjGen()`.
    assert_eq!(pages.last(), Some(&page5));

    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;

    let mut writer = PdfWriter::new(pdf);
    writer.set_output_file("a.pdf")?;
    writer.set_static_id(true);
    writer.set_stream_data_mode(StreamDataMode::Preserve);
    writer.write()
}

pub(crate) fn run_test_19<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // test_driver.cc:817-832 -- "Remove a page and re-insert it in the same
    // file. Try to insert a page that's already there. A shallow copy gets
    // inserted instead." Same re-fetch substitution as `run_test_18`'s own
    // comment documents for qpdf's live `getAllPages()` vector; `count`
    // must be captured from the *pre*-`add_page` snapshot to match qpdf's
    // `count = pages.size()` before the mutation.
    let pages = crate::common::checked_page_refs(pdf)?;
    let newpage = pages[5];
    let count = pages.len();
    let newpage_input: PageInput<'_, std::io::Cursor<Vec<u8>>> =
        PageInput::target(pdf.get_object_handle(newpage));
    PageDocumentHelper::new(pdf).add_page(newpage_input, false)?;
    let pages = crate::common::checked_page_refs(pdf)?;
    let last = *pages
        .last()
        .expect("add_page leaves at least one more page than before");
    assert_eq!(pages.len(), count + 1);
    // `newpage` was still present in the page list (unlike `run_test_18`,
    // which removes the page first), so `PageDocumentHelper::insert_page`'s
    // already-present branch installs a fresh, shallow-copied duplicate
    // object for this re-added occurrence -- the opposite side of the same
    // branch `run_test_18` exercises.
    assert_ne!(last, newpage);

    let last_handle = pdf.get_object_handle(last);
    let newpage_handle = pdf.get_object_handle(newpage);
    // The shallow copy duplicates the page dictionary itself but keeps its
    // indirect `/Contents` reference shared with the original, matching
    // qpdf's `last.getKey("/Contents").getObjGen() ==
    // newpage.getKey("/Contents").getObjGen()`. qpdf's public getKey resolves
    // the receiver first, so use the canonical resolving key accessor here.
    let last_contents_result = last_handle.try_get_key(b"/Contents");
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let last_contents = last_contents_result?.object_ref();
    let newpage_contents_result = newpage_handle.try_get_key(b"/Contents");
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let newpage_contents = newpage_contents_result?.object_ref();
    assert_eq!(last_contents, newpage_contents);

    Ok(())
}

pub(crate) fn run_test_20<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // test_driver.cc:834-849 -- "Shallow copy an array". The read half is a
    // real, faithful translation: `getKey`/`shallowCopy`/`appendItem` map
    // directly onto the resolving `ObjectHandle::try_get_key`/`shallow_copy`/
    // `append_array_item`. `shallow_copy`/`append_array_item` do not repair
    // anything (their own docs), so no new diagnostics can appear here.
    let trailer = pdf.trailer();
    let qtest = trailer.try_get_key(b"/QTest")?;
    let copy = qtest.shallow_copy()?;
    let size = trailer.try_get_key(b"/Size")?.shallow_copy()?;
    copy.append_array_item(size)?;

    // qpdf/test_driver.cc:846-849 installs the copied array in the live
    // trailer and writes it with static identifiers and preserved streams.
    trailer.replace_key(b"/QTest2", copy)?;
    let mut writer = PdfWriter::new(pdf);
    writer.set_output_file("a.pdf")?;
    writer.set_static_id(true);
    writer.set_stream_data_mode(StreamDataMode::Preserve);
    writer.write()
}

pub(crate) fn run_test_21<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // test_driver.cc:851-860 -- "Try to shallow copy a stream". qpdf's
    // `QPDF_Stream::copy` unconditionally throws
    // `std::runtime_error("stream objects cannot be cloned")`
    // (`libqpdf/QPDF_Stream.cc:140-145`), so the driver's own
    // `std::cout << "you can't see this"` line is dead code left in the
    // qpdf source to document that the throw propagates uncaught out of
    // this function (caught only by `main`'s top-level handler,
    // `test_driver.cc:3585-3593`). Mirrored here by `shallow_copy`'s own
    // `Err(Error::System("stream objects cannot be cloned"))`
    // (the qpdf correspondence in `object_handle.rs`) and `?` -- the
    // `writeln!` below it is real translated source text, but the preceding
    // `?` is where qpdf's exception leaves this function, so it never executes.
    let page_handle = PageDocumentHelper::new(pdf)
        .get_all_pages()?
        .into_iter()
        .next()
        .expect("page tree has a page");
    let qpdf_flush_result_10 = page_handle.try_get_key(b"/Contents");

    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let contents = qpdf_flush_result_10?;

    contents.shallow_copy()?;
    writeln!(stdout, "you can't see this")?;
    Ok(())
}

pub(crate) fn run_test_22<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // test_driver.cc:862-872 -- "Try to remove a page we don't have". The
    // first `removePage` succeeds; the second, on the same already-removed
    // page, fails with qpdf's `qpdf_e_pages` context
    // (`QPDF_pages.cc:303-319`), propagated by `?` the
    // same way run_test_21's stream error is -- leaving the following
    // `std::cout << "you can't see this"` line dead code again.
    let pages = crate::common::checked_page_refs(pdf)?;
    let page = pdf.get_object_handle(pages[0]);
    let qpdf_flush_result_11 = PageDocumentHelper::new(pdf).remove_page(page.clone());

    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    qpdf_flush_result_11?;

    // The first temporary helper borrow ended before `emit_new_diagnostics`
    // immutably borrowed `pdf`; construct a fresh helper for the retry.
    PageDocumentHelper::new(pdf).remove_page(page)?;
    writeln!(stdout, "you can't see this")?;
    Ok(())
}

pub(crate) fn run_test_23<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // test_driver.cc:874-880 -- removes the last page and returns. qpdf's
    // own body has neither a `QPDFWriter` call nor any output of its own
    // (the shared "test N done" footer belongs to `runtest`/this crate's
    // `run`, not to the individual test function).
    let pages = crate::common::checked_page_refs(pdf)?;
    let last = *pages
        .last()
        .expect("a page-manipulation fixture has at least one page");
    let last_page = pdf.get_object_handle(last);
    let qpdf_flush_result_12 = PageDocumentHelper::new(pdf).remove_page(last_page);

    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    qpdf_flush_result_12?;
    Ok(())
}

pub(crate) fn run_test_24<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // test_driver.cc:882-945 -- "Test behavior of reserved objects".
    // Reserved handles are document-owned construction sentinels. Their
    // replacement, direct conversion errors, and subsequent circular access
    // all stay on the canonical ObjectHandle graph and do not read the input
    // file, so no repair diagnostics can appear here.
    let res1 = pdf.new_reserved()?;
    let res2 = pdf.new_reserved()?;
    let trailer = pdf.trailer();
    // qpdf's own literal keys omit the leading `/` here ("Array1"/"Array2",
    // unlike "/QTest2" in `run_test_20`) -- `QPDF_Dictionary` stores
    // whatever literal string it is given with no normalization
    // (`libqpdf/QPDF_Dictionary.cc`), and `ObjectHandle::replace_key`
    // matches that (its own doc: "this API does not normalize slashless
    // input"), so this reproduces the qpdf source's own key text exactly
    // rather than "fixing" it to "/Array1"/"/Array2". Per this file's
    // module doc, neither entry reaches a writer in this driver slice. The
    // entries nevertheless retain qpdf's source call order before the
    // reserved replacement operations below.
    trailer.replace_key(b"Array1", res1.clone())?;
    trailer.replace_key(b"Array2", res2.clone())?;

    let array1 = ObjectHandle::array(Vec::new());
    array1.append_array_item(res2.clone())?;
    array1.append_array_item(ObjectHandle::integer(1))?;
    let array2 = ObjectHandle::array(Vec::new());
    array2.append_array_item(res1.clone())?;
    array2.append_array_item(ObjectHandle::integer(2))?;

    // Make sure trying to ask questions about a reserved object doesn't
    // break it.
    if res1.try_is_array()? {
        writeln!(stdout, "oops -- res1 is an array")?;
    }
    if res1.is_reserved() {
        writeln!(stdout, "res1 is still reserved after checking if array")?;
    }

    // `QPDF::replaceReserved` is exactly
    // `replaceObject(reserved.getObjGen(), replacement)`
    // (`libqpdf/QPDF.cc:2008-2015`). It keeps the reserved handle's indirect
    // identity while sharing the replacement's live value state.
    pdf.replace_reserved(res1.clone(), array1.clone())?;
    if res1.is_reserved() {
        writeln!(stdout, "oops -- res1 is still reserved")?;
    } else {
        writeln!(stdout, "res1 is no longer reserved")?;
    }
    assert!(res1.try_is_array()?);
    writeln!(stdout, "res1 is an array")?;

    // qpdf's `res2.unparseResolved()` throws from the reserved value
    // (`libqpdf/QPDF_Reserved.cc:22-26`). Use the handle's fallible
    // qpdf-shaped unparse entry point so this is the object-model operation,
    // not a writer-only surrogate.
    match res2.unparse_resolved() {
        Ok(_) => writeln!(stdout, "oops -- didn't throw")?,
        Err(error) => writeln!(stdout, "logic error: {error}")?,
    }

    // `makeDirect` still rejects a reserved value
    // (`libqpdf/QPDFObjectHandle.cc:2091-2131`) before the second
    // `replaceReserved` installs the other array.
    let mut res2_direct = res2.clone();
    match res2_direct.make_direct() {
        Ok(()) => writeln!(stdout, "oops -- didn't throw")?,
        Err(error) => writeln!(stdout, "logic error: {error}")?,
    }
    pdf.replace_reserved(res2.clone(), array2.clone())?;
    assert!(res2.try_is_array()?);
    writeln!(stdout, "res2 is an array")?;

    // qpdf's `res1.getArrayItem(0).getArrayItem(1).getIntValueAsInt()`
    // resolves each hop's receiver implicitly inside `getArrayItem`, and
    // `getIntValueAsInt` resolves the final receiver the same way. The
    // resolving accessor chain below reproduces that receiver-by-receiver
    // resolution directly, without a separate explicit-resolve step or a
    // non-resolving `as_array` snapshot.
    let i1 = res1
        .try_get_array_item(0)?
        .try_get_array_item(1)?
        .try_get_int_value_as_int()?;
    let i2 = res2
        .try_get_array_item(0)?
        .try_get_array_item(1)?
        .try_get_int_value_as_int()?;
    if (i1, i2) == (2, 1) {
        writeln!(stdout, "circular access and lazy resolution worked")?;
    }

    // These trailer key-spelling checks are flpdf-driver assertions; qpdf
    // test 24 does not query these keys after replaceReserved. Use qpdf's
    // resolving getDictAsMap boundary and retain the dictionary's literal keys
    // (QPDFObjectHandle.hh:778-780; QPDFObjectHandle.cc:1012-1022;
    // QPDF_Dictionary.cc:130-133).
    let trailer_entries = trailer.try_get_dict_as_map()?;
    assert!(trailer_entries.contains_key(b"Array1".as_slice()));
    assert!(trailer_entries.contains_key(b"Array2".as_slice()));
    assert!(!trailer_entries.contains_key(b"/Array1".as_slice()));
    assert!(!trailer_entries.contains_key(b"/Array2".as_slice()));

    // qpdf/test_driver.cc:942-945 writes the completed document with static
    // identifiers and preserved stream data. The live trailer handle above is
    // the writer's source for this canonical route, so the two intentionally
    // slashless keys remain visible in the emitted trailer just as qpdf's
    // `QPDF_Name::normalizeName` does.
    let mut writer = PdfWriter::new(pdf);
    writer.set_output_file("a.pdf")?;
    writer.set_static_id(true);
    writer.set_stream_data_mode(StreamDataMode::Preserve);
    writer.write()
}

pub(crate) fn run_test_25<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // test_driver.cc:947-974 -- "The copy object tests are designed to work
    // with a specific file. ... Copy qtest without crossing page
    // boundaries. Should get O1 and O2 and their streams but not O3 or any
    // other pages. Also verify that attempts to copy /Pages objects return
    // null."
    assert!(arg2.is_some());
    let arg2 = arg2.expect("checked by the assert above");

    // qpdf's fresh `QPDF oldpdf; oldpdf.processFile(arg2);` uses the class's
    // own default `attemptRecovery == true` -- only the *outer* `pdf`'s
    // `n == 0` special case in `runtest` disables recovery, and only for
    // `pdf` itself (`test_driver.cc:3491-3493`), never for a separately
    // constructed `QPDF` like `oldpdf` here. This opens with repair enabled
    // unconditionally, independent of whatever test number dispatched here.
    let copied_pages_is_null = {
        let bytes = std::fs::read(arg2)?;
        // `processFile(arg2)` names the input after the path, which qpdf
        // 12.4.3 reports in the foreign-copy `/Pages` warning.
        let options = PdfOpenOptions {
            repair: true,
            description: arg2.as_encoded_bytes().to_vec(),
            ..PdfOpenOptions::default()
        };
        let mut oldpdf = Pdf::open_mem_owned_with_options(bytes, options)?;

        // qpdf's `oldpdf.getTrailer().getKey("/QTest")`; `Pdf::trailer_handle`
        // is the direct equivalent of `QPDF::getTrailer` (both own docs).
        let oldpdf_trailer = oldpdf.trailer();
        let qtest = oldpdf_trailer.try_get_key(b"/QTest")?;
        let copied = pdf.copy_foreign_object(&qtest)?;
        let trailer = pdf.trailer();
        trailer.replace_key(b"/QTest", copied)?;

        // qpdf's `oldpdf.getRoot().getKey("/Pages")` (test_driver.cc:967) goes
        // through `QPDF::getRoot` (`QPDF.cc:2354-2368`), which raises
        // `unable to find /Root dictionary` when the trailer's `/Root` is
        // absent or not a dictionary. Lifting `/Root` off the trailer and
        // relying on the dictionary accessor's own null/type-warning fallback
        // would skip that gate, so this uses the ported one.
        let oldpdf_root = oldpdf.root_handle()?;
        let pages = oldpdf_root.try_get_key(b"/Pages")?;
        let copied_pages = pdf.copy_foreign_object(&pages)?;
        // qpdf calls isNull() on copyForeignObject's direct null result at the
        // page-tree boundary (`QPDFObjectHandle.cc:353-356`). Preserve that
        // resolving predicate at the public ObjectHandle boundary. Hold its
        // result so the queued copy warning is flushed before errors propagate.
        copied_pages.try_is_null()
    };

    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    assert!(copied_pages_is_null?);

    // qpdf/test_driver.cc:970-973 writes only after the old document leaves
    // scope, with static identifiers and preserved stream data.
    let mut writer = PdfWriter::new(pdf);
    writer.set_output_file("a.pdf")?;
    writer.set_static_id(true);
    writer.set_stream_data_mode(StreamDataMode::Preserve);
    writer.write()
}

#[cfg(test)]
mod test_24_tests {
    use super::run_test_24;
    use flpdf::Pdf;

    struct CurrentDirGuard(std::path::PathBuf);

    impl Drop for CurrentDirGuard {
        fn drop(&mut self) {
            std::env::set_current_dir(&self.0).expect("restore current directory");
        }
    }

    #[test]
    fn reserved_object_driver_matches_qpdf_output_and_writes_a_pdf() {
        let _lock = super::super::CURRENT_DIR_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .expect("acquire current-directory test lock");
        let directory = tempfile::tempdir().expect("create test directory");
        let previous = std::env::current_dir().expect("read current directory");
        std::env::set_current_dir(directory.path()).expect("enter test directory");
        let _restore = CurrentDirGuard(previous);

        let mut pdf = Pdf::empty().expect("create empty PDF");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_24(
            &mut pdf,
            b"minimal.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("test 24 should complete and write a.pdf");

        assert_eq!(
            stdout,
            b"res1 is still reserved after checking if array\n\
              res1 is no longer reserved\n\
              res1 is an array\n\
              logic error: QPDFObjectHandle: attempting to unparse a reserved object\n\
              logic error: QPDFObjectHandle: attempting to make a reserved object handle direct\n\
              res2 is an array\n\
              circular access and lazy resolution worked\n"
        );
        assert!(stderr.is_empty());
        let output = std::fs::read("a.pdf").expect("test 24 output must exist");
        assert!(output.starts_with(b"%PDF-"));
        assert!(
            output
                .windows(b" Array1 ".len())
                .any(|window| window == b" Array1 "),
            "unexpected test 24 output: {output:?}"
        );
        assert!(!output
            .windows(b" /Array1 ".len())
            .any(|window| window == b" /Array1 "));
    }
}

#[cfg(test)]
mod test_20_tests {
    use super::run_test_20;
    use flpdf::{ObjectRef, Pdf, PdfOpenOptions};
    use std::collections::BTreeMap;

    struct CurrentDirGuard(std::path::PathBuf);

    impl Drop for CurrentDirGuard {
        fn drop(&mut self) {
            std::env::set_current_dir(&self.0).expect("restore current directory");
        }
    }

    fn shallow_array_pdf() -> Vec<u8> {
        let mut bytes = b"%PDF-1.3\n".to_vec();
        let mut offsets = BTreeMap::new();
        let objects = [
            (1, b"<< /Pages 2 0 R /Type /Catalog >>".as_slice()),
            (2, b"<< /Count 0 /Kids [ ] /Type /Pages >>".as_slice()),
        ];
        for (number, body) in objects {
            offsets.insert(number, bytes.len());
            bytes.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = bytes.len();
        bytes.extend_from_slice(b"xref\n0 3\n0000000000 65535 f \n");
        for number in 1..=2 {
            bytes.extend_from_slice(format!("{:010} 00000 n \n", offsets[&number]).as_bytes());
        }
        bytes.extend_from_slice(
            format!(
                "trailer\n<< /Size 3 /Root 1 0 R /QTest [ /A 1 0 R /B ] >>\nstartxref\n{xref_offset}\n%%EOF\n"
            )
            .as_bytes(),
        );
        bytes
    }

    #[test]
    fn shallow_copy_array_driver_mutates_live_trailer_and_writes_qpdf_shape() {
        let _lock = super::super::CURRENT_DIR_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .expect("acquire current-directory test lock");
        let directory = tempfile::tempdir().expect("create test directory");
        let previous = std::env::current_dir().expect("read current directory");
        std::env::set_current_dir(directory.path()).expect("enter test directory");
        let _restore = CurrentDirGuard(previous);

        let mut pdf =
            Pdf::open_mem_owned_with_options(shallow_array_pdf(), PdfOpenOptions::default())
                .expect("open shallow-copy fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_20(
            &mut pdf,
            b"shallow_array.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("test 20 should write a.pdf");

        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
        let output = std::fs::read("a.pdf").expect("test 20 output");
        let mut written = Pdf::open_mem_owned(output).expect("reopen test 20 output");
        let qtest2 = written.trailer_key_handle(b"QTest2");
        written.resolve(&qtest2).expect("resolve /QTest2");
        let items = qtest2.as_array().expect("/QTest2 is an array");
        assert_eq!(items.len(), 4, "unexpected /QTest2 items: {items:?}");
        assert_eq!(items[0].as_name(), Some(b"A".to_vec()));
        assert_eq!(items[1].object_ref(), Some(ObjectRef::new(1, 0)));
        assert_eq!(items[2].as_name(), Some(b"B".to_vec()));
        assert_eq!(items[3].as_integer(), Some(3));
    }
}

#[cfg(test)]
mod test_21_tests {
    use super::run_test_21;
    use flpdf::{Pdf, PdfOpenOptions};

    #[test]
    fn shallow_copy_stream_driver_resolves_before_qpdf_error() {
        let mut pdf = Pdf::open_mem_owned_with_options(
            include_bytes!("../../../../tests/fixtures/compat/one-page.pdf").to_vec(),
            PdfOpenOptions::default(),
        )
        .expect("open one-page fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        let error = run_test_21(
            &mut pdf,
            b"one-page.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect_err("test 21 must fail while copying a stream");

        assert_eq!(error.to_string(), "stream objects cannot be cloned");
        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
    }
}

#[cfg(test)]
mod test_19_tests {
    use super::run_test_19;
    use flpdf::{Pdf, PdfOpenOptions};

    #[test]
    fn duplicate_page_reads_contents_through_resolving_key_accessors() {
        let mut pdf = Pdf::open_mem_owned_with_options(
            include_bytes!("../../../../tests/fixtures/json-diff/direct-outlines.pdf").to_vec(),
            PdfOpenOptions::default(),
        )
        .expect("open six-page fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_19(
            &mut pdf,
            b"direct-outlines.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("test 19 should complete");

        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
    }
}

#[cfg(test)]
mod test_25_tests {
    use super::run_test_25;
    use flpdf::Pdf;
    use std::collections::BTreeMap;

    struct CurrentDirGuard(std::path::PathBuf);

    impl Drop for CurrentDirGuard {
        fn drop(&mut self) {
            std::env::set_current_dir(&self.0).expect("restore current directory");
        }
    }

    fn foreign_copy_pdf() -> Vec<u8> {
        let mut bytes = b"%PDF-1.3\n".to_vec();
        let mut offsets = BTreeMap::new();
        let objects = [
            (1, b"<< /Type /Catalog /Pages 2 0 R >>".as_slice()),
            (2, b"<< /Type /Pages /Kids [ 3 0 R ] /Count 1 >>".as_slice()),
            (3, b"<< /Type /Page /Parent 2 0 R >>".as_slice()),
            (4, b"<< /Child 5 0 R /Pages 2 0 R >>".as_slice()),
            (5, b"[ /Leaf ]".as_slice()),
        ];
        for (number, body) in objects {
            offsets.insert(number, bytes.len());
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
                "trailer\n<< /Size 6 /Root 1 0 R /QTest 4 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
            )
            .as_bytes(),
        );
        bytes
    }

    #[test]
    fn foreign_copy_driver_replaces_qtest_and_writes_pages_boundary() {
        let _lock = super::super::CURRENT_DIR_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .expect("acquire current-directory test lock");
        let directory = tempfile::tempdir().expect("create test directory");
        let previous = std::env::current_dir().expect("read current directory");
        std::env::set_current_dir(directory.path()).expect("enter test directory");
        let _restore = CurrentDirGuard(previous);
        std::fs::write("foreign.pdf", foreign_copy_pdf()).expect("write foreign fixture");

        let mut pdf = Pdf::empty().expect("create target PDF");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_25(
            &mut pdf,
            b"minimal.pdf",
            Some(std::ffi::OsStr::new("foreign.pdf")),
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("test 25 should complete and write a.pdf");

        assert!(stdout.is_empty());
        let warning = String::from_utf8_lossy(&stderr);
        assert!(
            warning.contains(
                "unexpected reference to /Pages object while copying foreign object; replacing with null"
            ),
            "unexpected diagnostic: {warning}"
        );

        let output = std::fs::read("a.pdf").expect("test 25 output");
        let mut written = Pdf::open_mem_owned(output).expect("reopen test 25 output");
        let qtest = written.trailer_key_handle(b"QTest");
        written.resolve(&qtest).expect("resolve copied QTest");
        assert!(qtest.get_key(b"/Pages").is_null());

        let child = qtest.get_key(b"/Child");
        written.resolve(&child).expect("resolve copied child");
        let items = child.as_array().expect("copied child is an array");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].as_name(), Some(b"Leaf".to_vec()));
    }
}
