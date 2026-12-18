//! `Pdf::allow_*` must give qpdf's revision-aware `QPDF::allow*` answers.
//!
//! Expected values are the permission lines qpdf 11.9.0's
//! `--show-encryption` prints for each fixture (see
//! `tests/fixtures/encrypted-permissions/README.md`).

use flpdf::{Pdf, PdfOpenOptions};
use std::fs::File;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn open(name: &str, password: &[u8]) -> Pdf<File> {
    Pdf::open_with_options(
        File::open(fixture(name)).unwrap(),
        PdfOpenOptions {
            password: password.to_vec(),
            ..PdfOpenOptions::default()
        },
    )
    .unwrap()
}

/// The nine answers in qpdf's `--show-encryption` order: accessibility,
/// extract all, print low, print high, modify assembly, modify form, modify
/// annotation, modify other, modify all.
fn allow_all<R: std::io::Read + std::io::Seek>(pdf: &mut Pdf<R>) -> [bool; 9] {
    [
        pdf.allow_accessibility().unwrap(),
        pdf.allow_extract_all().unwrap(),
        pdf.allow_print_low_res().unwrap(),
        pdf.allow_print_high_res().unwrap(),
        pdf.allow_modify_assembly().unwrap(),
        pdf.allow_modify_form().unwrap(),
        pdf.allow_modify_annotation().unwrap(),
        pdf.allow_modify_other().unwrap(),
        pdf.allow_modify_all().unwrap(),
    ]
}

#[test]
fn unencrypted_document_allows_everything() {
    let mut pdf = open("minimal.pdf", b"");
    assert_eq!(allow_all(&mut pdf), [true; 9]);
}

#[test]
fn revision_2_derives_accessibility_assembly_and_forms_from_low_bits() {
    let mut pdf = open("encrypted-permissions/r2-no-extract-no-modify.pdf", b"user");
    assert_eq!(pdf.permissions().unwrap().raw(), -28);
    assert_eq!(
        allow_all(&mut pdf),
        [false, false, true, true, false, true, true, false, false]
    );
    // The fixed-bit accessors read bit 10 regardless of revision, which is
    // why the revision-aware allow_* family exists.
    assert!(pdf.permissions().unwrap().can_extract_for_accessibility());
}

#[test]
fn revision_3_uses_extended_bits() {
    let mut pdf = open("encrypted-permissions/r3-restricted.pdf", b"user");
    assert_eq!(pdf.permissions().unwrap().raw(), -3620);
    assert_eq!(
        allow_all(&mut pdf),
        [false, true, true, false, false, true, false, true, false]
    );
}

#[test]
fn wrong_password_still_answers_from_trailer() {
    // qpdf's isEncrypted(R, P) reads the trailer even when no password
    // matched, and `--show-encryption` relies on that.
    let file = File::open(fixture("encrypted-permissions/r3-restricted.pdf")).unwrap();
    let mut pdf = Pdf::open_for_encryption_inspection(
        file,
        PdfOpenOptions {
            password: b"wrong".to_vec(),
            ..PdfOpenOptions::default()
        },
    )
    .unwrap();
    assert!(!pdf.user_password_matched());
    assert_eq!(
        allow_all(&mut pdf),
        [false, true, true, false, false, true, false, true, false]
    );
}
