//! End-to-end `--pages` article-thread bead `/P` drop parity with qpdf.
//!
//! Drives the subset pipeline in the production order used by
//! `run_page_extraction` (`rebuild_page_tree` -> `remap_outline_and_dests` ->
//! `drop_struct_elem_dangling_pg` -> `drop_thread_bead_dangling_p` ->
//! `Job::prune_after_subset` -> `prune_acroform_after_subset` -> inspection) and
//! asserts the qpdf 11.9.0 behaviour for the structural-reference *drop* family:
//! a bead whose `/P` points at a removed page has the `/P` key dropped (not
//! nulled), the bead and its ring links are kept, and the page — once
//! unreferenced — is omitted by the writer. This is the opposite of the
//! annotation/outline null-out family, where the reference is kept verbatim and
//! the page object becomes `null`.

use flpdf::job::{Job, JobExitCode};
use flpdf::{
    extract_pages, rebuild_page_tree, ObjectHandle, ObjectRef, Pdf, RemoveUnreferencedResources,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Cursor};

/// 3-page document with one article thread.
///
/// Pages: 3=p1, 4=p2, 5=p3, each carrying a `/B` bead array. Catalog
/// `/Threads [10 0 R]`; thread 10's `/F` is bead 11. The bead ring is
/// 11→12→13 (via `/N`): bead 11 on p1, bead 12 on p2, bead 13 on p3. Page 2's
/// only non-page-tree reference is bead 12's `/P`.
fn build_fixture() -> Vec<u8> {
    build_fixture_inner(true)
}

/// Like [`build_fixture`] but with no catalog `/Threads`, so the bead ring is
/// reachable only through the surviving pages' `/B` arrays.
fn build_fixture_b_only() -> Vec<u8> {
    build_fixture_inner(false)
}

fn build_fixture_inner(with_threads: bool) -> Vec<u8> {
    let mut objs: BTreeMap<u32, String> = BTreeMap::new();
    let catalog = if with_threads {
        "<< /Type /Catalog /Pages 2 0 R /Threads [10 0 R] >>"
    } else {
        "<< /Type /Catalog /Pages 2 0 R >>"
    };
    objs.insert(1, catalog.into());
    objs.insert(
        2,
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".into(),
    );
    objs.insert(
        3,
        "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /B [11 0 R] >>"
            .into(),
    );
    objs.insert(
        4,
        "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /B [12 0 R] \
         /Secret (UNREFERENCED_PAGE2) >>"
            .into(),
    );
    objs.insert(
        5,
        "<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /B [13 0 R] >>"
            .into(),
    );
    objs.insert(10, "<< /Type /Thread /F 11 0 R >>".into());
    objs.insert(
        11,
        "<< /Type /Bead /T 10 0 R /N 12 0 R /V 13 0 R /P 3 0 R /R [0 0 100 100] >>".into(),
    );
    objs.insert(
        12,
        "<< /Type /Bead /T 10 0 R /N 13 0 R /V 11 0 R /P 4 0 R /R [0 0 100 100] >>".into(),
    );
    objs.insert(
        13,
        "<< /Type /Bead /T 10 0 R /N 11 0 R /V 12 0 R /P 5 0 R /R [0 0 100 100] >>".into(),
    );

    let mut raw: Vec<u8> = b"%PDF-1.5\n".to_vec();
    let mut offs: BTreeMap<u32, usize> = BTreeMap::new();
    for (n, body) in &objs {
        offs.insert(*n, raw.len());
        raw.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let max_num = *objs.keys().max().unwrap();
    let xref_pos = raw.len();
    raw.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", max_num + 1).as_bytes());
    for i in 1..=max_num {
        if let Some(&off) = offs.get(&i) {
            raw.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        } else {
            raw.extend_from_slice(b"0000000000 65535 f \n");
        }
    }
    raw.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            max_num + 1
        )
        .as_bytes(),
    );
    raw
}

fn run_subset(pages: &[ObjectRef]) -> Pdf<Cursor<Vec<u8>>> {
    run_subset_bytes(build_fixture(), pages)
}

fn run_subset_bytes(bytes: Vec<u8>, pages: &[ObjectRef]) -> Pdf<Cursor<Vec<u8>>> {
    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("open fixture");
    let result = rebuild_page_tree(&mut pdf, pages).expect("rebuild");
    Job::complete_in_place_page_selection(&mut pdf, &result, RemoveUnreferencedResources::Yes)
        .expect("complete in-place page selection");
    pdf
}

