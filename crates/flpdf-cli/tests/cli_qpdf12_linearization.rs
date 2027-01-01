//! qpdf 12.4.4 parity for `--show-linearization` and `--check-linearization`.
//!
//! qpdf 12.4.2 reworked how objects are assigned to linearization parts; the
//! checker compares the hint tables with that assignment and the dump ends
//! with a "Computed Linearization Part Assignments" section. Each case in
//! `tests/fixtures/qpdf12-linearization/cases.json` runs in the fixture
//! directory; its exit status, stdout and stderr are qpdf 12.4.4's (see the
//! fixture's `generate.py`).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf12-linearization")
}

fn read_text(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap())
        .unwrap()
        .replace("\r\n", "\n")
}

#[test]
fn linearization_check_and_dump_match_qpdf_12_4_4() {
    let cases: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&read_text(&fixture_dir().join("cases.json"))).unwrap();
    assert!(!cases.is_empty());
    for (case, args) in &cases {
        let args: Vec<&str> = args
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .collect();
        let output = Command::cargo_bin("flpdf")
            .expect("flpdf should build")
            .current_dir(fixture_dir())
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
    }
}
