//! `examples/pdf-parse-content.cc` and `examples/qtest/parse-content.test`.

use super::{expected_text, fixture, unparse};
use flpdf::{
    ObjectHandle, ObjectHandleParserCallbacks, PageDocumentHelper, PageObjectHelper, ParseControl,
    Pdf,
};
use std::fmt::Write as _;

#[derive(Default)]
struct ParserCallbacks {
    out: String,
}

impl ObjectHandleParserCallbacks for ParserCallbacks {
    fn content_size(&mut self, size: usize) -> flpdf::Result<()> {
        writeln!(self.out, "content size: {size}").unwrap();
        Ok(())
    }

    fn handle_object(
        &mut self,
        obj: ObjectHandle,
        offset: usize,
        length: usize,
    ) -> flpdf::Result<ParseControl> {
        write!(
            self.out,
            "{}, offset={offset}, length={length}: ",
            obj.type_name()?
        )
        .unwrap();
        if obj.try_is_inline_image()? {
            let value = obj.try_get_inline_image_value()?;
            writeln!(self.out, "{}", flpdf::qutil::hex_encode(&value)).unwrap();
        } else {
            writeln!(self.out, "{}", unparse(&obj)).unwrap();
        }
        Ok(ParseControl::Continue)
    }

    fn handle_eof(&mut self) -> flpdf::Result<()> {
        self.out.push_str("-EOF-\n");
        Ok(())
    }
}

fn run(filename: &str, pageno: usize) -> String {
    let mut pdf =
        Pdf::open_file_with_options(fixture("parse-content", filename), Default::default())
            .unwrap();
    let pages = PageDocumentHelper::new(&mut pdf).get_all_pages().unwrap();
    let mut page = PageObjectHelper::from_object_handle(pages[pageno - 1].clone(), &mut pdf);
    let mut cb = ParserCallbacks::default();
    page.parse_contents(&mut cb).unwrap();
    cb.out
}

#[test]
fn parse_content_matches_qpdf() {
    assert_eq!(
        run("input.pdf", 1),
        expected_text("parse-content", "content.out")
    );
}
