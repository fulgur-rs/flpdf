//! A crypto implementation that fails is reported by every writer and reader
//! path that uses it, instead of being ignored.
//!
//! The failing implementation is registered as the process-wide default, so
//! this file holds a single test that runs its scenarios in order and owns
//! its process.

use flpdf::crypto_impl::{CryptoImpl, Md5Digest, RIJNDAEL_BUF_SIZE};
use flpdf::crypto_provider::CryptoProvider;
use flpdf::{EncryptMethod, EncryptParams, ObjectHandle, Pdf, PdfWriter, Result};
use std::io::Cursor;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};

/// Which operation fails; everything else is delegated to `native`.
static MODE: AtomicU8 = AtomicU8::new(PASS);
const PASS: u8 = 0;
/// Every new MD5 computation fails.
const MD5_INIT: u8 = 1;
/// Only the MD5 of qpdf's deterministic-ID seed fails.
const ID_SEED: u8 = 2;
/// Only the MD5 computation that brings [`COUNTDOWN`] to zero fails.
const NTH: u8 = 3;
static COUNTDOWN: AtomicI64 = AtomicI64::new(0);

fn injected() -> flpdf::Error {
    flpdf::Error::System("injected crypto failure".to_owned())
}

/// Delegates to `native`, which its constructor asks the registry for: the
/// registry runs constructors without holding its lock.
struct Failing {
    native: Box<dyn CryptoImpl>,
}

impl Default for Failing {
    fn default() -> Self {
        Self {
            native: CryptoProvider::get_impl_named("native").expect("native is registered"),
        }
    }
}

impl Failing {
    fn inner(&mut self) -> &mut dyn CryptoImpl {
        self.native.as_mut()
    }
}

impl CryptoImpl for Failing {
    fn provide_random_data(&mut self, data: &mut [u8]) -> Result<()> {
        self.inner().provide_random_data(data)
    }
    fn md5_init(&mut self) -> Result<()> {
        let mode = MODE.load(Ordering::SeqCst);
        if mode == MD5_INIT || (mode == NTH && COUNTDOWN.fetch_sub(1, Ordering::SeqCst) == 1) {
            return Err(injected());
        }
        self.inner().md5_init()
    }
    fn md5_update(&mut self, data: &[u8]) -> Result<()> {
        if MODE.load(Ordering::SeqCst) == ID_SEED && data.windows(6).any(|w| w == b" QPDF ") {
            return Err(injected());
        }
        self.inner().md5_update(data)
    }
    fn md5_finalize(&mut self) -> Result<()> {
        self.inner().md5_finalize()
    }
    fn md5_digest(&mut self) -> Md5Digest {
        self.inner().md5_digest()
    }
    fn sha2_init(&mut self, bits: i32) -> Result<()> {
        self.inner().sha2_init(bits)
    }
    fn sha2_update(&mut self, data: &[u8]) -> Result<()> {
        self.inner().sha2_update(data)
    }
    fn sha2_finalize(&mut self) -> Result<()> {
        self.inner().sha2_finalize()
    }
    fn sha2_digest(&mut self) -> Result<Vec<u8>> {
        self.inner().sha2_digest()
    }
    fn rc4_init(&mut self, key: &[u8]) -> Result<()> {
        self.inner().rc4_init(key)
    }
    fn rc4_process(&mut self, data: &mut [u8]) -> Result<()> {
        self.inner().rc4_process(data)
    }
    fn rc4_finalize(&mut self) -> Result<()> {
        self.inner().rc4_finalize()
    }
    fn rijndael_init(
        &mut self,
        encrypt: bool,
        key: &[u8],
        cbc_mode: bool,
        cbc_block: [u8; RIJNDAEL_BUF_SIZE],
    ) -> Result<()> {
        self.inner()
            .rijndael_init(encrypt, key, cbc_mode, cbc_block)
    }
    fn rijndael_process(
        &mut self,
        input: &[u8; RIJNDAEL_BUF_SIZE],
        output: &mut [u8; RIJNDAEL_BUF_SIZE],
    ) -> Result<()> {
        self.inner().rijndael_process(input, output)
    }
    fn rijndael_finalize(&mut self) -> Result<()> {
        self.inner().rijndael_finalize()
    }
}

fn fixture() -> Pdf<Cursor<Vec<u8>>> {
    Pdf::open(Cursor::new(
        include_bytes!("../../../tests/fixtures/compat/one-page.pdf").to_vec(),
    ))
    .expect("open the one-page fixture")
}

