use std::fs;
use std::path::Path;

#[test]
fn encryption_ownership_has_qpdf_shaped_tree_without_legacy_routes() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");

    for required in [
        "encryption.rs",
        "encryption/state.rs",
        "encryption/standard.rs",
        "encryption/keys.rs",
        "encryption/crypt_filters.rs",
        "encryption/password.rs",
        "encryption/permissions.rs",
        "encryption/primitives.rs",
        "encryption/rc4.rs",
    ] {
        assert!(
            src.join(required).is_file(),
            "missing canonical route: {required}"
        );
    }

    for removed in [
        "encrypt_setup.rs",
        "permissions.rs",
        "security.rs",
        "security",
        "security/mod.rs",
        "security/password.rs",
        "security/primitives.rs",
        "security/rc4.rs",
        "security/standard.rs",
    ] {
        assert!(
            !src.join(removed).exists(),
            "legacy route remains: {removed}"
        );
    }

    let lib = fs::read_to_string(src.join("lib.rs")).expect("read crate root");
    assert!(lib.contains("pub mod encryption;"));
    assert!(!lib.contains("pub mod encrypt_setup;"));
    assert!(!lib.contains("pub mod permissions;"));
    assert!(!lib.contains("pub(crate) mod security;"));
}

#[test]
fn aes_production_consumers_have_one_pipeline_owner() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let standard = std::fs::read_to_string(src.join("encryption/standard.rs"))
        .expect("read standard encryption implementation");
    let state = std::fs::read_to_string(src.join("encryption/state.rs"))
        .expect("read encryption state implementation");
    let primitives = std::fs::read_to_string(src.join("encryption/primitives.rs"))
        .expect("read encryption primitives implementation");

    for forbidden in [
        "cbc::{Decryptor, Encryptor}",
        "Decryptor<",
        "Encryptor<",
        "aes128_cbc_encrypt_with_iv",
        "aes256_cbc_encrypt_with_iv",
        "aes256_ecb_encrypt_block",
    ] {
        assert!(
            !standard.contains(forbidden),
            "direct AES orchestration remains in standard.rs: {forbidden}"
        );
    }
    assert!(
        standard.contains("PlAesPdf"),
        "standard.rs must call the canonical AES pipeline"
    );
    assert!(
        state.contains("PlAesPdf"),
        "encryption state must verify /Perms through the canonical AES pipeline"
    );
    assert!(
        !primitives.contains("aes256_ecb_encrypt_block")
            && !primitives.contains("aes256_ecb_decrypt_block"),
        "AES block helpers remain outside pipeline/aes.rs"
    );
}

/// Every hash, cipher and random draw goes through the crypto provider, as in
/// qpdf; only the provider implementations name the crypto crates.
#[test]
fn crypto_crates_are_reached_only_through_the_provider() {
    fn visit(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read source directory") {
            let path = entry.expect("directory entry").path();
            if path.is_dir() {
                visit(&path, files);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    visit(&src, &mut files);
    let mut offenders = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&src).expect("under src");
        if relative == std::path::Path::new("crypto_native.rs")
            || relative == std::path::Path::new("crypto_openssl.rs")
        {
            continue;
        }
        // Windows checkouts may use CRLF line endings.
        let text = std::fs::read_to_string(&path)
            .expect("read source file")
            .replace("\r\n", "\n");
        // Unit tests may use the crates as independent oracles.
        let production: String = text
            .split("#[cfg(test)]\nmod tests")
            .next()
            .unwrap_or("")
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for forbidden in [
            "getrandom::",
            "sha2::",
            "aes::",
            "cbc::",
            "md5::Md5",
            "md5::Digest",
            "openssl::",
        ] {
            // A crate path, not a module path such as `crate::pipeline::aes::`.
            let crate_path = production.match_indices(forbidden).any(|(at, _)| {
                !production[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c == ':' || c == '_' || c.is_alphanumeric())
            });
            if crate_path {
                offenders.push(format!("{}: {forbidden}", relative.display()));
            }
        }
    }
    assert!(offenders.is_empty(), "direct crypto use: {offenders:?}");
}
