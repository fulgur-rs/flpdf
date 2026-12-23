//! `examples/pdf-overlay-page.cc` and `examples/qtest/overlay-page.test`.
//!
//! The outputs hold Flate streams, so the byte comparison needs zlib's
//! encoder (the `qpdf-zlib-compat` feature).

use super::{fixture, write_to_vec};
use flpdf::{Matrix, ObjectHandle, PageDocumentHelper, PageObjectHelper, Pdf};
use std::rc::Rc;

fn fill(stream: &ObjectHandle, data: Vec<u8>) {
    stream
        .replace_stream_data(
            Rc::new(data),
            Some(ObjectHandle::null()),
            Some(ObjectHandle::null()),
        )
        .unwrap();
}

fn stamp_page(infile: &str, stampfile: &str) -> Vec<u8> {
    let mut inpdf =
        Pdf::open_file_with_options(fixture("overlay-page", infile), Default::default()).unwrap();
    let mut stamppdf =
        Pdf::open_file_with_options(fixture("overlay-page", stampfile), Default::default())
            .unwrap();
    let stamp_page_1 = PageDocumentHelper::new(&mut stamppdf)
        .get_all_pages()
        .unwrap()[0]
        .clone();
    let foreign_fo = PageObjectHelper::from_object_handle(stamp_page_1.clone(), &mut stamppdf)
        .get_form_xobject_for_page()
        .unwrap();
    let stamp_fo = inpdf.copy_foreign_object(&foreign_fo).unwrap();
    for page in PageDocumentHelper::new(&mut inpdf).get_all_pages().unwrap() {
        // qpdf's `inpdf.newStream(data)` is `newStream()` followed by
        // `replaceStreamData(data, null, null)`. The streams are allocated
        // here, before `ph` borrows `inpdf`, and filled once the content is
        // known.
        let head = inpdf.new_stream().unwrap();
        let tail = inpdf.new_stream().unwrap();
        let mut ph = PageObjectHelper::from_object_handle(page, &mut inpdf);
        let resources = ph.get_attribute(b"/Resources", true).unwrap();
        let mut min_suffix = 1;
        let name = resources
            .get_unique_resource_name(b"/Fx", &mut min_suffix)
            .unwrap();
        let name = String::from_utf8(name).unwrap();
        let mut m = Matrix::default();
        let trim_box = ph
            .get_trim_box()
            .unwrap()
            .try_get_array_as_rectangle()
            .unwrap();
        let content = ph
            .place_form_xobject_with_matrix(stamp_fo.clone(), &name, trim_box, &mut m)
            .unwrap();
        if !content.is_empty() {
            resources
                .merge_resources(&ObjectHandle::parse(b"<< /XObject << >> >>").unwrap())
                .unwrap();
            resources
                .try_get_key(b"/XObject")
                .unwrap()
                .replace_key(name.as_bytes(), stamp_fo.clone())
                .unwrap();
            fill(&head, b"q\n".to_vec());
            ph.add_page_contents(head, true).unwrap();
            fill(&tail, format!("\nQ\n{content}").into_bytes());
            ph.add_page_contents(tail, false).unwrap();
        }
        ph.copy_annotations_from_with_matrix(stamp_page_1.clone(), m, &mut stamppdf)
            .unwrap();
    }
    write_to_vec(&mut inpdf, |w| w.set_static_id(true))
}

#[test]
fn overlay_page_matches_qpdf() {
    for (stamp, expected) in [
        ("stamp.pdf", "out.pdf"),
        ("annotations.pdf", "annotations-out.pdf"),
    ] {
        let bytes = stamp_page("in.pdf", stamp);
        assert!(
            bytes == std::fs::read(fixture("overlay-page", expected)).unwrap(),
            "a.pdf differs from qpdf's {expected}"
        );
    }
}
