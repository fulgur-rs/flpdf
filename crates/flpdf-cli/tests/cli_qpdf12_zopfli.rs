//! qpdf 12.4.3 parity for a build without zopfli: `--zopfli`, the
//! `QPDF_ZOPFLI` environment check before writing, and zlib-flate's
//! `--_zopfli` query. The expected text is what qpdf 12.4.3 built without
//! zopfli prints (`Pl_Flate.cc:358-381`, `QPDFJob_argv.cc:109-129`,
//! `zlib-flate.cc:51-65`).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

const WARNING: &str = "QPDF_ZOPFLI is set, but libqpdf was not built with zopfli support\n\
Set QPDF_ZOPFLI=silent to suppress this warning and use zopfli when available.\n";

fn minimal_pdf() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/compat/one-page.pdf")
}

fn qpdf(zopfli: Option<&str>, args: &[&str]) -> std::process::Output {
    let mut command = Command::cargo_bin("flpdf").expect("flpdf should build");
    command
        .env("FLPDF_PROGNAME", "qpdf")
        .env_remove("QPDF_ZOPFLI");
    if let Some(value) = zopfli {
        command.env("QPDF_ZOPFLI", value);
    }
    command.args(args).output().expect("flpdf should spawn")
}

fn zlib_flate(zopfli: Option<&str>, args: &[&str]) -> std::process::Output {
    let mut command = Command::cargo_bin("zlib-flate").expect("zlib-flate should build");
    command.env_remove("QPDF_ZOPFLI");
    if let Some(value) = zopfli {
        command.env("QPDF_ZOPFLI", value);
    }
    command
        .args(args)
        .write_stdin(b"hello hello hello\n".as_slice())
        .output()
        .expect("zlib-flate should spawn")
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

#[test]
fn zopfli_option_reports_missing_support() {
    for value in [None, Some("force")] {
        let output = qpdf(value, &["--zopfli"]);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(stderr(&output), "zopfli support is not enabled\n");
    }
}

#[test]
fn writing_checks_qpdf_zopfli() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.pdf");
    let input = minimal_pdf();
    let args = [input.to_str().unwrap(), out.to_str().unwrap()];

    for value in [None, Some("disabled"), Some("silent")] {
        let output = qpdf(value, &args);
        assert_eq!(output.status.code(), Some(0), "{value:?}");
        assert_eq!(stderr(&output), "", "{value:?}");
    }

    let output = qpdf(Some("on"), &args);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(
        stderr(&output),
        format!(
            "{WARNING}qpdf: operation succeeded with warnings; resulting file may have some problems\n"
        )
    );
    assert!(out.exists());

    let output = qpdf(Some("force"), &args);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "qpdf: QPDF_ZOPFLI=force, and zopfli support is not enabled\n"
    );

    // Inspection writes nothing, so qpdf does not check the variable.
    let output = qpdf(Some("force"), &["--show-npages", input.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "1");
}

#[test]
fn zlib_flate_reports_and_checks_zopfli() {
    for value in [None, Some("disabled"), Some("force")] {
        let output = zlib_flate(value, &["--_zopfli"]);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), "00");
    }

    for value in [None, Some("disabled"), Some("silent")] {
        let output = zlib_flate(value, &["-compress"]);
        assert_eq!(output.status.code(), Some(0), "{value:?}");
        assert_eq!(stderr(&output), "", "{value:?}");
        assert!(!output.stdout.is_empty());
    }

    let output = zlib_flate(Some("other"), &["-compress"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), WARNING);
    assert!(!output.stdout.is_empty());

    let output = zlib_flate(Some("force"), &["-compress"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "zlib-flate: QPDF_ZOPFLI=force, and zopfli support is not enabled\n"
    );
    assert!(output.stdout.is_empty());
}
