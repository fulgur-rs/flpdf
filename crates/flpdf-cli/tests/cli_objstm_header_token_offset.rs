use assert_cmd::Command;
use std::process::{Command as ProcessCommand, Output};

const EXPECTED_QPDF_VERSION: &str = "qpdf version 11.9.0";
const QPDF_HEADER_WARNING: &str =
    "object stream 3 (object 3 0, offset 7): expected integer in object stream header";
// qpdf 12.4.3 reports the header failure through resolveObjectsInStream's
// `damaged(0, ...)` helper: the object stream's name with `object 0 0`.
const FLPDF_HEADER_WARNING: &str =
    "object stream 3 (object 0 0, offset 7): expected integer in object stream header";

fn qpdf_available() -> bool {
    ProcessCommand::new("qpdf")
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .next()
                    .is_some_and(|line| line.trim() == EXPECTED_QPDF_VERSION)
        })
}

fn run_qpdf_check(input: &std::path::Path, suppress_recovery: bool) -> Output {
    let mut command = ProcessCommand::new("qpdf");
    if suppress_recovery {
        command.arg("--suppress-recovery");
    }
    command
        .arg("--check")
        .arg(input)
        .output()
        .expect("run qpdf --check")
}

fn run_flpdf_check(input: &std::path::Path, suppress_recovery: bool) -> Output {
    let mut command = Command::cargo_bin("flpdf").expect("flpdf binary");
    if suppress_recovery {
        command.arg("--suppress-recovery");
    }
    command
        .arg("--check")
        .arg(input)
        .output()
        .expect("run flpdf --check")
}

#[test]
fn objstm_header_warning_offset_matches_qpdf_with_and_without_recovery() {
    if !qpdf_available() {
        eprintln!("skipping: qpdf 11.9.0 is not available");
        return;
    }

    let fixture =
        include_bytes!("../../../tests/fixtures/compat/objstm-header-token-underflow.pdf");
    let directory = tempfile::tempdir().expect("create malformed ObjStm fixture directory");
    let input = directory.path().join("input.pdf");
    std::fs::write(&input, fixture).expect("write malformed ObjStm fixture");

    for suppress_recovery in [false, true] {
        // The 11.9.0 oracle still opens the file and names the stream.
        let qpdf = run_qpdf_check(&input, suppress_recovery);
        assert_eq!(
            qpdf.status.code(),
            Some(3),
            "qpdf stderr: {:?}",
            qpdf.stderr
        );
        assert!(
            String::from_utf8_lossy(&qpdf.stderr).contains(QPDF_HEADER_WARNING),
            "qpdf stderr: {}",
            String::from_utf8_lossy(&qpdf.stderr)
        );

        // qpdf 12.4.3 resolves the null member while checking /Root /Pages at
        // the end of parsing and stops there (verified against the qpdf
        // 12.4.3 binary, with and without --suppress-recovery).
        let flpdf = run_flpdf_check(&input, suppress_recovery);
        assert_eq!(
            flpdf.status.code(),
            Some(2),
            "flpdf stderr: {:?}",
            flpdf.stderr
        );
        let input_name = input.display();
        assert_eq!(
            String::from_utf8_lossy(&flpdf.stderr).replace("\r\n", "\n"),
            format!(
                "WARNING: {input_name} {FLPDF_HEADER_WARNING}\n\
                 flpdf: {input_name}: unable to find page tree\n"
            )
        );
    }
}
