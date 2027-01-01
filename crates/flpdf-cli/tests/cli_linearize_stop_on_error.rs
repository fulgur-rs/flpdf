//! Differential coverage for qpdf's fatal linearization-plan invariants.

use assert_cmd::Command;
use std::io::Write;
use std::process::Command as ProcessCommand;

const EXPECTED_QPDF_VERSION: &str = "qpdf version 12.4.4";

fn qpdf_available() -> bool {
    ProcessCommand::new("qpdf")
        .arg("--version")
        .output()
        .map(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .next()
                    .is_some_and(|line| line.trim() == EXPECTED_QPDF_VERSION)
        })
        .unwrap_or(false)
}

fn skip_if_qpdf_missing() -> bool {
    if qpdf_available() {
        return false;
    }
    if std::env::var_os("CI").is_some() {
        panic!("qpdf version 12.4.4 is required for this differential test");
    }
    eprintln!("skipping: qpdf version 12.4.4 is not available");
    true
}

/// Reference the first page from a non-Root trailer key. qpdf 12.4.3's
/// `Lin::prepare` reaches the page from the page walk before the trailer keys,
/// so it stays first-page private and the file linearizes (qpdf 11.9.0's
/// object-user walk stopped the write here).
fn first_page_shared_by_trailer_pdf() -> Vec<u8> {
    let mut pdf = b"%PDF-1.3\n".to_vec();
    let catalog = pdf.len();
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let pages = pdf.len();
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    let page = pdf.len();
    pdf.extend_from_slice(
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>\nendobj\n",
    );
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n0 4\n0000000000 65535 f \n{catalog:010} 00000 n \n{pages:010} 00000 n \n{page:010} 00000 n \ntrailer\n<< /Size 4 /Root 1 0 R /Extra 3 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    pdf
}

fn assert_linearize_rejected_like_qpdf(pdf_bytes: &[u8], tag: &str) {
    if skip_if_qpdf_missing() {
        return;
    }

    let tempdir = tempfile::tempdir().unwrap();
    let input = tempdir.path().join(format!("{tag}.pdf"));
    let qpdf_output = tempdir.path().join("qpdf-output.pdf");
    let flpdf_output = tempdir.path().join("flpdf-output.pdf");
    let mut file = std::fs::File::create(&input).unwrap();
    file.write_all(pdf_bytes).unwrap();

    let qpdf = ProcessCommand::new("qpdf")
        .args(["--deterministic-id", "--linearize"])
        .arg(&input)
        .arg(&qpdf_output)
        .output()
        .unwrap();
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .args(["--deterministic-id", "--linearize"])
        .arg(&input)
        .arg(&flpdf_output)
        .output()
        .unwrap();

    assert_eq!(
        qpdf.status.code(),
        Some(2),
        "qpdf stderr: {:?}",
        qpdf.stderr
    );
    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(flpdf.stderr, qpdf.stderr);
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(
        std::fs::metadata(&flpdf_output).unwrap().len(),
        0,
        "a failed linearization must not leave output bytes"
    );
    assert_eq!(
        std::fs::metadata(&qpdf_output).unwrap().len(),
        0,
        "qpdf's failed linearization output is empty"
    );
}

/// Linearize `pdf_bytes` and compare with the committed qpdf 12.4.3 output.
fn assert_linearizes_like_qpdf12(pdf_bytes: &[u8], golden: &str) {
    let tempdir = tempfile::tempdir().unwrap();
    let input = tempdir.path().join("input.pdf");
    let output = tempdir.path().join("output.pdf");
    std::fs::write(&input, pdf_bytes).unwrap();
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .args(["--deterministic-id", "--linearize"])
        .arg(&input)
        .arg(&output)
        .output()
        .unwrap();
    assert_eq!(flpdf.status.code(), Some(0), "stderr: {:?}", flpdf.stderr);
    assert!(flpdf.stderr.is_empty(), "stderr: {:?}", flpdf.stderr);
    // The hint stream is DEFLATE-compressed, so the bytes match qpdf only
    // with the zlib backend.
    if !cfg!(feature = "qpdf-zlib-compat") {
        return;
    }
    let expected = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/golden/qpdf12")
            .join(golden),
    )
    .unwrap();
    assert!(
        std::fs::read(&output).unwrap() == expected,
        "output must match qpdf 12.4.3's {golden}"
    );
}

