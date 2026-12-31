//! qpdf 12.4.3 parity for copied annotations, non-normalized `/Rotate`
//! values and choice-list options given as `[export display]` pairs.
//!
//! Each case in `tests/fixtures/qpdf12-annot/cases.json` runs in a scratch
//! directory holding copies of the inputs; its exit status, stdout, stderr
//! and output files are qpdf 12.4.3's (see the fixture's README).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

const INPUTS: [&str; 8] = [
    "empty-indirect-annots.pdf",
    "orphan-widget.pdf",
    "acro-p.pdf",
    "annots-variants.pdf",
    "rotate.pdf",
    "overlay.pdf",
    "choice.pdf",
    "no-acroform.pdf",
];

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf12-annot")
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
fn duplicated_page_points_copied_annotations_at_the_new_page() {
    run_case("pages-dup");
}

#[test]
fn foreign_pages_point_copied_annotations_at_the_new_page() {
    run_case("pages-foreign");
}

#[test]
fn duplicated_pages_with_empty_and_repaired_annots() {
    run_case("pages-variants");
}

#[test]
fn split_pages_point_copied_annotations_at_the_new_page() {
    run_case("split");
}

#[test]
fn split_pages_with_empty_and_repaired_annots() {
    run_case("split-variants");
}

#[test]
fn overlay_reduces_rotation_modulo_360() {
    run_case("overlay-rotate");
}

#[test]
fn underlay_reduces_rotation_modulo_360() {
    run_case("underlay-rotate");
}

#[test]
fn flatten_rotation_reduces_rotation_modulo_360() {
    run_case("flatten-rotation");
}

#[test]
fn list_box_appearance_uses_display_strings_of_option_pairs() {
    run_case("choice-appearance");
}

#[test]
fn acroform_json_lists_display_strings_of_option_pairs() {
    run_case("choice-json");
}

#[test]
fn acroform_json_skips_widgets_of_a_file_without_acroform() {
    run_case("no-acroform-json");
}

#[test]
fn repeated_orphan_widget_page_drops_the_empty_acroform() {
    run_case("orphan-widget-repeat");
}

#[test]
fn repeated_page_drops_an_empty_indirect_annots_from_the_copy() {
    run_case("empty-indirect-annots-repeat");
}
