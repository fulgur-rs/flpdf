//! The OpenSSL crypto implementation, registered as `openssl` when flpdf is
//! built with the `crypto-openssl` feature.
//!
//! qpdf correspondence: `libqpdf/QPDFCrypto_openssl.cc` for OpenSSL 3, via the `openssl` crate.
//!
//! RC4 is fetched from the OpenSSL `legacy` provider in a private library context, as
//! qpdf's `RC4Loader` does.
//!
//! Deviation (B): the `openssl` crate's safe wrappers stand in for the raw
//! `EVP_*` calls. Each qpdf call keeps its order; a finished digest context
//! is dropped instead of reset, which is what `EVP_DigestFinal` does to it.

use std::sync::OnceLock;

use openssl::cipher::{Cipher, CipherRef};
use openssl::cipher_ctx::CipherCtx;
use openssl::error::ErrorStack;
use openssl::lib_ctx::LibCtx;
use openssl::md::Md;
use openssl::md_ctx::MdCtx;
use openssl::provider::Provider;

use crate::crypto_impl::{CryptoImpl, Md5Digest, RIJNDAEL_BUF_SIZE};
use crate::{Error, Result};

/// qpdf `QPDFCrypto_openssl`.
#[derive(Default)]
pub(crate) struct CryptoOpenssl {
    md_ctx: Option<MdCtx>,
    md_out: Vec<u8>,
    sha2_bits: usize,
    cipher_ctx: Option<CipherCtx>,
}

/// qpdf `check_openssl` (`QPDFCrypto_openssl.cc:93-104`): report the first
/// queued OpenSSL error.
fn check_openssl(stack: ErrorStack) -> Error {
    let detail = stack
        .errors()
        .first()
        .map(ToString::to_string)
        .unwrap_or_default();
    Error::System(format!("OpenSSL error: {detail}"))
}

/// qpdf `RC4Loader` (`QPDFCrypto_openssl.cc:28-79`): the RC4 cipher from the
/// `legacy` provider, loaded once per process.
struct Rc4Loader {
    // Field order is drop order: the cipher, then the provider, then the
    // library context, as qpdf's destructor frees them.
    rc4: Cipher,
    _legacy: Provider,
    _libctx: LibCtx,
}

impl Rc4Loader {
    fn get_rc4() -> Result<&'static CipherRef> {
        static LOADER: OnceLock<std::result::Result<Rc4Loader, String>> = OnceLock::new();
        match LOADER.get_or_init(Rc4Loader::new) {
            Ok(loader) => Ok(&loader.rc4),
            Err(message) => Err(Error::System(message.clone())), // cov:ignore: only when OpenSSL cannot load its legacy provider or RC4
        }
    }

    fn new() -> std::result::Result<Self, String> {
        let libctx =
            LibCtx::new().map_err(|_| "unable to create openssl library context".to_owned())?;
        let legacy = Provider::load(Some(&libctx), "legacy")
            .map_err(|_| "unable to load openssl legacy provider".to_owned())?;
        let rc4 = Cipher::fetch(Some(&libctx), "RC4", None)
            .map_err(|_| "unable to load openssl rc4 algorithm".to_owned())?;
        Ok(Self {
            rc4,
            _legacy: legacy,
            _libctx: libctx,
        })
    }
}

impl CryptoOpenssl {
    fn md_ctx(&mut self) -> Result<&mut MdCtx> {
        self.md_ctx
            .as_mut()
            .ok_or_else(|| Error::Internal("QPDFCrypto_openssl: digest not initialized".to_owned()))
    }

    fn cipher_ctx(&mut self) -> Result<&mut CipherCtx> {
        self.cipher_ctx
            .as_mut()
            .ok_or_else(|| Error::Internal("QPDFCrypto_openssl: cipher not initialized".to_owned()))
    }

    fn digest_init(&mut self, md: &openssl::md::MdRef) -> Result<()> {
        let mut ctx = MdCtx::new().map_err(check_openssl)?;
        ctx.digest_init(md).map_err(check_openssl)?;
        self.md_ctx = Some(ctx);
        Ok(())
    }

    /// qpdf `MD5_finalize`/`SHA2_finalize` (`QPDFCrypto_openssl.cc:186-208`):
    /// finish the digest if one is in progress.
    fn digest_finalize(&mut self) -> Result<()> {
        if let Some(mut ctx) = self.md_ctx.take() {
            let mut out = vec![0; ctx.size()];
            ctx.digest_final(&mut out).map_err(check_openssl)?;
            self.md_out = out;
        }
        Ok(())
    }
}

