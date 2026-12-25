//! qpdf 11.9.0 JSON input/update CLI boundary tests.
//!
//! The core JSON document boundary is tested in `flpdf`; this suite pins the
//! qpdf-shaped job ordering that consumes it: complete input creation,
//! update-before-transform, JSON output, and page-tree selection.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::process::Command as ShellCommand;

const COMPLETE_JSON: &str = "../../tests/fixtures/compat/json-input/complete.json";
const UPDATE_JSON: &str = "../../tests/fixtures/compat/json-input/update.json";
const MINIMAL_PDF: &str = "../../tests/fixtures/minimal.pdf";
const ONE_PAGE_PDF: &str = "../../tests/fixtures/compat/one-page.pdf";

#[path = "support/eol.rs"]
mod eol;
use eol::EOL;

fn skip_if_qpdf_missing() -> bool {
    let version = ShellCommand::new("qpdf")
        .arg("--version")
        .output()
        .ok()
        .and_then(|output| {
            output
                .status
                .success()
                .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
        });
    if version
        .as_deref()
        .is_some_and(|stdout| stdout.lines().next() == Some("qpdf version 11.9.0"))
    {
        return false;
    }
    if std::env::var_os("CI").is_some() {
        panic!("qpdf 11.9.0 is required for cli_json_input oracle tests on CI: {version:?}");
    }
    eprintln!("skipping qpdf JSON-input oracle: qpdf 11.9.0 is not available");
    true
}

fn normalize_program_prefix(stderr: &[u8]) -> Vec<u8> {
    let mut normalized = Vec::with_capacity(stderr.len());
    let lines: Vec<&[u8]> = stderr.split(|byte| *byte == b'\n').collect();
    for (index, line) in lines.iter().enumerate() {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let line = [b"qpdf: ".as_slice(), b"flpdf: ".as_slice()]
            .iter()
            .find_map(|prefix| (*line).strip_prefix(*prefix))
            .unwrap_or(line);
        normalized.extend_from_slice(line);
        if index + 1 < lines.len() {
            normalized.push(b'\n');
        }
    }
    normalized
}

#[test]
fn normalize_program_prefix_treats_crlf_as_lf() {
    assert_eq!(
        normalize_program_prefix(b"qpdf: first\r\nqpdf: second\r\n"),
        b"first\nsecond\n"
    );
}

#[test]
fn json_input_creates_pdf_from_complete_document() {
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("created.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json-input", COMPLETE_JSON])
        .arg(&output)
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    let bytes = fs::read(&output).unwrap();
    assert!(
        bytes.starts_with(b"%PDF-"),
        "JSON input must produce PDF bytes"
    );

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json=2", "--json-key=qpdf", "--json-stream-data=inline"])
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::contains("/Custom"))
        .stdout(predicate::str::contains("SGVsbG8gSlNPTgo="));
}

#[test]
fn json_input_can_feed_json_output_without_reopening_as_pdf() {
    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json-input", COMPLETE_JSON, "--json=2"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"jsonversion\": 2"))
        .stdout(predicate::str::contains("/Custom"));
}

#[test]
fn json_input_inspection_modes_match_qpdf_11_9() {
    if skip_if_qpdf_missing() {
        return;
    }

    for option in ["--check", "--show-npages", "--show-pages", "--show-xref"] {
        let qpdf = ShellCommand::new("qpdf")
            .args(["--json-input", option, COMPLETE_JSON])
            .output()
            .unwrap();
        let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
            .env("FLPDF_PROGNAME", "qpdf")
            .args(["--json-input", option, COMPLETE_JSON])
            .output()
            .unwrap();

        assert!(qpdf.status.success(), "qpdf {option} failed: {qpdf:?}");
        assert_eq!(flpdf.status.code(), qpdf.status.code(), "{option}");
        assert_eq!(flpdf.stderr, qpdf.stderr, "{option} stderr");
        match option {
            "--check" | "--show-npages" | "--show-xref" => assert_eq!(
                normalize_program_prefix(&flpdf.stdout),
                normalize_program_prefix(&qpdf.stdout),
                "{option}"
            ),
            "--show-pages" => assert!(
                String::from_utf8_lossy(&flpdf.stdout).starts_with(&format!("page 1: 3 0 R{EOL}")),
                "show-pages must inspect the JSON-created page tree: {:?}",
                flpdf.stdout
            ),
            _ => unreachable!("test option is fixed above"),
        }
    }
}

