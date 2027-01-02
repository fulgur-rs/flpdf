//! CLI integration tests for the `--password-is-hex-key` and
//! `--suppress-password-recovery` flags.
//!
//! `--password-is-hex-key` (qpdf parity): the --password value is the
//! precomputed file encryption key as hex, NOT a user/owner password. All
//! password→key derivation (Algorithm 2 / 2.A / 2.B / 6 / 7) is skipped and
//! the decoded bytes are used directly as the file key.
//!
//! `--suppress-password-recovery` (qpdf parity): disables alternate password
//! encoding retries while leaving the first authentication attempt unchanged.
//!
//! End-to-end strategy: recover the hex key from a known password via the
//! `show-encryption-key` subcommand, then reopen the file with that key and
//! `--password-is-hex-key`. This verifies the key extraction and round-trip
//! together.

use assert_cmd::Command;
use flpdf::{EncryptParams, Pdf, PdfWriter};
use predicates::prelude::PredicateBooleanExt;
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::{Command as ProcessCommand, Output};

#[path = "support/eol.rs"]
mod eol;
use eol::EOL;
#[path = "support/text_newlines.rs"]
mod text_newlines;

/// V=5 R=6 AES-256 fixture, user password `user-v5-r6`. Reference key
/// captured from qpdf 11.9.0 (see cli_encryption_inspect.rs module header).
const V5_R6: &str = "../../tests/fixtures/encrypted/v5-aes-256-r6.pdf";
const V5_R6_PASSWORD: &str = "user-v5-r6";
const V5_R6_HEX_KEY: &str = "fc459408a5282b7c59daa5162f860e82315679cc04942ef57993bfd287f30290";

/// V=4 R=4 AES-128 fixture, empty password. 16-byte key → 32 hex chars; a
/// non-weak V<5-class handler, guarding the revision-aware mode split in the
/// hex-key branch (the V<5/V=4 helper returns RC4/RC4 for V≠4 unconditionally
/// and must not be misapplied).
const R4_EMPTY_PW: &str = "../../tests/fixtures/compat/encrypted-r4-three-page.pdf";
const R4_HEX_KEY: &str = "43ca065209d492256d845f57f8b95da2";

/// RC4 fixture (weak crypto). The read-side hex-key path accepts it without a
/// writer-only weak-crypto opt-in, just like qpdf.
const V2_RC4: &str = "../../tests/fixtures/encrypted/v2-rc4-128-r3.pdf";

fn flpdf() -> Command {
    Command::cargo_bin("flpdf").unwrap()
}

const EXPECTED_QPDF_VERSION: &str = "qpdf version 12.4.4";

#[derive(Debug, Clone, Copy)]
enum ShortHexKeyMode {
    Check,
    StaticId,
    Json,
}

fn qpdf_11_9_available() -> bool {
    let observation = match ProcessCommand::new("qpdf").arg("--version").output() {
        Ok(output)
            if output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .next()
                    .map(str::trim)
                    == Some(EXPECTED_QPDF_VERSION) =>
        {
            return true;
        }
        Ok(output) => format!(
            "found {:?} (status {})",
            String::from_utf8_lossy(&output.stdout).lines().next(),
            output.status
        ),
        Err(error) => format!("unable to run qpdf --version: {error}"),
    };

    if std::env::var_os("CI").is_some() {
        panic!("qpdf 12.4.4 is required for short hex-key parity tests; {observation}");
    }
    eprintln!("skipping short hex-key parity: qpdf 12.4.4 is required; {observation}");
    false
}

fn run_short_hex_key_command(
    program: &str,
    key: &str,
    mode: ShortHexKeyMode,
    output_path: Option<&Path>,
) -> Output {
    let mut command = ProcessCommand::new(program);
    command.args(["--password-is-hex-key", &format!("--password={key}")]);
    match mode {
        ShortHexKeyMode::Check => {
            command.args(["--check", "../../tests/fixtures/compat/one-page-enc-u.pdf"]);
        }
        ShortHexKeyMode::StaticId => {
            command.args([
                "--static-id",
                "../../tests/fixtures/compat/one-page-enc-u.pdf",
            ]);
            command.arg(output_path.expect("static-id mode requires an output path"));
        }
        ShortHexKeyMode::Json => {
            command.args(["--json=2", "../../tests/fixtures/compat/one-page-enc-u.pdf"]);
        }
    }
    if program != "qpdf" {
        command.env("FLPDF_PROGNAME", "qpdf");
    }
    command.output().expect("run short-key command")
}

