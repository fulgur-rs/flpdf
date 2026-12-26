#![no_main]

//! Page and outline fuzz harness: qpdf's `FuzzHelper::testPages` and
//! `FuzzHelper::testOutlines` (`fuzz/qpdf_fuzzer.cc`).
//!
//! Each half gets a freshly parsed document, as qpdf calls `getQpdf()` for
//! each test. Returned `Err` values are expected for malformed input; the
//! harness only fails on a panic, abort, OOM or hang.

use flpdf::{
    AcroFormDocumentHelper, ObjectHandle, ObjectHandleParserCallbacks, OutlineDocumentHelper,
    PageDocumentHelper, PageLabelDocumentHelper, PageObjectHelper, ParseControl, Pdf,
};
use libfuzzer_sys::fuzz_target;
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::Arc;

/// qpdf's `DiscardContents` parser callbacks.
struct DiscardContents;

impl ObjectHandleParserCallbacks for DiscardContents {
    fn handle_object(
        &mut self,
        _object: ObjectHandle,
        _offset: usize,
        _length: usize,
    ) -> flpdf::Result<ParseControl> {
        Ok(ParseControl::Continue)
    }

    fn handle_eof(&mut self) -> flpdf::Result<()> {
        Ok(())
    }
}

fn test_pages(pdf: &mut Pdf<Cursor<Arc<[u8]>>>) -> flpdf::Result<()> {
    AcroFormDocumentHelper::new(pdf)?.generate_appearances_if_needed()?;
    PageDocumentHelper::new(pdf).flatten_annotations()?;
    let pages = PageDocumentHelper::new(pdf).get_all_pages()?;
    let tree = OutlineDocumentHelper::new(pdf).get_tree()?;
    for (index, page) in pages.into_iter().enumerate() {
        let pageno = index as i64 + 1;
        // qpdf catches QPDFExc per page and moves on to the next one.
        let _ = (|| -> flpdf::Result<()> {
            let mut helper = PageObjectHelper::from_object_handle(page.clone(), pdf);
            helper.coalesce_content_streams()?;
            helper.parse_contents(&mut DiscardContents)?;
            helper.get_images()?;
            PageLabelDocumentHelper::new(pdf).get_label_for_page(pageno)?;
            let _ = page.get_json(2);
            let mut outlines = OutlineDocumentHelper::new(pdf);
            let _ = tree
                .get_outlines_for_page(&mut outlines, page.get_obj_gen())?
                .count();
            let mut acroform = AcroFormDocumentHelper::new(pdf)?;
            for widget in acroform.get_widget_annotations_for_page(page.clone())? {
                if let Some(widget_ref) = widget.object_ref() {
                    acroform.get_field_for_annotation(widget_ref)?;
                }
            }
            Ok(())
        })();
    }
    Ok(())
}

fn test_outlines(pdf: &mut Pdf<Cursor<Arc<[u8]>>>) -> flpdf::Result<()> {
    let mut helper = OutlineDocumentHelper::new(pdf);
    let tree = helper.get_tree()?;
    let mut queue: VecDeque<_> = tree.roots().iter().copied().collect();
    while let Some(id) = queue.pop_front() {
        let Some(item) = tree.get(id) else { continue };
        item.get_dest_page(&mut helper)?;
        queue.extend(item.kids.iter().copied());
    }
    Ok(())
}

fuzz_target!(|data: &[u8]| {
    // qpdf's fuzzers turn on fuzz mode before each input (`fuzz/qpdf_fuzzer.cc:21`).
    flpdf::global::options::set_fuzz_mode(true);
    let shared: Arc<[u8]> = Arc::from(data);
    if let Ok(mut pdf) = Pdf::open_mem(Arc::clone(&shared)) {
        let _ = test_pages(&mut pdf);
    }
    if let Ok(mut pdf) = Pdf::open_mem(Arc::clone(&shared)) {
        let _ = test_outlines(&mut pdf);
    }
});
