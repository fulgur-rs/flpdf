//! qpdf 12.4.3 argument checks: parameters on bare options, `to_int` levels,
//! and one password per `--pages` file.

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn usage(message: &str) -> String {
    format!(
        "\nqpdf: {message}\n\nFor help:\n  qpdf --help=usage       usage information\n  \
qpdf --help=topic       help on a topic\n  qpdf --help=--option    help on an option\n  \
qpdf --help             general help and a topic list\n\n"
    )
}

fn run(args: &[&str], dir: &Path) -> (Option<i32>, String, String) {
    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .env("FLPDF_PROGNAME", "qpdf")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
    )
}

/// Each case's message is what qpdf 12.4.3 prints for the same arguments.
#[test]
fn usage_errors_match_qpdf_12() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["minimal.pdf", "a.pdf", "b.pdf"] {
        std::fs::copy(
            fixtures().join("compat/one-page.pdf"),
            dir.path().join(name),
        )
        .unwrap();
    }
    let cases: &[(&[&str], &str)] = &[
        (
            &["--qdf=false", "minimal.pdf"],
            "--qdf does not take a parameter, but \"false\" was given",
        ),
        (
            &["-qdf=x", "minimal.pdf"],
            "--qdf does not take a parameter, but \"x\" was given",
        ),
        (
            &["--qdf=", "minimal.pdf"],
            "--qdf does not take a parameter, but \"\" was given",
        ),
        (
            &[
                "minimal.pdf",
                "--encrypt",
                "--bits=256",
                "--force-R5=y",
                "--",
                "a.pdf",
            ],
            "--force-R5 does not take a parameter, but \"y\" was given",
        ),
        (
            &[
                "minimal.pdf",
                "--encrypt",
                "--bits=128",
                "--force-V4=1",
                "--",
            ],
            "--force-V4 does not take a parameter, but \"1\" was given",
        ),
        (
            &[
                "minimal.pdf",
                "--encrypt",
                "--bits=128",
                "--cleartext-metadata=1",
                "--",
            ],
            "--cleartext-metadata does not take a parameter, but \"1\" was given",
        ),
        (
            &["minimal.pdf", "--add-attachment", "x", "--replace=1", "--"],
            "--replace does not take a parameter, but \"1\" was given",
        ),
        (
            &["--global", "--no-default-limits=1", "--"],
            "--no-default-limits does not take a parameter, but \"1\" was given",
        ),
        (
            &["--version=1"],
            "--version does not take a parameter, but \"1\" was given",
        ),
        (
            &["--copyright="],
            "--copyright does not take a parameter, but \"\" was given",
        ),
        (
            &["--show-crypto=x"],
            "--show-crypto does not take a parameter, but \"x\" was given",
        ),
        (
            &["--job-json-help=1"],
            "--job-json-help does not take a parameter, but \"1\" was given",
        ),
        (
            &["--completion-bash=1"],
            "--completion-bash does not take a parameter, but \"1\" was given",
        ),
        (
            &["--compression-level=false", "minimal.pdf"],
            "invalid compression-level: must be a number between 1 and 9",
        ),
        (
            &["--compression-level=9junk", "minimal.pdf"],
            "invalid compression-level: must be a number between 1 and 9",
        ),
        (
            &["--compression-level=10", "minimal.pdf"],
            "invalid compression-level: must be a number between 1 and 9",
        ),
        (
            &[
                "--pages",
                ".",
                "--password=z",
                "--range=1",
                ".",
                "--password=y",
                "--range=2",
                "--",
            ],
            "different --password already specified for this file",
        ),
        (
            &[
                "minimal.pdf",
                "--pages",
                "a.pdf",
                "--password=z",
                "b.pdf",
                "a.pdf",
                "--password=y",
                "--",
                "out.pdf",
            ],
            "different --password already specified for this file",
        ),
        (
            &[
                "minimal.pdf",
                "--pages",
                ".",
                "--password=z",
                "minimal.pdf",
                "--password=y",
                "--",
                "out.pdf",
            ],
            "different --password already specified for this file",
        ),
    ];
    for (args, message) in cases {
        let (code, stdout, stderr) = run(args, dir.path());
        assert_eq!(code, Some(2), "{args:?}: {stderr}");
        assert_eq!(stdout, "", "{args:?}");
        assert_eq!(stderr, usage(message), "{args:?}");
    }
}

/// qpdf 12.4.3 accepts the same password again for the same file, and the
/// level `to_int` accepts leading white space and a sign.
#[test]
fn accepted_forms_match_qpdf_12() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["minimal.pdf", "a.pdf", "b.pdf"] {
        std::fs::copy(
            fixtures().join("compat/one-page.pdf"),
            dir.path().join(name),
        )
        .unwrap();
    }
    for args in [
        &["--compression-level= +5", "minimal.pdf", "out.pdf"][..],
        &[
            "minimal.pdf",
            "--pages",
            ".",
            "--password=z",
            "--range=1",
            ".",
            "--password=z",
            "--range=1",
            "--",
            "out.pdf",
        ],
    ] {
        let (code, _, stderr) = run(args, dir.path());
        assert_eq!(code, Some(0), "{args:?}: {stderr}");
    }
}

/// Every selection of a file opens it with the file's one password, as
/// qpdf 12.4.3's shared `Input` does: the first selection gives none.
#[test]
fn a_later_page_password_opens_every_selection_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let encrypted = fixtures().join("compat/encrypted-r4-three-page.pdf");
    let output = dir.path().join("out.pdf");
    let (code, _, stderr) = run(
        &[
            "--empty",
            "--pages",
            encrypted.to_str().unwrap(),
            "1",
            encrypted.to_str().unwrap(),
            "--password=wrong",
            "2",
            "--",
            output.to_str().unwrap(),
        ],
        dir.path(),
    );
    assert_eq!(code, Some(2));
    assert_eq!(
        stderr,
        format!("qpdf: {}: invalid password\n", encrypted.display())
    );
}

/// The job JSON `pages` handlers run the same password check
/// (`QPDFJob_json.cc:484-511`).
#[test]
fn job_json_pages_share_one_password_per_file() {
    let dir = tempfile::tempdir().unwrap();
    let job = dir.path().join("job.json");
    std::fs::write(
        &job,
        r#"{"inputFile":"minimal.pdf","outputFile":"out.pdf","pages":[{"file":"a.pdf","password":"z"},{"file":"a.pdf","password":"y","range":"x"}]}"#,
    )
    .unwrap();
    let argument = format!("--job-json-file={}", job.display());
    let (code, _, stderr) = run(&[&argument], dir.path());
    assert_eq!(code, Some(2));
    assert_eq!(
        stderr,
        usage(&format!(
            "error with job-json file {}: different --password already specified for this \
             file\nRun qpdf --job-json-help for information on the file format.",
            job.display()
        ))
    );
}