#[test]
fn json_and_empty_input_inspections_read_password_file_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let missing_password = temp.path().join("missing-password.txt");
    let password_arg = format!("--password-file={}", missing_password.display());
    let update_arg = format!("--update-from-json={UPDATE_JSON}");
    let cases = [
        (
            "JSON input",
            vec!["--json-input", "--show-npages", COMPLETE_JSON],
        ),
        (
            "empty input with update",
            vec!["--empty", update_arg.as_str(), "--show-npages"],
        ),
    ];

    for (label, args) in cases {
        let qpdf = ShellCommand::new("qpdf")
            .arg(&password_arg)
            .args(&args)
            .output()
            .unwrap();
        let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
            .env("FLPDF_PROGNAME", "qpdf")
            .arg(&password_arg)
            .args(&args)
            .output()
            .unwrap();

        assert_eq!(flpdf.status.code(), qpdf.status.code(), "{label} status");
        assert_eq!(flpdf.stdout, qpdf.stdout, "{label} stdout");
        assert_eq!(flpdf.stderr, qpdf.stderr, "{label} stderr");
    }
}

#[test]
fn json_input_show_pages_applies_coalesce_contents_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("multi-content.json");
    fs::write(
        &input,
        r#"{
  "qpdf": [
    {
      "jsonversion": 2,
      "pdfversion": "1.3",
      "calledgetallpages": true,
      "pushedinheritedpageresources": true
    },
    {
      "obj:1 0 R": {"value": {"/Pages": "2 0 R", "/Type": "/Catalog"}},
      "obj:2 0 R": {"value": {"/Count": 1, "/Kids": ["3 0 R"], "/Type": "/Pages"}},
      "obj:3 0 R": {
        "value": {
          "/Contents": ["4 0 R", "5 0 R"],
          "/MediaBox": [0, 0, 612, 792],
          "/Parent": "2 0 R",
          "/Resources": {},
          "/Type": "/Page"
        }
      },
      "obj:4 0 R": {"stream": {"dict": {}, "data": "QSA="}},
      "obj:5 0 R": {"stream": {"dict": {}, "data": "UQo="}},
      "trailer": {"value": {"/Root": "1 0 R", "/Size": 6}}
    }
  ]
}"#,
    )
    .unwrap();

    let args = ["--json-input", "--show-pages", "--coalesce-contents"];
    let qpdf = ShellCommand::new("qpdf")
        .args(args)
        .arg(&input)
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .env("FLPDF_PROGNAME", "qpdf")
        .args(args)
        .arg(&input)
        .output()
        .unwrap();

    assert!(qpdf.status.success(), "qpdf failed: {qpdf:?}");
    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(
        normalize_program_prefix(&flpdf.stdout),
        normalize_program_prefix(&qpdf.stdout)
    );
    assert_eq!(
        normalize_program_prefix(&flpdf.stderr),
        normalize_program_prefix(&qpdf.stderr)
    );
    assert_eq!(
        normalize_program_prefix(&qpdf.stdout),
        b"page 1: 3 0 R\n  content:\n    6 0 R\n"
    );
}

#[test]
fn update_from_json_show_pages_applies_coalesce_contents_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let update = temp.path().join("no-op-update.json");
    fs::write(
        &update,
        r#"{
  "qpdf": [
    {"jsonversion": 2},
    {}
  ]
}"#,
    )
    .unwrap();

    let update_arg = format!("--update-from-json={}", update.display());
    let input = "../../tests/fixtures/compat/multi-contents-one-page.pdf";
    let qpdf = ShellCommand::new("qpdf")
        .args([&update_arg, "--show-pages", "--coalesce-contents", input])
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .env("FLPDF_PROGNAME", "qpdf")
        .args([&update_arg, "--show-pages", "--coalesce-contents", input])
        .output()
        .unwrap();

    assert!(qpdf.status.success(), "qpdf failed: {qpdf:?}");
    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(
        normalize_program_prefix(&flpdf.stdout),
        normalize_program_prefix(&qpdf.stdout)
    );
    assert_eq!(
        normalize_program_prefix(&flpdf.stderr),
        normalize_program_prefix(&qpdf.stderr)
    );
    assert_eq!(
        normalize_program_prefix(&qpdf.stdout),
        b"page 1: 4 0 R\n  content:\n    7 0 R\n"
    );
}

