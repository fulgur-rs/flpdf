//! The qpdf `Pl_*` stages that are public in qpdf and in flpdf:
//! `Pl_Buffer`, `Pl_Count`, `Pl_RunLength`, `Pl_QPDFTokenizer` and the
//! decompressing `Pl_DCT`.

use flpdf::pipeline::{
    PlBuffer, PlCount, PlDCT, PlQPDFTokenizer, PlRunLength, PlString, RunLengthAction,
};
use flpdf::{ContentToken, Pipeline, PipelineResult, TokenFilter, TokenFilterOutput};

#[test]
fn buffer_accumulates_until_finished() {
    let mut buffer = PlBuffer::new("buffer", None);
    buffer.write(b"ab").unwrap();
    // qpdf's getBuffer refuses an unfinished buffer.
    assert!(buffer.get_buffer().is_err());
    buffer.write(b"c").unwrap();
    buffer.finish().unwrap();
    assert_eq!(buffer.get_buffer().unwrap(), b"abc");
    assert_eq!(buffer.get_buffer().unwrap(), b"");
}

#[test]
fn count_tracks_bytes_and_last_char() {
    let mut sink = PlBuffer::new("sink", None);
    let mut count = PlCount::new("count", &mut sink);
    assert_eq!((count.get_count(), count.get_last_char()), (0, 0));
    count.write(b"xyz").unwrap();
    count.finish().unwrap();
    assert_eq!((count.get_count(), count.get_last_char()), (3, b'z'));
    drop(count);
    assert_eq!(sink.get_buffer().unwrap(), b"xyz");
}

fn run_length(action: RunLengthAction, input: &[u8]) -> Vec<u8> {
    let mut sink = PlBuffer::new("sink", None);
    let mut stage = PlRunLength::new("rl", &mut sink, action);
    stage.write(input).unwrap();
    stage.finish().unwrap();
    drop(stage);
    sink.get_buffer().unwrap()
}

#[test]
fn run_length_encodes_and_decodes() {
    let input = b"aaaaabcd";
    let encoded = run_length(RunLengthAction::Encode, input);
    assert_eq!(encoded, b"\xfca\x02bcd\x80");
    assert_eq!(run_length(RunLengthAction::Decode, &encoded), input);
}

struct Upcase;

impl TokenFilter for Upcase {
    fn handle_token(
        &mut self,
        token: &ContentToken,
        output: &mut TokenFilterOutput<'_>,
    ) -> PipelineResult<()> {
        output.write(&token.raw.to_ascii_uppercase())
    }
}

#[test]
fn qpdf_tokenizer_runs_the_filter_on_finish() {
    let mut text = Vec::new();
    let mut sink = PlString::new("sink", None, &mut text);
    let mut filter = Upcase;
    let mut stage = PlQPDFTokenizer::new("tokens", &mut filter, Some(&mut sink));
    stage.write(b"q 1 0 0 1 0 0 cm Q").unwrap();
    stage.finish().unwrap();
    drop(stage);
    drop(sink);
    assert_eq!(text, b"Q 1 0 0 1 0 0 CM Q");
}

#[test]
fn dct_rejects_data_that_is_not_jpeg() {
    let mut sink = PlBuffer::new("sink", None);
    let mut stage = PlDCT::new("dct", &mut sink);
    stage.write(b"not a jpeg").unwrap();
    assert!(stage.finish().is_err());
}
