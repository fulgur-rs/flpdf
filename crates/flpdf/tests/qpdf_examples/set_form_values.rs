//! `examples/pdf-set-form-values.cc` and `examples/qtest/set-form-values.test`.
//!
//! The output holds Flate streams, so the byte comparison needs zlib's
//! encoder (the `qpdf-zlib-compat` feature).

use super::{fixture, write_to_vec};
use flpdf::{AcroFormDocumentHelper, FormFieldObjectHelper, PageDocumentHelper, Pdf};

fn run(infilename: &str, value: &str) -> Vec<u8> {
    let mut qpdf =
        Pdf::open_file_with_options(fixture("set-form-values", infilename), Default::default())
            .unwrap();
    let pages = PageDocumentHelper::new(&mut qpdf).get_all_pages().unwrap();
    for page in pages {
        let annots = AcroFormDocumentHelper::new(&mut qpdf)
            .unwrap()
            .get_widget_annotations_for_page(page)
            .unwrap();
        for annot in annots {
            let annot_ref = annot.object_ref().unwrap();
            let Some(field) = AcroFormDocumentHelper::new(&mut qpdf)
                .unwrap()
                .get_field_for_annotation(annot_ref)
                .unwrap()
            else {
                continue;
            };
            let mut ffh = FormFieldObjectHelper::new(field, &mut qpdf);
            if ffh.get_field_type().unwrap().as_deref() == Some(&b"/Tx"[..]) {
                ffh.set_value_string_with_options(value, false).unwrap();
                ffh.generate_appearance_for(annot_ref).unwrap();
            }
        }
    }
    write_to_vec(&mut qpdf, |w| w.set_static_id(true))
}

#[test]
fn set_form_values_matches_qpdf() {
    let bytes = run("form-in.pdf", "soup");
    assert!(
        bytes == std::fs::read(fixture("set-form-values", "form-out.pdf")).unwrap(),
        "a.pdf differs from qpdf's form-out.pdf"
    );
}
