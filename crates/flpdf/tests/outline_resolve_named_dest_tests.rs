//! `OutlineDocumentHelper::resolve_named_dest`, qpdf's
//! `QPDFOutlineDocumentHelper::resolveNamedDest`.

use flpdf::{ObjectHandle, Pdf};

fn document() -> Vec<u8> {
    let objects: [&[u8]; 3] = [
        b"<< /Type /Catalog /Pages 2 0 R /Dests << /Legacy [3 0 R /Fit] >> \
          /Names << /Dests << /Names [(Chapter) [3 0 R /XYZ 0 0 0]] >> >> >>",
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
