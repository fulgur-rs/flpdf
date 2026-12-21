//! Public `ObjectHandle` members that mirror qpdf `QPDFObjectHandle` API:
//! the remaining type predicates, `isDirectNull`, `hasObjectDescription`,
//! `wrapInArray`, `newUnicodeString`, `isDataModified`, `unsafeShallowCopy`,
//! `warnIfPossible` and the static `parseContentStream`.

use flpdf::{
    ContentToken, Error, ObjectHandle, ObjectHandleParserCallbacks, ObjectRef, ParseControl, Pdf,
    PipelineResult, TokenFilter, TokenFilterOutput,
};
use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;

fn three_object_pdf() -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let bodies = [
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Flag true /Ratio 0.5 /Gone 9 0 R >>\nendobj\n"
            .to_vec(),
        b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R >>\nendobj\n".to_vec(),
    ];
    let mut offsets = Vec::new();
    for body in &bodies {
        offsets.push(pdf.len());
        pdf.extend_from_slice(body);
    }
    let xref_start = pdf.len();
    pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n").as_bytes(),
    );
    pdf
}

fn open() -> Pdf<Cursor<Vec<u8>>> {
    Pdf::open_mem_owned(three_object_pdf()).expect("open the test PDF")
}

#[test]
fn type_predicates_resolve_and_check_one_type() {
    let pdf = open();
    let flag = pdf
        .make_indirect_from_object_handle(ObjectHandle::boolean(true))
        .unwrap();
    assert!(flag.is_indirect());
    assert!(flag.try_is_bool().unwrap());
    assert!(!flag.try_is_real().unwrap());

    let real = ObjectHandle::real(0.5);
    assert!(real.try_is_real().unwrap());
    assert!(!ObjectHandle::integer(1).try_is_real().unwrap());
    assert!(ObjectHandle::operator(b"q".to_vec())
        .try_is_operator()
        .unwrap());
    assert!(!ObjectHandle::name(b"/q".to_vec())
        .try_is_operator()
        .unwrap());
    let image = ObjectHandle::inline_image(b"BI /W 1 ID x EI".to_vec());
    assert!(image.try_is_inline_image().unwrap());
    assert!(!image.try_is_stream().unwrap());
    let stream = pdf.new_stream_with_data(Rc::new(b"q Q".to_vec())).unwrap();
    assert!(stream.try_is_stream().unwrap());
    assert!(!stream.try_is_dictionary().unwrap());

    let uninitialized = ObjectHandle::uninitialized();
    for predicate in [
        ObjectHandle::try_is_bool,
        ObjectHandle::try_is_real,
        ObjectHandle::try_is_operator,
        ObjectHandle::try_is_inline_image,
        ObjectHandle::try_is_stream,
    ] {
        assert!(!predicate(&uninitialized).unwrap());
    }
}

#[test]
fn direct_null_never_resolves() {
    let mut pdf = open();
    assert!(ObjectHandle::null().is_direct_null());
    assert!(!ObjectHandle::integer(0).is_direct_null());
    assert!(!ObjectHandle::uninitialized().is_direct_null());
    // A reference to a missing object is null, but not a direct null.
    let missing = pdf.get_object_handle(ObjectRef::new(9, 0));
    assert!(!missing.is_direct_null());
    assert!(missing.try_is_null().unwrap());
    assert!(!missing.is_direct_null());
}

#[test]
fn object_description_comes_from_indirectness_or_an_explicit_description() {
    let mut pdf = open();
    let root = pdf.get_object_handle(ObjectRef::new(1, 0));
    assert!(root.try_has_object_description().unwrap());
    assert!(!ObjectHandle::integer(3)
        .try_has_object_description()
        .unwrap());
    assert!(!ObjectHandle::uninitialized()
        .try_has_object_description()
        .unwrap());
    let described = ObjectHandle::parse_with_description(b"[1 2]", "test array").unwrap();
    assert!(described.try_has_object_description().unwrap());
}

#[test]
fn wrap_in_array_returns_arrays_and_wraps_everything_else() {
    let array = ObjectHandle::array(vec![ObjectHandle::integer(1)]);
    let same = array.try_wrap_in_array().unwrap();
    assert!(same.is_same_object_as(&array));

    let scalar = ObjectHandle::integer(7);
    let wrapped = scalar.try_wrap_in_array().unwrap();
    let items = wrapped.as_array().expect("an array");
    assert_eq!(items.len(), 1);
    assert!(items[0].is_same_object_as(&scalar));
}

