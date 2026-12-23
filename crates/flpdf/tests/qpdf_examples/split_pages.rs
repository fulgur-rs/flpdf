//! `examples/pdf-split-pages.cc` and `examples/qtest/pdf-split-pages.test`.

use super::{fixture, write_to_vec};
use flpdf::{PageDocumentHelper, PageInput, Pdf, StreamDataMode};

/// `process`: one output file per page, named `<outprefix><n>.pdf`.
fn process(infile: &str, outprefix: &str) -> Vec<(String, Vec<u8>)> {
    let mut inpdf =
        Pdf::open_file_with_options(fixture("pdf-split-pages", infile), Default::default())
            .unwrap();
    let pages = PageDocumentHelper::new(&mut inpdf).get_all_pages().unwrap();
    let pageno_len = pages.len().to_string().len();
    let mut outputs = Vec::new();
    for (index, page) in pages.into_iter().enumerate() {
        let outfile = format!("{outprefix}{:0pageno_len$}.pdf", index + 1);
        let mut outpdf = Pdf::empty().unwrap();
        PageDocumentHelper::new(&mut outpdf)
            .add_page(PageInput::foreign(&mut inpdf, page), false)
            .unwrap();
        let bytes = write_to_vec(&mut outpdf, |w| {
            w.set_static_id(true);
            w.set_stream_data_mode(StreamDataMode::Uncompress);
        });
        outputs.push((outfile, bytes));
    }
    outputs
}

#[test]
fn split_pages_matches_qpdf() {
    let outputs = process("in.pdf", "out");
    let names: Vec<_> = outputs.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["out1.pdf", "out2.pdf"]);
    for ((_, bytes), expected) in outputs.iter().zip(["exp1.pdf", "exp2.pdf"]) {
        assert!(
            *bytes == std::fs::read(fixture("pdf-split-pages", expected)).unwrap(),
            "output differs from qpdf's {expected}"
        );
    }
}
