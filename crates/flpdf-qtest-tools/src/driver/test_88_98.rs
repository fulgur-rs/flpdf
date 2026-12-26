//! test_88 through test_98 (`qpdf/test_driver.cc:3106-3454`).
//!
//! Every body in this range is a full translation of its qpdf counterpart,
//! including the JSON-input paths (`QPDF::createFromJSON`/`updateFromJSON`)
//! and `QPDFPageObjectHelper`'s identity-preserving box getters.

use std::ffi::OsStr;
use std::io::{Read, Seek, Write};

use flpdf::json_inspect::{DecodeLevel, StreamDataMode};
use flpdf::pipeline;
use flpdf::{
    document_json, Error, JsonStreamData, ObjectHandle, ObjectRef, PageObjectHelper, Pdf, Pipeline,
    PipelineError, PipelineResult,
};

use super::{
    crt_open_error_message, emit_new_diagnostics, open_error_bytes, os_str_diagnostic_bytes,
};

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// `QPDFObjectHandle::isScalar` (`libqpdf/QPDFObjectHandle.cc:450-453`):
/// `isBool() || isInteger() || isName() || isNull() || isReal() ||
/// isString()`, i.e. ordinals `2..=7` in [`ObjectHandle::type_code`]'s own
/// table (`null`, `boolean`, `integer`, `real`, `string`, `name`).
fn is_scalar(handle: &ObjectHandle) -> flpdf::Result<bool> {
    Ok(matches!(handle.type_code()?, 2..=7))
}

/// `QPDFObjectHandle::isDestroyed` (`libqpdf/QPDFObjectHandle.cc:333-336`):
/// `dereference() && obj->getTypeCode() == ot_destroyed`. `type_code()`'s
/// own doc documents ordinal `14` as this port's `Destroyed` state -- the
/// value a resolved indirect handle is left with once its owning [`Pdf`] is
/// dropped (`Pdf`'s own `Drop` impl, `pdf.rs:194-208`).
fn is_destroyed(handle: &ObjectHandle) -> flpdf::Result<bool> {
    Ok(handle.type_code()? == 14)
}

// ---------------------------------------------------------------------------
// test_88 (test_driver.cc:3106-3160)
// ---------------------------------------------------------------------------

/// Exercise the mutate/get accessor family added in qpdf 11
/// (`replaceKeyAndGetNew`/`Old`, `appendItemAndGetNew`,
/// `insertItemAndGetNew`, `eraseItemAndGetOld`, `removeKeyAndGetOld`) over
/// an entirely direct, in-memory object graph, then two error-path
/// array-erase calls against `pdf`'s own root.
pub(crate) fn run_test_88<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let dict = ObjectHandle::dictionary(vec![]);
    dict.replace_key(b"/One", ObjectHandle::integer(1))?;
    dict.replace_key(b"/Two", ObjectHandle::integer(2))?;
    let three = dict.replace_key_and_get_new(b"/Three", ObjectHandle::array(vec![]))?;
    three.append_array_item(ObjectHandle::parse(b"(a)")?)?;
    three.append_array_item(ObjectHandle::parse(b"(b)")?)?;
    let newdict = three.append_array_item_and_get_new(ObjectHandle::dictionary(vec![]))?;
    newdict.replace_key(b"/Z", ObjectHandle::parse(b"/Y")?)?;
    newdict.replace_key(b"/X", ObjectHandle::parse(b"/W")?)?;
    dict.replace_key(b"/Quack", ObjectHandle::parse(b"[1 2 3]")?)?;
    let quack = dict.replace_key_and_get_old(b"/Quack", ObjectHandle::parse(b"/Moo")?)?;
    assert_eq!(quack.unparse()?, b"[ 1 2 3 ]");
    let nothing = dict.replace_key_and_get_old(b"/NotThere", ObjectHandle::null())?;
    assert!(nothing.try_is_null()?);
    assert_eq!(
        dict.unparse()?,
        ObjectHandle::parse(
            b"<< /One 1 /Quack /Moo /Two 2 /Three [ (a) (b) << /Z /Y /X /W >> ] >>"
        )?
        .unparse()?
    );

    let arr = dict.try_get_key(b"/Three")?;
    arr.insert_array_item(0, ObjectHandle::string(b"0".to_vec()))?;
    arr.insert_array_item(0, ObjectHandle::string(b"00".to_vec()))?;
    assert_eq!(
        arr.unparse()?,
        ObjectHandle::parse(b"[ (00) (0) (a) (b) << /Z /Y /X /W >> ]")?.unparse()?
    );
    let new_dict =
        arr.insert_array_item_and_get_new(1, ObjectHandle::parse(b"<< /P /Q /R /S >>")?)?;
    arr.erase_array_item(2)?;
    arr.erase_array_item(0)?;
    assert_eq!(
        arr.unparse()?,
        ObjectHandle::parse(b"[ << /P /Q /R /S >> (a) (b) << /Z /Y /X /W >> ]")?.unparse()?
    );

    // `new_dict` shares internals with the same element in `arr` --
    // qpdf's own comment at test_driver.cc:3140-3143 -- so mutating
    // `new_dict` below is observable through `arr.unparse()`.
    new_dict.remove_key(b"/R")?;
    new_dict.replace_key(b"/T", ObjectHandle::parse(b"/U")?)?;
    assert_eq!(
        arr.unparse()?,
        ObjectHandle::parse(b"[ << /P /Q /T /U >> (a) (b) << /Z /Y /X /W >> ]")?.unparse()?
    );
    let s = arr.erase_array_item_and_get_old(1)?;
    assert_eq!(s.unparse()?, b"(a)");
    assert_eq!(
        arr.unparse()?,
        ObjectHandle::parse(b"[ << /P /Q /T /U >> (b) << /Z /Y /X /W >> ]")?.unparse()?
    );

    assert!(new_dict.remove_key_and_get_old(b"/M")?.try_is_null()?);
    assert_eq!(new_dict.remove_key_and_get_old(b"/P")?.unparse()?, b"/Q");
    assert_eq!(
        new_dict.unparse()?,
        ObjectHandle::parse(b"<< /T /U >>")?.unparse()?
    );

    // Test errors (test_driver.cc:3155-3159).
    let root_result = pdf.root_handle();
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let root = root_result?;
    let arr2 = root.replace_key_and_get_new(b"/QTest", ObjectHandle::parse(b"[1 2]")?)?;
    arr2.set_object_description(pdf, "test array")?;
    let arr2_removed_item = arr2.erase_array_item_and_get_old(50);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    assert!(arr2_removed_item?.try_is_null()?);
    let root_removed_item = root.erase_array_item_and_get_old(0);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    assert!(root_removed_item?.try_is_null()?);
    Ok(())
}