fn assert_short_hex_key_mode_matches_qpdf(mode: ShortHexKeyMode) {
    if !qpdf_11_9_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary output directory");
    for key_bytes in 1..16 {
        let key = "00".repeat(key_bytes);
        let output_path = (matches!(mode, ShortHexKeyMode::StaticId))
            .then(|| temp.path().join("short-key-output.pdf"));
        if output_path.as_ref().is_some_and(|path| path.exists()) {
            fs::remove_file(output_path.as_ref().unwrap()).expect("remove previous output");
        }
        let qpdf = run_short_hex_key_command("qpdf", &key, mode, output_path.as_deref());
        if output_path.as_ref().is_some_and(|path| path.exists()) {
            fs::remove_file(output_path.as_ref().unwrap()).expect("remove qpdf output");
        }
        let flpdf = run_short_hex_key_command(
            assert_cmd::cargo::cargo_bin!("flpdf")
                .to_str()
                .expect("flpdf path"),
            &key,
            mode,
            output_path.as_deref(),
        );

        assert_eq!(
            flpdf.status.code(),
            qpdf.status.code(),
            "{mode:?}, {key_bytes}-byte key: exit status"
        );
        let flpdf_stderr = text_newlines::normalize_text_newlines(&flpdf.stderr);
        let qpdf_stderr = text_newlines::normalize_text_newlines(&qpdf.stderr);
        if matches!(mode, ShortHexKeyMode::Check) {
            assert_eq!(
                normalize_undefined_short_key_inflate_detail(&flpdf_stderr),
                normalize_undefined_short_key_inflate_detail(&qpdf_stderr),
                "{mode:?}, {key_bytes}-byte key: stderr outside qpdf's undefined AES tail"
            );
        } else {
            assert_eq!(
                flpdf_stderr, qpdf_stderr,
                "{mode:?}, {key_bytes}-byte key: stderr"
            );
        }
    }
}

fn normalize_undefined_short_key_inflate_detail(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .split_inclusive('\n')
        .map(|line_with_newline| {
            let (line, newline) = line_with_newline
                .strip_suffix('\n')
                .map_or((line_with_newline, ""), |line| (line, "\n"));
            line.split_once("stream inflate: inflate: data: ")
                .map(|(prefix, _)| {
                    format!(
                        "{prefix}stream inflate: inflate: data: <undefined short-key tail>{newline}"
                    )
                })
                .unwrap_or_else(|| line_with_newline.to_string())
        })
        .collect()
}

#[test]
fn short_key_inflate_normalization_preserves_the_final_newline() {
    assert_eq!(
        normalize_undefined_short_key_inflate_detail(
            b"warning: decode failed\nstream inflate: inflate: data: incorrect header check\n"
        ),
        "warning: decode failed\nstream inflate: inflate: data: <undefined short-key tail>\n"
    );
}

