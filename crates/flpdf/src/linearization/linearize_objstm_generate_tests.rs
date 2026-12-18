//! Generate-mode linearized ObjStm packing: exercises the first-half (Part-3)
//! ObjStm container layout that matches qpdf 11.9.0's linearized member set
//! ({first-page `/Font` dict, `/Font`, `/Info`, `/Pages` tree} in one first-half
//! container, `/Catalog` standalone).
//!
//! These tests exercise the public `PdfWriter` route with
//! `ObjectStreamMode::Generate` and assert structural properties of the
//! back-patched bytes WITHOUT requiring qpdf at test time (the offsets/markers
//! are parsed directly), so they run on every build. As crate unit tests, they
//! also inspect the internal plan, renumber map, and hint reconciliation.
//!
//! qpdf correspondence: QPDFWriter.cc linearized ObjStm emission.

use crate::linearization::plan::LinearizationPlan;
use crate::linearization::renumber::RenumberMap;
use crate::{
    CompressStreams, DecodeLevel, ObjectRef, ObjectStreamMode, Pdf, PdfOpenOptions, PdfWriter,
};
use std::cell::RefCell;
use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::rc::Rc;

fn canonical_object_refs<R: Read + Seek + 'static>(pdf: &mut Pdf<R>) -> Vec<ObjectRef> {
    pdf.get_all_objects()
        .expect("enumerate canonical qpdf object cache")
        .into_iter()
        .filter_map(|handle| handle.object_ref())
        .collect()
}

/// Linearize `fixture` with `--object-streams=generate` via `PdfWriter` and
/// return the complete back-patched bytes.
fn linearize_generate(fixture: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join(fixture);
    linearize_generate_at(&path)
}

fn linearize_generate_at(path: &Path) -> Vec<u8> {
    let f1 = std::fs::File::open(path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = Pdf::open(std::io::BufReader::new(f1)).unwrap();
    let opts = WriterTestSettings {
        object_streams: ObjectStreamMode::Generate,
        deterministic_id: true,
        ..WriterTestSettings::default()
    };
    write_linearized_with_settings(&mut pdf, &opts).unwrap()
}

/// Parse the `/E` (end-of-first-page) value from the linearization parameter
/// dictionary in the leading bytes of a linearized file.
fn parse_e_offset(bytes: &[u8]) -> usize {
    let needle = b"/E ";
    let pos = bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("param dict /E key present");
    let mut i = pos + needle.len();
    let mut val = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        val = val * 10 + (bytes[i] - b'0') as usize;
        i += 1;
    }
    val
}

/// Parse an integer-valued key (e.g. `/O `, `/E `) from the linearization
/// parameter dictionary in the leading bytes of a linearized file.
fn parse_param_int(bytes: &[u8], key: &[u8]) -> usize {
    let pos = bytes
        .windows(key.len())
        .position(|w| w == key)
        .unwrap_or_else(|| panic!("param dict {} key present", String::from_utf8_lossy(key)));
    let mut i = pos + key.len();
    let mut val = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        val = val * 10 + (bytes[i] - b'0') as usize;
        i += 1;
    }
    val
}

/// Count `/Type /ObjStm` container markers in the file body.
fn count_objstm_markers(bytes: &[u8]) -> usize {
    let needle = b"/Type /ObjStm";
    bytes.windows(needle.len()).filter(|w| *w == needle).count()
}

/// Byte offset of the first `/Type /ObjStm` container marker.
fn first_objstm_marker_offset(bytes: &[u8]) -> Option<usize> {
    let needle = b"/Type /ObjStm";
    bytes.windows(needle.len()).position(|w| w == needle)
}

/// Object number of the first `/Type /ObjStm` container, parsed from the nearest
/// preceding `<num> 0 obj` header. (The physical emission order of a container vs
/// a sibling plain object does not encode their object numbers, so number-order
/// assertions must read the actual `<num> 0 obj` labels.)
fn first_objstm_container_number(bytes: &[u8]) -> Option<u32> {
    let marker = first_objstm_marker_offset(bytes)?;
    let obj_kw = b" 0 obj";
    let kw_pos = bytes[..marker]
        .windows(obj_kw.len())
        .rposition(|w| w == obj_kw)?;
    let mut start = kw_pos;
    while start > 0 && bytes[start - 1].is_ascii_digit() {
        start -= 1;
    }
    std::str::from_utf8(&bytes[start..kw_pos])
        .ok()?
        .parse()
        .ok()
}

/// qpdf's `QPDFWriter::generateObjectStreams` inserts a null placeholder into
/// the writer's source QPDF, and `getRenumberedObjGen` reports the output
/// identity assigned to that source object after a linearized Generate write.
#[test]
fn linearized_generate_reports_renumbered_identity_for_generated_objstm_source() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/compat/one-page.pdf");
    let mut pdf = Pdf::open_mem_owned(std::fs::read(path).expect("read one-page fixture"))
        .expect("open one-page fixture in memory");
    let max_source = canonical_object_refs(&mut pdf)
        .into_iter()
        .map(|object_ref| object_ref.number)
        .max()
        .expect("one-page fixture has source objects");
    let generated_source = ObjectRef::new(max_source + 1, 0);
    assert_eq!(generated_source, ObjectRef::new(8, 0));

    let mut writer = PdfWriter::new(&mut pdf);
    writer.set_output_memory().expect("select memory output");
    writer.set_object_stream_mode(ObjectStreamMode::Generate);
    writer.set_linearization(true);
    writer.write().expect("write linearized Generate PDF");

    assert_eq!(
        writer
            .get_renumbered_obj_gen(generated_source)
            .expect("query generated source renumbering"),
        Some(ObjectRef::new(8, 0)),
        "qpdf 11.9.0 maps generated source ObjGen 8 0 to output ObjGen 8 0"
    );
}

/// qpdf's two generated placeholders can route to different linearized halves.
/// Keep each source identity paired with its own emitted container even though
/// object-number order is reversed by the part layout.
#[test]
fn linearized_generate_keeps_generated_source_mapping_across_parts() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/objstm-lin-threepage-2-120.pdf");
    let mut pdf = Pdf::open_mem_owned(std::fs::read(path).expect("read multi-container fixture"))
        .expect("open multi-container fixture in memory");
    let max_source = canonical_object_refs(&mut pdf)
        .into_iter()
        .map(|object_ref| object_ref.number)
        .max()
        .expect("fixture has source objects");
    assert_eq!(max_source, 131);
    let first_generated_source = ObjectRef::new(max_source + 1, 0);
    let second_generated_source = ObjectRef::new(max_source + 2, 0);

    let mut writer = PdfWriter::new(&mut pdf);
    writer.set_output_memory().expect("select memory output");
    writer.set_object_stream_mode(ObjectStreamMode::Generate);
    writer.set_linearization(true);
    writer.write().expect("write linearized Generate PDF");

    assert_eq!(
        writer
            .get_renumbered_obj_gen(first_generated_source)
            .expect("query first generated source"),
        Some(ObjectRef::new(76, 0)),
        "qpdf 11.9.0 maps generated source ObjGen 132 0 to output ObjGen 76 0"
    );
    assert_eq!(
        writer
            .get_renumbered_obj_gen(second_generated_source)
            .expect("query second generated source"),
        Some(ObjectRef::new(5, 0)),
        "qpdf 11.9.0 maps generated source ObjGen 133 0 to output ObjGen 5 0"
    );
}

/// The first-half (Part-3) ObjStm container holding the first-page shared dicts
/// (plus the `/Pages` tree and `/Info`) must be emitted BEFORE `/E`, and the
/// document round-trips (every object, including compressed members, resolves).
#[test]
fn three_page_generate_packs_first_half_container_before_e() {
    let bytes = linearize_generate("three-page.pdf");

    // Round-trip: every object resolves (compressed members reachable via the
    // type-2 xref entries that the per-half layout emits).
    let mut pdf = Pdf::open(Cursor::new(bytes.clone())).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }

    // Exactly one ObjStm container (qpdf's single first-half container).
    let n_objstm = count_objstm_markers(&bytes);
    assert_eq!(
        n_objstm, 1,
        "three-page generate must emit exactly one ObjStm container, found {n_objstm}"
    );

    // The container marker must be physically before /E (first-page section).
    let e_off = parse_e_offset(&bytes);
    let marker = first_objstm_marker_offset(&bytes).expect("ObjStm marker present");
    assert!(
        marker < e_off,
        "the first-half ObjStm container (marker at {marker}) must be before /E ({e_off})"
    );
}

