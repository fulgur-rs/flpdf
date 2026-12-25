//! End-to-end byte-identity: the `flpdf` CLI binary == qpdf 11.9.0 output.
//!
//! Unlike the library-level parity tests (`flpdf`'s `cmp_linearize_objstm_tests`,
//! which call `write_linearized` directly), these run the actual `flpdf` binary
//! through `--linearize [...]` and diff the full output bytes against the
//! committed qpdf goldens. This exercises the whole CLI path — argument parsing,
//! `WriterOptions` assembly, the write pipeline, and final framing — so a
//! divergence introduced by the CLI layer (not just the library) is caught.
//!
//! Gated on `qpdf-zlib-compat`: byte identity requires flpdf's DEFLATE to match
//! qpdf's classic-zlib output. `cargo test -p flpdf-cli --features qpdf-zlib-compat`
//! builds the binary with the zlib backend, so `cargo_bin("flpdf")` runs it.
//! Under the default (miniz_oxide) feature these tests are compiled out — the
//! only sanctioned byte deviation per the project's mimicry policy.

#![cfg(feature = "qpdf-zlib-compat")]

use assert_cmd::Command;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

fn fixture(stem: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join(format!("{stem}.pdf"))
}

fn golden(stem: &str, kind: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/references")
        .join(stem)
        .join(format!("{kind}.pdf"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("read golden {path:?}: {e}"))
}

/// Run `flpdf --linearize <extra...> --deterministic-id <fixture> <out>`
/// through the actual binary and return the written bytes.
fn run_cli(stem: &str, extra: &[&str]) -> Vec<u8> {
    let outdir = tempfile::tempdir().unwrap();
    let out = outdir.path().join("out.pdf");
    let input = fixture(stem);

    // Pass the paths through the builder API (`Path`/`PathBuf` are `AsRef<OsStr>`)
    // rather than `to_str().unwrap()`, which would panic on a non-UTF-8 temp path.
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg("--linearize")
        .args(extra)
        .arg("--deterministic-id")
        .arg(&input)
        .arg(&out)
        .assert()
        .success();

    std::fs::read(&out).unwrap_or_else(|e| panic!("read flpdf output for {stem}: {e}"))
}

/// Run the top-level qpdf-shaped linearization surface with warnings treated
/// as exit-zero, and return the written bytes.
fn run_cli_top_level_linearized(stem: &str, extra: &[&str]) -> Vec<u8> {
    let outdir = tempfile::tempdir().unwrap();
    let out = outdir.path().join("out.pdf");
    let input = fixture(stem);

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--warning-exit-0", "--linearize"])
        .args(extra)
        .arg("--deterministic-id")
        .arg(&input)
        .arg(&out)
        .assert()
        .success();

    std::fs::read(&out).unwrap_or_else(|e| panic!("read flpdf output for {stem}: {e}"))
}

/// The pinned qpdf release these byte-parity assertions are derived from. A
/// different qpdf on `PATH` is treated as unavailable (and as an error on CI)
/// so its output is never mistaken for the 11.9.0 oracle.
const EXPECTED_QPDF_VERSION: &str = "qpdf version 11.9.0";

fn qpdf_available() -> bool {
    StdCommand::new("qpdf")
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

/// Run the pinned qpdf CLI for a linearized byte-parity assertion.
fn run_qpdf(stem: &str, extra: &[&str]) -> Option<Vec<u8>> {
    if !qpdf_available() {
        if std::env::var_os("CI").is_some() {
            panic!(
                "{EXPECTED_QPDF_VERSION} is required for linearized byte-parity assertions on CI"
            );
        }
        eprintln!("skipping qpdf byte-parity assertion: {EXPECTED_QPDF_VERSION} is not available");
        return None;
    }

    let outdir = tempfile::tempdir().unwrap();
    let out = outdir.path().join("out.pdf");
    let input = fixture(stem);
    let status = StdCommand::new("qpdf")
        .arg("--deterministic-id")
        .arg("--linearize")
        .arg("--warning-exit-0")
        .args(extra)
        .arg(&input)
        .arg(&out)
        .status()
        .expect("spawn qpdf linearized byte-parity oracle");
    assert!(
        status.success(),
        "qpdf linearized byte-parity oracle failed"
    );
    Some(std::fs::read(&out).unwrap_or_else(|e| panic!("read qpdf output for {stem}: {e}")))
}

/// Run `flpdf --static-id <fixture> <out>` through the
/// actual binary and return the written bytes. Mirrors the library-level
/// `cmp_diff_zero_tests` but goes through the CLI so a divergence in argv
/// parsing, `WriterOptions` assembly, or defaults (e.g. `--newline-before-endstream`)
/// is caught end-to-end.
fn run_cli_full_rewrite_static_id(stem: &str) -> Vec<u8> {
    let outdir = tempfile::tempdir().unwrap();
    let out = outdir.path().join("out.pdf");
    let input = fixture(stem);

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg("--static-id")
        .arg(&input)
        .arg(&out)
        .assert()
        .success();

    std::fs::read(&out).unwrap_or_else(|e| panic!("read flpdf output for {stem}: {e}"))
}

/// Run `flpdf --qdf --coalesce-contents --static-id <fixture> <out>`
/// through the actual binary and return the written bytes. The QDF framing
/// makes this a byte-stable end-to-end gate for the page-content coalescer,
/// including the conditional separator between adjacent decoded streams.
fn run_cli_coalesce_qdf_static_id(stem: &str) -> Vec<u8> {
    let outdir = tempfile::tempdir().unwrap();
    let out = outdir.path().join("out.pdf");
    let input = fixture(stem);

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg("--qdf")
        .arg("--coalesce-contents")
        .arg("--static-id")
        .arg(&input)
        .arg(&out)
        .assert()
        .success();

    std::fs::read(&out).unwrap_or_else(|e| panic!("read flpdf output for {stem}: {e}"))
}

fn assert_byte_identical(stem: &str, kind: &str, extra: &[&str]) {
    let actual = run_cli(stem, extra);
    let expected = golden(stem, kind);
    if actual == expected {
        return;
    }
    let common = actual.len().min(expected.len());
    let off = (0..common)
        .find(|&i| actual[i] != expected[i])
        .unwrap_or(common);
    let lo = off.saturating_sub(24);
    panic!(
        "{stem} ({kind}): CLI output diverged from qpdf golden \
         (flpdf={} bytes, golden={} bytes, first diff at byte {off})\n\
         flpdf : {:?}\ngolden: {:?}",
        actual.len(),
        expected.len(),
        String::from_utf8_lossy(&actual[lo..(off + 24).min(actual.len())]),
        String::from_utf8_lossy(&expected[lo..(off + 24).min(expected.len())]),
    );
}

fn assert_linearize_newline_byte_identical(stem: &str, extra: &[&str]) {
    let Some(expected) = run_qpdf(stem, extra) else {
        return;
    };
    let actual = run_cli(stem, extra);
    if actual == expected {
        return;
    }
    let common = actual.len().min(expected.len());
    let off = (0..common)
        .find(|&i| actual[i] != expected[i])
        .unwrap_or(common);
    let lo = off.saturating_sub(24);
    panic!(
        "{stem} (linearize --newline-before-endstream): CLI output diverged from qpdf 11.9.0 \
         (flpdf={} bytes, qpdf={} bytes, first diff at byte {off})\n\
         flpdf: {:?}\nqpdf: {:?}",
        actual.len(),
        expected.len(),
        String::from_utf8_lossy(&actual[lo..(off + 24).min(actual.len())]),
        String::from_utf8_lossy(&expected[lo..(off + 24).min(expected.len())]),
    );
}

fn assert_linearize_normalize_content_byte_identical(stem: &str) {
    let Some(expected) = run_qpdf(stem, &["--normalize-content=y"]) else {
        return;
    };
    let actual = run_cli_top_level_linearized(stem, &["--normalize-content=y"]);
    if actual == expected {
        return;
    }
    let common = actual.len().min(expected.len());
    let off = (0..common)
        .find(|&i| actual[i] != expected[i])
        .unwrap_or(common);
    let lo = off.saturating_sub(24);
    panic!(
        "{stem} (linearize --normalize-content=y): CLI output diverged from qpdf 11.9.0 \
         (flpdf={} bytes, qpdf={} bytes, first diff at byte {off})\n\
         flpdf: {:?}\nqpdf: {:?}",
        actual.len(),
        expected.len(),
        String::from_utf8_lossy(&actual[lo..(off + 24).min(actual.len())]),
        String::from_utf8_lossy(&expected[lo..(off + 24).min(expected.len())]),
    );
}

#[test]
fn cli_one_page_linearize_newline_before_endstream_matches_qpdf() {
    assert_linearize_newline_byte_identical("one-page", &["--newline-before-endstream"]);
}

#[test]
fn cli_three_page_linearize_objstm_newline_before_endstream_matches_qpdf() {
    assert_linearize_newline_byte_identical(
        "three-page",
        &["--object-streams=generate", "--newline-before-endstream"],
    );
}

// ── Linearized + object-streams=generate (cross-reference stream path) ────────

#[test]
fn cli_two_page_linearize_objstm_byte_identical() {
    assert_byte_identical(
        "two-page",
        "linearize-objstm",
        &["--object-streams=generate"],
    );
}

#[test]
fn cli_three_page_linearize_objstm_byte_identical() {
    assert_byte_identical(
        "three-page",
        "linearize-objstm",
        &["--object-streams=generate"],
    );
}

#[test]
fn cli_shared_stream_linearize_objstm_byte_identical() {
    assert_byte_identical(
        "shared-stream-objstm",
        "linearize-objstm",
        &["--object-streams=generate"],
    );
}

// ── Classic linearized (no object streams) ────────────────────────────────────

#[test]
fn cli_one_page_linearize_byte_identical() {
    assert_byte_identical("one-page", "linearize", &[]);
}

#[test]
fn cli_two_page_linearize_byte_identical() {
    assert_byte_identical("two-page", "linearize", &[]);
}

#[test]
fn cli_three_page_linearize_byte_identical() {
    assert_byte_identical("three-page", "linearize", &[]);
}

fn malformed_live_page_contents_pdf() -> Vec<u8> {
    let objects: [&[u8]; 4] = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << >> >>",
        b"[",
    ];
    let mut bytes = b"%PDF-1.3\n".to_vec();
    let mut offsets = [0usize; 5];
    for (index, body) in objects.iter().enumerate() {
        let object_number = index + 1;
        offsets[object_number] = bytes.len();
        bytes.extend_from_slice(format!("{object_number} 0 obj\n").as_bytes());
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = bytes.len();
    bytes.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in offsets.iter().skip(1) {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(b"trailer\n<< /Root 1 0 R /Size 5 >>\nstartxref\n");
    bytes.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    bytes
}

/// qpdf keeps warning-to-null recovery for a page-closure object whose xref
/// row is live but whose body fails parsing. The linearization writer then
/// emits the null-resolved object and completes with warnings.
#[test]
fn linearize_malformed_live_page_contents_matches_qpdf_recovery() {
    if !qpdf_available() {
        if std::env::var_os("CI").is_some() {
            panic!("{EXPECTED_QPDF_VERSION} is required for linearization recovery parity");
        }
        eprintln!("skipping malformed-object linearization parity: qpdf 11.9.0 is unavailable");
        return;
    }

    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("malformed-live-content.pdf");
    let qpdf_output = directory.path().join("qpdf-linearized.pdf");
    let flpdf_output = directory.path().join("flpdf-linearized.pdf");
    std::fs::write(&input, malformed_live_page_contents_pdf()).expect("write synthetic input");

    let qpdf = StdCommand::new("qpdf")
        .args(["--linearize", "--static-id"])
        .arg(&input)
        .arg(&qpdf_output)
        .output()
        .expect("run qpdf 11.9.0 linearization");
    let flpdf = Command::cargo_bin("flpdf")
        .expect("flpdf binary")
        .env("FLPDF_PROGNAME", "qpdf")
        .args(["--linearize", "--static-id"])
        .arg(&input)
        .arg(&flpdf_output)
        .output()
        .expect("run flpdf linearization");

    assert_eq!(
        qpdf.status.code(),
        Some(3),
        "qpdf must report its parser warnings"
    );
    assert_eq!(
        flpdf.status.code(),
        qpdf.status.code(),
        "warning exit status"
    );
    assert_eq!(flpdf.stdout, qpdf.stdout, "stdout");
    // qpdf 12.4.3 (which the parser follows) returns an uninitialized object
    // after "too many errors" and never looks for `endobj`, so its stderr is
    // qpdf 11.9.0's without the trailing "expected endobj" warning.
    let qpdf_12_stderr: Vec<u8> = String::from_utf8_lossy(&qpdf.stderr)
        .split_inclusive('\n')
        .filter(|line| !line.contains("): expected endobj"))
        .collect::<String>()
        .into_bytes();
    assert_eq!(flpdf.stderr, qpdf_12_stderr, "ordered parser warnings");

    let qpdf_bytes = std::fs::read(&qpdf_output).expect("qpdf must write despite warnings");
    let flpdf_bytes = std::fs::read(&flpdf_output).expect("flpdf must write despite warnings");
    assert!(
        qpdf_bytes == flpdf_bytes,
        "warning-to-null linearized outputs must match (flpdf {} bytes, qpdf {} bytes)",
        flpdf_bytes.len(),
        qpdf_bytes.len()
    );

    let check = StdCommand::new("qpdf")
        .arg("--check")
        .arg(&qpdf_output)
        .output()
        .expect("check qpdf linearized output");
    assert!(
        check.status.success(),
        "qpdf output must remain readable: {}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[test]
fn cli_linearize_normalize_content_is_byte_identical_to_qpdf() {
    for stem in [
        "one-page",
        "multi-contents-one-page",
        "shared-stream-objstm",
        "direct-leaf-kid",
    ] {
        assert_linearize_normalize_content_byte_identical(stem);
    }
}

// ── Plain full rewrite + static-id (no linearize) ─────────────────────────────
//
// These cover the plain full-rewrite path, which matches qpdf's framing by
// leaving `--newline-before-endstream` off, exactly as qpdf's own default does.
// The linearize tests above force `Never` internally regardless of the CLI
// default, so only these rows would regress if the CLI default were flipped on.

fn assert_full_rewrite_static_id_byte_identical(stem: &str) {
    let actual = run_cli_full_rewrite_static_id(stem);
    let expected = golden(stem, "static-id");
    if actual == expected {
        return;
    }
    let common = actual.len().min(expected.len());
    let off = (0..common)
        .find(|&i| actual[i] != expected[i])
        .unwrap_or(common);
    let lo = off.saturating_sub(24);
    panic!(
        "{stem} (static-id via full-rewrite): CLI output diverged from qpdf golden \
         (flpdf={} bytes, golden={} bytes, first diff at byte {off})\n\
         flpdf : {:?}\ngolden: {:?}",
        actual.len(),
        expected.len(),
        String::from_utf8_lossy(&actual[lo..(off + 24).min(actual.len())]),
        String::from_utf8_lossy(&expected[lo..(off + 24).min(expected.len())]),
    );
}

#[test]
fn cli_one_page_full_rewrite_static_id_byte_identical() {
    assert_full_rewrite_static_id_byte_identical("one-page");
}

#[test]
fn cli_two_page_full_rewrite_static_id_byte_identical() {
    assert_full_rewrite_static_id_byte_identical("two-page");
}

#[test]
fn cli_three_page_full_rewrite_static_id_byte_identical() {
    assert_full_rewrite_static_id_byte_identical("three-page");
}

// ── QDF coalesce-contents: conditional separator between stream segments ────
//
// multi-contents-one-page.pdf has a non-final content stream whose decoded
// bytes already end in LF. qpdf's pipeContentStreams leaves that LF in place
// and does not add a second one before the next stream.

fn assert_coalesce_qdf_byte_identical(stem: &str) {
    let actual = run_cli_coalesce_qdf_static_id(stem);
    let expected = golden(stem, "coalesce-qdf");
    if actual == expected {
        return;
    }
    let common = actual.len().min(expected.len());
    let off = (0..common)
        .find(|&i| actual[i] != expected[i])
        .unwrap_or(common);
    let lo = off.saturating_sub(24);
    panic!(
        "{stem} (coalesce-qdf): CLI output diverged from qpdf golden \
         (flpdf={} bytes, golden={} bytes, first diff at byte {off})\n\
         flpdf : {:?}\ngolden: {:?}",
        actual.len(),
        expected.len(),
        String::from_utf8_lossy(&actual[lo..(off + 24).min(actual.len())]),
        String::from_utf8_lossy(&expected[lo..(off + 24).min(expected.len())]),
    );
}

#[test]
fn cli_multi_contents_coalesce_qdf_byte_identical() {
    assert_coalesce_qdf_byte_identical("multi-contents-one-page");
}

// ── Linearized content normalization with bad tokens ─────────────────────────
//
// qpdf normalizes page content only at write time, so the linearized writer's
// two passes each report the bad-token warnings (`QPDFJob.cc:2862`,
// `QPDFWriter.cc:1277-1284`). The output bytes and the full stderr must match.

fn bad_token_pdf() -> Vec<u8> {
    let content: &[u8] = b"BT /F1 12 Tf 72 720 Td (x) Tj ET\n<0g";
    let mut pdf = b"%PDF-1.3\n".to_vec();
    let mut offsets = Vec::new();
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>"
            .to_vec(),
        [
            format!("<< /Length {} >>\nstream\n", content.len()).as_bytes(),
            content,
            b"\nendstream",
        ]
        .concat(),
    ];
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer << /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn cli_linearize_normalize_content_bad_tokens_matches_qpdf_warnings_and_bytes() {
    if !qpdf_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.pdf");
    std::fs::write(&input, bad_token_pdf()).unwrap();
    let qpdf_out = dir.path().join("qpdf.pdf");
    let flpdf_out = dir.path().join("flpdf.pdf");
    let args = ["--static-id", "--linearize", "--normalize-content=y"];

    let qpdf = StdCommand::new("qpdf")
        .args(args)
        .arg(&input)
        .arg(&qpdf_out)
        .output()
        .expect("spawn qpdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .args(args)
        .arg(&input)
        .arg(&flpdf_out)
        .output()
        .expect("spawn flpdf");

    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(
        String::from_utf8_lossy(&flpdf.stderr),
        String::from_utf8_lossy(&qpdf.stderr)
    );
    assert!(
        String::from_utf8_lossy(&qpdf.stderr)
            .matches("content normalization encountered bad tokens")
            .count()
            >= 2,
        "the oracle reports once per linearization pass"
    );
    #[cfg(feature = "qpdf-zlib-compat")]
    assert_eq!(
        std::fs::read(&flpdf_out).unwrap(),
        std::fs::read(&qpdf_out).unwrap()
    );
}
