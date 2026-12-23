//! `examples/pdf-double-page-size.cc` and
//! `examples/qtest/double-page-size.test`.

use super::{fixture, write_to_vec};
use flpdf::{ObjectHandle, PageDocumentHelper, PageObjectHelper, Pdf, StreamDataMode};
use std::io::{Read, Seek};
use std::rc::Rc;

fn double_box_size<R: Read + Seek>(
    page: &mut PageObjectHelper<'_, R>,
    box_name: &[u8],
) -> flpdf::Result<()> {
    let r#box = page.get_attribute(box_name, true)?;
    if r#box.try_is_null()? {
        return Ok(());
    }
    assert!(
        r#box.try_is_rectangle()?,
        "box is not an array of four elements"
    );
    let mut doubled = Vec::new();
    let mut items = r#box.try_array_items()?.begin();
    while !items.is_end() {
        let value = items.current().try_get_numeric_value()?;
        doubled.push(ObjectHandle::real_with_precision(value * 2.0, 2, true));
        items.next();
    }
    page.get_object_handle()
        .replace_key(box_name, ObjectHandle::array(doubled))
}

fn run(infilename: &str) -> Vec<u8> {
    let content = b"2 0 0 2 0 0 cm\n".to_vec();
    let mut qpdf =
        Pdf::open_file_with_options(fixture("double-page-size", infilename), Default::default())
            .unwrap();
    for page in PageDocumentHelper::new(&mut qpdf).get_all_pages().unwrap() {
        let stream = qpdf.new_stream_with_data(Rc::new(content.clone())).unwrap();
        let mut page = PageObjectHelper::from_object_handle(page, &mut qpdf);
        page.add_page_contents(stream, true).unwrap();
        for name in [
            &b"/MediaBox"[..],
            b"/CropBox",
            b"/BleedBox",
            b"/TrimBox",
            b"/ArtBox",
        ] {
            double_box_size(&mut page, name).unwrap();
        }
    }
    write_to_vec(&mut qpdf, |w| {
        w.set_static_id(true);
        w.set_stream_data_mode(StreamDataMode::Uncompress);
    })
}

#[test]
fn double_page_size_matches_qpdf() {
    let bytes = run("in.pdf");
    assert!(
        bytes == std::fs::read(fixture("double-page-size", "out.pdf")).unwrap(),
        "a.pdf differs from qpdf's out.pdf"
    );
}
