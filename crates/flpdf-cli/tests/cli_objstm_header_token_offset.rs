use assert_cmd::Command;
use std::process::{Command as ProcessCommand, Output};

const EXPECTED_QPDF_VERSION: &str = "qpdf version 12.4.4";
// qpdf reports the header failure through resolveObjectsInStream's
// `damaged(0, ...)` helper: the object stream's name with `object 0 0`.
const HEADER_WARNING: &str =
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
        eprintln!("skipping: qpdf 12.4.4 is not available");
        return;
    }

    let fixture =
        include_bytes!("../../../tests/fixtures/compat/objstm-header-token-underflow.pdf");
    let directory = tempfile::tempdir().expect("create malformed ObjStm fixture directory");
    let input = directory.path().join("input.pdf");
    std::fs::write(&input, fixture).expect("write malformed ObjStm fixture");

    for suppress_recovery in [false, true] {
        // qpdf resolves the null member while checking /Root /Pages at the
        // end of parsing and stops there, with and without
        // --suppress-recovery.
        let qpdf = run_qpdf_check(&input, suppress_recovery);
        let flpdf = run_flpdf_check(&input, suppress_recovery);
        assert_eq!(
            qpdf.status.code(),
            Some(2),
            "qpdf stderr: {:?}",
            qpdf.stderr
        );
        assert_eq!(flpdf.status.code(), qpdf.status.code());
        let input_name = input.display();
        let expected = format!(
            "WARNING: {input_name} {HEADER_WARNING}\n\
             PROG: {input_name}: unable to find page tree\n"
        );
        assert_eq!(
            String::from_utf8_lossy(&qpdf.stderr).replace("\r\n", "\n"),
            expected.replace("PROG", "qpdf")
        );
        assert_eq!(
            String::from_utf8_lossy(&flpdf.stderr).replace("\r\n", "\n"),
            expected.replace("PROG", "flpdf")
        );
    }
}
