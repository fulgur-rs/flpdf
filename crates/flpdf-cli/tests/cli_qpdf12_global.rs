//! qpdf 12.4.3 parity for the `--global` options.
//!
//! Each `<name>.args` in `tests/fixtures/qpdf12-global` holds one command
//! line; `<name>.out` holds qpdf 12.4.3's exit code, stdout and stderr for it
//! (see the fixture's `generate.py`).

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf12-global")
}

fn run_like_qpdf(name: &str) {
    let dir = fixture_dir();
    let args = std::fs::read_to_string(dir.join(format!("{name}.args"))).expect("arguments");
    let expected = std::fs::read(dir.join(format!("{name}.out"))).expect("expected output");
    let scratch = tempfile::tempdir().expect("scratch directory");
    for input in ["global.pdf", "global_damaged.pdf", "two-filters.pdf"] {
        std::fs::copy(dir.join(input), scratch.path().join(input)).expect("copy input");
    }
    let output = Command::cargo_bin("flpdf")
        .expect("flpdf should build")
        .current_dir(scratch.path())
        .args(args.lines())
        .output()
        .expect("flpdf should spawn");
    let mut actual = format!("{}\n", output.status.code().expect("exit code")).into_bytes();
    // Windows consoles may add CRs; qpdf's expected output has none.
    actual.extend_from_slice(
        String::from_utf8(output.stdout)
            .expect("UTF-8 stdout")
            .replace("\r\n", "\n")
            .as_bytes(),
    );
    let stderr = String::from_utf8(output.stderr)
        .expect("UTF-8 stderr")
        .replace("\r\n", "\n");
    for line in stderr.split_inclusive('\n') {
        match line.strip_prefix("flpdf: ") {
            Some(rest) => {
                actual.extend_from_slice(b"qpdf: ");
                actual.extend_from_slice(rest.as_bytes());
            }
            None => actual.extend_from_slice(line.as_bytes()),
        }
    }
    assert_eq!(
        String::from_utf8_lossy(&actual),
        String::from_utf8_lossy(&expected),
        "{name}"
    );
}

macro_rules! cases {
    ($($test:ident => $name:literal,)*) => {
        $(
            #[test]
            fn $test() {
                run_like_qpdf($name);
            }
        )*

        #[test]
        fn every_case_has_a_test() {
            let mut names: Vec<String> = std::fs::read_dir(fixture_dir())
                .expect("fixture dir")
                .filter_map(|entry| {
                    let name = entry.expect("entry").file_name().into_string().unwrap();
                    name.strip_suffix(".args").map(str::to_owned)
                })
                .collect();
            names.sort();
            let mut tested = vec![$($name.to_owned()),*];
            tested.sort();
            assert_eq!(names, tested);
        }
    };
}

cases! {
    parser_max_nesting => "parser-max-nesting",
    parser_max_errors => "parser-max-errors",
    parser_max_container_size => "parser-max-container-size",
    parser_max_container_size_damaged => "parser-max-container-size-damaged",
    no_default_limits => "no-default-limits",
    max_stream_filters_exceeded => "max-stream-filters-exceeded",
    max_stream_filters_within => "max-stream-filters-within",
    missing_value => "missing-value",
    not_a_number => "not-a-number",
    negative => "negative",
    too_large => "too-large",
    overflow => "overflow",
    trailing_text => "trailing-text",
    sign_and_space => "sign-and-space",
    unknown_option => "unknown-option",
    positional => "positional",
}
