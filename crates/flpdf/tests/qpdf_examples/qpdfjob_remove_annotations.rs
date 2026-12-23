//! `examples/qpdfjob-remove-annotations.cc` and
//! `examples/qtest/qpdfjob-remove-annotations.test`.
//!
//! The output holds Flate streams, so the byte comparison needs zlib's
//! encoder (the `qpdf-zlib-compat` feature).

use super::fixture;
use flpdf::job::Job;
use flpdf::{ObjectHandle, PageDocumentHelper};

#[test]
fn remove_annotations() {
    let out = std::env::temp_dir().join(format!(
        "flpdf-qpdfjob-remove-annotations-{}.pdf",
        std::process::id()
    ));
    let argv: Vec<String> = vec![
        "qpdfjob-remove-annotations".to_owned(),
        "--static-id".to_owned(),
        fixture("qpdfjob-remove-annotations", "annotations.pdf")
            .to_string_lossy()
            .into_owned(),
        out.to_string_lossy().into_owned(),
    ];
    let mut j = Job::new();
    j.initialize_from_argv(&argv).unwrap();
    let mut pdf = j.create_qpdf().unwrap().unwrap();
    for page in PageDocumentHelper::new(&mut pdf).get_all_pages().unwrap() {
        page.replace_key(b"/Annots", ObjectHandle::parse(b"null").unwrap())
            .unwrap();
    }
    j.write_qpdf(&mut pdf).unwrap();
    assert_eq!(j.get_exit_code() as i32, 0);
    let actual = std::fs::read(&out).unwrap();
    std::fs::remove_file(&out).unwrap();
    assert!(
        actual
            == std::fs::read(fixture("qpdfjob-remove-annotations", "annotations-out.pdf")).unwrap(),
        "out.pdf differs from qpdf's annotations-out.pdf"
    );
}
