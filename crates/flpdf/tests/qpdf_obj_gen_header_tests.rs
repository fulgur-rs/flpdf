//! Object generations outside qpdf 12.4.3's accepted range.
//!
//! qpdf 12.4.3 `Objects::insertXrefEntry` silently drops every cross-reference
//! row whose generation is outside `0..65535` (`QPDF_objects.cc:1142-1148`),
//! and `Objects::read_object_start` rejects an object header with such a
//! generation as damaged (`QPDF_objects.cc:1520-1527`). qpdf 11.9.0 kept the
//! row and resolved the out-of-range identity, which these tests used to
//! cover; that behavior no longer exists.

use flpdf::Pdf;

fn out_of_range_xref_row_pdf() -> Vec<u8> {
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let catalog_offset = bytes.len();
    bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let pages_offset = bytes.len();
    bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
    let object_offset = bytes.len();
    bytes.extend_from_slice(b"5 65536 obj\n45\nendobj\n");
    let xref_offset = bytes.len();
    bytes.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    bytes.extend_from_slice(format!("{catalog_offset:010} 00000 n \n").as_bytes());
    bytes.extend_from_slice(format!("{pages_offset:010} 00000 n \n").as_bytes());
    bytes.extend_from_slice(b"0000000000 00000 f \n");
    bytes.extend_from_slice(b"0000000000 00000 f \n");
    bytes.extend_from_slice(format!("{object_offset:010} 65536 n \n").as_bytes());
    bytes.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    bytes
}

fn out_of_range_object_header_pdf() -> Vec<u8> {
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let catalog_offset = bytes.len();
    bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /X 3 0 R >>\nendobj\n");
    let pages_offset = bytes.len();
    bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [4 0 R] /Count 1 >>\nendobj\n");
    let object_offset = bytes.len();
    bytes.extend_from_slice(b"3 65536 obj\n45\nendobj\n");
    let page_offset = bytes.len();
    bytes.extend_from_slice(
        b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << >> >>\nendobj\n",
    );
    let xref_offset = bytes.len();
    bytes.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in [catalog_offset, pages_offset, object_offset, page_offset] {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    bytes
}

fn diagnostic_details(pdf: &Pdf<std::io::Cursor<Vec<u8>>>) -> Vec<String> {
    pdf.repair_diagnostics()
        .entries()
        .iter()
        .map(|diagnostic| String::from_utf8_lossy(diagnostic.get_message_detail()).into_owned())
        .collect()
}

#[test]
fn out_of_range_generation_xref_row_is_ignored_like_qpdf_12() {
    let mut pdf = Pdf::open_mem_owned(out_of_range_xref_row_pdf()).expect("open PDF");

    let objects = pdf.get_all_objects().expect("list objects");
    assert!(
        objects
            .iter()
            .all(|object| object.unparse().unwrap() != b"5 65536 R"),
        "the out-of-range row must not be registered"
    );
    let raw = pdf.get_object_handle_by_raw_identity(5, 65_536);
    assert!(raw.is_null());
    assert_eq!(
        diagnostic_details(&pdf),
        vec!["reported number of objects (6) is not one plus the highest object number (4)"]
    );
}

#[test]
fn out_of_range_generation_object_header_is_damaged_like_qpdf_12() {
    let mut pdf = Pdf::open_mem_owned(out_of_range_object_header_pdf()).expect("open PDF");

    assert!(pdf.get_object_handle_by_raw_identity(3, 0).is_null());
    assert_eq!(
        diagnostic_details(&pdf),
        vec![
            "file is damaged",
            "object 3 65536 has an invalid or impossibly large ID or generation",
            "Attempting to reconstruct cross-reference table",
            "object 3 0 not found in file after regenerating cross reference table",
        ]
    );
}
