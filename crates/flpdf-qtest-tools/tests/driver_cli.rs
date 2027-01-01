use assert_cmd::Command;
use flpdf::{PageDocumentHelper, Pdf, PdfOpenOptions};
use proc_macro2::TokenTree;
use std::{ffi::CStr, fs};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

#[path = "../../flpdf-cli/tests/support/eol.rs"]
mod eol;
use eol::EOL;

#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;

fn driver() -> Command {
    Command::cargo_bin("flpdf-test-driver").expect("flpdf-test-driver binary")
}

fn usage_for(command: &Command) -> String {
    let program = command.get_program().to_string_lossy();
    let whoami = program.rsplit('/').next().unwrap_or(&program);
    format!("Usage: {whoami} n filename1 [arg2]\n")
}

#[test]
fn test_85_uses_canonical_integer_accessors_and_emits_qpdf_clamp_warnings() {
    let assertion = driver()
        .args(["85", "-"])
        .assert()
        .code(0)
        .stdout("test 85 done\n");
    let expected = format!(
        "requested value of integer is too big; returning INT_MAX{EOL}\
         requested value of integer is too small; returning INT_MIN{EOL}\
         unsigned value request for negative number; returning 0{EOL}\
         unsigned integer value request for negative number; returning 0{EOL}\
         requested value of unsigned integer is too big; returning UINT_MAX{EOL}"
    );
    assert_eq!(assertion.get_output().stderr, expected.as_bytes());
}

#[test]
fn test_50_uses_canonical_resource_merge_accessors() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_50_55.rs"
    ))
    .expect("read test 50-55 driver source")
    .replace("\r\n", "\n");
    let start = source
        .find("pub(crate) fn run_test_50")
        .expect("test 50 source section");
    let end = source[start..]
        .find("\n/// test_driver.cc:1955-1997 (`test_51`).")
        .map(|offset| start + offset)
        .expect("test 50 source section end");
    let test_50 = &source[start..end];

    assert!(
        !test_50.contains("pdf.resolve("),
        "test 50 must use canonical resource merge and dictionary accessors"
    );

    // flpdf-v9z62: a fallible resource-merge/lookup call must never sit
    // directly before its own `?` -- that would return before the pending
    // diagnostics collected during lazy resolution are flushed, dropping a
    // repair warning that a subsequent merge/lookup failure would otherwise
    // still owe the caller (matching qpdf, which logs each warning to
    // stderr synchronously as it occurs, so a later exception never erases
    // an earlier one). Every fallible call below must be split from its
    // `?` by an intervening `emit_new_diagnostics` flush.
    assert!(
        test_50.contains(
            "let merge_result = d1.merge_resources(&d2);\n    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;\n    merge_result?;"
        ),
        "test 50's first merge_resources call must flush diagnostics before propagating its own failure"
    );
    assert!(
        test_50.contains(
            "let d2_k1 = d2.try_get_key(b\"/k1\");\n    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;\n    let d2_k1 = d2_k1?;"
        ),
        "test 50's try_get_key(\"/k1\") lookup must flush diagnostics before propagating its own failure"
    );
    assert!(
        test_50.contains(
            "let merge_result = d1.merge_resources(&d2_k1);\n    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;\n    merge_result?;"
        ),
        "test 50's second merge_resources call must flush diagnostics before propagating its own failure"
    );
}

#[test]
fn test_86_uses_canonical_unicode_string_handle_accessors() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_80_87.rs"
    ))
    .expect("read test 80-87 driver source");
    let start = source
        .find("pub(crate) fn run_test_86")
        .expect("test 86 source section");
    let end = source[start..]
        .find("pub(crate) fn run_test_87")
        .map(|offset| start + offset)
        .expect("test 86 source section end");
    let test_86 = &source[start..end];

    assert!(
        test_86.contains("let stored_handle = ObjectHandle::string(stored);")
            && test_86.contains("stored_handle.try_get_string_value()?")
            && test_86.contains("stored_handle.try_get_utf8_value()?"),
        "test 86 must read newUnicodeString through canonical ObjectHandle accessors"
    );
    assert!(
        !test_86.contains("pdf_string::utf8_value(&stored)"),
        "test 86 retains the direct pdf_string UTF-8 bridge"
    );
}

#[test]
fn test_86_executes_canonical_unicode_string_route() {
    driver()
        .args(["86", "-"])
        .assert()
        .code(0)
        .stdout("test 86 done\n")
        .stderr("");
}

fn minimal_pdf() -> &'static str {
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/minimal.pdf"
    )
}

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures"))
}

fn form_xobject_fixture() -> &'static str {
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/compat/fxo-red.pdf"
    )
}

fn missing_mediabox_fixture() -> &'static str {
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/compat/missing-mediabox-leaf.pdf"
    )
}

fn form_fields_and_annotations_fixture() -> &'static str {
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/compat/form-fields-and-annotations.pdf"
    )
}

fn swap_replace_fixture() -> Vec<u8> {
    swap_replace_fixture_with_qdict_body(b"<< >>")
}

fn swap_replace_fixture_with_qdict_body(qdict_body: &[u8]) -> Vec<u8> {
    let objects = [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>".as_slice()),
        (
            2,
            b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>".as_slice(),
        ),
        (
            3,
            b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /OrigPage 9 0 R >>".as_slice(),
        ),
        (
            4,
            b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /OrigPage 10 0 R >>".as_slice(),
        ),
        (
            5,
            b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /OrigPage 11 0 R >>".as_slice(),
        ),
        (
            6,
            b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /OrigPage 12 0 R >>".as_slice(),
        ),
        (7, qdict_body),
        (8, b"[ /Array ]".as_slice()),
        (9, b"1".as_slice()),
        (10, b"2".as_slice()),
        (11, b"3".as_slice()),
        (12, b"4".as_slice()),
    ];
    let mut bytes = b"%PDF-1.3\n".to_vec();
    let mut offsets = vec![0usize; objects.len() + 1];
    for (number, body) in objects {
        offsets[number] = bytes.len();
        bytes.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(b"\nendobj\n");
    }
    let xref = bytes.len();
    bytes.extend_from_slice(b"xref\n0 13\n0000000000 65535 f \n");
    for offset in offsets.into_iter().skip(1) {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!(
            "trailer\n<< /Size 13 /Root 1 0 R /QDict 7 0 R /QArray 8 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    bytes
}

fn compound_type_check_fixture() -> Vec<u8> {
    let objects = [
        (
            1,
            b"<< /Type /ObjStm /Length 0 >>\nstream\nendstream".as_slice(),
        ),
        (2, b"<< /Type /Pages >>".as_slice()),
        (3, b"<< /Type /Catalog /Pages 2 0 R >>".as_slice()),
    ];
    let mut bytes = b"%PDF-1.5\n".to_vec();
    let mut offsets = vec![0usize; objects.len() + 1];
    for (number, body) in objects {
        offsets[number] = bytes.len();
        bytes.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(b"\nendobj\n");
    }
    let xref = bytes.len();
    bytes.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
    for offset in offsets.into_iter().skip(1) {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!("trailer\n<< /Size 4 /Root 3 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    bytes
}

fn repairable_pdf() -> &'static str {
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/test_driver/repairable_input.pdf"
    )
}

fn malformed_recovery_pdf() -> Vec<u8> {
    let mut pdf = b"%PDF-1.3\n".to_vec();
    let mut offsets = Vec::new();
    for (number, body) in [
        (
            1,
            b"<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> /A 8 0 R /B 9 0 R /C 10 0 R >>"
                .as_slice(),
        ),
        (2, b"<< >>".as_slice()),
        (3, b"<< >>".as_slice()),
        (4, b"<< >>".as_slice()),
        (5, b"44".as_slice()),
        (6, b"<< >>".as_slice()),
        (7, b"[ /PDF ]".as_slice()),
    ] {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    pdf.extend_from_slice(b"11 0 obj\n[ 12 0 R ]\nendobj\n");
    let xref_offset = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n0 8\n0000000000 65535 f \n{:010} 00000 n \n{:010} 00000 n \n{:010} 00000 n \n{:010} 00000 n \n{:010} 00000 n \n{:010} 00000 n \n0000010000 00000 n \n",
            offsets[0], offsets[1], offsets[2], offsets[3], offsets[4], offsets[5]
        )
        .as_bytes(),
    );
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    pdf
}

fn non_dictionary_root_pdf() -> Vec<u8> {
    b"%PDF-1.3\n1 0 obj\n7\nendobj\ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n0\n%%EOF\n"
        .to_vec()
}

/// A well-formed xref table (so no whole-file reconstruction runs) whose
/// `/Root` object body is itself locally malformed: a value followed by
/// junk before `endobj` (`libqpdf/QPDF.cc:1352-1355`, `damagedPDF("expected
/// endobj")`). The object still resolves (to the integer `7`), so the
/// recoverable "expected endobj" warning and the terminal `getRoot`
/// dictionary-type failure both surface from the same `root_handle()` call.
fn recoverable_non_dictionary_root_pdf() -> Vec<u8> {
    let body = b"7\njunk".as_slice();
    let mut bytes = b"%PDF-1.3\n".to_vec();
    let offset = bytes.len();
    bytes.extend_from_slice(b"1 0 obj\n");
    bytes.extend_from_slice(body);
    bytes.extend_from_slice(b"\nendobj\n");
    let xref = bytes.len();
    bytes.extend_from_slice(b"xref\n0 2\n0000000000 65535 f \n");
    bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    bytes.extend_from_slice(
        format!("trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    bytes
}

fn complete_json_for_test_89() -> &'static str {
    r#"{
  "qpdf": [
    {"jsonversion": 2, "pdfversion": "1.3"},
    {
      "obj:1 0 R": {"value": {"/Type": "/Catalog"}},
      "obj:2 0 R": {"value": 0},
      "obj:3 0 R": {"value": 0},
      "obj:4 0 R": {"value": 0},
      "obj:5 0 R": {"value": ["/NotADictionary"]},
      "trailer": {"value": {"/Root": "1 0 R", "/Size": 6}}
    }
  ]
}"#
}

fn semantically_invalid_json_for_test_89() -> &'static str {
    r#"{
  "qpdf": [
    {"jsonversion": 2, "pdfversion": "1.3"},
    {
      "obj:1 0 R": {},
      "trailer": {"value": {}}
    }
  ]
}"#
}

fn partial_json_for_test_90() -> &'static str {
    // qpdf's `updateFromJSON` replaces the entire trailer object wholesale
    // rather than merging keys into the existing one (`QPDF_json.cc:611`,
    // `this->pdf.m->trailer = makeObject(value);`), so a partial update must
    // re-specify `/Root` to keep pointing at the destination PDF's existing
    // catalog (`minimal.pdf`'s `1 0 R`) or the document becomes rootless.
    r#"{
  "qpdf": [
    {"jsonversion": 2},
    {
      "obj:7 0 R": {"value": {"/strings": []}},
      "trailer": {"value": {"/Root": "1 0 R", "/QTest": "7 0 R"}}
    }
  ]
}"#
}

const TEST_0_OUTPUT: &str = concat!(
    "/QTest is implicit\n",
    "/QTest is direct and has type null (2)\n",
    "/QTest is null\n",
    "unparse: null\n",
    "unparseResolved: null\n",
    "test 0 done\n",
);

