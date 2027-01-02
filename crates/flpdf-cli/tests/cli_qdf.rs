//! `--qdf` flag and `qdf-fix` subcommand integration tests.
//!
//! Pins the CLI wiring for QDF:
//!  - `flpdf --qdf` produces canonical QDF (uncompressed, normalized,
//!    `%QDF-1.0`, `%% Original object ID:`, and indirect `/Length H 0 R` with
//!    a holder object; classic inputs with default/disable mode use a classic
//!    xref table, while explicit preserve/generate can emit ObjStm + XRef.
//!  - Top-level `flpdf --qdf` behaves identically to `--qdf`.
//!  - The `qdf` subcommand is a byte-for-byte alias of `--qdf`
//!    (modulo the random trailer `/ID`, which neither path makes
//!    deterministic — see the `/ID`-line normalization in the alias test).
//!  - `qdf-fix` repairs a hand-edited stream's `/Length` holder.
//!  - `--qdf` forwards the explicit `--object-streams` mode without a
//!    compatibility diagnostic; `--qdf` + `--linearize` is accepted and the
//!    linearized writer drops QDF mode like qpdf.
//!
//! qpdf is used only as an external `--check` oracle and follows the same
//! skip policy as `cli_object_streams_qpdf_parity.rs`: hard-fail on CI,
//! soft-skip locally.

use assert_cmd::Command;
use predicates::prelude::*;
use std::io::Write;
use std::process::{Command as ShellCommand, Output};

// ---------------------------------------------------------------------------
// qpdf availability guard (same policy as cli_object_streams_qpdf_parity.rs)
// ---------------------------------------------------------------------------

fn qpdf_available() -> bool {
    ShellCommand::new("qpdf")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Returns `true` when the caller should return early (qpdf missing and skip
/// allowed). Panics on CI where qpdf is a hard dependency.
#[must_use]
fn skip_if_qpdf_missing() -> bool {
    if qpdf_available() {
        return false;
    }
    let on_ci = std::env::var_os("CI").is_some();
    if on_ci {
        panic!(
            "qpdf is required for cli_qdf tests on CI; install qpdf \
             in the workflow before running this test suite"
        );
    }
    eprintln!(
        "skipping: qpdf not available (target_os={}, CI={})",
        std::env::consts::OS,
        on_ci
    );
    true
}

/// `qpdf --check <path>` exit status.
fn qpdf_check(path: &std::path::Path) -> std::process::ExitStatus {
    ShellCommand::new("qpdf")
        .args(["--check", path.to_str().unwrap()])
        .status()
        .expect("failed to spawn qpdf")
}

fn run_qdf_qpdf(extra: &[&str], input: &std::path::Path, output: &std::path::Path) -> Output {
    ShellCommand::new("qpdf")
        .args(extra)
        .args(["--qdf", input.to_str().unwrap(), output.to_str().unwrap()])
        .output()
        .expect("qpdf should spawn")
}

fn run_qdf_flpdf(extra: &[&str], input: &std::path::Path, output: &std::path::Path) -> Output {
    let mut command = Command::cargo_bin("flpdf").expect("flpdf binary should build");
    command
        .env("FLPDF_PROGNAME", "qpdf")
        .arg("qdf")
        .args(extra)
        .args([input.to_str().unwrap(), output.to_str().unwrap()]);
    command.output().expect("flpdf should spawn")
}

fn normalize_qdf_diagnostic(bytes: &[u8], output: &std::path::Path) -> Vec<u8> {
    let output = output.to_string_lossy().as_bytes().to_vec();
    let mut normalized = Vec::with_capacity(bytes.len());
    let mut remaining = bytes;
    while let Some(position) = remaining
        .windows(output.len())
        .position(|window| window == output.as_slice())
    {
        normalized.extend_from_slice(&remaining[..position]);
        normalized.extend_from_slice(b"<output>");
        remaining = &remaining[position + output.len()..];
    }
    normalized.extend_from_slice(remaining);
    normalized
}

// ---------------------------------------------------------------------------
// Fixture: a minimal single-page PDF with one content stream (so the QDF
// indirect `/Length H 0 R` holder is exercised).
// ---------------------------------------------------------------------------

fn fixture_with_stream() -> tempfile::NamedTempFile {
    let mut fixture = tempfile::NamedTempFile::new().unwrap();

    let objects: Vec<Vec<u8>> = vec![
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        // `/Resources` is a required (inheritable) Page attribute; qpdf 12.x
        // warns and bumps `qpdf --check` to exit 3 without it (qpdf 11.x was
        // silent), so the empty (but valid) resources dict is spelled out.
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Length 9 >>\nstream\nHello PDF\nendstream\nendobj\n".to_vec(),
    ];

    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len() + 1);
    for object in &objects {
        offsets.push(bytes.len() as u32);
        bytes.extend_from_slice(object);
    }

    let start_xref = bytes.len();
    bytes.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    bytes.extend_from_slice(format!("{:010} 65535 f\n", 0).as_bytes());
    for &offset in &offsets {
        bytes.extend_from_slice(format!("{:010} 00000 n \n", offset).as_bytes());
    }
    bytes.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            start_xref
        )
        .as_bytes(),
    );

    fixture.as_file_mut().write_all(&bytes).unwrap();
    fixture
}

