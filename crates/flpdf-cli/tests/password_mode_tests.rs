use assert_cmd::Command;
use flpdf::{EncryptParams, Pdf, PdfWriter};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

#[path = "support/eol.rs"]
mod eol;
use eol::EOL;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/encrypted")
        .join(name)
}

fn check_cmd(fixture_name: &str, password: &str, mode: Option<&str>) -> Command {
    let mut cmd = Command::cargo_bin("flpdf").unwrap();
    cmd.arg("check").arg(fixture(fixture_name));
    cmd.arg(format!("--password={password}"));
    if let Some(mode) = mode {
        cmd.arg(format!("--password-mode={mode}"));
    }
    cmd
}

fn encrypted_fixture_with_password(password: &[u8]) -> Vec<u8> {
    let input_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minimal.pdf");
    let input = fs::read(input_path).unwrap();
    let mut pdf = Pdf::open(Cursor::new(input)).unwrap();
    let mut writer = PdfWriter::new(&mut pdf);
    writer.set_encryption_parameters(EncryptParams::v5_r6(password.to_vec(), b"owner".to_vec()));
    writer.set_output_memory().unwrap();
    writer.write().unwrap();
    writer.get_buffer().unwrap()
}

fn encrypted_v4_fixture_with_password(password: &[u8]) -> Vec<u8> {
    let input_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minimal.pdf");
    let input = fs::read(input_path).unwrap();
    let mut pdf = Pdf::open(Cursor::new(input)).unwrap();
    let mut writer = PdfWriter::new(&mut pdf);
    writer.set_encryption_parameters(EncryptParams::v4_aes128(
        password.to_vec(),
        b"owner".to_vec(),
    ));
    writer.set_output_memory().unwrap();
    writer.write().unwrap();
    writer.get_buffer().unwrap()
}

#[test]
fn verbose_password_recovery_reports_the_qpdf_retry_message() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("encrypted.pdf");
    fs::write(&input, encrypted_v4_fixture_with_password(b"caf\xe9")).unwrap();

    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--show-encryption", "--verbose", "--password=café"])
        .arg(&input)
        .output()
        .unwrap();
    let mut combined = output.stdout;
    combined.extend_from_slice(&output.stderr);
    let message = format!(
        "flpdf: supplied password didn't work; trying other passwords based on interpreting password with different string encodings{EOL}"
    )
    .into_bytes();

    assert!(output.status.success());
    assert_eq!(
        combined
            .windows(message.len())
            .filter(|window| *window == message.as_slice())
            .count(),
        1,
        "qpdf retry message must be emitted exactly once: {:?}",
        String::from_utf8_lossy(&combined)
    );
}

#[test]
fn rewrite_verbose_password_recovery_reports_the_qpdf_retry_message() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("encrypted.pdf");
    let output_path = temp.path().join("out.pdf");
    fs::write(&input, encrypted_v4_fixture_with_password(b"caf\xe9")).unwrap();

    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--verbose", "--password=café"])
        .arg(&input)
        .arg(&output_path)
        .output()
        .unwrap();
    let mut combined = output.stdout;
    combined.extend_from_slice(&output.stderr);
    let message = format!(
        "flpdf: supplied password didn't work; trying other passwords based on interpreting password with different string encodings{EOL}"
    )
    .into_bytes();

    assert!(output.status.success());
    assert_eq!(
        combined
            .windows(message.len())
            .filter(|window| *window == message.as_slice())
            .count(),
        1,
        "the rewrite subcommand must carry --verbose to the retry boundary: {:?}",
        String::from_utf8_lossy(&combined)
    );
}

#[test]
fn suppressed_password_recovery_does_not_report_a_retry_message() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("encrypted.pdf");
    fs::write(&input, encrypted_v4_fixture_with_password(b"caf\xe9")).unwrap();

    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--show-encryption",
            "--verbose",
            "--suppress-password-recovery",
            "--password=café",
        ])
        .arg(&input)
        .output()
        .unwrap();
    let mut combined = output.stdout;
    combined.extend_from_slice(&output.stderr);

    assert!(output.status.success());
    assert!(!String::from_utf8_lossy(&combined).contains("trying other"));
}