#[test]
fn update_from_json_check_matches_qpdf_12() {
    // The updated file still has no pages, which qpdf 12.4.3's check reports
    // as an error. Expected output is from the qpdf 12.4.3 binary.
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .env("FLPDF_PROGNAME", "qpdf")
        .arg(format!("--update-from-json={UPDATE_JSON}"))
        .args(["--check", MINIMAL_PDF])
        .output()
        .unwrap();

    assert_eq!(flpdf.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&flpdf.stdout).replace("\r\n", "\n"),
        format!(
            "checking {MINIMAL_PDF}\nPDF Version: 1.7\nFile is not encrypted\nFile is not linearized\n"
        )
    );
    assert_eq!(
        String::from_utf8_lossy(&flpdf.stderr).replace("\r\n", "\n"),
        "ERROR: file does not contain any pages\nqpdf: errors detected\n"
    );
}

#[test]
fn update_from_json_show_encryption_reads_the_updated_trailer_like_qpdf() {
    if skip_if_qpdf_missing() {
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let encrypted = temp.path().join("encrypted.pdf");
    let update = temp.path().join("unencrypted-update.json");
    let password_file = temp.path().join("password.txt");
    fs::write(&password_file, b"user\n").unwrap();

    let encrypted_input = ShellCommand::new("qpdf")
        .args(["--encrypt", "user", "owner", "256", "--", MINIMAL_PDF])
        .arg(&encrypted)
        .output()
        .unwrap();
    assert!(
        encrypted_input.status.success(),
        "qpdf encryption fixture failed: {encrypted_input:?}"
    );

    let update_json = ShellCommand::new("qpdf")
        .args(["--json=2", MINIMAL_PDF])
        .output()
        .unwrap();
    assert!(
        update_json.status.success(),
        "qpdf JSON update fixture failed: {update_json:?}"
    );
    fs::write(&update, update_json.stdout).unwrap();

    let update_arg = format!("--update-from-json={}", update.display());
    let password_file_arg = format!("--password-file={}", password_file.display());
    let cases = [
        vec![
            encrypted.display().to_string(),
            "--password=user".to_owned(),
            update_arg.clone(),
            "--show-encryption".to_owned(),
        ],
        vec![
            encrypted.display().to_string(),
            password_file_arg,
            update_arg,
            "--show-encryption".to_owned(),
        ],
    ];

    for args in cases {
        let qpdf = ShellCommand::new("qpdf").args(&args).output().unwrap();
        let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
            .env("FLPDF_PROGNAME", "qpdf")
            .args(&args)
            .output()
            .unwrap();

        assert_eq!(flpdf.status.code(), qpdf.status.code(), "{args:?} status");
        assert_eq!(flpdf.stdout, qpdf.stdout, "{args:?} stdout");
        assert_eq!(flpdf.stderr, qpdf.stderr, "{args:?} stderr");
    }
}

/// qpdf's `QPDF::updateFromJSON(std::string const&)` opens the update file
/// through `FileInputSource`, whose constructor calls `QUtil::safe_fopen`
/// directly with no extra operation-word context
/// (`libqpdf/QPDF_json.cc:809-812`, `libqpdf/FileInputSource.cc:14-19`), so a
/// missing update file renders as qpdf's plain `open <path>: <strerror>`.
/// flpdf-43qyq found the plain-write dispatch (unlike `--check`, which
/// already routed correctly) prepending an extra `update JSON` operation
/// word that qpdf never emits.
#[test]
fn update_from_json_missing_file_write_matches_qpdf_11_9() {
    if skip_if_qpdf_missing() {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing-update.json");
    let argument = format!("--update-from-json={}", missing.display());

    let qpdf = ShellCommand::new("qpdf")
        .arg(&argument)
        .arg(MINIMAL_PDF)
        .arg(directory.path().join("qpdf-out.pdf"))
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .env("FLPDF_PROGNAME", "qpdf")
        .arg(&argument)
        .arg(MINIMAL_PDF)
        .arg(directory.path().join("flpdf-out.pdf"))
        .output()
        .unwrap();

    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(flpdf.stderr, qpdf.stderr);
}

/// The `--check` dispatch now configures `update-from-json` on the same Job
/// that creates the input and runs inspection, matching qpdf's create-stage
/// update order. This test pins the plain `open <path>: <strerror>` wording
/// across that Job-owned path so future changes cannot regress the diagnostic.
#[test]
fn update_from_json_missing_file_check_matches_qpdf_11_9() {
    if skip_if_qpdf_missing() {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing-update.json");
    let argument = format!("--update-from-json={}", missing.display());

    let qpdf = ShellCommand::new("qpdf")
        .arg(&argument)
        .args(["--check", MINIMAL_PDF])
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .env("FLPDF_PROGNAME", "qpdf")
        .arg(&argument)
        .args(["--check", MINIMAL_PDF])
        .output()
        .unwrap();

    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(flpdf.stderr, qpdf.stderr);
}

#[test]
fn update_from_json_show_npages_matches_qpdf_11_9() {
    if skip_if_qpdf_missing() {
        return;
    }

    let qpdf = ShellCommand::new("qpdf")
        .arg(format!("--update-from-json={UPDATE_JSON}"))
        .args(["--show-npages", MINIMAL_PDF])
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .env("FLPDF_PROGNAME", "qpdf")
        .arg(format!("--update-from-json={UPDATE_JSON}"))
        .args(["--show-npages", MINIMAL_PDF])
        .output()
        .unwrap();

    assert!(qpdf.status.success(), "qpdf failed: {qpdf:?}");
    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(
        normalize_program_prefix(&flpdf.stdout),
        normalize_program_prefix(&qpdf.stdout)
    );
    assert_eq!(flpdf.stderr, qpdf.stderr);
}

#[test]
fn json_input_json_output_matches_qpdf_11_9() {
    if skip_if_qpdf_missing() {
        return;
    }

    let qpdf = ShellCommand::new("qpdf")
        .args(["--json-input", "--json=2", COMPLETE_JSON, "-"])
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .args(["--json-input", "--json=2", COMPLETE_JSON])
        .output()
        .unwrap();

    assert!(qpdf.status.success(), "qpdf failed: {qpdf:?}");
    assert!(flpdf.status.success(), "flpdf failed: {flpdf:?}");
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(flpdf.stderr, qpdf.stderr);
}

#[test]
fn update_from_json_json_output_matches_qpdf_11_9() {
    if skip_if_qpdf_missing() {
        return;
    }

    let qpdf = ShellCommand::new("qpdf")
        .arg(format!("--update-from-json={UPDATE_JSON}"))
        .args(["--json=2", MINIMAL_PDF, "-"])
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .arg(format!("--update-from-json={UPDATE_JSON}"))
        .args(["--json=2", MINIMAL_PDF])
        .output()
        .unwrap();

    assert!(qpdf.status.success(), "qpdf failed: {qpdf:?}");
    assert!(flpdf.status.success(), "flpdf failed: {flpdf:?}");
    assert_eq!(flpdf.stdout, qpdf.stdout);
    assert_eq!(flpdf.stderr, qpdf.stderr);
}

#[test]
fn malformed_json_matches_qpdf_status_and_does_not_create_output() {
    if skip_if_qpdf_missing() {
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let complete = temp.path().join("malformed-complete.json");
    let update = temp.path().join("malformed-update.json");
    let complete_output = temp.path().join("complete.pdf");
    let update_output = temp.path().join("update.pdf");
    fs::write(
        &complete,
        r#"{"qpdf":[{"jsonversion":2},{"obj:1 0 R":{}}]}"#,
    )
    .unwrap();
    fs::write(&update, br#"{"qpdf":["#).unwrap();

    let qpdf_complete = ShellCommand::new("qpdf")
        .args(["--json-input"])
        .arg(&complete)
        .arg(&complete_output)
        .output()
        .unwrap();
    let flpdf_complete = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .args(["--json-input"])
        .arg(&complete)
        .arg(&complete_output)
        .output()
        .unwrap();
    assert_eq!(qpdf_complete.status.code(), Some(2));
    assert_eq!(flpdf_complete.status.code(), Some(2));
    assert_eq!(
        normalize_program_prefix(&flpdf_complete.stderr),
        normalize_program_prefix(&qpdf_complete.stderr)
    );
    assert!(!complete_output.exists());

    let qpdf_update = ShellCommand::new("qpdf")
        .arg(format!("--update-from-json={}", update.display()))
        .arg(MINIMAL_PDF)
        .arg(&update_output)
        .output()
        .unwrap();
    let flpdf_update = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .arg(format!("--update-from-json={}", update.display()))
        .arg(MINIMAL_PDF)
        .arg(&update_output)
        .output()
        .unwrap();
    assert_eq!(qpdf_update.status.code(), Some(2));
    assert_eq!(flpdf_update.status.code(), Some(2));
    assert_eq!(
        normalize_program_prefix(&flpdf_update.stderr),
        normalize_program_prefix(&qpdf_update.stderr)
    );
    assert!(!update_output.exists());
}

#[test]
fn missing_json_input_matches_qpdf_and_does_not_create_output() {
    if skip_if_qpdf_missing() {
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("missing.json");
    let output = temp.path().join("missing.pdf");
    let qpdf = ShellCommand::new("qpdf")
        .args(["--json-input"])
        .arg(&input)
        .arg(&output)
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .args(["--json-input"])
        .arg(&input)
        .arg(&output)
        .output()
        .unwrap();

    assert_eq!(qpdf.status.code(), Some(2));
    assert_eq!(flpdf.status.code(), Some(2));
    assert_eq!(
        normalize_program_prefix(&flpdf.stderr),
        normalize_program_prefix(&qpdf.stderr)
    );
    assert!(!output.exists());
}

#[test]
fn update_from_json_requires_qpdf_equals_parameter_shape() {
    if skip_if_qpdf_missing() {
        return;
    }

    let qpdf = ShellCommand::new("qpdf")
        .args(["--update-from-json", UPDATE_JSON, MINIMAL_PDF, "-"])
        .output()
        .unwrap();
    let flpdf = ShellCommand::new(assert_cmd::cargo_bin!("flpdf"))
        .args(["--update-from-json", UPDATE_JSON, MINIMAL_PDF, "-"])
        .output()
        .unwrap();
    assert_eq!(qpdf.status.code(), Some(2));
    assert_eq!(flpdf.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&qpdf.stderr)
        .contains("--update-from-json must be given as --update-from-json=qpdf-json file"));
    assert!(String::from_utf8_lossy(&flpdf.stderr)
        .contains("--update-from-json must be given as --update-from-json=qpdf-json file"));
}

#[test]
fn json_create_and_update_support_qdf_output() {
    let temp = tempfile::tempdir().unwrap();
    let created = temp.path().join("created.qdf.pdf");
    let updated = temp.path().join("updated.qdf.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json-input", COMPLETE_JSON, "--qdf"])
        .arg(&created)
        .assert()
        .success();
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(format!("--update-from-json={UPDATE_JSON}"))
        .args([MINIMAL_PDF, "--qdf"])
        .arg(&updated)
        .assert()
        .success();

    // The update is applied to a file without pages, which qpdf 12.4.3's
    // check reports as an error.
    for (path, has_pages) in [(created, true), (updated, false)] {
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.windows(b"%QDF-1.0".len()).any(|w| w == b"%QDF-1.0"));
        let assert = Command::cargo_bin("flpdf")
            .unwrap()
            .args(["--check"])
            .arg(&path)
            .assert();
        if has_pages {
            assert.success();
        } else {
            assert.code(2).stderr(predicate::str::contains(
                "ERROR: file does not contain any pages",
            ));
        }
    }
}

#[test]
fn update_from_json_reaches_json_output_and_keeps_new_objects_until_rewrite() {
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(format!("--update-from-json={UPDATE_JSON}"))
        .arg(MINIMAL_PDF)
        .args(["--json=2", "--json-key=qpdf", "--json-stream-data=inline"])
        .assert()
        .success()
        .stdout(predicate::str::contains("obj:1 0 R"))
        .stdout(predicate::str::contains("/Custom"))
        .stdout(predicate::str::contains("VXBkYXRlZCBKU09OCg=="));
}

#[test]
fn update_from_json_is_applied_before_rotate() {
    let temp = tempfile::tempdir().unwrap();
    let update = temp.path().join("page-update.json");
    let output = temp.path().join("rotated.pdf");
    fs::write(
        &update,
        r#"{
  "qpdf": [
    {"jsonversion": 2},
    {"obj:3 0 R": {"value": {
      "/Contents": "7 0 R",
      "/MediaBox": [0, 0, 612, 792],
      "/Parent": "6 0 R",
      "/Resources": {"/Font": "1 0 R", "/ProcSet": ["/PDF", "/Text", "/ImageB", "/ImageC", "/ImageI"]},
      "/Rotate": 90,
      "/Trans": {},
      "/Type": "/Page"
    }}}
  ]
}"#,
    )
    .unwrap();

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(format!("--update-from-json={}", update.display()))
        .arg(ONE_PAGE_PDF)
        .args(["--rotate=+90"])
        .arg(&output)
        .assert()
        .success();

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json=2", "--json-key=qpdf"])
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::contains("/Rotate"))
        .stdout(predicate::str::contains("180"));
}

#[test]
fn update_from_json_is_applied_before_page_selection() {
    let temp = tempfile::tempdir().unwrap();
    let update = temp.path().join("page-update.json");
    let output = temp.path().join("selected.pdf");
    fs::write(
        &update,
        r#"{
  "qpdf": [
    {"jsonversion": 2},
    {"obj:3 0 R": {"value": {
      "/Contents": "7 0 R",
      "/MediaBox": [0, 0, 612, 792],
      "/Parent": "6 0 R",
      "/Resources": {"/Font": "1 0 R", "/ProcSet": ["/PDF", "/Text", "/ImageB", "/ImageC", "/ImageI"]},
      "/Rotate": 90,
      "/Trans": {},
      "/Type": "/Page"
    }}}
  ]
}"#,
    )
    .unwrap();

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(format!("--update-from-json={}", update.display()))
        .arg(ONE_PAGE_PDF)
        .args(["--pages", ".", "--"])
        .arg(&output)
        .assert()
        .success();

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json=2", "--json-key=qpdf"])
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::contains("/Rotate"))
        .stdout(predicate::str::contains("90"));
}

