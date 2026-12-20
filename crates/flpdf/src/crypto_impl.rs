//! Pluggable crypto implementation interface.
//!
//! qpdf correspondence: the `QPDFCryptoImpl` interface, which has no `.cc` file.
//!
//! This is qpdf's `QPDFCryptoImpl` (`include/qpdf/QPDFCryptoImpl.hh`): the
//! random-number, MD5, SHA-2, RC4 and AES ("rijndael") operations every
//! encryption, hashing and ID-generation path goes through. Most users never
//! touch it. To supply your own implementation, implement [`CryptoImpl`],
//! register it with [`CryptoProvider::register_impl`], and make it the default
//! with [`CryptoProvider::set_default_provider`].
//!
//! Deviation (B): qpdf's raw-pointer arguments become slices and fixed-size
//! arrays, its `void` methods that throw return [`Result`], and
//! `rijndael_init` takes the initial CBC block by value. qpdf's
//! `Pl_AES_PDF` never reads its `cbc_block` buffer after `rijndael_init`, so
//! the implementation keeping the chaining state itself changes no output.
//!
//! [`CryptoProvider::register_impl`]: crate::crypto_provider::CryptoProvider::register_impl
//! [`CryptoProvider::set_default_provider`]: crate::crypto_provider::CryptoProvider::set_default_provider

use crate::Result;

/// Size in bytes of one AES block, qpdf's `QPDFCryptoImpl::rijndael_buf_size`.
pub const RIJNDAEL_BUF_SIZE: usize = 16;

/// An MD5 digest, qpdf's `QPDFCryptoImpl::MD5_Digest`.
pub type Md5Digest = [u8; 16];

/// One crypto backend, as qpdf's `QPDFCryptoImpl`.
///
/// Each method mirrors the qpdf method of the same name. A fresh instance is
/// created for every use (see [`CryptoProvider::get_impl`]), so an
/// implementation keeps at most one MD5, one SHA-2 and one cipher state at a
/// time, as qpdf's providers do.
///
/// [`CryptoProvider::get_impl`]: crate::crypto_provider::CryptoProvider::get_impl
pub trait CryptoImpl {
    /// Fill `data` with cryptographically secure random bytes.
    ///
    /// # Errors
    ///
    /// Returns an error when the random source fails.
    fn provide_random_data(&mut self, data: &mut [u8]) -> Result<()>;

    /// Start a new MD5 computation.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend fails.
    fn md5_init(&mut self) -> Result<()>;

    /// Add `data` to the MD5 computation.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend fails.
    fn md5_update(&mut self, data: &[u8]) -> Result<()>;

    /// Finish the MD5 computation.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend fails.
    fn md5_finalize(&mut self) -> Result<()>;

    /// Return the finished MD5 digest.
    fn md5_digest(&mut self) -> Md5Digest;

    /// Start a new SHA-2 computation with `bits` of 256, 384 or 512.
    ///
    /// # Errors
    ///
    /// Returns an error for any other `bits` value or when the backend fails.
    fn sha2_init(&mut self, bits: i32) -> Result<()>;

    /// Add `data` to the SHA-2 computation.
    ///
    /// # Errors
    ///
    /// Returns an error when no computation is in progress or the backend
    /// fails.
    fn sha2_update(&mut self, data: &[u8]) -> Result<()>;

    /// Finish the SHA-2 computation.
    ///
    /// # Errors
    ///
    /// Returns an error when no computation is in progress or the backend
    /// fails.
    fn sha2_finalize(&mut self) -> Result<()>;

    /// Return the finished SHA-2 digest (`bits / 8` bytes).
    ///
    /// # Errors
    ///
    /// Returns an error when no computation was started.
    fn sha2_digest(&mut self) -> Result<Vec<u8>>;

    /// Start RC4 with `key`.
    ///
    /// qpdf also accepts `key_len == -1` to mean a NUL-terminated key; pass
    /// the bytes before the NUL instead.
    ///
    /// # Errors
    ///
    /// Returns an error for an unusable key or when the backend fails.
    fn rc4_init(&mut self, key: &[u8]) -> Result<()>;

    /// Encrypt or decrypt `data` in place, continuing the RC4 key stream.
    ///
    /// # Errors
    ///
    /// Returns an error when RC4 was not started or the backend fails.
    fn rc4_process(&mut self, data: &mut [u8]) -> Result<()>;

    /// Release the RC4 state.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend fails.
    fn rc4_finalize(&mut self) -> Result<()>;

    /// Start AES with a 16-, 24- or 32-byte `key`. In CBC mode `cbc_block`
    /// is the initialization vector; in ECB mode it is ignored.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend fails.
    fn rijndael_init(
        &mut self,
        encrypt: bool,
        key: &[u8],
        cbc_mode: bool,
        cbc_block: [u8; RIJNDAEL_BUF_SIZE],
    ) -> Result<()>;

    /// Encrypt or decrypt one block from `input` into `output`.
    ///
    /// # Errors
    ///
    /// Returns an error when AES was not started or the backend fails.
    fn rijndael_process(
        &mut self,
        input: &[u8; RIJNDAEL_BUF_SIZE],
        output: &mut [u8; RIJNDAEL_BUF_SIZE],
    ) -> Result<()>;

    /// Release the AES state.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend fails.
    fn rijndael_finalize(&mut self) -> Result<()>;
}
