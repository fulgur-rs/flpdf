//! Linearized layouts compared with qpdf 12.4.3 output
//! (`tests/fixtures/qpdf12-linearize-layouts`).

use assert_cmd::Command;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/qpdf12-linearize-layouts")
        .join(name)
}

fn strip_cr(bytes: Vec<u8>) -> Vec<u8> {
    bytes.into_iter().filter(|&byte| byte != b'\r').collect()
}

fn assert_matches_qpdf12(name: &str, mode: &str) {
    let tempdir = tempfile::tempdir().unwrap();
    std::fs::copy(
        fixture(&format!("{name}.pdf")),
        tempdir.path().join("input.pdf"),
    )
    .unwrap();
    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .current_dir(tempdir.path())
        .env("FLPDF_PROGNAME", "qpdf")
        .args([
            "--static-id",
            "--linearize",
            &format!("--object-streams={mode}"),
            "input.pdf",
            "output.pdf",
        ])
        .output()
        .unwrap();
    let expected_exit: i32 = std::fs::read_to_string(fixture(&format!("{name}.exit")))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(output.status.code(), Some(expected_exit), "{name}");
    assert_eq!(
        String::from_utf8_lossy(&strip_cr(output.stderr)),
        String::from_utf8_lossy(&strip_cr(
            std::fs::read(fixture(&format!("{name}.stderr"))).unwrap()
        )),
        "{name} stderr"
    );
    // The hint stream (and in generate mode the object streams) are
    // DEFLATE-compressed, so the bytes match qpdf only with the zlib backend.
    if !cfg!(feature = "qpdf-zlib-compat") {
        return;
    }
    assert!(
        std::fs::read(tempdir.path().join("output.pdf")).unwrap()
            == std::fs::read(fixture(&format!("{name}.out.pdf"))).unwrap(),
        "{name} output must match qpdf 12.4.3"
    );
}

#[test]
fn direct_outlines_start_the_outline_hint_at_the_first_item() {
    assert_matches_qpdf12("linearize-direct-outlines", "disable");
}

#[test]
fn trailer_without_size_leaves_size_out_of_the_first_page_xref_stream() {
    assert_matches_qpdf12("linearize-trailer-without-size", "generate");
}

#[test]
fn outlines_in_a_preserved_object_stream_join_the_first_page_under_useoutlines() {
    assert_matches_qpdf12("linearize-useoutlines-objstm", "preserve");
}

#[test]
fn a_generated_outline_object_stream_joins_the_first_page_under_useoutlines() {
    assert_matches_qpdf12("linearize-many-outlines-objstm", "generate");
}