#[test]
fn json_input_reaches_page_tree_selection() {
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("selected.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json-input", COMPLETE_JSON, "--pages", ".", "--"])
        .arg(&output)
        .assert()
        .success();

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--show-npages"])
        .arg(&output)
        .assert()
        .success()
        .stdout(predicate::str::diff(format!("1{EOL}")));
}

#[test]
fn update_from_json_missing_file_fails_without_creating_output() {
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("should-not-exist.pdf");
    let missing = temp.path().join("missing-update.json");

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(format!("--update-from-json={}", missing.display()))
        .arg(MINIMAL_PDF)
        .arg(&output)
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("missing-update.json"));

    assert!(!output.exists());
}

/// qpdf's `checkConfiguration()` rejects an input/output pair that resolve
/// to the same file (`QUtil::same_file`, `QPDFJob.cc:627-630`) with exit 2,
/// *before* opening or writing anything — verified against live qpdf 11.9.0
/// (`qpdf --json-input samefile.json samefile.json` exits 2 and leaves the
/// file untouched). Without this guard, `--json-input` previously exited 0
/// and silently replaced the JSON source with PDF bytes.
#[test]
fn json_input_same_input_and_output_is_rejected_without_modifying_the_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("samefile.json");
    fs::copy(COMPLETE_JSON, &path).unwrap();
    let original = fs::read(&path).unwrap();

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json-input"])
        .arg(&path)
        .arg(&path)
        .assert()
        .failure()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "input file and output file are the same",
        ));

    assert_eq!(fs::read(&path).unwrap(), original);
}