/// Write `pdf` with `configure` applied and return the error, if any.
fn write(
    pdf: &mut Pdf<Cursor<Vec<u8>>>,
    configure: impl FnOnce(&mut PdfWriter<'_, Cursor<Vec<u8>>>),
) -> Result<Vec<u8>> {
    let mut writer = PdfWriter::new(pdf);
    writer.set_output_memory()?;
    configure(&mut writer);
    writer.write()?;
    writer.get_buffer()
}

fn assert_injected(result: Result<Vec<u8>>, scenario: &str) {
    let error = result
        .err()
        .unwrap_or_else(|| panic!("{scenario}: expected a failure"));
    assert!(
        error.to_string().contains("injected crypto failure"),
        "{scenario}: {error}"
    );
}

/// Fail the first, then the second, ... MD5 computation of one write until
/// the write gets past every MD5 it does, so each of them is shown to report
/// its failure.
fn sweep(
    scenario: &str,
    open: impl Fn() -> Pdf<Cursor<Vec<u8>>>,
    configure: impl Fn(&mut PdfWriter<'_, Cursor<Vec<u8>>>),
) {
    for n in 1..=1000 {
        MODE.store(PASS, Ordering::SeqCst);
        let mut pdf = open();
        COUNTDOWN.store(n, Ordering::SeqCst);
        MODE.store(NTH, Ordering::SeqCst);
        let result = write(&mut pdf, &configure);
        MODE.store(PASS, Ordering::SeqCst);
        if result.is_ok() {
            assert!(n > 1, "{scenario}: no MD5 was computed");
            return;
        }
        assert_injected(result, &format!("{scenario}, MD5 #{n}"));
    }
    panic!("{scenario}: still failing after 1000 MD5 computations");
}

#[test]
fn crypto_failures_reach_the_caller() {
    CryptoProvider::register_impl::<Failing>("failing").unwrap();
    CryptoProvider::set_default_provider("failing").unwrap();

    // An RC4 file with an empty user password and an indirect string, written
    // while nothing fails.
    let encrypted = {
        let mut pdf = fixture();
        let note = pdf
            .make_indirect_from_object_handle(ObjectHandle::string(b"secret".to_vec()))
            .unwrap();
        pdf.root_handle()
            .unwrap()
            .replace_key(b"/Note", note)
            .unwrap();
        write(&mut pdf, |writer| {
            writer.set_static_id(true);
            writer.set_encryption_parameters(EncryptParams::rc4(
                EncryptMethod::V2Rc4128,
                b"".to_vec(),
                b"owner".to_vec(),
            ));
        })
        .expect("write the encrypted fixture")
    };
    let mut reopened =
        Pdf::open(Cursor::new(encrypted.clone())).expect("authenticate with no password");

    MODE.store(MD5_INIT, Ordering::SeqCst);
    // qpdf derives every written object's key with MD5, encrypted or not.
    assert_injected(
        write(&mut fixture(), |w| w.set_static_id(true)),
        "object key",
    );
    // A changing /ID is an MD5 of the current time.
    assert_injected(write(&mut fixture(), |_| {}), "plain /ID");
    assert_injected(
        write(&mut fixture(), |w| w.set_linearization(true)),
        "linearized /ID",
    );
    // V5 keys need no MD5, so the trailer's changing /ID is what fails.
    assert_injected(
        write(&mut fixture(), |w| {
            w.set_encryption_parameters(EncryptParams::v5_r6(b"u".to_vec(), b"o".to_vec()));
        }),
        "encrypted /ID",
    );
    // Reading the encrypted string needs its object key.
    let note = reopened
        .root_handle()
        .unwrap()
        .try_get_key(b"/Note")
        .expect("read /Note");
    assert_ne!(note.as_string(), Some(b"secret".to_vec()));

    MODE.store(ID_SEED, Ordering::SeqCst);
    assert_injected(
        write(&mut fixture(), |w| {
            w.set_deterministic_id(true);
            w.set_linearization(true);
        }),
        "linearized deterministic /ID",
    );
    assert_injected(
        write(&mut fixture(), |w| w.set_deterministic_id(true)),
        "deterministic /ID",
    );

    MODE.store(PASS, Ordering::SeqCst);
    assert_eq!(note.as_string(), None, "a failed decryption is not retried");
    assert!(write(&mut fixture(), |w| w.set_static_id(true)).is_ok());

    // The changing /ID's seed reads the /Info strings. Decrypt them while
    // nothing fails: a failure there only leaves the object unreadable, as in
    // qpdf, so it would not reach the caller.
    let reopen = || {
        let mut pdf = Pdf::open(Cursor::new(encrypted.clone())).expect("reopen");
        let info = pdf.trailer().try_get_key(b"/Info").expect("/Info");
        for key in [
            &b"/Author"[..],
            b"/CreationDate",
            b"/Creator",
            b"/Keywords",
            b"/ModDate",
            b"/Producer",
            b"/Subject",
            b"/Title",
        ] {
            let value = info.try_get_key(key).expect("/Info entry");
            assert!(value.as_string().is_some(), "{key:?} decrypts");
        }
        pdf
    };
    sweep("plain", fixture, |_| {});
    sweep("object streams", fixture, |w| {
        w.set_object_stream_mode(flpdf::ObjectStreamMode::Generate)
    });
    sweep("linearized", fixture, |w| w.set_linearization(true));
    sweep("deterministic", fixture, |w| w.set_deterministic_id(true));
    sweep("preserved RC4", reopen, |_| {});
    sweep("preserved RC4, linearized", reopen, |w| {
        w.set_linearization(true)
    });
    sweep("V5", fixture, |w| {
        w.set_encryption_parameters(EncryptParams::v5_r6(b"u".to_vec(), b"o".to_vec()));
    });
}