/// Assert the bytes look like canonical QDF.
fn assert_canonical_qdf(rendered: &[u8]) {
    let contains = |needle: &[u8]| rendered.windows(needle.len()).any(|w| w == needle);

    assert!(contains(b"%QDF-1.0"), "expected %QDF-1.0 header marker");
    assert!(
        contains(b"%% Original object ID:"),
        "expected %% Original object ID: comments"
    );
    assert!(
        contains(b"\nxref\n"),
        "expected a classic `xref` table keyword"
    );
    assert!(!contains(b"/Type /XRef"), "QDF must not use an xref stream");
    assert!(
        !contains(b"/Type /ObjStm"),
        "QDF must not use object streams"
    );
    // Indirect stream length: `/Length H 0 R` (not an inline integer).
    let has_indirect_length = rendered
        .windows(b"/Length ".len())
        .enumerate()
        .filter(|(_, w)| *w == b"/Length ")
        .any(|(i, _)| {
            let tail = &rendered[i + b"/Length ".len()..];
            // first non-digit run then ` 0 R`
            let mut j = 0;
            while j < tail.len() && tail[j].is_ascii_digit() {
                j += 1;
            }
            j > 0 && tail[j..].starts_with(b" 0 R")
        });
    assert!(
        has_indirect_length,
        "expected an indirect `/Length H 0 R` stream length"
    );
}

/// Strip the line containing the trailer `/ID [...]` so two QDF outputs that
/// differ only by the per-process random `/ID` compare equal. The `qdf`
/// subcommand keeps its back-compat arg set (no `--static-id`), so raw-byte
/// identity is not achievable by flag alignment.
fn strip_id_line(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        if line.windows(4).any(|w| w == b"/ID ") {
            continue;
        }
        out.extend_from_slice(line);
    }
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn rewrite_qdf_produces_canonical_qdf() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            input.path().to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let rendered = std::fs::read(&output).unwrap();
    assert_canonical_qdf(&rendered);

    if skip_if_qpdf_missing() {
        return;
    }
    assert!(
        qpdf_check(&output).success(),
        "qpdf --check should pass on rewrite --qdf output"
    );
}

#[test]
fn top_level_qdf_matches_rewrite_qdf() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let rewrite_out = temp.path().join("rewrite.pdf");
    let toplevel_out = temp.path().join("toplevel.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            input.path().to_str().unwrap(),
            rewrite_out.to_str().unwrap(),
        ])
        .assert()
        .success();

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            input.path().to_str().unwrap(),
            toplevel_out.to_str().unwrap(),
        ])
        .assert()
        .success();

    let a = strip_id_line(&std::fs::read(&rewrite_out).unwrap());
    let b = strip_id_line(&std::fs::read(&toplevel_out).unwrap());
    assert_eq!(
        a, b,
        "top-level --qdf must be identical to `--qdf` (modulo /ID)"
    );
    assert_canonical_qdf(&std::fs::read(&toplevel_out).unwrap());
}

#[test]
fn qdf_subcommand_is_alias_of_rewrite_qdf() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let rewrite_out = temp.path().join("rewrite.pdf");
    let subcmd_out = temp.path().join("sub.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            input.path().to_str().unwrap(),
            rewrite_out.to_str().unwrap(),
        ])
        .assert()
        .success();

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "qdf",
            input.path().to_str().unwrap(),
            subcmd_out.to_str().unwrap(),
        ])
        .assert()
        .success();

    let a = strip_id_line(&std::fs::read(&rewrite_out).unwrap());
    let b = strip_id_line(&std::fs::read(&subcmd_out).unwrap());
    assert_eq!(
        a, b,
        "`qdf` subcommand must be a byte-for-byte alias of `--qdf` \
         (modulo the per-process random trailer /ID)"
    );
}

