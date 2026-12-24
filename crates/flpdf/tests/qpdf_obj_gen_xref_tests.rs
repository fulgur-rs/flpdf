use flpdf::Pdf;

fn classic_xref_with_free_generation(generation: u32) -> Vec<u8> {
    classic_xref_with_free_generation_field(&format!("{generation:05}"))
}

fn classic_xref_with_free_generation_field(generation: &str) -> Vec<u8> {
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let object_offset = bytes.len();
    bytes.extend_from_slice(
        b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [2 0 R] /Count 1 >> >>\nendobj\n",
    );
    // The page keeps the reconstructed document valid for qpdf 12.4.3
    // (`QPDF_objects.cc:510-514`).
    let page_offset = bytes.len();
    bytes.extend_from_slice(
        b"2 0 obj\n<< /Type /Page /MediaBox [0 0 1 1] /Resources << >> >>\nendobj\n",
    );
    let xref_offset = bytes.len();
    bytes.extend_from_slice(
        format!(
            "xref\n0 3\n0000000000 {generation} f \n{object_offset:010} 00000 n \n{page_offset:010} 00000 n \ntrailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    );
    bytes
}

#[test]
fn classic_free_row_generation_65536_is_accepted_without_recovery() {
    let mut pdf = Pdf::open_mem_owned(classic_xref_with_free_generation(65_536))
        .expect("qpdf accepts the five-digit free-row generation");
    let root = pdf
        .trailer()
        .try_get_key(b"/Root")
        .expect("trailer has /Root");
    root.try_is_scalar().expect("catalog resolves");

    assert!(
        pdf.repair_diagnostics().entries().is_empty(),
        "qpdf does not recover this valid xref table: {:?}",
        pdf.repair_diagnostics().entries()
    );
}

#[test]
fn a_signed_free_row_generation_is_not_a_qpdf_xref_entry() {
    // `parse_xrefEntry` gathers only `QUtil::is_digit` characters and fails
    // the entry otherwise (`QPDF.cc:783-810`), so `read_xrefTable` reports
    // `invalid xref entry` and reconstructs (`QPDF.cc:877-880`). qpdf 11.9.0
    // exits 3 with three warnings for both spellings below, where the
    // five-digit `65536` above is accepted silently.
    for generation in ["-0001", "+0001"] {
        let mut pdf = Pdf::open_mem_owned(classic_xref_with_free_generation_field(generation))
            .expect("recovery still opens the document");
        let root = pdf
            .trailer()
            .try_get_key(b"/Root")
            .expect("trailer has /Root");
        root.try_is_scalar()
            .expect("catalog resolves after recovery");

        assert!(
            !pdf.repair_diagnostics().entries().is_empty(),
            "{generation}: qpdf rejects this entry and reconstructs"
        );
    }
}
