//! qpdf 12.4.4 parity for the behaviour that changed from 12.4.3.
//!
//! Each case in `tests/fixtures/qpdf1244/cases.json` runs in a scratch copy of
//! the fixture directory; its exit status, stdout and stderr are qpdf
//! 12.4.4's (see the fixture's `generate.py`).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf1244")
}

fn read_text(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap())
        .unwrap()
        .replace("\r\n", "\n")
}

#[test]
fn changed_behaviour_matches_qpdf_12_4_4() {
    let cases: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&read_text(&fixture_dir().join("cases.json"))).unwrap();
    assert!(!cases.is_empty());
    let scratch = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(fixture_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "pdf") {
            std::fs::copy(&path, scratch.path().join(path.file_name().unwrap())).unwrap();
        }
    }
    for (case, args) in &cases {
        let args: Vec<&str> = args
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .collect();
        let output = Command::cargo_bin("flpdf")
            .expect("flpdf should build")
            .current_dir(scratch.path())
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

/// qpdf 12.4.4 writes the `--replace-input` output to an unpredictable
/// temporary name that it creates exclusively, so a symbolic link planted at
/// the old fixed name is not written through.
#[cfg(unix)]
#[test]
fn replace_input_does_not_write_through_a_planted_link() {
    let scratch = tempfile::tempdir().unwrap();
    let input = scratch.path().join("auto-symlink.pdf");
    std::fs::copy(fixture_dir().join("issue-3v42e.pdf"), &input).unwrap();
    let target = scratch.path().join("auto-symlink-target");
    std::fs::write(&target, "untouched\n").unwrap();
    std::os::unix::fs::symlink(&target, scratch.path().join("auto-symlink.pdf.~qpdf-temp#"))
        .unwrap();
    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .current_dir(scratch.path())
        .args(["--replace-input", "./auto-symlink.pdf"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched\n");
    let leftovers: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("auto-symlink.pdf.~qpdf-temp#") && name.len() > 28)
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

/// The temporary file is created exclusively: an existing file at the chosen
/// name is an error, not something to overwrite. The name is random, so the
/// collision is provoked by making the directory read-only instead.
#[cfg(unix)]
#[test]
fn replace_input_reports_a_temporary_file_that_cannot_be_created() {
    use std::os::unix::fs::PermissionsExt;
    if nix_is_root() {
        eprintln!("skipping: root can create files in a read-only directory");
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    let input = scratch.path().join("in.pdf");
    std::fs::copy(fixture_dir().join("issue-3v42e.pdf"), &input).unwrap();
    std::fs::set_permissions(scratch.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .current_dir(scratch.path())
        .env("FLPDF_PROGNAME", "qpdf")
        .args(["--replace-input", "in.pdf"])
        .output()
        .unwrap();
    std::fs::set_permissions(scratch.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("qpdf: create in.pdf.~qpdf-temp#")
            && stderr.ends_with("#: Permission denied\n"),
        "{stderr}"
    );
}

#[cfg(unix)]
fn nix_is_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|output| output.stdout.starts_with(b"0\n"))
}
