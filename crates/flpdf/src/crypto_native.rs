//! The built-in pure-Rust crypto implementation, registered as `native`.
//!
//! qpdf correspondence: `libqpdf/QPDFCrypto_native.cc` on RustCrypto hashes and AES.
//!
//! It also covers the helper classes that file delegates to: `MD5_native`,
//! `SHA2_native`, `RC4_native`, `AES_PDF_native` and
//! `SecureRandomDataProvider`.
//!
//! Deviation (B): the MD5, SHA-2 and AES block primitives come from the
//! RustCrypto `md-5`, `sha2` and `aes` crates instead of qpdf's bundled C
//! sources, and random bytes come from `getrandom` instead of
//! `SecureRandomDataProvider`. The RC4 key schedule and the CBC chaining
//! around each AES block are qpdf's own (`RC4_native.cc`,
//! `AES_PDF_native.cc:42-66`). None of this depends on C code, so this
//! implementation also builds for WebAssembly.
//!
//! Deviation (B): an AES key that is not 16, 24 or 32 bytes long selects
//! AES-128 with the key's first 16 bytes (zero-filled when shorter), which is
//! what qpdf's OpenSSL and GnuTLS providers do
//! (`QPDFCrypto_openssl.cc:225-241`, `QPDFCrypto_gnutls.cc:197-213`). qpdf's
//! own native provider has no defined behavior for such keys.

use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};
use md5::Digest as _;

use crate::crypto_impl::{CryptoImpl, Md5Digest, RIJNDAEL_BUF_SIZE};
use crate::{Error, Result};

/// qpdf `QPDFCrypto_native`.
///
/// Like qpdf's `std::shared_ptr` members, the SHA-2, RC4 and AES states are
/// allocated only when started. The MD5 state is kept inline: qpdf's writer
/// computes an object key with MD5 for every object it writes, so a fresh
/// instance per object is the common case and should cost one allocation.
#[derive(Default)]
pub(crate) struct CryptoNative {
    md5: Option<Md5Native>,
    sha2: Option<Box<Sha2Native>>,
    rc4: Option<Box<Rc4Native>>,
    aes_pdf: Option<Box<AesPdfNative>>,
}

/// qpdf `MD5_native`: the running hash until `finalize`, then the digest.
struct Md5Native {
    context: md5::Md5,
    digest: Option<Md5Digest>,
}

/// qpdf `SHA2_native`.
struct Sha2Native {
    context: Sha2Context,
    digest: Option<Vec<u8>>,
}

enum Sha2Context {
    Bits256(sha2::Sha256),
    Bits384(sha2::Sha384),
    Bits512(sha2::Sha512),
}

/// qpdf `RC4_native` (`libqpdf/RC4_native.cc`).
struct Rc4Native {
    state: [u8; 256],
    x: u8,
    y: u8,
}

/// qpdf `AES_PDF_native` (`libqpdf/AES_PDF_native.cc`).
struct AesPdfNative {
    encrypt: bool,
    cbc_mode: bool,
    cbc_block: [u8; RIJNDAEL_BUF_SIZE],
    cipher: AesCipher,
}

enum AesCipher {
    Aes128(Box<Aes128>),
    Aes192(Box<Aes192>),
    Aes256(Box<Aes256>),
}

impl Rc4Native {
    /// qpdf `RC4_native::RC4_native` (`RC4_native.cc:18-36`).
    fn new(key: &[u8]) -> Self {
        let mut state = [0; 256];
        for (i, byte) in state.iter_mut().enumerate() {
            *byte = i as u8;
        }
        let mut key_index = 0;
        let mut state_index = 0_u8;
        for i in 0..256 {
            state_index = state_index
                .wrapping_add(key[key_index])
                .wrapping_add(state[i]);
            state.swap(i, usize::from(state_index));
            key_index = (key_index + 1) % key.len();
        }
        Self { state, x: 0, y: 0 }
    }

