//! Password input mode handling and normalization for Standard security handler.
//!
//! qpdf correspondence: QPDF_encryption.cc password normalization.
//!
//! qpdf exposes `--password-mode={auto,bytes,hex-bytes,unicode}` to control how
//! a CLI-supplied password is interpreted when writing an encrypted file.
//! qpdf's read-side `QPDFJob::doProcess` has one exception: `hex-bytes` decodes
//! the input password, while every other mode passes the supplied bytes to the
//! Standard security handler unchanged (`QPDFJob.cc:1734-1742`). When that
//! first attempt fails, qpdf retries the same bytes through alternate
//! encodings from `QUtil::possible_repaired_encodings` (`QUtil.cc:1821-1900`).

use crate::qutil::{
    analyze_encoding, hex_decode, possible_repaired_encodings, utf8_to_pdf_doc_checked,
};
use crate::Result;

/// How a raw `--password` byte string should be interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PasswordMode {
    /// Pick the write-side mode based on the document's encryption revision:
    /// R<5 → `Bytes`, R>=5 → `Unicode`. On read, this passes bytes unchanged.
    #[default]
    Auto,
    /// Treat the supplied bytes as the password verbatim.
    Bytes,
    /// Decode the supplied bytes as a hex string before use.
    /// This is the only mode that transforms a read-side password.
    HexBytes,
    /// Interpret the supplied bytes as UTF-8 when writing. On read, qpdf does
    /// not validate the bytes, so this passes them through unchanged.
    Unicode,
}

/// Prepare a CLI-supplied password for qpdf's read-side Standard handler.
///
/// This mirrors qpdf's `QPDFJob::doProcess`: `hex-bytes` is decoded for input,
/// while `auto`, `bytes`, and `unicode` do not inspect or rewrite the bytes.
/// Revision-specific truncation remains the responsibility of the Standard
/// security handler, just as it is in qpdf's authentication functions.
pub(crate) fn password_bytes_for_read(raw: &[u8], mode: PasswordMode) -> Result<Vec<u8>> {
    if mode == PasswordMode::HexBytes {
        Ok(hex_decode(raw))
    } else {
        Ok(raw.to_vec())
    }
}

/// Return qpdf's ordered alternate password candidates for a read attempt.
///
/// The original bytes are always first. The caller is responsible for adding
/// the original bytes again at the end when more than one candidate exists;
/// qpdf does that so the final authentication error is from the supplied
/// password rather than from a repaired encoding.
pub(crate) fn password_candidates_for_read(raw: &[u8], mode: PasswordMode) -> Result<Vec<Vec<u8>>> {
    let password = password_bytes_for_read(raw, mode)?;
    Ok(possible_repaired_encodings(&password))
}

/// The diagnostic outcome for one qpdf `maybeFixWritePassword` call.
///
/// A writer reports these values in the same order as qpdf invokes the
/// routine: user password first, owner password second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordWriteNotice {
    /// No diagnostic was generated for this password.
    None,
    /// qpdf converted a Unicode password to PDFDoc encoding.
    Info,
    /// qpdf retained a Unicode password that is not PDFDoc-encodable.
    Warning,
}

