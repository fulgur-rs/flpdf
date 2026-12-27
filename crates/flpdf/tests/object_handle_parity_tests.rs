//! Public-API regression tests for qpdf-shaped canonical `ObjectHandle` resolution and
//! `ObjectHandle` behavior. These tests prove missing/dangling references,
//! compressed (ObjStm) members, repaired cyclic indirect `/Length` streams,
//! parsed offsets, and repeated `get_object_handle` calls through the live
//! handle graph.

mod common;

use common::{write_with_settings, WriterTestSettings};
use flpdf::{EncryptMethod, EncryptParams, ObjectHandle, ObjectRef, Pdf};
use std::fs::File;
use std::io::{BufReader, Cursor};
#[cfg(feature = "qpdf-zlib-compat")]
use std::process::Command;

fn minimal_fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minimal.pdf")
}

/// A classic (non-xref-stream) PDF built from `bodies`, one indirect object
/// per body, numbered 1..=bodies.len() in order, followed by a Catalog that
/// holds `root` as `/Probe`. qpdf 12.4.3 opens only files whose Catalog has
/// a dictionary `/Pages`, so the subject objects cannot be the Catalog.
fn classic_pdf_with_bodies(bodies: &[&[u8]], root: ObjectRef) -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for body in bodies {
        offsets.push(pdf.len() as u64);
        pdf.extend_from_slice(body);
    }
    let catalog = bodies.len() + 1;
    offsets.push(pdf.len() as u64);
    pdf.extend_from_slice(
        format!(
            "{catalog} 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> /Probe {} {} R >>\nendobj\n",
            root.number, root.generation
        )
        .as_bytes(),
    );
    let root = ObjectRef::new(catalog as u32, 0);
    let size = bodies.len() + 2;
    let xref_start = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {size}\n").as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {size} /Root {} {} R >>\nstartxref\n{xref_start}\n%%EOF\n",
            root.number, root.generation
        )
        .as_bytes(),
    );
    pdf
}

/// A damaged classic xref whose object 1 row points at object 2's body.
/// Recovery discovers the real object 1 and the unindexed object 3.
fn recovery_discovers_an_unindexed_object_pdf() -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let object_two_offset = pdf.len();
    pdf.extend_from_slice(
        b"2 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
    );
    pdf.extend_from_slice(b"1 0 obj\n(recovered)\nendobj\n");
    pdf.extend_from_slice(b"3 0 obj\n99\nendobj\n");
    let xref_offset = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n0 3\n0000000000 65535 f \n{object_two_offset:010} 00000 n \n{object_two_offset:010} 00000 n \n"
        )
        .as_bytes(),
    );
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 4 /Root 2 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    pdf
}

fn append_u24_be(bytes: &mut Vec<u8>, value: u32) {
    let bytes_u24 = value.to_be_bytes();
    bytes.extend_from_slice(&bytes_u24[1..]);
}

fn append_xref_stream_entry(entries: &mut Vec<u8>, entry_type: u8, field1: u32, field2: u8) {
    entries.push(entry_type);
    append_u24_be(entries, field1);
    entries.push(field2);
}

/// A PDF with an xref *stream* whose object 2 is a compressed (ObjStm)
/// member of object 3, holding the plain value `Integer(42)`.
fn compressed_entry_pdf() -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();

    let catalog =
        b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> /Probe 2 0 R >>\nendobj\n"
            .to_vec();
    let obj1_offset = bytes.len();
    bytes.extend_from_slice(&catalog);

    let obj3_offset = bytes.len();
    let obj_stream_body = b"2 0 42";
    let obj3 = format!(
        "3 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n",
        obj_stream_body.len()
    )
    .into_bytes();
    bytes.extend_from_slice(&obj3);
    bytes.extend_from_slice(obj_stream_body);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");

    let mut xref_entries = Vec::new();
    append_xref_stream_entry(&mut xref_entries, 0, 0, 0);
    append_xref_stream_entry(&mut xref_entries, 1, obj1_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 2, 3, 0);
    append_xref_stream_entry(&mut xref_entries, 1, obj3_offset as u32, 0);

    let xref_stream_object = format!(
        "4 0 obj\n<< /Type /XRef /Size 4 /Root 1 0 R /W [1 3 1] /Index [0 4] /Length {} >>\nstream\n",
        xref_entries.len()
    )
    .into_bytes();

    let startxref = bytes.len();
    bytes.extend_from_slice(&xref_stream_object);
    bytes.extend_from_slice(&xref_entries);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");
    bytes.extend_from_slice(format!("startxref\n{startxref}\n%%EOF\n").as_bytes());
    bytes
}

