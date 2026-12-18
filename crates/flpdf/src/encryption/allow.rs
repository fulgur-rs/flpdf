//! qpdf's revision-aware permission queries (`QPDF::allow*`).
//!
//! qpdf correspondence: `QPDF::isEncrypted(int& R, int& P)` and the nine `QPDF::allow*` methods (`include/qpdf/QPDF.hh:528-544`, `libqpdf/QPDF_encryption.cc:1232-1420`).
//!
//! Each query re-reads `/P`, `/R`, and `/V` from the live trailer's
//! `/Encrypt` dictionary, exactly as qpdf's `isEncrypted(R, P)` does, and then
//! interprets the `/P` bits according to the security handler revision.
//! Revision 2 has no bits 9-12, so qpdf derives accessibility from bit 5,
//! assembly from bit 4, and form filling from bit 6 for that revision.

use std::io::{Read, Seek};

use crate::{Pdf, Result};

/// Test bit `bit` of `P`, numbered from 1 as in the PDF specification
/// (`QPDF_encryption.cc:1280-1284`).
fn is_bit_set(p: i32, bit: u32) -> bool {
    (p & (1 << (bit - 1))) != 0
}

impl<R: Read + Seek> Pdf<R> {
    /// Return qpdf's `isEncrypted(R, P, V, ...)` trailer projection.
    ///
    /// `None` when the document is not encrypted. Otherwise `(R, P, V)` read
    /// from the live trailer `/Encrypt` dictionary in qpdf's order: the three
    /// child handles are fetched (`/P`, `/R`, `/V`) before any value is read,
    /// so a malformed `/Encrypt` emits its type warnings in qpdf's order.
    pub(crate) fn encryption_parameters(&mut self) -> Result<Option<(i32, i32, i32)>> {
        if !self.is_encrypted() {
            return Ok(None);
        }
        let encrypt = self.trailer().try_get_key(b"/Encrypt")?;
        let p_value = encrypt.try_get_key(b"/P")?;
        let r_value = encrypt.try_get_key(b"/R")?;
        let v_value = encrypt.try_get_key(b"/V")?;
        let p = crate::encryption::qpdf_permission_i32(p_value.try_get_int_value()?);
        let r = r_value.try_get_int_value_as_int()?;
        let v = v_value.try_get_int_value_as_int()?;
        Ok(Some((r, p, v)))
    }

    /// Apply one qpdf `allow*` predicate: `true` for an unencrypted document,
    /// otherwise the predicate over `(R, P)`.
    fn allow_with(&mut self, predicate: impl FnOnce(i32, i32) -> bool) -> Result<bool> {
        Ok(match self.encryption_parameters()? {
            Some((r, p, _)) => predicate(r, p),
            None => true,
        })
    }

    /// Whether text and graphics may be extracted for accessibility.
    ///
    /// Always `true` for an unencrypted document. For security handler
    /// revisions below 3 this reads `/P` bit 5; otherwise bit 10.
    ///
    /// # Errors
    ///
    /// Propagates a failure to resolve the trailer's `/Encrypt` dictionary
    /// or its `/P`, `/R`, `/V` entries.
    pub fn allow_accessibility(&mut self) -> Result<bool> {
        self.allow_with(|r, p| {
            if r < 3 {
                is_bit_set(p, 5)
            } else {
                is_bit_set(p, 10)
            }
        })
    }

    /// Whether text and graphics may be extracted for any purpose (`/P` bit 5).
    ///
    /// Always `true` for an unencrypted document.
    ///
    /// # Errors
    ///
    /// Same as [`Pdf::allow_accessibility`].
    pub fn allow_extract_all(&mut self) -> Result<bool> {
        self.allow_with(|_, p| is_bit_set(p, 5))
    }

    /// Whether the document may be printed at all (`/P` bit 3).
    ///
    /// Always `true` for an unencrypted document.
    ///
    /// # Errors
    ///
    /// Same as [`Pdf::allow_accessibility`].
    pub fn allow_print_low_res(&mut self) -> Result<bool> {
        self.allow_with(|_, p| is_bit_set(p, 3))
    }

    /// Whether the document may be printed at full quality.
    ///
    /// Requires `/P` bit 3, and for security handler revisions 3 and later
    /// also bit 12. Always `true` for an unencrypted document.
    ///
    /// # Errors
    ///
    /// Same as [`Pdf::allow_accessibility`].
    pub fn allow_print_high_res(&mut self) -> Result<bool> {
        self.allow_with(|r, p| is_bit_set(p, 3) && !(r >= 3 && !is_bit_set(p, 12)))
    }

    /// Whether pages may be inserted, rotated, or deleted.
    ///
    /// For security handler revisions below 3 this reads `/P` bit 4;
    /// otherwise bit 11. Always `true` for an unencrypted document.
    ///
    /// # Errors
    ///
    /// Same as [`Pdf::allow_accessibility`].
    pub fn allow_modify_assembly(&mut self) -> Result<bool> {
        self.allow_with(|r, p| {
            if r < 3 {
                is_bit_set(p, 4)
            } else {
                is_bit_set(p, 11)
            }
        })
    }

    /// Whether interactive form fields may be filled in.
    ///
    /// For security handler revisions below 3 this reads `/P` bit 6;
    /// otherwise bit 9. Always `true` for an unencrypted document.
    ///
    /// # Errors
    ///
    /// Same as [`Pdf::allow_accessibility`].
    pub fn allow_modify_form(&mut self) -> Result<bool> {
        self.allow_with(|r, p| {
            if r < 3 {
                is_bit_set(p, 6)
            } else {
                is_bit_set(p, 9)
            }
        })
    }

    /// Whether annotations may be added or modified (`/P` bit 6).
    ///
    /// Always `true` for an unencrypted document.
    ///
    /// # Errors
    ///
    /// Same as [`Pdf::allow_accessibility`].
    pub fn allow_modify_annotation(&mut self) -> Result<bool> {
        self.allow_with(|_, p| is_bit_set(p, 6))
    }

    /// Whether the document may be modified in other ways (`/P` bit 4).
    ///
    /// Always `true` for an unencrypted document.
    ///
    /// # Errors
    ///
    /// Same as [`Pdf::allow_accessibility`].
    pub fn allow_modify_other(&mut self) -> Result<bool> {
        self.allow_with(|_, p| is_bit_set(p, 4))
    }

    /// Whether every kind of modification is permitted.
    ///
    /// Requires `/P` bits 4 and 6, and for security handler revisions 3 and
    /// later also bits 9 and 11. Always `true` for an unencrypted document.
    ///
    /// # Errors
    ///
    /// Same as [`Pdf::allow_accessibility`].
    pub fn allow_modify_all(&mut self) -> Result<bool> {
        self.allow_with(|r, p| {
            let mut status = is_bit_set(p, 4) && is_bit_set(p, 6);
            if r >= 3 {
                status = status && is_bit_set(p, 9) && is_bit_set(p, 11);
            }
            status
        })
    }
}
