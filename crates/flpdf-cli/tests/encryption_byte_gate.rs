//! Byte gate for encrypted output: the `flpdf` CLI writes exactly what qpdf
//! 11.9.0 writes for every encryption revision.
//!
//! flpdf replaces qpdf's `QPDFCryptoProvider` with direct use of RustCrypto
//! crates (`aes`/`cbc`, `md-5`, `sha2`) and its own RC4. That swap is allowed
//! only if it changes no output byte, so these tests compare full files with
//! goldens that qpdf 11.9.0 wrote, under `tests/golden/encryption/`:
//!
//! - R2 (RC4, 40-bit) and R3 (RC4, 128-bit) with `--static-id`;
//! - R4 (AESv2) with `--static-id --static-aes-iv`;
//! - R5 and R6 (AESv3). qpdf draws the file key and the `/U` `/O` salts from
//!   the provider's random source, so a fresh `--encrypt ... 256` is never
//!   repeatable. The gate instead copies the parameters of a committed
//!   qpdf-encrypted source with `--copy-encryption`, which keeps the key and
//!   salts; with `--static-aes-iv` the rest of the file is then fixed. It also
//!   decrypts those sources, covering the SHA-2 password hash and AES-256
//!   decryption.
//!
//! When `qpdf` is on `PATH` each case also runs it live, so a stale golden is
//! caught too. The goldens are the oracle; the live run is a second check.
//!
//! Gated on `qpdf-zlib-compat`: byte identity also needs qpdf's zlib output.

#![cfg(feature = "qpdf-zlib-compat")]

use assert_cmd::cargo::cargo_bin;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

fn compat_fixture(stem: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join(format!("{stem}.pdf"))
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/encryption")
}

fn golden(name: &str) -> PathBuf {
    golden_dir().join(format!("{name}.pdf"))
}

fn qpdf_available() -> bool {
    StdCommand::new("qpdf")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Arguments that come before the input file, for one encryption case.
fn case_args(case: &str) -> Vec<String> {
    let src = |name: &str| golden(name).to_string_lossy().into_owned();
    let v = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match case {
        "r2" => v(&[
            "--allow-weak-crypto",
            "--static-id",
            "--encrypt",
            "user",
            "owner",
            "40",
            "--",
        ]),
        "r3" => v(&[
            "--allow-weak-crypto",
            "--static-id",
            "--encrypt",
            "user",
            "owner",
            "128",
            "--use-aes=n",
            "--",
        ]),
        "r4" => v(&[
            "--static-id",
            "--static-aes-iv",
            "--encrypt",
            "user",
            "owner",
            "128",
            "--use-aes=y",
            "--",
        ]),
        "r5" | "r6" => {
            let mut args = v(&["--static-id", "--static-aes-iv"]);
            args.push(format!(
                "--copy-encryption={}",
                src(&format!("source-{case}"))
            ));
            args.push("--encryption-file-password=user".to_string());
            args
        }
        "r6-objstm" => {
            let mut args = v(&[
                "--object-streams=generate",
                "--static-id",
                "--static-aes-iv",
            ]);
            args.push(format!("--copy-encryption={}", src("source-r6")));
            args.push("--encryption-file-password=user".to_string());
            args
        }
        other => panic!("unknown case {other}"),
    }
}

/// Run `tool <args> <input> <output>` and return the written bytes.
fn run(tool: &mut StdCommand, args: &[String], input: &Path) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.pdf");
    let output = tool.args(args).arg(input).arg(&out).output().unwrap();
    assert!(
        output.status.success(),
        "run failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read(&out).unwrap()
}

fn flpdf() -> StdCommand {
    StdCommand::new(cargo_bin("flpdf"))
}

/// flpdf's bytes for `args input` equal the golden, and qpdf's when present.
fn assert_matches(golden_name: &str, args: &[String], input: &Path) {
    let expected = std::fs::read(golden(golden_name))
        .unwrap_or_else(|e| panic!("read golden {golden_name}: {e}"));
    let ours = run(&mut flpdf(), args, input);
    assert!(
        ours == expected,
        "{golden_name}: flpdf output differs from the qpdf 11.9.0 golden"
    );
    if qpdf_available() {
        let theirs = run(&mut StdCommand::new("qpdf"), args, input);
        assert!(
            theirs == expected,
            "{golden_name}: live qpdf output differs from the golden"
        );
    }
}

fn assert_encrypt_case(stem: &str, case: &str) {
    assert_matches(
        &format!("{stem}-{case}"),
        &case_args(case),
        &compat_fixture(stem),
    );
}

#[test]
fn rc4_40_r2_is_byte_identical_to_qpdf() {
    assert_encrypt_case("two-page", "r2");
    assert_encrypt_case("attachment-two-page", "r2");
}

#[test]
fn rc4_128_r3_is_byte_identical_to_qpdf() {
    assert_encrypt_case("two-page", "r3");
    assert_encrypt_case("attachment-two-page", "r3");
}

#[test]
fn aesv2_r4_is_byte_identical_to_qpdf() {
    assert_encrypt_case("two-page", "r4");
    assert_encrypt_case("attachment-two-page", "r4");
}

#[test]
fn aesv3_r5_copied_parameters_are_byte_identical_to_qpdf() {
    assert_encrypt_case("two-page", "r5");
    assert_encrypt_case("attachment-two-page", "r5");
}

#[test]
fn aesv3_r6_copied_parameters_are_byte_identical_to_qpdf() {
    assert_encrypt_case("two-page", "r6");
    assert_encrypt_case("attachment-two-page", "r6");
}

#[test]
fn aesv3_r6_with_object_streams_is_byte_identical_to_qpdf() {
    assert_encrypt_case("two-page", "r6-objstm");
    assert_encrypt_case("attachment-two-page", "r6-objstm");
}

#[test]
fn aesv3_r6_user_password_decrypt_is_byte_identical_to_qpdf() {
    let args: Vec<String> = ["--static-id", "--decrypt", "--password=user"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_matches("source-r6-decrypted", &args, &golden("source-r6"));
}

#[test]
fn aesv3_r5_owner_password_decrypt_is_byte_identical_to_qpdf() {
    let args: Vec<String> = ["--static-id", "--decrypt", "--password=owner"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_matches("source-r5-decrypted", &args, &golden("source-r5"));
}
