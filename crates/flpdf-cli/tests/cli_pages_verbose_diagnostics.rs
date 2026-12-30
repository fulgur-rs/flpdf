//! qpdf 11.9.0 differential tests for verbose `--pages` diagnostics.
//!
//! qpdf 12.4.3 changed the order of the page-input lines: the primary input
//! is checked before "selecting --keep-open-files", and every other file is
//! checked right after it is opened. Those stdout expectations are written
//! out from qpdf 12.4.3; stderr is still compared with qpdf 11.9.0.

use assert_cmd::Command;
#[cfg(target_os = "linux")]
use std::ffi::OsString;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output};

#[path = "support/text_newlines.rs"]
mod text_newlines;
use text_newlines::normalize_text_newlines;

const EXPECTED_QPDF_VERSION: &str = "qpdf version 11.9.0";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join(name)
}

fn qpdf_available() -> bool {
    let output = match ProcessCommand::new("qpdf").arg("--version").output() {
        Ok(output) => output,
        Err(error) => {
            if std::env::var_os("CI").is_some() {
                panic!("qpdf 11.9.0 is required on CI: {error}");
            }
            eprintln!("skipping: qpdf 11.9.0 is unavailable: {error}");
            return false;
        }
    };
    let version = String::from_utf8_lossy(&output.stdout);
    if output.status.success() && version.lines().next() == Some(EXPECTED_QPDF_VERSION) {
        return true;
    }
    if std::env::var_os("CI").is_some() {
        panic!(
            "qpdf 11.9.0 is required on CI; found {:?}",
            version.lines().next()
        );
    }
    eprintln!(
        "skipping: qpdf 11.9.0 is required; found {:?}",
        version.lines().next()
    );
    false
}

fn run_qpdf(args: &[String]) -> Output {
    ProcessCommand::new("qpdf")
        .args(args)
        .output()
        .expect("qpdf should spawn")
}

fn run_flpdf(args: &[String]) -> Output {
    Command::cargo_bin("flpdf")
        .expect("flpdf binary should build")
        .env("FLPDF_PROGNAME", "qpdf")
        .args(args)
        .output()
        .expect("flpdf should spawn")
}

#[cfg(target_os = "linux")]
fn run_qpdf_os(args: &[OsString]) -> Output {
    ProcessCommand::new("qpdf")
        .args(args)
        .output()
        .expect("qpdf should spawn")
}

#[cfg(target_os = "linux")]
fn run_flpdf_os(args: &[OsString]) -> Output {
    ProcessCommand::new(assert_cmd::cargo::cargo_bin!("flpdf"))
        .env("FLPDF_PROGNAME", "qpdf")
        .args(args)
        .output()
        .expect("flpdf should spawn")
}
/// Join qpdf 12.4.3 stdout lines, each ended by a newline.
fn qpdf12_stdout(lines: &[String]) -> Vec<u8> {
    let mut stdout = Vec::new();
    for line in lines {
        stdout.extend_from_slice(line.as_bytes());
        stdout.push(b'\n');
    }
    stdout
}

