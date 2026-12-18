//! Regression gate for inputs discovered by the `fuzz/` cargo-fuzz harness.
//!
//! When the fuzzer finds an input that panics, aborts, or hangs, minimize it
//! and drop the bytes into `tests/fixtures/fuzz_regressions/`. These tests
//! replay every file there through the same pipelines as
//! `fuzz/fuzz_targets/roundtrip.rs` and `fuzz/fuzz_targets/xref.rs`, so a fixed
//! crash stays fixed. They run on stable (`cargo test -p flpdf`) with no
//! nightly/libFuzzer dependency, making them durable gates independent of the
//! fuzzer itself.

use flpdf::job::QPDFJob;
use flpdf::PdfOpenOptions;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

/// Same pipeline as the `roundtrip` fuzz target. A panic here fails the test;
/// `Err` results are the expected outcome for malformed input and are ignored.
fn roundtrip(data: &[u8]) {
    // One owned buffer shared by both opens, exactly as the fuzz target
    // does it: `Pdf<R>` requires `R: 'static`, so the input cannot be borrowed.
    let shared: Arc<[u8]> = Arc::from(data);

    let mut job = QPDFJob::new();
    if let Ok(mut pdf) = job.open(
        Cursor::new(Arc::clone(&shared)),
        "fuzz-regression.pdf",
        PdfOpenOptions {
            repair: true,
            ..PdfOpenOptions::default()
        },
    ) {
        let _ = job.check(&mut pdf);
    }

    // The writer gets a freshly parsed handle (writing mutates handle state, so
    // a shared handle would feed it a post-write document — a sequence no real
    // consumer produces). Mirrors `fuzz/fuzz_targets/roundtrip.rs`.
    if let Ok(mut pdf) = flpdf::Pdf::open_mem(Arc::clone(&shared)) {
        let mut writer = flpdf::PdfWriter::new(&mut pdf);
        if writer.set_output_memory().is_ok() && writer.write().is_ok() {
            let _ = writer.get_buffer();
        }
    }
}

/// Same strict and repair pipeline as the `xref` fuzz target. A panic here
/// fails the test; `Err` results are the expected outcome for malformed input
/// and are ignored.
fn xref(data: &[u8]) {
    let _ = flpdf::Pdf::open_with_options(
        Cursor::new(data.to_vec()),
        PdfOpenOptions {
            repair: false,
            ..PdfOpenOptions::default()
        },
    );
    let _ = flpdf::Pdf::open_with_options(
        Cursor::new(data.to_vec()),
        PdfOpenOptions {
            repair: true,
            ..PdfOpenOptions::default()
        },
    );
}

fn regressions_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fuzz_regressions")
}

#[test]
fn fuzz_regressions_do_not_panic() {
    let dir = regressions_dir();
    // The directory is committed (seeded with `minimal.pdf`), so it always
    // exists. Fail loudly if it is missing/renamed rather than returning early
    // and passing silently, which would defeat the `replayed > 0` check below.
    let entries = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read fuzz regression dir {}: {e}", dir.display()));

    let mut replayed = 0usize;
    for entry in entries {
        let path = entry.expect("read fuzz regression dir entry").path();
        if !path.is_file() {
            continue;
        }
        let data = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("read fuzz regression fixture {}: {e}", path.display()));
        roundtrip(&data);
        xref(&data);
        replayed += 1;
    }

    // The directory ships seeded with `minimal.pdf`, so a count of zero means the
    // fixtures went missing rather than "no regressions" — surface that.
    assert!(
        replayed > 0,
        "no fuzz regression fixtures found in {}",
        dir.display()
    );
}