const TEST_1_OUTPUT: &str = concat!(
    "/QTest is implicit\n",
    "/QTest is direct and has type null (2)\n",
    "/QTest is null\n",
    "unparse: null\n",
    "unparseResolved: null\n",
    "test 1 done\n",
);

const REPAIRABLE_TEST_1_OUTPUT: &str = concat!(
    "/QTest is direct and has type boolean (3)\n",
    "/QTest is Boolean with value true\n",
    "unparse: true\n",
    "unparseResolved: true\n",
    "test 1 done\n",
);

#[test]
fn too_few_arguments_print_exact_usage_and_exit_two() {
    let mut command = driver();
    let usage = usage_for(&command);
    command.assert().code(2).stdout("").stderr(usage);
}

#[test]
fn too_many_arguments_print_exact_usage_and_exit_two() {
    let mut command = driver();
    let usage = usage_for(&command);
    command
        .args(["1", minimal_pdf(), "arg2", "extra"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(usage);
}

#[test]
fn unsupported_test_reads_valid_pdf_then_fails_loud() {
    driver()
        .args(["107", minimal_pdf()])
        .assert()
        .code(2)
        .stdout("")
        .stderr("invalid test 107\n");
}

#[test]
fn malformed_pdf_error_precedes_unsupported_test_lookup() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let malformed = directory.path().join("malformed.pdf");
    fs::write(&malformed, b"not a PDF").expect("write malformed fixture");
    let filename = malformed.to_str().expect("utf-8 temp path");
    let expected = format!(
        "WARNING: {filename}: can't find PDF header\n\
         WARNING: {filename}: file is damaged\n\
         WARNING: {filename}: can't find startxref\n\
         WARNING: {filename}: Attempting to reconstruct cross-reference table\n\
         {filename}: unable to find trailer dictionary while recovering damaged file\n"
    );

    driver()
        .args(["107", filename])
        .assert()
        .code(2)
        .stdout("")
        .stderr(expected);
}

#[test]
fn test_89_accepts_complete_json_input_and_emits_the_mutation_warnings() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("test-89.json");
    fs::write(&input, complete_json_for_test_89()).expect("write JSON fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    let output = driver()
        .args(["89", input])
        .current_dir(directory.path())
        .output()
        .expect("run test 89");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"test 89 done\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("operation for ").count(), 4);
}

#[test]
fn test_89_drains_accumulated_warnings_before_the_terminal_json_error() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("test-89-bad.json");
    fs::write(&input, semantically_invalid_json_for_test_89()).expect("write JSON fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    let output = driver()
        .args(["89", input])
        .current_dir(directory.path())
        .output()
        .expect("run test 89");

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("object must have exactly one of \"value\" or \"stream\""));
    assert!(stderr.trim_end().ends_with("errors found in JSON"));
}

#[test]
fn test_90_applies_the_json_update_before_type_mismatch_mutations() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("test-90.json");
    fs::write(&input, partial_json_for_test_90()).expect("write JSON fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    let output = driver()
        .args(["90", minimal_pdf(), input])
        .current_dir(directory.path())
        .output()
        .expect("run test 90");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"test 90 done\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    // 3 dictionary-typed `appendItem` mismatches: the update's own trailer,
    // "obj:7 0 R", and the final `pdf.getRoot().appendItem(null)`
    // (test_driver.cc:3184) against the destination PDF's actual Catalog.
    assert_eq!(
        stderr
            .matches("operation for array attempted on object of type dictionary")
            .count(),
        3
    );
    assert!(stderr.contains("operation for integer attempted on object of type array"));
}

#[test]
fn test_90_translates_a_missing_update_file_through_the_crt_open_boundary() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let missing = directory.path().join("missing-update.json");
    let missing = missing.to_str().expect("utf-8 temporary path");

    let output = driver()
        .args(["90", minimal_pdf(), missing])
        .output()
        .expect("run test 90");

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("open "));
    assert!(!stderr.contains("os error"));
}

#[test]
fn test_90_drains_accumulated_warnings_before_a_terminal_update_error() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("bad-update.json");
    fs::write(
        &input,
        r#"{
  "qpdf": [
    {"jsonversion": 2},
    {
      "obj:1 0 R": {}
    }
  ]
}"#,
    )
    .expect("write JSON fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    let output = driver()
        .args(["90", minimal_pdf(), input])
        .output()
        .expect("run test 90");

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("object must have exactly one of \"value\" or \"stream\""));
    assert!(stderr.trim_end().ends_with("errors found in JSON"));
}

#[test]
fn test_99_reads_adjacent_compressed_objects() {
    // qpdf 12.4.3's `test_driver 99 no-space-compressed-object.pdf` output
    // (`qpdf/qtest/qpdf/no-space-compressed-object.out`).
    driver()
        .args([
            "99",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/qpdf12-driver/no-space-compressed-object.pdf"
            ),
        ])
        .assert()
        .code(0)
        .stdout("1234\n5678\n(orig-3)\n(orig-4)\ntest 99 done\n")
        .stderr("");
}

fn qpdf12_driver_fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/qpdf12-driver")
        .join(name)
}

#[test]
fn test_62_exercises_the_pipeline_convenience_writers() {
    // qpdf 12.4.3's `test_driver 62 -` (`qpdf/qtest/misc.test`) ignores the
    // file name, so a real file prints the same.
    for filename in ["-", minimal_pdf()] {
        driver()
            .args(["62", filename])
            .assert()
            .code(0)
            .stdout("test 62 done\n")
            .stderr("");
    }
}

#[test]
fn test_100_keeps_only_root_metadata_in_the_clear() {
    // qpdf 12.4.3's `test_driver 100 compressed-metadata.pdf`
    // (`qpdf/qtest/cleartext-metadata.test`).
    let directory = tempfile::tempdir().expect("temporary directory");
    driver()
        .arg("100")
        .arg(qpdf12_driver_fixture("compressed-metadata.pdf"))
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 100 done\n")
        .stderr("");
}

#[test]
fn test_101_lists_what_inspection_mode_recovers() {
    // qpdf 12.4.3's `test_driver 101 - -` (`qpdf/qtest/inspection-mode.test`),
    // whose warnings and objects make up `inspection-mode.out`.
    let directory = tempfile::tempdir().expect("temporary directory");
    fs::copy(
        qpdf12_driver_fixture("inspect.pdf"),
        directory.path().join("inspect.pdf"),
    )
    .expect("copy inspect.pdf");
    let assertion = driver()
        .args(["101", "-", "-"])
        .current_dir(directory.path())
        .assert()
        .code(0);
    let output = assertion.get_output();
    let expected = fs::read(qpdf12_driver_fixture("inspection-mode.out")).expect("expected output");
    let strip_cr =
        |bytes: &[u8]| -> Vec<u8> { bytes.iter().copied().filter(|&b| b != b'\r').collect() };
    let mut combined = strip_cr(&output.stderr);
    combined.extend(strip_cr(&output.stdout));
    assert_eq!(
        String::from_utf8_lossy(&combined),
        String::from_utf8_lossy(&strip_cr(&expected))
    );
}

#[test]
fn test_102_runs_a_job_after_its_original_handle_is_gone() {
    // qpdf 12.4.3's `test_driver 102 -` writes `a.pdf`, which
    // `qpdf/qtest/qpdfjob.test` compares with `test102.pdf`.
    let directory = tempfile::tempdir().expect("temporary directory");
    fs::copy(
        qpdf12_driver_fixture("minimal.pdf"),
        directory.path().join("minimal.pdf"),
    )
    .expect("copy minimal.pdf");
    driver()
        .args(["102", "-"])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 102 done\n")
        .stderr("");
    assert_eq!(
        fs::read(directory.path().join("a.pdf")).expect("a.pdf"),
        fs::read(qpdf12_driver_fixture("test102.pdf")).expect("test102.pdf")
    );
}

/// Run the driver in `directory` and compare its output with a qpdf `.out`
/// file, whose warning lines the driver writes to stderr and the rest to
/// stdout.
fn driver_output_matches(directory: &std::path::Path, args: &[&str], expected: &str) {
    let assertion = driver().current_dir(directory).args(args).assert().code(0);
    let output = assertion.get_output();
    let expected = String::from_utf8(fs::read(qpdf12_driver_fixture(expected)).unwrap())
        .unwrap()
        .replace('\r', "");
    let (warnings, lines): (Vec<&str>, Vec<&str>) = expected
        .lines()
        .partition(|line| line.starts_with("WARNING: "));
    let join = |lines: Vec<&str>| {
        lines
            .iter()
            .map(|line| format!("{line}\n"))
            .collect::<String>()
    };
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace('\r', ""),
        join(lines)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace('\r', ""),
        join(warnings)
    );
}

#[test]
fn test_104_stops_iterating_a_tree_with_repeated_nodes() {
    // qpdf 12.4.4's `test_driver 104 issue-qm2v.pdf`
    // (`qpdf/qtest/name-number-trees.test`).
    driver_output_matches(
        &qpdf12_driver_fixture(""),
        &["104", "issue-qm2v.pdf"],
        "issue-qm2v-iterate.out",
    );
}

#[test]
fn test_104_oscillates_through_a_valid_tree() {
    // qpdf 12.4.4's `test_driver 104 name-tree.pdf oscillate`.
    driver_output_matches(
        &qpdf12_driver_fixture(""),
        &["104", "name-tree.pdf", "oscillate"],
        "name-tree-oscillate.out",
    );
}

#[test]
fn test_103_names_a_field_below_a_long_parent_chain() {
    // qpdf 12.4.4's `test_driver 103 issue-5fxp.pdf 114`
    // (`qpdf/qtest/interactive-form.test`).
    driver_output_matches(
        &qpdf12_driver_fixture(""),
        &["103", "issue-5fxp.pdf", "114"],
        "issue-5fxp.out",
    );
}

#[test]
fn test_103_removes_the_invalid_parent_of_top_level_fields() {
    // qpdf 12.4.4's `test_driver 103 issue-1846.pdf`.
    driver_output_matches(
        &qpdf12_driver_fixture(""),
        &["103", "issue-1846.pdf"],
        "issue-1846.out",
    );
}

#[test]
fn test_105_truncates_long_fully_qualified_names() {
    // qpdf 12.4.4's `test_driver 105 minimal.pdf`.
    driver_output_matches(
        &qpdf12_driver_fixture(""),
        &["105", "minimal.pdf"],
        "issue-5fxpa.out",
    );
}

#[test]
fn test_106_reports_the_write_error_of_a_deterministic_id_write() {
    // qpdf 12.4.4 runs `test_driver 106` on a larger file
    // (`qpdf/qtest/deterministic-id.test`); any file of more than 1000
    // bytes makes the failing pipeline throw, with the same output.
    driver()
        .current_dir(qpdf12_driver_fixture(""))
        .args(["106", "name-tree.pdf"])
        .assert()
        .code(0)
        .stdout("caught: write failed: disk full\ntest 106 done\n")
        .stderr("");
}

#[test]
fn fourth_argument_is_accepted_but_not_used_by_id_one_family() {
    driver()
        .args(["107", minimal_pdf(), "unused"])
        .assert()
        .code(2)
        .stdout("")
        .stderr("invalid test 107\n");
}

