//! Attachment dates follow qpdf's single `QUtil::pdf_time_to_qpdf_time`
//! grammar for both option validation and JSON output.

use assert_cmd::Command;
use predicates::prelude::*;
use std::path::{Path, PathBuf};

fn one_page_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/compat/one-page.pdf")
}

fn flpdf() -> Command {
    Command::cargo_bin("flpdf").expect("flpdf binary")
}

fn add_attachment(dir: &Path, date: &str) -> PathBuf {
    let attachment = dir.join("a.txt");
    std::fs::write(&attachment, b"hello").unwrap();
    let output = dir.join("with-attachment.pdf");
    flpdf()
        .arg(one_page_fixture())
        .args(["--add-attachment"])
        .arg(&attachment)
        .arg(format!("--creationdate={date}"))
        .arg(format!("--moddate={date}"))
        .args(["--", "--static-id"])
        .arg(&output)
        .assert()
        .success();
    output
}

fn attachment_dates(pdf: &Path) -> (serde_json::Value, serde_json::Value) {
    let output = flpdf()
        .args(["--json=2", "--json-key=attachments"])
        .arg(pdf)
        .output()
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let stream = &json["attachments"]["a.txt"]["streams"]["/F"];
    (
        stream["creationdate"].clone(),
        stream["modificationdate"].clone(),
    )
}

#[test]
fn json_converts_complete_pdf_dates_to_iso8601() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = add_attachment(dir.path(), "D:20240102030405-00'00'");
    let expected = serde_json::json!("2024-01-02T03:04:05Z");
    assert_eq!(attachment_dates(&pdf), (expected.clone(), expected));
}

#[test]
fn json_reports_null_for_a_date_qpdf_cannot_parse() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = add_attachment(dir.path(), "D:20240102030405Z");
    // Rewrite the stored date in place to a same-length partial date. qpdf's
    // parser requires all fourteen digits, so JSON reports null rather than
    // filling in defaults.
    let bytes = std::fs::read(&pdf).unwrap();
    let needle = b"(D:20240102030405Z)";
    let replacement = b"(D:2024)           ";
    let mut patched = Vec::with_capacity(bytes.len());
    let mut rest = bytes.as_slice();
    let mut replaced = 0;
    while let Some(index) = rest
        .windows(needle.len())
        .position(|window| window == needle)
    {
        patched.extend_from_slice(&rest[..index]);
        patched.extend_from_slice(replacement);
        rest = &rest[index + needle.len()..];
        replaced += 1;
    }
    patched.extend_from_slice(rest);
    assert!(replaced >= 1, "attachment date not found in output");
    std::fs::write(&pdf, patched).unwrap();
    assert_eq!(
        attachment_dates(&pdf),
        (serde_json::Value::Null, serde_json::Value::Null)
    );
}

#[test]
fn job_json_rejects_an_invalid_attachment_date_like_argv() {
    let dir = tempfile::tempdir().unwrap();
    let attachment = dir.path().join("a.txt");
    std::fs::write(&attachment, b"hello").unwrap();
    for key in ["creationdate", "moddate"] {
        let job = dir.path().join(format!("{key}.json"));
        let json = serde_json::json!({
            "inputFile": one_page_fixture(),
            "outputFile": dir.path().join("out.pdf"),
            "addAttachment": [{ "file": attachment, key: "D:2024" }],
        });
        std::fs::write(&job, json.to_string()).unwrap();
        flpdf()
            .arg(format!("--job-json-file={}", job.display()))
            .assert()
            .code(2)
            .stderr(predicate::str::contains(
                "D:2024 is not a valid PDF timestamp",
            ));
    }
}

#[test]
fn argv_rejects_a_timezone_without_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let attachment = dir.path().join("a.txt");
    std::fs::write(&attachment, b"hello").unwrap();
    flpdf()
        .arg(one_page_fixture())
        .arg("--add-attachment")
        .arg(&attachment)
        .arg("--moddate=D:20240102030405+09")
        .arg("--")
        .arg(dir.path().join("out.pdf"))
        .assert()
        .code(2)
        .stderr(predicate::str::contains(
            "D:20240102030405+09 is not a valid PDF timestamp",
        ));
}