    /// qpdf `RC4_native::process` (`RC4_native.cc:38-55`).
    fn process(&mut self, data: &mut [u8]) {
        for byte in data {
            self.x = self.x.wrapping_add(1);
            self.y = self.y.wrapping_add(self.state[usize::from(self.x)]);
            self.state.swap(usize::from(self.x), usize::from(self.y));
            let key_index =
                self.state[usize::from(self.x)].wrapping_add(self.state[usize::from(self.y)]);
            *byte ^= self.state[usize::from(key_index)];
        }
    }
}

impl AesCipher {
    fn new(key: &[u8]) -> Self {
        match key.len() {
            32 => Self::Aes256(Box::new(Aes256::new(key.try_into().expect("32-byte key")))),
            24 => Self::Aes192(Box::new(Aes192::new(key.try_into().expect("24-byte key")))),
            len => {
                let mut key128 = [0_u8; 16];
                let take = len.min(16);
                key128[..take].copy_from_slice(&key[..take]);
                Self::Aes128(Box::new(Aes128::new(&key128.into())))
            }
        }
    }

    fn encrypt(&self, input: &[u8; RIJNDAEL_BUF_SIZE], output: &mut [u8; RIJNDAEL_BUF_SIZE]) {
        match self {
            Self::Aes128(cipher) => cipher.encrypt_block_b2b(input.into(), output.into()),
            Self::Aes192(cipher) => cipher.encrypt_block_b2b(input.into(), output.into()),
            Self::Aes256(cipher) => cipher.encrypt_block_b2b(input.into(), output.into()),
        }
    }

    fn decrypt(&self, input: &[u8; RIJNDAEL_BUF_SIZE], output: &mut [u8; RIJNDAEL_BUF_SIZE]) {
        match self {
            Self::Aes128(cipher) => cipher.decrypt_block_b2b(input.into(), output.into()),
            Self::Aes192(cipher) => cipher.decrypt_block_b2b(input.into(), output.into()),
            Self::Aes256(cipher) => cipher.decrypt_block_b2b(input.into(), output.into()),
        }
    }
}

impl AesPdfNative {
    /// qpdf `AES_PDF_native::update` (`AES_PDF_native.cc:42-66`).
    fn update(&mut self, input: &[u8; RIJNDAEL_BUF_SIZE], output: &mut [u8; RIJNDAEL_BUF_SIZE]) {
        if self.encrypt {
            let mut block = *input;
            if self.cbc_mode {
                for (byte, chain) in block.iter_mut().zip(self.cbc_block) {
                    *byte ^= chain;
                }
            }
            self.cipher.encrypt(&block, output);
            if self.cbc_mode {
                self.cbc_block = *output;
            }
        } else {
            self.cipher.decrypt(input, output);
            if self.cbc_mode {
                for (byte, chain) in output.iter_mut().zip(self.cbc_block) {
                    *byte ^= chain;
                }
                self.cbc_block = *input;
            }
        }
    }
}

impl Sha2Context {
    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Bits256(hasher) => hasher.update(data),
            Self::Bits384(hasher) => hasher.update(data),
            Self::Bits512(hasher) => hasher.update(data),
        }
    }

    /// qpdf's `sph_sha*_close` returns the digest and reinitializes the same
    /// context (`sha2.c:670-673`, `sha2big.c:209-228`).
    fn finalize_reset(&mut self) -> Vec<u8> {
        match self {
            Self::Bits256(hasher) => hasher.finalize_reset().to_vec(),
            Self::Bits384(hasher) => hasher.finalize_reset().to_vec(),
            Self::Bits512(hasher) => hasher.finalize_reset().to_vec(),
        }
    }
}

fn not_initialized(what: &str) -> Error {
    Error::Internal(format!(
        "QPDFCrypto_native: {what} used before initialization"
    ))
}