#[test]
fn qpdf_ignore_filename_tests_do_not_open_the_dash_input() {
    driver()
        .args(["87", "-", "-"])
        .assert()
        .code(0)
        .stdout("test 87 done\n")
        .stderr("");

    driver()
        .args(["95", "-", "-"])
        .assert()
        .code(0)
        .stdout("test 95 done\n")
        .stderr("");
}

#[test]
fn object_handle_api_test_88_emits_qpdf_warning_output() {
    driver()
        .args(["88", "minimal.pdf", "-"])
        .current_dir(fixture_dir())
        .assert()
        .code(0)
        .stdout("test 88 done\n")
        .stderr(
            "WARNING: test array: ignoring attempt to erase out of bounds array item\n\
             WARNING: minimal.pdf, object 1 0 at offset 19: operation for array attempted on object of type dictionary: ignoring attempt to erase item\n",
        );
}

#[test]
fn object_handle_api_tests_88_and_94_use_resolving_null_queries() {
    let source = include_str!("../src/driver/test_88_98.rs").replace("\r\n", "\n");

    fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
        let start = source.find(start).expect("source section start");
        let end = source[start..]
            .find(end)
            .map(|offset| start + offset)
            .expect("source section end");
        &source[start..end]
    }

    let test_88 = section(
        &source,
        "pub(crate) fn run_test_88",
        "pub(crate) fn run_test_89",
    );
    let test_94 = section(
        &source,
        "pub(crate) fn run_test_94",
        "pub(crate) fn run_test_95",
    );

    assert_eq!(test_88.matches(".try_is_null()?").count(), 4);
    assert!(!test_88.contains(".is_null()"));
    assert_eq!(test_94.matches(".try_is_null()?").count(), 1);
    assert!(!test_94.contains(".is_null()"));
}

#[test]
fn object_handle_api_test_96_uses_resolving_string_value_accessors() {
    let source = include_str!("../src/driver/test_88_98.rs").replace("\r\n", "\n");
    let start = source
        .find("pub(crate) fn run_test_96")
        .expect("test 96 source section start");
    let end = source[start..]
        .find("pub(crate) fn run_test_97")
        .map(|offset| start + offset)
        .expect("test 96 source section end");
    let test_96 = &source[start..end];

    assert_eq!(test_96.matches(".try_get_value_as_string()?").count(), 4);
    assert!(!test_96.contains(".as_string()"));
}

#[test]
fn qtest_driver_96_preserves_qpdf_binary_string_spellings() {
    driver()
        .args(["96", "-", "-"])
        .assert()
        .code(0)
        .stdout("test 96 done\n")
        .stderr("");
}

#[test]
fn object_handle_api_test_93_uses_canonical_promotion_route() {
    let source = include_str!("../src/driver/test_88_98.rs");

    assert!(
        source.contains("pdf.make_indirect_from_object_handle(oh1.clone())"),
        "test 93 must use qpdf-shaped in-place promotion"
    );
    assert!(
        !source.contains("GAP(QPDF::makeIndirectObject)"),
        "test 93 must not leave the qpdf promotion assertions as a GAP"
    );
}

#[test]
fn object_handle_api_test_93_resolves_both_trailer_keys() {
    driver()
        .args(["93", minimal_pdf(), "-"])
        .assert()
        .code(0)
        .stdout("test 93 done\n")
        .stderr("");
}

#[test]
fn test_93_reports_a_non_dictionary_root_like_qpdf() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("bad-root.pdf");
    fs::write(&input, non_dictionary_root_pdf()).expect("write malformed root fixture");
    let input = input.to_str().expect("utf-8 temporary path");
    let expected = format!(
        "WARNING: {input}: file is damaged\n\
         WARNING: {input}: can't find startxref\n\
         WARNING: {input}: Attempting to reconstruct cross-reference table\n\
         {input}: unable to find /Root dictionary\n"
    );

    driver()
        .args(["93", input, "-"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(expected);
}

#[test]
fn test_93_drains_the_repair_warning_from_resolving_a_malformed_root() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("recoverable-bad-root.pdf");
    fs::write(&input, recoverable_non_dictionary_root_pdf())
        .expect("write recoverable malformed root fixture");
    let input = input.to_str().expect("utf-8 temporary path");
    let expected = format!(
        "WARNING: {input} (object 1 0, offset 19): expected endobj\n\
         {input}: unable to find /Root dictionary\n"
    );

    driver()
        .args(["93", input, "-"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(expected);
}

#[test]
fn test_9_drains_the_repair_warning_from_resolving_a_malformed_root() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("recoverable-bad-root.pdf");
    fs::write(&input, recoverable_non_dictionary_root_pdf())
        .expect("write recoverable malformed root fixture");
    let input = input.to_str().expect("utf-8 temporary path");
    let expected = format!(
        "WARNING: {input} (object 1 0, offset 19): expected endobj\n\
         {input}: unable to find /Root dictionary\n"
    );

    driver()
        .args(["9", input])
        .assert()
        .code(2)
        .stdout("")
        .stderr(expected);
}

#[test]
fn test_52_drains_the_repair_warning_before_a_terminal_root_error() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("recoverable-bad-root.pdf");
    fs::write(&input, recoverable_non_dictionary_root_pdf())
        .expect("write recoverable malformed root fixture");
    let input = input.to_str().expect("utf-8 temporary path");
    let expected = format!(
        "WARNING: {input} (object 1 0, offset 19): expected endobj\n\
         {input}: unable to find /Root dictionary\n"
    );

    driver()
        .args(["52", input, "-"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(expected);
}

#[test]
fn test_53_emits_all_objects_and_writes_dangling_output() {
    let directory = tempfile::tempdir().expect("temporary directory");

    driver()
        .args(["53", minimal_pdf()])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout(
            "new object: 3 0 R\n\
             all objects\n\
             1 0 R\n\
             2 0 R\n\
             3 0 R\n\
             test 53 done\n",
        )
        .stderr("");

    assert!(
        directory.path().join("a.pdf").is_file(),
        "test 53 must write the preserve-unreferenced output"
    );
}

#[test]
fn test_14_matches_qpdf_swap_and_replace_sequence() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("test14-in.pdf");
    fs::write(&input, swap_replace_fixture()).expect("write test 14 fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    driver()
        .args(["14", input])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout(
            "caught logic error as expected\n\
             old dict: 2\n\
             swapped array: /Array\n\
             new dict: 2\n\
             swapped array: /Array\n\
             array and dictionary contents are correct\n\
             test 14 done\n",
        )
        .stderr("");

    assert!(directory.path().join("a.pdf").is_file());
    assert!(directory.path().join("b.pdf").is_file());
}

#[test]
fn test_82_matches_qpdf_compound_type_predicates() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("type-checks.pdf");
    fs::write(&input, compound_type_check_fixture()).expect("write type-check fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    driver()
        .args(["82", input])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 82 done\n")
        .stderr("");
}

#[test]
fn test_80_writes_both_annotation_outputs() {
    let directory = tempfile::tempdir().expect("temporary directory");

    driver()
        .args([
            "80",
            form_fields_and_annotations_fixture(),
            form_fields_and_annotations_fixture(),
        ])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 80 done\n")
        .stderr("");

    assert!(directory.path().join("a.pdf").is_file());
    assert!(directory.path().join("b.pdf").is_file());
}

#[test]
fn test_80_secondary_open_warnings_are_emitted_once_with_secondary_filename() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let assertion = driver()
        .args([
            "80",
            form_fields_and_annotations_fixture(),
            missing_mediabox_fixture(),
        ])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 80 done\n");

    let expected = format!(
        "WARNING: {}, object 3 0 at offset 131: kid 0 (from 0) MediaBox is undefined; setting to letter / ANSI A\n",
        missing_mediabox_fixture()
    );
    assert_eq!(assertion.get_output().stderr, expected.as_bytes());
}

#[test]
fn test_80_secondary_open_failure_uses_qpdf_open_wording() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let missing = directory.path().join("missing_test80_secondary.pdf");
    let native_error = fs::read(&missing).expect_err("arg2 fixture must not exist");
    let error_code = native_error.raw_os_error().expect("native error code");
    let native_message = unsafe { CStr::from_ptr(libc::strerror(error_code)) }
        .to_string_lossy()
        .into_owned();
    let expected = format!("open {}: {native_message}\n", missing.display());

    driver()
        .args([
            "80",
            form_fields_and_annotations_fixture(),
            missing.to_str().expect("utf-8 temporary path"),
        ])
        .current_dir(directory.path())
        .assert()
        .code(2)
        .stdout("")
        .stderr(expected);
}

#[test]
fn test_81_catches_ownerless_type_error_without_opening_input() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let missing = directory.path().join("missing.pdf");
    let input = missing.to_str().expect("utf-8 temporary path");

    driver()
        .args(["81", input])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 81 done\n")
        .stderr("");
}

#[test]
fn test_14_drains_the_repair_warning_from_resolving_qdict() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("test14-damaged-qdict.pdf");
    fs::write(&input, swap_replace_fixture_with_qdict_body(b"<< >>\njunk"))
        .expect("write damaged /QDict fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    driver()
        .args(["14", input])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout(predicates::str::contains(
            "array and dictionary contents are correct\ntest 14 done\n",
        ))
        .stderr(predicates::str::contains(
            "(object 7 0, offset 566): expected endobj",
        ));
}

#[test]
fn test_53_flushes_repair_diagnostics_before_object_output() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("damaged.pdf");
    fs::write(&input, malformed_recovery_pdf()).expect("write damaged fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    driver()
        .args(["53", input])
        .current_dir(directory.path())
        .assert()
        .code(0)
        // qpdf 12.4.3 parses the dangling `12 0 R` found during recovery as a
        // direct null (`Objects::getObjectForParser`), so the next object
        // number is 12, not 13.
        .stdout(predicates::str::contains("new object: 12 0 R"))
        .stderr(predicates::str::contains(
            "Attempting to reconstruct cross-reference table",
        ));
}

#[test]
fn test_83_initializes_a_complete_json_job() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let json = directory.path().join("job.json");
    fs::write(
        &json,
        br#"{
  "inputFile": "minimal.pdf",
  "outputFile": "a.pdf"
}"#,
    )
    .expect("write job JSON");
    let json = json.to_str().expect("utf-8 temporary path");

    driver()
        .args(["83", "-", json])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("calling initializeFromJson\ncalled initializeFromJson\ntest 83 done\n")
        .stderr("");
}

#[test]
fn test_83_accepts_literal_high_bit_bytes_in_a_valid_json_job() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let json = directory.path().join("high-bit-password.json");
    let mut contents =
        br#"{"inputFile":"minimal.pdf","outputFile":"a.pdf","password":""}"#.to_vec();
    contents.insert(contents.len() - 2, 0x80);
    fs::write(&json, contents).expect("write high-bit job JSON");
    let json = json.to_str().expect("utf-8 temporary path");

    driver()
        .args(["83", "-", json])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("calling initializeFromJson\ncalled initializeFromJson\ntest 83 done\n")
        .stderr("");
}