/// Run `show-encryption-key` to recover the hex key, asserting it matches the
/// qpdf reference, then return it (proves the layer-4 dependency live).
fn recover_key(file: &str, password: &str, expected: &str) -> String {
    let out = flpdf()
        .args([
            "show-encryption-key",
            &format!("--password={password}"),
            file,
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let key = String::from_utf8(out).unwrap().trim().to_string();
    assert_eq!(key, expected, "recovered key must match qpdf reference");
    key
}

// ---------------------------------------------------------------------------
// Acceptance 1: V=5 R=6 — show-encryption-key → reopen with --password-is-hex-key
// ---------------------------------------------------------------------------

#[test]
fn hex_key_v5_r6_check_succeeds_with_recovered_key() {
    let key = recover_key(V5_R6, V5_R6_PASSWORD, V5_R6_HEX_KEY);
    flpdf()
        .args([
            "check",
            &format!("--password={key}"),
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ))
        // The recovered key opens the encrypted file, so the check block emits
        // qpdf's detailed encryption report.
        .stdout(predicates::str::contains(format!("R = 6{EOL}")))
        // This AES-256 fixture declares Adobe extension level 8 in its catalog;
        // the version banner must match qpdf byte-for-byte.
        .stdout(predicates::str::contains(format!(
            "PDF Version: 1.7 extension level 8{EOL}"
        )))
        // A hex-key open never sets the password-matched flags qpdf uses to
        // decide password authentication succeeded, but the recovered key
        // DID authenticate the document (it opened). qpdf never reports
        // "Incorrect password supplied" for `--check` in this case.
        .stdout(predicates::str::contains("Incorrect password supplied").not());
}

#[test]
fn hex_key_v5_r6_decrypts_equivalently_to_password() {
    // `show-encryption` decrypts and reports handler params. The hex-key path
    // must produce output equivalent to the real-password path EXCEPT for the
    // password-derived lines: a raw key authenticates nothing, so qpdf emits
    // an empty `User password = ` line and no `Supplied password is …` line.
    let key = recover_key(V5_R6, V5_R6_PASSWORD, V5_R6_HEX_KEY);

    let pw_out = flpdf()
        .args([
            "show-encryption",
            &format!("--password={V5_R6_PASSWORD}"),
            V5_R6,
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let pw_stdout = String::from_utf8(pw_out).unwrap();

    let hex_out = flpdf()
        .args([
            "show-encryption",
            &format!("--password={key}"),
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let hex_stdout = String::from_utf8(hex_out).unwrap();

    // Every line except the password-match line must be identical.
    let pw_filtered: Vec<&str> = pw_stdout
        .lines()
        .filter(|l| !l.starts_with("Supplied password is") && !l.starts_with("User password ="))
        .collect();
    let hex_filtered: Vec<&str> = hex_stdout
        .lines()
        .filter(|l| !l.starts_with("Supplied password is") && !l.starts_with("User password ="))
        .collect();
    assert_eq!(
        pw_filtered, hex_filtered,
        "hex-key decryption must be equivalent to password decryption \
         (modulo the password-match report line)"
    );
    // The password path reports a match; the hex-key path must NOT.
    assert!(
        pw_stdout.contains("Supplied password is"),
        "password path should report a password match"
    );
    assert!(
        pw_stdout.contains(&format!("User password = user-v5-r6{EOL}")),
        "password path should report the supplied user password"
    );
    assert!(
        !hex_stdout.contains("Supplied password is"),
        "hex-key path must NOT report a password match (raw key auths nothing)"
    );
    assert!(
        hex_stdout.contains(&format!("User password = {EOL}")),
        "hex-key path must not report a user password"
    );
}

#[test]
fn show_encryption_key_wrong_password_is_not_reported_as_plaintext() {
    flpdf()
        .args(["show-encryption-key", "--password=wrong", V5_R6])
        .assert()
        .code(2)
        .stderr(predicates::str::contains("invalid password"))
        .stderr(predicates::str::contains("not encrypted").not());
}

// ---------------------------------------------------------------------------
// Acceptance 2: 32-byte hex works; non-hex / over-length follow qpdf
// ---------------------------------------------------------------------------

#[test]
fn hex_key_32_byte_key_works() {
    // V=5 R=6 key is exactly 32 bytes (64 hex chars).
    assert_eq!(V5_R6_HEX_KEY.len(), 64);
    flpdf()
        .args([
            "check",
            &format!("--password={V5_R6_HEX_KEY}"),
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn hex_key_24_byte_key_is_an_unsupported_aes_key_length() {
    let temp = tempfile::tempdir().unwrap();
    let source = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/compat/one-page.pdf"),
    )
    .unwrap();
    let mut pdf = Pdf::open(Cursor::new(source)).unwrap();
    let mut writer = PdfWriter::new(&mut pdf);
    writer.set_encryption_parameters(EncryptParams::v5_r6(
        b"user-pfpr".to_vec(),
        b"owner-pfpr".to_vec(),
    ));
    writer.set_output_memory().unwrap();
    writer.write().unwrap();
    let encrypted = temp.path().join("encrypted.pdf");
    fs::write(&encrypted, writer.get_buffer().unwrap()).unwrap();

    let key = flpdf()
        .args(["show-encryption-key", "--password=user-pfpr"])
        .arg(&encrypted)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let key = String::from_utf8(key).unwrap().trim().to_owned();
    assert_eq!(key.len(), 64, "the generated R=6 file has a 32-byte key");
    let aes192_key = key[..48].to_owned();

    flpdf()
        .args([
            "--decrypt",
            "--static-id",
            "--stream-data=preserve",
            "--password-is-hex-key",
        ])
        .arg(format!("--password={aes192_key}"))
        .arg(&encrypted)
        .arg(temp.path().join("decrypted.pdf"))
        .assert()
        .code(2)
        // qpdf 12.4.4 `Pl_AES_PDF` accepts only 16- and 32-byte keys
        // (`Pl_AES_PDF.cc:22`).
        .stderr(predicates::str::contains(
            "error while getting stream data for 5 0 R: unsupported key length",
        ));
}

#[test]
fn hex_key_16_byte_key_works_on_v4() {
    // 16-byte (32 hex char) AES-128 key on a V=4 R=4 document — exercises the
    // revision-aware mode split in the hex-key branch.
    let key = recover_key(R4_EMPTY_PW, "", R4_HEX_KEY);
    assert_eq!(key.len(), 32);
    flpdf()
        .args([
            "check",
            &format!("--password={key}"),
            "--password-is-hex-key",
            R4_EMPTY_PW,
        ])
        .assert()
        .success();
}

#[test]
fn hex_key_ignores_non_hex_input_like_qpdf() {
    flpdf()
        .args([
            "check",
            "--password=not-hex-zz",
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
#[ignore = "qpdf 12.4.3 rejects short raw keys with \"unsupported key length\" and its check no longer recompresses streams, so neither the 12.4.4 oracle nor 12.4.3 matches until its crypto provider is ported"]
fn short_hex_key_check_exit_and_error_chain_match_qpdf() {
    // qpdf decodes short raw file keys without a length check and reaches its
    // AES-128 provider fallback. On this R=6 fixture, `--check` then reports
    // the resulting invalid Flate header rather than rejecting the key.
    assert_short_hex_key_mode_matches_qpdf(ShortHexKeyMode::Check);
}

#[test]
fn short_hex_key_static_id_exit_and_stderr_match_qpdf() {
    // qpdf writes the document successfully for the same raw keys. The
    // provider's short-key fallback is exercised while rewriting encrypted
    // strings and streams.
    assert_short_hex_key_mode_matches_qpdf(ShortHexKeyMode::StaticId);
}

#[test]
fn short_hex_key_json_exit_and_stderr_match_qpdf() {
    // qpdf JSON v2 serializes the page/object graph without forcing the
    // content stream decode that `--check` performs.
    assert_short_hex_key_mode_matches_qpdf(ShortHexKeyMode::Json);
}

#[test]
fn hex_key_over_length_input_is_used_as_is_like_qpdf() {
    // qpdf keeps all 40 decoded bytes as the V=5 file key. The current qpdf
    // crypto provider selects its AES-128 fallback for this unsupported
    // provider key length, but the observable file-key length remains 320
    // bits in the JSON encryption section.
    let too_long = "ab".repeat(40);
    flpdf()
        .args([
            "check",
            &format!("--password={too_long}"),
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));

    let json = flpdf()
        .args([
            "--json=2",
            "--json-key=encrypt",
            &format!("--password={too_long}"),
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json = String::from_utf8(json).expect("JSON output should be UTF-8");
    assert!(
        json.contains("\"bits\": 320"),
        "qpdf reports the raw decoded key length, got: {json}"
    );
}

#[test]
fn hex_key_between_16_and_32_bytes_is_used_as_is_like_qpdf() {
    // 20 bytes: qpdf's providers select AES-128 with the first 16 bytes for
    // any length other than 16/24/32; the reported key length stays 160 bits.
    let twenty = "ab".repeat(20);
    flpdf()
        .args([
            "check",
            &format!("--password={twenty}"),
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));

    let json = flpdf()
        .args([
            "--json=2",
            "--json-key=encrypt",
            &format!("--password={twenty}"),
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json = String::from_utf8(json).expect("JSON output should be UTF-8");
    assert!(
        json.contains("\"bits\": 160"),
        "qpdf reports the raw decoded key length, got: {json}"
    );
}

#[test]
fn hex_key_uppercase_and_whitespace_tolerant() {
    // qpdf accepts upper-case hex and embedded whitespace.
    let spaced = format!(
        "{} {}",
        &V5_R6_HEX_KEY.to_uppercase()[..32],
        &V5_R6_HEX_KEY.to_uppercase()[32..]
    );
    flpdf()
        .args([
            "check",
            &format!("--password={spaced}"),
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn hex_key_rewrite_weak_crypto_is_not_gated_by_reader() {
    // The read side accepts weak encryption without the writer-only opt-in.
    // This fixture has no page content, so a well-formed raw key is sufficient
    // to exercise the open/rewrite boundary without requiring object decrypt.
    let out = tempfile::NamedTempFile::new().unwrap();
    let assert = flpdf()
        .args([
            "--password=00112233445566778899aabbccddeeff",
            "--password-is-hex-key",
            V2_RC4,
            out.path().to_str().unwrap(),
        ])
        .assert()
        .success();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr);
    assert!(
        !stderr.contains("weak crypto"),
        "RC4 file with a hex key must not hit the read-side weak-crypto gate, got: {stderr}"
    );
}

#[test]
fn hex_key_check_weak_rc4_inspectable_exit_0() {
    // `--check` is a read-only inspection (qpdf parity), so a weak (RC4) file
    // opened via a raw hex key is checked with NO weak-crypto warning — the
    // gate is not engaged on this inspection path. The fixture has no pages,
    // which qpdf 12.4.3's check reports as an error:
    //   qpdf --check --password-is-hex-key --password=<key> v2-rc4-128-r3.pdf
    //   → exit 2, no weak-crypto warning (--allow-weak-crypto makes no
    //   difference). This exercises the hex-key library branch under --check.
    let assert = flpdf()
        .args([
            "check",
            "--password=00112233445566778899aabbccddeeff",
            "--password-is-hex-key",
            V2_RC4,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr);
    assert!(
        !stderr.contains("weak crypto"),
        "--check must not engage the weak-crypto gate (read-only inspection), got: {stderr}"
    );
}

#[test]
fn hex_key_r6_does_not_validate_perms() {
    // qpdf skips R=6 `/Perms` validation when the supplied value is a raw
    // file-encryption key. An arbitrary key is therefore still accepted by
    // the read-only inspection path, with no `/Perms` warning.
    let assert = flpdf()
        .args([
            "show-encryption",
            "--password=0000000000000000000000000000000000000000000000000000000000000000",
            "--password-is-hex-key",
            V5_R6,
        ])
        .assert()
        .success();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr);
    assert!(
        !stderr.contains("/Perms"),
        "raw-key R=6 inspection must not validate /Perms, got: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// Acceptance 3: --suppress-password-recovery is accepted on a successful
// password path. Its recovery behavior is covered in password_recovery_tests.
// ---------------------------------------------------------------------------

#[test]
fn suppress_password_recovery_is_accepted_on_successful_password_path() {
    // Baseline: normal password auth.
    let baseline = flpdf()
        .args([
            "show-encryption",
            &format!("--password={V5_R6_PASSWORD}"),
            V5_R6,
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    // With --suppress-password-recovery: a password that works on the first
    // attempt remains successful and produces the same inspection output.
    let with_flag = flpdf()
        .args([
            "show-encryption",
            &format!("--password={V5_R6_PASSWORD}"),
            "--suppress-password-recovery",
            V5_R6,
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    assert_eq!(
        baseline, with_flag,
        "suppressing recovery must not change a first-attempt success"
    );
}

#[test]
fn suppress_password_recovery_accepted_on_check() {
    // Accepted on an unrelated command without error.
    flpdf()
        .args([
            "check",
            &format!("--password={V5_R6_PASSWORD}"),
            "--suppress-password-recovery",
            V5_R6,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

#[test]
fn suppress_and_hex_key_combine() {
    // Both flags together: no-op alongside the hex-key path.
    flpdf()
        .args([
            "check",
            &format!("--password={V5_R6_HEX_KEY}"),
            "--password-is-hex-key",
            "--suppress-password-recovery",
            V5_R6,
        ])
        .assert()
        .code(2)
        .stderr(predicates::str::contains(
            "ERROR: file does not contain any pages",
        ));
}

// ---------------------------------------------------------------------------
// Acceptance 4: regression — without --password-is-hex-key the normal
// password path is unchanged (layer-2 behavior intact).
// ---------------------------------------------------------------------------

#[test]
fn regression_normal_password_path_unchanged() {
    // Correct password still authenticates and reports a password match.
    flpdf()
        .args([
            "show-encryption",
            &format!("--password={V5_R6_PASSWORD}"),
            V5_R6,
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("Supplied password is"));

    // The hex key passed WITHOUT --password-is-hex-key is treated as an
    // ordinary (wrong) password and rejected — proving the flag gates the
    // branch and the layer-2 path is untouched.
    flpdf()
        .args([
            "show-encryption-key",
            &format!("--password={V5_R6_HEX_KEY}"),
            V5_R6,
        ])
        .assert()
        .code(2);
}
