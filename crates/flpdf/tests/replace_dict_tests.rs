//! `ObjectHandle::replace_dict` follows qpdf's `QPDFObjectHandle::replaceDict`
//! (`libqpdf/QPDFObjectHandle.cc:1283-1286`, `libqpdf/QPDF_Stream.cc:688-692`):
//! only the receiver is checked to be a stream, and the replacement is stored
//! as given.

#[cfg(feature = "qpdf-zlib-compat")]
use std::io::Cursor;
use std::rc::Rc;

#[cfg(feature = "qpdf-zlib-compat")]
use flpdf::PdfWriter;
use flpdf::{Error, ObjectHandle, Pdf};

#[test]
fn replace_dict_keeps_the_stream_identity_and_data() {
    let pdf = Pdf::empty().unwrap();
    let stream = pdf.new_stream().unwrap();
    let data = Rc::new(b"payload".to_vec());
    stream
        .replace_stream_data(Rc::clone(&data), None, None)
        .unwrap();
    let identity = stream.get_obj_gen();

    let replacement = ObjectHandle::dictionary(vec![(
        b"/Type".to_vec(),
        ObjectHandle::name(b"/XObject".to_vec()),
    )]);
    stream.replace_dict(replacement.clone()).unwrap();

    assert_eq!(stream.get_obj_gen(), identity);
    assert_eq!(stream.as_stream_data(), Some(data));
    let installed = stream.try_get_stream_dict().unwrap();
    assert!(installed.is_same_object_as(&replacement));
    assert!(installed.try_has_key(b"/Type").unwrap());
    assert!(!installed.try_has_key(b"/Length").unwrap());
}

#[test]
fn replace_dict_stores_a_non_dictionary_without_a_type_check() {
    let pdf = Pdf::empty().unwrap();
    let stream = pdf.new_stream().unwrap();

    stream.replace_dict(ObjectHandle::integer(7)).unwrap();

    let installed = stream.try_get_stream_dict().unwrap();
    assert_eq!(installed.type_name().unwrap(), "integer");
}

#[test]
fn replace_dict_on_a_non_stream_reports_qpdf_assert_type_error() {
    let error = ObjectHandle::integer(1)
        .replace_dict(ObjectHandle::dictionary(Vec::new()))
        .expect_err("asStreamWithAssert rejects a non-stream receiver");

    assert!(matches!(
        error,
        Error::System(message)
            if message == "operation for stream attempted on object of type integer"
    ));
}

/// Write `pdf` the way the qpdf reference program did: static /ID, all
/// other writer settings at their defaults, to memory.
#[cfg(feature = "qpdf-zlib-compat")]
fn write_static_id(pdf: &mut Pdf<Cursor<Vec<u8>>>) -> Vec<u8> {
    let mut writer = PdfWriter::new(pdf);
    writer.set_static_id(true);
    writer.set_output_memory().unwrap();
    writer.write().unwrap();
    writer.get_buffer().unwrap()
}

/// Build qpdf's reference document: an empty PDF whose catalog `/Extra` is a
/// new stream holding `payload`, then `replaceDict` with `replacement`.
#[cfg(feature = "qpdf-zlib-compat")]
fn stream_with_replaced_dict(replacement: impl FnOnce() -> ObjectHandle) -> Pdf<Cursor<Vec<u8>>> {
    let mut target = Pdf::empty().unwrap();
    let stream = target.new_stream().unwrap();
    stream
        .replace_stream_data(Rc::new(b"payload".to_vec()), None, None)
        .unwrap();
    target
        .root_handle()
        .unwrap()
        .replace_key(b"/Extra", stream.clone())
        .unwrap();
    stream.replace_dict(replacement()).unwrap();
    target
}

// The goldens were written by qpdf 11.9.0 from the same steps:
// `QPDF::emptyPDF`, `newStream("payload")`, `getRoot().replaceKey("/Extra",
// stream)`, `replaceDict(...)`, then `QPDFWriter` with `setStaticID(true)`
// and `setOutputMemory()`.

#[cfg(feature = "qpdf-zlib-compat")]
#[test]
fn replace_dict_with_a_foreign_dictionary_writes_like_qpdf() {
    let mut source = Pdf::empty().unwrap();
    let foreign_dict = source
        .make_indirect_object_handle(ObjectHandle::dictionary(Vec::new()))
        .unwrap();
    // qpdf enqueues a stream's dictionary values but never the dictionary
    // handle itself, so an empty foreign dictionary is accepted here and
    // when writing.
    let mut target = stream_with_replaced_dict(|| foreign_dict);

    assert_eq!(
        write_static_id(&mut target),
        include_bytes!("../../../tests/golden/replace-dict/foreign-dict.pdf")
    );
}

// Known gap: qpdf's `unparseObject` writes a non-dictionary stream
// dictionary as is (`2 0 obj\n7\nstream`, with no `/Length`), and its
// `/Length`/`/Filter` edits only warn. flpdf's writer emits a synthesized
// dictionary instead.
#[cfg(feature = "qpdf-zlib-compat")]
#[test]
#[ignore = "writer synthesizes a dictionary for a non-dictionary stream dict"]
fn replace_dict_with_an_integer_writes_like_qpdf() {
    let mut target = stream_with_replaced_dict(|| ObjectHandle::integer(7));

    assert_eq!(
        write_static_id(&mut target),
        include_bytes!("../../../tests/golden/replace-dict/integer-dict.pdf")
    );
}
