//! qpdf 12.4.3 parity for `SOURCE_DATE_EPOCH`.
//!
//! With the variable set, qpdf seeds the trailer /ID from it instead of the
//! clock, writes a deterministic /ID when it can, and dates new attachments
//! with it in UTC. The expected files in `tests/fixtures/qpdf12-sde` are
//! qpdf 12.4.3 output (see the fixture's README).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

const EPOCH: &str = "1612969439";

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf12-sde")
}

fn scratch() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("scratch directory");
    std::fs::copy(fixture_dir().join("in.pdf"), dir.path().join("in.pdf")).expect("copy input");
    dir
}

fn flpdf(dir: &Path, epoch: Option<&str>, args: &[&str]) -> std::process::Output {
    let mut command = Command::cargo_bin("flpdf").expect("flpdf should build");
    command
        .current_dir(dir)
        // qpdf names itself in its messages and its usage help.
        .env("FLPDF_PROGNAME", "qpdf")
        .env_remove("SOURCE_DATE_EPOCH")
        .args(args);
    if let Some(epoch) = epoch {
        command.env("SOURCE_DATE_EPOCH", epoch);
    }
    command.output().expect("flpdf should spawn")
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

#[test]
fn writes_the_same_file_as_qpdf_12() {
    let dir = scratch();
    let output = flpdf(
        dir.path(),
        Some(EPOCH),
        &["--stream-data=preserve", "in.pdf", "out.pdf"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        std::fs::read(dir.path().join("out.pdf")).unwrap(),
        std::fs::read(fixture_dir().join("expected-sde.pdf")).unwrap()
    );
}

#[test]
fn writes_the_same_linearized_file_as_qpdf_12() {
    let dir = scratch();
    let output = flpdf(
        dir.path(),
        Some(EPOCH),
        &["--stream-data=preserve", "--linearize", "in.pdf", "out.pdf"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        std::fs::read(dir.path().join("out.pdf")).unwrap(),
        std::fs::read(fixture_dir().join("expected-sde-linearized.pdf")).unwrap()
    );
}

#[test]
fn source_date_epoch_makes_the_id_deterministic() {
    let dir = scratch();
    for name in ["a.pdf", "b.pdf"] {
        let output = flpdf(dir.path(), Some(EPOCH), &["in.pdf", name]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    }
    let output = flpdf(dir.path(), None, &["--deterministic-id", "in.pdf", "c.pdf"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let a = std::fs::read(dir.path().join("a.pdf")).unwrap();
    assert_eq!(a, std::fs::read(dir.path().join("b.pdf")).unwrap());
    assert_eq!(a, std::fs::read(dir.path().join("c.pdf")).unwrap());
}

#[test]
fn encrypted_output_is_reproducible_with_source_date_epoch() {
    let dir = scratch();
    let mut outputs = Vec::new();
    for _ in 0..2 {
        let output = flpdf(
            dir.path(),
            Some(EPOCH),
            &[
                "--allow-weak-crypto",
                "--encrypt",
                "--bits=128",
                "--use-aes=n",
                "--",
                "in.pdf",
                "out.pdf",
            ],
        );
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        outputs.push(std::fs::read(dir.path().join("out.pdf")).unwrap());
    }
    assert_eq!(outputs[0], outputs[1]);
}

#[test]
fn rejects_an_invalid_source_date_epoch() {
    let dir = scratch();
    for value in ["potato", "-1", "99999999999999999999"] {
        let output = flpdf(dir.path(), Some(value), &["in.pdf", "out.pdf"]);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(
            stderr(&output),
            format!("qpdf: invalid value for SOURCE_DATE_EPOCH: {value}\n")
        );
    }
}

#[test]
fn an_empty_source_date_epoch_counts_as_unset() {
    let dir = scratch();
    let output = flpdf(dir.path(), Some(""), &["in.pdf", "out.pdf"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn dates_new_attachments_from_source_date_epoch() {
    let dir = scratch();
    let output = flpdf(
        dir.path(),
        Some(EPOCH),
        &[
            "--stream-data=preserve",
            "in.pdf",
            "--add-attachment",
            "in.pdf",
            "--",
            "out.pdf",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let output = flpdf(
        dir.path(),
        None,
        &["--list-attachments", "--verbose", "out.pdf"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let expected = std::fs::read_to_string(fixture_dir().join("expected-attachments.txt"))
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        expected
    );
}

#[test]
fn deterministic_id_rejects_encrypted_output() {
    let dir = scratch();
    let usage = "qpdf: the deterministic-id option is incompatible with encrypted output files";
    for args in [
        &["--deterministic-id", "--encrypt", "--"][..],
        &["--encrypt", "u", "o", "256", "--", "--deterministic-id"][..],
        &["--deterministic-id", "--copy-encryption=in.pdf"][..],
        &["--copy-encryption=in.pdf", "--deterministic-id"][..],
    ] {
        let output = flpdf(dir.path(), None, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            stderr(&output).contains(usage),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn deterministic_id_with_preserved_encryption_fails_at_write() {
    let dir = scratch();
    let output = flpdf(
        dir.path(),
        None,
        &["--encrypt", "u", "o", "256", "--", "in.pdf", "enc.pdf"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let output = flpdf(
        dir.path(),
        None,
        &["--deterministic-id", "--password=u", "enc.pdf", "out.pdf"],
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "qpdf: QPDFWriter: unable to generated a deterministic ID because the file to be \
         written is encrypted (even though the file may not require a password)\n"
    );
}