#[test]
fn test_83_reports_non_partial_json_configuration_usage() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let json = directory.path().join("job-partial.json");
    fs::write(
        &json,
        br#"{
  "encrypt": {
    "userPassword": "",
    "ownerPassword": "",
    "256bit": {}
  }
}"#,
    )
    .expect("write partial job JSON");
    let json = json.to_str().expect("utf-8 temporary path");

    driver()
        .args(["83", "-", json])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("calling initializeFromJson\ntest 83 done\n")
        .stderr("usage: an input file name is required\n");
}

#[test]
fn test_83_reports_json_parse_errors_as_exceptions() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let json = directory.path().join("malformed.json");
    fs::write(&json, b"not-json").expect("write malformed job JSON");
    let json = json.to_str().expect("utf-8 temporary path");

    let output = driver()
        .args(["83", "-", json])
        .current_dir(directory.path())
        .output()
        .expect("run test 83");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"calling initializeFromJson\ntest 83 done\n");
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("exception: "));
}

#[test]
fn test_83_reports_invalid_utf8_through_the_exception_path() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let json = directory.path().join("invalid-utf8.json");
    // qpdf reads the job file as raw bytes with no UTF-8 validation
    // (`QUtil::read_file_into_memory`, `test_driver.cc:2871-2873`) and only
    // ever reports failures through the caught-exception path, after
    // printing "calling initializeFromJson".
    fs::write(&json, [b'{', 0xff, b'}']).expect("write invalid-utf8 job JSON");
    let json = json.to_str().expect("utf-8 temporary path");

    let output = driver()
        .args(["83", "-", json])
        .current_dir(directory.path())
        .output()
        .expect("run test 83");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"calling initializeFromJson\ntest 83 done\n");
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("exception: "));
}

#[test]
fn test_83_translates_a_missing_job_file_through_the_crt_open_boundary() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let missing = directory.path().join("missing-job.json");
    let missing = missing.to_str().expect("utf-8 temporary path");

    let output = driver()
        .args(["83", "-", missing])
        .output()
        .expect("run test 83");

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("open "));
    assert!(!stderr.contains("os error"));
}

#[test]
fn test_84_exercises_the_qpdf_job_api_and_output_capture() {
    let directory = tempfile::tempdir().expect("temporary directory");
    fs::copy(minimal_pdf(), directory.path().join("minimal.pdf")).expect("copy minimal input");
    fs::copy(minimal_pdf(), directory.path().join("bad2.pdf")).expect("copy inspection input");

    let output = driver()
        .args(["84", "-"])
        .current_dir(directory.path())
        .output()
        .expect("run test 84");

    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    for marker in [
        "normal\n",
        "custom progress reporter\n",
        "error caught by check\n",
        "error caught by run\n",
        "output capture\n",
        "captured stdout\n",
        "captured stderr\n",
    ] {
        assert!(stdout.contains(marker), "test 84 output lacks {marker:?}");
    }
    assert!(directory.path().join("a.pdf").is_file());
}

#[test]
fn test_60_completes_all_resource_merges_and_writes_output() {
    let directory = tempfile::tempdir().expect("temporary directory");

    let output = driver()
        .args(["60", minimal_pdf()])
        .current_dir(directory.path())
        .output()
        .expect("run test 60");

    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("third merge\n"));
    assert!(stdout.contains("fourth merge\n"));
    assert!(directory.path().join("a.pdf").is_file());
}

#[test]
fn test_56_writes_the_form_xobject_overlay_output() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let fixture = form_xobject_fixture();

    driver()
        .args(["56", fixture, fixture])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 56 done\n")
        .stderr("");

    let output = fs::read(directory.path().join("a.pdf"))
        .expect("test 56 must write the form-xobject overlay output");
    assert!(
        output
            .windows(b"/Fx1".len())
            .any(|window| window == b"/Fx1"),
        "test 56 output must contain the imported source Form XObject resource"
    );
}

#[test]
fn test_55_writes_two_form_xobjects_per_page_with_qpdf_variants() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let fixture = form_xobject_fixture();

    driver()
        .args(["55", fixture])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 55 done\n")
        .stderr("");

    let output_bytes = fs::read(directory.path().join("a.pdf"))
        .expect("test 55 must write the qpdf-shaped output");
    assert!(output_bytes.starts_with(b"%PDF-1.3\n%\xbf\xf7\xa2\xfe\n%QDF-1.0\n"));
    assert!(output_bytes
        .windows(b"<31415926535897932384626433832795>".len())
        .any(|window| window == b"<31415926535897932384626433832795>"));

    let mut output = Pdf::open_mem_owned_with_options(
        output_bytes,
        PdfOpenOptions {
            suppress_warnings: true,
            ..PdfOpenOptions::default()
        },
    )
    .expect("open test 55 output");
    let page_count = PageDocumentHelper::new(&mut output)
        .get_all_pages()
        .expect("enumerate output pages")
        .len();
    assert_eq!(page_count, 16);
    let qtest = output.trailer_key_handle(b"QTest");
    output.resolve(&qtest).expect("resolve /QTest");
    let entries = qtest.as_array().expect("/QTest must be an array");
    assert_eq!(entries.len(), 32);

    let mut transformed_pages = 0;
    for pair in entries.as_chunks::<2>().0 {
        for form in pair {
            output.resolve(form).expect("resolve Form XObject");
            assert!(form.is_form_xobject().expect("classify Form XObject"));
        }

        let transformed_dict = pair[0]
            .as_stream_dict()
            .expect("transformed Form XObject must have a stream dictionary");
        let transformed_matrix = transformed_dict
            .try_get_key(b"/Matrix")
            .expect("read transformed Form XObject matrix");
        output
            .resolve(&transformed_matrix)
            .expect("resolve transformed Form XObject matrix");
        if !transformed_matrix.is_null() {
            transformed_pages += 1;
        }

        let untransformed_dict = pair[1]
            .as_stream_dict()
            .expect("untransformed Form XObject must have a stream dictionary");
        let untransformed_matrix = untransformed_dict
            .try_get_key(b"/Matrix")
            .expect("read untransformed Form XObject matrix");
        output
            .resolve(&untransformed_matrix)
            .expect("resolve untransformed Form XObject matrix");
        assert!(untransformed_matrix.is_null());
    }
    assert_eq!(transformed_pages, 13);

    let id = output.trailer_key_handle(b"ID");
    output.resolve(&id).expect("resolve static /ID");
    let id_entries = id.as_array().expect("/ID must be an array");
    assert_eq!(id_entries.len(), 2);
}

#[test]
fn test_64_writes_the_form_xobject_shrink_expand_output() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let fixture = form_xobject_fixture();

    driver()
        .args(["64", fixture, fixture])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout("test 64 done\n")
        .stderr("");

    let output = fs::read(directory.path().join("a.pdf"))
        .expect("test 64 must write the form-xobject overlay output");
    assert!(
        output
            .windows(b"/Fx1".len())
            .any(|window| window == b"/Fx1"),
        "test 64 output must contain the imported source Form XObject resource"
    );
}

#[test]
fn test_56_keeps_primary_and_secondary_repair_diagnostics_separate() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let fixture = missing_mediabox_fixture();

    let output = driver()
        .args(["56", fixture, fixture])
        .current_dir(directory.path())
        .output()
        .expect("run test 56");

    assert_eq!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let warning = "MediaBox is undefined; setting to letter / ANSI A";
    assert_eq!(
        stderr.matches(warning).count(),
        2,
        "test 56 must retain one page-tree warning for each QPDF document"
    );
}

fn direct_root_pdf() -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let xref_offset = pdf.len();
    pdf.extend_from_slice(b"xref\n0 1\n0000000000 65535 f \n");
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size 1 /Root << /Type /Catalog >> >>\nstartxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn test_53_accepts_a_direct_catalog_root() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("direct-root.pdf");
    fs::write(&input, direct_root_pdf()).expect("write direct-root fixture");
    let input = input.to_str().expect("utf-8 temporary path");

    driver()
        .args(["53", input])
        .current_dir(directory.path())
        .assert()
        .code(0)
        .stdout(predicates::str::contains("new object: 1 0 R"))
        .stderr("");
}

#[test]
fn zero_dispatches_the_test_zero_one_family() {
    driver()
        .args(["0", minimal_pdf()])
        .assert()
        .code(0)
        .stdout(TEST_0_OUTPUT)
        .stderr("");
}

#[test]
fn one_dispatches_the_test_zero_one_family() {
    driver()
        .args(["1", minimal_pdf()])
        .assert()
        .code(0)
        .stdout(TEST_1_OUTPUT)
        .stderr("");
}

#[test]
fn zero_disables_repair_before_opening_the_input() {
    let repairable = repairable_pdf();

    driver()
        .args(["0", repairable])
        .assert()
        .code(2)
        .stdout("")
        .stderr(format!("{repairable}: can't find startxref\n"));
}

#[test]
fn one_keeps_repair_enabled_before_opening_the_input() {
    let repairable = repairable_pdf();
    let expected = format!(
        concat!(
            "WARNING: {}: file is damaged\n",
            "WARNING: {}: can't find startxref\n",
            "WARNING: {}: Attempting to reconstruct cross-reference table\n",
        ),
        repairable, repairable, repairable,
    );

    driver()
        .args(["1", repairable])
        .assert()
        .code(0)
        .stdout(REPAIRABLE_TEST_1_OUTPUT)
        .stderr(expected);
}

#[test]
fn signed_decimal_prefix_ignores_trailing_non_digits() {
    driver()
        .args([" \t+1trailing", minimal_pdf()])
        .assert()
        .code(0)
        .stdout(TEST_1_OUTPUT)
        .stderr("");
}

#[test]
fn no_digits_parse_as_zero() {
    driver()
        .args(["not-a-number", minimal_pdf()])
        .assert()
        .code(0)
        .stdout(TEST_0_OUTPUT)
        .stderr("");
}

#[test]
fn negative_decimal_prefix_reaches_unsupported_test_dispatch() {
    driver()
        .args(["-1trailing", minimal_pdf()])
        .assert()
        .code(2)
        .stdout("")
        .stderr("invalid test -1\n");
}

#[test]
fn i32_overflow_reports_qpdf_integer_conversion_error() {
    driver()
        .args(["2147483648", minimal_pdf()])
        .assert()
        .code(2)
        .stdout("")
        .stderr(
            "integer out of range converting 2147483648 from a 8-byte signed type to a 4-byte signed type\n",
        );
}

#[test]
fn i64_overflow_reports_qpdf_decimal_conversion_error() {
    driver()
        .args(["9223372036854775808", minimal_pdf()])
        .assert()
        .code(2)
        .stdout("")
        .stderr("overflow/underflow converting 9223372036854775808 to 64-bit integer\n");
}

#[test]
fn u64_overflow_reports_qpdf_decimal_conversion_error() {
    driver()
        .args(["18446744073709551616", minimal_pdf()])
        .assert()
        .code(2)
        .stdout("")
        .stderr("overflow/underflow converting 18446744073709551616 to 64-bit integer\n");
}

#[test]
fn i64_underflow_reports_qpdf_decimal_conversion_error() {
    driver()
        .args(["-9223372036854775809", minimal_pdf()])
        .assert()
        .code(2)
        .stdout("")
        .stderr("overflow/underflow converting -9223372036854775809 to 64-bit integer\n");
}

