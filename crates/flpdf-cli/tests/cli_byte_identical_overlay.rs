//! End-to-end byte-identity: the `flpdf` CLI binary + `--overlay`/`--underlay`
//! == qpdf 11.9.0 output.
//!
//! Mirrors the library-layer `overlay::byte_gate` (in `crates/flpdf/src/overlay.rs`)
//! but runs the actual `flpdf` binary through `--static-id [--qdf
//! --no-original-object-ids] DEST --overlay SRC [--from=..] [--to=..] [--repeat=..]
//! -- OUT`. This exercises the whole CLI path — raw-argv pre-split (`extract_overlay_groups`),
//! canonical writer configuration (including overlay mutation handling),
//! CLI defaults (`NewlineBeforeEndstream::Never`), and the write pipeline — so a
//! divergence introduced by the CLI layer (not just the library) is caught.
//!
//! Gated on `qpdf-zlib-compat`: byte identity requires flpdf's DEFLATE to match
//! qpdf's classic-zlib output. The default (miniz_oxide) build compiles these
//! out — the only sanctioned byte deviation per the project's mimicry policy.

#![cfg(feature = "qpdf-zlib-compat")]

use assert_cmd::Command;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join(name)
}

fn overlay_golden(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/references/overlay")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read golden {path:?}: {e}"))
}

/// Run `flpdf --static-id [extra_head...] <dest> <argv...> <out>` and
/// return the written bytes. `argv` should terminate each overlay/underlay
/// group with `--`, mirroring the qpdf CLI shape captured in
/// `tests/golden/regenerate.sh`.
fn run_cli(extra_head: &[&str], dest: &str, argv: &[&str]) -> Vec<u8> {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out = tmp.path().join("out.pdf");
    let mut cmd = Command::cargo_bin("flpdf").unwrap();
    cmd.arg("--static-id");
    for a in extra_head {
        cmd.arg(a);
    }
    cmd.arg(fixture(dest));
    for a in argv {
        cmd.arg(a);
    }
    cmd.arg(&out);
    cmd.assert().success();
    std::fs::read(&out).unwrap_or_else(|e| panic!("read out: {e}"))
}

fn assert_bytes(actual: &[u8], golden_name: &str) {
    let expected = overlay_golden(golden_name);
    if actual == expected {
        return;
    }
    let common = actual.len().min(expected.len());
    let off = (0..common)
        .find(|&i| actual[i] != expected[i])
        .unwrap_or(common);
    let lo = off.saturating_sub(24);
    panic!(
        "{golden_name}: CLI overlay output diverged from qpdf golden \
         (flpdf={} bytes, golden={} bytes, first diff at byte {off})\n\
         flpdf : {:?}\ngolden: {:?}",
        actual.len(),
        expected.len(),
        String::from_utf8_lossy(&actual[lo..(off + 24).min(actual.len())]),
        String::from_utf8_lossy(&expected[lo..(off + 24).min(expected.len())]),
    );
}

fn assert_zero_page_destination_uo_matches_qpdf(option: &str) {
    let temp = tempfile::tempdir().expect("tempdir");
    let destination = fixture("one-page-no-ext.pdf");
    let source = fixture("three-page.pdf");
    let qpdf_output = temp.path().join(format!("qpdf-{option}.pdf"));
    let flpdf_output = temp.path().join(format!("flpdf-{option}.pdf"));
    let common = ["--static-id", "--qdf"];

    let qpdf = ProcessCommand::new("qpdf")
        .args(common)
        .arg(&destination)
        .args([option])
        .arg(&source)
        .args(["--"])
        .arg(&qpdf_output)
        .output()
        .expect("qpdf should start");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .args(common)
        .arg(&destination)
        .args([option])
        .arg(&source)
        .args(["--"])
        .arg(&flpdf_output)
        .output()
        .unwrap();

    // qpdf-deviation: qpdf 12.4.4 crashes (SIGSEGV) on an overlay or
    // underlay into a destination without pages; flpdf keeps writing the
    // page-less destination unchanged, as qpdf 11.9.0 did.
    assert!(
        !qpdf.status.success(),
        "qpdf 12.4.4 is expected to crash here; re-check this deviation: {}",
        String::from_utf8_lossy(&qpdf.stderr)
    );
    assert!(
        flpdf.status.success(),
        "flpdf failed: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );
    assert!(flpdf.stdout.is_empty());
    assert!(flpdf.stderr.is_empty());
    let written = std::fs::read(flpdf_output).unwrap();
    assert!(written.starts_with(b"%PDF-"));
}

#[test]
fn cli_overlay_to_zero_page_destination_matches_qpdf() {
    assert_zero_page_destination_uo_matches_qpdf("--overlay");
}

#[test]
fn cli_underlay_to_zero_page_destination_matches_qpdf() {
    assert_zero_page_destination_uo_matches_qpdf("--underlay");
}

// ── Plain static-id: three-page dest × one-page source (identity cm) ─────────

#[test]
fn cli_three_page_overlay_one_page_is_byte_identical() {
    let src = fixture("one-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-one-page.pdf");
}

#[test]
fn cli_three_page_overlay_two_page_is_byte_identical() {
    let src = fixture("two-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-two-page.pdf");
}

#[test]
fn cli_three_page_overlay_one_page_repeat1_is_byte_identical() {
    let src = fixture("one-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--repeat=1", "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-one-page-repeat1.pdf");
}

#[test]
fn cli_three_page_overlay_two_page_to_2_3_is_byte_identical() {
    let src = fixture("two-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--to=2-3", "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-two-page-to2-3.pdf");
}

#[test]
fn cli_three_page_two_overlays_compose_is_byte_identical() {
    let a = fixture("one-page.pdf");
    let b = fixture("two-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &[
            "--overlay",
            a.to_str().unwrap(),
            "--",
            "--overlay",
            b.to_str().unwrap(),
            "--",
        ],
    );
    assert_bytes(&bytes, "three-page-two-overlays.pdf");
}