#[test]
fn linearize_keeps_a_first_page_reached_from_the_trailer_private_like_qpdf() {
    assert_linearizes_like_qpdf12(
        &first_page_shared_by_trailer_pdf(),
        "linearize-first-page-shared-by-trailer.pdf",
    );
}

/// Reference a later (non-first) page from a non-Root trailer key. qpdf 12.4.3
/// keeps the page private to its page, so the file linearizes.
fn other_page_shared_by_trailer_pdf() -> Vec<u8> {
    let mut pdf = b"%PDF-1.3\n".to_vec();
    let catalog = pdf.len();
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let pages = pdf.len();
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n");
    let page1 = pdf.len();
    pdf.extend_from_slice(
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>\nendobj\n",
    );
    let page2 = pdf.len();
    pdf.extend_from_slice(
        b"4 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>\nendobj\n",
    );
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n0 5\n0000000000 65535 f \n{catalog:010} 00000 n \n{pages:010} 00000 n \n{page1:010} 00000 n \n{page2:010} 00000 n \ntrailer\n<< /Size 5 /Root 1 0 R /Extra 4 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn linearize_keeps_an_other_page_reached_from_the_trailer_private_like_qpdf() {
    assert_linearizes_like_qpdf12(
        &other_page_shared_by_trailer_pdf(),
        "linearize-other-page-shared-by-trailer.pdf",
    );
}

/// Embed /Pages as a direct dictionary value instead of an indirect
/// reference. qpdf 12 assigns parts from each written object's category
/// (`Lin::prepare`), so the direct tree simply travels with the Catalog and
/// the file linearizes.
fn direct_pages_tree_pdf() -> Vec<u8> {
    let mut pdf = b"%PDF-1.3\n".to_vec();
    let catalog = pdf.len();
    pdf.extend_from_slice(
        b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [3 0 R] /Count 1 >> >>\nendobj\n",
    );
    let page = pdf.len();
    pdf.extend_from_slice(
        b"3 0 obj\n<< /Resources << >> /Type /Page /MediaBox [0 0 10 10] >>\nendobj\n",
    );
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n0 4\n0000000000 65535 f \n{catalog:010} 00000 n \n0000000000 65535 f \n{page:010} 00000 n \ntrailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn linearize_accepts_a_direct_pages_tree_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }
    let tempdir = tempfile::tempdir().unwrap();
    let input = tempdir.path().join("direct-pages-tree.pdf");
    let qpdf_output = tempdir.path().join("qpdf-output.pdf");
    let flpdf_output = tempdir.path().join("flpdf-output.pdf");
    std::fs::write(&input, direct_pages_tree_pdf()).unwrap();
    let qpdf = ProcessCommand::new("qpdf")
        .args(["--deterministic-id", "--linearize"])
        .arg(&input)
        .arg(&qpdf_output)
        .output()
        .unwrap();
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .args(["--deterministic-id", "--linearize"])
        .arg(&input)
        .arg(&flpdf_output)
        .output()
        .unwrap();
    assert_eq!(
        qpdf.status.code(),
        Some(0),
        "qpdf stderr: {:?}",
        qpdf.stderr
    );
    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(flpdf.stderr, qpdf.stderr);
    // The hint stream is DEFLATE-compressed, so the bytes match qpdf only
    // with the zlib backend.
    if cfg!(feature = "qpdf-zlib-compat") {
        assert_eq!(
            std::fs::read(&flpdf_output).unwrap(),
            std::fs::read(&qpdf_output).unwrap()
        );
    }
}