#[test]
fn qdf_subcommand_uses_the_canonical_job_writer_route() {
    let source = include_str!("../src/main.rs");
    let start = source
        .find("fn run_qdf(")
        .expect("qdf subcommand route should remain named");
    let body = source[start..]
        .split_once("\nfn run_qdf_fix")
        .expect("qdf-fix should follow the qdf route")
        .0;

    assert!(
        body.contains("job.run()"),
        "qdf must enter the canonical QPDFJob run lifecycle"
    );
    assert!(
        !body.contains("write_with_pdf_writer("),
        "qdf must not retain a direct PdfWriter consumer"
    );
}

#[test]
fn qdf_subcommand_matches_qpdf_process_contracts() {
    if skip_if_qpdf_missing() {
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let clean = fixture_with_stream();
    let repaired = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/test_driver/repairable_input.pdf");
    let encrypted = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/encrypted/v5-aes-256-r6.pdf");
    let unreferenced = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/unref-resources-one-page.pdf");
    let cases: [(&str, &[&str], &[&str], &std::path::Path); 4] = [
        ("clean", &[], &[], clean.path()),
        // qpdf repairs by default; flpdf exposes the explicit --repair flag.
        ("repaired", &[], &["--repair"], repaired.as_path()),
        (
            "encrypted",
            &["--password=user-v5-r6"],
            &["--password=user-v5-r6"],
            encrypted.as_path(),
        ),
        (
            "preserve-unreferenced",
            &["--preserve-unreferenced"],
            &["--preserve-unreferenced"],
            unreferenced.as_path(),
        ),
    ];

    for (name, qpdf_extra, flpdf_extra, input) in cases {
        let qpdf_output = temp.path().join(format!("qpdf-{name}.pdf"));
        let flpdf_output = temp.path().join(format!("flpdf-{name}.pdf"));
        let qpdf = run_qdf_qpdf(qpdf_extra, input, &qpdf_output);
        let flpdf = run_qdf_flpdf(flpdf_extra, input, &flpdf_output);

        assert_eq!(flpdf.status.code(), qpdf.status.code(), "qdf {name} status");
        assert_eq!(flpdf.stdout, qpdf.stdout, "qdf {name} stdout");
        assert_eq!(
            normalize_qdf_diagnostic(&flpdf.stderr, &flpdf_output),
            normalize_qdf_diagnostic(&qpdf.stderr, &qpdf_output),
            "qdf {name} stderr"
        );
        assert!(
            matches!(qpdf.status.code(), Some(0) | Some(3)),
            "qpdf qdf {name} should succeed or report repair warnings"
        );
        assert!(
            matches!(flpdf.status.code(), Some(0) | Some(3)),
            "flpdf qdf {name} should succeed or report repair warnings"
        );
        assert_eq!(
            strip_id_line(&std::fs::read(&flpdf_output).unwrap()),
            strip_id_line(&std::fs::read(&qpdf_output).unwrap()),
            "qdf {name} output"
        );
    }

    let missing = temp.path().join("missing-directory");
    let qpdf_output = missing.join("qpdf.pdf");
    let flpdf_output = missing.join("flpdf.pdf");
    let qpdf = run_qdf_qpdf(&[], clean.path(), &qpdf_output);
    let flpdf = run_qdf_flpdf(&[], clean.path(), &flpdf_output);
    assert_eq!(
        flpdf.status.code(),
        qpdf.status.code(),
        "qdf output-open status"
    );
    assert_eq!(flpdf.stdout, qpdf.stdout, "qdf output-open stdout");
    assert_eq!(
        normalize_qdf_diagnostic(&flpdf.stderr, &flpdf_output),
        normalize_qdf_diagnostic(&qpdf.stderr, &qpdf_output),
        "qdf output-open stderr"
    );
}

#[test]
fn qdf_reentrant_signature_matches_qpdf_expected_endobj_warning() {
    if skip_if_qpdf_missing() {
        return;
    }

    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/encrypted-indirect-type-signature.pdf");
    let temp = tempfile::tempdir().unwrap();
    let qpdf_output = temp.path().join("qpdf.pdf");
    let flpdf_output = temp.path().join("flpdf.pdf");
    let qpdf = run_qdf_qpdf(&[], &fixture, &qpdf_output);
    let flpdf = run_qdf_flpdf(&[], &fixture, &flpdf_output);

    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(
        normalize_qdf_diagnostic(&flpdf.stderr, &flpdf_output),
        normalize_qdf_diagnostic(&qpdf.stderr, &qpdf_output),
        "re-entrant parsing must still reach qpdf's trailing endobj check"
    );
}

#[test]
fn qdf_fix_repairs_hand_edited_stream_length() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let qdf_out = temp.path().join("qdf.pdf");
    let edited = temp.path().join("edited.pdf");
    let fixed = temp.path().join("fixed.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            input.path().to_str().unwrap(),
            qdf_out.to_str().unwrap(),
        ])
        .assert()
        .success();

    // Hand-edit the stream payload: grow "Hello PDF" -> "Hello PDF EDITED!!!"
    // The QDF indirect /Length holder still says the old length until fixed.
    // QDF form always inserts a newline before `endstream` (qpdf --qdf
    // parity), regardless of the caller's `newline_before_endstream` setting,
    // so `endstream` sits on its own line.
    let original = std::fs::read(&qdf_out).unwrap();
    let edited_bytes = {
        let from = b"stream\nHello PDF\nendstream".as_slice();
        let to = b"stream\nHello PDF EDITED!!!\nendstream".as_slice();
        let pos = original
            .windows(from.len())
            .position(|w| w == from)
            .expect("stream payload present in QDF output");
        let mut v = original[..pos].to_vec();
        v.extend_from_slice(to);
        v.extend_from_slice(&original[pos + from.len()..]);
        v
    };
    std::fs::write(&edited, &edited_bytes).unwrap();

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["qdf-fix", edited.to_str().unwrap(), fixed.to_str().unwrap()])
        .assert()
        .success();

    if skip_if_qpdf_missing() {
        return;
    }
    // The hand-edited (unfixed) file has a stale /Length and fails qpdf;
    // after qdf-fix the indirect length holder is corrected and it passes.
    // NOTE: qpdf emits "WARNING ... expected endstream / recovered stream
    // length" lines on the *pre-fix* (intentionally corrupt) file. Those
    // warnings are expected here and are not a test failure.
    assert!(
        !qpdf_check(&edited).success(),
        "the hand-edited (unfixed) QDF should fail qpdf --check"
    );
    assert!(
        qpdf_check(&fixed).success(),
        "qdf-fix output should pass qpdf --check"
    );
}

