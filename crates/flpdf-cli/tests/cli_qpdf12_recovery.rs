//! qpdf 12.4.3 parity for damaged cross-reference streams, object streams
//! and reconstructed files.
//!
//! Each fixture in `tests/fixtures/qpdf12-recovery` comes with the exit
//! code, stdout and stderr of qpdf 12.4.3's `--check` on it.

use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/qpdf12-recovery")
}

fn check_like_qpdf(name: &str) {
    let dir = fixture_dir();
    let expected = std::fs::read(dir.join(format!("{name}.out"))).expect("expected output");
    let output = Command::cargo_bin("flpdf")
        .expect("flpdf should build")
        .current_dir(&dir)
        .args(["--check", &format!("{name}.pdf")])
        .output()
        .expect("flpdf should spawn");
    let mut actual = format!("{}\n", output.status.code().expect("exit code")).into_bytes();
    actual.extend_from_slice(
        String::from_utf8(output.stdout)
            .expect("UTF-8 stdout")
            .replace("\r\n", "\n")
            .as_bytes(),
    );
    // Windows consoles may add CRs; qpdf's expected output has none.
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
                check_like_qpdf($name);
            }
        )*

        #[test]
        fn every_fixture_has_a_test() {
            let mut names: Vec<String> = std::fs::read_dir(fixture_dir())
                .expect("fixture dir")
                .filter_map(|entry| {
                    let name = entry.expect("entry").file_name().into_string().unwrap();
                    name.strip_suffix(".pdf").map(str::to_owned)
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
    late_startxref_past_end => "late-startxref-past-end",
    reconstruct_unparsable_xref_stream => "reconstruct-unparsable-xref-stream",
    late_startxref => "late-startxref",
    late_startxref_catalog_without_type => "late-startxref-catalog-without-type",
    late_startxref_pages_not_dictionary => "late-startxref-pages-not-dictionary",
    late_startxref_no_root => "late-startxref-no-root",
    late_startxref_zero => "late-startxref-zero",
    late_startxref_negative => "late-startxref-negative",
    late_startxref_overflow => "late-startxref-overflow",
    late_startxref_not_xref => "late-startxref-not-xref",
    late_startxref_before_last_object => "late-startxref-before-last-object",
    xref_w_short => "xref-w-short",
    xref_w_negative => "xref-w-negative",
    xref_w_too_large => "xref-w-too-large",
    xref_w_zero => "xref-w-zero",
    xref_size_negative => "xref-size-negative",
    xref_size_too_large => "xref-size-too-large",
    xref_index_odd => "xref-index-odd",
    xref_index_not_integer => "xref-index-not-integer",
    xref_index_zero_count => "xref-index-zero-count",
    xref_index_too_many => "xref-index-too-many",
    xref_index_negative_id => "xref-index-negative-id",
    xref_index_large_id => "xref-index-large-id",
    xref_index_not_array => "xref-index-not-array",
    xref_self_referential_objstm => "xref-self-referential-objstm",
    xref_objstm_id_too_large => "xref-objstm-id-too-large",
    objstm_contains_itself => "objstm-contains-itself",
    objstm_invalid_id => "objstm-invalid-id",
    objstm_offset_not_increasing => "objstm-offset-not-increasing",
    objstm_negative_first => "objstm-negative-first",
    reconstruct_no_trailer => "reconstruct-no-trailer",
    reconstruct_trailer_without_root => "reconstruct-trailer-without-root",
    reconstruct_impossibly_large_id => "reconstruct-impossibly-large-id",
    reconstruct_too_many_large_ids => "reconstruct-too-many-large-ids",
    reconstruct_long_token => "reconstruct-long-token",
    xref_w_implicit_type => "xref-w-implicit-type",
    xref_deleted_by_newer_section => "xref-deleted-by-newer-section",
    xref_entry_id_too_large => "xref-entry-id-too-large",
    reconstruct_two_xref_candidates => "reconstruct-two-xref-candidates",
    objstm_id_too_large => "objstm-id-too-large",
    reconstruct_candidate_prev_fails => "reconstruct-candidate-prev-fails",
    reconstruct_too_many_object_warnings => "reconstruct-too-many-object-warnings",
    reconstruct_too_many_before_xref_candidate => "reconstruct-too-many-before-xref-candidate",
    pages_reconstructed_too_many_kid_errors => "pages-reconstructed-too-many-kid-errors",
    pages_shared_kids_array => "pages-shared-kids-array",
    pages_reconstructed_too_many_warnings => "pages-reconstructed-too-many-warnings",
    classic_prev_negative => "classic-prev-negative",
    xref_stream_prev_negative => "xref-stream-prev-negative",
    xref_stream_prev_not_integer => "xref-stream-prev-not-integer",
    outlines_child_sibling_loop => "outlines-child-sibling-loop",
    outlines_top_level_item_seen_as_child => "outlines-top-level-item-seen-as-child",
    outlines_direct_child => "outlines-direct-child",
    outlines_child_loops_to_ancestor => "outlines-child-loops-to-ancestor",
}