#[test]
fn malformed_dictionary_does_not_reborrow_shared_state_while_writing() {
    // Captured from the roundtrip fuzzer. The malformed page dictionary and
    // duplicate stream object make writer-side null filtering resolve a child
    // while the containing ObjectValue is still borrowed. This must remain a
    // no-panic input even though the parser is expected to recover from it.
    let input = b"%PDF-1.7\n\
1 0 obj\n\
<< /Type /Catalog /Pages 2 0 R >>\n\
endobj\n\
2 0 obj\n\
<< /Type /Pages /Count 1 /Kids [3 0 R] >>\n\
endobj\n\
5 0 obj\n\
<< \x0fType /Page /Parent 2 0 R /MediaBox [0 0 1e3 .75] /Rotate +.5 /TrimBox [1. - .2 0 5? +.25 -1.5] /Contents 4 0 R >>\n\
endobj\n\
5 0 obj\n\
<< /Length\xe1 0 >>\n\
stream\n\n\
endstream\n\
endobj\n\
xref\n\
0 5\n\
0000000000 65535 f\n\
0000000009 00000 n\n\
0000000058 00000 n\n\
0000000115 00000 n\n\
0000000245 00000 n\n\
trailer\n\
<< /Size 5 /Root 1 0 R /I\x80fo 5 0 R >>\n\
startxref\n\
294\n\
%%EOF\n";

    roundtrip(input);
}

fn qpdf_dir(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

/// Read every regular file in `dir` (sorted, so failures are reproducible),
/// skipping the `NOTICE.md` attribution file.
fn corpus_files(dir: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut paths = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read corpus dir {}: {e}", dir.display()))
        .map(|entry| entry.expect("read corpus dir entry").path())
        .filter(|path| path.is_file() && path.file_name() != Some("NOTICE.md".as_ref()))
        .collect::<Vec<_>>();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let data = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("read corpus file {}: {e}", path.display()));
            (path, data)
        })
        .collect()
}

/// qpdf 11.9.0's OSS-Fuzz crash reproducers (`fuzz/qpdf_extra/*.fuzz`), which
/// qpdf replays through `qpdf_fuzzer` in `fuzz/qtest/fuzz.test`.
#[test]
fn qpdf_crash_reproducers_do_not_panic() {
    let files = corpus_files(&regressions_dir().join("qpdf"));
    assert_eq!(
        files.len(),
        25,
        "qpdf 11.9.0 ships 25 qpdf_extra reproducers"
    );
    for (_, data) in files {
        roundtrip(&data);
        xref(&data);
    }
}

/// Same pipeline as the `json` fuzz target (qpdf `fuzz/json_fuzzer.cc`).
fn json(data: &[u8]) {
    let _ = flpdf::json::Json::parse(data);
    let shared: Arc<[u8]> = Arc::from(data);
    let _ = flpdf::Pdf::create_from_json_with_options(
        Cursor::new(shared),
        "json",
        PdfOpenOptions {
            suppress_warnings: true,
            ..PdfOpenOptions::default()
        },
    );
}

/// qpdf 11.9.0's `json_fuzzer_seed_corpus`, replayed as qpdf's `fuzz.test` does.
#[test]
fn qpdf_json_seeds_do_not_panic() {
    let files = corpus_files(&qpdf_dir("fuzz/seeds/json"));
    assert_eq!(files.len(), 40, "qpdf 11.9.0 ships 40 json_fuzzer seeds");
    for (_, data) in files {
        json(&data);
    }
}

struct Discard;

impl flpdf::Pipeline for Discard {
    fn identifier(&self) -> &str {
        "discard"
    }

    fn write(&mut self, _data: &[u8]) -> flpdf::PipelineResult<()> {
        Ok(())
    }

    fn finish(&mut self) -> flpdf::PipelineResult<()> {
        Ok(())
    }
}