// ---------------------------------------------------------------------------
// test_89 (test_driver.cc:3162-3172)
// ---------------------------------------------------------------------------

/// Generate object warnings via type-mismatched mutations after qpdf's
/// `QPDF::createFromJSON` document construction (`qpdf/test_driver.cc:3162-3172`).
/// The caller supplies the newly-created live JSON document, so all mutation
/// and warning operations remain on the canonical ObjectHandle graph.
pub(crate) fn run_test_89<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let null = ObjectHandle::null();

    // `getTrailer()`/`getRoot()` (test_driver.cc:3168-3169) dereference
    // internally. `Pdf::trailer()` already returns a direct,
    // resolved dictionary value, so `append_array_item` observes the real
    // type without an extra resolve step; `appendItem` on a dictionary
    // warns `typeWarning("array", "ignoring attempt to append item")` and
    // is a no-op (`QPDFObjectHandle.cc:916-925`), which
    // `ObjectHandle::append_array_item`'s own `prepare_array_mutation`
    // reproduces through this crate's warning pipeline.
    let trailer = pdf.trailer();
    let qpdf_flush_result_82 = trailer.append_array_item(null.clone());
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    qpdf_flush_result_82?;

    let qpdf_flush_result_83 = pdf.root_handle();
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let root = qpdf_flush_result_83?;
    let qpdf_flush_result_84 = root.append_array_item(null.clone());
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    qpdf_flush_result_84?;

    let object5 = pdf.get_object_handle(ObjectRef::new(5, 0));
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let qpdf_flush_result_85 = object5.replace_key(b"/X", null.clone());
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    qpdf_flush_result_85?;

    // qpdf's getArrayItem(0) dereferences the receiver and uses its warning
    // boundary on a non-array or invalid index. The canonical signed-index
    // accessor has the same contract and returns the live child handle.
    let item0 = object5.try_get_array_item(0)?;
    let qpdf_flush_result_86 = item0.replace_key(b"/X", null);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    qpdf_flush_result_86?;
    Ok(())
}

// ---------------------------------------------------------------------------
// test_90 (test_driver.cc:3174-3185)
// ---------------------------------------------------------------------------

/// Generate an object warning via `QPDF::updateFromJSON`. Crafted to work
/// with `good13.pdf` and `various-updates.json` (the JSON file is `arg2`).
pub(crate) fn run_test_90<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let arg2 = arg2.expect("test 90 requires an update JSON filename");
    let arg2_diagnostic = os_str_diagnostic_bytes(arg2);

    // qpdf's `FileInputSource(arg2)` (behind `updateFromJSON(std::string
    // const&)`, `QPDF.cc:809-811`) reports a failed open as
    // `"open " + filename + ": " + strerror(errno)`
    // (`QUtil::safe_fopen`/`QPDFSystemError::createWhat`,
    // `QUtil.cc:490-518`, `QPDFSystemError.cc:12-28`). Open the file at this
    // driver boundary and translate through the same CRT-message route the
    // ordinary driver file opens use, instead of surfacing
    // `update_from_json_file`'s own `Error::FileIo` text verbatim.
    let source = std::fs::File::open(arg2).map_err(|error| {
        let crt_message = crt_open_error_message(arg2);
        let message = open_error_bytes(&arg2_diagnostic, crt_message.as_deref(), &error);
        Error::System(String::from_utf8_lossy(&message).into_owned())
    })?;
    let input_name = String::from_utf8_lossy(arg2_diagnostic.as_ref()).into_owned();
    // qpdf's own warning callback prints each `importJSON` validation
    // warning synchronously as the reactor records it, before the
    // "errors found in JSON" exception unwinds (`QPDF_json.cc`). Drain the
    // retained diagnostics before propagating a soft-validation failure so
    // this driver does not silently drop them behind the generic terminal
    // message.
    if let Err(error) = pdf.update_from_json(source, input_name) {
        emit_new_diagnostics(pdf, diagnostics_written, &arg2_diagnostic, stdout, stderr)?;
        return Err(error);
    }
    emit_new_diagnostics(pdf, diagnostics_written, &arg2_diagnostic, stdout, stderr)?;

    // Keep the update source as the diagnostic name for mutations whose live
    // values were installed by JSON; qpdf's final root mutation belongs to
    // the original PDF and uses filename instead.
    let null = ObjectHandle::null();
    let trailer = pdf.trailer();
    let qpdf_flush_result_87 = trailer.append_array_item(null.clone());
    emit_new_diagnostics(pdf, diagnostics_written, &arg2_diagnostic, stdout, stderr)?;
    qpdf_flush_result_87?;

    let qtest_result = trailer.try_get_key(b"/QTest");
    emit_new_diagnostics(pdf, diagnostics_written, &arg2_diagnostic, stdout, stderr)?;
    let qtest = qtest_result?;
    let append_result = qtest.append_array_item(null.clone());
    emit_new_diagnostics(pdf, diagnostics_written, &arg2_diagnostic, stdout, stderr)?;
    append_result?;

    let strings_result = qtest.try_get_key(b"/strings");
    emit_new_diagnostics(pdf, diagnostics_written, &arg2_diagnostic, stdout, stderr)?;
    let strings = strings_result?;
    let integer_result = strings.try_get_int_value();
    emit_new_diagnostics(pdf, diagnostics_written, &arg2_diagnostic, stdout, stderr)?;
    integer_result?;

    let root = pdf.root_handle()?;
    let append_result = root.append_array_item(null);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    append_result?;
    Ok(())
}