impl CryptoImpl for CryptoOpenssl {
    fn provide_random_data(&mut self, data: &mut [u8]) -> Result<()> {
        openssl::rand::rand_bytes(data).map_err(check_openssl)
    }

    fn md5_init(&mut self) -> Result<()> {
        self.digest_init(Md::md5())
    }

    fn md5_update(&mut self, data: &[u8]) -> Result<()> {
        self.md_ctx()?.digest_update(data).map_err(check_openssl)
    }

    fn md5_finalize(&mut self) -> Result<()> {
        self.digest_finalize()
    }

    fn md5_digest(&mut self) -> Md5Digest {
        let mut digest = Md5Digest::default();
        let len = self.md_out.len().min(digest.len());
        digest[..len].copy_from_slice(&self.md_out[..len]);
        digest
    }

    fn sha2_init(&mut self, bits: i32) -> Result<()> {
        let md = match bits {
            256 => Md::sha256(),
            384 => Md::sha384(),
            512 => Md::sha512(),
            _ => return Err(Error::Internal(format!("unsupported key length: {bits}"))),
        };
        self.sha2_bits = usize::try_from(bits).expect("bits is 256, 384 or 512");
        self.digest_init(md)
    }

    fn sha2_update(&mut self, data: &[u8]) -> Result<()> {
        self.md_ctx()?.digest_update(data).map_err(check_openssl)
    }

    fn sha2_finalize(&mut self) -> Result<()> {
        self.digest_finalize()
    }

    fn sha2_digest(&mut self) -> Result<Vec<u8>> {
        let len = self.sha2_bits / 8;
        if self.md_out.len() < len {
            return Err(Error::Internal(
                "SHA2 digest requested before finalize".to_owned(),
            ));
        }
        Ok(self.md_out[..len].to_vec())
    }

    fn rc4_init(&mut self, key: &[u8]) -> Result<()> {
        // qpdf-deviation: QPDFCrypto_openssl::RC4_init hands OpenSSL an
        // empty key unchecked (QPDFCrypto_openssl.cc:155-170), which crashes
        // the legacy RC4 key schedule; this reports a logic error instead,
        // as the native implementation does.
        if key.is_empty() {
            return Err(Error::Internal("RC4 key must not be empty".to_owned()));
        }
        let rc4 = Rc4Loader::get_rc4()?;
        let mut ctx = CipherCtx::new().map_err(check_openssl)?;
        ctx.encrypt_init(Some(rc4), None, None)
            .map_err(check_openssl)?;
        ctx.set_key_length(key.len()).map_err(check_openssl)?;
        ctx.encrypt_init(None, Some(key), None)
            .map_err(check_openssl)?;
        self.cipher_ctx = Some(ctx);
        Ok(())
    }

    fn rc4_process(&mut self, data: &mut [u8]) -> Result<()> {
        let input = data.to_vec();
        self.cipher_ctx()?
            .cipher_update(&input, Some(data))
            .map_err(check_openssl)?;
        Ok(())
    }

    fn rc4_finalize(&mut self) -> Result<()> {
        self.cipher_ctx = None;
        Ok(())
    }

    fn rijndael_init(
        &mut self,
        encrypt: bool,
        key: &[u8],
        cbc_mode: bool,
        cbc_block: [u8; RIJNDAEL_BUF_SIZE],
    ) -> Result<()> {
        let (cipher, key_len) = match key.len() {
            32 if cbc_mode => (Cipher::aes_256_cbc(), 32),
            32 => (Cipher::aes_256_ecb(), 32),
            24 if cbc_mode => (Cipher::aes_192_cbc(), 24),
            24 => (Cipher::aes_192_ecb(), 24),
            _ if cbc_mode => (Cipher::aes_128_cbc(), 16),
            _ => (Cipher::aes_128_ecb(), 16),
        };
        // qpdf hands OpenSSL the caller's key pointer, from which AES-128
        // reads 16 bytes; a shorter key is zero-filled here instead of read
        // past its end.
        let mut provider_key = vec![0_u8; key_len];
        let take = key.len().min(key_len);
        provider_key[..take].copy_from_slice(&key[..take]);
        let iv = cbc_mode.then_some(&cbc_block[..]);
        let mut ctx = CipherCtx::new().map_err(check_openssl)?;
        if encrypt {
            ctx.encrypt_init(Some(cipher), Some(&provider_key), iv)
        } else {
            ctx.decrypt_init(Some(cipher), Some(&provider_key), iv)
        }
        .map_err(check_openssl)?;
        ctx.set_padding(false);
        self.cipher_ctx = Some(ctx);
        Ok(())
    }

