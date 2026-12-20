//! Incremental MD5, qpdf's `MD5` class.
//!
//! qpdf correspondence: `libqpdf/MD5.cc`, without its file and stream helpers.
//!
//! Every MD5 in flpdf goes through this type, which takes its implementation
//! from [`CryptoProvider::get_impl`], as qpdf's does.
//!
//! [`CryptoProvider::get_impl`]: crate::crypto_provider::CryptoProvider::get_impl

use crate::crypto_impl::{CryptoImpl, Md5Digest};
use crate::crypto_provider::CryptoProvider;
use crate::Result;

/// qpdf `MD5`.
pub(crate) struct Md5 {
    crypto: Box<dyn CryptoImpl>,
}

impl Md5 {
    /// qpdf `MD5::MD5` / `MD5::init` (`MD5.cc:9-19`).
    pub(crate) fn new() -> Result<Self> {
        let mut crypto = CryptoProvider::get_impl()?;
        crypto.md5_init()?;
        Ok(Self { crypto })
    }

    /// qpdf `MD5::reset` (`MD5.cc:27-31`).
    pub(crate) fn reset(&mut self) -> Result<()> {
        *self = Self::new()?;
        Ok(())
    }

    /// qpdf `MD5::encodeDataIncrementally` (`MD5.cc:48-52`).
    pub(crate) fn encode_data_incrementally(&mut self, data: &[u8]) -> Result<()> {
        self.crypto.md5_update(data)
    }

    /// qpdf `MD5::digest` (`MD5.cc:92-97`).
    pub(crate) fn digest(&mut self) -> Result<Md5Digest> {
        self.crypto.md5_finalize()?;
        Ok(self.crypto.md5_digest())
    }

    /// qpdf `MD5::unparse` (`MD5.cc:111-118`): the digest in lowercase hex.
    pub(crate) fn unparse(&mut self) -> Result<String> {
        Ok(hex::encode(self.digest()?))
    }

    /// The MD5 of `data`: `encodeDataIncrementally` then `digest` on a fresh
    /// instance, the shape of qpdf's `MD5::getDataChecksum` (`MD5.cc:120-126`)
    /// without the hex encoding.
    pub(crate) fn digest_of(data: &[u8]) -> Result<Md5Digest> {
        let mut md5 = Self::new()?;
        md5.encode_data_incrementally(data)?;
        md5.digest()
    }
}

#[cfg(test)]
mod tests {
    use super::Md5;

    #[test]
    fn digest_matches_rfc_1321_and_reset_starts_over() {
        let mut md5 = Md5::new().unwrap();
        md5.encode_data_incrementally(b"message ").unwrap();
        md5.encode_data_incrementally(b"digest").unwrap();
        assert_eq!(md5.unparse().unwrap(), "f96b697d7cb7938d525a2f31aaf161d0");
        // A second digest of a finished computation returns the same value.
        assert_eq!(md5.unparse().unwrap(), "f96b697d7cb7938d525a2f31aaf161d0");
        md5.reset().unwrap();
        assert_eq!(md5.unparse().unwrap(), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(
            hex::encode(Md5::digest_of(b"abc").unwrap()),
            "900150983cd24fb0d6963f7d28e17f72"
        );
    }
}