// ---------------------------------------------------------------------------
// test_91 (test_driver.cc:3187-3193)
// ---------------------------------------------------------------------------

/// A `Pl_StdioFile`-shaped [`Pipeline`] over this driver's own `stdout`
/// writer. qpdf's `Pl_StdioFile` wraps a `FILE*` the caller keeps owning
/// and open past this pipeline's own lifetime; borrowing `stdout` for the
/// duration of one `write_json` call is the same relationship expressed
/// through Rust borrowing instead of a raw pointer -- a container
/// substitution, not a missing primitive (CLAUDE.md deviation class (B)).
struct StdoutPipeline<'a> {
    stdout: &'a mut dyn Write,
}

impl Pipeline for StdoutPipeline<'_> {
    fn identifier(&self) -> &str {
        "stdout"
    }

    fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
        self.stdout
            .write_all(data)
            .map_err(|error| PipelineError::runtime(error.to_string()))
    }

    fn finish(&mut self) -> PipelineResult<()> {
        Ok(())
    }
}

/// Exercise the simpler, single-call overload of `QPDF::writeJSON`:
/// `pdf.writeJSON(2, &p, qpdf_dl_none, qpdf_sj_inline, "", {})`. qpdf's
/// declaration order (`include/qpdf/QPDF.hh:136-142`) is `(version,
/// pipeline, decode_level, stream_data_mode, file_prefix, wanted_objects)`,
/// matching [`document_json::write_json`]'s own parameter order; the empty
/// `file_prefix` string has no effect (and no flpdf parameter) outside
/// [`StreamDataMode::File`], so it is not carried through.
///
/// `QPDF::writeJSON` walks every object via `getAllObjects()`
/// (`libqpdf/QPDF_json.cc:900-925`) and serializes each one, dereferencing it
/// for the first time if it had not been resolved yet. A malformed object
/// resolved lazily this way still goes through the same `QPDF::warn` call any
/// other first resolution would (`libqpdf/QPDF.cc:487-493`), which -- unlike
/// this driver's own suppressed-then-manually-drained diagnostics -- writes
/// straight to the real process's warn logger the moment it fires, with no
/// separate drain step required. `document_json::write_json` triggers the
/// same lazy-resolution warnings through this crate's own
/// [`flpdf::Pdf::repair_diagnostics`] collection, so they must be drained
/// with [`emit_new_diagnostics`] once the call returns, matching every other
/// test in this file that performs a resolution-triggering operation.
pub(crate) fn run_test_91<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    {
        let mut sink = StdoutPipeline { stdout };
        document_json::write_json(
            pdf,
            2,
            &mut sink,
            DecodeLevel::None,
            &StreamDataMode::Inline,
            &[],
        )
        .map_err(|error| Error::System(error.to_string()))?;
    }
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// test_92 (test_driver.cc:3195-3242)
// ---------------------------------------------------------------------------

/// Exercise indirect objects owned by a destroyed [`Pdf`]. qpdf opens its
/// own, second `QPDF` instance here (`auto qpdf = QPDF::create();
/// qpdf->processFile("minimal.pdf");`, test_driver.cc:3199-3200),
/// independent of this function's own `pdf` parameter -- confirmed by
/// test_92's presence in `runtest`'s own `ignore_filename` set
/// (test_driver.cc:3463) -- so `pdf` is unused here exactly as qpdf's own
/// `test_92(QPDF& pdf, ...)` never touches its `pdf` parameter either.
pub(crate) fn run_test_92<R: Read + Seek>(
    _pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let file = std::fs::File::open("minimal.pdf")?;
    let mut qpdf = Pdf::open(std::io::BufReader::new(file))?;
    let qpdf_unique_id = qpdf.unique_id();

    let root = qpdf.root_handle()?;
    assert_eq!(root.owning_pdf_unique_id(), Some(qpdf_unique_id));
    assert!(root.is_indirect());
    assert!(root.try_is_dictionary()?);

    let pages = root.try_get_key(b"/Pages")?;
    let kids = pages.try_get_key(b"/Kids")?;
    let page1 = kids.try_get_array_item(0)?;
    assert_eq!(page1.owning_pdf_unique_id(), Some(qpdf_unique_id));
    assert!(page1.is_indirect());
    assert!(page1.try_is_dictionary()?);

    let resources = page1.try_get_key(b"/Resources")?;
    assert_eq!(resources.owning_pdf_unique_id(), Some(qpdf_unique_id));
    assert!(resources.try_is_dictionary()?);
    assert!(!resources.is_indirect());

    let contents = page1.try_get_key(b"/Contents")?;
    assert!(!contents.try_is_scalar()?);
    let contents_dict = contents.try_get_stream_dict()?;

    drop(qpdf);

    // All objects should no longer have an owning document or be indirect
    // (`check`, test_driver.cc:3217-3220).
    assert_eq!(root.owning_pdf_unique_id(), None);
    assert!(!root.is_indirect());
    assert_eq!(page1.owning_pdf_unique_id(), None);
    assert!(!page1.is_indirect());
    assert_eq!(resources.owning_pdf_unique_id(), None);
    assert!(!resources.is_indirect());
    assert_eq!(contents.owning_pdf_unique_id(), None);
    assert!(!contents.is_indirect());
    assert_eq!(contents_dict.owning_pdf_unique_id(), None);
    assert!(!contents_dict.is_indirect());

    // Objects that were originally indirect are destroyed; direct children
    // (`resources`, `contents_dict`) retain their old values instead
    // (test_driver.cc:3227-3235).
    assert!(is_destroyed(&root)?);
    assert!(!root.try_is_scalar()?);
    assert!(is_destroyed(&page1)?);
    assert!(is_destroyed(&contents)?);
    assert!(resources.try_is_dictionary()?);
    assert!(contents_dict.try_is_dictionary()?);

    // qpdf's `unparse()` sees the destroyed root as no longer indirect and
    // delegates to `unparseResolved`, whose destroyed value throws the
    // logic_error below (`QPDFObjectHandle.cc:1575-1593`,
    // `QPDF_Destroyed.cc:24-29`). The fallible Rust accessor preserves that
    // qpdf error boundary rather than the non-fallible null fallback.
    let error = root
        .unparse_resolved()
        .expect_err("destroyed qpdf object must reject unparse");
    assert!(matches!(
        error,
        Error::Internal(message)
            if message == "attempted to unparse a QPDFObjectHandle from a destroyed QPDF"
    ));
    Ok(())
}