    fn rijndael_process(
        &mut self,
        input: &[u8; RIJNDAEL_BUF_SIZE],
        output: &mut [u8; RIJNDAEL_BUF_SIZE],
    ) -> Result<()> {
        // The `openssl` crate asks for room for one more block than the
        // input, although with padding off a whole block yields exactly one.
        let mut scratch = [0_u8; 2 * RIJNDAEL_BUF_SIZE];
        self.cipher_ctx()?
            .cipher_update(input, Some(&mut scratch))
            .map_err(check_openssl)?;
        output.copy_from_slice(&scratch[..RIJNDAEL_BUF_SIZE]);
        Ok(())
    }

    fn rijndael_finalize(&mut self) -> Result<()> {
        self.cipher_ctx = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto_native::CryptoNative;

    /// Drive the same operations through both providers and compare.
    fn run(crypto: &mut dyn CryptoImpl) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        crypto.md5_init().unwrap();
        crypto.md5_update(b"message digest").unwrap();
        crypto.md5_finalize().unwrap();
        crypto.md5_finalize().unwrap();
        out.push(crypto.md5_digest().to_vec());
        for bits in [256, 384, 512] {
            crypto.sha2_init(bits).unwrap();
            crypto.sha2_update(b"abc").unwrap();
            crypto.sha2_finalize().unwrap();
            out.push(crypto.sha2_digest().unwrap());
        }
        for key in [
            &b"Key"[..],
            &[0x55; 16][..],
            &(0..=255).collect::<Vec<u8>>()[..],
        ] {
            crypto.rc4_init(key).unwrap();
            let mut data = b"Plaintext that spans more than one call".to_vec();
            let (a, b) = data.split_at_mut(9);
            crypto.rc4_process(a).unwrap();
            crypto.rc4_process(b).unwrap();
            crypto.rc4_finalize().unwrap();
            out.push(data);
        }
        for key_len in [5, 16, 24, 32, 40] {
            let key: Vec<u8> = (0..key_len).map(|i| (i * 7 + 1) as u8).collect();
            for cbc in [true, false] {
                for encrypt in [true, false] {
                    crypto.rijndael_init(encrypt, &key, cbc, [9; 16]).unwrap();
                    for block in 0..3_u8 {
                        let input = [block.wrapping_mul(31); 16];
                        let mut output = [0; 16];
                        crypto.rijndael_process(&input, &mut output).unwrap();
                        out.push(output.to_vec());
                    }
                    crypto.rijndael_finalize().unwrap();
                }
            }
        }
        out
    }

    #[test]
    fn openssl_matches_native() {
        let native = run(&mut CryptoNative::default());
        let openssl = run(&mut CryptoOpenssl::default());
        assert_eq!(native, openssl);
    }

    #[test]
    fn openssl_errors_follow_qpdf() {
        let mut crypto = CryptoOpenssl::default();
        assert_eq!(
            crypto.sha2_init(128).unwrap_err().to_string(),
            Error::Internal("unsupported key length: 128".to_owned()).to_string()
        );
        // Before any SHA-2 size is chosen qpdf returns an empty digest.
        assert_eq!(crypto.sha2_digest().unwrap(), Vec::<u8>::new());
        crypto.sha2_init(256).unwrap();
        assert!(matches!(crypto.sha2_digest(), Err(Error::Internal(_))));
        crypto.sha2_finalize().unwrap();
        assert!(matches!(crypto.md5_update(b"x"), Err(Error::Internal(_))));
        assert!(matches!(
            crypto.rc4_process(&mut [0]),
            Err(Error::Internal(_))
        ));
        assert_eq!(CryptoOpenssl::default().md5_digest(), [0; 16]);
        assert!(matches!(crypto.rc4_init(b""), Err(Error::Internal(_))));
        let mut a = [0_u8; 32];
        let mut b = [0_u8; 32];
        crypto.provide_random_data(&mut a).unwrap();
        crypto.provide_random_data(&mut b).unwrap();
        assert_ne!(a, b);
        let error = check_openssl(ErrorStack::get());
        assert!(error.to_string().contains("OpenSSL error: "));
    }
}