#[test]
fn qdf_object_streams_generate_matches_qpdf() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--object-streams=generate",
            input.path().to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    let rendered = std::fs::read(&output).unwrap();
    assert!(
        rendered
            .windows(b"/Type /ObjStm".len())
            .any(|w| w == b"/Type /ObjStm"),
        "QDF + --object-streams=generate must emit ObjStm"
    );
    assert!(
        rendered
            .windows(b"/Type /XRef".len())
            .any(|w| w == b"/Type /XRef"),
        "QDF + --object-streams=generate must emit an xref stream"
    );
    assert!(!rendered
        .windows(b"\nxref\n".len())
        .any(|w| w == b"\nxref\n"));
}

#[test]
fn qdf_generate_preserves_nonzero_original_generation_marker() {
    if skip_if_qpdf_missing() {
        return;
    }
    let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/null-visible-stale-generation.pdf");
    let temp = tempfile::tempdir().unwrap();
    let qpdf_output = temp.path().join("qpdf.pdf");
    let flpdf_output = temp.path().join("flpdf.pdf");

    let qpdf = ShellCommand::new("qpdf")
        .args([
            "--qdf",
            "--object-streams=generate",
            "--static-id",
            input.to_str().unwrap(),
            qpdf_output.to_str().unwrap(),
        ])
        .status()
        .expect("failed to spawn qpdf");
    assert!(qpdf.success(), "qpdf QDF generation failed");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--object-streams=generate",
            "--static-id",
            input.to_str().unwrap(),
            flpdf_output.to_str().unwrap(),
        ])
        .assert()
        .success();

    assert_eq!(
        std::fs::read(&flpdf_output).unwrap(),
        std::fs::read(&qpdf_output).unwrap(),
        "QDF Generate must preserve non-zero original object generations"
    );
}

#[test]
fn qdf_object_streams_generate_matches_qpdf_at_the_batch_cap_boundary() {
    if skip_if_qpdf_missing() {
        return;
    }

    let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/objstm-lin-cap-boundary-199-bearing.pdf");
    let temp = tempfile::tempdir().unwrap();
    let qpdf_output = temp.path().join("qpdf.pdf");
    let flpdf_output = temp.path().join("flpdf.pdf");

    let qpdf_status = ShellCommand::new("qpdf")
        .args([
            "--qdf",
            "--object-streams=generate",
            "--static-id",
            input.to_str().unwrap(),
            qpdf_output.to_str().unwrap(),
        ])
        .status()
        .expect("failed to spawn qpdf");
    assert!(qpdf_status.success(), "qpdf QDF generation failed");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--object-streams=generate",
            "--static-id",
            input.to_str().unwrap(),
            flpdf_output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let check = ShellCommand::new("qpdf")
        .args(["--check", flpdf_output.to_str().unwrap()])
        .output()
        .expect("failed to spawn qpdf --check");
    assert!(
        check.status.success(),
        "QDF ObjStm output must pass qpdf --check:\n{}",
        String::from_utf8_lossy(&check.stdout)
    );

    assert_eq!(
        std::fs::read(&flpdf_output).unwrap(),
        std::fs::read(&qpdf_output).unwrap(),
        "QDF ObjStm output must match qpdf at the 100-member split boundary"
    );
}