impl CryptoImpl for CryptoNative {
    /// qpdf `QPDFCrypto_native::provideRandomData` through
    /// `SecureRandomDataProvider` (`SecureRandomDataProvider.cc:83-90`).
    fn provide_random_data(&mut self, data: &mut [u8]) -> Result<()> {
        getrandom::fill(data)
            .map_err(|_| Error::System("unable to generate secure random data".to_owned()))
    }

    fn md5_init(&mut self) -> Result<()> {
        self.md5 = Some(Md5Native {
            context: md5::Md5::new(),
            digest: None,
        });
        Ok(())
    }

    fn md5_update(&mut self, data: &[u8]) -> Result<()> {
        let md5 = self.md5.as_mut().ok_or_else(|| not_initialized("MD5"))?;
        // Once finalized, qpdf's context keeps absorbing data that can never
        // reach the digest, because `finalize` is then a no-op; skipping it
        // gives the same digest.
        if md5.digest.is_none() {
            md5.context.update(data);
        }
        Ok(())
    }

    /// qpdf `MD5_native::finalize`, a no-op once finalized
    /// (`MD5_native.cc:157-187`).
    fn md5_finalize(&mut self) -> Result<()> {
        let md5 = self.md5.as_mut().ok_or_else(|| not_initialized("MD5"))?;
        if md5.digest.is_none() {
            md5.digest = Some(md5.context.finalize_reset().into());
        }
        Ok(())
    }

    /// qpdf `MD5_native::digest`: the digest buffer, which is all zeroes
    /// until `finalize` fills it (`MD5_native.cc:104-115,189-193`).
    fn md5_digest(&mut self) -> Md5Digest {
        self.md5
            .as_ref()
            .and_then(|md5| md5.digest)
            .unwrap_or_default()
    }

    /// qpdf `SHA2_native::SHA2_native` (`SHA2_native.cc:7-23`).
    fn sha2_init(&mut self, bits: i32) -> Result<()> {
        let context = match bits {
            256 => Sha2Context::Bits256(sha2::Sha256::new()),
            384 => Sha2Context::Bits384(sha2::Sha384::new()),
            512 => Sha2Context::Bits512(sha2::Sha512::new()),
            _ => {
                return Err(Error::Internal(
                    "SHA2_native has bits != 256, 384, or 512".to_owned(),
                ))
            }
        };
        self.sha2 = Some(Box::new(Sha2Native {
            context,
            digest: None,
        }));
        Ok(())
    }

    fn sha2_update(&mut self, data: &[u8]) -> Result<()> {
        let sha2 = self.sha2.as_mut().ok_or_else(|| not_initialized("SHA2"))?;
        sha2.context.update(data);
        Ok(())
    }

    fn sha2_finalize(&mut self) -> Result<()> {
        let sha2 = self.sha2.as_mut().ok_or_else(|| not_initialized("SHA2"))?;
        sha2.digest = Some(sha2.context.finalize_reset());
        Ok(())
    }

    fn sha2_digest(&mut self) -> Result<Vec<u8>> {
        // qpdf-deviation: SHA2_native::getRawDigest before finalize reads
        // the uninitialized result buffer (SHA2_native.cc:66-87); this
        // reports a logic error instead.
        self.sha2
            .as_ref()
            .and_then(|sha2| sha2.digest.clone())
            .ok_or_else(|| Error::Internal("SHA2 digest requested before finalize".to_owned()))
    }

    fn rc4_init(&mut self, key: &[u8]) -> Result<()> {
        // qpdf-deviation: RC4_native with an empty key divides by zero
        // (RC4_native.cc:28-33); this reports a logic error instead.
        if key.is_empty() {
            return Err(Error::Internal("RC4 key must not be empty".to_owned()));
        }
        self.rc4 = Some(Box::new(Rc4Native::new(key)));
        Ok(())
    }

    fn rc4_process(&mut self, data: &mut [u8]) -> Result<()> {
        self.rc4
            .as_mut()
            .ok_or_else(|| not_initialized("RC4"))?
            .process(data);
        Ok(())
    }