/// The `/Catalog` must stay a standalone (uncompressed) indirect object — never
/// folded into the first-half container — matching qpdf's linearized layout.
#[test]
fn three_page_generate_keeps_catalog_standalone() {
    let bytes = linearize_generate("three-page.pdf");
    let mut pdf = Pdf::open(Cursor::new(bytes.clone())).expect("Pdf::open");

    // The root must resolve to a /Type /Catalog dict ...
    let root = pdf.root_ref().expect("root ref present");
    let obj = pdf
        .resolve_canonical_object(root)
        .expect("catalog resolves");
    let dict = obj.peek_as_dictionary().expect("catalog is a dictionary");
    let is_catalog = dict
        .get(b"/Type".as_slice())
        .and_then(|t| t.peek_as_name())
        .map(|n| n == b"Catalog")
        .unwrap_or(false);
    assert!(is_catalog, "root object must be the /Catalog");

    // ... and it must be UNCOMPRESSED: a standalone indirect object is emitted
    // as a top-level `<num> 0 obj` marker in the file body, whereas a compressed
    // ObjStm member has no such marker (it lives inside the container's stream).
    // qpdf keeps the linearized /Catalog standalone; assert the marker exists.
    let marker = format!("\n{} 0 obj", root.number);
    let present = bytes.windows(marker.len()).any(|w| w == marker.as_bytes());
    assert!(
        present,
        "the /Catalog ({} 0 obj) must be a standalone (uncompressed) indirect \
         object — no `{} 0 obj` marker means it was compressed into an ObjStm",
        root.number, root.number
    );
}

/// Two-page generate also packs a single first-half container before /E
/// (the layout generalises across multi-page fixtures).
#[test]
fn two_page_generate_packs_first_half_container_before_e() {
    let bytes = linearize_generate("two-page.pdf");

    let n_objstm = count_objstm_markers(&bytes);
    assert_eq!(
        n_objstm, 1,
        "two-page generate must emit exactly one ObjStm container, found {n_objstm}"
    );
    let e_off = parse_e_offset(&bytes);
    let marker = first_objstm_marker_offset(&bytes).expect("ObjStm marker present");
    assert!(
        marker < e_off,
        "the first-half ObjStm container (marker at {marker}) must be before /E ({e_off})"
    );
}