#[test]
fn qdf_object_streams_preserve_matches_qpdf_at_the_batch_cap_boundary() {
    if skip_if_qpdf_missing() {
        return;
    }

    let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/objstm-lin-cap-boundary-199-bearing.pdf");
    let temp = tempfile::tempdir().unwrap();
    let qpdf_output = temp.path().join("qpdf.pdf");
    let flpdf_output = temp.path().join("flpdf.pdf");

    let qpdf_status = ShellCommand::new("qpdf")
        .args([
            "--qdf",
            "--object-streams=preserve",
            "--static-id",
            input.to_str().unwrap(),
            qpdf_output.to_str().unwrap(),
        ])
        .status()
        .expect("failed to spawn qpdf");
    assert!(qpdf_status.success(), "qpdf QDF preservation failed");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--object-streams=preserve",
            "--static-id",
            input.to_str().unwrap(),
            flpdf_output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let check = ShellCommand::new("qpdf")
        .args(["--check", flpdf_output.to_str().unwrap()])
        .output()
        .expect("failed to spawn qpdf --check");
    assert!(
        check.status.success(),
        "QDF Preserve output must pass qpdf --check:\n{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );

    assert_eq!(
        std::fs::read(&flpdf_output).unwrap(),
        std::fs::read(&qpdf_output).unwrap(),
        "QDF Preserve output must match qpdf at the 100-member split boundary"
    );
}

#[test]
fn qdf_object_streams_preserve_keeps_a_source_container_over_100_members() {
    if skip_if_qpdf_missing() {
        return;
    }

    let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/null-visible-preserve-over-100.pdf");
    let temp = tempfile::tempdir().unwrap();
    let qpdf_output = temp.path().join("qpdf.pdf");
    let flpdf_output = temp.path().join("flpdf.pdf");

    let qpdf_status = ShellCommand::new("qpdf")
        .args([
            "--qdf",
            "--object-streams=preserve",
            "--static-id",
            input.to_str().unwrap(),
            qpdf_output.to_str().unwrap(),
        ])
        .status()
        .expect("failed to spawn qpdf");
    assert!(qpdf_status.success(), "qpdf QDF preservation failed");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--object-streams=preserve",
            "--static-id",
            input.to_str().unwrap(),
            flpdf_output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let check = ShellCommand::new("qpdf")
        .args(["--check", flpdf_output.to_str().unwrap()])
        .output()
        .expect("failed to spawn qpdf --check");
    assert!(
        check.status.success(),
        "QDF Preserve output must pass qpdf --check:\n{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );

    assert_eq!(
        std::fs::read(&flpdf_output).unwrap(),
        std::fs::read(&qpdf_output).unwrap(),
        "QDF Preserve must retain a source ObjStm with more than 100 members"
    );
}

#[test]
fn qdf_object_streams_disable_matches_qpdf() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--object-streams=disable",
            input.path().to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    let rendered = std::fs::read(&output).unwrap();
    assert!(!rendered
        .windows(b"/Type /ObjStm".len())
        .any(|w| w == b"/Type /ObjStm"));
    assert!(!rendered
        .windows(b"/Type /XRef".len())
        .any(|w| w == b"/Type /XRef"));
}

/// qpdf 12.4.4 ignores `--linearize` once `--qdf` is set
/// (`Writer::Config::linearize`, `QPDFWriter.cc:807-816`), so the output is a
/// plain QDF file.
#[test]
fn qdf_then_linearize_writes_qdf_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let qpdf_output = temp.path().join("qpdf.pdf");
    let flpdf_output = temp.path().join("flpdf.pdf");

    let qpdf = ShellCommand::new("qpdf")
        .args(["--static-id", "--qdf", "--linearize"])
        .arg(input.path())
        .arg(&qpdf_output)
        .output()
        .expect("failed to spawn qpdf");
    assert!(qpdf.status.success(), "qpdf --qdf --linearize failed");

    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--static-id",
            "--qdf",
            "--linearize",
            input.path().to_str().unwrap(),
            flpdf_output.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        flpdf.status.success(),
        "flpdf --qdf --linearize failed: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(flpdf.stderr, qpdf.stderr);
    let rendered = std::fs::read(&flpdf_output).unwrap();
    assert!(rendered.starts_with(b"%PDF-"));
    assert!(rendered
        .windows(b"%QDF-1.0".len())
        .any(|window| window == b"%QDF-1.0"));
    assert!(!rendered
        .windows(b"/Linearized".len())
        .any(|window| window == b"/Linearized"));
    assert_eq!(rendered, std::fs::read(&qpdf_output).unwrap());
}