#[test]
fn i64_minimum_reaches_the_qpdf_i32_range_check() {
    driver()
        .args(["-9223372036854775808", minimal_pdf()])
        .assert()
        .code(2)
        .stdout("")
        .stderr(
            "integer out of range converting -9223372036854775808 from a 8-byte signed type to a 4-byte signed type\n",
        );
}

#[test]
fn missing_input_prefixes_the_native_open_error() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let missing = directory.path().join("missing.pdf");
    let native_error = fs::read(&missing).expect_err("missing fixture must not exist");
    let error_code = native_error.raw_os_error().expect("native error code");
    let native_message = unsafe { CStr::from_ptr(libc::strerror(error_code)) }
        .to_string_lossy()
        .into_owned();
    let expected = format!("open {}: {native_message}\n", missing.display());

    driver()
        .args(["1", missing.to_str().expect("utf-8 temp path")])
        .assert()
        .code(2)
        .stdout("")
        .stderr(expected);
}

#[test]
fn qtest_accessor_cases_do_not_use_explicit_pdf_resolve() {
    let early_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_02_09.rs"
    ))
    .expect("read early-driver source");
    let middle_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_10_17.rs"
    ))
    .expect("read middle-driver source");
    let late_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_72_79.rs"
    ))
    .expect("read late-driver source");
    let page_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_18_25.rs"
    ))
    .expect("read page-driver source");
    let page_64_71_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_64_71.rs"
    ))
    .expect("read page 64-71 driver source");
    let tree_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_42_49.rs"
    ))
    .expect("read tree-driver source");
    let resolve_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_34_41.rs"
    ))
    .expect("read resolve-driver source")
    .replace("\r\n", "\n");
    let late_80_87_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_80_87.rs"
    ))
    .expect("read late-driver source");
    let mutation_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_88_98.rs"
    ))
    .expect("read mutation-driver source")
    .replace("\r\n", "\n");
    let form_source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/driver/test_50_55.rs"
    ))
    .expect("read form-driver source")
    .replace("\r\n", "\n");

    assert!(
        !resolve_source.contains("fn resolve_once")
            && !resolve_source.contains("fn resolved_terminal")
            && !resolve_source.contains("fn resolved_key")
            && !resolve_source.contains("pdf.resolve("),
        "test 34-41 must not retain hidden explicit-resolution helpers"
    );
    assert!(
        !mutation_source.contains("fn resolved_key") && !mutation_source.contains("pdf.resolve("),
        "test 88-98 must not retain the hidden resolved_key bridge"
    );
    let qpdf_get_key = section(
        resolve_source.as_str(),
        "fn qpdf_get_key",
        "/// `QUtil::hex_encode`",
    );
    assert!(
        qpdf_get_key.contains("handle.try_get_key(key)") && !qpdf_get_key.contains("pdf.resolve("),
        "test 34-41 must map qpdf getKey through ObjectHandle::try_get_key"
    );
    let test_35 = section(
        resolve_source.as_str(),
        "pub(crate) fn run_test_35",
        "pub(crate) fn run_test_36",
    );
    assert!(
        test_35.contains("pdf.root_handle()")
            && test_35.contains("qpdf_get_key(")
            && test_35.contains("try_get_array_n_items()")
            && test_35.contains("matching_filespec_ef_f_stream(")
            && !test_35.contains("resolved_key("),
        "test 35 must use qpdf-shaped root, key, array, and type accessors"
    );
    let test_36 = section(
        resolve_source.as_str(),
        "pub(crate) fn run_test_36",
        "// ---------------------------------------------------------------------------\n// test_37",
    );
    assert!(
        test_36.contains("pdf.root_handle()")
            && test_36.contains("qpdf_get_key(")
            && test_36.contains("try_get_array_n_items()")
            && test_36.contains("matching_filespec_ef_f_stream(")
            && !test_36.contains("resolved_key("),
        "test 36 must use qpdf-shaped stream and accessor calls"
    );
    let test_90 = section(
        mutation_source.as_str(),
        "pub(crate) fn run_test_90",
        "// ---------------------------------------------------------------------------\n// test_91",
    );
    assert!(
        test_90.contains("trailer.try_get_key(")
            && test_90.contains("qtest.try_get_key(")
            && !test_90.contains("resolved_key("),
        "test 90 must use the canonical qpdf getKey accessor"
    );
    let test_94 = section(
        mutation_source.as_str(),
        "pub(crate) fn run_test_94",
        "pub(crate) fn run_test_95",
    );
    assert!(
        test_94.contains("root.try_get_key(")
            && test_94.contains("pages_root.try_get_key(")
            && !test_94.contains("resolved_key("),
        "test 94 must use qpdf-shaped chained dictionary accessors"
    );
    let test_88 = section(
        mutation_source.as_str(),
        "pub(crate) fn run_test_88",
        "pub(crate) fn run_test_89",
    );
    assert!(
        test_88.contains("dict.try_get_key(b\"/Three\")?") && !test_88.contains(".get_key("),
        "test 88 must use qpdf's resolving getKey accessor"
    );
    let test_93 = section(
        mutation_source.as_str(),
        "pub(crate) fn run_test_93",
        "pub(crate) fn run_test_94",
    );
    assert!(
        test_93.contains("let root1_result = trailer.try_get_key(b\"/Root\");")
            && test_93.contains("let potato_result = trailer.try_get_key(b\"/Potato\");")
            && test_93.contains("let root1 = root1_result?;")
            && test_93.contains("let potato = potato_result?;")
            && !test_93.contains(".get_key("),
        "test 93 must use qpdf's resolving getKey accessor"
    );
    for (call, propagation) in [
        (
            "let root1_result = trailer.try_get_key(b\"/Root\");",
            "let root1 = root1_result?;",
        ),
        (
            "let potato_result = trailer.try_get_key(b\"/Potato\");",
            "let potato = potato_result?;",
        ),
    ] {
        let call_at = test_93.find(call).expect("test 93 resolving key call");
        let flush_at = test_93[call_at..]
            .find("emit_new_diagnostics(")
            .map(|offset| call_at + offset)
            .expect("test 93 must flush accessor diagnostics");
        let propagation_at = test_93[flush_at..]
            .find(propagation)
            .map(|offset| flush_at + offset)
            .expect("test 93 must propagate the accessor result");
        assert!(
            call_at < flush_at && flush_at < propagation_at,
            "test 93 must flush diagnostics between `{call}` and `{propagation}`"
        );
    }

    assert!(tree_source.contains("value.try_get_string_value()"));

    fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
        let start = source.find(start).expect("source section start");
        let end = source[start..]
            .find(end)
            .map(|offset| start + offset)
            .expect("source section end");
        &source[start..end]
    }

    let test_51 = section(
        form_source.as_str(),
        "pub(crate) fn run_test_51",
        "pub(crate) fn run_test_52",
    );
    assert!(
        test_51.contains("pdf.root_handle()")
            && test_51.contains("try_get_key(")
            && test_51.contains("try_get_array_n_items()")
            && test_51.contains("try_get_array_item(")
            && test_51.contains("try_is_string()")
            && test_51.contains("try_get_utf8_value()")
            && test_51.contains("FormFieldObjectHelper::from_object_handle(")
            && test_51.matches("emit_new_diagnostics(").count() >= 8
            && !test_51.contains("resolve_and_drain(")
            && !test_51.contains("pdf.resolve(")
            && !test_51.contains(".get_key(")
            && !test_51.contains(".as_array()")
            && !test_51.contains("FormFieldObjectHelper::new(")
            && !test_51.contains("FIELD_MUST_BE_INDIRECT"),
        "test 51 must use canonical resolving accessors and handle-native form helpers"
    );
    // qpdf's warning logger is synchronous, so an accessor that records a
    // repair warning and *then* fails must have that warning printed first.
    // `X()?` straight before emit_new_diagnostics loses it (see test 34).
    // Reject `?` applied directly to the call in any position, not just the
    // statement form `X()?;` — `if !X()? {` skips the flush just as surely.
    for call in [
        "pdf.root_handle()",
        "try_get_array_n_items()",
        "try_is_string()",
        "try_get_utf8_value()",
    ] {
        assert!(
            !test_51.contains(&format!("{call}?")),
            "test 51 must flush diagnostics before propagating `{call}`"
        );
    }

    let test_52 = section(
        form_source.as_str(),
        "pub(crate) fn run_test_52",
        "pub(crate) fn run_test_53",
    );
    assert!(
        test_52.contains("pdf.root_handle()")
            && test_52.contains("try_get_key(")
            && test_52.contains("try_get_array_n_items()")
            && test_52.contains("try_get_array_item(")
            && test_52.contains("try_is_string()")
            && test_52.contains("try_get_utf8_value()")
            && test_52.contains("FormFieldObjectHelper::from_object_handle(")
            && test_52.matches("emit_new_diagnostics(").count() >= 8
            && test_52.contains("let root = match pdf.root_handle()")
            && test_52.contains("return Err(error);")
            && !test_52.contains("resolve_and_drain(")
            && !test_52.contains("pdf.resolve(")
            && !test_52.contains(".get_key(")
            && !test_52.contains(".as_array()")
            && !test_52.contains("FormFieldObjectHelper::new(")
            && !test_52.contains("FIELD_MUST_BE_INDIRECT"),
        "test 52 must use canonical resolving accessors and handle-native form helpers"
    );
    // Same synchronous-logger contract as test 51: an accessor that records a
    // repair warning and *then* fails must have that warning printed first, so
    // `?` must never be applied directly to the call.
    for call in [
        "pdf.root_handle()",
        "try_get_array_n_items()",
        "try_is_string()",
        "try_get_utf8_value()",
    ] {
        assert!(
            !test_52.contains(&format!("{call}?")),
            "test 52 must flush diagnostics before propagating `{call}`"
        );
    }

    let test_2 = section(
        early_source.as_str(),
        "pub(crate) fn run_test_2",
        "pub(crate) fn run_test_3",
    );
    assert!(
        !test_2.contains("resolve_handle("),
        "test 2 must not retain the qpdf-less explicit resolve_handle bridge"
    );
    assert!(
        !early_source.contains("fn resolve_handle"),
        "the shared resolve_handle helper must be removed after all callers are cut over"
    );
    let test_4 = section(
        early_source.as_str(),
        "pub(crate) fn run_test_4",
        "pub(crate) fn run_test_5",
    );
    assert!(
        test_4.contains("try_is_null()")
            && !test_4.contains("resolve_handle(")
            && !test_4.contains(".is_null()"),
        "test 4 must use the canonical resolving null predicate without a caller-side bridge"
    );
    let test_5 = section(
        early_source.as_str(),
        "pub(crate) fn run_test_5",
        "pub(crate) fn run_test_6",
    );
    assert!(
        test_5.contains("pdf.root_handle()?")
            && test_5.contains("try_is_array()")
            && test_5.contains("try_get_array_n_items()")
            && test_5.contains("try_get_array_item(")
            && !test_5.contains("resolve_handle(")
            && !test_5.contains("try_get_key(b\"/Root\")")
            && !test_5.contains(".as_array()"),
        "test 5 must reach the catalog through root_handle and use canonical resolving array accessors"
    );
    let test_6 = section(
        early_source.as_str(),
        "pub(crate) fn run_test_6",
        "pub(crate) fn run_test_7",
    );
    assert!(
        !test_6.contains("resolve_handle("),
        "test 6 must not retain the qpdf-less explicit resolve_handle bridge"
    );
    assert!(
        test_6.contains("type_code()") && test_6.contains("pipe_stream_data("),
        "test 6 must use the canonical resolving type and stream accessors"
    );
    let test_7 = section(
        early_source.as_str(),
        "pub(crate) fn run_test_7",
        "pub(crate) fn run_test_8",
    );
    let test_8 = section(
        early_source.as_str(),
        "pub(crate) fn run_test_8",
        "pub(crate) fn run_test_9",
    );
    assert!(
        !test_7.contains("resolve_handle(")
            && test_7.contains("type_code()")
            && !test_8.contains("resolve_handle(")
            && test_8.contains("type_code()"),
        "tests 7 and 8 must use the canonical resolving stream predicate without a caller-side bridge"
    );
    let test_9 = section(
        early_source.as_str(),
        "pub(crate) fn run_test_9",
        "#[cfg(test)]",
    );
    assert!(
        test_9.contains("pdf.root_handle()")
            && !test_9.contains("resolve_handle(")
            && !test_9.contains("try_get_key(b\"/Root\")"),
        "test 9 must use the canonical resolving root boundary without a caller-side bridge"
    );
    let test_3 = section(
        early_source.as_str(),
        "pub(crate) fn run_test_3",
        "struct StdoutPipeline",
    );
    assert!(
        test_3.contains("try_get_array_n_items()")
            && test_3.contains("try_get_array_item(")
            && !test_3.contains("try_get_array_as_vector()"),
        "test 3 must iterate /QStreams through the canonical qpdf-shaped count/item accessors"
    );
    let test_11 = section(
        middle_source.as_str(),
        "pub(crate) fn run_test_11",
        "pub(crate) fn run_test_12",
    );
    assert!(
        test_11.contains("pdf.root_handle()?")
            && !test_11.contains("root_ref()")
            && !test_11.contains("get_object_handle("),
        "test 11 must use the canonical resolving root handle, not the identity projection"
    );
    assert!(
        section(
            middle_source.as_str(),
            "pub(crate) fn run_test_16",
            "pub(crate) fn run_test_17",
        )
        .contains("root_ref()"),
        "test 16 lost the root_ref identity route retained for its out-of-scope mutation"
    );
    let test_17 = section(
        middle_source.as_str(),
        "pub(crate) fn run_test_17",
        "\n#[cfg(test)]",
    );
    assert!(
        test_17.contains("pdf.root_handle()?")
            && test_17.contains("page_kids.try_get_array_item(0)?")
            && test_17.contains("page_kids.try_get_array_item(1)?")
            && !test_17.contains("root_ref()")
        && !test_17.contains(".as_array()"),
        "test 17 must use resolving root/key/array accessors without identity or non-resolving bridges"
    );
    let test_73 = section(
        late_source.as_str(),
        "pub(crate) fn run_test_73",
        "pub(crate) fn run_test_74",
    );
    assert!(
        test_73.contains(".unparse_resolved()")
            && !test_73.contains("resolve_once(")
            && !test_73.contains("pdf.resolve("),
        "test 73 must let unparseResolved own object resolution without a Pdf::resolve bridge"
    );
    let test_79 = section(
        late_source.as_str(),
        "pub(crate) fn run_test_79",
        "\n#[cfg(test)]",
    );
    assert!(
        !test_79.contains("chase_key(")
            && !test_79.contains("resolve_once(")
            && !test_79.contains("pdf.resolve("),
        "test 79 retains the qpdf-less chained resolution bridge"
    );
    assert!(
        test_79.contains("page.try_get_key(")
            && test_79.contains("copy_stream()")
            && test_79.contains("writer.set_qdf_mode(true)"),
        "test 79 must use the canonical key accessor while retaining stream-copy writer behavior"
    );
    assert!(
        test_79.contains("try_get_key(") && resolve_source.contains("fn qpdf_get_key"),
        "test 79 must retain canonical accessor usage while the test-driver helper owns only its qpdf-shaped key boundary"
    );
    let test_19 = section(
        page_source.as_str(),
        "pub(crate) fn run_test_19",
        "pub(crate) fn run_test_20",
    );
    assert!(
        test_19.contains("last_handle.try_get_key(")
            && test_19.contains("newpage_handle.try_get_key(")
            && !test_19.contains(".get_key("),
        "test 19 must use the canonical resolving key accessor for both Contents lookups"
    );
    let test_47 = section(
        tree_source.as_str(),
        "pub(crate) fn run_test_47",
        "pub(crate) fn run_test_48",
    );
    assert!(
        test_47.contains("pdf.root_handle()?")
            && test_47.matches("try_get_key(").count() >= 2
            && test_47.contains("try_get_int_value()")
            && !test_47.contains("root_ref()")
            && !test_47.contains("chase_key(")
            && !test_47.contains("pdf.resolve(")
            && !test_47.contains("as_integer()"),
        "test 47 must use canonical resolving root/key/integer accessors"
    );
    assert!(
        !tree_source.contains("fn chase_key"),
        "test 42-49 retains the qpdf-less chase_key helper after case47 cutover"
    );
    let test_39 = section(
        resolve_source.as_str(),
        "pub(crate) fn run_test_39",
        "pub(crate) fn run_test_40",
    );
    assert!(
        test_39.contains("get_images()")
            && test_39.contains("try_get_stream_dict()")
            && test_39.contains("try_get_key(")
            && test_39.contains("unparse_resolved()")
            && !test_39.contains("get_resources(false)")
            && !test_39.contains("resolve_once(")
            && !test_39.contains("as_stream_dict()")
            && !test_39.contains(".get_key(")
            && !test_39.contains("try_unparse_resolved"),
        "test 39 must use the canonical image and stream accessors"
    );
    let test_38 = section(
        resolve_source.as_str(),
        "pub(crate) fn run_test_38",
        "pub(crate) fn run_test_39",
    );
    assert!(
        test_38.contains("pdf.root_handle()")
            && test_38.contains("try_get_key(b\"/QTest\")")
            && test_38.contains("try_get_array_n_items()")
            && test_38.contains("try_get_array_item(")
            && test_38.contains("unparse_resolved()")
            && test_38.matches("emit_new_diagnostics(").count() >= 5
            && !test_38.contains("root_handle(pdf")
            && !test_38.contains("resolved_key(")
            && !test_38.contains("resolved_terminal(")
            && !test_38.contains(".as_array()")
            && !test_38.contains("try_unparse_resolved"),
        "test 38 must use canonical resolving root, array, and unparse accessors"
    );
    let test_34 = section(
        resolve_source.as_str(),
        "pub(crate) fn run_test_34",
        "// ---------------------------------------------------------------------------\n// test_35 / test_36",
    );
    assert!(
        test_34.contains("pdf.get_extension_level()")
            && test_34.contains("pdf.root_handle()")
            && test_34.contains("root.try_get_key(b\"/Extensions\")")
            && test_34.contains("extensions.unparse()")
            && test_34.contains("pdf.get_version_as_pdf_version()")
            && test_34.matches("emit_new_diagnostics(").count() >= 4
            && !test_34.contains("catalog_extension_level(")
            && !test_34.contains("root_handle(pdf")
            && !test_34.contains("resolved_key(")
            && !test_34.contains("resolved_terminal(")
            && !test_34.contains(".get_key("),
        "test 34 must use canonical version/root/key accessors and retain qpdf unparse"
    );
    // qpdf's warning logger is synchronous: a call that records a repair
    // warning and then fails must have that warning printed before the error.
    // Each fallible accessor must therefore hold its result, drain
    // diagnostics, and only then propagate -- never `X()?` straight through.
    for call in [
        "pdf.get_extension_level()",
        "pdf.root_handle()",
        "root.try_get_key(b\"/Extensions\")",
        "pdf.get_version_as_pdf_version()",
    ] {
        assert!(
            !test_34.contains(&format!("{call}?;")),
            "test 34 must flush diagnostics before propagating `{call}`"
        );
    }
    let test_21 = section(
        page_source.as_str(),
        "pub(crate) fn run_test_21",
        "pub(crate) fn run_test_22",
    );
    assert!(
        test_21.contains("page_handle.try_get_key(")
            && !test_21.contains(".get_key(")
            && !test_21.contains("pdf.resolve("),
        "test 21 must use resolving getKey and shallowCopy without a caller-side resolve bridge"
    );
    let test_87 = section(
        late_80_87_source.as_str(),
        "pub(crate) fn run_test_87",
        "\n}",
    );
    assert!(
        test_87.contains("dict.try_get_keys()?")
            && !test_87.contains("direct_non_null_keys")
            && !test_87.contains("as_dictionary()"),
        "test 87 must enumerate keys through the canonical resolving accessor"
    );
    assert!(
        !early_source.contains("fn resolve_handle") && !early_source.contains("resolve_handle("),
        "the qpdf-less resolve_handle helper must be removed after caller-zero"
    );

    let test_71 = section(
        page_64_71_source.as_str(),
        "pub(crate) fn run_test_71",
        "\n#[cfg(test)]",
    );
    assert!(
        !test_71.contains("pdf.resolve("),
        "test 71 retains the qpdf-less caller-side Pdf::resolve bridge"
    );
    assert!(
        test_71.contains("page_handle.try_get_key(")
            && test_71.contains("resources.try_get_key(")
            && test_71.contains("xobjects.try_get_key(")
            && test_71.contains("raw_page_handles(pdf)?")
            && test_71.contains("PageObjectHelper::from_object_handle(")
            && !test_71.contains("checked_page_refs("),
        "test 71 must use canonical resolving key accessors for the Fx1 chain"
    );

    let test_68 = section(
        page_64_71_source.as_str(),
        "pub(crate) fn run_test_68",
        "pub(crate) fn run_test_69",
    );
    assert!(
        !test_68.contains("dict_key(")
            && !test_68.contains("resolve_handle(")
            && !test_68.contains("pdf.resolve("),
        "test 68 retains the qpdf-less stream lookup resolution bridge"
    );
    assert!(
        test_68.contains("pdf.root_handle()?") && test_68.contains("root.try_get_key("),
        "test 68 must use canonical resolving root and key accessors"
    );

    let test_72 = section(
        late_source.as_str(),
        "pub(crate) fn run_test_72",
        "pub(crate) fn run_test_73",
    );
    assert!(
        !test_72.contains("chase_key(") && !test_72.contains("resolve_once("),
        "test 72 retains the qpdf-less chained resolution bridge"
    );
    assert!(
        test_72.contains("page.try_get_key(")
            && test_72.contains("resources.try_get_key(")
            && test_72.contains("xobject.try_get_key("),
        "test 72 must use canonical resolving key accessors for the Fx1 chain"
    );

    let test_75 = section(
        late_source.as_str(),
        "pub(crate) fn run_test_75",
        "pub(crate) fn run_test_76",
    );
    assert!(
        !test_75.contains("chase_key(")
            && !test_75.contains("chase_array_item(")
            && !test_75.contains("resolve_once("),
        "test 75 retains the qpdf-less chained tree resolution bridge"
    );
    assert!(
        test_75.contains("try_get_key(")
            && test_75.contains("try_get_array_item(")
            && test_75.contains("try_get_int_value()")
            && test_75.contains("try_get_utf8_value()")
            && test_75.contains("try_get_array_n_items()")
            && !test_75.contains(".as_array()"),
        "test 75 must use canonical resolving tree accessors"
    );

    for (name, body) in [
        (
            "tree string helper",
            section(
                tree_source.as_str(),
                "fn tree_string_value",
                "pub(crate) fn run_test_42",
            ),
        ),
        (
            "Bad3 kids helper",
            section(
                tree_source.as_str(),
                "fn kids_item_0_is_indirect",
                "pub(crate) fn run_test_47",
            ),
        ),
    ] {
        assert!(
            !body.contains("pdf.resolve("),
            "{name} retains the qpdf-less explicit Pdf::resolve bridge"
        );
    }

    for (name, source, start, end) in [
        (
            "test 46",
            tree_source.as_str(),
            "pub(crate) fn run_test_46",
            "pub(crate) fn run_test_47",
        ),
        (
            "test 48",
            tree_source.as_str(),
            "pub(crate) fn run_test_48",
            "pub(crate) fn run_test_49",
        ),
        (
            "test 42",
            tree_source.as_str(),
            "pub(crate) fn run_test_42",
            "pub(crate) fn run_test_43",
        ),
        (
            "test 89",
            mutation_source.as_str(),
            "pub(crate) fn run_test_89",
            "pub(crate) fn run_test_90",
        ),
        (
            "test 98",
            mutation_source.as_str(),
            "pub(crate) fn run_test_98",
            "#[cfg(test)]",
        ),
    ] {
        let body = section(source, start, end);
        assert!(
            !body.contains("pdf.resolve("),
            "{name} retains the qpdf-less explicit Pdf::resolve bridge"
        );
    }

    assert!(section(
        tree_source.as_str(),
        "pub(crate) fn run_test_48",
        "pub(crate) fn run_test_49"
    )
    .contains("try_get_utf8_value"));
    assert!(section(
        tree_source.as_str(),
        "pub(crate) fn run_test_42",
        "pub(crate) fn run_test_43"
    )
    .contains("try_get_stream_dict"));
    assert!(section(
        mutation_source.as_str(),
        "pub(crate) fn run_test_89",
        "pub(crate) fn run_test_90"
    )
    .contains("replace_key"));
    assert!(section(
        mutation_source.as_str(),
        "pub(crate) fn run_test_98",
        "#[cfg(test)]"
    )
    .contains("try_get_stream_dict"));

    let test_97 = section(
        mutation_source.as_str(),
        "pub(crate) fn run_test_97",
        "pub(crate) fn run_test_98",
    );
    assert!(
        test_97.contains("first_item.try_is_array()?")
            && test_97.contains("first_item.try_get_array_n_items()")
            && !test_97.contains("pdf.resolve(&first_item)")
            && !test_97.contains(".as_array()"),
        "test 97 must use the canonical resolving array-count accessor without a caller-side bridge"
    );

    let test_92 = section(
        mutation_source.as_str(),
        "pub(crate) fn run_test_92",
        "pub(crate) fn run_test_93",
    );
    assert!(
        test_92.contains("qpdf.root_handle()?")
            && test_92.contains("root.try_get_key(")
            && test_92.contains("try_get_array_item(")
            && test_92.contains("try_get_stream_dict()")
            && test_92.contains("unparse_resolved()")
            && !test_92.contains("resolved_key(")
            && !test_92.contains("qpdf.resolve(")
            && !test_92.contains(".as_array()")
            && !test_92.contains(".as_dictionary()")
            && !test_92.contains(".as_stream_dict()")
            && !test_92.contains("is_scalar(&"),
        "test 92 must use canonical resolving ownership/type/unparse accessors without helper bridges"
    );

    let test_85 = section(
        late_80_87_source.as_str(),
        "pub(crate) fn run_test_85",
        "pub(crate) fn run_test_86",
    );
    for method in [
        "try_get_value_as_bool",
        "try_get_value_as_int",
        "try_get_value_as_int_as_int",
        "try_get_value_as_uint",
        "try_get_value_as_uint_as_uint",
        "try_get_value_as_real",
        "try_get_value_as_number",
        "try_get_value_as_name",
        "try_get_value_as_utf8",
        "try_get_value_as_operator",
        "try_get_value_as_inline_image",
    ] {
        assert!(
            test_85.contains(method),
            "test 85 must use the canonical {method} accessor"
        );
    }
    for old_route in [
        "value_as_bool(&",
        "value_as_int_i64(&",
        "value_as_int_i32(&",
        "value_as_uint_u64(&",
        "value_as_uint_u32(&",
        "value_as_real(&",
        "value_as_number(&",
        "value_as_name(&",
        "value_as_utf8(&",
        "value_as_operator(&",
        "value_as_inline_image(&",
        ".as_boolean()",
        ".as_integer()",
        ".as_real_literal()",
        ".as_real()",
        ".as_name()",
        ".as_string()",
        ".as_operator()",
        ".as_inline_image()",
    ] {
        assert!(
            !test_85.contains(old_route),
            "test 85 retains the qpdf-less local route {old_route}"
        );
    }

    let test_14 = section(
        middle_source.as_str(),
        "pub(crate) fn run_test_14",
        "pub(crate) fn run_test_15",
    );
    assert_eq!(
        test_14.matches("try_get_int_value()").count(),
        7,
        "test 14 must route all integer value reads through qpdf's resolving getIntValue accessor"
    );
    assert!(
        !test_14.contains(".as_integer()"),
        "test 14 must not inspect unresolved integer handles"
    );

    let test_24 = section(
        page_source.as_str(),
        "pub(crate) fn run_test_24",
        "pub(crate) fn run_test_25",
    );
    assert_eq!(
        test_24.matches("try_is_array()?").count(),
        3,
        "test 24 must route all reserved-object array queries through qpdf's resolving predicate"
    );
    assert!(
        !test_24.contains(".as_array()"),
        "test 24 must not use the non-resolving array snapshot"
    );
    assert_eq!(
        test_24.matches("try_get_dict_as_map()?").count(),
        1,
        "test 24 must inspect the trailer through qpdf's resolving dictionary-map accessor"
    );
    assert!(
        !test_24.contains(".as_dictionary()"),
        "test 24 must not snapshot the trailer through the non-resolving dictionary accessor"
    );

    let page_source_crlf = page_source.replace("\r\n", "\n").replace('\n', "\r\n");
    let test_25 = section(
        page_source_crlf.as_str(),
        "pub(crate) fn run_test_25",
        "mod test_24_tests",
    );
    assert_eq!(
        test_25.matches("copied_pages.try_is_null()").count(),
        1,
        "test 25 must use qpdf's resolving null predicate for the copied /Pages result"
    );
    assert!(
        test_25.contains("let copied_pages_is_null =")
            && test_25.contains("assert!(copied_pages_is_null?);"),
        "test 25 must flush copied-object diagnostics before propagating the null query"
    );
    assert!(
        !test_25.contains(".is_null()"),
        "test 25 must not use the non-resolving null predicate"
    );
}

