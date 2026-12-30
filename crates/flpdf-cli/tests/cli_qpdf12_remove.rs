//! qpdf 12.4.3 parity for `--remove-acroform`, `--remove-info`,
//! `--remove-metadata` and `--remove-structure`.
//!
//! The expected files in `tests/fixtures/qpdf12-remove` are qpdf 12.4.3
//! output (see the fixture's README).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf12-remove")
}

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::cargo_bin("flpdf")
        .expect("flpdf should build")
        .current_dir(dir)
        .env("FLPDF_PROGNAME", "qpdf")
        .args(args)
        .output()
        .expect("flpdf should spawn")
}

fn assert_matches_qpdf12(args: &[&str], expected: &str) {
    let dir = tempfile::tempdir().expect("scratch directory");
    let out = dir.path().join("out.pdf");
    let mut full = vec!["--qdf", "--static-id"];
    full.extend_from_slice(args);
    full.push(out.to_str().unwrap());
    let output = run(&fixture_dir(), &full);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    assert_eq!(
        std::fs::read(&out).unwrap(),
        std::fs::read(fixture_dir().join(expected)).unwrap(),
        "{expected}"
    );
}

#[test]
fn remove_acroform_matches_qpdf12() {
    assert_matches_qpdf12(&["--remove-acroform", "in.pdf"], "remove-acroform.out.pdf");
}

#[test]
fn remove_info_keeps_only_a_direct_moddate() {
    assert_matches_qpdf12(&["--remove-info", "in.pdf"], "remove-info.out.pdf");
}

#[test]
fn remove_info_without_moddate_drops_info() {
    assert_matches_qpdf12(
        &["--remove-info", "in-no-moddate.pdf"],
        "remove-info-no-moddate.out.pdf",
    );
}

#[test]
fn remove_info_keeps_an_indirect_moddate() {
    assert_matches_qpdf12(
        &["--remove-info", "in-indirect-moddate.pdf"],
        "remove-info-indirect-moddate.out.pdf",
    );
}

#[test]
fn remove_info_drops_an_info_that_is_not_a_dictionary() {
    assert_matches_qpdf12(
        &["--remove-info", "in-info-not-dict.pdf"],
        "remove-info-not-dict.out.pdf",
    );
}

#[test]
fn remove_metadata_matches_qpdf12() {
    assert_matches_qpdf12(&["--remove-metadata", "in.pdf"], "remove-metadata.out.pdf");
}

#[test]
fn remove_structure_matches_qpdf12() {
    assert_matches_qpdf12(
        &["--remove-structure", "in.pdf"],
        "remove-structure.out.pdf",
    );
}

#[test]
fn job_json_remove_keys_match_qpdf12() {
    let dir = tempfile::tempdir().expect("scratch directory");
    for name in ["in.pdf", "remove-all.json"] {
        std::fs::copy(fixture_dir().join(name), dir.path().join(name)).expect("copy fixture");
    }
    let output = run(dir.path(), &["--job-json-file=remove-all.json"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read(dir.path().join("out.pdf")).unwrap(),
        std::fs::read(fixture_dir().join("remove-all-job-json.out.pdf")).unwrap()
    );
}

#[test]
fn remove_options_take_no_parameter() {
    for option in [
        "remove-acroform",
        "remove-info",
        "remove-metadata",
        "remove-structure",
    ] {
        let argument = format!("--{option}=y");
        let output = run(&fixture_dir(), &["in.pdf", "out.pdf", &argument]);
        assert_eq!(output.status.code(), Some(2));
        let expected = format!(
            "\nqpdf: --{option} does not take a parameter, but \"y\" was given\n\nFor help:\n  qpdf --help=usage       usage information\n  qpdf --help=topic       help on a topic\n  qpdf --help=--option    help on an option\n  qpdf --help             general help and a topic list\n\n"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).replace('\r', ""),
            expected
        );
    }
}