fn assert_success(output: &Output, label: &str) {
    assert!(
        output.status.success(),
        "{label} failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn verbose_pages_multi_source_diagnostics_match_qpdf() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = fixture("three-page.pdf");
    let secondary = fixture("inherited-resources-one-page.pdf");
    let output = temp.path().join("pages.pdf");
    let args = vec![
        "--verbose".to_owned(),
        "--static-id".to_owned(),
        primary.to_str().unwrap().to_owned(),
        "--pages".to_owned(),
        primary.to_str().unwrap().to_owned(),
        "1".to_owned(),
        secondary.to_str().unwrap().to_owned(),
        "--".to_owned(),
        output.to_str().unwrap().to_owned(),
    ];

    let qpdf = run_qpdf(&args);
    assert_success(&qpdf, "qpdf verbose multi-source pages");
    let flpdf = run_flpdf(&args);
    assert_success(&flpdf, "flpdf verbose multi-source pages");

    let (p, s) = (primary.to_str().unwrap(), secondary.to_str().unwrap());
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        qpdf12_stdout(&[
            format!("qpdf: {p}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
            "qpdf: selecting --keep-open-files=y".to_owned(),
            format!("qpdf: processing {s}"),
            format!("qpdf: {s}: checking for shared resources"),
            "  found resources in non-leaf page node 2 0".to_owned(),
            "qpdf: removing unreferenced pages from primary input".to_owned(),
            format!("qpdf: adding pages from {p}"),
            format!("qpdf: adding pages from {s}"),
            format!("qpdf: wrote file {}", output.to_str().unwrap()),
        ]),
        "verbose multi-source --pages stdout must match qpdf 12.4.3"
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "verbose multi-source --pages stderr must match qpdf"
    );

    let normalized_qpdf_stdout = normalize_text_newlines(&qpdf.stdout);
    let stdout = String::from_utf8_lossy(&normalized_qpdf_stdout);
    let secondary_path = secondary.to_str().unwrap();
    assert!(
        stdout.contains(&format!(
            "qpdf: {secondary_path}: checking for shared resources\n  found resources in non-leaf page node"
        )),
        "qpdf must report the real shared-resource finding: {stdout:?}"
    );
    assert!(
        stdout.contains(&format!(
            "qpdf: {primary_path}: checking for shared resources\nqpdf: no shared resources found",
            primary_path = primary.to_str().unwrap()
        )),
        "qpdf must report the primary preflight: {stdout:?}"
    );
}

#[test]
fn verbose_pages_single_source_reports_the_real_preflight() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let input = fixture("inherited-resources-one-page.pdf");
    let output = temp.path().join("single.pdf");
    let input = input.to_str().unwrap().to_owned();
    let output = output.to_str().unwrap().to_owned();
    let args = vec![
        "--verbose".to_owned(),
        "--static-id".to_owned(),
        input.clone(),
        "--pages".to_owned(),
        input.clone(),
        "1".to_owned(),
        "--".to_owned(),
        output,
    ];

    let qpdf = run_qpdf(&args);
    assert_success(&qpdf, "qpdf verbose single-source pages");
    let flpdf = run_flpdf(&args);
    assert_success(&flpdf, "flpdf verbose single-source pages");

    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        qpdf12_stdout(&[
            format!("qpdf: {input}: checking for shared resources"),
            "  found resources in non-leaf page node 2 0".to_owned(),
            "qpdf: selecting --keep-open-files=y".to_owned(),
            "qpdf: removing unreferenced pages from primary input".to_owned(),
            format!("qpdf: adding pages from {input}"),
            format!("qpdf: wrote file {}", args.last().unwrap()),
        ]),
        "verbose single-source --pages stdout must match qpdf 12.4.3"
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "verbose single-source --pages stderr must match qpdf"
    );
}

#[test]
fn verbose_pages_overlay_diagnostics_match_qpdf() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = fixture("three-page.pdf");
    let overlay = fixture("one-page.pdf");
    let output = temp.path().join("pages-overlay.pdf");
    let args = vec![
        "--verbose".to_owned(),
        "--static-id".to_owned(),
        primary.to_str().unwrap().to_owned(),
        "--overlay".to_owned(),
        overlay.to_str().unwrap().to_owned(),
        "--".to_owned(),
        "--pages".to_owned(),
        ".".to_owned(),
        "1-2".to_owned(),
        "--".to_owned(),
        output.to_str().unwrap().to_owned(),
    ];

    let qpdf = run_qpdf(&args);
    assert_success(&qpdf, "qpdf verbose pages overlay");
    let flpdf = run_flpdf(&args);
    assert_success(&flpdf, "flpdf verbose pages overlay");

    let (p, o) = (primary.to_str().unwrap(), overlay.to_str().unwrap());
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        qpdf12_stdout(&[
            format!("qpdf: {p}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
            "qpdf: selecting --keep-open-files=y".to_owned(),
            "qpdf: removing unreferenced pages from primary input".to_owned(),
            format!("qpdf: adding pages from {p}"),
            "qpdf: processing underlay/overlay".to_owned(),
            "  page 1".to_owned(),
            format!("    {o} overlay 1"),
            "  page 2".to_owned(),
            format!("qpdf: wrote file {}", output.to_str().unwrap()),
        ]),
        "verbose --pages --overlay stdout must match qpdf 12.4.3"
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "verbose --pages --overlay stderr must match qpdf"
    );
}