fn token_stream_contains_try_operator(tokens: &proc_macro2::TokenStream) -> bool {
    tokens.clone().into_iter().any(|token| match token {
        TokenTree::Punct(punct) => punct.as_char() == '?',
        TokenTree::Group(group) => token_stream_contains_try_operator(&group.stream()),
        TokenTree::Ident(_) | TokenTree::Literal(_) => false,
    })
}

fn expression_is_diagnostic_flush(expression: &syn::Expr) -> bool {
    match expression {
        syn::Expr::Call(call) => match call.func.as_ref() {
            syn::Expr::Path(function) => function
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "emit_new_diagnostics"),
            _ => false,
        },
        syn::Expr::MethodCall(call) if call.method == "map_err" => {
            expression_is_diagnostic_flush(&call.receiver)
        }
        syn::Expr::Try(expression) => expression_is_diagnostic_flush(&expression.expr),
        syn::Expr::Paren(paren) => expression_is_diagnostic_flush(&paren.expr),
        syn::Expr::Group(group) => expression_is_diagnostic_flush(&group.expr),
        _ => false,
    }
}

fn statement_is_diagnostic_flush(statement: &syn::Stmt) -> bool {
    match statement {
        syn::Stmt::Expr(expression, _) => expression_is_diagnostic_flush(expression),
        syn::Stmt::Item(_) | syn::Stmt::Macro(_) | syn::Stmt::Local(_) => false,
    }
}