fn assert_unreferenced_page_is_omitted_by_writer(pdf: &mut Pdf<Cursor<Vec<u8>>>) {
    let mut out = Vec::new();
    write_default(pdf, &mut out).expect("write subset");
    assert!(
        !out.windows(b"UNREFERENCED_PAGE2".len())
            .any(|window| window == b"UNREFERENCED_PAGE2"),
        "writer must omit the unreferenced page 2"
    );
    let mut written = Pdf::open(Cursor::new(out)).expect("reopen subset");
    assert_eq!(
        common::raw_page_count(&mut written).unwrap(),
        2,
        "writer output must retain only the selected pages"
    );
}

#[test]
fn qpdf_job_in_place_page_selection_drops_dangling_bead_p() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let input = tempdir.path().join("thread-input.pdf");
    let output = tempdir.path().join("thread-output.pdf");
    std::fs::write(&input, build_fixture()).expect("write thread fixture");
    let json = serde_json::json!({
        "inputFile": input,
        "outputFile": output,
        "pages": [{"file": ".", "range": "1,3"}],
        "removeUnreferencedResources": "yes"
    })
    .to_string();

    let mut job = Job::new();
    job.initialize_from_json(&json)
        .expect("initialize the qpdf-shaped page job");
    assert_eq!(
        job.run().expect("run the qpdf-shaped page job"),
        JobExitCode::Success
    );

    let mut pdf = Pdf::open(BufReader::new(File::open(output).expect("open output")))
        .expect("reopen qpdf job output");
    let root = pdf.trailer_key_handle(b"Root");
    root.try_is_scalar().expect("resolve catalog");
    let threads = root.try_get_key(b"/Threads").unwrap();
    threads.try_is_scalar().expect("resolve threads");
    let thread_ref = threads
        .as_array()
        .and_then(|items| items.first().cloned())
        .and_then(|item| item.object_ref())
        .expect("the thread entry must remain indirect");
    let thread = pdf.get_object_handle(thread_ref);
    thread.try_is_scalar().expect("resolve thread");
    let mut bead_ref = thread
        .try_get_key(b"/F")
        .unwrap()
        .object_ref()
        .expect("the thread first bead must remain indirect");
    let mut saw_dropped_page_bead = false;
    let mut visited = std::collections::BTreeSet::new();
    for _ in 0..3 {
        assert!(
            visited.insert(bead_ref),
            "the bead ring must not repeat early"
        );
        let bead = pdf.get_object_handle(bead_ref);
        bead.try_is_scalar().expect("resolve bead");
        assert!(
            bead.as_dictionary().is_some(),
            "every ring bead must remain live"
        );
        saw_dropped_page_bead |= !bead.try_has_key(b"/P").expect("inspect bead /P");
        bead_ref = bead
            .try_get_key(b"/N")
            .unwrap()
            .object_ref()
            .expect("the next bead must remain indirect");
    }
    assert!(
        saw_dropped_page_bead,
        "QPDFJob InPlace page completion must drop the removed page bead /P"
    );
}

#[test]
fn dangling_bead_p_dropped_and_page_gced() {
    // Keep pages 1 and 3 (obj 3, 5). Removed: p2 (obj 4), whose only
    // non-page-tree reference is bead 12's /P.
    let mut pdf = run_subset(&[ObjectRef::new(3, 0), ObjectRef::new(5, 0)]);

    // The bead pointing at the removed page loses its /P key entirely.
    let bead: ObjectHandle = pdf.get_object_handle(ObjectRef::new(12, 0));
    bead.try_is_scalar().expect("bead 12");
    assert!(bead.as_dictionary().is_some(), "bead 12 is a dict");
    assert!(
        !bead.try_has_key(b"/P").unwrap(),
        "bead 12 /P (removed page) must be dropped"
    );
    // The bead itself and its ring links survive (qpdf keeps the bead).
    assert!(
        bead.try_get_key(b"/N").unwrap().object_ref() == Some(ObjectRef::new(13, 0)),
        "bead 12 /N must be kept"
    );

    // The /P drop leaves the removed page unreferenced. It remains in memory
    // until the writer owns the reachability decision.
    let live = common::canonical_object_refs(&mut pdf);
    assert!(
        live.contains(&ObjectRef::new(4, 0)),
        "unreferenced page 2 remains in memory before writing"
    );
    // The bead, by contrast, is still live (kept in the thread ring).
    assert!(
        live.contains(&ObjectRef::new(12, 0)),
        "bead 12 must stay live in the thread ring after its /P drop"
    );

    // Beads on surviving pages keep their /P.
    let bead: ObjectHandle = pdf.get_object_handle(ObjectRef::new(11, 0));
    bead.try_is_scalar().expect("bead 11");
    assert!(bead.as_dictionary().is_some(), "bead 11 is a dict");
    assert!(
        bead.try_get_key(b"/P").unwrap().object_ref() == Some(ObjectRef::new(3, 0)),
        "bead 11 /P (surviving page 1) must be kept"
    );

    assert_unreferenced_page_is_omitted_by_writer(&mut pdf);
}

