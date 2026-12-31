//! `OutlineDocumentHelper::resolve_named_dest`, qpdf's
//! `QPDFOutlineDocumentHelper::resolveNamedDest`.

use flpdf::{ObjectHandle, Pdf};

fn document() -> Vec<u8> {
    document_with_catalog(
        b"<< /Type /Catalog /Pages 2 0 R /Dests << /Legacy [3 0 R /Fit] >> \
          /Names << /Dests << /Names [(Chapter) [3 0 R /XYZ 0 0 0]] >> >> >>",
    )
}

fn document_with_catalog(catalog: &[u8]) -> Vec<u8> {
    let objects: [&[u8]; 3] = [
        catalog,
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>",
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

fn unparse(handle: &ObjectHandle) -> String {
    String::from_utf8(handle.unparse().unwrap()).unwrap()
}

#[test]
fn names_use_dests_and_strings_use_the_name_tree() {
    let mut pdf = Pdf::open_mem_owned(document()).unwrap();
    let mut outlines = pdf.outline();

    let legacy = outlines
        .resolve_named_dest(ObjectHandle::name(b"Legacy".to_vec()))
        .unwrap();
    assert_eq!(unparse(&legacy), "[ 3 0 R /Fit ]");

    let chapter = outlines
        .resolve_named_dest(ObjectHandle::string(b"Chapter".to_vec()))
        .unwrap();
    assert_eq!(unparse(&chapter), "[ 3 0 R /XYZ 0 0 0 ]");

    // Missing names, missing strings, and anything else resolve to null.
    for candidate in [
        ObjectHandle::name(b"Missing".to_vec()),
        ObjectHandle::string(b"Missing".to_vec()),
        ObjectHandle::integer(7),
    ] {
        assert!(outlines.resolve_named_dest(candidate).unwrap().is_null());
    }
}

#[test]
fn dictionary_destinations_resolve_to_their_d_entry() {
    // qpdf 12.4.3 returns a dictionary destination's /D entry, and validates
    // the name tree with an "array or has /D" value check: the invalid
    // integer value is dropped by the repair.
    let mut pdf = Pdf::open_mem_owned(document_with_catalog(
        b"<< /Type /Catalog /Pages 2 0 R \
          /Dests << /Legacy << /D [3 0 R /Fit] >> /NoD << /X 1 >> >> \
          /Names << /Dests << /Names [(Bad) 5 (Chapter) << /D [3 0 R /XYZ 0 0 0] >> \
          (Plain) [3 0 R /Fit]] >> >> >>",
    ))
    .unwrap();
    let mut outlines = pdf.outline();

    let resolve = |outlines: &mut flpdf::OutlineDocumentHelper<'_, _>, name: ObjectHandle| {
        unparse(&outlines.resolve_named_dest(name).unwrap())
    };
    assert_eq!(
        resolve(&mut outlines, ObjectHandle::name(b"Legacy".to_vec())),
        "[ 3 0 R /Fit ]"
    );
    assert_eq!(
        resolve(&mut outlines, ObjectHandle::name(b"NoD".to_vec())),
        "null"
    );
    assert_eq!(
        resolve(&mut outlines, ObjectHandle::string(b"Chapter".to_vec())),
        "[ 3 0 R /XYZ 0 0 0 ]"
    );
    assert_eq!(
        resolve(&mut outlines, ObjectHandle::string(b"Plain".to_vec())),
        "[ 3 0 R /Fit ]"
    );
    assert_eq!(
        resolve(&mut outlines, ObjectHandle::string(b"Bad".to_vec())),
        "null"
    );
    drop(outlines);

    let warnings = pdf
        .get_warnings()
        .entries()
        .iter()
        .map(|warning| String::from_utf8_lossy(warning.what_bytes()).into_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        warnings,
        ["Name/Number tree node: attempting to repair after error: \
          Name/Number tree node: invalid value in validate"]
    );
}