    /// qpdf `QPDFCrypto_native::RC4_finalize`, which does nothing.
    fn rc4_finalize(&mut self) -> Result<()> {
        Ok(())
    }

    fn rijndael_init(
        &mut self,
        encrypt: bool,
        key: &[u8],
        cbc_mode: bool,
        cbc_block: [u8; RIJNDAEL_BUF_SIZE],
    ) -> Result<()> {
        self.aes_pdf = Some(Box::new(AesPdfNative {
            encrypt,
            cbc_mode,
            cbc_block,
            cipher: AesCipher::new(key),
        }));
        Ok(())
    }

    fn rijndael_process(
        &mut self,
        input: &[u8; RIJNDAEL_BUF_SIZE],
        output: &mut [u8; RIJNDAEL_BUF_SIZE],
    ) -> Result<()> {
        self.aes_pdf
            .as_mut()
            .ok_or_else(|| not_initialized("AES"))?
            .update(input, output);
        Ok(())
    }

    /// qpdf `QPDFCrypto_native::rijndael_finalize`, which does nothing.
    fn rijndael_finalize(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn md5_matches_rfc_1321_and_finalize_is_idempotent() {
        let mut crypto = CryptoNative::default();
        assert_eq!(crypto.md5_digest(), [0; 16]);
        crypto.md5_init().unwrap();
        crypto.md5_update(b"a").unwrap();
        crypto.md5_update(b"bc").unwrap();
        assert_eq!(crypto.md5_digest(), [0; 16]);
        crypto.md5_finalize().unwrap();
        crypto.md5_update(b"ignored after finalize").unwrap();
        crypto.md5_finalize().unwrap();
        assert_eq!(
            hex(&crypto.md5_digest()),
            "900150983cd24fb0d6963f7d28e17f72"
        );
    }

    #[test]
    fn uninitialized_states_are_logic_errors() {
        let mut crypto = CryptoNative::default();
        assert!(matches!(crypto.md5_update(b"x"), Err(Error::Internal(_))));
        assert!(matches!(crypto.md5_finalize(), Err(Error::Internal(_))));
        assert!(matches!(crypto.sha2_update(b"x"), Err(Error::Internal(_))));
        assert!(matches!(crypto.sha2_finalize(), Err(Error::Internal(_))));
        assert!(matches!(crypto.sha2_digest(), Err(Error::Internal(_))));
        assert!(matches!(
            crypto.rc4_process(&mut [0]),
            Err(Error::Internal(_))
        ));
        let mut out = [0; 16];
        assert!(matches!(
            crypto.rijndael_process(&[0; 16], &mut out),
            Err(Error::Internal(_))
        ));
        crypto.rc4_finalize().unwrap();
        crypto.rijndael_finalize().unwrap();
    }

    #[test]
    fn sha2_sizes_and_reset_after_finalize() {
        let mut crypto = CryptoNative::default();
        for (bits, expected) in [
            (
                256,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                384,
                "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
                 8086072ba1e7cc2358baeca134c825a7",
            ),
            (
                512,
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                 2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            ),
        ] {
            crypto.sha2_init(bits).unwrap();
            crypto.sha2_update(b"abc").unwrap();
            crypto.sha2_finalize().unwrap();
            assert_eq!(hex(&crypto.sha2_digest().unwrap()), expected);
            // The context starts over after finalize, as qpdf's does.
            crypto.sha2_update(b"abc").unwrap();
            crypto.sha2_finalize().unwrap();
            assert_eq!(hex(&crypto.sha2_digest().unwrap()), expected);
        }
        assert_eq!(
            crypto.sha2_init(128).unwrap_err().to_string(),
            Error::Internal("SHA2_native has bits != 256, 384, or 512".to_owned()).to_string()
        );
    }

    #[test]
    fn rc4_matches_the_rfc_6229_key_stream_and_rejects_an_empty_key() {
        let mut crypto = CryptoNative::default();
        crypto.rc4_init(&[1, 2, 3, 4, 5]).unwrap();
        let mut data = [0_u8; 16];
        crypto.rc4_process(&mut data[..7]).unwrap();
        crypto.rc4_process(&mut data[7..]).unwrap();
        assert_eq!(hex(&data), "b2396305f03dc027ccc3524a0a1118a8");
        assert!(matches!(crypto.rc4_init(b""), Err(Error::Internal(_))));
    }

    #[test]
    fn aes_cbc_and_ecb_match_nist_vectors() {
        // NIST SP 800-38A F.2.1 (CBC-AES128.Encrypt), first two blocks.
        let key: [u8; 16] = [
            0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf,
            0x4f, 0x3c,
        ];
        let iv: [u8; 16] = core::array::from_fn(|i| i as u8);
        let plain = [
            [
                0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93,
                0x17, 0x2a,
            ],
            [
                0xae, 0x2d, 0x8a, 0x57, 0x1e, 0x03, 0xac, 0x9c, 0x9e, 0xb7, 0x6f, 0xac, 0x45, 0xaf,
                0x8e, 0x51,
            ],
        ];
        let mut crypto = CryptoNative::default();
        crypto.rijndael_init(true, &key, true, iv).unwrap();
        let mut cipher = [[0_u8; 16]; 2];
        for (input, output) in plain.iter().zip(cipher.iter_mut()) {
            crypto.rijndael_process(input, output).unwrap();
        }
        assert_eq!(hex(&cipher[0]), "7649abac8119b246cee98e9b12e9197d");
        assert_eq!(hex(&cipher[1]), "5086cb9b507219ee95db113a917678b2");

        crypto.rijndael_init(false, &key, true, iv).unwrap();
        for (input, expected) in cipher.iter().zip(plain) {
            let mut output = [0; 16];
            crypto.rijndael_process(input, &mut output).unwrap();
            assert_eq!(output, expected);
        }

        // NIST SP 800-38A F.1.1 (ECB-AES128.Encrypt), first block.
        crypto.rijndael_init(true, &key, false, [0; 16]).unwrap();
        let mut ecb = [0; 16];
        crypto.rijndael_process(&plain[0], &mut ecb).unwrap();
        assert_eq!(hex(&ecb), "3ad77bb40d7a3660a89ecaf32466ef97");
        crypto.rijndael_init(false, &key, false, [0; 16]).unwrap();
        let mut back = [0; 16];
        crypto.rijndael_process(&ecb, &mut back).unwrap();
        assert_eq!(back, plain[0]);
    }

    #[test]
    fn aes_key_sizes_follow_the_openssl_provider() {
        let block = [7_u8; 16];
        let encrypt = |key: &[u8]| {
            let mut crypto = CryptoNative::default();
            crypto.rijndael_init(true, key, false, [0; 16]).unwrap();
            let mut out = [0; 16];
            crypto.rijndael_process(&block, &mut out).unwrap();
            out
        };
        let key32: Vec<u8> = (0..32).collect();
        let key24: Vec<u8> = (0..24).collect();
        // A 40-byte key uses its first 16 bytes; a 5-byte key is zero-filled.
        assert_eq!(
            encrypt(&(0..40).collect::<Vec<u8>>()),
            encrypt(&key32[..16])
        );
        let mut padded = [0_u8; 16];
        padded[..5].copy_from_slice(&[1, 2, 3, 4, 5]);
        assert_eq!(encrypt(&[1, 2, 3, 4, 5]), encrypt(&padded));
        assert_ne!(encrypt(&key32), encrypt(&key32[..16]));
        assert_ne!(encrypt(&key24), encrypt(&key24[..16]));
    }

    #[test]
    fn random_data_fills_the_buffer() {
        let mut crypto = CryptoNative::default();
        let mut a = [0_u8; 32];
        let mut b = [0_u8; 32];
        crypto.provide_random_data(&mut a).unwrap();
        crypto.provide_random_data(&mut b).unwrap();
        assert_ne!(a, b);
    }
}