fn flate(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// Decode `payload` through a document-owned stream with `filter` and
/// `decode_parms`, discarding the output. Decode errors are expected.
fn decode<R: std::io::Read + std::io::Seek + 'static>(
    pdf: &flpdf::Pdf<R>,
    payload: Vec<u8>,
    filter: &[u8],
    decode_parms: Option<flpdf::ObjectHandle>,
) {
    let stream = pdf
        .new_stream_with_data(std::rc::Rc::new(payload))
        .expect("create stream");
    let dictionary = stream.as_stream_dict().expect("stream dictionary");
    dictionary
        .replace_key(b"/Filter", flpdf::ObjectHandle::name(filter.to_vec()))
        .unwrap();
    if let Some(parms) = decode_parms {
        dictionary.replace_key(b"/DecodeParms", parms).unwrap();
    }
    let mut filtering_attempted = false;
    let _ = stream.pipe_stream_data(
        &mut Discard,
        &mut filtering_attempted,
        0,
        flpdf::writer::DecodeLevel::All,
        true,
        false,
    );
}

fn predictor_parms(
    predictor: i64,
    columns: i64,
    colors: i64,
    bits_per_component: i64,
) -> flpdf::ObjectHandle {
    use flpdf::ObjectHandle;
    ObjectHandle::dictionary(vec![
        (b"Predictor".to_vec(), ObjectHandle::integer(predictor)),
        (b"Columns".to_vec(), ObjectHandle::integer(columns)),
        (b"Colors".to_vec(), ObjectHandle::integer(colors)),
        (
            b"BitsPerComponent".to_vec(),
            ObjectHandle::integer(bits_per_component),
        ),
    ])
}

/// qpdf 11.9.0's per-filter seed corpora, each decoded through the flpdf
/// filter that the matching qpdf fuzzer drives. qpdf feeds predictor seeds
/// straight into `Pl_PNGFilter`/`Pl_TIFFPredictor`; flpdf reaches its
/// predictors only behind a compression filter, so those seeds are wrapped in
/// Flate with the same geometry qpdf's fuzzers use.
#[test]
fn qpdf_filter_seeds_do_not_panic() {
    let pdf = flpdf::Pdf::open_mem_with_options(
        Arc::<[u8]>::from(std::fs::read(regressions_dir().join("minimal.pdf")).unwrap()),
        PdfOpenOptions {
            suppress_warnings: true,
            ..PdfOpenOptions::default()
        },
    )
    .expect("open minimal.pdf");
    let mut replayed = 0usize;
    for (name, expected) in [
        ("ascii85", 1),
        ("dct", 1),
        ("flate", 1),
        ("hex", 1),
        ("lzw", 2),
        ("pngpredictor", 1),
        ("runlength", 6),
        ("tiffpredictor", 2),
    ] {
        let files = corpus_files(&qpdf_dir(&format!("fuzz/seeds/qpdf_filters/{name}")));
        assert_eq!(files.len(), expected, "qpdf 11.9.0 {name}_fuzzer seeds");
        for (_, data) in files {
            match name {
                "ascii85" => decode(&pdf, data, b"ASCII85Decode", None),
                "dct" => decode(&pdf, data, b"DCTDecode", None),
                // qpdf's flate_fuzzer deflates its input; inflate both the raw
                // seed and its deflated form.
                "flate" => {
                    decode(&pdf, data.clone(), b"FlateDecode", None);
                    decode(&pdf, flate(&data), b"FlateDecode", None);
                }
                "hex" => decode(&pdf, data, b"ASCIIHexDecode", None),
                "lzw" => decode(&pdf, data, b"LZWDecode", None),
                "pngpredictor" => decode(
                    &pdf,
                    flate(&data),
                    b"FlateDecode",
                    Some(predictor_parms(15, 32, 1, 8)),
                ),
                "runlength" => decode(&pdf, data, b"RunLengthDecode", None),
                "tiffpredictor" => {
                    decode(
                        &pdf,
                        flate(&data),
                        b"FlateDecode",
                        Some(predictor_parms(2, 16, 1, 8)),
                    );
                    decode(
                        &pdf,
                        flate(&data),
                        b"FlateDecode",
                        Some(predictor_parms(2, 16, 2, 5)),
                    );
                }
                _ => unreachable!(),
            }
            replayed += 1;
        }
    }
    assert_eq!(replayed, 15);
}
