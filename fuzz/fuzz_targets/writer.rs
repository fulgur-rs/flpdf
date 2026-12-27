#![no_main]

//! Writer fuzz harness: qpdf's `FuzzHelper::testWrite`
//! (`fuzz/qpdf_fuzzer.cc`).
//!
//! Each of qpdf's four writer configurations gets a freshly parsed document,
//! as qpdf calls `getQpdf()` before each one, and every write decodes at
//! `qpdf_dl_all`. Returned `Err` values are expected for malformed input; the
//! harness only fails on a panic, abort, OOM or hang.

use flpdf::{DecodeLevel, EncryptMethod, EncryptParams, ObjectStreamMode, Pdf, PdfWriter};
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;
use std::sync::Arc;

type Input = Cursor<Arc<[u8]>>;

fn write_with(shared: &Arc<[u8]>, configure: impl FnOnce(&mut PdfWriter<'_, Input>)) {
    let Ok(mut pdf) = Pdf::open_mem(Arc::clone(shared)) else {
        return;
    };
    let mut writer = PdfWriter::new(&mut pdf);
    if writer.set_output_memory().is_err() {
        return;
    }
    writer.set_decode_level(DecodeLevel::All);
    configure(&mut writer);
    if writer.write().is_ok() {
        let _ = writer.get_buffer();
    }
}

fuzz_target!(|data: &[u8]| {
    // qpdf's fuzzers turn on fuzz mode before each input (`fuzz/qpdf_fuzzer.cc:21`).
    flpdf::global::options::set_fuzz_mode(true);
    let shared: Arc<[u8]> = Arc::from(data);

    write_with(&shared, |w| {
        w.set_deterministic_id(true);
        w.set_qdf_mode(true);
    });
    write_with(&shared, |w| {
        w.set_static_id(true);
        w.set_linearization(true);
        w.set_encryption_parameters(EncryptParams::v5_r6(b"u".to_vec(), b"o".to_vec()));
    });
    write_with(&shared, |w| {
        w.set_static_id(true);
        w.set_object_stream_mode(ObjectStreamMode::Disable);
        w.set_encryption_parameters(EncryptParams::rc4(
            EncryptMethod::V2Rc4128,
            b"u".to_vec(),
            b"o".to_vec(),
        ));
    });
    write_with(&shared, |w| {
        w.set_deterministic_id(true);
        w.set_object_stream_mode(ObjectStreamMode::Generate);
        w.set_linearization(true);
    });
});