#[test]
fn verbose_pages_split_reports_merge_and_split_preflights_like_qpdf() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = fixture("three-page.pdf");
    let secondary = fixture("inherited-resources-one-page.pdf");
    let output = temp.path().join("pages-%d.pdf");
    let args = vec![
        "--verbose".to_owned(),
        "--static-id".to_owned(),
        primary.to_str().unwrap().to_owned(),
        "--pages".to_owned(),
        primary.to_str().unwrap().to_owned(),
        "1".to_owned(),
        secondary.to_str().unwrap().to_owned(),
        "--".to_owned(),
        "--split-pages=1".to_owned(),
        output.to_str().unwrap().to_owned(),
    ];

    let qpdf = run_qpdf(&args);
    assert_success(&qpdf, "qpdf verbose pages then split-pages");
    let flpdf = run_flpdf(&args);
    assert_success(&flpdf, "flpdf verbose pages then split-pages");

    let (p, s) = (primary.to_str().unwrap(), secondary.to_str().unwrap());
    let chunk = |n: usize| {
        temp.path()
            .join(format!("pages-{n}.pdf"))
            .to_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        qpdf12_stdout(&[
            format!("qpdf: {p}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
            "qpdf: selecting --keep-open-files=y".to_owned(),
            format!("qpdf: processing {s}"),
            format!("qpdf: {s}: checking for shared resources"),
            "  found resources in non-leaf page node 2 0".to_owned(),
            "qpdf: removing unreferenced pages from primary input".to_owned(),
            format!("qpdf: adding pages from {p}"),
            format!("qpdf: adding pages from {s}"),
            format!("qpdf: {p}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
            format!("qpdf: wrote file {}", chunk(1)),
            format!("qpdf: wrote file {}", chunk(2)),
        ]),
        "verbose --pages --split-pages stdout must match qpdf 12.4.3"
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "verbose --pages --split-pages stderr must match qpdf"
    );
}

#[test]
fn rewrite_pages_split_keeps_write_time_password_notice_after_split_preflight() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = fixture("three-page.pdf");
    let output = temp.path().join("rewrite-pages-%d.pdf");
    let primary = primary.to_str().unwrap().to_owned();
    let output = output.to_str().unwrap().to_owned();
    let qpdf_args = vec![
        "--verbose".to_owned(),
        "--allow-weak-crypto".to_owned(),
        "--encrypt".to_owned(),
        "café".to_owned(),
        "owner".to_owned(),
        "128".to_owned(),
        "--".to_owned(),
        primary.clone(),
        "--pages".to_owned(),
        primary.clone(),
        "1".to_owned(),
        "--".to_owned(),
        "--split-pages=1".to_owned(),
        output.clone(),
    ];
    let mut flpdf_args = Vec::<String>::new();
    flpdf_args.extend(qpdf_args.iter().cloned());

    let qpdf = run_qpdf(&qpdf_args);
    assert_success(&qpdf, "qpdf rewrite-equivalent pages then split-pages");
    let flpdf = run_flpdf(&flpdf_args);
    assert_success(&flpdf, "flpdf rewrite pages then split-pages");

    let without_destination = |bytes: &[u8]| {
        String::from_utf8_lossy(&normalize_text_newlines(bytes))
            .lines()
            .filter(|line| !line.contains(": wrote file "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        without_destination(&flpdf.stdout),
        [
            format!("qpdf: {primary}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
            "qpdf: selecting --keep-open-files=y".to_owned(),
            "qpdf: removing unreferenced pages from primary input".to_owned(),
            format!("qpdf: adding pages from {primary}"),
            format!("qpdf: {primary}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
            "qpdf: automatically converting Unicode password to single-byte encoding as required for 40-bit or 128-bit encryption".to_owned(),
        ],
        "rewrite --pages --split-pages stdout must keep qpdf 12.4.3's write-time notice order"
    );
    for stdout in [&qpdf.stdout, &flpdf.stdout] {
        assert!(
            String::from_utf8_lossy(stdout).contains("rewrite-pages-1.pdf"),
            "split output report must name the generated chunk: {:?}",
            String::from_utf8_lossy(stdout)
        );
    }
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "rewrite --pages --split-pages stderr must match qpdf"
    );
}

#[test]
fn rewrite_pages_split_opens_output_before_weak_crypto_validation() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let input = fixture("three-page.pdf");
    let output = temp.path().join("missing-directory").join("pages-%d.pdf");
    let input = input.to_str().unwrap().to_owned();
    let output = output.to_str().unwrap().to_owned();
    let qpdf_args = vec![
        "--encrypt".to_owned(),
        "user".to_owned(),
        "owner".to_owned(),
        "128".to_owned(),
        "--".to_owned(),
        input.clone(),
        "--pages".to_owned(),
        input.clone(),
        "1".to_owned(),
        "--".to_owned(),
        "--split-pages=1".to_owned(),
        output,
    ];
    let mut flpdf_args = Vec::<String>::new();
    flpdf_args.extend(qpdf_args.iter().cloned());

    let qpdf = run_qpdf(&qpdf_args);
    let flpdf = run_flpdf(&flpdf_args);

    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        normalize_text_newlines(&qpdf.stdout),
        "output-open failure must not emit split diagnostics"
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "output-open failure must precede qpdf's weak-crypto validation"
    );
    assert!(!String::from_utf8_lossy(&flpdf.stderr).contains("weak cryptographic algorithm"));
}

#[test]
fn rewrite_pages_ordinary_output_opens_before_weak_crypto_validation() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let input = fixture("three-page.pdf");
    let output = temp.path().join("missing-directory").join("ordinary.pdf");
    let input = input.to_str().unwrap().to_owned();
    let output = output.to_str().unwrap().to_owned();
    let qpdf_args = vec![
        "--encrypt".to_owned(),
        "user".to_owned(),
        "owner".to_owned(),
        "128".to_owned(),
        "--".to_owned(),
        input.clone(),
        "--pages".to_owned(),
        input.clone(),
        "1".to_owned(),
        "--".to_owned(),
        output,
    ];
    let mut flpdf_args = Vec::<String>::new();
    flpdf_args.extend(qpdf_args.iter().cloned());

    let qpdf = run_qpdf(&qpdf_args);
    let flpdf = run_flpdf(&flpdf_args);

    assert_eq!(flpdf.status.code(), qpdf.status.code());
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        normalize_text_newlines(&qpdf.stdout),
        "ordinary output-open failure must not emit writer diagnostics"
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "ordinary output-open failure must precede qpdf's weak-crypto validation"
    );
    assert!(!String::from_utf8_lossy(&flpdf.stderr).contains("weak cryptographic algorithm"));
}

