//! `examples/pdf-filter-tokens.cc` and `examples/qtest/filter-tokens.test`.

use super::{fixture, write_to_vec};
use flpdf::pipeline::PipelineResult;
use flpdf::{
    ContentToken, ContentTokenType, ObjectHandle, PageDocumentHelper, PageObjectHelper, Pdf,
    TokenFilter, TokenFilterOutput,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

struct StringReverser;

impl TokenFilter for StringReverser {
    fn handle_token(
        &mut self,
        token: &ContentToken,
        output: &mut TokenFilterOutput<'_>,
    ) -> PipelineResult<()> {
        if token.token_type == ContentTokenType::String {
            let mut value = token.value.clone();
            value.reverse();
            output.write_token(&ContentToken::new(ContentTokenType::String, value))
        } else {
            output.write_token(token)
        }
    }
}

#[derive(Default)]
struct ColorToGray {
    all_stack: VecDeque<ContentToken>,
    stack: VecDeque<ContentToken>,
}

fn is_numeric(token_type: ContentTokenType) -> bool {
    matches!(
        token_type,
        ContentTokenType::Integer | ContentTokenType::Real
    )
}

fn is_ignorable(token_type: ContentTokenType) -> bool {
    matches!(
        token_type,
        ContentTokenType::Space | ContentTokenType::Comment
    )
}

fn numeric_value(token: &ContentToken) -> f64 {
    ObjectHandle::parse(&token.value)
        .unwrap()
        .try_get_numeric_value()
        .unwrap()
}

impl TokenFilter for ColorToGray {
    fn handle_token(
        &mut self,
        token: &ContentToken,
        output: &mut TokenFilterOutput<'_>,
    ) -> PipelineResult<()> {
        while self
            .all_stack
            .front()
            .is_some_and(|front| is_ignorable(front.token_type))
        {
            output.write_token(&self.all_stack.pop_front().unwrap())?;
        }
        self.all_stack.push_back(token.clone());
        if !is_ignorable(token.token_type) {
            self.stack.push_back(token.clone());
            if self.stack.len() == 4
                && token.is_word_value(b"rg")
                && is_numeric(self.stack[0].token_type)
                && is_numeric(self.stack[1].token_type)
                && is_numeric(self.stack[2].token_type)
            {
                let r = numeric_value(&self.stack[0]);
                let g = numeric_value(&self.stack[1]);
                let b = numeric_value(&self.stack[2]);
                let gray = ((0.3 * r) + (0.59 * b) + (0.11 * g)).clamp(0.0, 1.0);
                output.write(flpdf::qutil::double_to_string(gray, 3, true).as_bytes())?;
                output.write(b" g")?;
                self.stack.clear();
                self.all_stack.clear();
            }
        }
        if self.stack.len() == 4 {
            output.write_token(&self.all_stack.pop_front().unwrap())?;
            self.stack.pop_front();
        }
        Ok(())
    }

    fn handle_eof(&mut self, output: &mut TokenFilterOutput<'_>) -> PipelineResult<()> {
        while let Some(token) = self.all_stack.pop_front() {
            output.write_token(&token)?;
        }
        Ok(())
    }
}

fn run(infilename: &str) -> Vec<u8> {
    let mut pdf =
        Pdf::open_file_with_options(fixture("filter-tokens", infilename), Default::default())
            .unwrap();
    for page in PageDocumentHelper::new(&mut pdf).get_all_pages().unwrap() {
        let mut page = PageObjectHelper::from_object_handle(page, &mut pdf);
        page.add_content_token_filter(Rc::new(RefCell::new(StringReverser)))
            .unwrap();
        page.add_content_token_filter(Rc::new(RefCell::new(ColorToGray::default())))
            .unwrap();
    }
    write_to_vec(&mut pdf, |w| {
        w.set_static_id(true);
        w.set_qdf_mode(true);
    })
}

#[test]
fn filter_tokens_matches_qpdf() {
    let bytes = run("in.pdf");
    assert!(
        bytes == std::fs::read(fixture("filter-tokens", "out.pdf")).unwrap(),
        "a.pdf differs from qpdf's out.pdf"
    );
}