#[derive(Default)]
struct AssertionMacroTryFinder {
    found: bool,
}

impl<'ast> Visit<'ast> for AssertionMacroTryFinder {
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let is_assertion = mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident.to_string().starts_with("assert"));
        if is_assertion && token_stream_contains_try_operator(&mac.tokens) {
            self.found = true;
        }
        visit::visit_macro(self, mac);
    }
}

fn statement_contains_assertion_try_operator(statement: &syn::Stmt) -> bool {
    let mut finder = AssertionMacroTryFinder::default();
    finder.visit_stmt(statement);
    finder.found
}

fn qtest_flush_guard_violations(source: &str, file_name: &str) -> Vec<String> {
    struct BlockGuard<'a> {
        file_name: &'a str,
        violations: Vec<String>,
    }

    impl<'ast> Visit<'ast> for BlockGuard<'_> {
        fn visit_block(&mut self, block: &'ast syn::Block) {
            for pair in block.stmts.windows(2) {
                let previous = &pair[0];
                let next = &pair[1];
                if statement_is_diagnostic_flush(next)
                    && statement_contains_assertion_try_operator(previous)
                {
                    self.violations.push(format!(
                        "{}:{}",
                        self.file_name,
                        previous.span().start().line
                    ));
                }
            }
            visit::visit_block(self, block);
        }
    }

    let syntax = syn::parse_file(source).expect("parse qtest driver module");
    let mut guard = BlockGuard {
        file_name,
        violations: Vec::new(),
    };
    guard.visit_file(&syntax);
    let mut violations = guard.violations;

    // Preserve the original check for a direct `?;` on the physical line
    // immediately before the flush. The syntax walk above adds assertion
    // macro token streams, which rustc does not expose as ordinary Expr nodes.
    let lines: Vec<_> = source.lines().collect();
    for (line_index, line) in lines.iter().enumerate() {
        if !line.trim_start().starts_with("emit_new_diagnostics(") {
            continue;
        }
        let previous = lines[..line_index]
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty());
        if previous.is_some_and(|line| line.trim_end().ends_with("?;")) {
            violations.push(format!("{}:{}", file_name, line_index + 1));
        }
    }
    violations
}

#[test]
fn qtest_flush_guard_detects_try_operators_inside_macro_statements() {
    let source = r#"
fn example() {
    assert_eq!(
        array.try_get_array_item(0)?.try_get_name()?,
        other.try_get_name()?
    );
    emit_new_diagnostics(pdf, written, filename, stdout, stderr)?;
}
"#;
    assert_eq!(qtest_flush_guard_violations(source, "example.rs").len(), 1);
}

#[test]
fn qtest_flush_guard_detects_try_operators_in_result_statements() {
    let source = "fn example() {\n    let value = fallible()?;\n    emit_new_diagnostics(pdf, written, filename, stdout, stderr)?;\n}\n";
    assert_eq!(qtest_flush_guard_violations(source, "example.rs").len(), 1);
}