/// Same guard, `--update-from-json` mode: the job document is created by
/// opening `input` as an ordinary PDF, so this exercises `open_job_pdf`'s
/// non-`--json-input` branch rather than `create_from_json`.
#[test]
fn update_from_json_same_input_and_output_is_rejected_without_modifying_the_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("samefile.pdf");
    fs::copy(MINIMAL_PDF, &path).unwrap();
    let original = fs::read(&path).unwrap();

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(format!("--update-from-json={UPDATE_JSON}"))
        .arg(&path)
        .arg(&path)
        .assert()
        .failure()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "input file and output file are the same",
        ));

    assert_eq!(fs::read(&path).unwrap(), original);
}

/// The same guard also covers an ordinary (non-JSON) rewrite: qpdf's check
/// is unconditional on `--json-input`/`--update-from-json`, and flpdf's
/// canonical writer is just as destructive reading `input` while truncating
/// `output` when they are the same file. Verified against live qpdf 11.9.0
/// (`qpdf plain.pdf plain.pdf` exits 2 and leaves the file untouched).
#[test]
fn plain_rewrite_same_input_and_output_is_rejected_without_modifying_the_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("samefile.pdf");
    fs::copy(MINIMAL_PDF, &path).unwrap();
    let original = fs::read(&path).unwrap();

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&path)
        .arg(&path)
        .assert()
        .failure()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "input file and output file are the same",
        ));

    assert_eq!(fs::read(&path).unwrap(), original);
}