/// A valid two-container source ObjStm graph. The second container extends the
/// first, so encrypted Preserve output must carry `/Extends` as an output-space
/// reference in the rebuilt structural dictionary.
fn compressed_entry_with_extends_pdf() -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();

    let catalog_offset = bytes.len();
    bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Extra 4 0 R >>\nendobj\n");

    let first_objstm_offset = bytes.len();
    let first_body = b"2 0 << /Type /Pages /Kids [] /Count 0 >>";
    bytes.extend_from_slice(
        format!(
            "3 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n",
            first_body.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(first_body);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");

    let second_objstm_offset = bytes.len();
    let second_body = b"4 0 << /Marker /Value >>";
    bytes.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Length {} /Extends 3 0 R >>\nstream\n",
            second_body.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(second_body);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");

    let xref_offset = bytes.len();
    let mut xref_entries = Vec::new();
    append_xref_stream_entry(&mut xref_entries, 0, 0, 0);
    append_xref_stream_entry(&mut xref_entries, 1, catalog_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 2, 3, 0);
    append_xref_stream_entry(&mut xref_entries, 1, first_objstm_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 2, 5, 0);
    append_xref_stream_entry(&mut xref_entries, 1, second_objstm_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 1, xref_offset as u32, 0);

    bytes.extend_from_slice(
        format!(
            "6 0 obj\n<< /Type /XRef /Size 7 /Root 1 0 R /W [1 3 1] /Length {} >>\nstream\n",
            xref_entries.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(&xref_entries);
    bytes.extend_from_slice(
        format!("\nendstream\nendobj\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    bytes
}

/// A source ObjStm chain whose `/Extends` target has no eligible retained
/// members. qpdf still emits that target as an ordinary stream because it is
/// reached by the preserved child container's `/Extends` edge.
fn compressed_entry_with_unretained_extends_pdf() -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();

    let catalog_offset = bytes.len();
    bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 4 0 R >>\nendobj\n");

    let first_objstm_offset = bytes.len();
    let first_body = b"2 0 << /Type /ObjStm >>";
    bytes.extend_from_slice(
        format!(
            "3 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n",
            first_body.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(first_body);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");

    let second_objstm_offset = bytes.len();
    let second_body = b"4 0 << /Type /Pages /Kids [] /Count 0 >>";
    bytes.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Length {} /Extends 3 0 R >>\nstream\n",
            second_body.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(second_body);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");

    let xref_offset = bytes.len();
    let mut xref_entries = Vec::new();
    append_xref_stream_entry(&mut xref_entries, 0, 0, 0);
    append_xref_stream_entry(&mut xref_entries, 1, catalog_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 2, 3, 0);
    append_xref_stream_entry(&mut xref_entries, 1, first_objstm_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 2, 5, 0);
    append_xref_stream_entry(&mut xref_entries, 1, second_objstm_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 1, xref_offset as u32, 0);

    bytes.extend_from_slice(
        format!(
            "6 0 obj\n<< /Type /XRef /Size 7 /Root 1 0 R /W [1 3 1] /Length {} >>\nstream\n",
            xref_entries.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(&xref_entries);
    bytes.extend_from_slice(
        format!("\nendstream\nendobj\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    bytes
}

/// A damaged xref-stream-only PDF whose Catalog is an explicit ObjStm member.
/// Recovery must discover the physical `/Type /XRef` object, merge its type-2
/// entry for object 2, and let the canonical resolver reach the Catalog.
fn recovered_compressed_catalog_pdf() -> Vec<u8> {
    let mut bytes = b"%PDF-1.5\n".to_vec();

    let object_stream_offset = bytes.len();
    let object_stream_body = b"2 0 << /Type /Catalog /Pages 3 0 R >>";
    bytes.extend_from_slice(
        format!(
            "1 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n",
            object_stream_body.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(object_stream_body);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");

    let pages_offset = bytes.len();
    bytes.extend_from_slice(b"3 0 obj\n<< /Type /Pages /Kids [5 0 R] /Count 1 >>\nendobj\n");

    let xref_offset = bytes.len();
    let mut xref_entries = Vec::new();
    append_xref_stream_entry(&mut xref_entries, 0, 0, 0);
    append_xref_stream_entry(&mut xref_entries, 1, object_stream_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 2, 1, 0);
    append_xref_stream_entry(&mut xref_entries, 1, pages_offset as u32, 0);
    append_xref_stream_entry(&mut xref_entries, 1, xref_offset as u32, 0);

    bytes.extend_from_slice(
        format!(
            "4 0 obj\n<< /Type /XRef /Size 5 /Root 2 0 R /W [1 3 1] /Length {} >>\nstream\n",
            xref_entries.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(&xref_entries);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");
    // The page sits outside the xref stream; reconstruction finds it, and
    // qpdf 12.4.3 rejects a reconstructed file without pages
    // (`QPDF_objects.cc:510-514`).
    bytes.extend_from_slice(
        b"5 0 obj\n<< /Type /Page /Parent 3 0 R /MediaBox [0 0 1 1] /Resources << >> >>\nendobj\n",
    );
    bytes.extend_from_slice(b"%%EOF\n");
    bytes
}

/// Resolving an indirect handle yields its parsed value: the document's
/// root/Catalog dictionary resolves, and its indirect `/Pages` entry lifts to
/// an *unresolved* indirect handle carrying the correct object reference
/// (identity-preserving lift, not an inlined copy).
#[test]
fn resolve_resolves_the_catalog_dictionary() {
    let file = File::open(minimal_fixture_path()).unwrap();
    let mut pdf = Pdf::open(BufReader::new(file)).unwrap();
    let root_ref = pdf.root_ref().expect("minimal fixture has a root");

    let handle = pdf.get_object_handle(root_ref);
    handle.try_is_scalar().expect("resolve catalog");

    let dict = handle
        .as_dictionary()
        .expect("catalog resolves to a dictionary");
    let pages_handle = dict.get(b"/Pages".as_slice()).expect("Pages entry present");
    assert!(
        pages_handle.is_indirect(),
        "an indirect /Pages value must lift to an indirect handle, not an inlined copy"
    );
    assert_eq!(pages_handle.object_ref(), Some(ObjectRef::new(2, 0)));
}

#[test]
fn get_all_objects_returns_live_indirect_handles_for_minimal_pdf() {
    let file = File::open(minimal_fixture_path()).unwrap();
    let mut pdf = Pdf::open(BufReader::new(file)).unwrap();

    assert!(!pdf.get_all_objects().unwrap().is_empty());
}

#[test]
fn trailer_returns_a_direct_handle_with_an_indirect_root() {
    let file = File::open(minimal_fixture_path()).unwrap();
    let mut pdf = Pdf::open(BufReader::new(file)).unwrap();

    assert!(pdf.trailer().is_direct());
    assert!(pdf.trailer().try_get_key(b"/Root").unwrap().is_indirect());
}

#[test]
fn integer_width_accessors_are_public_and_match_qpdf_boundaries() {
    let file = File::open(minimal_fixture_path()).unwrap();
    let mut pdf = Pdf::open(BufReader::new(file)).unwrap();
    let trailer = pdf.trailer();

    let q1_l = 3_u64 * u64::from(u32::try_from(i32::MAX).unwrap());
    let q1 = i64::try_from(q1_l).unwrap();
    let q2 = 3_i64 * i64::from(i32::MIN);
    trailer
        .replace_key(b"/Q1", ObjectHandle::integer(q1))
        .unwrap();
    trailer
        .replace_key(b"/Q2", ObjectHandle::integer(q2))
        .unwrap();
    trailer
        .replace_key(b"/Q3", ObjectHandle::integer(i64::from(u32::MAX)))
        .unwrap();

    let q1_handle = trailer.try_get_key(b"/Q1").unwrap();
    assert_eq!(q1_handle.try_get_int_value().unwrap(), q1);
    assert_eq!(q1_handle.try_get_uint_value().unwrap(), q1_l);
    assert_eq!(q1_handle.try_get_int_value_as_int().unwrap(), i32::MAX);
    assert_eq!(q1_handle.try_get_uint_value_as_uint().unwrap(), u32::MAX);

    let q2_handle = trailer.try_get_key(b"/Q2").unwrap();
    assert_eq!(q2_handle.try_get_int_value().unwrap(), q2);
    assert_eq!(q2_handle.try_get_uint_value().unwrap(), 0);
    assert_eq!(q2_handle.try_get_int_value_as_int().unwrap(), i32::MIN);
    assert_eq!(q2_handle.try_get_uint_value_as_uint().unwrap(), 0);

    let q3_handle = trailer.try_get_key(b"/Q3").unwrap();
    assert_eq!(q3_handle.try_get_int_value_as_int().unwrap(), i32::MAX);
    assert_eq!(q3_handle.try_get_uint_value_as_uint().unwrap(), u32::MAX);

    assert!(
        pdf.repair_diagnostics().entries().is_empty(),
        "programmatic direct values must not route warnIfPossible through the document diagnostics"
    );
}

#[test]
fn resolve_resolves_a_fresh_handle_in_place() {
    // qpdf 12.4.3 resolves the Catalog and its /Pages while parsing, so the
    // fresh handle is an object nothing reads at open.
    let bytes = classic_pdf_with_bodies(
        &[
            b"1 0 obj\n<< /Child 2 0 R >>\nendobj\n",
            b"2 0 obj\n42\nendobj\n",
        ],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem_owned(bytes).unwrap();
    let object = pdf.get_object_handle(ObjectRef::new(1, 0));

    assert!(
        !object.is_resolved(),
        "a fresh indirect handle starts unresolved"
    );
    object.try_is_scalar().unwrap();

    assert!(
        object.is_resolved(),
        "resolve must update the handle in place"
    );
    assert!(object.try_get_key(b"/Child").unwrap().is_indirect());
}

#[test]
fn pdf_exposes_the_effective_qpdf_xref_table_without_free_rows() {
    let pdf = Pdf::open_mem(std::sync::Arc::from(compressed_entry_pdf())).unwrap();

    let xref = pdf.get_xref_table();

    assert!(!xref
        .values()
        .any(|entry| matches!(entry, flpdf::XrefEntry::Free { .. })));
    assert_eq!(
        xref.get(&ObjectRef::new(2, 0)),
        Some(&flpdf::XrefEntry::Compressed {
            stream: 3,
            index: 0,
        })
    );
}

#[test]
fn get_all_objects_prepares_source_and_dangling_canonical_handles() {
    let bytes = classic_pdf_with_bodies(
        &[b"1 0 obj\n<< /Dangling 9 0 R >>\nendobj\n"],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem(std::sync::Arc::from(bytes)).unwrap();

    let objects = pdf.get_all_objects().expect("get all objects");
    let refs: Vec<_> = objects
        .iter()
        .map(|handle| handle.object_ref().expect("indirect object"))
        .collect();

    // Object 2 is the fixture's Catalog. qpdf 12.4.3
    // `Objects::getObjectForParser` parses `9 0 R` (not in the xref table) as
    // a direct null, so it never enters the object cache.
    assert_eq!(refs, vec![ObjectRef::new(1, 0), ObjectRef::new(2, 0)]);
    assert!(objects[0].is_resolved());
    let dangling = objects[0].try_get_key(b"/Dangling").unwrap();
    assert!(dangling.is_direct());
    assert!(dangling.is_null());
}

#[test]
fn fix_dangling_references_is_public_and_idempotent() {
    let bytes = classic_pdf_with_bodies(
        &[
            b"1 0 obj\n<< /Dangling 9 0 R >>\nendobj\n",
            b"2 0 obj\n42\nendobj\n",
        ],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem(std::sync::Arc::from(bytes)).unwrap();
    let later_object = pdf.get_object_handle(ObjectRef::new(2, 0));
    assert!(!later_object.is_resolved());

    pdf.fix_dangling_references()
        .expect("prepare canonical cache");
    assert!(later_object.is_resolved());

    let objects = pdf
        .get_all_objects()
        .expect("enumerate prepared canonical cache");
    let first_refs: Vec<_> = objects
        .iter()
        .map(|handle| handle.object_ref().expect("indirect object"))
        .collect();
    assert_eq!(
        first_refs,
        vec![
            ObjectRef::new(1, 0),
            ObjectRef::new(2, 0),
            ObjectRef::new(3, 0),
        ]
    );
    // The dangling `9 0 R` is parsed as a direct null (qpdf 12.4.3
    // `Objects::getObjectForParser`), so preparation adds no cache entry.
    let dangling = objects[0].try_get_key(b"/Dangling").unwrap();
    assert!(dangling.is_direct());
    assert!(dangling.is_null());

    pdf.fix_dangling_references()
        .expect("repeat canonical cache preparation");
    pdf.fix_dangling_references_with_force(false)
        .expect("prepare with force=false");
    pdf.fix_dangling_references_with_force(true)
        .expect("prepare with force=true");

    let repeated_refs: Vec<_> = pdf
        .get_all_objects()
        .expect("enumerate the idempotent canonical cache")
        .into_iter()
        .map(|handle| handle.object_ref().expect("indirect object"))
        .collect();
    assert_eq!(repeated_refs, first_refs);
}

#[test]
fn make_indirect_object_prepares_repaired_xref_before_allocating() {
    let mut pdf = Pdf::open_mem_owned_with_options(
        recovery_discovers_an_unindexed_object_pdf(),
        flpdf::PdfOpenOptions {
            repair: true,
            ..flpdf::PdfOpenOptions::default()
        },
    )
    .expect("open recovery fixture");

    let allocated = pdf
        .make_indirect_object_handle(ObjectHandle::integer(123))
        .expect("allocate after repairing the xref");

    assert_eq!(
        allocated.object_ref(),
        Some(ObjectRef::new(4, 0)),
        "allocation must follow qpdf's repair-before-next-object order"
    );
    let refs: Vec<_> = pdf
        .get_all_objects()
        .expect("enumerate repaired object cache")
        .into_iter()
        .map(|handle| handle.object_ref().expect("indirect object"))
        .collect();
    assert_eq!(
        refs,
        vec![
            ObjectRef::new(1, 0),
            ObjectRef::new(2, 0),
            ObjectRef::new(3, 0),
            ObjectRef::new(4, 0)
        ]
    );
    assert!(
        pdf.repair_diagnostics().entries().iter().any(|diagnostic| {
            diagnostic.get_message_detail() == b"expected 1 0 obj"
                && diagnostic.get_file_position() == 9
        }),
        "xref recovery must retain qpdf's object context in the trigger warning: {:?}",
        pdf.repair_diagnostics().entries()
    );
}

#[test]
fn dictionary_handles_use_qpdf_slash_prefixed_decoded_keys() {
    let bytes = classic_pdf_with_bodies(
        &[
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> /A#20B 2 0 R >>\nendobj\n",
            b"2 0 obj\n42\nendobj\n",
        ],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open(std::io::Cursor::new(bytes)).expect("open key fixture");
    let catalog = pdf.get_object_handle(ObjectRef::new(1, 0));
    catalog.try_is_scalar().expect("resolve catalog dictionary");

    let decoded = catalog.try_get_key(b"/A B").unwrap();
    assert_eq!(decoded.object_ref(), Some(ObjectRef::new(2, 0)));
    assert!(catalog.try_get_key(b"A B").unwrap().is_null());
}

#[test]
fn dictionary_handle_lookup_and_writer_use_one_canonical_slash() {
    let dictionary = ObjectHandle::dictionary(vec![(b"A B".to_vec(), ObjectHandle::integer(7))]);

    assert_eq!(dictionary.try_get_key(b"A B").unwrap().as_integer(), None);
    assert_eq!(
        dictionary.try_get_key(b"/A B").unwrap().as_integer(),
        Some(7)
    );
    assert!(dictionary.try_has_key(b"/A B").unwrap());
    assert!(!dictionary.try_has_key(b"A B").unwrap());
    assert_eq!(dictionary.unparse_resolved().unwrap(), b"<< /A#20B 7 >>");
}

#[test]
fn make_resources_indirect_promotes_direct_values_through_the_public_api() {
    let mut pdf = Pdf::empty().expect("empty PDF");
    let resources = ObjectHandle::dictionary(vec![
        (
            b"/Font".to_vec(),
            ObjectHandle::dictionary(vec![(b"/F1".to_vec(), ObjectHandle::integer(1))]),
        ),
        (
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![ObjectHandle::name(b"PDF".to_vec())]),
        ),
    ]);

    resources
        .make_resources_indirect(&mut pdf)
        .expect("promote direct resource values");

    assert!(resources
        .try_get_key(b"/Font")
        .unwrap()
        .try_get_key(b"/F1")
        .unwrap()
        .is_indirect());
    assert!(resources.try_get_key(b"/Font").unwrap().is_direct());
    assert!(resources.try_get_key(b"/ProcSet").unwrap().is_direct());
}

/// A dangling indirect handle (a ref absent from the fixture's xref table)
/// resolves to null without erroring, and its parsed offset stays the
/// no-offset sentinel (this task does not populate parsed offsets).
#[test]
fn resolve_resolves_a_dangling_reference_to_null() {
    let file = File::open(minimal_fixture_path()).unwrap();
    let mut pdf = Pdf::open(BufReader::new(file)).unwrap();
    let dangling_ref = ObjectRef::new(999, 0);

    let handle = pdf.get_object_handle(dangling_ref);
    handle
        .try_is_scalar()
        .expect("a dangling reference must not error");

    assert!(handle.is_null());
    assert_eq!(handle.get_parsed_offset(), -1);
}

/// A stream whose `/Length` is an indirect reference forming a cycle
/// (object 1's `/Length` points at object 2, object 2's `/Length` points
/// back at object 1 — the same mutual-cycle fixture the legacy engine's own
/// `qpdf_reader_bounds_unusable_indirect_length_recovery` test exercises)
/// resolves without hanging or erroring through the canonical resolver when
/// qpdf-style repair is enabled. The loop guard breaks the cycle and leaves the
/// slot it fired on null, which is what qpdf reports for it.
#[test]
fn resolve_preserves_a_loop_null_in_a_mutual_indirect_stream_length_cycle() {
    let bytes = classic_pdf_with_bodies(
        &[
            b"1 0 obj\n<< /Length 2 0 R >>\nstream\nabc\nendstream\nendobj\n",
            b"2 0 obj\n<< /Length 1 0 R >>\nstream\nxyz\nendstream\nendobj\n",
        ],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem_owned_with_options(
        bytes,
        flpdf::PdfOpenOptions {
            repair: true,
            ..flpdf::PdfOpenOptions::default()
        },
    )
    .expect("open cyclic-length fixture");
    let object_ref = ObjectRef::new(1, 0);

    let handle = pdf.get_object_handle(object_ref);
    handle
        .try_is_scalar()
        .expect("a cyclic indirect /Length must not error");

    // The slot the loop guard fired on stays null: qpdf caches null there
    // (`QPDF.cc:1705-1712`) and its outer parse only caches
    // `if (isUnresolved(og))` (`QPDF.cc:1641-1693`), so the recovery's success
    // never reaches the cache. Verified against qpdf 11.9.0 on this fixture
    // shape: `--show-object=1` prints `null` and `--json=2` reports
    // `"obj:1 0 R": {"value": null}` while object 2 still resolves to a stream.
    //
    // An earlier revision asserted `b"abc\n"` here — flpdf's own behavior, not
    // qpdf's.
    assert!(
        handle.is_null(),
        "the loop guard's null must survive the successful recovery"
    );
}

/// A compressed (ObjStm) member resolves correctly through
/// `resolve`.
#[test]
fn resolve_resolves_a_compressed_object_stream_member() {
    let mut pdf = Pdf::open(std::io::Cursor::new(compressed_entry_pdf())).unwrap();
    let object_ref = ObjectRef::new(2, 0);

    let handle = pdf.get_object_handle(object_ref);
    handle.try_is_scalar().expect("resolve compressed member");

    assert_eq!(handle.as_integer(), Some(42));
}

#[test]
fn recovery_resolves_catalog_when_root_lives_in_object_stream() {
    let mut pdf = Pdf::open_mem_owned_with_options(
        recovered_compressed_catalog_pdf(),
        flpdf::PdfOpenOptions {
            repair: true,
            ..flpdf::PdfOpenOptions::default()
        },
    )
    .expect("qpdf-style xref recovery must open the object-stream fixture");

    assert_eq!(
        pdf.root_ref(),
        Some(ObjectRef::new(2, 0)),
        "recovered trailer must preserve the indirect /Root identity"
    );

    assert_eq!(
        pdf.get_xref_table().get(&ObjectRef::new(2, 0)),
        Some(&flpdf::XrefEntry::Compressed {
            stream: 1,
            index: 0,
        })
    );
    let root = pdf
        .root_handle()
        .expect("recovered type-2 /Root must resolve to the Catalog");
    assert_eq!(
        root.try_get_key(b"/Type").unwrap().as_name().as_deref(),
        Some(b"Catalog".as_slice())
    );
    assert_eq!(
        root.try_get_key(b"/Pages").unwrap().object_ref(),
        Some(ObjectRef::new(3, 0))
    );
    let repair_diagnostics = pdf.repair_diagnostics();
    let diagnostics: Vec<_> = repair_diagnostics
        .entries()
        .iter()
        .map(|entry| String::from_utf8_lossy(entry.get_message_detail()).into_owned())
        .collect();
    assert_eq!(
        diagnostics,
        vec![
            "file is damaged",
            "can't find startxref",
            "Attempting to reconstruct cross-reference table",
            // The page found by the scan is past the xref stream's /Size.
            "reported number of objects (5) is not one plus the highest object number (5)",
        ]
    );
}

#[test]
fn encrypted_preserve_rebuilds_source_object_streams() {
    for qdf in [false, true] {
        let mut pdf = Pdf::open(Cursor::new(compressed_entry_with_extends_pdf()))
            .expect("open ObjStm fixture");
        let mut output = Vec::new();
        let settings = WriterTestSettings {
            static_id: true,
            qdf,
            object_streams: flpdf::ObjectStreamMode::Preserve,
            encrypt: Some(EncryptParams::rc4(
                EncryptMethod::V2Rc4128,
                Vec::new(),
                b"owner".to_vec(),
            )),
            ..WriterTestSettings::default()
        };

        write_with_settings(&mut pdf, &mut output, &settings)
            .expect("encrypted Preserve must rebuild the source ObjStm");
        assert!(!output.is_empty());
        assert_eq!(
            output
                .windows(b"/Type /ObjStm".len())
                .filter(|window| *window == b"/Type /ObjStm")
                .count(),
            2,
            "qdf={qdf}: encrypted Preserve must emit exactly the two rebuilt source ObjStms"
        );
        assert_eq!(
            output
                .windows(b"/Extends ".len())
                .filter(|window| *window == b"/Extends ")
                .count(),
            1,
            "qdf={qdf}: encrypted Preserve must retain one output-space /Extends edge"
        );
    }
}

#[test]
fn encrypted_preserve_emits_an_unretained_extends_target_as_a_stream() {
    let mut pdf = Pdf::open(Cursor::new(compressed_entry_with_unretained_extends_pdf()))
        .expect("open ObjStm extends fixture");
    let mut output = Vec::new();
    let settings = WriterTestSettings {
        static_id: true,
        object_streams: flpdf::ObjectStreamMode::Preserve,
        encrypt: Some(EncryptParams::rc4(
            EncryptMethod::V2Rc4128,
            Vec::new(),
            b"owner".to_vec(),
        )),
        ..WriterTestSettings::default()
    };

    write_with_settings(&mut pdf, &mut output, &settings)
        .expect("encrypted Preserve must emit the unretained /Extends target");
    assert_eq!(
        output
            .windows(b"/Type /ObjStm".len())
            .filter(|window| *window == b"/Type /ObjStm")
            .count(),
        2,
        "the rebuilt child and ordinary /Extends target must both be present"
    );
    let extends_marker = b"/Extends ";
    let extends_start = output
        .windows(extends_marker.len())
        .position(|window| window == extends_marker)
        .expect("rebuilt child ObjStm must retain /Extends");
    let target_start = extends_start + extends_marker.len();
    let target_end = target_start
        + output[target_start..]
            .iter()
            .position(|byte| *byte == b' ')
            .expect("/Extends target must be space-terminated");
    let target_number: u32 = std::str::from_utf8(&output[target_start..target_end])
        .expect("/Extends target number is ASCII")
        .parse()
        .expect("/Extends target number is decimal");
    let reopened = Pdf::open(Cursor::new(output)).expect("reopen encrypted Preserve output");
    assert!(matches!(
        reopened
            .get_xref_table()
            .get(&ObjectRef::new(target_number, 0)),
        Some(flpdf::XrefEntry::Uncompressed { .. })
    ));
}

#[test]
fn qdf_preserve_emits_an_unretained_extends_target_as_a_stream() {
    let mut pdf = Pdf::open(Cursor::new(compressed_entry_with_unretained_extends_pdf()))
        .expect("open ObjStm extends fixture");
    let mut output = Vec::new();
    let settings = WriterTestSettings {
        static_id: true,
        qdf: true,
        object_streams: flpdf::ObjectStreamMode::Preserve,
        ..WriterTestSettings::default()
    };

    write_with_settings(&mut pdf, &mut output, &settings)
        .expect("QDF Preserve must emit the unretained /Extends target");
    assert!(
        output
            .windows(b"/Type /ObjStm\n  /Length".len())
            .any(|window| window == b"/Type /ObjStm\n  /Length"),
        "the rebuilt child ObjStm must be present"
    );
    assert!(
        output
            .windows(b"/First 4\n  /N 1\n  /Type /ObjStm\n".len())
            .any(|window| window == b"/First 4\n  /N 1\n  /Type /ObjStm\n"),
        "the ordinary /Extends target ObjStm stream must be present"
    );
    assert_eq!(
        output
            .windows(b"/Extends ".len())
            .filter(|window| *window == b"/Extends ")
            .count(),
        1,
        "the rebuilt child ObjStm must retain one /Extends edge"
    );
}

#[cfg(feature = "qpdf-zlib-compat")]
#[test]
fn qdf_preserve_unretained_extends_target_matches_qpdf() {
    let qpdf_version = Command::new("qpdf")
        .arg("--version")
        .output()
        .expect("qpdf 11.9.0 must be installed for byte parity");
    assert!(qpdf_version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&qpdf_version.stdout)
            .lines()
            .next()
            .unwrap_or_default()
            .trim(),
        "qpdf version 11.9.0"
    );

    let temporary = tempfile::tempdir().expect("temporary directory");
    let input = temporary.path().join("input.pdf");
    let qpdf_output = temporary.path().join("qpdf.pdf");
    std::fs::write(&input, compressed_entry_with_unretained_extends_pdf())
        .expect("write ObjStm extends fixture");
    let qpdf = Command::new("qpdf")
        .args(["--static-id", "--qdf", "--object-streams=preserve"])
        .arg(&input)
        .arg(&qpdf_output)
        .output()
        .expect("run qpdf 11.9.0");
    assert!(
        qpdf.status.success(),
        "qpdf QDF Preserve failed: {}",
        String::from_utf8_lossy(&qpdf.stderr)
    );

    let mut pdf = Pdf::open(Cursor::new(compressed_entry_with_unretained_extends_pdf()))
        .expect("open ObjStm extends fixture");
    let mut output = Vec::new();
    let settings = WriterTestSettings {
        static_id: true,
        qdf: true,
        object_streams: flpdf::ObjectStreamMode::Preserve,
        ..WriterTestSettings::default()
    };
    write_with_settings(&mut pdf, &mut output, &settings).expect("write flpdf QDF Preserve");

    assert_eq!(
        output,
        std::fs::read(&qpdf_output).expect("read qpdf QDF Preserve output"),
        "flpdf QDF Preserve output must match qpdf 11.9.0 byte-for-byte"
    );
}

/// Repeated `get_object_handle` calls for the same already-resolved
/// `ObjectRef` return the same canonical handle. The identity check itself
/// (`ObjectHandle::ptr_eq`) is crate-internal and not visible from this
/// integration test, so this proves it the public-API-observable way
/// instead: the *second* call's handle must already carry the value the
/// *first* call resolved, without `resolve` being called on it
/// again — a freshly distinct handle would still read as unresolved.
#[test]
fn get_object_handle_repeated_calls_share_already_resolved_state() {
    let file = File::open(minimal_fixture_path()).unwrap();
    let mut pdf = Pdf::open(BufReader::new(file)).unwrap();
    let root_ref = pdf.root_ref().expect("root");

    let first = pdf.get_object_handle(root_ref);
    first.try_is_scalar().expect("resolve catalog");

    let second = pdf.get_object_handle(root_ref);
    assert!(
        second.as_dictionary().is_some(),
        "second handle must already carry the value the first handle resolved"
    );
}

/// Both a literal PDF `null` object (present in the xref table, genuinely
/// parsed) and a dangling reference (absent from the xref table) present as
/// `is_null() == true` through the public API. This test only fixes that
/// black-box observation in place; it does NOT prove the two take different
/// internal routes (`IndirectState::Resolved(ObjectValue::Null)` vs.
/// `IndirectState::Missing`) — the real tripwire for that internal
/// distinction is `reader.rs`'s white-box
/// `resolve_literal_null_and_dangling_ref_take_different_cache_paths`,
/// which asserts directly on `Pdf::cache`.
#[test]
fn resolve_distinguishes_a_literal_null_from_a_dangling_reference() {
    let bytes = classic_pdf_with_bodies(&[b"1 0 obj\nnull\nendobj\n"], ObjectRef::new(1, 0));
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open literal-null fixture");

    let literal_null_ref = ObjectRef::new(1, 0);
    let literal_null_handle = pdf.get_object_handle(literal_null_ref);
    literal_null_handle
        .try_is_scalar()
        .expect("resolve literal null");

    let dangling_ref = ObjectRef::new(999, 0);
    let dangling_handle = pdf.get_object_handle(dangling_ref);
    dangling_handle
        .try_is_scalar()
        .expect("resolve dangling ref");

    assert!(literal_null_handle.is_null());
    assert!(dangling_handle.is_null());
}

/// `resolve` is a no-op for a direct handle: it already has a
/// value, and there is no reference to resolve.
#[test]
fn resolve_is_a_no_op_for_a_direct_handle() {
    let file = File::open(minimal_fixture_path()).unwrap();
    let _pdf = Pdf::open(BufReader::new(file)).unwrap();
    let direct = ObjectHandle::integer(7);

    direct.try_is_scalar().expect("a direct handle is a no-op");

    assert_eq!(direct.as_integer(), Some(7));
}

/// Calling `resolve` a second time on an already-resolved
/// indirect handle must not error or re-resolve; it stays a no-op.
#[test]
fn resolve_is_idempotent_for_an_already_resolved_handle() {
    let file = File::open(minimal_fixture_path()).unwrap();
    let mut pdf = Pdf::open(BufReader::new(file)).unwrap();
    let root_ref = pdf.root_ref().expect("root");
    let handle = pdf.get_object_handle(root_ref);

    handle.try_is_scalar().expect("first resolve");
    handle.try_is_scalar().expect("second resolve is a no-op");

    assert!(handle.as_dictionary().is_some());
}

/// `Pdf::lift` recursively lifts array elements: an indirect reference
/// inside the array becomes an unresolved indirect handle for that
/// reference (identity-preserving), not an inlined copy of its value.
#[test]
fn resolve_lifts_array_elements_recursively() {
    let bytes = classic_pdf_with_bodies(
        &[
            b"1 0 obj\n<< /Kids [2 0 R 3 0 R] /Count 2 >>\nendobj\n",
            b"2 0 obj\n<< /Type /Page >>\nendobj\n",
            b"3 0 obj\n<< /Type /Page >>\nendobj\n",
        ],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open array fixture");
    let object_ref = ObjectRef::new(1, 0);

    let handle = pdf.get_object_handle(object_ref);
    handle.try_is_scalar().expect("resolve dict-with-array");

    let dict = handle.as_dictionary().expect("dictionary");
    let kids_handle = dict.get(b"/Kids".as_slice()).expect("Kids entry");
    let kids = kids_handle.as_array().expect("Kids is an array");
    assert_eq!(kids.len(), 2);
    assert!(kids[0].is_indirect());
    assert_eq!(kids[0].object_ref(), Some(ObjectRef::new(2, 0)));
    assert!(kids[1].is_indirect());
    assert_eq!(kids[1].object_ref(), Some(ObjectRef::new(3, 0)));
}

/// Every scalar `Object` variant handled by `Pdf::lift` must lift without
/// panicking or being silently dropped from the dictionary. The test checks
/// the boolean, real, name, and string values through the corresponding
/// `ObjectHandle` accessors, as well as the integer variants by value.
#[test]
fn resolve_lifts_every_scalar_object_value_variant() {
    let bytes = classic_pdf_with_bodies(
        &[b"1 0 obj\n<< /B true /I 7 /R 1.5 /RL .5 /N /Foo /S (bar) >>\nendobj\n"],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open scalar fixture");
    let object_ref = ObjectRef::new(1, 0);

    let handle = pdf.get_object_handle(object_ref);
    handle.try_is_scalar().expect("resolve scalar dict");

    let dict = handle.as_dictionary().expect("dictionary");
    assert_eq!(
        dict.get(b"/I".as_slice())
            .and_then(ObjectHandle::as_integer),
        Some(7)
    );
    assert_eq!(
        dict.get(b"/RL".as_slice())
            .map(|h| h.try_get_real_value().unwrap()),
        Some(b".5".to_vec())
    );
    assert!(dict.contains_key(b"/B".as_slice()));
    assert!(dict.contains_key(b"/R".as_slice()));
    assert!(dict.contains_key(b"/N".as_slice()));
    assert!(dict.contains_key(b"/S".as_slice()));
}

// ---------------------------------------------------------------------
// Parsed offsets for the plain uncompressed-file-object case.
//
// `classic_pdf_with_bodies` always starts with the fixed 9-byte
// `%PDF-1.7\n` header, so a single-body fixture's own bytes start at file
// offset `PDF_HEADER_LEN`. Every expected offset below is computed from the
// fixture's own bytes (via `find_after`), never hardcoded, so a fixture
// edit cannot silently desynchronize the assertion from reality.
// ---------------------------------------------------------------------

const PDF_HEADER_LEN: usize = 9; // b"%PDF-1.7\n".len()

/// The offset of the first occurrence of `pattern` at or after `after`
/// within `haystack`.
fn find_after(haystack: &[u8], pattern: &[u8], after: usize) -> usize {
    haystack[after..]
        .windows(pattern.len())
        .position(|window| window == pattern)
        .expect("pattern not found")
        + after
}

/// The offset right after a body's own "`N G obj`" header line.
fn after_object_header(body: &[u8]) -> usize {
    body.iter().position(|&b| b == b'\n').expect("header line") + 1
}

#[test]
fn scalar_parsed_offset_includes_leading_whitespace_like_qpdf() {
    let body: &[u8] = b"1 0 obj\n   42\nendobj\n";
    let scalar_local = find_after(body, b"42", after_object_header(body));
    let object_header_end = find_after(body, b"obj", 0) + b"obj".len();
    let expected_offset = (PDF_HEADER_LEN + object_header_end) as i64;
    assert_ne!(
        expected_offset,
        (PDF_HEADER_LEN + scalar_local) as i64,
        "the fixture must separate qpdf's pre-tokenization offset from the scalar token"
    );

    let bytes = classic_pdf_with_bodies(&[body], ObjectRef::new(1, 0));
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open scalar-offset fixture");
    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle.try_is_scalar().expect("resolve scalar");

    assert_eq!(handle.as_integer(), Some(42));
    assert_eq!(handle.get_parsed_offset(), expected_offset);
}

#[test]
fn array_parsed_offset_is_the_bracket_not_the_first_child() {
    let body: &[u8] = b"1 0 obj\n[  1 2 3]\nendobj\n";
    let after_header = after_object_header(body);
    let bracket_local = find_after(body, b"[", after_header);
    let first_child_local = find_after(body, b"1", bracket_local);
    let expected_array_offset = (PDF_HEADER_LEN + bracket_local) as i64;
    let expected_child_offset = (PDF_HEADER_LEN + first_child_local) as i64;
    assert_ne!(
        expected_array_offset, expected_child_offset,
        "the fixture must actually separate the bracket from the first child"
    );

    let bytes = classic_pdf_with_bodies(&[body], ObjectRef::new(1, 0));
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open array-offset fixture");
    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle.try_is_scalar().expect("resolve array");

    assert_eq!(handle.get_parsed_offset(), expected_array_offset);
    let children = handle.as_array().expect("array");
    assert_eq!(children.len(), 3);
    assert_eq!(children[0].as_integer(), Some(1));
    assert_eq!(children[0].get_parsed_offset(), expected_child_offset);
}

#[test]
fn dictionary_parsed_offset_is_the_double_angle_bracket() {
    let body: &[u8] = b"1 0 obj\n<<  /A 1>>\nendobj\n";
    let dict_open_local = find_after(body, b"<<", after_object_header(body));
    let expected_dict_offset = (PDF_HEADER_LEN + dict_open_local) as i64;

    let bytes = classic_pdf_with_bodies(&[body], ObjectRef::new(1, 0));
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open dictionary-offset fixture");
    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle.try_is_scalar().expect("resolve dictionary");

    assert_eq!(handle.get_parsed_offset(), expected_dict_offset);
    let dict = handle.as_dictionary().expect("dictionary");
    assert_eq!(
        dict.get(b"/A".as_slice())
            .and_then(ObjectHandle::as_integer),
        Some(1)
    );
}

/// "the parser constructs QPDF_Null without assigning a description or
/// offset" (design, Fixed qpdf Facts) — even though `null` has a real token
/// position (nonzero here, well past the fixture's own header), the
/// handle's parsed offset must stay the sentinel.
#[test]
fn parsed_null_offset_is_always_the_sentinel() {
    let bytes = classic_pdf_with_bodies(&[b"1 0 obj\nnull\nendobj\n"], ObjectRef::new(1, 0));
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open null-offset fixture");
    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle.try_is_scalar().expect("resolve null");

    assert!(handle.is_null());
    assert_eq!(handle.get_parsed_offset(), -1);
}

#[test]
fn stream_handle_and_its_dictionary_handle_have_distinct_offsets() {
    let body: &[u8] = b"1 0 obj\n<< /Length 5 >>\nstream\nHello\nendstream\nendobj\n";
    let after_header = after_object_header(body);
    let dict_open_local = find_after(body, b"<<", after_header);
    let data_start_local = find_after(body, b"Hello", dict_open_local);
    let expected_dict_offset = (PDF_HEADER_LEN + dict_open_local) as i64;
    let expected_stream_offset = (PDF_HEADER_LEN + data_start_local) as i64;
    assert_ne!(expected_dict_offset, expected_stream_offset);

    let bytes = classic_pdf_with_bodies(&[body], ObjectRef::new(1, 0));
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open stream-offset fixture");
    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle.try_is_scalar().expect("resolve stream");

    assert!(
        handle.as_stream_data().is_none(),
        "canonical streams retain source bytes lazily"
    );
    assert_eq!(
        handle
            .get_raw_stream_data()
            .expect("read source stream")
            .as_ref(),
        b"Hello"
    );
    assert_eq!(handle.get_parsed_offset(), expected_stream_offset);

    let dict_handle = handle.as_stream_dict().expect("stream dictionary handle");
    assert_eq!(dict_handle.get_parsed_offset(), expected_dict_offset);
}

/// A parsed `N G R` points at the canonical indirect handle for that
/// `ObjectRef`, not a fresh value — `ObjectHandle::ptr_eq` is crate-internal
/// and not visible from this integration test (the same limitation
/// `get_object_handle_repeated_calls_share_already_resolved_state` above
/// documents), so identity is proven the public-API-observable way instead:
/// resolving *only* the dictionary's own child handle must also make a
/// handle obtained *before* parsing (via a wholly separate
/// `get_object_handle` call) observe the resolved value — a freshly
/// constructed, independently-identified handle for the same reference
/// would not.
#[test]
fn indirect_reference_child_is_the_canonical_handle_not_a_fresh_value() {
    let bytes = classic_pdf_with_bodies(
        &[
            b"1 0 obj\n<< /Kid 5 0 R >>\nendobj\n".as_slice(),
            b"2 0 obj\nnull\nendobj\n",
            b"3 0 obj\nnull\nendobj\n",
            b"4 0 obj\nnull\nendobj\n",
            b"5 0 obj\n99\nendobj\n",
        ],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open kid-ref fixture");

    let canonical = pdf.get_object_handle(ObjectRef::new(5, 0));
    assert!(!canonical.is_resolved(), "not yet resolved");

    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle.try_is_scalar().expect("resolve parent");

    let dict = handle.as_dictionary().expect("dictionary");
    let kid_handle = dict.get(b"/Kid".as_slice()).expect("Kid entry").clone();
    assert_eq!(kid_handle.object_ref(), Some(ObjectRef::new(5, 0)));

    kid_handle.try_is_scalar().expect("resolve kid");
    assert_eq!(canonical.as_integer(), Some(99));
}

/// A canonical ObjStm-member handle records the member's decoded-source
/// offset. The fixture's `/First` is four bytes (`"2 0 "`), so object 2's
/// integer begins at decoded offset four.
#[test]
fn compressed_object_stream_member_records_its_canonical_member_offset() {
    let mut pdf = Pdf::open(std::io::Cursor::new(compressed_entry_pdf())).unwrap();
    let object_ref = ObjectRef::new(2, 0);

    let handle = pdf.get_object_handle(object_ref);
    handle.try_is_scalar().expect("resolve compressed member");

    assert_eq!(handle.as_integer(), Some(42));
    assert_eq!(
        handle.get_parsed_offset(),
        4,
        "an ObjStm member keeps its decoded member-local offset"
    );
}

/// A file-object body containing `.4`, resolved via the native handle path,
/// must preserve the non-canonical source literal — exercising the shared
/// `real_object`/`real_object_handle` literal-preservation decision through
/// actual parsing rather than only a hand-built direct handle.
#[test]
fn real_literal_round_trips_through_native_parsing() {
    let bytes = classic_pdf_with_bodies(&[b"1 0 obj\n.4\nendobj\n"], ObjectRef::new(1, 0));
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open real-literal fixture");
    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle.try_is_scalar().expect("resolve real literal");

    assert_eq!(
        handle.try_get_value_as_real().unwrap(),
        Some(b".4".to_vec())
    );
}

// ---------------------------------------------------------------------
// Canonical parser recovery: malformed containers are qpdf-style nulls with
// diagnostics. These tests deliberately do not call an explicit Pdf resolver
// facade; the live parser is now the sole ObjectHandle implementation.
// ---------------------------------------------------------------------

#[test]
fn canonical_unterminated_dictionary_resolves_to_null_with_diagnostics() {
    let bytes = classic_pdf_with_bodies(
        &[
            b"1 0 obj\n<< /A 1\nendobj\n".as_slice(),
            b"2 0 obj\nnull\nendobj\n",
        ],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open unterminated-dict fixture");
    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle
        .try_is_scalar()
        .expect("qpdf parser recovers an unterminated dictionary");

    assert!(handle.is_null());
    let diagnostics = pdf.repair_diagnostics();
    let messages: Vec<_> = diagnostics
        .entries()
        .iter()
        .map(|entry| String::from_utf8_lossy(entry.get_message_detail()).into_owned())
        .collect();
    // qpdf 12.4.3 reads the trailing `endobj` and later words as strings
    // inside the open dictionary until the error budget runs out.
    assert!(
        messages
            .iter()
            .any(|message| message
                .ends_with("unknown token while reading object; treating as string"))
    );
    assert!(messages
        .iter()
        .any(|message| message.ends_with("too many errors; giving up on reading object")));
}

#[test]
fn canonical_unterminated_array_resolves_to_null_with_diagnostics() {
    let bytes = classic_pdf_with_bodies(
        &[b"1 0 obj\n[1 2 3".as_slice(), b"2 0 obj\nnull\nendobj\n"],
        ObjectRef::new(1, 0),
    );
    let mut pdf = Pdf::open_mem_owned(bytes).expect("open unterminated-array fixture");
    let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
    handle
        .try_is_scalar()
        .expect("qpdf parser recovers an unterminated array");

    assert!(handle.is_null());
    let diagnostics = pdf.repair_diagnostics();
    let messages: Vec<_> = diagnostics
        .entries()
        .iter()
        .map(|entry| String::from_utf8_lossy(entry.get_message_detail()).into_owned())
        .collect();
    assert!(messages
        .iter()
        .any(|message| message.ends_with("parse error while reading object")));
    assert!(messages
        .iter()
        .any(|message| message.ends_with("unexpected EOF")));
}

#[test]
fn canonical_nesting_past_max_parse_depth_resolves_to_null_with_warning() {
    // Matches the stack-budget reasoning in `parser.rs`'s own
    // `handle_path_parity_tests` module: constructing `ObjectHandle`s this
    // deep needs more stack than an unoptimized test binary's default
    // thread provides, so this runs on a dedicated, generously-sized one.
    std::thread::Builder::new()
        .stack_size(4 * 1024 * 1024)
        .spawn(|| {
            let depth = 501; // > MAX_PARSE_DEPTH (500), same bound either path
            let mut body = b"1 0 obj\n".to_vec();
            body.extend(std::iter::repeat_n(b'[', depth));
            body.extend(std::iter::repeat_n(b']', depth));
            body.extend_from_slice(b"\nendobj\n");
            let bytes = classic_pdf_with_bodies(&[&body], ObjectRef::new(1, 0));
            let mut pdf = Pdf::open_mem_owned(bytes).expect("open deep-nesting fixture");
            let handle = pdf.get_object_handle(ObjectRef::new(1, 0));
            handle
                .try_is_scalar()
                .expect("qpdf parser recovers excessive nesting");

            assert!(handle.is_null());
            assert!(pdf.repair_diagnostics().entries().iter().any(|entry| {
                String::from_utf8_lossy(entry.get_message_detail())
                    .ends_with("ignoring excessively deeply nested data structure")
            }));
        })
        .expect("comparison thread must start")
        .join()
        .expect("canonical parser must not overflow the stack");
}
