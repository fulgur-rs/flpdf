use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::process::{Command as StdCommand, Stdio};

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/test_driver")
}

fn fixture_names() -> Vec<String> {
    include_str!("../../../tests/fixtures/test_driver/fixture-names.txt")
        .lines()
        .map(str::to_string)
        .collect()
}

fn fixture_stems(extension: &str) -> BTreeSet<String> {
    fs::read_dir(fixture_dir())
        .expect("read test_driver fixtures")
        .map(|entry| entry.expect("fixture entry").path())
        .filter(|path| path.extension() == Some(OsStr::new(extension)))
        .map(|path| {
            path.file_stem()
                .expect("fixture stem")
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn run_fixture(name: &str) -> (Option<i32>, Vec<u8>) {
    let merged = tempfile::tempfile().expect("merged capture file");
    let stdout = merged.try_clone().expect("clone merged capture");
    let stderr = merged.try_clone().expect("clone merged capture");
    let status = StdCommand::new(assert_cmd::cargo_bin!("flpdf-test-driver"))
        .args(["1", &format!("{name}.pdf")])
        .current_dir(fixture_dir())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .status()
        .expect("run flpdf-test-driver");

    let mut merged: File = merged;
    merged.seek(SeekFrom::Start(0)).expect("rewind capture");
    let mut actual = Vec::new();
    merged.read_to_end(&mut actual).expect("read merged output");
    (status.code(), actual)
}

#[test]
fn test_0_1_fixtures_match_committed_qpdf_merged_output() {
    for name in fixture_names() {
        // A qpdf 12.4.3 output under `qpdf12/` overrides the qpdf 11.9.0
        // golden where the two versions differ (see the fixture README).
        let qpdf12 = fixture_dir().join("qpdf12").join(format!("{name}.out"));
        let expected = fs::read(&qpdf12)
            .or_else(|_| fs::read(fixture_dir().join(format!("{name}.out"))))
            .expect("read qpdf oracle output");
        let (status, actual) = run_fixture(&name);
        let expected_status = if name == "open_repair_failure" || name == "empty_reconstructed_xref"
        {
            2
        } else {
            0
        };
        assert_eq!(status, Some(expected_status), "{name}: unexpected status");
        assert_eq!(actual, expected, "{name}: merged output differs");
    }
}

#[test]
fn fixture_inventories_match_manifest_exactly() {
    let names = fixture_names();
    assert_eq!(names.len(), 58, "unexpected manifest fixture count");
    assert!(names.iter().all(|name| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    }));
    let manifest: BTreeSet<String> = names.iter().cloned().collect();
    assert_eq!(manifest.len(), names.len(), "duplicate manifest fixture");
    assert_eq!(fixture_stems("pdf"), manifest, "PDF inventory differs");
    assert_eq!(fixture_stems("out"), manifest, "oracle inventory differs");
}

#[test]
fn open_repair_failure_matches_qpdf_output_and_exit_two() {
    let expected =
        fs::read(fixture_dir().join("open_repair_failure.out")).expect("read qpdf oracle output");
    let (status, actual) = run_fixture("open_repair_failure");

    assert_eq!(status, Some(2));
    assert_eq!(actual, expected);
}

#[test]
fn empty_reconstructed_xref_matches_qpdf_output_and_exit_two() {
    // qpdf 12.4.3 gives up when reconstruction finds neither a trailer with
    // a /Root nor a catalog (`QPDF_objects.cc:446-499`).
    let expected = fs::read(fixture_dir().join("empty_reconstructed_xref.out"))
        .expect("read qpdf oracle output");
    let (status, actual) = run_fixture("empty_reconstructed_xref");

    assert_eq!(status, Some(2));
    assert_eq!(actual, expected);
}

#[test]
fn test_0_1_stream_route_uses_the_canonical_object_pipe() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_0_1.rs"
    ))
    .expect("read test_0_1 source");

    for forbidden in [
        "DecodeLimits",
        "StreamDecodeEvent",
        "decode_stream_data_recovering",
        "resolve_stream_dictionary_handle",
    ] {
        assert!(
            !source.contains(forbidden),
            "test_0_1 retains the recovering stream bridge: {forbidden}"
        );
    }
    assert!(
        source.contains("pipe_stream_data"),
        "test_0_1 must call the canonical ObjectHandle pipe"
    );
}

#[test]
fn test_31_uses_the_canonical_lazy_null_accessor() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_26_33.rs"
    ))
    .expect("read test_26_33 source");
    let test_31 = source
        .split("/// test_31 ")
        .nth(1)
        .and_then(|rest| rest.split("/// test_32 ").next())
        .expect("test_31 source section");

    assert!(
        !test_31.contains("pdf.resolve("),
        "test_31 must not bridge lazy accessor resolution through Pdf::resolve"
    );
    assert!(
        test_31.contains("try_is_null()"),
        "test_31 must use the canonical lazy null accessor"
    );
    assert!(
        test_31.contains("o2.try_is_integer()?")
            && test_31.contains("o2.try_get_int_value()?")
            && test_31.contains("recovered.try_is_null()")
            && test_31.contains("assert!(direct_null.is_direct());")
            && test_31.contains("let is_null = direct_null.try_is_null();"),
        "test_31 must use qpdf-resolving integer/null accessors and the direct-null predicate"
    );
    assert!(
        !test_31.contains(".as_integer()") && !test_31.contains(".is_null()"),
        "test_31 must not retain non-resolving integer/null accessors"
    );
}