#[cfg(target_os = "linux")]
#[test]
fn verbose_pages_preserves_non_utf8_source_and_output_path_bytes() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp
        .path()
        .join(OsString::from_vec(b"primary-\xff.pdf".to_vec()));
    let secondary = temp
        .path()
        .join(OsString::from_vec(b"secondary-\xfe.pdf".to_vec()));
    let output = temp
        .path()
        .join(OsString::from_vec(b"output-\xfd.pdf".to_vec()));
    std::fs::copy(fixture("three-page.pdf"), &primary).expect("copy primary fixture");
    std::fs::copy(fixture("inherited-resources-one-page.pdf"), &secondary)
        .expect("copy secondary fixture");

    let args = vec![
        OsString::from("--verbose"),
        OsString::from("--static-id"),
        primary.as_os_str().to_os_string(),
        OsString::from("--pages"),
        primary.as_os_str().to_os_string(),
        OsString::from("1"),
        secondary.as_os_str().to_os_string(),
        OsString::from("--"),
        output.as_os_str().to_os_string(),
    ];

    let qpdf = run_qpdf_os(&args);
    assert_success(&qpdf, "qpdf verbose non-UTF-8 pages");
    let flpdf = run_flpdf_os(&args);
    assert_success(&flpdf, "flpdf verbose non-UTF-8 pages");

    let line = |parts: &[&[u8]]| {
        let mut line = parts.concat();
        line.push(b'\n');
        line
    };
    let (p, s, o) = (
        primary.as_os_str().as_encoded_bytes(),
        secondary.as_os_str().as_encoded_bytes(),
        output.as_os_str().as_encoded_bytes(),
    );
    let expected = [
        line(&[b"qpdf: ", p, b": checking for shared resources"]),
        line(&[b"qpdf: no shared resources found"]),
        line(&[b"qpdf: selecting --keep-open-files=y"]),
        line(&[b"qpdf: processing ", s]),
        line(&[b"qpdf: ", s, b": checking for shared resources"]),
        line(&[b"  found resources in non-leaf page node 2 0"]),
        line(&[b"qpdf: removing unreferenced pages from primary input"]),
        line(&[b"qpdf: adding pages from ", p]),
        line(&[b"qpdf: adding pages from ", s]),
        line(&[b"qpdf: wrote file ", o]),
    ]
    .concat();
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        expected,
        "verbose non-UTF-8 --pages stdout must preserve raw path bytes"
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "verbose non-UTF-8 --pages stderr must match qpdf"
    );
    assert!(
        qpdf.stdout
            .windows(b"output-\xfd.pdf".len())
            .any(|window| window == b"output-\xfd.pdf"),
        "qpdf output must contain the raw output path bytes: {:?}",
        qpdf.stdout
    );
}