// ---------------------------------------------------------------------------
// test_93 (test_driver.cc:3244-3269)
// ---------------------------------------------------------------------------

/// Test `QPDFObjectHandle` equality: two handles are equal if they point to
/// the same underlying object.
pub(crate) fn run_test_93<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // An indirect JSON/PDF value resolves through `Pdf::get_object_handle`'s
    // own canonical registry entry, so `root1`
    // below and `root_handle`'s own reference share the same underlying
    // `Rc` -- `is_same_object_as` needs no resolution to observe that.
    let trailer = pdf.trailer();
    let root1_result = trailer.try_get_key(b"/Root");
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let root1 = root1_result?;
    let root2_result = pdf.root_handle();
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let root2 = root2_result?;
    assert!(root1.is_same_object_as(&root2));

    let oh1 = ObjectHandle::parse(b"<< /One /Two >>")?;
    let oh2 = oh1.clone();
    assert!(oh1.is_same_object_as(&oh2));
    let oh3 = ObjectHandle::parse(b"<< /One /Two >>")?;
    assert!(!oh1.is_same_object_as(&oh3));
    oh2.replace_key(b"/One", ObjectHandle::parse(b"/Three")?)?;
    assert!(oh1.is_same_object_as(&oh2));
    assert_eq!(oh2.unparse()?, b"<< /One /Three >>");
    assert!(!oh1.is_indirect());

    let oh4 = pdf.make_indirect_from_object_handle(oh1.clone())?;
    assert!(oh1.is_same_object_as(&oh4));
    assert!(oh1.is_indirect());
    assert!(oh4.is_indirect());
    trailer.replace_key(b"/Potato", oh1.clone())?;
    let potato_result = trailer.try_get_key(b"/Potato");
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let potato = potato_result?;
    assert!(potato.is_same_object_as(&oh2));
    Ok(())
}

// ---------------------------------------------------------------------------
// test_94 (test_driver.cc:3271-3371)
// ---------------------------------------------------------------------------