/// `run_page_extraction_from_repeated_pdf` (the path taken when
/// `--json-input`/`--update-from-json` combines with `--pages`) applies
/// every spec's range to the single already-opened job document; it has no
/// way to honor a `--pages` source naming a genuinely different file, unlike
/// the ordinary (non-JSON) branch, which opens that file directly. Before
/// the fix, a lone explicit `--pages other.pdf N` (no `.` segment) never put
/// the JSON primary into the single-document-scope `distinct` check, so it
/// silently substituted the JSON primary's own page for the one requested
/// from `other.pdf`, with exit 0 and no diagnostic. `.`-only usage (the
/// documented, supported case) must keep working.
#[test]
fn json_input_pages_from_a_different_file_merges_like_qpdf() {
    // qpdf's createQPDF runs updateFromJSON/createFromJSON first and then
    // handlePageSpecs against any primary, so a page from another file is
    // merged like any other `--pages` source (`QPDFJob.cc:429-479`).
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");
    let args: Vec<String> = ["--json-input", COMPLETE_JSON, "--pages", ONE_PAGE_PDF, "1"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg("--static-id")
        .args(&args)
        .arg("--")
        .arg(&output)
        .assert()
        .success();
    assert!(output.exists());

    let qpdf_output = temp.path().join("qpdf.pdf");
    let Ok(qpdf) = std::process::Command::new("qpdf")
        .arg("--static-id")
        .args(&args)
        .arg("--")
        .arg(&qpdf_output)
        .output()
    else {
        return;
    };
    assert!(qpdf.status.success());
    #[cfg(feature = "qpdf-zlib-compat")]
    assert_eq!(
        std::fs::read(&output).unwrap(),
        std::fs::read(&qpdf_output).unwrap()
    );
}

#[test]
fn update_from_json_pages_from_a_different_file_merges_like_qpdf() {
    // qpdf's createQPDF runs updateFromJSON/createFromJSON first and then
    // handlePageSpecs against any primary, so a page from another file is
    // merged like any other `--pages` source (`QPDFJob.cc:429-479`).
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");
    let args: Vec<String> = vec![
        format!("--update-from-json={UPDATE_JSON}"),
        MINIMAL_PDF.to_owned(),
        "--pages".to_owned(),
        ONE_PAGE_PDF.to_owned(),
        "1".to_owned(),
    ];

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg("--static-id")
        .args(&args)
        .arg("--")
        .arg(&output)
        .assert()
        .success();
    assert!(output.exists());

    let qpdf_output = temp.path().join("qpdf.pdf");
    let Ok(qpdf) = std::process::Command::new("qpdf")
        .arg("--static-id")
        .args(&args)
        .arg("--")
        .arg(&qpdf_output)
        .output()
    else {
        return;
    };
    assert!(qpdf.status.success());
    #[cfg(feature = "qpdf-zlib-compat")]
    assert_eq!(
        std::fs::read(&output).unwrap(),
        std::fs::read(&qpdf_output).unwrap()
    );
}

#[test]
fn json_input_pages_using_dot_shorthand_still_succeeds() {
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("out.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json-input", COMPLETE_JSON, "--pages", ".", "1"])
        .arg("--")
        .arg(&output)
        .assert()
        .success();

    assert!(output.exists());
}

