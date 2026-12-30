//! Name and number tree validation, value validators and repair.
//!
//! Each expectation was taken from qpdf 12.4.3's `QPDFNameTreeObjectHelper` /
//! `QPDFNumberTreeObjectHelper` run on the same tree in an `emptyPDF()`
//! document, where the tree root is object 3.

use std::io::{Read, Seek};

use flpdf::{Error, NameTree, NumberTree, ObjectHandle, Pdf, Result};

fn is_dictionary(value: &ObjectHandle) -> Result<bool> {
    value.try_is_dictionary()
}

fn empty_pdf_with_root(root: &[u8]) -> (Pdf<std::io::Cursor<Vec<u8>>>, ObjectHandle) {
    let pdf = Pdf::empty().expect("create empty PDF");
    let root = pdf
        .make_indirect_from_object_handle(ObjectHandle::parse(root).expect("parse tree root"))
        .expect("allocate tree root");
    (pdf, root)
}

fn warnings<R: Read + Seek>(pdf: &Pdf<R>) -> Vec<String> {
    pdf.get_warnings()
        .entries()
        .iter()
        .map(|warning| String::from_utf8_lossy(warning.what_bytes()).into_owned())
        .collect()
}

fn unparse(root: &ObjectHandle) -> String {
    String::from_utf8(root.unparse_resolved().expect("unparse tree root")).unwrap()
}

fn tree_warning(detail: &str) -> String {
    format!("empty PDF (Name/Number tree node (object 3)): {detail}")
}

fn exc_what(error: Error) -> String {
    match error {
        Error::Exc(exc) => String::from_utf8_lossy(exc.what_bytes()).into_owned(),
        other => panic!("expected a qpdf exception, got {other:?}"),
    }
}

#[test]
fn validate_accepts_a_valid_tree_without_warnings() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [(a) << >> (b) << >>] >>");
    let mut tree = NameTree::new_with_validator(root, is_dictionary, true);

    assert!(tree.validate(&mut pdf, true).unwrap());
    assert!(warnings(&pdf).is_empty());
}

#[test]
fn validate_skips_a_later_invalid_value_like_iteration() {
    // Iteration already skips the invalid value, so validation passes and
    // only the skip warning is issued; repair is not attempted.
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [(a) << >> (b) 1 (c) << /X 1 >>] >>");
    let mut tree = NameTree::new_with_validator(root.clone(), is_dictionary, true);

    assert!(tree.validate(&mut pdf, true).unwrap());
    assert_eq!(
        unparse(&root),
        "<< /Names [ (a) << >> (b) 1 (c) << /X 1 >> ] >>"
    );
    assert_eq!(warnings(&pdf), [tree_warning("item 3 is invalid")]);
}

#[test]
fn validate_without_repair_reports_an_invalid_first_value_silently() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [(a) 1 (b) << >>] >>");
    let mut tree = NameTree::new_with_validator(root.clone(), is_dictionary, true);

    assert!(!tree.validate(&mut pdf, false).unwrap());
    assert_eq!(unparse(&root), "<< /Names [ (a) 1 (b) << >> ] >>");
    assert!(warnings(&pdf).is_empty());
}

#[test]
fn validate_repairs_an_invalid_first_value() {
    let (mut pdf, root) =
        empty_pdf_with_root(b"<< /Names [(a) 1 (b) << >> (c) 2 (d) << /D 1 >>] >>");
    let mut tree = NameTree::new_with_validator(root.clone(), is_dictionary, true);

    assert!(!tree.validate(&mut pdf, true).unwrap());
    assert_eq!(unparse(&root), "<< /Names [ (b) << >> (d) << /D 1 >> ] >>");
    assert_eq!(
        warnings(&pdf),
        [
            tree_warning(&format!(
                "attempting to repair after error: {}",
                tree_warning("invalid value in validate")
            )),
            tree_warning("item 5 is invalid"),
        ]
    );
}

#[test]
fn validate_repairs_an_invalid_first_number_key() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Nums [(k) (y) 1 (x) 3 (z)] >>");
    let mut tree = NumberTree::new_with_options(root.clone(), true);

    assert!(!tree.validate(&mut pdf, true).unwrap());
    assert_eq!(unparse(&root), "<< /Nums [ 1 (x) 3 (z) ] >>");
    assert_eq!(
        warnings(&pdf),
        [tree_warning(&format!(
            "attempting to repair after error: {}",
            tree_warning("invalid key in validate")
        ))]
    );
}

#[test]
fn validate_skips_a_later_wrong_typed_number_key() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Nums [1 (x) (k) (y) 3 (z)] >>");
    let mut tree = NumberTree::new_with_validator(root.clone(), |_| Ok(true), true);

    assert!(tree.validate(&mut pdf, true).unwrap());
    assert_eq!(unparse(&root), "<< /Nums [ 1 (x) (k) (y) 3 (z) ] >>");
    assert_eq!(warnings(&pdf), [tree_warning("item 2 has the wrong type")]);
}

#[test]
fn validate_repair_sorts_and_keeps_the_last_duplicate_value() {
    let (mut pdf, root) =
        empty_pdf_with_root(b"<< /Names [(c) << /N 1 >> (a) << /N 2 >> (c) << /N 3 >>] >>");
    let mut tree = NameTree::new_with_validator(root.clone(), is_dictionary, true);

    assert!(!tree.validate(&mut pdf, true).unwrap());
    assert_eq!(
        unparse(&root),
        "<< /Names [ (a) << /N 2 >> (c) << /N 3 >> ] >>"
    );
    assert_eq!(
        warnings(&pdf),
        [tree_warning(&format!(
            "attempting to repair after error: {}",
            tree_warning("keys are not sorted in validate")
        ))]
    );
}