#[test]
fn verbose_empty_pages_source_preflights_match_qpdf() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let first = fixture("three-page.pdf");
    let second = fixture("inherited-resources-one-page.pdf");
    let output = temp.path().join("empty-pages.pdf");
    let args = vec![
        "--verbose".to_owned(),
        "--static-id".to_owned(),
        "--empty".to_owned(),
        "--pages".to_owned(),
        first.to_str().unwrap().to_owned(),
        "1".to_owned(),
        second.to_str().unwrap().to_owned(),
        "1".to_owned(),
        "--".to_owned(),
        output.to_str().unwrap().to_owned(),
    ];

    let qpdf = run_qpdf(&args);
    assert_success(&qpdf, "qpdf verbose empty pages");
    let flpdf = run_flpdf(&args);
    assert_success(&flpdf, "flpdf verbose empty pages");

    let (f, s) = (first.to_str().unwrap(), second.to_str().unwrap());
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        qpdf12_stdout(&[
            "qpdf: empty PDF: checking for shared resources".to_owned(),
            "qpdf: no shared resources found".to_owned(),
            "qpdf: selecting --keep-open-files=y".to_owned(),
            format!("qpdf: processing {s}"),
            format!("qpdf: {s}: checking for shared resources"),
            "  found resources in non-leaf page node 2 0".to_owned(),
            format!("qpdf: processing {f}"),
            format!("qpdf: {f}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
            "qpdf: removing unreferenced pages from primary input".to_owned(),
            format!("qpdf: adding pages from {f}"),
            format!("qpdf: adding pages from {s}"),
            format!("qpdf: wrote file {}", output.to_str().unwrap()),
        ]),
        "verbose --empty --pages stdout must match qpdf 12.4.3"
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        normalize_text_newlines(&qpdf.stderr),
        "verbose --empty --pages stderr must match qpdf"
    );
}

#[test]
fn empty_pages_repeated_collated_sources_match_qpdf() {
    if !qpdf_available() {
        return;
    }

    let temp = tempfile::tempdir().expect("temporary empty-pages directory");
    let first = fixture("three-page.pdf");
    let second = fixture("inherited-resources-one-page.pdf");
    let output = temp.path().join("empty-pages-qdf.pdf");
    let first = first.to_str().unwrap().to_owned();
    let second = second.to_str().unwrap().to_owned();
    let output = output.to_str().unwrap().to_owned();

    // The repeated first source exercises qpdf's literal source identity and
    // the collate grouping; verbose source-preflight stdout/stderr parity for
    // the inherited-resource source is covered by
    // `verbose_empty_pages_source_preflights_match_qpdf`.
    // --qdf and --static-id exercise writer configuration without comparing
    // serializer-specific bytes.
    let qpdf_args = vec![
        "--verbose".to_owned(),
        "--static-id".to_owned(),
        "--qdf".to_owned(),
        "--collate=2".to_owned(),
        "--empty".to_owned(),
        "--pages".to_owned(),
        first.clone(),
        "1".to_owned(),
        second.clone(),
        "1".to_owned(),
        first.clone(),
        "2".to_owned(),
        "--".to_owned(),
        output.clone(),
    ];
    let qpdf = run_qpdf(&qpdf_args);
    assert_success(&qpdf, "qpdf repeated/collated empty pages");
    let qpdf_pages = run_qpdf(&["--show-pages".to_owned(), output.clone()]);
    assert_success(&qpdf_pages, "qpdf repeated/collated empty-pages output");

    let flpdf = run_flpdf(&qpdf_args);
    assert_success(&flpdf, "flpdf repeated/collated empty pages");
    let flpdf_pages = run_qpdf(&["--show-pages".to_owned(), output]);
    assert_success(&flpdf_pages, "flpdf repeated/collated empty-pages output");

    assert_eq!(
        normalize_text_newlines(&flpdf_pages.stdout),
        normalize_text_newlines(&qpdf_pages.stdout),
        "--empty --pages repeated/collated page layout must match qpdf"
    );
}

