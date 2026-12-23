//! `examples/pdf-name-number-tree.cc` and
//! `examples/qtest/name-number-tree.test`.

use super::{expected_text, fixture, unparse, write_to_vec};
use flpdf::{NameTree, NumberTree, ObjectHandle, Pdf};
use std::fmt::Write as _;

fn b(value: bool) -> u8 {
    u8::from(value)
}

fn key(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn print_numbers<R: std::io::Read + std::io::Seek>(
    out: &mut String,
    tree: &mut NumberTree,
    pdf: &mut Pdf<R>,
) {
    let mut n = 1;
    let mut iter = tree.begin(pdf).unwrap();
    while let Some((number, value)) = iter.current() {
        let utf8 = String::from_utf8(value.try_get_utf8_value().unwrap()).unwrap();
        write!(out, "{number} -> {utf8}").unwrap();
        out.push_str(if n % 5 != 0 { ", " } else { "\n" });
        n += 1;
        iter.next(tree, pdf).unwrap();
    }
}

fn run() -> (String, Vec<u8>) {
    let mut out = String::new();
    let mut qpdf = Pdf::empty().unwrap();
    let root = qpdf.root_handle().unwrap();
    let example = ObjectHandle::dictionary(Vec::new());
    root.replace_key(b"/Example", example.clone()).unwrap();
    let mut name_tree = NameTree::new_empty(&mut qpdf).unwrap();
    let name_tree_oh = name_tree.get_object_handle();
    example
        .replace_key(b"/NameTree", name_tree_oh.clone())
        .unwrap();
    for (k, v) in [
        ("K", "king"),
        ("Q", "queen"),
        ("R", "rook"),
        ("B", "bishop"),
        ("N", "knight"),
    ] {
        name_tree
            .insert(&mut qpdf, k, ObjectHandle::unicode_string(v.as_bytes()))
            .unwrap();
    }
    let mut iter = name_tree
        .insert(&mut qpdf, "P", ObjectHandle::unicode_string(b"pawn"))
        .unwrap();
    let show = |iter: &flpdf::NameTreeCursor| {
        let (k, v) = iter.current().unwrap();
        format!("{} -> {}", key(&k), unparse(&v))
    };
    writeln!(out, "just inserted {}", show(&iter)).unwrap();
    iter.previous(&mut name_tree, &mut qpdf).unwrap();
    writeln!(out, "predecessor: {}", show(&iter)).unwrap();
    iter.next(&mut name_tree, &mut qpdf).unwrap();
    iter.next(&mut name_tree, &mut qpdf).unwrap();
    writeln!(out, "successor: {}", show(&iter)).unwrap();
    out.push_str("Name tree items:\n");
    let mut i = name_tree.begin(&mut qpdf).unwrap();
    while i.valid() {
        writeln!(out, "  {}", show(&i)).unwrap();
        i.next(&mut name_tree, &mut qpdf).unwrap();
    }
    out.push_str("Keys in name tree object:\n");
    let mut names = ObjectHandle::null();
    let mut items = name_tree_oh.try_dict_items().unwrap().begin();
    while !items.is_end() {
        let item = items.current();
        writeln!(out, "{}", key(&item.key)).unwrap();
        if item.key == b"/Names" {
            names = item.value;
        }
        items.next();
    }
    out.push_str("Values in names:\n");
    let mut items = names.try_array_items().unwrap().begin();
    while !items.is_end() {
        writeln!(out, "  {}", unparse(&items.current())).unwrap();
        items.next();
    }
    writeln!(
        out,
        "Has Q?: {}",
        b(name_tree.has_name(&mut qpdf, "Q").unwrap())
    )
    .unwrap();
    writeln!(
        out,
        "Has W?: {}",
        b(name_tree.has_name(&mut qpdf, "W").unwrap())
    )
    .unwrap();
    let w = name_tree.find_object(&mut qpdf, "W").unwrap();
    writeln!(out, "Found W?: {}", b(w.is_some())).unwrap();
    let q = name_tree.find_object(&mut qpdf, "Q").unwrap();
    writeln!(out, "Found Q?: {}", b(q.is_some())).unwrap();
    writeln!(out, "Q: {}", unparse(&q.unwrap())).unwrap();
    let iter = name_tree.find(&mut qpdf, "Q").unwrap();
    writeln!(out, "Q: {}", show(&iter)).unwrap();
    let iter = name_tree.find(&mut qpdf, "W").unwrap();
    writeln!(out, "W found: {}", b(iter != name_tree.end())).unwrap();
    let iter = name_tree.find_with_options(&mut qpdf, "W", true).unwrap();
    writeln!(out, "W's predecessor: {}", show(&iter)).unwrap();
    let removed = name_tree.remove(&mut qpdf, "P").unwrap();
    writeln!(out, "Remove P: {}", b(removed.is_some())).unwrap();
    writeln!(out, "Value removed: {}", unparse(&removed.unwrap())).unwrap();
    writeln!(
        out,
        "Has P?: {}",
        b(name_tree.has_name(&mut qpdf, "P").unwrap())
    )
    .unwrap();
    let mut iter = name_tree.find(&mut qpdf, "K").unwrap();
    writeln!(out, "Find K: {}", unparse(&iter.current().unwrap().1)).unwrap();
    iter.remove(&mut name_tree, &mut qpdf).unwrap();
    writeln!(out, "Iter after removing K: {}", show(&iter)).unwrap();
    writeln!(
        out,
        "Has K?: {}",
        b(name_tree.has_name(&mut qpdf, "K").unwrap())
    )
    .unwrap();

    let mut number_tree = NumberTree::new_empty(&mut qpdf).unwrap();
    let number_tree_oh = number_tree.get_object_handle();
    example.replace_key(b"/NumberTree", number_tree_oh).unwrap();
    let mut iter2 = number_tree.begin(&mut qpdf).unwrap();
    for i in (7..=350).step_by(7) {
        iter2
            .insert_after(
                &mut number_tree,
                &mut qpdf,
                i,
                ObjectHandle::string(format!("-{i}-").into_bytes()),
            )
            .unwrap();
    }
    out.push_str("Numbers:\n");
    print_numbers(&mut out, &mut number_tree, &mut qpdf);
    let mut iter2 = number_tree.begin(&mut qpdf).unwrap();
    while iter2 != number_tree.end() {
        if iter2.current().unwrap().0 % 5 == 0 {
            iter2.remove(&mut number_tree, &mut qpdf).unwrap(); // also advances
        } else {
            iter2.next(&mut number_tree, &mut qpdf).unwrap();
        }
    }
    out.push_str("Numbers after filtering:\n");
    print_numbers(&mut out, &mut number_tree, &mut qpdf);

    let bytes = write_to_vec(&mut qpdf, |w| {
        w.set_qdf_mode(true);
        w.set_static_id(true);
    });
    (out, bytes)
}

#[test]
fn name_number_tree_output_and_file_match_qpdf() {
    let (out, bytes) = run();
    assert_eq!(out, expected_text("name-number-tree", "nn.out"));
    assert!(
        bytes == std::fs::read(fixture("name-number-tree", "out.pdf")).unwrap(),
        "a.pdf differs from qpdf's out.pdf"
    );
}