/// Exercise methods to get page boxes. Built for `boxes2.pdf`.
pub(crate) fn run_test_94<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // qpdf 11.9.0 qpdf/test_driver.cc:3271-3371. PageObjectHelper box getters
    // return the raw handles whose identity and copy-on-fallback semantics
    // this test compares directly with qpdf.
    let root_result = pdf.root_handle();
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let root = root_result?;
    let pages_root_result = root.try_get_key(b"/Pages");
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let pages_root = pages_root_result?;
    let root_media_result = pages_root.try_get_key(b"/MediaBox");
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let root_media = root_media_result?;
    let root_media_unparse = root_media.unparse()?;

    let pages = crate::common::raw_page_handles(pdf)?;
    assert_eq!(pages.len(), 5);
    let p1 = pages[0].clone();
    assert!(p1.try_get_key(b"/MediaBox")?.try_is_null()?);
    {
        let mut page = PageObjectHelper::from_object_handle(p1.clone(), pdf);
        assert!(page.get_media_box()?.is_same_object_as(&root_media));
        assert!(page.get_crop_box()?.is_same_object_as(&root_media));
        assert!(page.get_bleed_box()?.is_same_object_as(&root_media));
        assert!(page.get_trim_box()?.is_same_object_as(&root_media));
        assert!(page.get_art_box()?.is_same_object_as(&root_media));

        let p1_new_art = page.get_art_box_with_options(false, true)?;
        assert_eq!(p1_new_art.unparse()?, root_media_unparse);
        assert!(!p1_new_art.is_same_object_as(&root_media));

        let p1_new_crop = page.get_crop_box()?;
        assert!(!p1_new_crop.is_same_object_as(&root_media));
        assert!(!p1_new_crop.is_same_object_as(&p1_new_art));
        assert_eq!(p1_new_crop.unparse()?, root_media_unparse);

        assert!(page.get_media_box()?.is_same_object_as(&root_media));
        assert!(page.get_trim_box()?.is_same_object_as(&p1_new_crop));

        let p1_effective_media = page.get_media_box_with_options(true)?;
        assert_eq!(p1_effective_media.unparse()?, root_media_unparse);
        assert!(!p1_effective_media.is_same_object_as(&root_media));
    }

    {
        let mut page = PageObjectHelper::from_object_handle(pages[1].clone(), pdf);
        assert!(page.get_media_box()?.is_same_object_as(&root_media));
        let p2_crop = page.get_crop_box()?;
        let p2_new_trim = page.get_trim_box_with_options(false, true)?;
        assert_eq!(p2_new_trim.unparse()?, p2_crop.unparse()?);
        assert!(!p2_new_trim.is_same_object_as(&p2_crop));
        assert!(page.get_media_box()?.is_same_object_as(&root_media));
    }

    {
        let mut page = PageObjectHelper::from_object_handle(pages[2].clone(), pdf);
        let p3_media = page.get_media_box()?;
        let p3_crop = page.get_crop_box()?;
        assert!(page
            .get_media_box_with_options(true)?
            .is_same_object_as(&p3_media));
        assert!(page
            .get_crop_box_with_options(true, true)?
            .is_same_object_as(&p3_crop));
    }

    {
        let p4 = pages[3].clone();
        let p4_orig_crop = p4.try_get_key(b"/CropBox")?;
        let mut page = PageObjectHelper::from_object_handle(p4, pdf);
        let p4_crop = page.get_crop_box()?;
        assert!(p4_orig_crop.is_same_object_as(&p4_crop));
        let p4_bleed1 = page.get_bleed_box()?;
        let p4_bleed2 = page.get_bleed_box_with_options(false, true)?;
        assert!(!p4_bleed1.is_same_object_as(&p4_crop));
        assert!(p4_bleed1.is_same_object_as(&p4_bleed2));
        let p4_art1 = page.get_art_box()?;
        assert!(p4_art1.is_same_object_as(&p4_crop));
        let p4_art2 = page.get_art_box_with_options(false, true)?;
        assert!(!p4_art2.is_same_object_as(&p4_crop));
        let p4_new_crop = page.get_crop_box_with_options(true, false)?;
        assert!(!p4_new_crop.is_same_object_as(&p4_orig_crop));
        assert!(p4_orig_crop.is_indirect());
        assert!(!p4_new_crop.is_indirect());
        assert_eq!(p4_new_crop.unparse()?, p4_orig_crop.unparse_resolved()?);
    }

    {
        let mut page = PageObjectHelper::from_object_handle(pages[4].clone(), pdf);
        assert!(page.get_media_box()?.is_same_object_as(&root_media));
        assert!(page.get_crop_box()?.is_same_object_as(&root_media));
        assert!(page.get_bleed_box()?.is_same_object_as(&root_media));
        let p5_new_bleed = page.get_bleed_box_with_options(true, true)?;
        let p5_new_media = page.get_media_box()?;
        let p5_new_crop = page.get_crop_box()?;
        assert!(!p5_new_media.is_same_object_as(&root_media));
        assert!(!p5_new_crop.is_same_object_as(&root_media));
        assert!(!p5_new_crop.is_same_object_as(&p5_new_media));
        assert!(!p5_new_bleed.is_same_object_as(&root_media));
        assert!(!p5_new_bleed.is_same_object_as(&p5_new_media));
        assert!(!p5_new_bleed.is_same_object_as(&p5_new_crop));
        assert_eq!(p5_new_media.unparse()?, root_media_unparse);
        assert_eq!(p5_new_crop.unparse()?, root_media_unparse);
        assert_eq!(p5_new_bleed.unparse()?, root_media_unparse);
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// test_95 (test_driver.cc:3373-3397)
// ---------------------------------------------------------------------------

/// Test `QPDFObjectHandle::isScalar`.
pub(crate) fn run_test_95<R: Read + Seek>(
    _pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let oh_b = ObjectHandle::boolean(false);
    let oh_i = ObjectHandle::integer(1);
    let oh_r = ObjectHandle::real(42.0);
    let oh_n = ObjectHandle::name(b"Test".to_vec());
    let oh_s = ObjectHandle::string(b"/Test".to_vec());
    let oh_o = ObjectHandle::operator(b"/Test".to_vec());
    let oh_ii = ObjectHandle::inline_image(b"/Test".to_vec());
    let oh_a = ObjectHandle::array(vec![]);
    let oh_d = ObjectHandle::dictionary(vec![]);

    assert!(is_scalar(&oh_b)?);
    assert!(is_scalar(&oh_i)?);
    assert!(is_scalar(&oh_r)?);
    assert!(is_scalar(&oh_n)?);
    assert!(is_scalar(&oh_s)?);
    assert!(!is_scalar(&oh_o)?);
    assert!(!is_scalar(&oh_ii)?);
    assert!(!is_scalar(&oh_a)?);
    assert!(!is_scalar(&oh_d)?);
    Ok(())
}

// ---------------------------------------------------------------------------
// test_96 (test_driver.cc:3399-3412)
// ---------------------------------------------------------------------------

/// Test edge cases with quoted characters and string parsing.
pub(crate) fn run_test_96<R: Read + Seek>(
    _pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let s = ObjectHandle::parse(b"(\\48\\418\\121\\4)")?;
    let stored = s
        .try_get_value_as_string()?
        .expect("qpdf string-literal syntax parses to a String value");
    assert_eq!(
        flpdf::pdf_string::unparse_binary(&stored),
        b"<043821385104>"
    );

    let s = ObjectHandle::parse(b"(\\48\\418\\121\\41)")?;
    let stored = s
        .try_get_value_as_string()?
        .expect("qpdf string-literal syntax parses to a String value");
    assert_eq!(
        flpdf::pdf_string::unparse_binary(&stored),
        b"<043821385121>"
    );

    let s = ObjectHandle::parse(b"<a>")?;
    let stored = s
        .try_get_value_as_string()?
        .expect("qpdf hex-string syntax parses to a String value");
    assert_eq!(flpdf::pdf_string::unparse_binary(&stored), b"<a0>");

    let s = ObjectHandle::parse(b"<abc>")?;
    let stored = s
        .try_get_value_as_string()?
        .expect("qpdf hex-string syntax parses to a String value");
    assert_eq!(flpdf::pdf_string::unparse_binary(&stored), b"<abc0>");
    Ok(())
}

#[cfg(test)]
mod test_96_tests {
    use flpdf::ObjectHandle;

    #[test]
    fn parsed_strings_unparse_to_qpdf_binary_spellings() {
        for (source, expected) in [
            (
                b"(\\48\\418\\121\\4)".as_slice(),
                b"<043821385104>".as_slice(),
            ),
            (
                b"(\\48\\418\\121\\41)".as_slice(),
                b"<043821385121>".as_slice(),
            ),
            (b"<a>".as_slice(), b"<a0>".as_slice()),
            (b"<abc>".as_slice(), b"<abc0>".as_slice()),
        ] {
            let parsed = ObjectHandle::parse(source).expect("parse qpdf string syntax");
            let stored = parsed
                .try_get_value_as_string()
                .expect("resolve parsed string")
                .expect("parsed string has a string value");
            assert_eq!(flpdf::pdf_string::unparse_binary(&stored), expected);
        }
    }
}

// ---------------------------------------------------------------------------
// test_97 (test_driver.cc:3414-3422)
// ---------------------------------------------------------------------------

/// Shallow array copy. Built for `many-nulls.pdf`.
pub(crate) fn run_test_97<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let container = pdf.trailer_key_handle(b"Nulls");
    // qpdf test_driver.cc:3417 chains getKey("/Nulls").getArrayItem(0)
    // directly; `try_get_array_item` dereferences the receiver and applies
    // qpdf's out-of-bounds/non-array warning boundary internally
    // (`libqpdf/QPDFObjectHandle.cc:770-785`), so no separate resolve of
    // `container` is needed before indexing.
    let first_item = container.try_get_array_item(0)?;
    // qpdf's isArray() resolves the returned receiver before the short-
    // circuiting getArrayNItems() call (`QPDFObjectHandle.hh:337`,
    // `QPDFObjectHandle.cc:426-429,
    // 758-768`). This preserves qpdf's no-warning path for a non-array item.
    assert!(first_item.try_is_array()? && first_item.try_get_array_n_items()? > 10000);
    let nulls2 = first_item.shallow_copy()?;
    assert_eq!(first_item.unparse()?, nulls2.unparse()?);
    Ok(())
}

