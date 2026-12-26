//! `/PageLabels` reconstruction parity vs qpdf 11.9.0 for `--pages`.
//!
//! Truth source: `/usr/bin/qpdf` 11.9.0. When `--pages` selects a subset (or
//! reorders/duplicates) a document's pages, qpdf reconstructs `/PageLabels`
//! from scratch: one entry per selected page, in output order, built via
//! `QPDFPageLabelDocumentHelper::getLabelForPage` (`/St` always explicit) and
//! folded to drop entries redundant with the running sequence. This test runs
//! the SAME fixture and page selection through both `qpdf` and the `flpdf`
//! binary, then compares the resulting `/PageLabels` — read back through
//! flpdf's own reader (`Pdf::page_labels`) so the comparison does not depend
//! on exact object numbering or QDF-formatting differences between the two
//! tools' outputs.

use assert_cmd::Command;
use flpdf::Pdf;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command as Shell;

/// `qpdf` binary path (the project's pinned truth source).
const QPDF: &str = "/usr/bin/qpdf";

/// The qpdf release this parity test's expected behaviour was derived from.
const EXPECTED_QPDF_VERSION: &str = "11.9.0";

fn qpdf_available() -> bool {
    if !Path::new(QPDF).exists() {
        return false;
    }
    match Shell::new(QPDF).arg("--version").output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout.lines().next().map(str::trim)
                == Some(&format!("qpdf version {EXPECTED_QPDF_VERSION}"))
        }
        Err(_) => false,
    }
}