/// An empty `/Pages` tree (`/Kids []`, `/Count 0`). qpdf's page-refs walk
/// then produces zero pages and `QPDF_linearization.cc:1188-1190`'s
/// `pages.empty()` check calls `stopOnError`, which throws a
/// `qpdf_e_damaged_pdf` `QPDFExc` carrying the input filename and the
/// source's last-read offset and no object description
/// (`libqpdf/QPDF.cc:2590-2592,2625-2628`). flpdf-a9m5 tracked a divergence
/// where this path was instead wrapped in `Error::Unsupported`'s
/// "unsupported PDF feature: " prefix, dropping that filename+offset
/// framing.
fn empty_pages_tree_pdf() -> Vec<u8> {
    let mut pdf = b"%PDF-1.3\n".to_vec();
    let catalog = pdf.len();
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let pages = pdf.len();
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n0 3\n0000000000 65535 f \n{catalog:010} 00000 n \n{pages:010} 00000 n \ntrailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn linearize_rejects_an_empty_pages_tree_like_qpdf() {
    assert_linearize_rejected_like_qpdf(&empty_pages_tree_pdf(), "empty-pages-tree");
}

/// flpdf-ytqlr swept 171 `tests/fixtures/compat/*.pdf` fixtures through
/// `--linearize` against qpdf 11.9.0 and found 10 whose zero-visible-page
/// `stopOnError` framing (filename + `(offset N)`) was dropped in favor of
/// `Error::Unsupported`'s "unsupported PDF feature: " prefix. That divergence
/// no longer reproduces on `main`: d3e5f2f8a ("fix(linearization): shape the
/// two planning failures like qpdf's", 2026-09-16) replaced the
/// `Error::Unsupported` wrapping with the `QPDFExc` framing, and running
/// `adbe-orphan-url.pdf` against builds of both sides shows it --
/// d3e5f2f8a^ prints "unsupported PDF feature: no pages found ...", d3e5f2f8a
/// prints qpdf's "adbe-orphan-url.pdf (offset 222): no pages found ...".
///
/// Nothing previously pinned the fix for this fixture set, so a regression
/// to the `Error::Unsupported` wrapping would go uncaught. This locks in
/// full stderr byte-equality against real qpdf for all 10.
const NO_PAGES_FOUND_FIXTURES: &[&str] = &[
    "adbe-orphan-url",
    "compressible-stale-generation-alias",
    "direct-root-adbe",
    "make-indirect-historical-trailer",
    "nonmonotonic-objstm-index",
    "ocproperties-multiconfig",
    "one-page-no-ext",
    "one-page-xyzw-only",
    "preserve-no-source-objstm-xref",
];

#[test]
fn linearize_matches_qpdf_no_pages_found_framing_across_compat_fixtures() {
    for &name in NO_PAGES_FOUND_FIXTURES {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/compat")
            .join(format!("{name}.pdf"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {name}: {e}"));
        assert_linearize_rejected_like_qpdf(&bytes, name);
    }
}

/// qpdf 12.4.3 reads the Catalog and the page tree root while opening, so
/// the input's last read offset when linearization stops is the xref
/// position, not the Extensions object read later by qpdf 11.9.0 (offset
/// 128). The offset was verified against the qpdf 12.4.3 binary, whose
/// message for this case comes from its newer linearization checks.
#[test]
fn linearize_no_pages_found_reports_the_offset_qpdf_12_4_3_last_read() {
    let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/one-page-ext-indirect.pdf");
    let tempdir = tempfile::tempdir().unwrap();
    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .args(["--deterministic-id", "--linearize"])
        .arg(&input)
        .arg(tempdir.path().join("flpdf-output.pdf"))
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        format!(
            "qpdf: {} (offset 245): part 6 has other than exactly one object (first page dictionary)\n",
            input.display()
        )
    );
}