#[test]
fn qtest_flush_guard_ignores_question_marks_in_strings_and_comments() {
    let source = r##"
fn example() {
    assert!(b"question ?".len() > 0); // comment with try? punctuation
    let text = "the literal ? stays ordinary"; // and this ? is a comment
    emit_new_diagnostics(pdf, written, filename, stdout, stderr)?;
}
"##;
    assert!(qtest_flush_guard_violations(source, "example.rs").is_empty());
}

#[test]
fn qtest_flush_guard_does_not_follow_flushes_nested_in_later_statements() {
    let source = "fn example() {\n    let value = fallible()?;\n    for _ in 0..1 { emit_new_diagnostics(pdf, written, filename, stdout, stderr)?; }\n}\n";
    assert!(qtest_flush_guard_violations(source, "example.rs").is_empty());
}

#[test]
fn qtest_driver_flushes_diagnostics_before_result_propagation() {
    let driver_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/driver");
    let mut source_paths: Vec<_> = fs::read_dir(&driver_dir)
        .expect("read qtest driver sources")
        .map(|entry| entry.expect("read qtest driver directory entry").path())
        .filter(|path| {
            path.extension().and_then(|extension| extension.to_str()) == Some("rs")
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("test_"))
        })
        .collect();
    source_paths.sort();

    let mut violations = Vec::new();
    for path in source_paths {
        let source = fs::read_to_string(&path).expect("read qtest driver source");
        violations.extend(qtest_flush_guard_violations(
            &source,
            &path.file_name().unwrap().to_string_lossy(),
        ));
    }
    assert!(
        violations.is_empty(),
        "qtest callsites must flush pending qpdf warnings before propagating errors; {} sites remain: {:?}",
        violations.len(),
        violations
    );
}

fn test_driver_fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/test_driver"
    ))
}

/// Test 45's open-failure path must report the real obfuscated path
/// (`crates/flpdf-qtest-tools/src/driver/mod.rs`): qpdf's own test 45 reads
/// `"<filename1>.obfuscated"` through `QUtil::read_file_into_memory` /
/// `QUtil::safe_fopen` (`libqpdf/QUtil.cc:1139`, `:490-518`) and only
/// fabricates the `"<filename1>.pdf"` name *after* that read succeeds, to
/// pass as the description for later parser diagnostics
/// (`test_driver.cc:3519`). An open/read failure on the real `.obfuscated`
/// path must report that real path, never the fabricated `.pdf` name.
#[test]
fn obfuscated_open_failure_reports_the_real_obfuscated_path_not_the_fabricated_pdf_name() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let base = directory.path().join("missing_obfuscated_source");
    let mut obfuscated_path = base.clone().into_os_string();
    obfuscated_path.push(".obfuscated");
    let native_error = fs::read(&obfuscated_path).expect_err(".obfuscated fixture must not exist");
    let error_code = native_error.raw_os_error().expect("native error code");
    let native_message = unsafe { CStr::from_ptr(libc::strerror(error_code)) }
        .to_string_lossy()
        .into_owned();
    let obfuscated_display = std::path::Path::new(&obfuscated_path).display().to_string();
    let expected = format!("open {obfuscated_display}: {native_message}\n");

    let assertion = driver()
        .args(["45", base.to_str().expect("utf-8 temp path")])
        .assert()
        .code(2)
        .stdout("");
    let stderr = assertion.get_output().stderr.as_slice();
    assert_eq!(stderr, expected.as_bytes());
    assert!(
        !stderr
            .windows(b".pdf".len())
            .any(|window| window == b".pdf"),
        "open failure must not mention the fabricated .pdf name: {}",
        String::from_utf8_lossy(stderr)
    );
}

/// Build a valid one-page PDF whose xref table points object 4 one byte into
/// its header. Reading the xref table alone is clean; resolving the Catalog's
/// reachable /QTest value during writing triggers qpdf's delayed repair warning.
fn test_45_lazy_writer_warning_pdf() -> (Vec<u8>, usize) {
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let mut offsets = [0usize; 5];
    for (number, body) in [
        (
            1,
            b"<< /Type /Catalog /Pages 2 0 R /QTest 4 0 R >>".as_slice(),
        ),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".as_slice()),
        (
            3,
            b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".as_slice(),
        ),
        (4, b"42".as_slice()),
    ] {
        offsets[number] = bytes.len();
        bytes.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(b"\nendobj\n");
    }

    let wrong_offset = offsets[4] + 1;
    let xref_offset = bytes.len();
    bytes.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for (number, object_offset) in offsets.iter().enumerate().skip(1) {
        let offset = if number == 4 {
            wrong_offset
        } else {
            *object_offset
        };
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    (bytes, wrong_offset)
}

fn qpdf_11_9_available() -> bool {
    std::process::Command::new("qpdf")
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .next()
                    .is_some_and(|line| line.trim() == "qpdf version 11.9.0")
        })
}

#[test]
fn test_45_reports_lazy_writer_warning_after_successful_write() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let base = directory.path().join("lazy-writer-warning");
    let pdf_path = base.with_extension("pdf");
    let mut obfuscated_path = base.clone().into_os_string();
    obfuscated_path.push(".obfuscated");
    let (pdf, wrong_offset) = test_45_lazy_writer_warning_pdf();
    fs::write(&pdf_path, &pdf).expect("write decoded qpdf input");
    fs::write(
        &obfuscated_path,
        pdf.iter().map(|byte| byte ^ 0xcc).collect::<Vec<_>>(),
    )
    .expect("write qpdf test 45 obfuscated input");

    let description = pdf_path.to_string_lossy().into_owned();
    let base = base.to_str().expect("utf-8 temporary path");
    let output = driver()
        .args(["45", base])
        .current_dir(directory.path())
        .output()
        .expect("run qtest driver test 45");

    let expected_warnings = vec![
        format!("WARNING: {description}: file is damaged"),
        format!("WARNING: {description} (object 4 0, offset {wrong_offset}): expected n n obj"),
        format!("WARNING: {description}: Attempting to reconstruct cross-reference table"),
    ];
    let driver_warnings: Vec<String> = String::from_utf8_lossy(&output.stderr)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(output.status.code(), Some(3));
    assert!(
        output.stdout.is_empty(),
        "qpdf test 45 exits before its normal completion footer"
    );
    assert!(
        directory.path().join("a.pdf").is_file(),
        "the warning status is evaluated after the writer completes"
    );
    assert_eq!(driver_warnings, expected_warnings);

    if !qpdf_11_9_available() {
        eprintln!("qpdf 11.9.0 is not available; skipping only the oracle comparison");
        return;
    }
    let xref = std::process::Command::new("qpdf")
        .args(["--show-xref"])
        .arg(&pdf_path)
        .output()
        .expect("qpdf should spawn");
    assert!(xref.status.success());
    assert!(
        xref.stderr.is_empty(),
        "xref inspection must not trigger the deferred object-header warning"
    );

    let qpdf = std::process::Command::new("qpdf")
        .arg("--static-id")
        .arg(&pdf_path)
        .arg(directory.path().join("qpdf-output.pdf"))
        .output()
        .expect("qpdf should spawn");
    assert_eq!(qpdf.status.code(), Some(3));
    let qpdf_warnings: Vec<String> = String::from_utf8_lossy(&qpdf.stderr)
        .lines()
        .filter_map(|line| line.strip_prefix("WARNING: "))
        .map(|warning| format!("WARNING: {warning}"))
        .collect();
    assert_eq!(qpdf_warnings, expected_warnings);
}

/// Secondary input failures in tests 26/27/29/30 must report
/// `arg2` open (`crates/flpdf-qtest-tools/src/driver/test_26_33.rs`): qpdf's
/// `QPDF::processFile` opens `arg2` through `FileInputSource`, which uses
/// `QUtil::safe_fopen` (`libqpdf/FileInputSource.cc:14-18`), whose failure
/// message is `"open " + path + ": " + strerror(errno)`
/// (`QPDFSystemError::createWhat`, `libqpdf/QPDFSystemError.cc:12-28`) --
/// not a bare `std::io::Error` `Display` with no operation or path.
#[test]
fn secondary_open_failure_uses_the_qpdf_open_wording_not_a_bare_io_error() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let missing_arg2 = directory.path().join("missing_secondary.pdf");
    let native_error = fs::read(&missing_arg2).expect_err("arg2 fixture must not exist");
    let error_code = native_error.raw_os_error().expect("native error code");
    let native_message = unsafe { CStr::from_ptr(libc::strerror(error_code)) }
        .to_string_lossy()
        .into_owned();
    let expected = format!("open {}: {native_message}\n", missing_arg2.display());

    driver()
        .args([
            "26",
            minimal_pdf(),
            missing_arg2.to_str().expect("utf-8 temp path"),
        ])
        .assert()
        .code(2)
        .stdout("")
        .stderr(expected);
}

/// Test 91 must forward warnings emitted during JSON serialization
/// (`crates/flpdf-qtest-tools/src/driver/test_88_98.rs`): `QPDF::writeJSON`
/// dereferences every object it serializes via `getAllObjects()`
/// (`libqpdf/QPDF_json.cc:900-925`), and a malformed object resolved lazily
/// there still goes through the ordinary `QPDF::warn` path
/// (`libqpdf/QPDF.cc:487-493`), which writes straight to the real process's
/// warn logger. `document_json::write_json` raises the same lazy-resolution
/// warning through this crate's own diagnostics collection, so it must be
/// drained after the call, or the warning silently never reaches stderr.
#[test]
fn json_write_drains_a_lazy_resolution_warning_triggered_during_serialization() {
    let assertion = driver()
        .args(["91", "dict_indirect_value_warning.pdf"])
        .current_dir(test_driver_fixture_dir())
        .assert()
        .code(0);
    let stderr = assertion.get_output().stderr.as_slice();
    assert_eq!(
        stderr,
        b"WARNING: dict_indirect_value_warning.pdf (object 7 0, offset 154): expected endobj\n"
    );
}

// macOS rejects invalid UTF-8 filenames before the driver can open them.
// The missing-path diagnostic below still exercises raw argv bytes there.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn non_utf8_pdf_path_opens_without_panicking() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let mut filename = b"valid-".to_vec();
    filename.push(0xff);
    filename.extend_from_slice(b".pdf");
    let path = directory
        .path()
        .join(std::ffi::OsString::from_vec(filename));
    fs::copy(minimal_pdf(), &path).expect("copy minimal PDF");

    driver()
        .arg("1")
        .arg(&path)
        .assert()
        .code(0)
        .stdout(TEST_1_OUTPUT)
        .stderr("");
}

#[cfg(unix)]
#[test]
fn missing_non_utf8_pdf_path_reports_raw_bytes_and_exit_two() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let mut filename = b"missing-".to_vec();
    filename.push(0xff);
    filename.extend_from_slice(b".pdf");
    let path = directory
        .path()
        .join(std::ffi::OsString::from_vec(filename.clone()));

    let assertion = driver().arg("1").arg(&path).assert().code(2).stdout("");
    let stderr = assertion.get_output().stderr.as_slice();
    assert!(stderr.starts_with(b"open "));
    assert!(stderr
        .windows(filename.len())
        .any(|window| window == filename));
    assert!(!stderr
        .windows(b"panicked at".len())
        .any(|window| window == b"panicked at"));
}