#[test]
fn page_ranges_are_parsed_as_each_file_is_opened_like_qpdf12() {
    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = fixture("three-page.pdf");
    // Both page files live in one directory so the map order is a-, then b-.
    let bad = temp.path().join("a-one-page.pdf");
    std::fs::copy(fixture("one-page.pdf"), &bad).expect("copy page fixture");
    let later = temp.path().join("b-missing.pdf");
    let (p, b, l) = (
        primary.to_str().unwrap(),
        bad.to_str().unwrap(),
        later.to_str().unwrap(),
    );
    let args = vec![
        "--verbose".to_owned(),
        p.to_owned(),
        "--pages".to_owned(),
        b.to_owned(),
        "1-5".to_owned(),
        l.to_owned(),
        "--".to_owned(),
        temp.path().join("out.pdf").to_str().unwrap().to_owned(),
    ];

    let flpdf = run_flpdf(&args);
    assert_eq!(flpdf.status.code(), Some(2));
    // qpdf 12.4.3 opens a-one-page.pdf, checks it and parses its range before
    // it opens the later file, so the range error wins over the missing file.
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        qpdf12_stdout(&[
            format!("qpdf: {p}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
            "qpdf: selecting --keep-open-files=y".to_owned(),
            format!("qpdf: processing {b}"),
            format!("qpdf: {b}: checking for shared resources"),
            "qpdf: no shared resources found".to_owned(),
        ]),
    );
    assert_eq!(
        normalize_text_newlines(&flpdf.stderr),
        qpdf12_stdout(&[format!(
            "qpdf: parsing numeric range for {b}: error at * in numeric range *1-5: number 5 out of range"
        )]),
    );
}

/// One page object listed twice in `/Kids`, with an indirect `/Resources`
/// that holds a font the content never uses.
fn duplicate_leaf_pdf() -> Vec<u8> {
    let content: &[u8] = b"BT /F1 12 Tf 72 720 Td (Hi) Tj ET";
    let bodies: [&[u8]; 7] = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources 4 0 R /Contents 5 0 R >>",
        b"<< /Font << /F1 6 0 R /F2 7 0 R >> >>",
        b"",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>",
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(pdf.len());
        let number = index + 1;
        if number == 5 {
            pdf.extend_from_slice(
                format!("5 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
            );
            pdf.extend_from_slice(content);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");
        } else {
            pdf.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 8\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

#[test]
fn shared_resource_check_sees_the_repaired_page_list_like_qpdf12() {
    let temp = tempfile::tempdir().expect("temporary directory");
    let input = temp.path().join("dup.pdf");
    std::fs::write(&input, duplicate_leaf_pdf()).expect("write duplicate-leaf PDF");
    let output = temp.path().join("out.pdf");
    let (i, o) = (input.to_str().unwrap(), output.to_str().unwrap());
    let args: Vec<String> = [
        "--verbose",
        "--qdf",
        "--static-id",
        i,
        "--pages",
        ".",
        "1",
        "--",
        o,
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();

    let flpdf = run_flpdf(&args);
    assert_eq!(flpdf.status.code(), Some(3));
    // qpdf 12.4.3 `Input::initialize` repairs the page tree before the
    // resource check, so the copied leaf (object 8) shares /Resources 4 0.
    assert_eq!(
        normalize_text_newlines(&flpdf.stdout),
        qpdf12_stdout(&[
            format!("qpdf: {i}: checking for shared resources"),
            "  found shared resources in leaf node 8 0: 4 0".to_owned(),
            "qpdf: selecting --keep-open-files=y".to_owned(),
            "qpdf: removing unreferenced pages from primary input".to_owned(),
            format!("qpdf: adding pages from {i}"),
            format!("qpdf: wrote file {o}"),
        ]),
    );
    let written = std::fs::read(&output).expect("read output");
    assert!(
        !written.windows(7).any(|window| window == b"Courier"),
        "the unused /F2 font must be removed"
    );
}