/// Normalize one job-configured output password using qpdf's
/// `QPDFJob::maybeFixWritePassword` rules (`QPDFJob.cc:2655-2723`). The
/// notice distinguishes qpdf's verbose auto-conversion info from the
/// non-PDFDoc-encodable UTF-8 fallback warning; the caller owns the
/// logger/prefix.
pub(crate) fn password_bytes_for_write(
    raw: &[u8],
    mode: PasswordMode,
    revision: i32,
) -> Result<(Vec<u8>, PasswordWriteNotice)> {
    match mode {
        PasswordMode::Bytes => Ok((raw.to_vec(), PasswordWriteNotice::None)),
        PasswordMode::HexBytes => Ok((hex_decode(raw), PasswordWriteNotice::None)),
        PasswordMode::Unicode => {
            // qpdf's `maybeFixWritePassword` shares one early return for
            // `pm_unicode` and `pm_auto`: a password without 8-bit characters
            // is used verbatim before any UTF-8 or PDFDoc check
            // (`QPDFJob.cc:2671-2674`).
            let (has_8bit_chars, is_valid_utf8, _) = analyze_encoding(raw);
            if !has_8bit_chars {
                return Ok((raw.to_vec(), PasswordWriteNotice::None));
            }
            if !is_valid_utf8 {
                return Err(crate::Error::System(
                    "supplied password is not valid UTF-8".to_owned(),
                ));
            }
            if revision < 5 {
                let (encoded, okay) = utf8_to_pdf_doc_checked(raw);
                if !okay {
                    return Err(crate::Error::System(
                        "supplied password cannot be encoded for 40-bit or 128-bit encryption formats"
                            .to_owned(),
                    ));
                }
                Ok((encoded, PasswordWriteNotice::None))
            } else {
                Ok((raw.to_vec(), PasswordWriteNotice::None))
            }
        }
        PasswordMode::Auto => {
            let (has_8bit_chars, is_valid_utf8, _) = analyze_encoding(raw);
            if !has_8bit_chars {
                return Ok((raw.to_vec(), PasswordWriteNotice::None));
            }
            if revision < 5 && is_valid_utf8 {
                let (encoded, okay) = utf8_to_pdf_doc_checked(raw);
                if okay {
                    return Ok((encoded, PasswordWriteNotice::Info));
                }
                return Ok((raw.to_vec(), PasswordWriteNotice::Warning));
            }
            if revision >= 5 && !is_valid_utf8 {
                return Err(crate::Error::System(
                    "supplied password is not a valid Unicode password, which is required for 256-bit encryption; to really use this password, rerun with the --password-mode=bytes option"
                        .to_owned(),
                ));
            }
            Ok((raw.to_vec(), PasswordWriteNotice::None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_auto_preserves_raw_password_bytes() {
        let out = password_bytes_for_read(b"abc\xff", PasswordMode::Auto).unwrap();
        assert_eq!(out, b"abc\xff");
    }

    #[test]
    fn read_unicode_preserves_invalid_utf8_bytes() {
        let out = password_bytes_for_read(b"\xff\xfe", PasswordMode::Unicode).unwrap();
        assert_eq!(out, b"\xff\xfe");
    }

    #[test]
    fn read_unicode_preserves_legacy_password_bytes() {
        let out = password_bytes_for_read(b"legacy", PasswordMode::Unicode).unwrap();
        assert_eq!(out, b"legacy");
    }

    #[test]
    fn hex_bytes_decodes() {
        let out = password_bytes_for_read(b"68656c6c6f", PasswordMode::HexBytes).unwrap();
        assert_eq!(out, b"hello");
    }

    #[test]
    fn hex_bytes_tolerates_whitespace() {
        let out = password_bytes_for_read(b"68 65 6c 6c 6f", PasswordMode::HexBytes).unwrap();
        assert_eq!(out, b"hello");
    }

    #[test]
    fn hex_bytes_ignores_non_hex_and_pads_an_odd_nibble() {
        assert_eq!(
            password_bytes_for_read(b"zA-1", PasswordMode::HexBytes).unwrap(),
            vec![0xa1]
        );
        assert_eq!(
            password_bytes_for_read(b"zF", PasswordMode::HexBytes).unwrap(),
            vec![0xf0]
        );
    }

    #[test]
    fn repaired_encodings_match_qpdf_order_and_deduplicate() {
        let candidates = possible_repaired_encodings("café".as_bytes());

        assert_eq!(
            candidates,
            vec![
                "café".as_bytes().to_vec(),
                b"caf\xe9".to_vec(),
                b"caf\x8e".to_vec(),
            ]
        );
    }

    #[test]
    fn repaired_encodings_convert_invalid_single_byte_input_in_qpdf_order() {
        let candidates = possible_repaired_encodings(b"caf\xe9");

        assert_eq!(
            candidates,
            vec![
                b"caf\xe9".to_vec(),
                "café".as_bytes().to_vec(),
                "cafÈ".as_bytes().to_vec(),
                b"caf\x8e".to_vec(),
                b"caf\xc8".to_vec(),
            ]
        );
    }

    #[test]
    fn repaired_encodings_decode_hex_before_generating_candidates() {
        let candidates = password_candidates_for_read(b"636166e9", PasswordMode::HexBytes).unwrap();

        assert_eq!(candidates[0], b"caf\xe9");
        assert_eq!(candidates[1], "café".as_bytes());
    }

    #[test]
    fn write_password_modes_match_qpdf_normalization() {
        assert_eq!(
            password_bytes_for_write(b"raw", PasswordMode::Bytes, 2)
                .unwrap()
                .0,
            b"raw"
        );
        assert_eq!(
            password_bytes_for_write(b"636166e9", PasswordMode::HexBytes, 6)
                .unwrap()
                .0,
            b"caf\xe9"
        );
        assert_eq!(
            password_bytes_for_write("café".as_bytes(), PasswordMode::Unicode, 4)
                .unwrap()
                .0,
            b"caf\xe9"
        );
        assert_eq!(
            password_bytes_for_write("café".as_bytes(), PasswordMode::Auto, 4)
                .unwrap()
                .0,
            b"caf\xe9"
        );
        assert_eq!(
            password_bytes_for_write("café".as_bytes(), PasswordMode::Unicode, 6)
                .unwrap()
                .0,
            "café".as_bytes()
        );
        assert_eq!(
            password_bytes_for_write("café".as_bytes(), PasswordMode::Auto, 6)
                .unwrap()
                .0,
            "café".as_bytes()
        );
    }

    #[test]
    fn write_password_unicode_keeps_ascii_control_characters_unchanged() {
        // qpdf returns before the UTF-8 and PDFDoc checks when the password
        // has no 8-bit characters (`QPDFJob.cc:2671-2674`), so an ASCII
        // control byte PDFDoc cannot encode is still accepted verbatim.
        let (bytes, notice) =
            password_bytes_for_write(b"ab\x18cd", PasswordMode::Unicode, 4).unwrap();
        assert_eq!(bytes, b"ab\x18cd");
        assert_eq!(notice, PasswordWriteNotice::None);
        let (bytes, _) = password_bytes_for_write(b"ab\x7fcd", PasswordMode::Unicode, 4).unwrap();
        assert_eq!(bytes, b"ab\x7fcd");
    }

    #[test]
    fn write_password_unicode_rejects_invalid_or_unencodable_values() {
        assert!(password_bytes_for_write(b"bad\xff", PasswordMode::Unicode, 6).is_err());
        assert!(password_bytes_for_write("😀".as_bytes(), PasswordMode::Unicode, 4).is_err());
        let (_, notice) = password_bytes_for_write("😀".as_bytes(), PasswordMode::Auto, 4).unwrap();
        assert_eq!(notice, PasswordWriteNotice::Warning);
        assert!(password_bytes_for_write(b"bad\xff", PasswordMode::Auto, 6).is_err());
    }

    #[test]
    fn write_password_unicode_uses_qpdfs_utf8_validity_rules() {
        // qpdf's decoder accepts UTF-8-encoded surrogates as valid UTF-8
        // (`QUtil.cc:1463-1525`), so `unicode` mode reaches the PDFDoc
        // encodability check instead of the "not valid UTF-8" error.
        let error = password_bytes_for_write(b"\xed\xa0\x80", PasswordMode::Unicode, 4)
            .unwrap_err()
            .to_string();
        assert!(error.contains("cannot be encoded"), "{error}");
        assert!(password_bytes_for_write(b"\xfe\xff\x00A", PasswordMode::Unicode, 6).is_err());
    }
}
