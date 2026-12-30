//! qpdf 12.4.3 parity for streams whose `/Filter` is a one-element array:
//! like a bare `/FlateDecode`, their compressed bytes are kept unless
//! `--recompress-flate` is given.
//!
//! Each case in `tests/fixtures/qpdf12-flate-array/cases.json` runs in a
//! scratch directory holding a copy of `in.pdf`; its exit status, stdout,
//! stderr and output file are qpdf 12.4.3's (see the fixture's README).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf12-flate-array")
}

fn read_text(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap())
        .unwrap()
        .replace("\r\n", "\n")
}

fn run_case(case: &str) {
    let cases: serde_json::Value =
        serde_json::from_str(&read_text(&fixture_dir().join("cases.json"))).unwrap();
    let args: Vec<&str> = cases[case]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    let dir = tempfile::tempdir().expect("scratch directory");
    std::fs::copy(fixture_dir().join("in.pdf"), dir.path().join("in.pdf")).unwrap();
    let output = Command::cargo_bin("flpdf")
        .expect("flpdf should build")
        .current_dir(dir.path())
        .env("FLPDF_PROGNAME", "qpdf")
        .args(&args)
        .output()
        .expect("flpdf should spawn");
    let expected_exit: i32 = read_text(&fixture_dir().join(format!("{case}.exit")))
        .trim()
        .parse()
        .unwrap();
    assert_eq!(output.status.code(), Some(expected_exit), "{case} exit");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        read_text(&fixture_dir().join(format!("{case}.stderr"))),
        "{case} stderr"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        read_text(&fixture_dir().join(format!("{case}.stdout"))),
        "{case} stdout"
    );
    // The empty-array stream is compressed by flpdf's own DEFLATE backend,
    // whose bytes match zlib's only with `qpdf-zlib-compat`.
    #[cfg(feature = "qpdf-zlib-compat")]
    assert!(
        std::fs::read(dir.path().join("out.pdf")).unwrap()
            == std::fs::read(fixture_dir().join(format!("{case}.out.pdf"))).unwrap(),
        "{case} out.pdf differs from qpdf 12.4.3"
    );
}

#[test]
fn one_element_flate_arrays_keep_their_compressed_bytes() {
    run_case("default");
}

#[test]
fn a_compression_level_does_not_recompress_one_element_arrays() {
    run_case("level-9");
}

#[test]
fn recompress_flate_still_reencodes_one_element_arrays() {
    run_case("recompress");
}

#[test]
fn object_stream_output_keeps_one_element_arrays() {
    run_case("object-streams");
}

#[test]
fn qdf_output_matches_qpdf() {
    run_case("qdf");
}

#[test]
fn linearized_output_keeps_one_element_arrays() {
    run_case("linearize");
}
