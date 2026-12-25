//! JSON page-section traversal must reuse qpdf's per-document page list cache.

use assert_cmd::Command;

/// qpdf 12.4.3's getAllPages reports a duplicated annotation without changing
/// the page (`QPDF_pages.cc:200-210`), so a second page walk would repeat it.
const PAGE_REPAIR_WARNING: &str = "kid 0 (from 0) Annots has duplicate entry for annotation 5 0";

fn malformed_page_tree_pdf() -> Vec<u8> {
    let objects: [(u32, &[u8]); 5] = [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
        (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
        (
            3,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [5 0 R 5 0 R] >>",
        ),
        (4, b"<< /Type /Pages /Parent 2 0 R /Kids 42 /Count 1 >>"),
        (5, b"<< /Type /Annot /Subtype /Text /Rect [0 0 1 1] >>"),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = [0u64; 5];
    for (index, (number, body)) in objects.iter().enumerate() {
        offsets[index] = pdf.len() as u64;
        pdf.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = pdf.len() as u64;
    pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    pdf
}

#[test]
fn json_sections_reuse_the_qpdf_page_list_cache() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("malformed-page-tree.pdf");
    std::fs::write(&input, malformed_page_tree_pdf()).unwrap();

    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json=2"])
        .arg(&input)
        .output()
        .unwrap();

    // qpdf 12.4.3 exits 3 and prints the warning once for this file.
    assert_eq!(flpdf.status.code(), Some(3));
    assert_eq!(
        String::from_utf8_lossy(&flpdf.stderr)
            .matches(PAGE_REPAIR_WARNING)
            .count(),
        1,
        "flpdf must reuse the page list across JSON sections"
    );
    serde_json::from_slice::<serde_json::Value>(&flpdf.stdout).unwrap();
}