/// Four-page document with `/PageLabels`: roman lowercase from page 0,
/// decimal (restart at 1) from page 2.
fn labeled_four_page_pdf() -> Vec<u8> {
    let objects: &[(u32, &str)] = &[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /PageLabels \
             << /Nums [0 << /S /r >> 2 << /S /D /St 1 >>] >> >>",
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>",
        ),
        (
            3,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
        (
            4,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
        (
            5,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
        (
            6,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
    ];
    let mut out: Vec<u8> = b"%PDF-1.7\n".to_vec();
    let mut offsets = std::collections::BTreeMap::new();
    for (n, body) in objects {
        offsets.insert(*n, out.len() as u64);
        out.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref_start = out.len() as u64;
    let size = objects.iter().map(|(n, _)| *n).max().unwrap() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for n in 1..size {
        out.extend_from_slice(format!("{:010} 00000 n \n", offsets[&n]).as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
            .as_bytes(),
    );
    out
}

fn prefixed_two_page_pdf() -> Vec<u8> {
    let objects: &[(u32, &str)] = &[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /D /P (Chapter-) /St 1 >>] >> >>",
        ),
        (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
        (3, "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"),
        (4, "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"),
    ];
    let mut out: Vec<u8> = b"%PDF-1.7\n".to_vec();
    let mut offsets = std::collections::BTreeMap::new();
    for (n, body) in objects {
        offsets.insert(*n, out.len() as u64);
        out.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref_start = out.len() as u64;
    let size = objects.iter().map(|(n, _)| *n).max().unwrap() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for n in 1..size {
        out.extend_from_slice(format!("{:010} 00000 n \n", offsets[&n]).as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
            .as_bytes(),
    );
    out
}

/// Two pages whose reconstructed label keeps indirect `/S` and `/P` children.
/// The source object numbers are intentionally outside the page-tree range so
/// QDF provenance cannot accidentally match a destination allocation.
fn indirect_style_and_prefix_two_page_pdf() -> Vec<u8> {
    let objects: &[(u32, &str)] = &[
        (1, "<< /Type /Catalog /Pages 2 0 R /PageLabels 5 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
        (
            3,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
        (
            4,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
        (5, "<< /Nums [0 6 0 R] >>"),
        (6, "<< /S 7 0 R /P 8 0 R /St 1 >>"),
        (7, "/D"),
        (8, "(prefix)"),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = BTreeMap::new();
    for (number, body) in objects {
        offsets.insert(*number, out.len() as u64);
        out.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref_start = out.len() as u64;
    out.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
    for number in 1..=8 {
        out.extend_from_slice(format!("{:010} 00000 n \n", offsets[&number]).as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n").as_bytes(),
    );
    out
}

fn non_string_prefix_two_page_pdf(prefix: &str) -> Vec<u8> {
    let objects: &[(u32, String)] = &[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 5 0 R] >> >>".to_owned(),
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
        ),
        (
            3,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_owned(),
        ),
        (
            4,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_owned(),
        ),
        (5, format!("<< /S /D /P {prefix} /St 1 >>")),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = BTreeMap::new();
    for (number, body) in objects {
        offsets.insert(*number, out.len() as u64);
        out.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref_start = out.len() as u64;
    out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for number in 1..=5 {
        out.extend_from_slice(format!("{:010} 00000 n \n", offsets[&number]).as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n").as_bytes(),
    );
    out
}

fn read_ranges(path: &Path) -> Vec<(i64, flpdf::LabelRange)> {
    let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = Pdf::open(std::io::BufReader::new(file))
        .unwrap_or_else(|e| panic!("flpdf could not parse {path:?}: {e}"));
    pdf.page_labels()
        .ranges()
        .unwrap_or_else(|e| panic!("read /PageLabels from {path:?}: {e}"))
}

fn qpdf_pagelabels_json(path: &Path) -> Vec<u8> {
    let output = Shell::new(QPDF)
        .args([
            "--json=2",
            "--json-key=pagelabels",
            path.to_str().unwrap(),
            "-",
        ])
        .output()
        .expect("qpdf should spawn");
    assert!(
        output.status.success(),
        "qpdf JSON output failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn flpdf_pagelabels_json(path: &Path) -> Vec<u8> {
    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json=2", "--json-key=pagelabels", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "flpdf JSON output failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn cli_pages_preserves_explicit_empty_nonempty_and_absent_prefix() {
    if !qpdf_available() {
        eprintln!(
            "[SKIP cli_pages_pagelabels_qpdf] {} 11.9.0 not on PATH — set QPDF env or install to run",
            QPDF
        );
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let explicit_source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/json-diff/direct-outlines.pdf");
    let qpdf_explicit = tmp.path().join("qpdf_explicit.pdf");
    let status = Shell::new(QPDF)
        .args([
            explicit_source.to_str().unwrap(),
            "--pages",
            ".",
            "1-2",
            "--",
            qpdf_explicit.to_str().unwrap(),
        ])
        .status()
        .expect("qpdf should spawn");
    assert!(status.success(), "qpdf --pages should succeed");

    let flpdf_explicit = tmp.path().join("flpdf_explicit.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&explicit_source)
        .args(["--pages", ".", "1-2", "--"])
        .arg(&flpdf_explicit)
        .assert()
        .success();

    let qpdf_json = qpdf_pagelabels_json(&qpdf_explicit);
    let flpdf_json = flpdf_pagelabels_json(&flpdf_explicit);
    assert!(
        String::from_utf8_lossy(&qpdf_json).contains("\"/P\": \"u:\""),
        "the oracle fixture must exercise an explicitly empty /P: {}",
        String::from_utf8_lossy(&qpdf_json)
    );
    assert_eq!(
        flpdf_json, qpdf_json,
        "single-document --pages must preserve qpdf's raw /P presence"
    );

    // The same route must not manufacture /P for a source whose range never
    // had the key. This is the complementary absence case for the raw-key
    // distinction above.
    let absent_source = tmp.path().join("absent.pdf");
    std::fs::write(&absent_source, labeled_four_page_pdf()).unwrap();
    let qpdf_absent = tmp.path().join("qpdf_absent.pdf");
    let status = Shell::new(QPDF)
        .args([
            absent_source.to_str().unwrap(),
            "--pages",
            ".",
            "1",
            "--",
            qpdf_absent.to_str().unwrap(),
        ])
        .status()
        .expect("qpdf should spawn");
    assert!(status.success(), "qpdf --pages should succeed");
    let flpdf_absent = tmp.path().join("flpdf_absent.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&absent_source)
        .args(["--pages", ".", "1", "--"])
        .arg(&flpdf_absent)
        .assert()
        .success();

    let qpdf_json = qpdf_pagelabels_json(&qpdf_absent);
    let flpdf_json = flpdf_pagelabels_json(&flpdf_absent);
    assert!(
        !String::from_utf8_lossy(&qpdf_json).contains("\"/P\""),
        "the absent-prefix fixture must not have /P: {}",
        String::from_utf8_lossy(&qpdf_json)
    );
    assert_eq!(
        flpdf_json, qpdf_json,
        "single-document --pages must keep an absent /P absent"
    );

    let prefixed_source = tmp.path().join("prefixed.pdf");
    std::fs::write(&prefixed_source, prefixed_two_page_pdf()).unwrap();
    let qpdf_prefixed = tmp.path().join("qpdf_prefixed.pdf");
    let status = Shell::new(QPDF)
        .args([
            prefixed_source.to_str().unwrap(),
            "--pages",
            ".",
            "1",
            "--",
            qpdf_prefixed.to_str().unwrap(),
        ])
        .status()
        .expect("qpdf should spawn");
    assert!(status.success(), "qpdf --pages should succeed");
    let flpdf_prefixed = tmp.path().join("flpdf_prefixed.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&prefixed_source)
        .args(["--pages", ".", "1", "--"])
        .arg(&flpdf_prefixed)
        .assert()
        .success();

    let qpdf_json = qpdf_pagelabels_json(&qpdf_prefixed);
    let flpdf_json = flpdf_pagelabels_json(&flpdf_prefixed);
    assert!(
        String::from_utf8_lossy(&qpdf_json).contains("\"/P\": \"u:Chapter-\""),
        "the non-empty-prefix fixture must retain /P: {}",
        String::from_utf8_lossy(&qpdf_json)
    );
    assert_eq!(
        flpdf_json, qpdf_json,
        "single-document --pages must preserve a non-empty /P"
    );
}

#[test]
fn cli_pages_preserves_non_string_prefix_values_like_qpdf() {
    if !qpdf_available() {
        eprintln!(
            "[SKIP cli_pages_pagelabels_qpdf] {} 11.9.0 not on PATH — set QPDF env or install to run",
            QPDF
        );
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    for (name, prefix) in [("integer", "42"), ("name", "/Foo"), ("array", "[1 2]")] {
        let source = tmp.path().join(format!("{name}.pdf"));
        std::fs::write(&source, non_string_prefix_two_page_pdf(prefix)).unwrap();
        let qpdf_output = tmp.path().join(format!("qpdf-{name}.pdf"));
        let qpdf_status = Shell::new(QPDF)
            .args([
                "--qdf",
                "--static-id",
                source.to_str().unwrap(),
                "--pages",
                ".",
                "1-2",
                "--",
                qpdf_output.to_str().unwrap(),
            ])
            .status()
            .expect("qpdf should spawn");
        assert!(qpdf_status.success(), "qpdf --pages failed for {name}");

        let flpdf_output = tmp.path().join(format!("flpdf-{name}.pdf"));
        Command::cargo_bin("flpdf")
            .unwrap()
            .args(["--qdf", "--static-id"])
            .arg(&source)
            .args(["--pages", ".", "1-2", "--"])
            .arg(&flpdf_output)
            .assert()
            .success();

        assert_eq!(
            std::fs::read(&flpdf_output).unwrap(),
            std::fs::read(&qpdf_output).unwrap(),
            "qpdf/flpdf --pages output differs for non-string /P={prefix}"
        );
    }
}

#[test]
fn cli_pages_subset_reconstructs_labels_like_qpdf() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_pagelabels_qpdf] {} 11.9.0 not on PATH — set QPDF env or install to run", QPDF);
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("in.pdf");
    std::fs::write(&src, labeled_four_page_pdf()).unwrap();

    // Select 1-based pages 1 and 3 (0-based 0, 2): roman page + decimal page.
    let qpdf_out = tmp.path().join("qpdf_out.pdf");
    let status = Shell::new(QPDF)
        .args([
            src.to_str().unwrap(),
            "--pages",
            ".",
            "1,3",
            "--",
            qpdf_out.to_str().unwrap(),
        ])
        .status()
        .expect("qpdf should spawn");
    assert!(status.success(), "qpdf --pages should succeed");

    let flpdf_out = tmp.path().join("flpdf_out.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&src)
        .args(["--pages", ".", "1,3", "--"])
        .arg(&flpdf_out)
        .assert()
        .success();

    let qpdf_ranges = read_ranges(&qpdf_out);
    let flpdf_ranges = read_ranges(&flpdf_out);
    assert_eq!(
        flpdf_ranges, qpdf_ranges,
        "flpdf's reconstructed /PageLabels must match qpdf's"
    );
    // Pin the expected shape explicitly too, so a change to either
    // side's fixture/behaviour surfaces as a clear diff.
    assert_eq!(
        flpdf_ranges,
        vec![
            (
                0,
                flpdf::LabelRange {
                    style: flpdf::LabelStyle::RomanLower,
                    prefix: String::new(),
                    start: 1
                }
            ),
            (
                1,
                flpdf::LabelRange {
                    style: flpdf::LabelStyle::Decimal,
                    prefix: String::new(),
                    start: 1
                }
            ),
        ]
    );
}

#[test]
fn cli_pages_preserves_indirect_label_qdf_original_object_ids_like_qpdf() {
    if !qpdf_available() {
        eprintln!(
            "[SKIP cli_pages_pagelabels_qpdf] {} 11.9.0 not on PATH",
            QPDF
        );
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let source = tmp.path().join("indirect-labels.pdf");
    std::fs::write(&source, indirect_style_and_prefix_two_page_pdf()).unwrap();
    let secondary =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/compat/one-page.pdf");
    let qpdf_output = tmp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .args([
            "--qdf",
            "--static-id",
            source.to_str().unwrap(),
            "--pages",
            ".",
            "1-2",
            secondary.to_str().unwrap(),
            "1",
            "--",
            qpdf_output.to_str().unwrap(),
        ])
        .status()
        .expect("qpdf should spawn")
        .success()
        .then_some(())
        .expect("qpdf --pages should succeed");

    let flpdf_output = tmp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--qdf", "--static-id"])
        .arg(&source)
        .args(["--pages", ".", "1-2"])
        .arg(&secondary)
        .args(["1", "--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert_eq!(
        std::fs::read(&flpdf_output).unwrap(),
        std::fs::read(&qpdf_output).unwrap(),
        "indirect page-label children must retain qpdf QDF original object IDs"
    );
}

#[test]
fn cli_split_pages_rejects_indirect_label_handles_like_qpdf() {
    if !qpdf_available() {
        eprintln!(
            "[SKIP cli_pages_pagelabels_qpdf] {} 11.9.0 not on PATH",
            QPDF
        );
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let source = tmp.path().join("indirect-labels.pdf");
    std::fs::write(&source, indirect_style_and_prefix_two_page_pdf()).unwrap();
    let qpdf_output = tmp.path().join("qpdf-%d.pdf");
    let qpdf = Shell::new(QPDF)
        .args([
            "--qdf",
            "--static-id",
            "--split-pages=1",
            source.to_str().unwrap(),
            qpdf_output.to_str().unwrap(),
        ])
        .output()
        .expect("qpdf should spawn");
    assert_eq!(qpdf.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&qpdf.stderr).contains("from different QPDF"),
        "qpdf error should preserve the foreign-handle ownership boundary: {}",
        String::from_utf8_lossy(&qpdf.stderr)
    );

    let flpdf_output = tmp.path().join("flpdf-%d.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--qdf", "--static-id", "--split-pages=1"])
        .arg(&source)
        .arg(&flpdf_output)
        .assert()
        .failure();
}

#[test]
fn cli_empty_pages_rejects_destroyed_indirect_label_handles_like_qpdf() {
    if !qpdf_available() {
        eprintln!(
            "[SKIP cli_pages_pagelabels_qpdf] {} 11.9.0 not on PATH",
            QPDF
        );
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let source = tmp.path().join("indirect-labels.pdf");
    std::fs::write(&source, indirect_style_and_prefix_two_page_pdf()).unwrap();
    let qpdf_output = tmp.path().join("qpdf.pdf");
    let qpdf = Shell::new(QPDF)
        .args([
            "--qdf",
            "--static-id",
            "--empty",
            "--pages",
            source.to_str().unwrap(),
            "1-2",
            "--",
            qpdf_output.to_str().unwrap(),
        ])
        .output()
        .expect("qpdf should spawn");
    assert_eq!(qpdf.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&qpdf.stderr).contains("destroyed QPDF"),
        "qpdf error should preserve the destroyed-source boundary: {}",
        String::from_utf8_lossy(&qpdf.stderr)
    );

    let flpdf_output = tmp.path().join("flpdf.pdf");
    // qpdf destroys the secondary document before writing the empty primary,
    // so the indirect label children report the destroyed-owner boundary.
    // Pin the exact ownership wording rather than settling for `.failure()`.
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--qdf", "--static-id", "--empty", "--pages"])
        .arg(&source)
        .args(["1-2", "--"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf invocation");
    assert_eq!(flpdf.status.code(), qpdf.status.code());
    let flpdf_stderr = String::from_utf8_lossy(&flpdf.stderr).into_owned();
    assert!(
        flpdf_stderr.contains("destroyed QPDF"),
        "flpdf should report qpdf's destroyed-owner error: {flpdf_stderr}"
    );
    assert!(
        !flpdf_stderr.contains("from different QPDF"),
        "flpdf should not report a live foreign owner after source teardown: {flpdf_stderr}"
    );
}

#[test]
fn cli_pages_without_source_labels_has_none() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_pagelabels_qpdf] {} 11.9.0 not on PATH — set QPDF env or install to run", QPDF);
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("in.pdf");
    // Same 4-page structure, but no /PageLabels in the catalog.
    let objects: &[(u32, &str)] = &[
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
        (
            3,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
        (
            4,
            "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
    ];
    let mut bytes: Vec<u8> = b"%PDF-1.7\n".to_vec();
    let mut offsets = std::collections::BTreeMap::new();
    for (n, body) in objects {
        offsets.insert(*n, bytes.len() as u64);
        bytes.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref_start = bytes.len() as u64;
    let size = 5u32;
    bytes.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for n in 1..size {
        bytes.extend_from_slice(format!("{:010} 00000 n \n", offsets[&n]).as_bytes());
    }
    bytes.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
            .as_bytes(),
    );
    std::fs::write(&src, bytes).unwrap();

    let flpdf_out = tmp.path().join("flpdf_out.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&src)
        .args(["--pages", ".", "1", "--"])
        .arg(&flpdf_out)
        .assert()
        .success();

    let mut pdf = Pdf::open(std::io::BufReader::new(
        std::fs::File::open(&flpdf_out).unwrap(),
    ))
    .unwrap();
    // This test guards the CLI wrapper specifically: sister tests cover the
    // library API (page_extract_tests: extract_pages) and the split path
    // (page_merge_tests: merge with no labels). Kept per-layer so a bug
    // scoped to the CLI wiring cannot slip through by regressing only here.
    assert!(
        !pdf.page_labels().has_page_labels().unwrap(),
        "a source with no /PageLabels must not gain one"
    );
}