/// With `--linearize` first, qpdf 12.4.4 keeps QDF's indirect stream lengths
/// for the linearized writer, which then stops at its part-6 object count
/// check (`QPDFWriter.cc:2878-2881`).
#[test]
fn linearize_then_qdf_fails_after_part_6_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");
    let args = [
        "--static-id",
        "--linearize",
        "--qdf",
        input.path().to_str().unwrap(),
        output.to_str().unwrap(),
    ];
    let qpdf = ShellCommand::new("qpdf")
        .args(args)
        .output()
        .expect("failed to spawn qpdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(qpdf.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&qpdf.stderr).replace("\r\n", "\n"),
        "qpdf: error encountered after writing part 6 of linearized data\n"
    );
    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(
        String::from_utf8_lossy(&flpdf.stderr),
        String::from_utf8_lossy(&qpdf.stderr)
    );
}

fn pdf_from_objects(objects: &[&[u8]]) -> tempfile::NamedTempFile {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for object in objects {
        offsets.push(bytes.len());
        bytes.extend_from_slice(object);
    }
    let start_xref = bytes.len();
    bytes.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start_xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    let mut fixture = tempfile::NamedTempFile::new().unwrap();
    fixture.write_all(&bytes).unwrap();
    fixture
}

const EMPTY_PAGE_CATALOG: &[u8] = b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n";
const ONE_PAGE_TREE: &[u8] = b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n";
const PAGE_WITHOUT_CONTENTS: &[u8] =
    b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << >> >>\nendobj\n";

/// `/OpenAction` points at a stream: part 4 holds it, so qpdf stops there.
fn open_action_stream_fixture() -> tempfile::NamedTempFile {
    pdf_from_objects(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /OpenAction 4 0 R >>\nendobj\n",
        ONE_PAGE_TREE,
        PAGE_WITHOUT_CONTENTS,
        b"4 0 obj\n<< /Length 4 >>\nstream\nq Q\nendstream\nendobj\n",
    ])
}

/// Only the second page has contents: the first stream is in part 9.
fn later_page_stream_fixture() -> tempfile::NamedTempFile {
    pdf_from_objects(&[
        EMPTY_PAGE_CATALOG,
        b"2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n",
        PAGE_WITHOUT_CONTENTS,
        b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << >> /Contents 5 0 R >>\nendobj\n",
        b"5 0 obj\n<< /Length 4 >>\nstream\nq Q\nendstream\nendobj\n",
    ])
}

fn run_linearize_then_qdf(extra: &[&str], input: &std::path::Path) -> (Output, Output) {
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");
    let mut args = vec!["--static-id"];
    args.extend_from_slice(extra);
    args.extend([
        "--linearize",
        "--qdf",
        input.to_str().unwrap(),
        output.to_str().unwrap(),
    ]);
    let qpdf = ShellCommand::new("qpdf")
        .args(&args)
        .output()
        .expect("failed to spawn qpdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .args(&args)
        .output()
        .unwrap();
    (qpdf, flpdf)
}

fn assert_linearize_then_qdf_fails_after(part: u32, extra: &[&str], input: &std::path::Path) {
    let (qpdf, flpdf) = run_linearize_then_qdf(extra, input);
    assert_eq!(qpdf.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&qpdf.stderr).replace("\r\n", "\n"),
        format!("qpdf: error encountered after writing part {part} of linearized data\n")
    );
    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(
        String::from_utf8_lossy(&flpdf.stderr),
        String::from_utf8_lossy(&qpdf.stderr)
    );
}

#[test]
fn linearize_then_qdf_fails_after_part_4_for_an_open_action_stream_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }
    let input = open_action_stream_fixture();
    assert_linearize_then_qdf_fails_after(4, &[], input.path());
}

#[test]
fn linearize_then_qdf_fails_after_part_9_for_a_later_page_stream_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }
    let input = later_page_stream_fixture();
    assert_linearize_then_qdf_fails_after(9, &[], input.path());
}