#[test]
fn unicode_string_uses_pdfdoc_when_exact_and_utf16_otherwise() {
    assert_eq!(
        ObjectHandle::unicode_string(b"abc").as_string(),
        Some(b"abc".to_vec())
    );
    assert_eq!(
        ObjectHandle::unicode_string("π".as_bytes()).as_string(),
        Some(vec![0xfe, 0xff, 0x03, 0xc0])
    );
}

struct Noop;

impl TokenFilter for Noop {
    fn handle_token(
        &mut self,
        token: &ContentToken,
        output: &mut TokenFilterOutput<'_>,
    ) -> PipelineResult<()> {
        output.write_token(token)
    }
}

#[test]
fn data_is_modified_once_a_token_filter_is_registered() {
    let mut pdf = open();
    let stream = pdf.new_stream_with_data(Rc::new(b"q Q".to_vec())).unwrap();
    assert!(!stream.is_data_modified().unwrap());
    let filter: Rc<RefCell<dyn TokenFilter>> = Rc::new(RefCell::new(Noop));
    stream.add_token_filter(filter).unwrap();
    assert!(stream.is_data_modified().unwrap());

    let root = pdf.get_object_handle(ObjectRef::new(1, 0));
    assert!(matches!(
        root.is_data_modified(),
        Err(Error::System(message))
            if message == "operation for stream attempted on object of type dictionary"
    ));
}

#[test]
fn unsafe_shallow_copy_shares_children() {
    let child = ObjectHandle::dictionary(vec![(b"/A".to_vec(), ObjectHandle::integer(1))]);
    let original = ObjectHandle::dictionary(vec![(b"/Child".to_vec(), child.clone())]);
    let copy = original.unsafe_shallow_copy().unwrap();

    copy.replace_key(b"/Top", ObjectHandle::integer(2)).unwrap();
    assert!(!original.try_has_key(b"/Top").unwrap());

    copy.try_get_key(b"/Child")
        .unwrap()
        .replace_key(b"/B", ObjectHandle::integer(3))
        .unwrap();
    assert!(child.try_has_key(b"/B").unwrap());

    let pdf = open();
    let stream = pdf.new_stream_with_data(Rc::new(Vec::new())).unwrap();
    assert!(stream.unsafe_shallow_copy().is_err());
    assert!(matches!(
        ObjectHandle::uninitialized().unsafe_shallow_copy(),
        Err(Error::Internal(_))
    ));
}

#[test]
fn warn_if_possible_records_on_the_owning_document() {
    let mut pdf = open();
    let root = pdf.get_object_handle(ObjectRef::new(1, 0));
    let before = pdf.num_warnings();
    root.warn_if_possible("something is off").unwrap();
    assert_eq!(pdf.num_warnings(), before + 1);
    let warnings = pdf.get_warnings();
    let last = warnings.entries().last().unwrap();
    assert_eq!(last.get_message_detail(), b"something is off");
    assert_eq!(last.get_object(), b", object 1 0 at offset 19");

    // Without a document the message goes to the default logger instead.
    ObjectHandle::integer(1)
        .warn_if_possible("no document")
        .unwrap();
}

#[derive(Default)]
struct Recording {
    objects: Vec<Vec<u8>>,
    eof: bool,
}

impl ObjectHandleParserCallbacks for Recording {
    fn handle_object(
        &mut self,
        object: ObjectHandle,
        _offset: usize,
        _length: usize,
    ) -> flpdf::Result<ParseControl> {
        self.objects.push(object.unparse().unwrap());
        Ok(ParseControl::Continue)
    }

    fn handle_eof(&mut self) -> flpdf::Result<()> {
        self.eof = true;
        Ok(())
    }
}

#[test]
fn parse_content_stream_accepts_a_stream_or_an_array_of_streams() {
    let pdf = open();
    let first = pdf
        .new_stream_with_data(Rc::new(b"q 1 0 0 1 0 0 cm".to_vec()))
        .unwrap();
    let second = pdf.new_stream_with_data(Rc::new(b"Q".to_vec())).unwrap();

    let mut single = Recording::default();
    ObjectHandle::parse_content_stream(&first, &mut single).unwrap();
    assert!(single.eof);
    assert_eq!(single.objects.first(), Some(&b"q".to_vec()));
    assert_eq!(single.objects.last(), Some(&b"cm".to_vec()));

    let mut both = Recording::default();
    let array = ObjectHandle::array(vec![first, second]);
    ObjectHandle::parse_content_stream(&array, &mut both).unwrap();
    assert!(both.eof);
    assert_eq!(both.objects.last(), Some(&b"Q".to_vec()));
    assert_eq!(both.objects.len(), single.objects.len() + 1);

    let mut none = Recording::default();
    assert!(ObjectHandle::parse_content_stream(&ObjectHandle::integer(1), &mut none).is_err());
}