#[test]
fn cli_three_page_overlay_and_underlay_compose_is_byte_identical() {
    let a = fixture("one-page.pdf");
    let b = fixture("two-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &[
            "--overlay",
            a.to_str().unwrap(),
            "--",
            "--underlay",
            b.to_str().unwrap(),
            "--",
        ],
    );
    assert_bytes(&bytes, "three-page-overlay-and-underlay.pdf");
}

#[test]
fn cli_three_page_overlay_two_page_from2_is_byte_identical() {
    let src = fixture("two-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--from=2", "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-two-page-from2.pdf");
}

#[test]
fn cli_three_page_overlay_two_page_from_empty_repeat2_is_byte_identical() {
    let src = fixture("two-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &[
            "--overlay",
            src.to_str().unwrap(),
            "--from=",
            "--repeat=2",
            "--",
        ],
    );
    assert_bytes(&bytes, "three-page-overlay-two-page-from-empty-repeat2.pdf");
}

#[test]
fn cli_three_page_underlay_two_page_is_byte_identical() {
    let src = fixture("two-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--underlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "three-page-underlay-two-page.pdf");
}

#[test]
fn cli_three_page_overlay_rotated_source_is_byte_identical() {
    let src = fixture("one-page-r90.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-rotated.pdf");
}

#[test]
fn cli_three_page_overlay_to_1_3_repeat1_is_byte_identical() {
    let src = fixture("one-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &[
            "--overlay",
            src.to_str().unwrap(),
            "--to=1-3",
            "--repeat=1",
            "--",
        ],
    );
    assert_bytes(&bytes, "three-page-overlay-to-repeat.pdf");
}

#[test]
fn cli_three_page_overlay_multi_stream_source_is_byte_identical() {
    let src = fixture("multi-stream-one-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-multi-stream.pdf");
}

#[test]
fn cli_r90_dest_overlay_one_page_is_byte_identical() {
    let src = fixture("one-page.pdf");
    let bytes = run_cli(
        &[],
        "one-page-r90.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "r90-dest-overlay-one-page.pdf");
}

#[test]
fn cli_three_page_overlay_userunit_source_is_byte_identical() {
    let src = fixture("userunit-one-page.pdf");
    let bytes = run_cli(
        &[],
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-userunit.pdf");
}

#[test]
fn cli_swapped_box_overlay_one_page_is_byte_identical() {
    let src = fixture("one-page.pdf");
    let bytes = run_cli(
        &[],
        "swapped-box-one-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "swapped-box-overlay-one-page.pdf");
}

#[test]
fn cli_swapped_box_r90_overlay_self_is_byte_identical() {
    let src = fixture("swapped-box-r90-one-page.pdf");
    let bytes = run_cli(
        &[],
        "swapped-box-r90-one-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "swapped-box-r90-overlay-self.pdf");
}

// ── QDF variants: --qdf --no-original-object-ids ─────────────────────────────
//
// Mirrors the library `overlay::byte_gate::write_qdf_nooid` recipe. The
// canonical writer handles the overlay; --qdf adds its QDF mode
// (uncompressed streams, object-number relaying, xref table form) and
// --no-original-object-ids reissues object numbers sequentially.

const QDF: &[&str] = &["--qdf", "--no-original-object-ids"];

#[test]
fn cli_three_page_overlay_one_page_qdf_is_byte_identical() {
    let src = fixture("one-page.pdf");
    let bytes = run_cli(
        QDF,
        "three-page.pdf",
        &["--overlay", src.to_str().unwrap(), "--"],
    );
    assert_bytes(&bytes, "three-page-overlay-one-page-qdf.pdf");
}

#[test]
fn cli_three_page_overlay_and_underlay_qdf_is_byte_identical() {
    let a = fixture("one-page.pdf");
    let b = fixture("two-page.pdf");
    let bytes = run_cli(
        QDF,
        "three-page.pdf",
        &[
            "--overlay",
            a.to_str().unwrap(),
            "--",
            "--underlay",
            b.to_str().unwrap(),
            "--",
        ],
    );
    assert_bytes(&bytes, "three-page-overlay-and-underlay-qdf.pdf");
}

#[test]
fn cli_three_page_two_overlays_qdf_is_byte_identical() {
    let a = fixture("one-page.pdf");
    let b = fixture("two-page.pdf");
    let bytes = run_cli(
        QDF,
        "three-page.pdf",
        &[
            "--overlay",
            a.to_str().unwrap(),
            "--",
            "--overlay",
            b.to_str().unwrap(),
            "--",
        ],
    );
    assert_bytes(&bytes, "three-page-two-overlays-qdf.pdf");
}