/// A `>cap` fixture that produces BOTH a first-half (part6) and a second-half
/// (part7) ObjStm container. Exercises the second-half container path: the
/// page-private-font compression, the per-page object-count fold, and the
/// per-page byte-length fold (a page-1 private object compressed into the part7
/// container contributes the container's bytes, not its own). Runs on every
/// build (no qpdf-zlib-compat needed — only structure is asserted).
#[test]
fn mixed_generate_emits_part6_and_part7_containers_and_round_trips() {
    let bytes = linearize_generate("objstm-lin-mixed-60-70.pdf");

    // Two ObjStm containers: one before /E (part6, first-page shared) and one
    // after /E (part7, page-1 private fonts).
    let n_objstm = count_objstm_markers(&bytes);
    assert_eq!(
        n_objstm, 2,
        "mixed generate must emit two ObjStm containers (part6 + part7), found {n_objstm}"
    );
    let e_off = parse_e_offset(&bytes);
    let first_marker = first_objstm_marker_offset(&bytes).expect("ObjStm marker present");
    assert!(
        first_marker < e_off,
        "the first-half (part6) ObjStm container (marker at {first_marker}) must be before /E ({e_off})"
    );

    // Round-trip: every object resolves, including both containers' compressed
    // members (the part7 container's members are page-1 private fonts).
    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A fixture whose fonts are shared by pages 1 & 2 (not page 0), with the first
/// chunk even-split into the FIRST-PAGE (part6) container and the rest into a
/// part8 (other-page-shared) container. Exercises the shared-object hint table's
/// Part-8 split — including the branch that skips a part4-shared object folded
/// into a first-page container. Structure-only (no qpdf-zlib-compat).
#[test]
fn threepage_shared_generate_emits_part6_and_part8_containers_and_round_trips() {
    let bytes = linearize_generate("objstm-lin-threepage-2-120.pdf");

    let n_objstm = count_objstm_markers(&bytes);
    assert_eq!(
        n_objstm, 2,
        "threepage-shared generate must emit two ObjStm containers (part6 + part8), found {n_objstm}"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A fixture whose catalog `/OpenAction` reaches an action dict + 80 "od-only"
/// font dicts that no page references. qpdf categorizes them `in_open_document`
/// (lc_open_document → part4, the FIRST half right after the Catalog and before
/// the first page), so they even-split into an open-document container numbered
/// ahead of the first-page section. The first page therefore keeps a LOW object
/// number (`/O`), while a part6 (first-page-shared) container holds the page
/// fonts. Pins the open-document routing + first-half part4-before-part6
/// numbering (deflate-independent — object numbers do not depend on the
/// compression backend, so this runs without qpdf-zlib-compat).
#[test]
fn openaction_generate_routes_open_document_container_to_first_half() {
    let bytes = linearize_generate("objstm-lin-openaction-80-80.pdf");

    // Two ObjStm containers: the open-document container (part4) and the
    // first-page-shared container (part6). Both are first-half (before /E).
    let n_objstm = count_objstm_markers(&bytes);
    assert_eq!(
        n_objstm, 2,
        "openaction generate must emit two ObjStm containers (open-document + \
         first-page), found {n_objstm}"
    );
    let e_off = parse_e_offset(&bytes);
    let first_marker = first_objstm_marker_offset(&bytes).expect("ObjStm marker present");
    assert!(
        first_marker < e_off,
        "the open-document ObjStm container (marker at {first_marker}) must be in \
         the first half, before /E ({e_off})"
    );

    // /O (first_page_object): the open-document objects are numbered in part4
    // (first half, before the first page), so the first page object keeps qpdf's
    // low number 9 — NOT the high number it had when the OpenAction subtree was
    // mis-routed into the second half.
    let first_page_object = parse_param_int(&bytes, b"/O ");
    assert_eq!(
        first_page_object, 9,
        "first page object number (/O) must be 9 (open-document objects numbered \
         in part4 ahead of the first page); got {first_page_object}"
    );

    // Round-trip: every object resolves, including both containers' compressed
    // members (the open-document container's 82 members + the first-page
    // container's 80 shared fonts).
    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A fixture whose catalog `/Outlines` reaches an outline dict + 80 items that no
/// page references (and no `/PageMode /UseOutlines`). qpdf categorizes them
/// `in_outlines` and emits an Outlines Hint Table (qpdf's `HGeneric`) plus the
/// hint-stream dict `/O` key. Pins the new outline hint table emission +
/// round-trip (deflate-independent: the decoded `nobjects` / `first_object` do
/// not depend on the compression backend, so this runs without qpdf-zlib-compat).
#[test]
fn outlines_generate_emits_outline_hint_table_and_o_key() {
    let bytes = linearize_generate("objstm-lin-outlines-80-80.pdf");

    // The hint-stream dictionary must carry the `/O` (outlines hint table) key.
    let hint_dict_start = bytes
        .windows(b"/Filter /FlateDecode /S ".len())
        .position(|w| w == b"/Filter /FlateDecode /S ")
        .expect("hint stream dict present");
    let dict_end = hint_dict_start
        + bytes[hint_dict_start..]
            .windows(2)
            .position(|w| w == b">>")
            .expect("hint dict close");
    let hint_dict = &bytes[hint_dict_start..dict_end];
    assert!(
        hint_dict.windows(4).any(|w| w == b" /O "),
        "hint stream dict must carry the /O key when outlines exist: {:?}",
        String::from_utf8_lossy(hint_dict)
    );

    // Decode the linearization data and assert the Outlines Hint Table is present
    // with one output unit (the single ObjStm container holding all 81 outline
    // objects). first_object = 3 is deflate-independent (object numbering).
    let dump = crate::linearization::show_linearization_bytes(&bytes, "outlines.pdf")
        .expect("show-linearization decode");
    assert!(
        dump.contains("Outlines Hint Table"),
        "decoded linearization data must include the Outlines Hint Table:\n{dump}"
    );
    // `first_object: <n>` is emitted only by the outline (generic) table dump;
    // object 3 is the single ObjStm container holding all 81 outline objects
    // (deflate-independent — object numbering does not depend on the backend).
    assert!(
        dump.contains("first_object: 3"),
        "outline hint table first_object must be the outline container (3):\n{dump}"
    );

    // Round-trip: every object resolves (the outline container's members included).
    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A /JS action stream shared by `/OpenAction` and an outline item's `/A`.
///
/// The shared stream is reachable from BOTH the catalog's `/OpenAction` subtree
/// (qpdf `in_open_document`) AND its `/Outlines` subtree (qpdf `in_outlines`).
/// qpdf's canonical classification orders `in_outlines` above `in_open_document`
/// (lc_outlines before lc_open_document), so the shared object is an outline, not
/// an open-document object.  Being an `Object::Stream` it is ineligible for ObjStm
/// packing, so qpdf emits it plain in the SECOND half (after `/E`), AFTER the
/// outline ObjStm container — never in the pre-`/O` open-document region.
///
/// Regression: before the step-6b precedence fix the stream landed in
/// `part4_open_document_plain` (pre-`/O`, first half); before the writer's
/// post-container ordering fix it was numbered before, and emitted before, the
/// second-half container.
#[test]
fn outline_od_shared_stream_emits_ineligible_outline_stream_after_container() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/objstm-lin-outline-od-shared-stream.pdf");
    let f1 = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = Pdf::open(std::io::BufReader::new(f1)).unwrap();
    let plan = LinearizationPlan::from_pdf(&mut pdf, true).unwrap();

    // in_outlines wins over in_open_document: the shared stream is an outline, so
    // it must NOT be routed to the open-document pre-/O plain list.
    assert!(
        plan.part4_open_document_plain.is_empty(),
        "the OD+outline stream must be classified as an outline, not open-document; \
         part4_open_document_plain = {:?}",
        plan.part4_open_document_plain
    );

    let bytes = linearize_generate("objstm-lin-outline-od-shared-stream.pdf");
    let e_off = parse_e_offset(&bytes);

    // Locate the shared /JS stream by its decoded content (deflate-independent),
    // then find its physical object header offset.
    let mut rt = Pdf::open(Cursor::new(bytes.clone())).expect("round-trip open");
    let mut js_number = None;
    for r in canonical_object_refs(&mut rt) {
        if let Ok(stream) = rt.resolve_canonical_object(r) {
            if stream.as_stream_dict().is_some() {
                if let Ok(decoded) = stream.get_stream_data(DecodeLevel::Generalized) {
                    if decoded.as_slice() == b"app.alert('shared');" {
                        js_number = Some(r.number);
                    }
                }
            }
        }
    }
    let js_number = js_number.expect("the shared /JS stream must survive linearization");
    let js_marker = format!("\n{js_number} 0 obj");
    let js_off = bytes
        .windows(js_marker.len())
        .position(|w| w == js_marker.as_bytes())
        .expect("shared /JS stream object header present");

    // The second-half outline ObjStm container (holding the eligible outline
    // dicts) precedes the ineligible stream; both are after /E.
    let container_off = bytes[e_off..]
        .windows(b"/Type /ObjStm".len())
        .position(|w| w == b"/Type /ObjStm")
        .map(|p| e_off + p)
        .expect("second-half outline ObjStm container present");
    assert!(
        e_off < container_off && container_off < js_off,
        "the ineligible outline stream (obj {js_number}, offset {js_off}) must follow \
         the second-half ObjStm container (offset {container_off}), both after /E ({e_off})"
    );

    // Round-trip: every object (including the outline container's members) resolves.
    let refs = canonical_object_refs(&mut rt);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        rt.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// The `/PageMode /UseOutlines` sibling of
/// [`outline_od_shared_stream_emits_ineligible_outline_stream_after_container`].
///
/// With `/UseOutlines` the outline objects (and the ineligible OD+outline `/JS`
/// stream) route to qpdf part6 — the first-page section, BEFORE `/E` — instead of
/// part9.  The stream is still emitted plain, and qpdf numbers it AFTER its part6
/// ObjStm container, so it is a first-half POST-container plain object (the mirror
/// of the second half's post-container plain pass).
///
/// Regression: before the first-half post-container ordering fix the ineligible
/// stream was numbered BEFORE the part6 container (the two object numbers were
/// swapped), diverging from qpdf by 3 bytes. The physical emission order is
/// container-then-stream either way, so this guard asserts on the object NUMBERS.
#[test]
fn useoutline_od_shared_stream_emits_ineligible_outline_stream_after_first_half_container() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/objstm-lin-useoutline-od-shared-stream.pdf");
    let f1 = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = Pdf::open(std::io::BufReader::new(f1)).unwrap();
    let plan = LinearizationPlan::from_pdf(&mut pdf, true).unwrap();

    // in_outlines wins over in_open_document: the shared stream is an outline, so
    // it must NOT be routed to the open-document pre-/O plain list.
    assert!(
        plan.part4_open_document_plain.is_empty(),
        "the OD+outline stream must be classified as an outline, not open-document; \
         part4_open_document_plain = {:?}",
        plan.part4_open_document_plain
    );

    let bytes = linearize_generate("objstm-lin-useoutline-od-shared-stream.pdf");
    let e_off = parse_e_offset(&bytes);

    // Locate the shared /JS stream by its decoded content (deflate-independent),
    // then find its physical object header offset.
    let mut rt = Pdf::open(Cursor::new(bytes.clone())).expect("round-trip open");
    let mut js_number = None;
    for r in canonical_object_refs(&mut rt) {
        if let Ok(stream) = rt.resolve_canonical_object(r) {
            if stream.as_stream_dict().is_some() {
                if let Ok(decoded) = stream.get_stream_data(DecodeLevel::Generalized) {
                    if decoded.as_slice() == b"app.alert('shared');" {
                        js_number = Some(r.number);
                    }
                }
            }
        }
    }
    let js_number = js_number.expect("the shared /JS stream must survive linearization");
    let js_marker = format!("\n{js_number} 0 obj");
    let js_off = bytes
        .windows(js_marker.len())
        .position(|w| w == js_marker.as_bytes())
        .expect("shared /JS stream object header present");

    // Discriminating invariant: qpdf numbers the part6 ObjStm
    // container BEFORE the ineligible outline stream, so the container's object
    // number is LESS than the stream's. The physical order is container-then-
    // stream regardless of the fix — only the numbers swap — so this asserts on
    // the object NUMBERS, not byte offsets.
    let container_number =
        first_objstm_container_number(&bytes).expect("first-half outline ObjStm container present");
    assert!(
        container_number < js_number,
        "the part6 ObjStm container (obj {container_number}) must be numbered before the \
         ineligible outline stream (obj {js_number})"
    );
    // Both objects live in the first-page section (before /E): UseOutlines routes
    // the outline section into the first half, not part9 (the mirror of the
    // no-UseOutlines case where they follow /E).
    assert!(
        js_off < e_off,
        "the ineligible outline stream (obj {js_number}, offset {js_off}) must precede \
         /E ({e_off}) — it belongs to the first-page section under UseOutlines"
    );

    // Round-trip: every object (including the outline container's members) resolves.
    let refs = canonical_object_refs(&mut rt);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        rt.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A fixture with TWO open-document ObjStm containers.
///
/// The catalog `/OpenAction` action dict carries `/HighRef` (50 high-numbered OD
/// fonts, 100..149) BEFORE `/LowRef` (50 low-numbered OD fonts, 6..55) because
/// H < L lexically in DFS.  The 107 eligible objects split into two containers:
///   C0: [action(5), 100..149 (50), 6..8 (3)] — N=54, all OD, min=5
///   C1: [9..55 (47), pages(2), 56..60 (5)] — N=53, has OD, min=2
///
/// qpdf emits C0 before C1 (ObjGen / even-split order), NOT ascending-min-member
/// order.  This verifies that flpdf's DFS order for open_document_batches is
/// correct: if it erroneously sorted by ascending min-member it would place C1
/// (min=2) before C0 (min=5), diverging from qpdf.
#[test]
fn openaction_multi_od_generates_two_od_containers_in_dfs_order() {
    let bytes = linearize_generate("objstm-lin-openaction-multi-od.pdf");

    // Two ObjStm containers: both open-document (part4), both in the first half.
    let n_objstm = count_objstm_markers(&bytes);
    assert_eq!(
        n_objstm, 2,
        "openaction-multi-od must emit exactly two ObjStm containers (both OD), \
         found {n_objstm}"
    );
    let e_off = parse_e_offset(&bytes);
    let first_marker = first_objstm_marker_offset(&bytes).expect("ObjStm marker present");
    assert!(
        first_marker < e_off,
        "the first OD ObjStm container (marker at {first_marker}) must be in the first \
         half, before /E ({e_off})"
    );

    // The two OD containers are both in the first half; verify the second one
    // also appears before /E.
    let second = bytes[first_marker + 1..]
        .windows(b"/Type /ObjStm".len())
        .position(|w| w == b"/Type /ObjStm")
        .map(|p| first_marker + 1 + p)
        .expect("second OD ObjStm container present");
    assert!(
        second < e_off,
        "the second OD ObjStm container (marker at {second}) must also be in the \
         first half, before /E ({e_off})"
    );

    // /O (first_page_object) = 10: open-document objects occupy 2 containers
    // (part4) before the first page, which therefore receives object number 10.
    let first_page_object = parse_param_int(&bytes, b"/O ");
    assert_eq!(
        first_page_object, 10,
        "first page object (/O) must be 10 with two OD containers in the first half; \
         got {first_page_object}"
    );

    // Round-trip: all objects (including both OD containers' compressed members)
    // must resolve in the back-patched output.
    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A fixture with a PLAIN (uncompressed, stream) part8 object — a Form XObject
/// shared by pages 1 & 2 — alongside a part7 container. Exercises the
/// shared-object hint table's plain-Part-8 branch (`first_object_number` taken
/// from a non-compressed shared object). Structure-only round-trip; this fixture
/// is not byte-identical to qpdf because it needs part-ordered second-half
/// containers), so no golden comparison is made here.
#[test]
fn disc_part7_part8_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-disc-2-250-2.pdf");

    // A part7 container (page-1 private fonts) plus a part8 container (page-2
    // private fonts even-split with page-1's tail) — at least two ObjStm
    // containers, and the shared Form XObject stays a plain stream.
    let n_objstm = count_objstm_markers(&bytes);
    assert!(
        n_objstm >= 2,
        "disc generate must emit at least two ObjStm containers, found {n_objstm}"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

// A two-container part7/part9 layout. Page 0 is fontless, page 1 has
// 48 private fonts, page 2 has 50. The even split yields a part9 container ({Pages
// node + page-1 fonts}: other_pages=={1} AND others>0 via the /Pages tree node)
// and a part7 container ({page-2 fonts}: other_pages=={2}, others==0). This
// exercises the `others` gate on BOTH route_objstm_containers and
// second_half_container_anchors and round-trips (default features: marker count +
// resolve, no qpdf/zlib). Byte parity with qpdf is pinned in
// cmp_linearize_objstm_tests under qpdf-zlib-compat.
#[test]
fn otherpage_others_two_container_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-otherpage-others-48-50.pdf");

    let n_objstm = count_objstm_markers(&bytes);
    assert_eq!(
        n_objstm, 2,
        "otherpage-others generate must emit exactly two ObjStm containers, found {n_objstm}"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A three-container part7/part9 layout. Page 0 is fontless and page 1 owns
/// 250 private fonts, so the global even split creates one Pages-tree part9
/// container followed by two pure part7 containers for page 1. The strict
/// qpdf gate pins the within-part order; this default test pins that the
/// multi-container shape reaches the writer at all.
#[test]
fn otherpage_private_multi_container_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-otherpage-private-250-0.pdf");
    assert_eq!(
        count_objstm_markers(&bytes),
        3,
        "otherpage-private generate must emit three second-half ObjStm containers"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf) {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// Separate part7 containers for two different non-first pages must be emitted
/// in page order even when a part8 container lies between them in split order.
#[test]
fn otherpage_pages_multi_container_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-otherpage-pages-200-100.pdf");
    assert_eq!(
        count_objstm_markers(&bytes),
        4,
        "otherpage-pages generate must emit four generated ObjStm containers"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf) {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A three-container all-part9 layout. The outline chain is large enough to
/// cross the even-split boundary three times, and outline-user precedence
/// routes every generated container to qpdf part9.
#[test]
fn outlines_multi_container_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-outlines-multi-1-250.pdf");
    assert_eq!(
        count_objstm_markers(&bytes),
        3,
        "outlines-multi generate must emit three part9 ObjStm containers"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf) {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// Distinct part9 categories must survive a multi-container split. The input
/// traversal visits outlines before the Pages tree and /Zzz rest chain, but
/// qpdf's part9 order emits Pages/rest before outlines.
#[test]
fn part9_categories_multi_container_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-part9-categories-74-225.pdf");
    assert_eq!(
        count_objstm_markers(&bytes),
        4,
        "part9 category fixture must emit four generated ObjStm containers"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf) {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A shared thumbnail can also carry a document-other reference. qpdf's
/// `thumbs > 1` classification still puts it in the shared-thumbnail phase.
#[test]
fn part9_categories_shared_thumbnail_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-part9-categories-thumb-74-225.pdf");
    assert_eq!(
        count_objstm_markers(&bytes),
        4,
        "part9 thumbnail fixture must emit four generated ObjStm containers"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf) {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// With no /Meta edge, the Pages container is lc_other and the plain shared
/// thumbnail follows it in qpdf's thumbnail phase.
#[test]
fn part9_pages_shared_thumbnail_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-part9-pages-shared-thumb-74-225.pdf");
    assert_eq!(
        count_objstm_markers(&bytes),
        4,
        "part9 Pages/shared-thumbnail fixture must emit four generated ObjStm containers"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf) {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// A single thumbnail with a Catalog document-other edge is remaining lc_other,
/// not private-thumbnail; its plain stream must remain after the Pages batch.
#[test]
fn thumbnail_catalog_other_generate_round_trips() {
    let bytes = linearize_generate("objstm-lin-thumbnail-catalog-other.pdf");
    assert_eq!(
        count_objstm_markers(&bytes),
        1,
        "thumbnail-catalog-other must emit one generated ObjStm container"
    );

    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf) {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

// Linearizing an ObjStm-bearing input must NOT leak the source's
// /Type /ObjStm and /Type /XRef containers into the body. After the fix the
// output carries exactly one freshly-generated ObjStm container and the two
// regenerated linearization XRef streams (first-page + main) — the same clean
// rebuild qpdf produces (verified against the golden marker counts). A leaked
// source container would push either count up by one. (Default features:
// structural marker count, no qpdf/zlib needed.)
#[test]
fn objstm_bearing_input_drops_source_structural_containers() {
    let bytes = linearize_generate("three-page-objstm.pdf");

    let n_objstm = count_objstm_markers(&bytes);
    assert_eq!(
        n_objstm, 1,
        "expected exactly one (freshly generated) ObjStm container; a stale source \
         container would push this to 2, found {n_objstm}"
    );

    // Linearized output has two XRef streams: the first-page xref and the main
    // xref. A leaked source XRef stream would make three.
    let xref_needle = b"/Type /XRef";
    let n_xref = bytes
        .windows(xref_needle.len())
        .filter(|w| *w == xref_needle)
        .count();
    assert_eq!(
        n_xref, 2,
        "expected the two regenerated linearization XRef streams; a leaked source \
         XRef stream would push this to 3, found {n_xref}"
    );

    // The drop must not strand any reference: every object still resolves.
    let mut pdf = Pdf::open(Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf) {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve after drop: {e}"));
    }
}

// /PageMode /UseOutlines causes outline containers to route to
// FirstPage (part6). Exercises route_objstm_containers FirstPage arm and
// page-0 nobjects fold without qpdf-zlib-compat. Byte-parity is gated on
// qpdf-zlib-compat in cmp_linearize_objstm_tests.rs.
#[test]
fn useoutlines_generate_routes_outlines_to_first_page_and_round_trips() {
    let bytes = linearize_generate("objstm-lin-useoutlines-80-80.pdf");

    // The output must parse as a valid linearized PDF.
    let mut pdf = Pdf::open(Cursor::new(bytes.clone())).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }

    // The hint-stream dict must carry /O (outline objects present in part6).
    let hint_dict_start = bytes
        .windows(b"/Filter /FlateDecode /S ".len())
        .position(|w| w == b"/Filter /FlateDecode /S ")
        .expect("hint stream dict present");
    let dict_end = hint_dict_start
        + bytes[hint_dict_start..]
            .windows(2)
            .position(|w| w == b">>")
            .expect("hint dict close");
    let hint_dict = &bytes[hint_dict_start..dict_end];
    assert!(
        hint_dict.windows(4).any(|w| w == b" /O "),
        "hint stream dict must carry /O key when /PageMode /UseOutlines: {:?}",
        String::from_utf8_lossy(hint_dict)
    );

    // The linearization data must show page-0 nobjects = 4: the page object
    // (part2), its content stream (part2), the first-page shared-dicts
    // container (part3), and the outline container (now in part6 = page-0 section).
    let dump = crate::linearization::show_linearization_bytes(&bytes, "useoutlines.pdf")
        .expect("show-linearization decode");
    assert!(
        dump.contains("nobjects: 4"),
        "page-0 nobjects must be 4 when outlines route to first-page section:\n{dump}"
    );
}

#[test]
fn direct_outlines_root_precedes_its_first_half_objstm_container() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/json-diff/direct-outlines.pdf");
    let bytes = linearize_generate_at(&path);
    let outline_offset = bytes
        .windows(b"/Type /Outlines".len())
        .position(|window| window == b"/Type /Outlines")
        .expect("plain /Outlines root is emitted");
    let objstm_offset = first_objstm_marker_offset(&bytes).expect("ObjStm is emitted");
    assert!(
        outline_offset < objstm_offset,
        "qpdf part6 order requires the plain outline root before its ObjStm container"
    );
}

/// A fixture whose AcroForm widgets appear in BOTH /AcroForm /Fields (open-document)
/// AND page 0 /Annots (first-page closure). qpdf's in_open_document > in_first_page
/// precedence means widgets must NOT be in part2/part3 (first-page section) — they
/// should be left in Part 4 so route_objstm_containers puts their ObjStm container
/// in the OpenDocument slot (first half, before /O). Pins the from_pdf
/// open-document precedence rule:
/// Before this behavior was corrected, widgets landed in part2 and inflated
/// page_hints[0].object_count beyond what qpdf computes.
///
/// Fixture layout (W=5, S=10):
///   obj 1: Catalog (/AcroForm 5, /Pages 2)
///   obj 2: Pages
///   obj 3: Page0 (/Annots [6..10], /Resources inline /Font -> 11..20, /Contents 21)
///   obj 4: Page1 (/Resources inline /Font -> 11..20, /Contents 22)
///   obj 5: AcroForm (/Fields [6..10])
///   obj 6-10: Widget annotations (in both /AcroForm /Fields AND page0 /Annots)
///   obj 11-20: Shared fonts (page0 and page1 both reference them → Part 3)
///   obj 21: Content stream for page0
///   obj 22: Content stream for page1
#[test]
fn acroform_widget_page0_peeled_from_first_page_section() {
    use crate::ObjectRef;
    use std::collections::BTreeSet;

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join("objstm-lin-acroform-widget-page0-5-10.pdf");

    let f = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = Pdf::open(std::io::BufReader::new(f)).unwrap();
    let plan = LinearizationPlan::from_pdf(&mut pdf, true).unwrap();

    // Widgets: objects 6..=10 (W=5). They are in open_document_set (via /AcroForm
    // /Fields) AND first_page_closure (via page0 /Annots). qpdf's in_open_document
    // precedence means they must be ABSENT from part2 and part3.
    let widget_refs: Vec<ObjectRef> = (6u32..=10)
        .map(|n| ObjectRef {
            number: n,
            generation: 0,
        })
        .collect();

    let part2_set: BTreeSet<_> = plan.part2_objects.iter().copied().collect();
    let part3_set: BTreeSet<_> = plan.part3_objects.iter().copied().collect();

    for r in &widget_refs {
        assert!(
            !part2_set.contains(r),
            "widget {r} must not be in part2 (in_open_document > in_first_page)"
        );
        assert!(
            !part3_set.contains(r),
            "widget {r} must not be in part3 (in_open_document > in_first_page)"
        );
    }

    // Widgets must end up in Part 4 (awaiting OpenDocument container routing).
    let part4: BTreeSet<_> = plan.part4_objects().into_iter().collect();
    for r in &widget_refs {
        assert!(
            part4.contains(r),
            "widget {r} must be in part4 (left for route_objstm_containers OpenDocument routing)"
        );
    }

    // page_hints[0].object_count must reflect only the true first-page section:
    //   part2 = {page0(3), c0(21)} = 2 objects
    //   part3 = {shared fonts 11..=20} = 10 objects
    //   total = 12
    // Without the fix widgets(5) are in part2, giving 7+10 = 17.
    assert_eq!(
        plan.page_hints[0].object_count, 12,
        "page 0 object_count must be 12 (page + content + 10 shared fonts, widgets peeled)"
    );
}

/// Ineligible OD objects (streams) are routed to `part4_open_document_plain` and
/// written as plain indirect objects in the pre-/O region, NOT packed into an ObjStm.
///
/// Fixture layout (obj 8 = `/AP /N` Form XObject appearance stream):
///   obj 1: Catalog  (eligible OD — dict)
///   obj 5: AcroForm (eligible OD — dict)
///   obj 6: Widget   (eligible OD — dict)
///   obj 7: AP dict  (eligible OD — dict)
///   obj 8: Form XObject (ineligible OD — stream)
///
/// After `from_pdf`, obj 8 must be in `part4_open_document_plain` and the eligible
/// dicts in `part4_rest` (to be packed into an OD ObjStm).  Writing must succeed
/// and the plain Form XObject must appear in the output bytes before the ObjStm.
#[test]
fn ineligible_od_stream_routes_to_part4_open_document_plain() {
    use crate::ObjectRef;
    use std::collections::BTreeSet;

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join("objstm-lin-acroform-widget-ap-stream-page0.pdf");

    let f = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = Pdf::open(std::io::BufReader::new(f)).unwrap();
    let plan = LinearizationPlan::from_pdf(&mut pdf, true).unwrap();

    // Only obj 8 (the Form XObject stream) must be in part4_open_document_plain.
    let ap_stream = ObjectRef {
        number: 8,
        generation: 0,
    };
    assert_eq!(
        plan.part4_open_document_plain,
        vec![ap_stream],
        "only the ineligible AP stream (obj 8) must be in part4_open_document_plain"
    );

    // The eligible OD dicts (5=AcroForm, 6=Widget, 7=AP dict) must NOT be in
    // part4_open_document_plain; they should appear in part4_objects() (via part4_rest).
    let plain_set: BTreeSet<_> = plan.part4_open_document_plain.iter().copied().collect();
    for n in [5u32, 6, 7] {
        let r = ObjectRef {
            number: n,
            generation: 0,
        };
        assert!(
            !plain_set.contains(&r),
            "eligible OD dict obj {n} must NOT be in part4_open_document_plain"
        );
    }

    // Exercise the writer path: write_linearized must succeed and the output
    // must contain the plain Form XObject before the OD ObjStm container.
    let renumber = RenumberMap::from_plan(&plan);
    let f2 = std::fs::File::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/compat")
            .join("objstm-lin-acroform-widget-ap-stream-page0.pdf"),
    )
    .unwrap();
    let mut pdf2 = Pdf::open(std::io::BufReader::new(f2)).unwrap();
    let opts = WriterTestSettings {
        object_streams: ObjectStreamMode::Generate,
        ..WriterTestSettings::default()
    };
    let bytes = write_linearized_with_settings(&mut pdf2, &opts).unwrap();

    // Verify the plain Form XObject stream appears before any ObjStm in the
    // output.  The Form XObject (ap_stream = obj 8 original) is written as a
    // plain (uncompressed) object; its stream dictionary contains /Subtype /Form.
    // ObjStm content is DEFLATE-compressed, so /Subtype /Form in raw bytes can
    // only be the plain form xobject.  We look for this marker rather than the
    // "N 0 obj" header because the qpdf writer re-numbers objects internally
    // via place_objstm_members_per_half, and the resulting new number differs
    // from what RenumberMap::from_plan assigned.
    let _ = renumber
        .new_for_original(ap_stream)
        .expect("AP stream must have a new number");
    let plain_marker = b"/Subtype /Form";
    let plain_pos = bytes
        .windows(plain_marker.len())
        .position(|w| w == plain_marker.as_slice())
        .expect(
            "/Subtype /Form not found in output — Form XObject must be written as a plain object",
        );

    // ObjStm appears in the output; find it after the Catalog section.
    let objstm_marker = b" /Type /ObjStm";
    let objstm_pos = bytes
        .windows(objstm_marker.len())
        .position(|w| w == objstm_marker)
        .expect("/Type /ObjStm must appear in output");

    assert!(
        plain_pos < objstm_pos,
        "plain Form XObject (/Subtype /Form at byte {plain_pos}) must precede the OD ObjStm (byte {objstm_pos})"
    );
}

/// A fixture with /Thumb thumbnail entries on other pages: one page has a private
/// thumbnail (only one page's /Thumb reaches it) and two pages share a thumbnail
/// (same object pointed to by two /Thumb entries). qpdf assigns thumbnail objects
/// the separate ou_thumb user and does NOT include them in page closures, so they
/// land in part9 (part4_rest) with page_reach 0. Verify that compute_closure
/// skips /Thumb and the plan matches the oracle hint table (nobjects=2 per page).
#[test]
fn thumbnail_private_shared_routes_thumbs_to_part9() {
    use crate::ObjectRef;
    use std::collections::BTreeSet;

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join("objstm-lin-thumbnail-private-shared.pdf");

    let f = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = Pdf::open(std::io::BufReader::new(f)).unwrap();
    let plan = LinearizationPlan::from_pdf(&mut pdf, true).unwrap();

    // Source objects 11=thumb_priv, 12=thumb_shared. With /Thumb skipping these
    // have page_reach 0 and must land in part4_rest (never part7 or part8).
    let thumb_priv = ObjectRef {
        number: 11,
        generation: 0,
    };
    let thumb_shared = ObjectRef {
        number: 12,
        generation: 0,
    };

    let part7_set: BTreeSet<_> = plan.part4_other_pages_private.iter().copied().collect();
    let part8_set: BTreeSet<_> = plan.part4_other_pages_shared.iter().copied().collect();
    let part9_set: BTreeSet<_> = plan.part4_rest.iter().copied().collect();

    assert!(
        !part7_set.contains(&thumb_priv),
        "thumb_priv (obj 11) must NOT be in part7 (other-page-private)"
    );
    assert!(
        !part7_set.contains(&thumb_shared),
        "thumb_shared (obj 12) must NOT be in part7"
    );
    assert!(
        !part8_set.contains(&thumb_priv),
        "thumb_priv (obj 11) must NOT be in part8 (other-page-shared)"
    );
    assert!(
        !part8_set.contains(&thumb_shared),
        "thumb_shared (obj 12) must NOT be in part8"
    );
    assert!(
        part9_set.contains(&thumb_priv),
        "thumb_priv (obj 11) must be in part9 (part4_rest) — qpdf ou_thumb excludes it from page closures"
    );
    assert!(
        part9_set.contains(&thumb_shared),
        "thumb_shared (obj 12) must be in part9 (part4_rest)"
    );

    // Each non-first page has exactly 2 private objects (page dict + content),
    // matching the oracle's hint table "nobjects: 2" for pages 1-3.
    // Without /Thumb skipping, page 1 would have 3 objects (including thumb_priv).
    for (i, privates) in plan.per_page_private_objects.iter().enumerate().skip(1) {
        assert_eq!(
            privates.len(),
            2,
            "page {i} must have 2 private objects (page dict + content, no thumbnail); got {}",
            privates.len()
        );
    }

    // Round-trip: every object resolves including the thumbnail image streams.
    let bytes = linearize_generate("objstm-lin-thumbnail-private-shared.pdf");
    let mut pdf_rt = Pdf::open(std::io::Cursor::new(bytes)).expect("Pdf::open round-trip");
    for r in canonical_object_refs(&mut pdf_rt) {
        pdf_rt
            .resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// Regression test: the open-document peeling applies in
/// non-generate mode too.
///
/// Oracle: `qpdf --linearize --object-streams=disable` on the AcroForm fixture
/// places the AcroForm dict + 5 widgets in part4 (first half, before /O), NOT in
/// the first-page section: Page 0 has nobjects=12 — the page dict + content + 10
/// Fonts — and the widgets sit at object numbers 7..11 (< /O = 13). So with
/// `use_generate_objstm=false` the widgets must be peeled out of Part 2 into
/// `part4_open_document_plain`, and `page_hints[0].object_count` must equal 12.
/// (The earlier expectation that the widgets stay in Part 2 was a misread of
/// qpdf's hint table; the byte-identical golden test
/// `acroform_widget_page0_5_10_classic_byte_identical_to_qpdf` pins the full
/// output.)
#[test]
fn acroform_widget_peeled_to_open_document_in_disable_mode() {
    use crate::ObjectRef;
    use std::collections::BTreeSet;

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join("objstm-lin-acroform-widget-page0-5-10.pdf");

    let f = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = crate::Pdf::open(std::io::BufReader::new(f)).unwrap();
    let plan = LinearizationPlan::from_pdf(&mut pdf, false).unwrap();

    let widget_refs: Vec<ObjectRef> = (6u32..=10)
        .map(|n| ObjectRef {
            number: n,
            generation: 0,
        })
        .collect();

    let part2_set: BTreeSet<_> = plan.part2_objects.iter().copied().collect();
    let od_plain_set: BTreeSet<_> = plan.part4_open_document_plain.iter().copied().collect();

    for r in &widget_refs {
        assert!(
            !part2_set.contains(r),
            "widget {r} must NOT be in part2 in disable mode (peeled to open-document)"
        );
        assert!(
            od_plain_set.contains(r),
            "widget {r} must be in part4_open_document_plain in disable mode"
        );
    }

    // qpdf part4 = [lc_root] ++ lc_open_document (ascending source number).
    // The plan keeps the root in the same first-half routing vector so the
    // renumber map can assign its promoted slot; the writer emits that Catalog
    // once at the physical start of the first half and skips it in this loop.
    // Thus the vector is [Catalog (src 1), AcroForm dict (src 5), widgets
    // (src 6..10)] in qpdf source order.
    assert_eq!(
        plan.part4_open_document_plain,
        std::iter::once(1u32)
            .chain(5u32..=10)
            .map(|n| ObjectRef {
                number: n,
                generation: 0,
            })
            .collect::<Vec<_>>(),
        "open-document objects must be ordered by ascending source number"
    );

    // page 0 first-page section = page dict + content + 10 Fonts = 12 (the
    // widgets are peeled to part4), matching qpdf's nobjects=12.
    assert_eq!(
        plan.page_hints[0].object_count, 12,
        "page 0 object_count must be 12 in disable mode (widgets peeled to part4)"
    );
}

/// OD routing for a widget exclusive to page 1 (r3443001374).
///
/// Fixture: 2-page PDF, AcroForm widget (obj 6) in page 1 /Annots ONLY — not
/// on page 0.  Widget has page_reach==1 (page 1) and is in open_document_set.
///
/// Oracle: qpdf places the widget in the pre-/O OD section, NOT in the
/// second-half page-1 group.  Page 1 has nobjects==2 (page dict + contents).
///
/// Bug path without the fix:
///   per_page_private_objects[1] includes widget (reach=1, not filtered by OD)
///   → page_hints[1].object_count over-counts (would be 3 instead of 2)
///   → part7 pre-pass puts widget in part4_other_pages_private
///   → OD routing in the part8/part9 loop is bypassed for widget.
///
/// With the fix (open_document_set exclusion in per_page_private_objects filter):
///   widget is absent from per_page_private_objects[1]
///   → page_hints[1].object_count == 2 ✓
///   → part7 pre-pass never sees widget
///   → widget reaches OD routing → lands in part4_rest ✓
#[test]
fn acroform_widget_page1_only_routes_to_od_not_part7() {
    use crate::ObjectRef;
    use std::collections::BTreeSet;

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join("objstm-lin-acroform-widget-page1-only.pdf");

    let f = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = crate::Pdf::open(std::io::BufReader::new(f)).unwrap();
    let plan = LinearizationPlan::from_pdf(&mut pdf, true).unwrap();

    let widget = ObjectRef {
        number: 6,
        generation: 0,
    };

    // Widget must NOT be in part7 (other-pages-private).
    let private_set: BTreeSet<_> = plan.part4_other_pages_private.iter().copied().collect();
    assert!(
        !private_set.contains(&widget),
        "widget (obj 6) must NOT be in part4_other_pages_private after the OD filter fix"
    );

    // Widget must be in part4_objects() (via OD routing → part4_rest).
    let part4_set: BTreeSet<_> = plan.part4_objects().into_iter().collect();
    assert!(
        part4_set.contains(&widget),
        "widget (obj 6) must appear in part4_objects() after OD routing to part4_rest"
    );

    // page_hints[1].object_count must be 2, not 3.
    // Oracle: qpdf --show-linearization on the qpdf-processed fixture reports
    // Page 1: nobjects=2 (page dict + contents stream; widget is in pre-/O OD section).
    assert_eq!(
        plan.page_hints[1].object_count, 2,
        "page 1 object_count must be 2 (page dict + contents); widget in OD section not counted"
    );
}

/// OD ObjStm container NOT added as Part-8 SOHT entry when its members span
/// multiple later pages (r3443001371).
///
/// Fixture: 3-page PDF, AcroForm widget (obj 6) in BOTH page 1 AND page 2
/// /Annots.  Widget has page_reach==2 and is in open_document_set.  OD routing
/// sends it to part4_rest.  Its retained qpdf-shaped page-user map spans {1, 2},
/// which satisfies part8_container_nums' `container_pages.len()>=2` criterion.
///
/// Bug path without the fix:
///   canonical_shared_hints line 1242 appends the OD container as a Part-8 SOHT
///   entry → nshared_total > nshared_first_page (diverges from oracle).
///
/// With the fix (open_document_container_nums filter in the Part-8 append loop):
///   OD container is skipped → nshared_total == nshared_first_page == 2 ✓
#[test]
fn acroform_widget_page1_page2_od_container_excluded_from_part8_soht() {
    let bytes = linearize_generate("objstm-lin-acroform-widget-page1-page2.pdf");

    // Decode the linearization dump and verify nshared_total matches oracle.
    let dump = crate::linearization::show_linearization_bytes(&bytes, "widget-page1-page2")
        .expect("show-linearization decode");

    // Oracle: nshared_first_page=2, nshared_total=2 (no Part-8 OD container entry).
    assert!(
        dump.contains("nshared_first_page: 2"),
        "SOHT must have 2 first-page entries:\n{dump}"
    );
    assert!(
        dump.contains("nshared_total: 2"),
        "SOHT nshared_total must be 2 (no spurious Part-8 OD container entry):\n{dump}"
    );

    // Round-trip sanity.
    let mut pdf = crate::Pdf::open(std::io::Cursor::new(bytes)).expect("Pdf::open round-trip");
    let refs = canonical_object_refs(&mut pdf);
    assert!(!refs.is_empty(), "round-tripped doc must expose objects");
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// Linearize `fixture` with an explicit object-stream `mode` and forced version.
///
/// `use_generate` is derived from `mode`, mirroring the CLI (`main.rs`:
/// `use_generate = options.object_streams == Generate`). This matters for the
/// disable arm: a disable-mode write must build a disable-mode plan, otherwise
/// the open-document object placement would differ from qpdf's classic layout.
fn linearize_mode_force_version(fixture: &str, mode: ObjectStreamMode, force: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat")
        .join(fixture);

    let f1 = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
    let mut pdf = Pdf::open(std::io::BufReader::new(f1)).unwrap();
    let opts = WriterTestSettings {
        object_streams: mode,
        deterministic_id: true,
        force_version: Some(force.to_string()),
        ..WriterTestSettings::default()
    };
    write_linearized_with_settings(&mut pdf, &opts).unwrap()
}

#[path = "../../tests/common/mod.rs"]
mod common;
use common::PdfCanonicalTestExt;
#[allow(unused_imports)]
use common::{write_linearized_with_settings, WriterTestSettings};

/// Linearize `fixture` with `--object-streams=generate` AND a forced version.
fn linearize_generate_force_version(fixture: &str, force: &str) -> Vec<u8> {
    linearize_mode_force_version(fixture, ObjectStreamMode::Generate, force)
}

/// On an ObjStm-bearing SOURCE, a forced sub-1.5 header drops the inherited
/// ObjStm and produces a classic linearized output identically for all three
/// modes (qpdf 11.9.0: preserve/disable/generate are byte-identical here). This
/// covers the INHERITED case (`three-page-objstm.pdf` carries an ObjStm + xref
/// stream); `three-page.pdf` has no ObjStm so it cannot exercise the preserve
/// drop. Default build — backend-independent.
#[test]
fn linearize_force_below_1_5_collapses_all_modes_to_classic_on_objstm_source() {
    let fixture = "three-page-objstm.pdf";
    let preserve = linearize_mode_force_version(fixture, ObjectStreamMode::Preserve, "1.4");
    let disable = linearize_mode_force_version(fixture, ObjectStreamMode::Disable, "1.4");
    let generate = linearize_mode_force_version(fixture, ObjectStreamMode::Generate, "1.4");
    assert!(
        preserve.starts_with(b"%PDF-1.4\n"),
        "forced sub-1.5 header kept; got {:?}",
        String::from_utf8_lossy(&preserve[..16.min(preserve.len())])
    );
    assert_eq!(
        preserve, disable,
        "linearize preserve+force1.4 must equal disable+force1.4 on an ObjStm source"
    );
    assert_eq!(
        disable, generate,
        "linearize disable+force1.4 must equal generate+force1.4 on an ObjStm source"
    );
}

/// A forced sub-1.5 header suppresses object/xref-stream generation on the
/// linearized write path too: qpdf keeps the forced header and falls back to a
/// classic xref table (qpdf 11.9.0: `--linearize --object-streams=generate
/// --force-version=1.4` emits no `/ObjStm` and no xref stream). Without the gate
/// `three-page.pdf` packs one first-half ObjStm container (see
/// `three_page_generate_packs_first_half_container_before_e`).
#[test]
fn linearize_generate_force_version_below_1_5_suppresses_object_and_xref_streams() {
    let bytes = linearize_generate_force_version("three-page.pdf", "1.4");

    assert!(
        bytes.starts_with(b"%PDF-1.4\n"),
        "forced sub-1.5 header must be kept verbatim; got {:?}",
        String::from_utf8_lossy(&bytes[..16.min(bytes.len())])
    );
    assert_eq!(
        count_objstm_markers(&bytes),
        0,
        "force-version 1.4 must suppress ObjStm generation on the linearize path"
    );
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        !text.contains("/Type /XRef"),
        "force-version 1.4 must fall back to a classic xref table (no xref stream)"
    );

    // The suppressed linearized output still round-trips.
    let mut pdf = Pdf::open(Cursor::new(bytes.clone())).unwrap();
    let refs = canonical_object_refs(&mut pdf);
    assert!(
        !refs.is_empty(),
        "suppressed linearized doc must expose objects"
    );
    for r in refs {
        pdf.resolve_canonical_object(r)
            .unwrap_or_else(|e| panic!("object {r} did not resolve: {e}"));
    }
}

/// On the linearize path too, generate + force<1.5 must produce EXACTLY a
/// Disable-mode linearized write under the same forced header. Holds on the
/// default (miniz) build — both use flpdf's own deflate.
#[test]
fn linearize_generate_force_below_1_5_is_byte_identical_to_disable() {
    let gen = linearize_mode_force_version("three-page.pdf", ObjectStreamMode::Generate, "1.4");
    let dis = linearize_mode_force_version("three-page.pdf", ObjectStreamMode::Disable, "1.4");
    assert_eq!(
        gen, dis,
        "linearize generate + force<1.5 must be byte-identical to disable + force<1.5"
    );
}

/// The open-document ordering must remain consistent when object-stream
/// generation is disabled by a forced PDF version:
/// a generate-mode `LinearizationPlan` peels first-page open-document objects
/// (here an `/AcroForm` + widget) out of Part 2/3, so suppressing only the batch
/// plan left generate-mode ORDERING in the classic output. The fix rebuilds the
/// plan in disable mode, so generate + force<1.5 must equal disable + force<1.5
/// byte-for-byte on a fixture that carries such objects. `three-page.pdf` has
/// none, which is exactly why it missed this bug class. Default build — no qpdf,
/// no golden.
#[test]
fn linearize_generate_force_below_1_5_matches_disable_on_open_document_fixture() {
    let fixture = "objstm-lin-acroform-widget-page0-5-10.pdf";
    let gen = linearize_mode_force_version(fixture, ObjectStreamMode::Generate, "1.4");
    let dis = linearize_mode_force_version(fixture, ObjectStreamMode::Disable, "1.4");
    assert_eq!(
        gen, dis,
        "an /AcroForm fixture must linearize identically under generate+force1.4 \
         and disable+force1.4 — the suppressed plan must be rebuilt in disable mode, \
         not left in generate-mode ordering"
    );
}

/// Build a minimal one-page PDF whose content stream carries a numeric
/// `/Length` too short for its payload, forcing qpdf's stream-framing
/// recovery (`resolver.rs`'s `read_stream` "expected endstream" scan).
fn build_recoverable_length_pdf() -> Vec<u8> {
    let payload = b"BT /F1 12 Tf 72 720 Td (Hello) Tj ET";
    let wrong_length = payload.len() - 26;
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = [0usize; 6];

    offsets[1] = out.len();
    out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    offsets[2] = out.len();
    out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");

    offsets[3] = out.len();
    out.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );

    offsets[4] = out.len();
    out.extend_from_slice(b"4 0 obj\n<< /Length ");
    out.extend_from_slice(wrong_length.to_string().as_bytes());
    out.extend_from_slice(b" >>\nstream\n");
    out.extend_from_slice(payload);
    out.extend_from_slice(b"\nendstream\nendobj\n");

    offsets[5] = out.len();
    out.extend_from_slice(
        b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
    );

    let xref_offset = out.len();
    out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for &offset in &offsets[1..6] {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n");
    out.extend_from_slice(xref_offset.to_string().as_bytes());
    out.extend_from_slice(b"\n%%EOF");
    out
}

/// Regression for a content-loss bug introduced while fixing the
/// Generate-mode reporter denominator: counting the
/// to-be-generated ObjStm containers for progress accounting
/// (`compressible_objgens_qpdf_plan`) must run AFTER
/// `LinearizationPlan::from_pdf_with_object_stream_mode` has entered qpdf's
/// stream-framing recovery scope, not before it. Running it first resolves a
/// malformed stream outside that scope, which silently degrades the object
/// to missing/null instead of recovering it — the page's `/Contents` was
/// dropped entirely, with no error, in a corrupted-but-qpdf-recoverable
/// input. Confirmed byte-identical to qpdf 11.9.0's own recovered output on
/// this fixture; qpdf recovers all 37 bytes of the payload (three warnings:
/// "expected endstream" / "attempting to recover stream length" /
/// "recovered stream length: 37"), and the recovered text must survive
/// `--object-streams=generate` linearization no differently.
#[test]
fn linearize_generate_recovers_malformed_length_content_stream() {
    let bytes = build_recoverable_length_pdf();
    let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
    let settings = WriterTestSettings {
        object_streams: ObjectStreamMode::Generate,
        deterministic_id: true,
        // Uncompressed so the recovered payload's text survives byte-for-byte
        // into the output for a substring assertion — compression backend
        // (miniz vs zlib) is unrelated to the bug under test.
        compress_streams: CompressStreams::No,
        ..WriterTestSettings::default()
    };
    let out = write_linearized_with_settings(&mut pdf, &settings)
        .expect("a recoverable stream-length mismatch must not fail the write");

    assert_eq!(
        pdf.repair_diagnostics().entries().len(),
        3,
        "qpdf emits exactly three warnings recovering this stream: expected \
         endstream, attempting to recover, recovered stream length"
    );
    assert!(
        String::from_utf8_lossy(pdf.repair_diagnostics().entries()[2].get_message_detail())
            .contains("recovered stream length: 37"),
        "qpdf recovers the full 37-byte payload for this fixture"
    );

    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("Hello"),
        "the page's recovered content stream text must survive \
         --object-streams=generate linearization, not be silently dropped"
    );
}

/// Exercise qpdf's progress-setup ordering across every writer route that can
/// resolve source objects before emission: ordinary/linearized output,
/// preserved/generated object streams, and reporter registration on/off.
///
/// qpdf's `attempt_recovery` is document-wide (`QPDF.hh:1461`), so resolving
/// the object count for progress must see the same recovery permission as the
/// later writer walk. Before this ordering was corrected, registering a reporter exposed the
/// pre-route `get_object_count()` resolution and silently dropped this
/// recoverable content in all four reporter-enabled cases. The eight cases
/// must all retain the payload and all three qpdf recovery diagnostics.
#[test]
fn writer_progress_preserves_recoverable_stream_content_in_all_routes() {
    for linearized in [false, true] {
        for object_streams in [ObjectStreamMode::Preserve, ObjectStreamMode::Generate] {
            for reporter_registered in [false, true] {
                let mut pdf = Pdf::open(Cursor::new(build_recoverable_length_pdf()))
                    .expect("open recoverable stream fixture");
                let events = Rc::new(RefCell::new(Vec::new()));
                let events_for_reporter = Rc::clone(&events);

                let mut writer = PdfWriter::new(&mut pdf);
                writer.set_object_stream_mode(object_streams);
                writer.set_deterministic_id(true);
                writer.set_compress_streams(false);
                writer.set_linearization(linearized);
                if reporter_registered {
                    writer.register_progress_reporter(Box::new(move |percent| {
                        events_for_reporter.borrow_mut().push(percent);
                        Ok(())
                    }));
                }
                writer.set_output_memory().expect("configure memory output");
                writer.write().expect("write recoverable stream fixture");
                let output = writer.get_buffer().expect("take writer output");
                drop(writer);

                let diagnostics = pdf.repair_diagnostics();
                assert_eq!(
                    diagnostics.entries().len(),
                    3,
                    "linearized={linearized} object_streams={object_streams:?} \
                     reporter={reporter_registered}: qpdf emits three recovery diagnostics"
                );
                assert!(
                    String::from_utf8_lossy(diagnostics.entries()[2].get_message_detail())
                        .contains("recovered stream length: 37"),
                    "linearized={linearized} object_streams={object_streams:?} \
                     reporter={reporter_registered}: qpdf recovers the full payload"
                );
                assert_eq!(
                    !events.borrow().is_empty(),
                    reporter_registered,
                    "linearized={linearized} object_streams={object_streams:?} \
                     reporter={reporter_registered}: progress callback registration"
                );
                assert!(
                    String::from_utf8_lossy(&output).contains("Hello"),
                    "linearized={linearized} object_streams={object_streams:?} \
                     reporter={reporter_registered}: recovered content must survive"
                );
            }
        }
    }
}

/// qpdf's `--suppress-recovery` must remain effective during writing. The
/// writer recovery scope may not turn an explicit `repair: false` back on.
#[test]
fn writer_respects_explicit_recovery_suppression() {
    for linearized in [false, true] {
        for object_streams in [ObjectStreamMode::Disable, ObjectStreamMode::Generate] {
            let mut pdf = Pdf::open_mem_owned_with_options(
                build_recoverable_length_pdf(),
                PdfOpenOptions {
                    repair: false,
                    ..PdfOpenOptions::default()
                },
            )
            .expect("strict open must accept the valid xref table");

            let mut writer = PdfWriter::new(&mut pdf);
            writer.set_compress_streams(false);
            writer.set_linearization(linearized);
            writer.set_object_stream_mode(object_streams);
            writer.set_output_memory().expect("configure memory output");
            writer
                .write()
                .unwrap_or_else(|error| panic!("suppressed write failed: {error}"));
            let output = writer.get_buffer().expect("take writer output");
            drop(writer);

            let diagnostics = pdf.repair_diagnostics();
            assert_eq!(
                diagnostics.entries().len(),
                1,
                "linearized={linearized} object_streams={object_streams:?}: suppressed recovery must retain only the initial endstream warning"
            );
            assert!(
                String::from_utf8_lossy(diagnostics.entries()[0].get_message_detail())
                    .contains("expected endstream"),
                "linearized={linearized} object_streams={object_streams:?}: got {:?}",
                diagnostics.entries()[0].get_message_detail()
            );
            assert!(
                diagnostics
                    .entries()
                    .iter()
                    .all(|entry| !String::from_utf8_lossy(entry.get_message_detail()).contains("recovered stream length")),
                "linearized={linearized} object_streams={object_streams:?}: suppressed recovery must not recover the malformed stream"
            );
            assert!(
                !String::from_utf8_lossy(&output).contains("Hello"),
                "linearized={linearized} object_streams={object_streams:?}: suppressed recovery must omit the unrecoverable content stream"
            );
        }
    }
}