/// Objects inside object streams and the source containers themselves are not
/// written as separate streams, so they do not end a part early.
#[test]
fn linearize_then_qdf_skips_object_stream_members_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }
    let plain = later_page_stream_fixture();
    let temp = tempfile::tempdir().unwrap();
    let objstm = temp.path().join("objstm.pdf");
    let generated = ShellCommand::new("qpdf")
        .args(["--object-streams=generate"])
        .arg(plain.path())
        .arg(&objstm)
        .output()
        .expect("failed to spawn qpdf");
    assert!(generated.status.success(), "{generated:?}");
    for mode in ["--object-streams=preserve", "--object-streams=generate"] {
        assert_linearize_then_qdf_fails_after(9, &[mode], &objstm);
    }
}

/// With no stream anywhere, qpdf writes a linearized file in QDF form. flpdf
/// writes its ordinary linearized output there (a recorded deviation), so
/// only the outcome is compared.
#[test]
fn linearize_then_qdf_without_streams_succeeds_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }
    let input = pdf_from_objects(&[EMPTY_PAGE_CATALOG, ONE_PAGE_TREE, PAGE_WITHOUT_CONTENTS]);
    let (qpdf, flpdf) = run_linearize_then_qdf(&[], input.path());
    assert_eq!(qpdf.status.code(), Some(0), "{qpdf:?}");
    assert_eq!(flpdf.status.code(), Some(0), "{flpdf:?}");
    assert!(flpdf.stderr.is_empty(), "{flpdf:?}");
}

/// A job-JSON `linearize` after `--qdf` on the command line is ignored the
/// same way `--qdf --linearize` is, since both reach `Config::linearize`.
#[test]
fn qdf_then_job_json_linearize_writes_qdf_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }
    let input = later_page_stream_fixture();
    let temp = tempfile::tempdir().unwrap();
    let job = temp.path().join("linearize.json");
    std::fs::write(&job, br#"{"linearize":""}"#).unwrap();
    let job_arg = format!("--job-json-file={}", job.display());
    let qpdf_out = temp.path().join("qpdf.pdf");
    let flpdf_out = temp.path().join("flpdf.pdf");
    let qpdf = ShellCommand::new("qpdf")
        .args(["--static-id", "--qdf", &job_arg])
        .arg(input.path())
        .arg(&qpdf_out)
        .output()
        .expect("failed to spawn qpdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .args(["--static-id", "--qdf", &job_arg])
        .arg(input.path())
        .arg(&flpdf_out)
        .output()
        .unwrap();
    assert_eq!(qpdf.status.code(), Some(0), "{qpdf:?}");
    assert_eq!(flpdf.status.code(), Some(0), "{flpdf:?}");
    let qpdf_bytes = std::fs::read(&qpdf_out).unwrap();
    assert!(qpdf_bytes.windows(8).any(|w| w == b"%QDF-1.0"));
    assert_eq!(std::fs::read(&flpdf_out).unwrap(), qpdf_bytes);
}

/// qpdf applies QDF at the final writer even when a page operation is present.
/// The top-level alias must therefore preserve the QDF contract after page
/// selection instead of rejecting or silently dropping it.
#[test]
fn qdf_page_ops_is_applied_top_level() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--rotate=+90",
            input.path().to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .assert()
        .success();

    assert_canonical_qdf(&std::fs::read(output).unwrap());
}

/// qpdf's `setWriterOptions` is applied to every split chunk, not only to the
/// intermediate document. The writer configuration must reach every split
/// chunk; otherwise the intermediate is QDF but
/// the final chunk is emitted by a default non-QDF writer.
#[test]
fn qdf_split_pages_applies_qdf_to_every_chunk() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--split-pages=1",
            input.path().to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let chunk = temp.path().join("out-1.pdf");
    assert!(chunk.exists(), "split operation must write the first chunk");
    let rendered = std::fs::read(&chunk).unwrap();
    assert_canonical_qdf(&rendered);
    if !skip_if_qpdf_missing() {
        assert!(
            qpdf_check(&chunk).success(),
            "qpdf must accept every QDF split chunk"
        );
    }

    let top_level_temp = tempfile::tempdir().unwrap();
    let top_level_output = top_level_temp.path().join("out.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--qdf",
            "--split-pages=1",
            input.path().to_str().unwrap(),
            top_level_output.to_str().unwrap(),
        ])
        .assert()
        .success();
    assert_canonical_qdf(&std::fs::read(top_level_temp.path().join("out-1.pdf")).unwrap());
}