const RC4_ENCRYPTED_PDF: &str = "../../tests/fixtures/encrypted/v1-rc4-40-r2.pdf";
const RC4_USER_PASSWORD: &str = "user-v1";
const NOOP_UPDATE_JSON: &str = r#"{"qpdf":[{"jsonversion":2,"calledgetallpages":true,"pushedinheritedpageresources":false},{}]}"#;

/// qpdf treats `--check` as a read-only inspection (like
/// `--show-encryption`): an RC4/R=5 file opened with the correct password
/// is checked without `--allow-weak-crypto` and without a weak-crypto warning
/// (verified qpdf 12.4.3).
/// `--update-from-json --check` also uses this same warning-aggregation path
/// rather than the ordinary inspection route.
#[test]
fn update_from_json_check_inspects_rc4_encrypted_input_by_default() {
    let temp = tempfile::tempdir().unwrap();
    let update = temp.path().join("noop-update.json");
    fs::write(&update, NOOP_UPDATE_JSON).unwrap();

    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(format!("--update-from-json={}", update.display()))
        .args([
            "--check",
            &format!("--password={RC4_USER_PASSWORD}"),
            RC4_ENCRYPTED_PDF,
        ])
        .assert()
        // The fixture has no pages, which qpdf 12.4.3's check reports as an
        // error.
        .code(2)
        .stdout(predicate::str::contains(format!("R = 2{EOL}")))
        .stderr(predicate::str::contains("weak crypto").not());
}