#[cfg(unix)]
#[test]
fn top_level_encrypt_unicode_mode_rejects_invalid_utf8_password() {
    use std::os::unix::ffi::OsStringExt;

    let temp = tempfile::tempdir().unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minimal.pdf");
    let output = temp.path().join("encrypted.pdf");
    let invalid_password = std::ffi::OsString::from_vec(b"bad\xff".to_vec());

    let result = Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--password-mode=unicode",
            "--allow-weak-crypto",
            "--encrypt",
        ])
        .arg(invalid_password)
        .args(["owner", "128", "--"])
        .arg(input)
        .arg(output)
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(2));
    assert_eq!(
        result.stderr,
        b"flpdf: supplied password is not valid UTF-8\n"
    );
}

#[test]
fn top_level_encrypt_unicode_mode_round_trips_transcodable_non_ascii_password() {
    // Regression test for the CLI's ordinary/rewrite write path
    // double-normalizing encryption passwords: `main.rs`'s
    // `writer_configuration` helper transcoded "café" to single-byte PDFDoc
    // bytes once, then `Job::write_qpdf`'s own write stage transcoded
    // the (already single-byte, non-UTF-8) result a second time and
    // rejected it as invalid UTF-8, so `--encrypt` failed for any password
    // requiring real transcoding (an all-ASCII password never exercised the
    // bug, since transcoding is then a no-op and idempotent). Verified
    // byte-identical against `qpdf --password-mode=unicode
    // --allow-weak-crypto --encrypt café owner 128` (qpdf 11.9.0).
    let temp = tempfile::tempdir().unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minimal.pdf");
    let output = temp.path().join("encrypted.pdf");

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--password-mode=unicode",
            "--allow-weak-crypto",
            "--encrypt",
            "café",
            "owner",
            "128",
            "--",
        ])
        .arg(&input)
        .arg(&output)
        .assert()
        .success()
        .stderr("");

    let show = Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--show-encryption",
            "--verbose",
            "--password=café",
            "--password-mode=unicode",
        ])
        .arg(&output)
        .output()
        .unwrap();

    assert_eq!(show.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&show.stdout);
    assert!(stdout.contains("Supplied password is user password"));
}

#[test]
fn auto_password_warning_precedes_weak_crypto_refusal() {
    let temp = tempfile::tempdir().unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minimal.pdf");
    let output = temp.path().join("encrypted.pdf");

    let result = Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--password-mode=auto",
            "--encrypt",
            "日本",
            "owner",
            "128",
            "--",
        ])
        .arg(input)
        .arg(output)
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(2));
    let expected = format!(
        "flpdf: WARNING: supplied password looks like a Unicode password with characters not allowed in passwords for 40-bit and 128-bit encryption; most readers will not be able to open this file with the supplied password. (Use --password-mode=bytes to suppress this warning and use the password anyway.){EOL}\
flpdf: refusing to write a file with RC4, a weak cryptographic algorithm{EOL}\
Please use 256-bit keys for better security.{EOL}\
Pass --allow-weak-crypto to enable writing insecure files.{EOL}\
See also https://qpdf.readthedocs.io/en/stable/weak-crypto.html{EOL}\
flpdf: refusing to write a file with weak crypto{EOL}"
    );
    assert_eq!(result.stderr, expected.as_bytes());
}

#[test]
fn auto_mode_authenticates_composed_nfc_password() {
    // The fixture was qpdf-encrypted with user password "café" (NFC composed).
    check_cmd("v5-aes-256-r6-utf8.pdf", "café", None)
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn verbose_auto_password_conversion_reports_qpdf_info() {
    let temp = tempfile::tempdir().unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minimal.pdf");
    let output = temp.path().join("encrypted.pdf");
    let result = Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--verbose",
            "--allow-weak-crypto",
            "--encrypt",
            "café",
            "owner",
            "128",
            "--",
        ])
        .arg(input)
        .arg(&output)
        .output()
        .unwrap();

    assert!(result.status.success());
    let expected = format!(
        "flpdf: automatically converting Unicode password to single-byte encoding as required for 40-bit or 128-bit encryption{EOL}"
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains(&expected));
}

#[test]
fn unicode_mode_reads_non_utf8_password_file_as_raw_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("encrypted.pdf");
    let password_file = temp.path().join("password.bin");
    let password = b"\xff\xfeA";
    fs::write(&input, encrypted_fixture_with_password(password)).unwrap();
    fs::write(&password_file, password).unwrap();

    Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "check",
            "--password-mode=unicode",
            &format!("--password-file={}", password_file.display()),
        ])
        .arg(&input)
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