// ---------------------------------------------------------------------------
// test_98 (test_driver.cc:3424-3454)
// ---------------------------------------------------------------------------

/// qpdf test 99, designed for `no-space-compressed-object.pdf`: print each
/// item of the catalog's `/QTest` array with `unparseResolved`
/// (`test_driver.cc:3464-3472`).
pub(crate) fn run_test_99<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let qtest = pdf.root_handle()?.try_get_key(b"/QTest")?;
    for i in 0..i64::try_from(qtest.try_get_array_n_items()?).unwrap_or(i64::MAX) {
        let mut line = qtest.try_get_array_item(i)?.unparse_resolved()?;
        line.push(b'\n');
        stdout
            .write_all(&line)
            .map_err(|error| Error::System(error.to_string()))?;
    }
    Ok(())
}

/// Test `QPDFObjectHandle::getJSON`/`writeJSON`/`getStreamJSON`. Built for
/// `minimal.pdf` (objects 1-6, with object 4 the page's content stream).
///
/// The first loop checks qpdf's own documented equivalence
/// (`include/qpdf/QPDFObjectHandle.hh:1201-1203`) between `writeJSON` and
/// `getJSON(...).write(...)` for every object; the second calls
/// `getStreamJSON` on the content stream after mutating its dictionary and
/// checks the exact encoded bytes against qpdf's fixture output
/// (`test_driver.cc:3424-3454`).
pub(crate) fn run_test_98<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    _stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    const JSON_LATEST: i32 = 2;

    for i in 1..=6 {
        let oh = pdf.get_object_handle(ObjectRef::new(i, 0));

        let mut written = Vec::new();
        {
            let mut out = pipeline::String::new("write", None, &mut written);
            oh.write_json_with_options(JSON_LATEST, &mut out, true, 7)
                .map_err(|error| Error::System(error.to_string()))?;
        }

        let mut fetched = Vec::new();
        {
            let mut out = pipeline::String::new("get", None, &mut fetched);
            oh.get_json_with_options(JSON_LATEST, true)
                .map_err(|error| Error::System(error.to_string()))?
                .write_with_depth(&mut out, 7)
                .map_err(|error| Error::System(error.to_string()))?;
        }

        if written != fetched {
            return Err(Error::System(format!(
                "object {i} 0: writeJSON and getJSON().write() diverged"
            )));
        }
    }

    let stream = pdf.get_object_handle(ObjectRef::new(4, 0));
    let dict = stream.try_get_stream_dict()?;
    dict.replace_key(b"/Test", ObjectHandle::integer(42))?;

    let json = stream
        .get_stream_json(
            JSON_LATEST,
            JsonStreamData::Inline,
            flpdf::writer::DecodeLevel::Generalized,
            None,
            "",
        )
        .map_err(|error| Error::System(error.to_string()))?;
    let unparsed = json
        .unparse()
        .map_err(|error| Error::System(error.to_string()))?;
    let expected: &[u8] = b"{\n  \"data\": \"QlQKICAvRjEgMjQgVGYKICA3MiA3MjAgVGQKICAoUG90YXRvKSBUagpFVAo=\",\n  \"dict\": {\n    \"/Test\": 42\n  }\n}";
    if unparsed != expected {
        return Err(Error::System(
            "object 4 0: getStreamJSON output diverged from qpdf's expected encoding".to_owned(),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod test_97_tests {
    use super::run_test_97;
    use flpdf::{ObjectHandle, Pdf};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    fn many_nulls_pdf() -> Pdf<std::io::Cursor<Vec<u8>>> {
        let mut pdf = Pdf::empty().expect("create empty PDF");
        let inner = ObjectHandle::array(
            (0..=10_000)
                .map(|_| ObjectHandle::null())
                .collect::<Vec<_>>(),
        );
        let top = ObjectHandle::array(vec![inner]);
        let top = pdf
            .make_indirect_from_object_handle(top)
            .expect("promote /Nulls container");
        pdf.trailer()
            .replace_key(b"/Nulls", top)
            .expect("install /Nulls trailer entry");
        pdf
    }

    fn non_array_nulls_pdf() -> Pdf<std::io::Cursor<Vec<u8>>> {
        let mut pdf = Pdf::empty().expect("create empty PDF");
        let item = pdf
            .make_indirect_object_handle(ObjectHandle::integer(1))
            .expect("promote non-array item");
        let inner = ObjectHandle::array(vec![item]);
        let top = pdf
            .make_indirect_from_object_handle(inner)
            .expect("promote /Nulls container");
        pdf.trailer()
            .replace_key(b"/Nulls", top)
            .expect("install /Nulls trailer entry");
        pdf
    }

    #[test]
    fn test_97_shallow_copies_the_large_array_through_canonical_handles() {
        let mut pdf = many_nulls_pdf();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_97(
            &mut pdf,
            b"many-nulls.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("run test 97");

        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
    }

    #[test]
    fn test_97_short_circuits_array_count_for_a_non_array_item() {
        let mut pdf = non_array_nulls_pdf();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        let result = catch_unwind(AssertUnwindSafe(|| {
            run_test_97(
                &mut pdf,
                b"non-array-nulls.pdf",
                None,
                &mut stdout,
                &mut stderr,
                &mut diagnostics_written,
            )
        }));

        assert!(
            result.is_err(),
            "qpdf's assert must reject a non-array item"
        );
        assert!(
            pdf.repair_diagnostics().entries().is_empty(),
            "qpdf's short-circuit must not call getArrayNItems on a non-array"
        );
    }
}

#[cfg(test)]
mod test_98_tests {
    use super::run_test_98;
    use flpdf::Pdf;

    /// Byte-identical to qpdf's own `qpdf/qtest/qpdf/minimal.pdf`
    /// (objects 1-6: Catalog, Pages, one Page, its content stream showing
    /// "Potato", a `/ProcSet` array, and a `/F1` font) -- distinct from this
    /// crate's own smaller `tests/fixtures/minimal.pdf`, which only has the
    /// Catalog and an empty Pages tree.
    fn minimal_pdf() -> Pdf<std::io::Cursor<Vec<u8>>> {
        Pdf::open_mem_owned(
            include_bytes!("../../../../tests/fixtures/qpdf-test98-minimal.pdf").to_vec(),
        )
        .expect("open qpdf's real minimal.pdf fixture")
    }

    #[test]
    fn test_98_compares_object_json_encodings_and_stream_json() {
        let mut pdf = minimal_pdf();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_98(
            &mut pdf,
            b"minimal.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("run test 98");

        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
    }
}

#[cfg(test)]
mod test_92_tests {
    use super::run_test_92;
    use flpdf::{Pdf, PdfOpenOptions};

    struct CurrentDirGuard(std::path::PathBuf);

    impl Drop for CurrentDirGuard {
        fn drop(&mut self) {
            std::env::set_current_dir(&self.0).expect("restore current directory");
        }
    }

    #[test]
    fn test_92_resolves_the_destroyed_document_fixture_through_handles() {
        let _lock = super::super::CURRENT_DIR_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .expect("acquire current-directory test lock");
        let directory = tempfile::tempdir().expect("create test directory");
        std::fs::write(
            directory.path().join("minimal.pdf"),
            include_bytes!("../../../../tests/fixtures/compat/one-page.pdf"),
        )
        .expect("write minimal fixture");
        let previous = std::env::current_dir().expect("read current directory");
        std::env::set_current_dir(directory.path()).expect("enter test directory");
        let _restore = CurrentDirGuard(previous);

        let mut pdf = Pdf::open_mem_owned_with_options(
            include_bytes!("../../../../tests/fixtures/compat/one-page.pdf").to_vec(),
            PdfOpenOptions::default(),
        )
        .expect("open source fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_92(
            &mut pdf,
            b"source.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("run test 92");

        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::{run_test_88, run_test_89, run_test_93};
    use flpdf::{Error, ObjectHandle, ObjectRef, Pdf, PdfOpenOptions};

    fn non_dictionary_root_pdf() -> Pdf<std::io::Cursor<Vec<u8>>> {
        let options = PdfOpenOptions {
            description: b"bad-root.pdf".to_vec(),
            suppress_warnings: true,
            ..PdfOpenOptions::default()
        };
        // qpdf 12.4.3 cannot open a file whose /Root is not a dictionary, so
        // replace the Catalog after opening. A missing startxref keeps the
        // recovery warnings that test 93 must drain.
        let bytes =
            include_bytes!("../../../../tests/fixtures/test_driver/missing_startxref.pdf").to_vec();
        let mut pdf = Pdf::open_mem_owned_with_options(bytes, options)
            .expect("the damaged one-page fixture is recoverable");
        pdf.replace_object(ObjectRef::new(1, 0), ObjectHandle::integer(7))
            .expect("replace the Catalog");
        pdf
    }

    fn minimal_pdf() -> Pdf<std::io::Cursor<Vec<u8>>> {
        let options = PdfOpenOptions {
            description: b"minimal.pdf".to_vec(),
            suppress_warnings: true,
            ..PdfOpenOptions::default()
        };
        Pdf::open_mem_owned_with_options(
            include_bytes!("../../../../tests/fixtures/minimal.pdf").to_vec(),
            options,
        )
        .expect("open minimal fixture")
    }

    #[test]
    fn test_88_resolves_the_root_before_qpdf_mutations() {
        let mut pdf = minimal_pdf();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_88(
            &mut pdf,
            b"minimal.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("run test 88");

        assert!(stdout.is_empty());
        assert_eq!(
            stderr,
            b"WARNING: test array: ignoring attempt to erase out of bounds array item\n\
              WARNING: minimal.pdf, object 1 0 at offset 19: operation for array attempted on object of type dictionary: ignoring attempt to erase item\n"
        );
    }

    #[test]
    fn test_89_mutates_root_and_unknown_object_handles_through_canonical_accessors() {
        let mut pdf = minimal_pdf();
        pdf.replace_object(
            ObjectRef::new(5, 0),
            ObjectHandle::array(vec![ObjectHandle::dictionary(vec![])]),
        )
        .expect("install a contextful object-5 array for the test fixture");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_89(
            &mut pdf,
            b"minimal.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("run test 89");
    }

    #[test]
    fn test_93_rejects_a_non_dictionary_root_like_qpdf() {
        let mut pdf = non_dictionary_root_pdf();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        let error = run_test_93(
            &mut pdf,
            b"bad-root.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect_err("qpdf getRoot must reject a non-dictionary root");

        assert!(matches!(
            error,
            Error::Exc(warning)
                if warning.get_error_code() == flpdf::ErrorCode::DamagedPdf
                    && warning.get_filename() == b"bad-root.pdf"
                    && warning.get_object().is_empty()
                    && warning.get_file_position() == 0
                    && warning.get_message_detail() == b"unable to find /Root dictionary"
        ));
        assert!(stdout.is_empty());
        assert_eq!(
            stderr,
            b"WARNING: bad-root.pdf: file is damaged\n\
              WARNING: bad-root.pdf: can't find startxref\n\
              WARNING: bad-root.pdf: Attempting to reconstruct cross-reference table\n"
                .to_vec(),
            "the recovery warnings accumulated at open time (suppressed only from \
             printing, not from `Pdf::repair_diagnostics`) must drain before the \
             terminal root error propagates"
        );
    }
}

#[cfg(test)]
mod test_94_tests {
    use super::run_test_94;
    use flpdf::Pdf;
    use std::collections::BTreeMap;

    fn boxes2_pdf() -> Pdf<std::io::Cursor<Vec<u8>>> {
        let objects = [
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R] /Count 5 /MediaBox [0 0 612 792] >>",
            ),
            (3, "<< /Resources << >> /Type /Page /Parent 2 0 R >>"),
            (
                4,
                "<< /Resources << >> /Type /Page /Parent 2 0 R /CropBox [1 2 3 4] >>",
            ),
            (
                5,
                "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [5 6 7 8] /CropBox [1 2 3 4] >>",
            ),
            (
                6,
                "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [5 6 7 8] /CropBox 8 0 R /TrimBox [1 2 3 4] /BleedBox [5 6 7 8] >>",
            ),
            (
                7,
                "<< /Resources << >> /Type /Page /Parent 2 0 R /TrimBox [1 2 3 4] /ArtBox [5 6 7 8] >>",
            ),
            (8, "[10 20 30 40]"),
        ];
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let mut offsets = BTreeMap::new();
        for (number, body) in objects {
            offsets.insert(number, bytes.len());
            bytes.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
        }
        let xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for number in 1..=8 {
            bytes.extend_from_slice(format!("{:010} 00000 n \n", offsets[&number]).as_bytes());
        }
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        Pdf::open_mem_owned(bytes).expect("boxes2 fixture should parse")
    }

    #[test]
    fn test_94_executes_box_assertions_and_copy_side_effects() {
        let mut pdf = boxes2_pdf();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut diagnostics_written = 0;

        run_test_94(
            &mut pdf,
            b"boxes2.pdf",
            None,
            &mut stdout,
            &mut stderr,
            &mut diagnostics_written,
        )
        .expect("test 94 should execute the page-box assertion matrix");

        let pages = crate::common::raw_page_handles(&mut pdf)
            .expect("boxes2 fixture should retain five pages");
        assert_eq!(pages.len(), 5);

        for key in [b"/MediaBox".as_slice(), b"/CropBox", b"/ArtBox"] {
            assert!(
                pages[0].try_has_key(key).expect("page 1 key lookup"),
                "test 94 should copy {key:?} onto page 1"
            );
        }
        assert!(pages[1].try_has_key(b"/TrimBox").unwrap());
        assert!(pages[3].try_has_key(b"/BleedBox").unwrap());
        for key in [b"/MediaBox".as_slice(), b"/CropBox", b"/BleedBox"] {
            assert!(
                pages[4].try_has_key(key).expect("page 5 key lookup"),
                "test 94 should copy {key:?} onto page 5"
            );
        }
        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
    }
}