#[test]
fn iteration_skips_values_the_validator_rejects() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [(a) << >> (b) 1 (c) << >>] >>");
    let mut tree = NameTree::new_with_validator(root, is_dictionary, false);

    let keys = tree
        .as_map(&mut pdf)
        .unwrap()
        .into_keys()
        .collect::<Vec<_>>();
    assert_eq!(keys, [b"a".to_vec(), b"c".to_vec()]);
    assert_eq!(warnings(&pdf), [tree_warning("item 3 is invalid")]);
}

#[test]
fn find_rejects_an_invalid_first_value() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [(a) 1 (b) << >>] >>");
    let mut tree = NameTree::new_with_validator(root, is_dictionary, false);

    let error = tree.find_object(&mut pdf, b"b").unwrap_err();
    assert_eq!(
        exc_what(error),
        tree_warning("encountered invalid value in find")
    );
}

#[test]
fn find_rejects_an_invalid_found_value() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [(a) << >> (b) 1] >>");
    let mut tree = NameTree::new_with_validator(root, is_dictionary, false);

    let error = tree.find_object(&mut pdf, b"b").unwrap_err();
    assert_eq!(
        exc_what(error),
        tree_warning("encountered invalid value in find")
    );
}

#[test]
fn insert_into_an_empty_tree_rejects_an_invalid_value() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [] >>");
    let mut tree = NameTree::new_with_validator(root, is_dictionary, false);

    let Err(error) = tree.insert(&mut pdf, b"a", ObjectHandle::integer(1)) else {
        panic!("qpdf rejects an invalid value");
    };
    assert_eq!(
        exc_what(error),
        tree_warning("attempting to insert an invalid value")
    );
}

#[test]
fn insert_after_an_entry_rejects_an_invalid_value() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [(a) << >>] >>");
    let mut tree = NameTree::new_with_validator(root, is_dictionary, false);

    let Err(error) = tree.insert(&mut pdf, b"b", ObjectHandle::integer(1)) else {
        panic!("qpdf rejects an invalid value");
    };
    assert_eq!(exc_what(error), tree_warning("insert: value is invalid"));
}

#[test]
fn iteration_stops_at_a_kid_that_is_not_a_dictionary() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Kids [5 << /Nums [1 (x)] /Limits [1 1] >>] >>");
    let mut tree = NumberTree::new_with_options(root, false);

    assert!(tree.as_map(&mut pdf).unwrap().is_empty());
    assert_eq!(warnings(&pdf), [tree_warning("kid number 0 is invalid")]);
}

#[test]
fn iteration_skips_an_invalid_first_value_in_the_next_kid() {
    let (mut pdf, root) = empty_pdf_with_root(
        b"<< /Kids [ << /Names [(a) << >>] /Limits [(a) (a)] >> \
          << /Names [(b) 1 (c) << >>] /Limits [(b) (c)] >> ] >>",
    );
    let mut tree = NameTree::new_with_validator(root, is_dictionary, false);

    let keys = tree
        .as_map(&mut pdf)
        .unwrap()
        .into_keys()
        .collect::<Vec<_>>();
    assert_eq!(keys, [b"a".to_vec(), b"c".to_vec()]);
    assert_eq!(
        warnings(&pdf),
        [
            tree_warning("kid number 0 is not an indirect object"),
            "empty PDF (Name/Number tree node): item 1 is invalid".to_owned(),
        ]
    );
}

#[test]
fn validate_propagates_a_validator_error() {
    let (mut pdf, root) = empty_pdf_with_root(b"<< /Names [(a) << >>] >>");
    let mut tree = NameTree::new_with_validator(
        root,
        |_| Err(Error::Internal("validator failed".to_owned())),
        true,
    );

    let error = tree.validate(&mut pdf, true).unwrap_err();
    assert!(matches!(error, Error::Internal(ref message) if message == "validator failed"));
    assert!(warnings(&pdf).is_empty());
}

#[test]
fn iteration_leaves_a_direct_sibling_kid_direct_under_auto_repair() {
    let (mut pdf, root) = empty_pdf_with_root(
        b"<< /Kids [ << /Names [(a) << >>] /Limits [(a) (a)] >> \
          << /Names [(b) 1 (c) << >>] /Limits [(b) (c)] >> ] >>",
    );
    let mut tree = NameTree::new_with_validator(root.clone(), is_dictionary, true);

    let keys = tree
        .as_map(&mut pdf)
        .unwrap()
        .into_keys()
        .collect::<Vec<_>>();
    assert_eq!(keys, [b"a".to_vec(), b"c".to_vec()]);
    assert_eq!(
        unparse(&root),
        "<< /Kids [ 4 0 R << /Limits [ (b) (c) ] /Names [ (b) 1 (c) << >> ] >> ] >>"
    );
    assert_eq!(
        warnings(&pdf),
        [
            tree_warning("converting kid number 0 to an indirect object"),
            "empty PDF (Name/Number tree node): item 1 is invalid".to_owned(),
        ]
    );
}
