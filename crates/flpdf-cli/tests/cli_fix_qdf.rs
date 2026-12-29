//! qpdf 12.4.3 parity for the `fix-qdf` tool surface: `flpdf` run under the
//! program name `fix-qdf`, and the `fix-qdf` subcommand.

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qdf-fix")
}

/// The flpdf binary under the name `fix-qdf`, as qpdf installs its tool.
///
/// On Unix this is a symbolic link: copying the binary and running the copy
/// races with other tests' child processes that briefly hold the new file
/// open for writing (`ETXTBSY`).
fn fix_qdf_binary(dir: &Path) -> PathBuf {
    let source = assert_cmd::cargo::cargo_bin("flpdf");
    #[cfg(unix)]
    {
        let target = dir.join("fix-qdf");
        std::os::unix::fs::symlink(source, &target).expect("link flpdf as fix-qdf");
        target
    }
    #[cfg(not(unix))]
    {
        let target = dir.join("fix-qdf.exe");
        std::fs::copy(source, &target).expect("copy flpdf as fix-qdf");
        target
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

#[test]
fn writes_the_named_output_file() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("a.pdf");
    let result = Command::new(fix_qdf_binary(dir.path()))
        .arg(fixtures().join("corrupt-objstm.qdf"))
        .arg(&output)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0), "{}", text(&result.stderr));
    assert!(result.stdout.is_empty());
    assert_eq!(
        std::fs::read(output).unwrap(),
        std::fs::read(fixtures().join("corrupt-objstm.golden.qdf")).unwrap()
    );
}

#[test]
fn reads_standard_input_and_writes_standard_output() {
    let dir = tempfile::tempdir().unwrap();
    let result = Command::new(fix_qdf_binary(dir.path()))
        .write_stdin(std::fs::read(fixtures().join("corrupt-objstm.qdf")).unwrap())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0), "{}", text(&result.stderr));
    assert_eq!(
        result.stdout,
        std::fs::read(fixtures().join("corrupt-objstm.golden.qdf")).unwrap()
    );
}

#[test]
fn the_subcommand_takes_the_same_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("a.pdf");
    let result = Command::cargo_bin("flpdf")
        .unwrap()
        .arg("fix-qdf")
        .arg(fixtures().join("corrupt-objstm.qdf"))
        .arg(&output)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0), "{}", text(&result.stderr));
    assert_eq!(
        std::fs::read(output).unwrap(),
        std::fs::read(fixtures().join("corrupt-objstm.golden.qdf")).unwrap()
    );
}

#[test]
fn reports_files_it_cannot_open() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing").join("potato.pdf");
    let binary = fix_qdf_binary(dir.path());
    let result = Command::new(&binary).arg(&missing).output().unwrap();
    assert_eq!(result.status.code(), Some(2));
    let stderr = text(&result.stderr);
    assert!(
        stderr.starts_with(&format!("fix-qdf: error: open {}: ", missing.display())),
        "{stderr}"
    );

    let result = Command::new(&binary)
        .arg(fixtures().join("corrupt-objstm.qdf"))
        .arg(&missing)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    let stderr = text(&result.stderr);
    assert!(
        stderr.starts_with(&format!("fix-qdf: error: open {}: ", missing.display())),
        "{stderr}"
    );
}

#[test]
fn usage_and_version() {
    let dir = tempfile::tempdir().unwrap();
    let usage = "Usage: fix-qdf [infilename [outfilename]]\n\
                 infilename defaults to standard input\n\
                 outfilename defaults to standard output\n";
    // qpdf prints the usage and then reads standard input.
    let binary = fix_qdf_binary(dir.path());
    for args in [&["--help"][..], &["a", "b", "c"][..]] {
        let result = Command::new(&binary)
            .args(args)
            .write_stdin(Vec::new())
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(0), "{args:?}");
        assert_eq!(text(&result.stderr), usage, "{args:?}");
        assert!(result.stdout.is_empty(), "{args:?}");
    }
    let result = Command::new(&binary).arg("--version").output().unwrap();
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        text(&result.stdout),
        format!("fix-qdf from qpdf version {}\n", flpdf::qpdf_version())
    );
}

#[test]
fn a_failed_run_leaves_what_qpdf_had_flushed() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bad.qdf");
    let output = dir.path().join("out.pdf");
    let source = std::fs::read(fixtures().join("corrupt-objstm-big.golden.qdf")).unwrap();
    let header = b"2 0 obj\n";
    let at = source
        .windows(header.len())
        .position(|window| window == header)
        .unwrap();
    let mut bad = source.clone();
    bad[at] = b'9';
    std::fs::write(&input, bad).unwrap();
    let result = Command::new(fix_qdf_binary(dir.path()))
        .current_dir(dir.path())
        .arg("bad.qdf")
        .arg("out.pdf")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(text(&result.stderr), "bad.qdf:916: expected object 302\n");
    // qpdf 12.4.3 exits before its std::ofstream flushes its buffer.
    assert_eq!(
        std::fs::read(output).unwrap(),
        std::fs::read(fixtures().join("qpdf12/cli-partial-output.pdf")).unwrap()
    );
}
