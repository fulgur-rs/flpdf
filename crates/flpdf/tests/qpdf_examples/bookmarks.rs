//! `examples/pdf-bookmarks.cc` and `examples/qtest/bookmarks.test`.

use super::{expected_text, fixture};
use flpdf::outline_object_helper::{OutlineId, OutlineTree};
use flpdf::{ObjGen, OutlineDocumentHelper, PageDocumentHelper, Pdf, PdfOpenOptions};
use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq)]
enum Style {
    None,
    Numbers,
    Lines,
}

struct Options {
    style: Style,
    show_open: bool,
    show_targets: bool,
}

struct State<'o> {
    options: &'o Options,
    page_map: BTreeMap<ObjGen, i32>,
    out: String,
}

fn print_lines(out: &mut String, numbers: &[i32]) {
    for number in &numbers[..numbers.len() - 1] {
        out.push_str(if *number != 0 { "| " } else { "  " });
    }
}

fn show_bookmark_details<R: std::io::Read + std::io::Seek>(
    state: &mut State<'_>,
    helper: &mut OutlineDocumentHelper<'_, R>,
    tree: &OutlineTree,
    id: OutlineId,
    numbers: &[i32],
) -> flpdf::Result<()> {
    let outline = &tree[id];
    match state.options.style {
        Style::None => {}
        Style::Numbers => {
            for number in numbers {
                write!(state.out, "{number}.").unwrap();
            }
            state.out.push(' ');
        }
        Style::Lines => {
            print_lines(&mut state.out, numbers);
            state.out.push_str("|\n");
            print_lines(&mut state.out, numbers);
            state.out.push_str("+-+ ");
        }
    }
    if state.options.show_open {
        let count = outline.get_count(helper)?;
        if count != 0 {
            state.out.push_str(if count > 0 { "(v) " } else { "(>) " });
        } else {
            state.out.push_str("( ) ");
        }
    }
    if state.options.show_targets {
        let mut target = "unknown".to_string();
        let dest_page = outline.get_dest_page(helper)?;
        if !dest_page.is_null() {
            if let Some(page) = state.page_map.get(&dest_page.get_obj_gen()) {
                target = page.to_string();
            }
        }
        write!(state.out, "[ -> {target} ] ").unwrap();
    }
    let title = outline.get_title(helper)?;
    writeln!(state.out, "{title}").unwrap();
    Ok(())
}

fn extract_bookmarks<R: std::io::Read + std::io::Seek>(
    state: &mut State<'_>,
    helper: &mut OutlineDocumentHelper<'_, R>,
    tree: &OutlineTree,
    outlines: &[OutlineId],
    numbers: &mut Vec<i32>,
) -> flpdf::Result<()> {
    numbers.push(if state.options.style == Style::Lines {
        -(outlines.len() as i32)
    } else {
        0
    });
    for &id in outlines {
        *numbers.last_mut().unwrap() += 1;
        show_bookmark_details(state, helper, tree, id, numbers)?;
        extract_bookmarks(state, helper, tree, &tree[id].kids, numbers)?;
    }
    numbers.pop();
    Ok(())
}

/// `main` after argument parsing: the output on success, or qpdf's
/// `whoami processing file <file>: <what>` message.
fn run(options: &Options, filename: &str, password: &str) -> Result<String, String> {
    let path = fixture("bookmarks", filename);
    let body = || -> flpdf::Result<String> {
        let mut pdf = Pdf::open_file_with_options(
            &path,
            PdfOpenOptions {
                password: password.as_bytes().to_vec(),
                ..PdfOpenOptions::default()
            },
        )?;
        let mut page_map = BTreeMap::new();
        if options.show_targets {
            let mut n = 0;
            for page in PageDocumentHelper::new(&mut pdf).get_all_pages()? {
                n += 1;
                page_map.insert(page.get_obj_gen(), n);
            }
        }
        let mut helper = OutlineDocumentHelper::new(&mut pdf);
        let mut state = State {
            options,
            page_map,
            out: String::new(),
        };
        if helper.has_outlines()? {
            let tree = helper.get_tree()?;
            let mut numbers = Vec::new();
            let roots = tree.roots().to_vec();
            extract_bookmarks(&mut state, &mut helper, &tree, &roots, &mut numbers)?;
        } else {
            writeln!(state.out, "{filename} has no bookmarks").unwrap();
        }
        Ok(state.out)
    };
    body().map_err(|error| format!("pdf-bookmarks processing file {filename}: {error}"))
}

fn options(style: Style, show_open: bool, show_targets: bool) -> Options {
    Options {
        style,
        show_open,
        show_targets,
    }
}

#[test]
fn styles_and_show_open_match_qpdf() {
    for (show_open, xshow) in [(false, "x"), (true, "--show-open")] {
        for (style, xstyle) in [
            (Style::None, "x"),
            (Style::Lines, "--lines"),
            (Style::Numbers, "--numbers"),
        ] {
            let out = run(&options(style, show_open, false), "1.pdf", "").unwrap();
            assert_eq!(
                out,
                expected_text("bookmarks", &format!("test.{xshow}.{xstyle}.out")),
                "show:{xshow}, style:{xstyle}"
            );
        }
    }
}

#[test]
fn no_bookmarks() {
    let out = run(&options(Style::None, false, false), "2.pdf", "").unwrap();
    assert_eq!(out, "2.pdf has no bookmarks\n");
}

#[test]
fn bad_file_reports_missing_trailer() {
    let error = run(&options(Style::None, false, false), "3.pdf", "").unwrap_err();
    assert!(
        error.starts_with("pdf-bookmarks processing file 3.pdf: "),
        "{error}"
    );
    assert!(error.contains("unable to find trailer"), "{error}");
}

#[test]
fn encrypted_with_targets() {
    let out = run(&options(Style::None, false, true), "4.pdf", "user").unwrap();
    assert_eq!(out, expected_text("bookmarks", "encrypted.out"));
}

#[test]
fn bookmarks_deleted() {
    let out = run(&options(Style::None, false, false), "5.pdf", "user").unwrap();
    assert_eq!(out, "5.pdf has no bookmarks\n");
}

#[test]
fn non_trivial_pdf_doc_to_unicode() {
    let out = run(&options(Style::None, false, false), "issue-179.pdf", "").unwrap();
    assert_eq!(out, expected_text("bookmarks", "issue-179.out"));
}
