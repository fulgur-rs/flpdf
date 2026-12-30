//! qpdf 12.4.3 parity for `--jpeg-quality` and the image optimizer's
//! handling of out-of-range and real `/Width`/`/Height` values.
//!
//! Each case in `tests/fixtures/qpdf12-jpeg/cases.json` runs in a scratch
//! directory holding copies of the inputs; its exit status, stdout, stderr
//! and output files are qpdf 12.4.3's (see the fixture's README).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

const INPUTS: [&str; 10] = [
    "rgb.pdf",
    "gray.pdf",
    "cmyk.pdf",
    "real-width.pdf",
    "negative-width.pdf",
    "real-height.pdf",
    "rgb-dct.pdf",
    "job.json",
    "job-bad.json",
    "cases.json",
];

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf12-jpeg")
}

fn read_text(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap())
        .unwrap()
        .replace("\r\n", "\n")
}

fn run_case(case: &str) {
    let cases: serde_json::Value =
        serde_json::from_str(&read_text(&fixture_dir().join("cases.json"))).unwrap();
    let spec = &cases[case];
    let args: Vec<&str> = spec["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    let dir = tempfile::tempdir().expect("scratch directory");
    for input in INPUTS {
        std::fs::copy(fixture_dir().join(input), dir.path().join(input)).unwrap();
    }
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
    for file in spec["outputs"].as_array().unwrap() {
        let file = file.as_str().unwrap();
        assert!(
            std::fs::read(dir.path().join(file)).unwrap()
                == std::fs::read(fixture_dir().join(format!("{case}.{file}"))).unwrap(),
            "{case} {file} differs from qpdf 12.4.3"
        );
    }
}

#[test]
fn quality_100_matches_qpdf() {
    run_case("rgb-q100");
}

#[test]
fn quality_50_matches_qpdf() {
    run_case("rgb-q50");
}

#[test]
fn quality_0_writes_coarse_tables_and_warns_like_libjpeg() {
    run_case("rgb-q0");
}

#[test]
fn grayscale_low_quality_matches_qpdf() {
    run_case("gray-q10");
}

#[test]
fn cmyk_quality_matches_qpdf() {
    run_case("cmyk-q30");
}

#[test]
fn fractional_real_height_is_truncated() {
    run_case("real-height");
}

#[test]
fn a_quality_recompresses_existing_jpegs() {
    run_case("from-dct");
}

#[test]
fn without_a_quality_existing_jpegs_are_kept() {
    run_case("dct-default");
}

#[test]
fn job_json_jpeg_quality_is_applied() {
    run_case("job-json");
}

#[test]
fn job_json_rejects_an_invalid_jpeg_quality() {
    run_case("job-json-bad");
}

#[test]
fn out_of_range_real_width_is_zero() {
    run_case("real-width");
}

#[test]
fn negative_integer_width_warns_and_is_zero() {
    run_case("negative-width");
}

#[test]
fn quality_above_100_is_a_usage_error() {
    run_case("quality-101");
}

#[test]
fn negative_quality_is_a_usage_error() {
    run_case("quality-negative");
}

#[test]
fn quality_requires_a_parameter() {
    run_case("quality-missing");
}
