//! `examples/pdf-attach-file.cc` and `examples/qtest/attach-file.test`.

use super::{fixture, unparse, write_to_vec};
use flpdf::{
    EmbeddedFileDocumentHelper, EmbeddedFileStream, FileSpec, ObjectHandle, PageDocumentHelper,
    PageInput, Pdf, PdfOpenOptions,
};
use std::rc::Rc;

fn parse<R: std::io::Read + std::io::Seek>(q: &Pdf<R>, text: &str) -> ObjectHandle {
    ObjectHandle::parse_with_context(q, text.as_bytes(), "").unwrap()
}

/// `process`; `attachment` is the name as given on the command line and
/// `attachment_path` the file it names.
fn process(
    infilename: &str,
    password: Option<&str>,
    attachment: &str,
    attachment_path: &std::path::Path,
    mimetype: Option<&str>,
) -> (String, Vec<u8>) {
    let mut q = Pdf::open_file_with_options(
        fixture("attach-file", infilename),
        PdfOpenOptions {
            password: password.unwrap_or("").as_bytes().to_vec(),
            ..PdfOpenOptions::default()
        },
    )
    .unwrap();
    let f1 = q
        .make_indirect_object_handle(
            ObjectHandle::parse(
                b"<<  /Type /Font  /Subtype /Type1  /Name /F1  /BaseFont /Helvetica  \
                  /Encoding /WinAnsiEncoding>>",
            )
            .unwrap(),
        )
        .unwrap();
    let resources = parse(&q, &format!("<<  /Font <<    /F1 {}  >>>>", unparse(&f1)));
    let resources = q.make_indirect_object_handle(resources).unwrap();
    let key = attachment.rsplit('/').next().unwrap().to_string();
    let out = format!("pdf-attach-file: attaching {attachment} as {key}\n");
    let ef_stream =
        EmbeddedFileStream::create_ef_stream_from_path(&mut q, attachment_path).unwrap();
    let fs = FileSpec::create_file_spec(&mut q, key.as_bytes(), ef_stream).unwrap();
    if let Some(mimetype) = mimetype {
        let stream = FileSpec::new(fs.clone(), &mut q)
            .unwrap()
            .get_embedded_file_stream()
            .unwrap();
        EmbeddedFileStream::new(stream, &mut q)
            .unwrap()
            .set_subtype(mimetype)
            .unwrap();
    }
    EmbeddedFileDocumentHelper::new(&mut q)
        .replace_embedded_file(key.as_bytes(), fs.clone())
        .unwrap();
    let ap = q
        .new_stream_with_data(Rc::new(
            b"0 10 m\n10 0 l\n20 10 l\n10 0 m\n10 20 l\n0 0 20 20 re\nS\n".to_vec(),
        ))
        .unwrap();
    let apdict = ap.try_get_stream_dict().unwrap();
    apdict
        .replace_key(b"/Resources", ObjectHandle::parse(b"<< >>").unwrap())
        .unwrap();
    apdict
        .replace_key(b"/Type", ObjectHandle::parse(b"/XObject").unwrap())
        .unwrap();
    apdict
        .replace_key(b"/Subtype", ObjectHandle::parse(b"/Form").unwrap())
        .unwrap();
    apdict
        .replace_key(b"/BBox", ObjectHandle::parse(b"[ 0 0 20 20 ]").unwrap())
        .unwrap();
    let attachment_string = unparse(&ObjectHandle::unicode_string(attachment.as_bytes()));
    let annot = parse(
        &q,
        &format!(
            "<<  /AP <<    /N {}  >>  /Contents {attachment_string}  /FS {}  /NM \
             {attachment_string}  /Rect [ 72 700 92 720 ]  /Subtype /FileAttachment  \
             /Type /Annot>>",
            unparse(&ap),
            unparse(&fs),
        ),
    );
    let annot = q.make_indirect_object_handle(annot).unwrap();
    let contents = q
        .new_stream_with_data(Rc::new(
            b"q\nBT\n  102 700 Td\n  /F1 16 Tf\n  (Here is an attachment.) Tj\nET\nQ\n".to_vec(),
        ))
        .unwrap();
    let page = parse(
        &q,
        &format!(
            "<<  /Annots [ {} ]  /Contents {}  /MediaBox [0 0 612 792]  /Resources {}  \
             /Type /Page>>",
            unparse(&annot),
            unparse(&contents),
            unparse(&resources),
        ),
    );
    PageDocumentHelper::new(&mut q)
        .add_page(PageInput::target(page), true)
        .unwrap();
    let bytes = write_to_vec(&mut q, |w| {
        w.set_qdf_mode(true);
        w.set_suppress_original_object_ids(true);
        w.set_deterministic_id(true);
    });
    (out, bytes)
}

#[test]
fn attach_file_matches_qpdf() {
    let (out, bytes) = process(
        "input.pdf",
        None,
        "./potato.png",
        &fixture("attach-file", "potato.png"),
        Some("image/png"),
    );
    assert_eq!(
        out,
        "pdf-attach-file: attaching ./potato.png as potato.png\n"
    );
    assert!(
        bytes == std::fs::read(fixture("attach-file", "output.pdf")).unwrap(),
        "a.pdf differs from qpdf's output.pdf"
    );
}