/// `run_check` sets `suppress_warnings = true` so open-time repair
/// diagnostics are collected rather than delivered live, since
/// `finish_check_report` re-emits the same diagnostics from
/// `pdf.repair_diagnostics()` afterward. The JSON-update inspection path
/// previously used the default (non-suppressing) open, so each repair
/// warning printed once live and once more from the report -- doubled.
#[test]
fn update_from_json_check_does_not_duplicate_repair_warnings() {
    let temp = tempfile::tempdir().unwrap();
    let update = temp.path().join("noop-update.json");
    fs::write(&update, NOOP_UPDATE_JSON).unwrap();
    let damaged = "../../tests/fixtures/test_driver/repairable_input.pdf";

    let plain = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--check", damaged])
        .output()
        .unwrap();
    let via_update = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(format!("--update-from-json={}", update.display()))
        .args(["--check", damaged])
        .output()
        .unwrap();

    assert_eq!(plain.status.code(), Some(3));
    assert_eq!(via_update.status.code(), Some(3));
    assert_eq!(plain.stderr, via_update.stderr);
    assert_eq!(
        String::from_utf8_lossy(&plain.stderr)
            .matches("file is damaged")
            .count(),
        1
    );
}

/// `run_json_input_inspection` builds its own `QPDFJob` separately from
/// `run_check`, so `--no-warn` must be wired onto it too -- otherwise a
/// repaired `--update-from-json ... --check` input keeps printing every
/// warning despite the flag, even though the exit status is already
/// correctly suppressed-warnings-aware (status 3).
#[test]
fn update_from_json_check_no_warn_suppresses_warning_delivery() {
    let temp = tempfile::tempdir().unwrap();
    let update = temp.path().join("noop-update.json");
    fs::write(&update, NOOP_UPDATE_JSON).unwrap();
    let damaged = "../../tests/fixtures/test_driver/repairable_input.pdf";

    let via_update = Command::cargo_bin("flpdf")
        .unwrap()
        .arg("--no-warn")
        .arg(format!("--update-from-json={}", update.display()))
        .args(["--check", damaged])
        .output()
        .unwrap();

    assert_eq!(via_update.status.code(), Some(3));
    assert!(
        via_update.stderr.is_empty(),
        "--no-warn must suppress warning delivery on the JSON-update inspection route too"
    );
}