#[test]
fn qdf_split_pages_preserves_foreign_original_object_ids() {
    if skip_if_qpdf_missing() {
        return;
    }

    let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/three-page.pdf");
    let temp = tempfile::tempdir().unwrap();
    let qpdf_output = temp.path().join("qpdf.pdf");
    let flpdf_output = temp.path().join("flpdf.pdf");

    let qpdf = ShellCommand::new("qpdf")
        .args(["--qdf", "--split-pages=1", "--static-id"])
        .arg(&input)
        .arg(&qpdf_output)
        .output()
        .expect("qpdf split should spawn");
    assert!(
        qpdf.status.success(),
        "qpdf QDF split failed: {}",
        String::from_utf8_lossy(&qpdf.stderr)
    );

    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--qdf", "--split-pages=1", "--static-id"])
        .arg(&input)
        .arg(&flpdf_output)
        .output()
        .unwrap();
    assert!(
        flpdf.status.success(),
        "flpdf QDF split failed: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );

    for page in 1..=3 {
        let qpdf_chunk = temp.path().join(format!("qpdf-{page}.pdf"));
        let flpdf_chunk = temp.path().join(format!("flpdf-{page}.pdf"));
        assert_eq!(
            std::fs::read(&flpdf_chunk).unwrap(),
            std::fs::read(&qpdf_chunk).unwrap(),
            "QDF split chunk {page} must preserve qpdf Original object IDs"
        );
    }
}

#[test]
fn top_level_double_dash_resets_to_main_options_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }

    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let qpdf_before_input = temp.path().join("qpdf-before-input.pdf");
    let flpdf_before_input = temp.path().join("flpdf-before-input.pdf");
    let qpdf_after_input = temp.path().join("qpdf-after-input.pdf");
    let flpdf_after_input = temp.path().join("flpdf-after-input.pdf");

    let qpdf = ShellCommand::new("qpdf")
        .args(["--", "--qdf", "--static-id"])
        .arg(input.path())
        .arg(&qpdf_before_input)
        .output()
        .expect("qpdf top-level section reset should spawn");
    assert!(
        qpdf.status.success(),
        "qpdf top-level section reset failed: {}",
        String::from_utf8_lossy(&qpdf.stderr)
    );

    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--", "--qdf", "--static-id"])
        .arg(input.path())
        .arg(&flpdf_before_input)
        .output()
        .unwrap();
    assert!(
        flpdf.status.success(),
        "flpdf top-level section reset failed: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );

    let qpdf = ShellCommand::new("qpdf")
        .arg(input.path())
        .args(["--", "--qdf", "--static-id"])
        .arg(&qpdf_after_input)
        .output()
        .expect("qpdf post-input section reset should spawn");
    assert!(
        qpdf.status.success(),
        "qpdf post-input section reset failed: {}",
        String::from_utf8_lossy(&qpdf.stderr)
    );

    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(input.path())
        .args(["--", "--qdf", "--static-id"])
        .arg(&flpdf_after_input)
        .output()
        .unwrap();
    assert!(
        flpdf.status.success(),
        "flpdf post-input section reset failed: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );

    let qpdf_bytes = std::fs::read(&qpdf_before_input).unwrap();
    assert_eq!(
        qpdf_bytes,
        std::fs::read(&qpdf_after_input).unwrap(),
        "qpdf must treat top-level -- consistently before and after the input"
    );
    assert_eq!(
        std::fs::read(&flpdf_before_input).unwrap(),
        qpdf_bytes,
        "flpdf must match qpdf after consuming a top-level --"
    );
    assert_eq!(
        std::fs::read(&flpdf_after_input).unwrap(),
        qpdf_bytes,
        "flpdf must match qpdf when top-level -- follows the input"
    );
}

#[test]
fn split_pages_reapplies_stream_data_policy_to_every_chunk() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--stream-data=uncompress",
            "--split-pages=1",
            input.path().to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let rendered = std::fs::read(temp.path().join("out-1.pdf")).unwrap();
    assert!(
        !rendered.windows(b"/Filter".len()).any(|w| w == b"/Filter"),
        "--stream-data=uncompress must survive the final chunk writer"
    );
}

#[test]
fn split_pages_reapplies_object_stream_mode_to_every_chunk() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--object-streams=generate",
            "--split-pages=1",
            input.path().to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let rendered = std::fs::read(temp.path().join("out-1.pdf")).unwrap();
    assert!(
        rendered
            .windows(b"/Type /ObjStm".len())
            .any(|w| w == b"/Type /ObjStm"),
        "--object-streams=generate must survive the final chunk writer"
    );
}

#[test]
fn split_pages_reapplies_newline_before_endstream_to_every_chunk() {
    let input = fixture_with_stream();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--newline-before-endstream",
            "--split-pages=1",
            input.path().to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let rendered = std::fs::read(temp.path().join("out-1.pdf")).unwrap();
    assert!(
        rendered
            .windows(b"\nendstream".len())
            .any(|w| w == b"\nendstream"),
        "--newline-before-endstream must survive the final chunk writer"
    );
}
