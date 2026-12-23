//! `examples/pdf-count-strings.cc` and `examples/qtest/count-strings.test`.

use super::{expected_text, fixture, Collect};
use flpdf::pipeline::PipelineResult;
use flpdf::{
    ContentToken, ContentTokenType, PageDocumentHelper, PageObjectHelper, Pdf, TokenFilter,
    TokenFilterOutput,
};
use std::fmt::Write as _;

#[derive(Default)]
struct StringCounter {
    count: i32,
}

impl TokenFilter for StringCounter {
    fn handle_token(
        &mut self,
        token: &ContentToken,
        output: &mut TokenFilterOutput<'_>,
    ) -> PipelineResult<()> {
        if token.token_type == ContentTokenType::String {
            self.count += 1;
        }
        output.write_token(token)
    }

    fn handle_eof(&mut self, output: &mut TokenFilterOutput<'_>) -> PipelineResult<()> {
        output.write(b"\n% strings found: ")?;
        output.write(self.count.to_string().as_bytes())
    }
}

fn run(infilename: &str) -> String {
    let mut out = String::new();
    let mut pdf = Pdf::open_file_with_options(
        fixture("count-strings", infilename),
        Default::default(),
    )
    .unwrap();
    let pages = PageDocumentHelper::new(&mut pdf).get_all_pages().unwrap();
    let mut pageno = 0;
    for page in pages {
        pageno += 1;
        let mut counter = StringCounter::default();
        let mut page = PageObjectHelper::from_object_handle(page, &mut pdf);
        if pageno % 2 != 0 {
            page.filter_contents(&mut counter).unwrap();
        } else {
            let mut stdout = Collect::default();
            writeln!(out, "% Contents of page {pageno}").unwrap();
            page.filter_contents_with_pipeline(&mut counter, Some(&mut stdout))
                .unwrap();
            out.push_str(&String::from_utf8(stdout.0).unwrap());
            writeln!(out, "\n% end {pageno}").unwrap();
        }
        writeln!(out, "Page {pageno}: strings = {}", counter.count).unwrap();
    }
    out
}

#[test]
fn count_strings_matches_qpdf() {
    assert_eq!(run("in.pdf"), expected_text("count-strings", "out"));
}