/// qpdf's `getTrimmedUserPassword()`/`QPDFJob::showEncryption` report the raw
/// authenticated password bytes verbatim; a password read from
/// `--password-file` can be non-UTF-8. The CLI must not lossy-convert those
/// bytes (which would replace them with U+FFFD) when rendering the
/// `--show-encryption` report.
#[test]
fn top_level_show_encryption_preserves_non_utf8_password_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("encrypted.pdf");
    let password_file = temp.path().join("password.bin");
    let password = b"\xff\xfeA";
    fs::write(&input, encrypted_fixture_with_password(password)).unwrap();
    fs::write(&password_file, password).unwrap();

    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .args([
            "--show-encryption",
            "--password-mode=unicode",
            &format!("--password-file={}", password_file.display()),
        ])
        .arg(&input)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "show-encryption must succeed with the correct (non-UTF8) password: {:?}",
        output.status
    );
    let mut needle = b"User password = \xff\xfeA".to_vec();
    needle.extend_from_slice(EOL.as_bytes());
    assert!(
        output
            .stdout
            .windows(needle.len())
            .any(|window| window == needle),
        "the raw password bytes must appear verbatim in the report, not \
         lossy-converted to U+FFFD replacement characters: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn explicit_unicode_mode_authenticates_composed_password() {
    check_cmd("v5-aes-256-r6-utf8.pdf", "café", Some("unicode"))
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn unicode_mode_preserves_decomposed_password_bytes() {
    // qpdf 11.9.0 validates UTF-8 in Unicode mode but does not apply SASLprep
    // or NFC normalization. The decomposed bytes therefore do not match the
    // fixture encrypted with composed "café".
    check_cmd("v5-aes-256-r6-utf8.pdf", "cafe\u{301}", Some("unicode"))
        .assert()
        .failure();
}

#[test]
fn bytes_mode_does_not_normalize_decomposed_password() {
    // The raw decomposed UTF-8 bytes do not match the fixture's composed key.
    check_cmd("v5-aes-256-r6-utf8.pdf", "cafe\u{301}", Some("bytes"))
        .assert()
        .failure();
}

#[test]
fn hex_bytes_mode_decodes_password() {
    // Composed UTF-8 "café" = 0x63 0x61 0x66 0xC3 0xA9.
    check_cmd("v5-aes-256-r6-utf8.pdf", "636166c3a9", Some("hex-bytes"))
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn hex_bytes_mode_tolerates_whitespace_separators() {
    check_cmd(
        "v5-aes-256-r6-utf8.pdf",
        "63 61 66 c3 a9",
        Some("hex-bytes"),
    )
    .assert()
    .code(2)
    .stderr(predicates::str::contains(
        "ERROR: file does not contain any pages",
    ));
}

#[test]
fn auto_mode_is_regression_free_for_ascii_password() {
    check_cmd("v5-aes-256-r6.pdf", "user-v5-r6", None)
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn bytes_mode_is_regression_free_for_ascii_password_on_v5() {
    check_cmd("v5-aes-256-r6.pdf", "user-v5-r6", Some("bytes"))
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn unicode_mode_works_for_ascii_password_on_v5() {
    check_cmd("v5-aes-256-r6.pdf", "user-v5-r6", Some("unicode"))
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn unicode_mode_is_raw_on_legacy_revision() {
    let mut cmd = Command::cargo_bin("flpdf").unwrap();
    cmd.arg("check")
        .arg(fixture("v2-rc4-128-r3.pdf"))
        .arg("--password=user-v2")
        .arg("--allow-weak-crypto")
        .arg("--password-mode=unicode");
    cmd.assert().code(2).stderr(predicates::str::contains(
        "ERROR: file does not contain any pages",
    ));
}

#[test]
fn auto_mode_is_regression_free_for_legacy_ascii_password() {
    let mut cmd = Command::cargo_bin("flpdf").unwrap();
    cmd.arg("check")
        .arg(fixture("v2-rc4-128-r3.pdf"))
        .arg("--password=user-v2")
        .arg("--allow-weak-crypto");
    // The legacy ASCII password authenticates under auto mode, so `check`
    // inspects the file. `check` treats weak (RC4) files as a read-only
    // inspection with no weak-crypto warning, matching qpdf. The fixture has
    // no pages, which qpdf 12.4.3's check reports as an error.
    cmd.assert().code(2).stderr(predicates::str::contains(
        "ERROR: file does not contain any pages",
    ));
}