#[test]
fn duplicate_selection_shares_bead_and_p_points_at_first_occurrence() {
    // extract_pages(&[0, 0]): page 0 (obj 3) carries /B [11 0 R] and bead 11's
    // /P points back at that page. The duplicate is a shallow clone, so both
    // copies share the SAME bead object, and the single bead's /P must be the
    // FIRST occurrence's ref — not the duplicate's, not dropped (qpdf 11.9.0
    // duplicate-page bead /P parity).
    let mut src = Pdf::open(Cursor::new(build_fixture())).expect("open fixture");
    let mut out = extract_pages(&mut src, &[0, 0]).expect("extract duplicate selection");

    let page_refs = common::checked_page_refs(&mut out).expect("output page refs");
    assert_eq!(page_refs.len(), 2, "duplicate selection yields two pages");
    assert_ne!(
        page_refs[0], page_refs[1],
        "duplicate kids must be distinct page objects"
    );

    // Both copies' /B reference the same bead object (shallow clone shares /B).
    let bead_ref_of = |doc: &mut Pdf<Cursor<Vec<u8>>>, r: ObjectRef| -> ObjectRef {
        let page: ObjectHandle = doc.get_object_handle(r);
        page.try_is_scalar().expect("page");
        assert!(page.as_dictionary().is_some(), "page is a dictionary");
        page.try_get_key(b"/B")
            .unwrap()
            .as_array()
            .and_then(|items| items.first().and_then(ObjectHandle::object_ref))
            .expect("/B[0] is an indirect ref")
    };
    let bead0 = bead_ref_of(&mut out, page_refs[0]);
    let bead1 = bead_ref_of(&mut out, page_refs[1]);
    assert_eq!(
        bead0, bead1,
        "both duplicate pages must share the SAME bead object"
    );

    // The single shared bead's /P targets the FIRST occurrence.
    let bead: ObjectHandle = out.get_object_handle(bead0);
    bead.try_is_scalar().expect("bead");
    assert!(bead.as_dictionary().is_some(), "bead is a dictionary");
    assert_eq!(
        bead.try_get_key(b"/P").unwrap().object_ref(),
        Some(page_refs[0]),
        "shared bead /P must point at the first occurrence's page ref"
    );
}

#[test]
fn dangling_bead_p_dropped_and_page_gced_via_b_array_without_threads() {
    // Same parity, but the catalog has no /Threads: the bead ring is reachable
    // only through the surviving pages' /B arrays. Without dropping the
    // removed-page bead's /P here, the removed page would stay reachable via the
    // kept page's /B ring and the writer could not omit it (qpdf 11.9.0
    // garbage-collects it during output).
    let mut pdf = run_subset_bytes(
        build_fixture_b_only(),
        &[ObjectRef::new(3, 0), ObjectRef::new(5, 0)],
    );

    let bead: ObjectHandle = pdf.get_object_handle(ObjectRef::new(12, 0));
    bead.try_is_scalar().expect("bead 12");
    assert!(bead.as_dictionary().is_some(), "bead 12 is a dict");
    assert!(
        !bead.try_has_key(b"/P").unwrap(),
        "bead 12 /P (removed page) must be dropped via /B seeding"
    );

    let live = common::canonical_object_refs(&mut pdf);
    assert!(
        live.contains(&ObjectRef::new(4, 0)),
        "unreferenced page 2 remains in memory before writing"
    );
    assert!(
        live.contains(&ObjectRef::new(12, 0)),
        "bead 12 must stay live in the ring after its /P drop"
    );

    assert_unreferenced_page_is_omitted_by_writer(&mut pdf);
}

mod common;
use common::write_default;
